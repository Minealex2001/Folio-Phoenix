//! The sealed mailbox: a locked notebook goes on syncing although nobody here can read it.
//!
//! Locking a notebook leaves a folder ([`DIR`]) next to its file, with:
//! - what there was to send, sealed as it goes to the server ([`Account::box_up`]);
//! - where to go on from.
//!
//! While it is locked, [`Account::box_round`] sends the first and keeps what comes, as the server gives it. It needs
//! no key of the notebook and does not open its file. When the notebook is attached again
//! ([`Account::attach_boxed`]), what came is checked and applied as if it had just arrived, with or without a
//! connection, and what went is taken out of the outbox.
//!
//! **Losing it is harmless.** Everything in it is also on the server or in the notebook: whatever is damaged,
//! of another device or half done is thrown away, and the engine sends or asks for it again.
//!
//! Not in it: attachments that come (they need the notebook to know which ones it uses), those too big for one object,
//! and Quill's index.

use std::collections::HashSet;
use std::io::{Read as _, Seek as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, anyhow, bail};
use folio_cloud_proto::Uuid;
use folio_cloud_proto::api::{CreateNotebook, MemberKeys, PutRoster, RosterBundle, SignedPurge, UsedBlobs, UsedReply};
use folio_cloud_proto::seal::{self, Kind};
use folio_cloud_proto::wire::{self, BatchPage, Reject, WHOLE_NOTEBOOK};
use folio_store::Store;
use serde::{Deserialize, Serialize};
use sha2::Digest as _;

use crate::account::Account;
use crate::engine::{Ctx, Engine, KV_BLOB_UP, KV_BUNDLE, KV_ENVELOPES, Nb, NotebookSync, Ticket, blocking};
use crate::rt;
use crate::transport::{Channels, Rejected, Transport};

/// The mailbox's folder, next to the notebook's file.
pub const DIR: &str = "cloud-box";
/// The same one, while it is emptied.
const OPENING: &str = "cloud-box.opening";

/// What came is kept up to about this; the rest is asked for when the notebook is unlocked.
const MAX_IN: u64 = 512 << 20;
/// What there is to send is sealed up to about this, and for this long: locking does not wait more. The rest goes
/// when the notebook is unlocked.
const MAX_OUT: u64 = 64 << 20;
const MAX_SEALING: Duration = Duration::from_millis(1500);

/// What was sealed, in the notebook itself: what each acknowledgement means.
const KV_BOX: &str = "local.sync.box";

const META: &str = "box.json";
const OUT: &str = "out";
const DONE: &str = "done";
const IN: &str = "in";
const SNAPSHOT: &str = "snapshot";
const ROSTER: &str = "roster";
const KEYS: &str = "keys";

/// Only whoever holds it changes files of a mailbox. Never held while waiting for the network.
static FILES: Mutex<()> = Mutex::new(());

fn files() -> MutexGuard<'static, ()> {
    FILES.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Clone, Serialize, Deserialize)]
struct Meta {
    /// Names this mailbox: whoever works on it notices that it is another, or none.
    id: Uuid,
    notebook: Uuid,
    account: Uuid,
    device: Uuid,
    /// The notebook had every batch up to this one.
    after: u64,
}

#[derive(Default, Serialize, Deserialize)]
struct Sent {
    id: Uuid,
    /// In the order they go.
    batches: Vec<SentBatch>,
    /// Id on the server and name in the notebook.
    blobs: Vec<(String, String)>,
}

#[derive(Serialize, Deserialize)]
struct SentBatch {
    counter: u64,
    upto: i64,
    part: Option<Vec<u8>>,
}

// ------------------------------------------------------------------ files of records

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum What {
    Batch = 1,
    Blob = 2,
    /// The server does not want that batch: the ones after it stay too.
    Refused = 3,
    /// The server does not want that attachment.
    BlobRefused = 4,
}

impl What {
    fn of(b: u8) -> Option<What> {
        [What::Batch, What::Blob, What::Refused, What::BlobRefused].into_iter().find(|w| *w as u8 == b)
    }
}

struct Record {
    what: What,
    key: String,
    /// Where its body is.
    at: u64,
    len: u64,
}

/// `what`, length of the key, length of the body, and a digest of the key and the body.
const HEAD: usize = 1 + 1 + 4 + 8;

fn digest(key: &str, body: &[u8]) -> [u8; 8] {
    let mut h = sha2::Sha256::new();
    h.update(key.as_bytes());
    h.update(body);
    h.finalize()[..8].try_into().expect("eight bytes")
}

fn record(what: What, key: &str, body: &[u8]) -> Result<Vec<u8>> {
    let mut v = Vec::with_capacity(HEAD + key.len() + body.len());
    v.push(what as u8);
    v.push(u8::try_from(key.len())?);
    v.extend_from_slice(&u32::try_from(body.len())?.to_le_bytes());
    v.extend_from_slice(&digest(key, body));
    v.extend_from_slice(key.as_bytes());
    v.extend_from_slice(body);
    Ok(v)
}

/// The records of a file (none if there is no file) and where the last whole one ends.
fn records(f: &Path) -> Result<(Vec<Record>, u64)> {
    let mut r = match std::fs::File::open(f) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((Vec::new(), 0)),
        Err(e) => return Err(e.into()),
    };
    let size = r.metadata()?.len();
    let (mut all, mut end) = (Vec::new(), 0u64);
    while end + HEAD as u64 <= size {
        let mut h = [0u8; HEAD];
        r.seek(SeekFrom::Start(end))?;
        r.read_exact(&mut h)?;
        let (Some(what), key_len, len) = (What::of(h[0]), h[1] as u64, u32::from_le_bytes(h[2..6].try_into().expect("four")) as u64) else { break };
        let at = end + HEAD as u64 + key_len;
        if at + len > size {
            break;
        }
        let mut key = vec![0u8; key_len as usize];
        r.read_exact(&mut key)?;
        let Ok(key) = String::from_utf8(key) else { break };
        all.push(Record { what, key, at, len });
        end = at + len;
    }
    Ok((all, end))
}

/// The body of a record, if it is what was written. The file is not kept open.
fn body(f: &Path, r: &Record) -> Result<Vec<u8>> {
    let mut file = std::fs::File::open(f)?;
    let mut d = [0u8; 8];
    file.seek(SeekFrom::Start(r.at - r.key.len() as u64 - 8))?;
    file.read_exact(&mut d)?;
    file.seek(SeekFrom::Start(r.at))?;
    let mut b = vec![0u8; r.len as usize];
    file.read_exact(&mut b)?;
    if digest(&r.key, &b) != d {
        bail!("a damaged record");
    }
    Ok(b)
}

/// Write after the last whole record.
fn append(f: &Path, bytes: &[u8]) -> Result<()> {
    let (_, end) = records(f)?;
    let mut w = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(f)?;
    w.set_len(end)?;
    w.seek(SeekFrom::Start(end))?;
    Ok(w.write_all(bytes)?)
}

/// A file with one thing in it.
fn put(f: &Path, bytes: &[u8]) -> Result<()> {
    let tmp = f.with_extension("tmp");
    std::fs::write(&tmp, record(What::Batch, "", bytes)?)?;
    Ok(std::fs::rename(&tmp, f)?)
}

fn get(f: &Path) -> Option<Vec<u8>> {
    let r = records(f).ok()?.0.into_iter().next()?;
    body(f, &r).ok()
}

fn meta(dir: &Path) -> Option<Meta> {
    serde_json::from_slice(&std::fs::read(dir.join(META)).ok()?).ok()
}

fn number(r: &Record) -> Option<u64> {
    r.key.parse().ok()
}

fn remove(dir: &Path) -> std::io::Result<()> {
    match std::fs::remove_dir_all(dir) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Run on a blocking thread, with the files to itself.
async fn with_files<R: Send + 'static>(f: impl FnOnce() -> Result<R> + Send + 'static) -> Result<R> {
    rt::spawn_blocking(move || {
        let _one = files();
        f()
    })
    .await
    .context("mailbox task")?
}

// ------------------------------------------------------------------ for the app

/// Whether the notebook in this folder has a mailbox.
pub fn exists(notebook_dir: &Path) -> bool {
    notebook_dir.join(DIR).join(META).is_file()
}

/// Throw away the mailbox of the notebook in this folder («Sincronizar con la libreta bloqueada» was turned off, or
/// the account left this computer).
pub fn discard(notebook_dir: &Path) -> Result<()> {
    let _one = files();
    for d in [DIR, OPENING] {
        remove(&notebook_dir.join(d))?;
    }
    Ok(())
}

/// How a mailbox is after a round.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BoxState {
    /// Batches and attachments still to send.
    pub to_send: usize,
    /// Batches kept until the notebook is unlocked.
    pub kept: usize,
}

// ------------------------------------------------------------------ a server made of files

/// Answers what verifying and applying asks the server, with what was kept. Anything else fails.
struct Shelf {
    /// A mailbox; without one, or without the answer in it, the notebook's own copy.
    dir: Option<PathBuf>,
    store: Arc<Mutex<Store>>,
}

impl Shelf {
    async fn kept<R: serde::de::DeserializeOwned>(&self, file: &'static str, key: &'static str) -> Result<R> {
        let here = self.dir.as_ref().and_then(|d| get(&d.join(file)));
        let b = match here {
            Some(b) => b,
            None => blocking(&self.store, move |s| s.kv_get(key)).await?.context("the server was never asked")?,
        };
        Ok(wire::decode(&b)?)
    }
}

fn no<T>() -> Result<T> {
    Err(anyhow!("not without the server"))
}

impl Transport for Shelf {
    async fn connect(&self) -> Result<Channels> {
        no()
    }

    async fn create_notebook(&self, _: CreateNotebook) -> Result<()> {
        no()
    }

    async fn roster(&self, _: Uuid) -> Result<RosterBundle> {
        self.kept(ROSTER, KV_BUNDLE).await
    }

    async fn put_roster(&self, _: Uuid, _: PutRoster) -> Result<()> {
        no()
    }

    async fn member_keys(&self, _: Uuid) -> Result<MemberKeys> {
        self.kept(KEYS, KV_ENVELOPES).await
    }

    async fn batches_after(&self, _: Uuid, _: u64) -> Result<BatchPage> {
        no()
    }

    async fn get_snapshot(&self, _: Uuid, _: &str) -> Result<Option<Vec<u8>>> {
        Ok(self.dir.as_ref().and_then(|d| get(&d.join(SNAPSHOT))))
    }

    async fn put_snapshot(&self, _: Uuid, _: &str, _: Vec<u8>) -> Result<()> {
        no()
    }

    async fn delete_notebook(&self, _: Uuid) -> Result<()> {
        no()
    }

    async fn get_blob(&self, _: Uuid, _: &str) -> Result<Option<Vec<u8>>> {
        no()
    }

    async fn put_blob(&self, _: Uuid, _: &str, _: Vec<u8>) -> Result<()> {
        no()
    }

    async fn put_used(&self, _: Uuid, _: UsedBlobs) -> Result<UsedReply> {
        no()
    }

    async fn purge(&self, _: Uuid, _: SignedPurge) -> Result<()> {
        no()
    }
}

// ------------------------------------------------------------------ the engine's side

impl Engine {
    fn shelf_ctx<'a>(&'a self, t: &'a Shelf) -> Ctx<'a, Shelf> {
        Ctx { t, device: &self.device, account: self.cfg.account, cfg: &self.cfg, events: Some(self.event_sender()), got: None, server_minor: 0 }
    }

    fn mine(&self, m: &Meta, notebook: Uuid) -> bool {
        m.notebook == notebook && m.account == self.cfg.account && m.device == self.device.id()
    }

    /// The notebook, which nobody else has open and is not attached, is about to be locked: leave its mailbox in
    /// `notebook_dir`. It does not wait for the network, and for the rest at most about [`MAX_SEALING`].
    pub async fn box_up(&self, ns: NotebookSync, notebook_dir: &Path) -> Result<()> {
        let started = Instant::now();
        let dir = notebook_dir.join(DIR);
        let d = dir.clone();
        with_files(move || {
            remove(&d)?;
            Ok(std::fs::create_dir_all(&d)?)
        })
        .await?;
        let shelf = Shelf { dir: None, store: ns.store.clone() };
        let ctx = self.shelf_ctx(&shelf);
        let mut nb = Nb::load(ns, false).await?;
        let meta = Meta { id: Uuid::new_v4(), notebook: nb.id, account: self.cfg.account, device: self.device.id(), after: nb.cursor };
        let mut sent = Sent { id: meta.id, ..Default::default() };
        // Never connected since this was kept: there are no keys to seal with here, only what comes.
        match nb.refresh_roster(&ctx).await {
            Ok(()) if nb.may_write(self.cfg.account) => {
                blocking(&nb.store, |s| s.sync_build_missing()).await?;
                self.seal_all(&mut nb, &ctx, &dir, started, &mut sent).await?;
            }
            Ok(()) => {}
            Err(e) => folio_log::info("sync: a mailbox only for what comes", &[("why", folio_log::err(&e))]),
        }
        let (batches, blobs) = (sent.batches.len(), sent.blobs.len());
        let v = serde_json::to_vec(&sent)?;
        blocking(&nb.store, move |s| s.kv_set(KV_BOX, &v)).await?;
        // Last: without it there is no mailbox.
        let f = dir.join(META);
        with_files(move || {
            let tmp = f.with_extension("tmp");
            std::fs::write(&tmp, serde_json::to_vec(&meta)?)?;
            Ok(std::fs::rename(&tmp, &f)?)
        })
        .await?;
        folio_log::info("sync: mailbox left", &[("batches", batches.into()), ("attachments", blobs.into()), ("ms", (started.elapsed().as_millis() as i64).into())]);
        Ok(())
    }

    async fn seal_all(&self, nb: &mut Nb, ctx: &Ctx<'_, Shelf>, dir: &Path, started: Instant, sent: &mut Sent) -> Result<()> {
        let out = dir.join(OUT);
        let mut size = 0u64;
        let mut keep = async |what, key: String, b: Vec<u8>| {
            let out = out.clone();
            size += b.len() as u64;
            with_files(move || append(&out, &record(what, &key, &b)?)).await?;
            anyhow::Ok(size)
        };
        // The changes first: they are little, and they are what must not wait. They go after the attachments.
        let max = self.cfg.max_change_bytes.max(1);
        let mut size = 0;
        let mut last = blocking(&nb.store, move |s| s.sync_outbox_batch(max)).await?;
        while let Some(b) = last {
            let Some(keys) = nb.current_keys() else { return Ok(()) };
            let counter = self.device.next_counter()?;
            let sealed = ctx.seal(Kind::Batch, keys, counter, Vec::new(), b.envelope.clone()).await?;
            size = keep(What::Batch, counter.to_string(), sealed).await?;
            sent.batches.push(SentBatch { counter, upto: b.upto_seq, part: b.part.clone() });
            if size >= MAX_OUT || started.elapsed() >= MAX_SEALING {
                return Ok(());
            }
            last = blocking(&nb.store, move |s| s.sync_outbox_batch_after(&b, max)).await?;
        }
        for (hash, len) in nb.unsent_attachments(self.cfg.part_bytes).await? {
            if started.elapsed() >= MAX_SEALING {
                break;
            }
            if size + len > MAX_OUT {
                continue;
            }
            match nb.seal_whole(ctx, &hash).await {
                Ok(Some((id, sealed))) => {
                    size = keep(What::Blob, id.clone(), sealed).await?;
                    sent.blobs.push((id, hash));
                }
                Ok(None) => {}
                Err(e) => folio_log::warn("sync: attachment not put in the mailbox", &[("error", folio_log::err(&e))]),
            }
        }
        Ok(())
    }

    /// Send what there is in the mailbox of `notebook` and keep what came, once. `None`: there is no mailbox here
    /// (any more), or it is of another account or device.
    pub async fn box_round<T: Transport>(&self, t: &T, notebook: Uuid, notebook_dir: &Path) -> Result<Option<BoxState>> {
        let dir = notebook_dir.join(DIR);
        let Some(m) = meta(&dir).filter(|m| self.mine(m, notebook)) else { return Ok(None) };
        let r = async {
            let sent = self.send_out(t, &dir, &m).await;
            // What comes does not depend on what goes.
            let kept = take_in(t, &dir, &m).await;
            Ok(BoxState { to_send: sent?, kept: kept? })
        }
        .await;
        // Unlocked meanwhile: whatever happened is of no interest.
        if meta(&dir).is_none_or(|now| now.id != m.id) {
            return Ok(None);
        }
        r.map(Some)
    }

    /// How many are left.
    async fn send_out<T: Transport>(&self, t: &T, dir: &Path, m: &Meta) -> Result<usize> {
        let out = dir.join(OUT);
        let all = records(&out)?.0;
        let done: Vec<Record> = records(&dir.join(DONE))?.0;
        if done.iter().any(|d| d.what == What::Refused) {
            return Ok(all.iter().filter(|r| r.what == What::Batch && !done.iter().any(|d| d.what == What::Batch && d.key == r.key)).count());
        }
        let answered: HashSet<&str> = done.iter().map(|d| d.key.as_str()).collect();
        let (batches, blobs): (Vec<&Record>, Vec<&Record>) = all.iter().filter(|r| !answered.contains(r.key.as_str())).partition(|r| r.what == What::Batch);
        let mut left = batches.len() + blobs.len();
        // The attachments first: whoever gets the changes finds them.
        for r in blobs.into_iter().chain(batches) {
            let b = body(&out, r)?;
            let answer = match r.what {
                What::Blob => t.put_blob(m.notebook, &r.key, b).await.map(|()| 0),
                _ => self.post(m.notebook, number(r).context("a batch without its counter")?, b).await,
            };
            let what = match (&answer, r.what) {
                (Ok(_), w) => w,
                (Err(e), w) => match e.downcast_ref::<Rejected>() {
                    // Later.
                    None | Some(Rejected(Reject::RateLimited { .. })) => return Err(answer.expect_err("an error")),
                    Some(why) => {
                        folio_log::info("sync: something of a mailbox was refused; it goes when the notebook is unlocked", &[("why", folio_log::text(why.to_string()))]);
                        if w == What::Blob { What::BlobRefused } else { What::Refused }
                    }
                },
            };
            if !note(dir, m, DONE, record(what, &r.key, &[])?).await? {
                break;
            }
            if what == What::Refused {
                break;
            }
            left -= 1;
        }
        Ok(left)
    }

    /// Take the mailbox of the notebook, about to be attached: what went leaves the outbox and what came is applied.
    /// Best effort: the engine sees to the rest.
    async fn empty_box(&self, ns: NotebookSync, notebook_dir: &Path) {
        let (from, to) = (notebook_dir.join(DIR), notebook_dir.join(OPENING));
        let there = {
            let (from, to) = (from.clone(), to.clone());
            with_files(move || {
                remove(&to)?;
                match std::fs::rename(&from, &to) {
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
                    r => Ok(r.map(|()| true)?),
                }
            })
            .await
        };
        let r = match there {
            Ok(false) => return,
            Ok(true) => match meta(&to).filter(|m| self.mine(m, ns.notebook)) {
                Some(m) => self.empty(ns, &to, &m).await,
                None => Ok(()),
            },
            Err(e) => Err(e),
        };
        if let Err(e) = r {
            folio_log::warn("sync: could not take everything from a mailbox", &[("error", folio_log::err(&e))]);
        }
        let r = with_files(move || Ok(remove(&to)?)).await;
        if let Err(e) = r {
            folio_log::warn("sync: could not remove a mailbox", &[("error", folio_log::err(&e))]);
        }
    }

    async fn empty(&self, ns: NotebookSync, dir: &Path, m: &Meta) -> Result<()> {
        let started = Instant::now();
        // What went.
        let done: HashSet<(u8, String)> = records(&dir.join(DONE))?.0.into_iter().map(|r| (r.what as u8, r.key)).collect();
        let id = m.id;
        let went = blocking(&ns.store, move |s| {
            let Some(v) = s.kv_get(KV_BOX)? else { return Ok(0) };
            s.kv_delete(KV_BOX)?;
            let sent: Sent = serde_json::from_slice(&v)?;
            if sent.id != id {
                return Ok(0);
            }
            let mut n = 0;
            // In order: after one that did not go, none counts.
            for b in sent.batches.iter().take_while(|b| done.contains(&(What::Batch as u8, b.counter.to_string()))) {
                match &b.part {
                    Some(p) => s.sync_outbox_part_acked(b.upto, p)?,
                    None => s.sync_outbox_acked(b.upto)?,
                }
                n += 1;
            }
            for (_, hash) in sent.blobs.iter().filter(|(id, _)| done.contains(&(What::Blob as u8, id.clone()))) {
                s.kv_set(&format!("{KV_BLOB_UP}{hash}"), b"1")?;
            }
            Ok(n)
        })
        .await?;
        // What came.
        let file = dir.join(IN);
        let came = records(&file)?.0;
        let snapshot = dir.join(SNAPSHOT).is_file();
        if came.is_empty() && !snapshot {
            folio_log::info("sync: mailbox opened", &[("sent", went.into()), ("came", 0usize.into())]);
            return Ok(());
        }
        let shelf = Shelf { dir: Some(dir.to_path_buf()), store: ns.store.clone() };
        let ctx = self.shelf_ctx(&shelf);
        let mut nb = Nb::load(ns, false).await?;
        nb.refresh_roster(&ctx).await?;
        if snapshot {
            nb.resync_from_snapshot(&ctx).await?;
            nb.persist().await?;
        }
        let mut n = 0usize;
        for r in &came {
            let seq = number(r).context("a batch without its place")?;
            if seq <= nb.cursor {
                continue;
            }
            let sealed = body(&file, r)?;
            // One that the roster kept says nothing about is left for the engine, which can ask: refused here, it
            // would be skipped for good.
            if seq != nb.cursor + 1 || nb.verified.as_ref().is_none_or(|v| seq > v.head) || nb.needs_roster(&sealed) != Some(false) {
                break;
            }
            nb.apply_batch(&ctx, seq, sealed).await?;
            nb.persist().await?;
            n += 1;
        }
        folio_log::info("sync: mailbox opened", &[("sent", went.into()), ("came", n.into()), ("snapshot", snapshot.into()), ("ms", (started.elapsed().as_millis() as i64).into())]);
        Ok(())
    }
}

/// Add to a file of the mailbox, if it is still the same one.
async fn note(dir: &Path, m: &Meta, file: &'static str, bytes: Vec<u8>) -> Result<bool> {
    let (dir, id) = (dir.to_path_buf(), m.id);
    with_files(move || {
        if meta(&dir).is_none_or(|m| m.id != id) {
            return Ok(false);
        }
        append(&dir.join(file), &bytes)?;
        Ok(true)
    })
    .await
}

/// Keep what the server has after what the mailbox has, and what is needed to check it. How many batches it has.
async fn take_in<T: Transport>(t: &T, dir: &Path, m: &Meta) -> Result<usize> {
    let file = dir.join(IN);
    let (have, mut size) = records(&file)?;
    let mut kept = have.len();
    let covered = |d: &Path| get(&d.join(SNAPSHOT)).and_then(|s| Some(seal::parse(&s).ok()?.header.counter));
    let mut last = match have.last().and_then(number) {
        Some(n) => n,
        None => covered(dir).unwrap_or(0).max(m.after),
    };
    while size < MAX_IN {
        let page = t.batches_after(m.notebook, last).await?;
        if page.compacted_upto > last {
            // It no longer has all of them: the whole notebook, and what comes after.
            let sealed = t.get_snapshot(m.notebook, WHOLE_NOTEBOOK).await?.context("the server has no snapshot to catch up from")?;
            let upto = seal::parse(&sealed).map_err(|e| anyhow!("snapshot: {e}"))?.header.counter;
            if upto < page.compacted_upto {
                bail!("the server's snapshot does not reach what it deleted");
            }
            let (d, id) = (dir.to_path_buf(), m.id);
            let same = with_files(move || {
                if meta(&d).is_none_or(|m| m.id != id) {
                    return Ok(false);
                }
                // In this order: batches without the snapshot before them would not be applied.
                put(&d.join(SNAPSHOT), &sealed)?;
                match std::fs::remove_file(d.join(IN)) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
                    _ => Ok(true),
                }
            })
            .await?;
            if !same {
                return Ok(0);
            }
            (last, size, kept) = (upto, 0, 0);
            continue;
        }
        if page.batches.is_empty() {
            break;
        }
        let mut bytes = Vec::new();
        for b in &page.batches {
            if b.seq != last + 1 {
                bail!("the server does not send batch {}", last + 1);
            }
            bytes.extend(record(What::Batch, &b.seq.to_string(), &b.sealed)?);
            last = b.seq;
        }
        (size, kept) = (size + bytes.len() as u64, kept + page.batches.len());
        if !note(dir, m, IN, bytes).await? {
            return Ok(0);
        }
        if last >= page.head {
            break;
        }
    }
    // After the batches, so that it knows whoever wrote them.
    let known = get(&dir.join(ROSTER)).and_then(|b| wire::decode::<RosterBundle>(&b).ok()).map_or(m.after, |b| b.head);
    if last > known {
        let (roster, keys) = (t.roster(m.notebook).await?, t.member_keys(m.notebook).await?);
        let (d, id) = (dir.to_path_buf(), m.id);
        with_files(move || {
            if meta(&d).is_some_and(|m| m.id == id) {
                put(&d.join(KEYS), &wire::encode(&keys))?;
                put(&d.join(ROSTER), &wire::encode(&roster))?;
            }
            Ok(())
        })
        .await?;
    }
    Ok(kept)
}

// ------------------------------------------------------------------ the account's side

impl Account {
    /// [`Engine::box_up`], if this computer can open the notebook without asking for anything.
    pub async fn box_up(&self, engine: &Engine, store: Arc<Mutex<Store>>, notebook_dir: &Path) -> Result<()> {
        let id = crate::account::cloud_notebook(&store).await?.context("this notebook was never published or joined")?;
        let access = self.kept_access(id, &store).await?.context("its keys are not kept here")?;
        engine.box_up(NotebookSync { notebook: id, access, store }, notebook_dir).await
    }

    /// [`Engine::box_round`].
    pub async fn box_round(&self, engine: &Engine, notebook: Uuid, notebook_dir: &Path) -> Result<Option<BoxState>> {
        engine.box_round(&self.transport(), notebook, notebook_dir).await
    }
}

impl Engine {
    /// [`Engine::attach_as`], after emptying the notebook's mailbox.
    pub async fn attach_boxed(&self, ticket: Ticket, ns: NotebookSync, notebook_dir: Option<&Path>) -> Result<()> {
        if let Some(dir) = notebook_dir {
            self.empty_box(NotebookSync { notebook: ns.notebook, access: ns.access.clone(), store: ns.store.clone() }, dir).await;
        }
        self.attach_as(ticket, ns).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_cut_short_or_damaged_keeps_what_is_whole() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("in");
        assert!(records(&f).unwrap().0.is_empty());
        for i in 1..=3u8 {
            append(&f, &record(What::Batch, &i.to_string(), &[i; 100]).unwrap()).unwrap();
        }
        let whole = std::fs::read(&f).unwrap();
        std::fs::write(&f, &whole[..whole.len() - 10]).unwrap();
        assert_eq!(records(&f).unwrap().0.iter().filter_map(number).collect::<Vec<_>>(), [1, 2]);
        // What is written next takes the place of the broken end.
        append(&f, &record(What::Batch, "4", b"four").unwrap()).unwrap();
        let (r, _) = records(&f).unwrap();
        assert_eq!(r.iter().filter_map(number).collect::<Vec<_>>(), [1, 2, 4]);
        assert_eq!(body(&f, &r[2]).unwrap(), b"four");
        // A body that is not what was written is noticed.
        let mut b = std::fs::read(&f).unwrap();
        b[HEAD + 50] ^= 1;
        std::fs::write(&f, b).unwrap();
        let (r, _) = records(&f).unwrap();
        assert!(body(&f, &r[0]).is_err() && body(&f, &r[1]).is_ok());
        // One thing in a file.
        let g = d.path().join("roster");
        assert!(get(&g).is_none());
        put(&g, b"a").unwrap();
        put(&g, b"bc").unwrap();
        assert_eq!(get(&g).unwrap(), b"bc");
    }
}
