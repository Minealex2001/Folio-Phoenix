//! What the sync engine (`folio-sync`, Folio Cloud C2) needs from the store: the outbox as
//! batches, acknowledging them, the members list the server holds, building the documents a bulk
//! import left unbuilt, and attachments.
//!
//! **Outbox.** `sync_outbox` keeps every local change (`io.rs`); a document is its snapshot plus
//! the entries after `crdt_docs.snapshot_seq`. The engine reads the entries after the last
//! acknowledged one (kv `local.sync.outbox_acked`) as one envelope ([`Store::sync_outbox_batch`]),
//! and after the server's ack calls [`Store::sync_outbox_acked`], which moves the mark and deletes
//! acknowledged entries the snapshot already holds (the others are still needed to load the
//! document). An entry merged by the outbox compaction gets a new seq and is sent again: the
//! receiver skips what it has.
//!
//! An entry over the size asked for (a very large page pasted or imported is one change) goes in
//! **parts**: each is the entry's document exported for a range of its operations (Loro slices a
//! change, so a single long text too), in an order in which nothing comes before what it depends
//! on. The entry itself stays as it is (the document may still need it to load); how far it went
//! is kept in kv `local.sync.outbox_part` after each part's ack ([`Store::sync_outbox_part_acked`]).
//! A crash between parts sends at most one part again, which the receivers have already and skip.
//! A receiver shows the page growing part by part. What cannot be cut is one operation: a single
//! value that is not text (one JSON string of an `extra` key, the points of one stroke).
//!
//! **Members.** In C2 the server's roster is the truth (C3 signs it): [`Store::sync_apply_roster`]
//! makes the `members` table say the same. A notebook made here before it went to the cloud has
//! the implicit owner `local`; the first roster renames it to this device's account (in
//! `crdt_peers` too, so this device's old changes are attributed to the account), and kv
//! `local.sync.member` remembers it: later handles opened with the default member act as the account.

use std::collections::HashSet;

use anyhow::{Context, Result, bail};
use loro::{ExportMode, ID, IdSpan, LoroDoc, VersionVector};
use rusqlite::{OptionalExtension, TransactionBehavior, params};
use serde_json::Value;

use super::remote::{envelope, ext_ids};
use crate::Store;
use crate::roles::{Action, Role};
use crate::store::{KV_SYNC_MEMBER, LOCAL_MEMBER, log_op, now_ms};

/// kv key of the last outbox seq the server acknowledged (device-local).
pub(crate) const KV_OUTBOX_ACKED: &str = "local.sync.outbox_acked";

/// kv key of how far the first unacknowledged entry went, if it goes in parts (device-local): its
/// seq (i64, little endian) and the version its parts reach.
const KV_OUTBOX_PART: &str = "local.sync.outbox_part";

/// Entries up to this size are never cut: a part costs loading the whole document.
const MIN_SPLIT: usize = 64 * 1024;

/// Local changes not yet acknowledged by the server.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OutboxPending {
    pub entries: usize,
    pub bytes: usize,
    /// When the oldest of them was written (ms since the epoch).
    pub oldest_ms: Option<i64>,
    /// The last outbox seq (0 if the outbox is empty).
    pub max_seq: i64,
}

/// Outbox entries as one envelope for [`Store::crdt_import`] on other devices.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutboxBatch {
    /// The last outbox seq in the envelope: pass it to [`Store::sync_outbox_acked`] after the ack.
    pub upto_seq: i64,
    pub entries: usize,
    /// Bytes of CRDT changes in it (before the envelope).
    pub change_bytes: usize,
    pub envelope: Vec<u8>,
    /// Only a part of entry `upto_seq`, with more to come: after the ack, pass this to
    /// [`Store::sync_outbox_part_acked`] instead of calling [`Store::sync_outbox_acked`].
    pub part: Option<Vec<u8>>,
}

/// How a block points at an attachment: this and its hash ([`crate::attachment_hash_from_path`]).
const ATTACHMENTS: &str = "attachments/";

/// The kind of a meeting's block.
const MEETING: &str = "meeting_note";

/// The attachments `text` points at: the whole of it, links in Markdown, or anywhere in the JSON of a
/// block that holds others (columns, databases, canvases…).
fn mentioned_in_text(text: &str, recordings: bool, out: &mut HashSet<String>) {
    if !text.contains(ATTACHMENTS) {
        return;
    }
    if text.trim_start().starts_with(['{', '[']) {
        if let Ok(v @ (Value::Object(_) | Value::Array(_))) = serde_json::from_str::<Value>(text) {
            return mentioned_in(&v, recordings, out);
        }
    }
    for (i, _) in text.match_indices(ATTACHMENTS) {
        // `https://…/attachments/…` is someone else's.
        if text[..i].ends_with(|c: char| c == '/' || c.is_alphanumeric()) {
            continue;
        }
        let rest = &text.as_bytes()[i + ATTACHMENTS.len()..];
        let n = rest.iter().take_while(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')).count();
        if n == 64 {
            out.insert(text[i + ATTACHMENTS.len()..][..n].to_string());
        }
    }
}

/// [`mentioned_in_text`] in every string of `v`; not the recording of a meeting in it unless `recordings`.
fn mentioned_in(v: &Value, recordings: bool, out: &mut HashSet<String>) {
    match v {
        Value::String(s) => mentioned_in_text(s, recordings, out),
        Value::Array(a) => a.iter().for_each(|x| mentioned_in(x, recordings, out)),
        Value::Object(m) => {
            let meeting = !recordings && m.get("type").and_then(Value::as_str) == Some(MEETING);
            m.iter().filter(|(k, _)| !(meeting && *k == "url")).for_each(|(_, x)| mentioned_in(x, recordings, out));
        }
        _ => {}
    }
}

/// The operations of `doc` from `from` to `to`, cut into runs of one author, in an order where each
/// comes after everything it depends on (Lamport order).
fn runs(doc: &LoroDoc, from: &VersionVector, to: &VersionVector) -> Result<Vec<IdSpan>> {
    let mut v = Vec::new();
    for (peer, end) in to.iter() {
        let mut at = from.get(peer).copied().unwrap_or(0);
        while at < *end {
            let c = doc.get_change(ID::new(*peer, at)).context("a change of the outbox is not in its document")?;
            let stop = (c.id.counter + c.len as i32).min(*end);
            v.push((c.lamport as i64 + (at - c.id.counter) as i64, *peer, IdSpan::new(*peer, at, stop)));
            at = stop;
        }
    }
    v.sort_by_key(|(lamport, peer, _)| (*lamport, *peer));
    Ok(v.into_iter().map(|(_, _, s)| s).collect())
}

/// The first `n` operations of `runs`.
fn take_ops(runs: &[IdSpan], mut n: usize) -> Vec<IdSpan> {
    let mut out = Vec::new();
    for s in runs {
        if n == 0 {
            break;
        }
        let len = ((s.counter.end - s.counter.start) as usize).min(n);
        out.push(IdSpan::new(s.peer, s.counter.start, s.counter.start + len as i32));
        n -= len;
    }
    out
}

/// The next part of `change` (an update of `doc`) after `from`: its bytes, at most `max` unless one
/// operation alone is bigger, and the version it reaches (`None`: it was the last).
fn next_part(doc: &LoroDoc, change: &[u8], from: Option<VersionVector>, max: usize) -> Result<(Vec<u8>, Option<VersionVector>)> {
    let meta = LoroDoc::decode_import_blob_meta(change, false).context("reading an outbox entry")?;
    let from = from.unwrap_or(meta.partial_start_vv);
    let runs = runs(doc, &from, &meta.partial_end_vv)?;
    let total: usize = runs.iter().map(|s| (s.counter.end - s.counter.start) as usize).sum();
    let export = |n: usize| -> Result<Vec<u8>> { Ok(doc.export(ExportMode::updates_in_range(take_ops(&runs, n)))?) };
    // Every size tried exports it, so a guess that fits and is not too small is good enough.
    let (mut fits, mut over) = (None, total + 1);
    let mut n = total;
    loop {
        let b = export(n)?;
        let len = b.len();
        if len <= max || n <= 1 {
            let done = n == total || n + 1 >= over || len * 2 >= max;
            fits = Some((n, b));
            if done {
                break;
            }
            n = (n * 2).min(over - 1);
        } else {
            over = n;
            let low = fits.as_ref().map_or(0, |(n, _)| *n);
            if low * 2 >= n || low + 1 >= n {
                if low > 0 {
                    break;
                }
            }
            // By proportion, but always closing in.
            let guess = (n as f64 * (max as f64 / len as f64) * 0.9) as usize;
            n = guess.clamp(low + 1, (low + n).div_ceil(2).min(n - 1).max(low + 1));
        }
    }
    let (n, bytes) = fits.expect("the loop ends with a part");
    if n >= total {
        return Ok((bytes, None));
    }
    let mut upto = from;
    for s in take_ops(&runs, n) {
        upto.set_end(ID::new(s.peer, s.counter.end));
    }
    Ok((bytes, Some(upto)))
}

/// One member as the server lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RosterEntry {
    pub member: String,
    pub role: Role,
}

impl Store {
    fn outbox_acked(&self) -> Result<i64> {
        Ok(self.kv_get(KV_OUTBOX_ACKED)?.and_then(|v| String::from_utf8(v).ok()).and_then(|s| s.parse().ok()).unwrap_or(0))
    }

    /// Local changes waiting for the server.
    pub fn sync_outbox_pending(&self) -> Result<OutboxPending> {
        self.require(Action::Read)?;
        let acked = self.outbox_acked()?;
        let (entries, bytes, oldest): (i64, i64, Option<i64>) = self.conn.query_row(
            "SELECT COUNT(*), COALESCE(SUM(length(change)), 0), MIN(created_at) FROM sync_outbox WHERE seq > ?1",
            [acked],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        let max_seq: i64 = self.conn.query_row("SELECT COALESCE(MAX(seq), 0) FROM sync_outbox", [], |r| r.get(0))?;
        Ok(OutboxPending { entries: entries as usize, bytes: bytes as usize, oldest_ms: oldest, max_seq })
    }

    /// The unacknowledged outbox entries, oldest first, as one envelope of at most about
    /// `max_bytes` of changes (always at least one entry; one too big alone goes in parts, see
    /// [`OutboxBatch::part`]). `None`: nothing to send.
    pub fn sync_outbox_batch(&self, max_bytes: usize) -> Result<Option<OutboxBatch>> {
        self.require(Action::Read)?;
        let acked = self.outbox_acked()?;
        self.outbox_batch_from(acked, None, max_bytes)
    }

    /// [`Store::sync_outbox_batch`] as it will be once `sent` is acknowledged, without waiting for it.
    pub fn sync_outbox_batch_after(&self, sent: &OutboxBatch, max_bytes: usize) -> Result<Option<OutboxBatch>> {
        self.require(Action::Read)?;
        match &sent.part {
            Some(p) => self.outbox_batch_from(sent.upto_seq - 1, Some((sent.upto_seq, VersionVector::decode(p)?)), max_bytes),
            None => self.outbox_batch_from(sent.upto_seq, None, max_bytes),
        }
    }

    /// `part`: how much of an entry went already; without it, what [`Store::sync_outbox_part_acked`] wrote down.
    fn outbox_batch_from(&self, acked: i64, part: Option<(i64, VersionVector)>, max_bytes: usize) -> Result<Option<OutboxBatch>> {
        let mut st = self.conn.prepare("SELECT seq, doc_id, change FROM sync_outbox WHERE seq > ?1 ORDER BY seq")?;
        let mut rows = st.query([acked])?;
        let mut docs: Vec<(String, Vec<u8>)> = Vec::new();
        let (mut upto, mut bytes) = (0i64, 0usize);
        while let Some(r) = rows.next()? {
            let change: Vec<u8> = r.get(2)?;
            if !docs.is_empty() && bytes + change.len() > max_bytes {
                break;
            }
            upto = r.get(0)?;
            if docs.is_empty() && change.len() > max_bytes.max(MIN_SPLIT) {
                let doc_id: String = r.get(1)?;
                if let Some(doc) = super::io::load_plain(&self.conn, &doc_id)? {
                    let from = match &part {
                        Some((s, vv)) if *s == upto => Some(vv.clone()),
                        _ => self.outbox_part(upto)?,
                    };
                    let (bytes, part) = next_part(&doc, &change, from, max_bytes.max(MIN_SPLIT))?;
                    let n = bytes.len();
                    let env = envelope(&self.conn, &self.actor.member, &self.actor.device, vec![(doc_id, bytes)])?;
                    return Ok(Some(OutboxBatch { upto_seq: upto, entries: 1, change_bytes: n, envelope: env, part: part.map(|v| v.encode()) }));
                }
            }
            bytes += change.len();
            docs.push((r.get(1)?, change));
        }
        if docs.is_empty() {
            return Ok(None);
        }
        let entries = docs.len();
        let env = envelope(&self.conn, &self.actor.member, &self.actor.device, docs)?;
        Ok(Some(OutboxBatch { upto_seq: upto, entries, change_bytes: bytes, envelope: env, part: None }))
    }

    /// How far entry `seq` went in parts.
    fn outbox_part(&self, seq: i64) -> Result<Option<VersionVector>> {
        let Some(v) = self.kv_get(KV_OUTBOX_PART)? else { return Ok(None) };
        let Some((s, vv)) = v.split_first_chunk::<8>() else { return Ok(None) };
        if i64::from_le_bytes(*s) != seq {
            return Ok(None);
        }
        Ok(VersionVector::decode(vv).ok())
    }

    /// The server stored a part of entry `seq` ([`OutboxBatch::part`]): the next batch goes on after it.
    pub fn sync_outbox_part_acked(&mut self, seq: i64, part: &[u8]) -> Result<()> {
        self.require(Action::LocalDevice)?;
        let mut v = seq.to_le_bytes().to_vec();
        v.extend_from_slice(part);
        self.kv_set(KV_OUTBOX_PART, &v)
    }

    /// Take the notebook out of the cloud: this copy belongs to whoever has it, alone, as if it had never been
    /// published (whatever its role there was). In one transaction: the other members leave, the authorship
    /// of every change goes to the local owner (a notebook published again would be refused by the devices
    /// that join it if it had changes of someone who is not a member) and what the engine remembers
    /// (`local.sync.*`) goes. Conflicts waiting for a person stay: both versions are here, and settling them needs no
    /// server. The other handles of the file must be opened again.
    pub fn sync_unlink(&mut self) -> Result<()> {
        self.require(Action::LocalDevice)?;
        let me = self.actor.member.clone();
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if me != LOCAL_MEMBER {
            tx.execute("DELETE FROM members WHERE member_id <> ?1", [me.as_str()])?;
            let n = tx.execute("UPDATE members SET member_id = ?1, role = 'owner', sign_key = NULL, added_by = NULL, removed_at = NULL", [LOCAL_MEMBER])?;
            if n == 0 {
                tx.execute("INSERT INTO members(member_id, role, added_at) VALUES (?1, 'owner', ?2)", params![LOCAL_MEMBER, now_ms()])?;
            }
            tx.execute("UPDATE crdt_peers SET member = ?1", [LOCAL_MEMBER])?;
        }
        tx.execute("DELETE FROM kv WHERE key LIKE 'local.sync.%'", [])?;
        tx.execute("DELETE FROM quill_shared", [])?;
        crate::history_share::forget(&tx)?;
        super::own::unlink(&tx)?;
        crate::talk::unlink(&tx)?;
        tx.commit()?;
        self.crdt.own = None;
        self.crdt.cache.clear();
        self.actor.member = LOCAL_MEMBER.into();
        self.refresh_role()?;
        Ok(())
    }

    /// The server stored the outbox entries up to `upto_seq`: move the mark and delete the ones the
    /// documents' snapshots already hold.
    pub fn sync_outbox_acked(&mut self, upto_seq: i64) -> Result<()> {
        self.require(Action::LocalDevice)?;
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let acked: i64 = tx
            .query_row("SELECT value FROM kv WHERE key = ?1", [KV_OUTBOX_ACKED], |r| r.get::<_, Vec<u8>>(0))
            .optional()?
            .and_then(|v| String::from_utf8(v).ok())
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        if upto_seq > acked {
            tx.execute("INSERT OR REPLACE INTO kv(key, value) VALUES (?1, ?2)", params![KV_OUTBOX_ACKED, upto_seq.to_string().into_bytes()])?;
            tx.execute("DELETE FROM kv WHERE key = ?1", [KV_OUTBOX_PART])?;
        }
        let mark = upto_seq.max(acked);
        let n = tx.execute(
            "DELETE FROM sync_outbox WHERE seq <= ?1
               AND seq <= COALESCE((SELECT snapshot_seq FROM crdt_docs d WHERE d.doc_id = sync_outbox.doc_id), 0)",
            [mark],
        )?;
        tx.commit()?;
        folio_log::debug("sync: outbox acknowledged", &[("upto", mark.into()), ("trimmed", n.into())]);
        Ok(())
    }

    /// Build the documents of pages that have none yet (bulk imports leave them for later), so
    /// their content reaches the outbox and the other devices. Returns how many were built.
    pub fn sync_build_missing(&mut self) -> Result<usize> {
        self.require(Action::Read)?;
        let missing: Vec<String> = self
            .conn
            .prepare("SELECT p.id FROM pages p WHERE NOT EXISTS (SELECT 1 FROM crdt_docs d WHERE d.doc_id = 'page:' || p.id) ORDER BY p.id")?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let nb_missing: bool = self.conn.query_row("SELECT NOT EXISTS (SELECT 1 FROM crdt_docs WHERE doc_id = 'nb')", [], |r| r.get(0))?;
        let recs: Vec<&str> = super::rec::DOCS.into_iter().filter(|d| super::io::stored_version(&self.conn, d).is_ok_and(|v| v.is_none())).collect();
        if missing.is_empty() && !nb_missing && !super::rec::missing(&self.conn, &recs, &self.crdt.member)? && !super::rec::has_dirty(&self.conn)? && !super::own::pending(&self.conn, &self.crdt)? {
            return Ok(0);
        }
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut done = super::flush(&tx, &mut self.crdt)?;
        let mut built = 0;
        let mut ids: Vec<String> = Vec::new();
        if nb_missing {
            ids.push(super::nb::DOC.to_string());
        }
        ids.extend(recs.iter().map(|d| d.to_string()));
        ids.extend(missing.iter().map(|p| super::page::doc_id(p)));
        for id in ids {
            if done.iter().any(|l| l.id == id) {
                continue;
            }
            let Some(l) = super::ensure(&tx, &mut self.crdt, &id)? else { continue };
            built += 1;
            let more = if id.starts_with("page:") { ext_ids(&l.doc) } else { Vec::new() };
            done.push(l);
            for eid in more {
                if done.iter().any(|x| x.id == eid) {
                    continue;
                }
                if let Some(e) = super::ensure(&tx, &mut self.crdt, &eid)? {
                    done.push(e);
                }
            }
        }
        tx.commit()?;
        self.crdt.install(done);
        if built > 0 {
            folio_log::info("sync: documents built for unbuilt pages", &[("docs", built.into())]);
        }
        Ok(built)
    }

    /// The whole notebook as one envelope (every document, built if needed) and the outbox seq it
    /// covers: the first snapshot of a notebook going to the cloud, and later snapshots.
    pub fn sync_snapshot(&mut self) -> Result<(Vec<u8>, i64)> {
        self.require(Action::Read)?;
        let env = self.crdt_export_all()?;
        let max_seq: i64 = self.conn.query_row("SELECT COALESCE(MAX(seq), 0) FROM sync_outbox", [], |r| r.get(0))?;
        Ok((env, max_seq))
    }

    /// Make the members table say what the notebook's roster says (the sync engine checks the owner's
    /// signature first, `folio_cloud_proto::roster`). `me`: this device's account. Returns whether anything
    /// changed. A roster without exactly one owner is refused.
    pub fn sync_apply_roster(&mut self, me: &str, roster: &[RosterEntry]) -> Result<bool> {
        self.require(Action::LocalDevice)?;
        if me.is_empty() || roster.iter().any(|e| e.member.is_empty() || e.member == LOCAL_MEMBER) {
            bail!("roster member ids must be account ids");
        }
        if roster.iter().filter(|e| e.role == Role::Owner).count() != 1 {
            bail!("a roster has exactly one owner");
        }
        let wanted: HashSet<&str> = roster.iter().map(|e| e.member.as_str()).collect();
        if wanted.len() != roster.len() {
            bail!("a member is listed twice in the roster");
        }
        let actor = self.actor.clone();
        let now = now_ms();
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let before: Vec<(String, String, Option<i64>)> = tx
            .prepare("SELECT member_id, role, removed_at FROM members ORDER BY member_id")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let has_me = before.iter().any(|(m, _, _)| m == me);
        let local_active = before.iter().any(|(m, _, r)| m == LOCAL_MEMBER && r.is_none());
        let mut renamed = false;
        if !has_me && local_active {
            tx.execute("UPDATE members SET member_id = ?1 WHERE member_id = ?2", params![me, LOCAL_MEMBER])?;
            tx.execute("UPDATE crdt_peers SET member = ?1 WHERE member = ?2", params![me, LOCAL_MEMBER])?;
            // The settings of the notebook are this account's from now on (`rec.rs`).
            tx.execute("INSERT OR IGNORE INTO crdt_dirty_recs(kind, id) VALUES ('pref', ?1)", [super::rec::KV_PREFS])?;
            renamed = true;
        }
        // Everyone not listed is removed first, so the owner can move without two owners at once.
        let listed: Vec<String> = roster.iter().map(|e| e.member.clone()).collect();
        let active: Vec<String> = tx
            .prepare("SELECT member_id FROM members WHERE removed_at IS NULL")?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        for m in active.iter().filter(|m| !listed.contains(m)) {
            tx.execute("UPDATE members SET removed_at = ?2 WHERE member_id = ?1", params![m, now])?;
        }
        for e in roster.iter().filter(|e| e.role != Role::Owner).chain(roster.iter().filter(|e| e.role == Role::Owner)) {
            tx.execute(
                "INSERT INTO members(member_id, role, name, sign_key, added_by, added_at, removed_at) VALUES (?1, ?2, NULL, NULL, 'cloud', ?3, NULL)
                 ON CONFLICT(member_id) DO UPDATE SET role = excluded.role, removed_at = NULL",
                params![e.member, e.role.as_str(), now],
            )?;
        }
        let owners: i64 = tx.query_row("SELECT COUNT(*) FROM members WHERE role = 'owner' AND removed_at IS NULL", [], |r| r.get(0))?;
        if owners != 1 {
            bail!("the roster would leave {owners} owners");
        }
        let after: Vec<(String, String, Option<i64>)> = tx
            .prepare("SELECT member_id, role, removed_at FROM members ORDER BY member_id")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let changed = renamed
            || before.len() != after.len()
            || before.iter().zip(&after).any(|(a, b)| a.0 != b.0 || a.1 != b.1 || a.2.is_some() != b.2.is_some());
        if changed {
            log_op(&tx, &actor, None, None, "member.sync", Some(&serde_json::json!({ "members": roster.len(), "renamed_local": renamed }).to_string()))?;
        }
        // This handle now acts as the account: so does every later handle opened with the default
        // member (`Store::open*`, `KV_SYNC_MEMBER`).
        if actor.member == me || (renamed && actor.member == LOCAL_MEMBER) {
            tx.execute("INSERT OR REPLACE INTO kv(key, value) VALUES (?1, ?2)", params![KV_SYNC_MEMBER, me.as_bytes()])?;
        }
        tx.commit()?;
        if renamed && self.actor.member == LOCAL_MEMBER {
            self.actor.member = me.to_string();
            self.crdt.member = me.to_string();
        }
        self.refresh_role()?;
        Ok(changed)
    }

    /// Whether this notebook's meeting recordings go to its other devices: «Subir el audio de las reuniones»
    /// ([`crate::KEY_MEETING_AUDIO`] of the notebook's settings), off unless the person turned it on
    /// (docs/PLAN_FOLIO_CLOUD.md, 6.6). When it changes, the engine looks for attachments again.
    pub fn sync_meeting_audio(&self) -> Result<bool> {
        let v = self.kv_get(super::rec::KV_PREFS)?.and_then(|b| serde_json::from_slice::<Value>(&b).ok());
        Ok(v.is_some_and(|v| v.get(KEY_MEETING_AUDIO).and_then(Value::as_bool) == Some(true)))
    }

    /// Hashes of the attachments the notebook's blocks and pages point at (`attachments/<sha256>…` anywhere
    /// in a block's text, also inside the blocks, rows or cards its JSON holds, or in any string of a
    /// block's or page's `extra`) that its devices share: this one sends those it has and asks for those it
    /// lacks. A meeting's recording (`url` of a `meeting_note`, on the page or inside another block; a
    /// trimmed one replaces it there) is not among them ([`Store::sync_meeting_audio`]) unless
    /// another block uses it too.
    pub fn sync_attachments_referenced(&self) -> Result<Vec<String>> {
        self.require(Action::Read)?;
        self.attachments_mentioned(self.sync_meeting_audio()?)
    }

    /// Hashes of every attachment something here still uses, recordings and the trash included: what the cloud
    /// has to keep.
    pub fn sync_attachments_used(&self) -> Result<Vec<String>> {
        self.require(Action::Read)?;
        let mut v = self.attachments_mentioned(true)?;
        v.extend(self.conn.prepare("SELECT DISTINCT hash FROM attachment_refs")?.query_map([], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?);
        v.sort();
        v.dedup();
        Ok(v)
    }

    /// Of them, the recordings of meetings that nothing else uses.
    pub fn sync_attachments_recordings(&self) -> Result<Vec<String>> {
        self.require(Action::Read)?;
        let other: HashSet<String> = self.attachments_mentioned(false)?.into_iter().collect();
        Ok(self.attachments_mentioned(true)?.into_iter().filter(|h| !other.contains(h)).collect())
    }

    pub(crate) fn attachments_mentioned(&self, recordings: bool) -> Result<Vec<String>> {
        let mut out = HashSet::new();
        let mut st = self.conn.prepare("SELECT text, extra, kind FROM blocks UNION ALL SELECT coalesce(emoji, ''), extra, '' FROM pages UNION ALL SELECT body, NULL, '' FROM templates")?;
        let mut rows = st.query([])?;
        while let Some(r) = rows.next()? {
            mentioned_in_text(r.get_ref(0)?.as_str()?, recordings, &mut out);
            let Some(extra) = r.get_ref(1)?.as_str_or_null()?.filter(|e| e.contains(ATTACHMENTS)) else { continue };
            if let Ok(mut v) = serde_json::from_str::<Value>(extra) {
                if !recordings && r.get_ref(2)?.as_str()? == MEETING {
                    if let Some(m) = v.as_object_mut() {
                        m.remove("url");
                    }
                }
                mentioned_in(&v, recordings, &mut out);
            }
        }
        let mut v: Vec<String> = out.into_iter().collect();
        v.sort();
        Ok(v)
    }

    /// Keep an attachment that arrived from another device (its block already points at it). Not
    /// an edit: a reader's device keeps the attachments it is shown too.
    pub fn sync_put_attachment(&mut self, bytes: &[u8], original_name: Option<&str>, mime: Option<&str>) -> Result<crate::AttachmentInfo> {
        self.require(Action::LocalDevice)?;
        self.add_attachment_bytes_unchecked(bytes, original_name, mime)
    }

    /// Part `n` of an attachment, `len` bytes from `n * part`: what is too big for one object of the cloud.
    pub fn sync_attachment_part(&self, hash: &str, n: u64, part: u64, len: usize) -> Result<Vec<u8>> {
        use std::io::{Read, Seek};
        self.require(Action::Read)?;
        let mut r = self.open_attachment_seekable(hash)?;
        r.seek(std::io::SeekFrom::Start(n * part))?;
        let mut v = vec![0; len];
        r.read_exact(&mut v)?;
        Ok(v)
    }

    /// Keep a part that arrived until the attachment is whole ([`Store::sync_join_parts`]). In an encrypted
    /// notebook it is written encrypted, as the attachment will be.
    pub fn sync_put_part(&mut self, hash: &str, n: u64, bytes: &[u8]) -> Result<()> {
        self.require(Action::LocalDevice)?;
        self.put_part(hash, n, bytes)
    }

    /// Whether that part is here, from this time or an earlier one.
    pub fn sync_has_part(&self, hash: &str, n: u64) -> Result<bool> {
        self.require(Action::Read)?;
        Ok(crate::fs::is_file(&self.part_path(hash, n)?))
    }

    /// The attachment whose `count` parts are here, if its content is what `hash` says. Its parts are removed
    /// unless it could not be written (no space).
    pub fn sync_join_parts(&mut self, hash: &str, count: u64, original_name: Option<&str>, mime: Option<&str>) -> Result<bool> {
        self.require(Action::LocalDevice)?;
        self.join_parts(hash, count, original_name, mime)
    }
}

/// «Subir el audio de las reuniones» in the notebook's settings (kv `settings.notebook`).
pub const KEY_MEETING_AUDIO: &str = "meetingAudio";

#[cfg(test)]
mod tests {
    use crate::roles::Role;
    use crate::{RosterEntry, Store, StoreOptions, Synchronous};
    use folio_core::Block;

    fn store(dir: &tempfile::TempDir, name: &str, member: &str) -> Store {
        let o = StoreOptions { synchronous: Synchronous::Off, device: Some(name.into()), member: member.into(), ..Default::default() };
        Store::create(dir.path().join(format!("{name}.db")), o).unwrap()
    }

    fn roster(v: &[(&str, Role)]) -> Vec<RosterEntry> {
        v.iter().map(|(m, r)| RosterEntry { member: m.to_string(), role: *r }).collect()
    }

    #[test]
    fn outbox_batches_ack_and_trim() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = store(&dir, "a", crate::LOCAL_MEMBER);
        let page = a.create_page(None, "P").unwrap().id;
        a.update_block_text(&page, &format!("{page}_b0"), "hello").unwrap();
        let p = a.sync_outbox_pending().unwrap();
        assert!(p.entries >= 2, "{p:?}");
        let b1 = a.sync_outbox_batch(1 << 20).unwrap().unwrap();
        assert_eq!(b1.entries, p.entries);
        // Small limit: one entry at a time.
        let one = a.sync_outbox_batch(1).unwrap().unwrap();
        assert_eq!(one.entries, 1);
        // Another store takes the envelope as any export.
        let mut b = store(&dir, "b", crate::LOCAL_MEMBER);
        let rep = b.crdt_import(&b1.envelope).unwrap();
        assert!(rep.rejected.is_empty());
        assert!(rep.tree, "a new page is a tree change");
        assert_eq!(rep.pages.iter().cloned().collect::<Vec<_>>(), vec![page.clone()]);
        assert_eq!(b.load_blocks(&page).unwrap()[0].text, "hello");
        assert_eq!(crate::crdt_envelope_sender(&b1.envelope).unwrap(), (crate::LOCAL_MEMBER.to_string(), "a".to_string()));
        a.sync_outbox_acked(b1.upto_seq).unwrap();
        assert_eq!(a.sync_outbox_pending().unwrap().entries, 0);
        assert!(a.sync_outbox_batch(1 << 20).unwrap().is_none());
        // The document still loads (entries the snapshot does not hold were kept) and edits go on.
        a.update_block_text(&page, &format!("{page}_b0"), "hello world").unwrap();
        let b2 = a.sync_outbox_batch(1 << 20).unwrap().unwrap();
        assert_eq!(b2.entries, 1);
        let rep = b.crdt_import(&b2.envelope).unwrap();
        assert_eq!(b.load_blocks(&page).unwrap()[0].text, "hello world");
        assert!(!rep.tree, "typing is not a tree change");
        assert!(rep.pages.contains(&page));
        // The same changes again: nothing to read again.
        let rep = b.crdt_import(&b2.envelope).unwrap();
        assert!(rep.pages.is_empty() && !rep.tree, "{rep:?}");
        assert!(a.check_crdt_consistency().unwrap().is_empty());
    }

    #[test]
    fn roster_renames_local_and_follows_the_server() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = store(&dir, "a", crate::LOCAL_MEMBER);
        a.create_page(None, "P").unwrap();
        assert!(a.sync_apply_roster("acc-a", &roster(&[("acc-a", Role::Owner), ("acc-b", Role::Editor), ("acc-r", Role::Reader)])).unwrap());
        assert_eq!(a.actor().member, "acc-a");
        assert_eq!(a.role(), Some(Role::Owner));
        assert!(a.member(crate::LOCAL_MEMBER).unwrap().is_none());
        assert_eq!(a.member("acc-r").unwrap().unwrap().role, Role::Reader);
        // The same roster again changes nothing.
        assert!(!a.sync_apply_roster("acc-a", &roster(&[("acc-a", Role::Owner), ("acc-b", Role::Editor), ("acc-r", Role::Reader)])).unwrap());
        // A member dropped, another promoted; ownership moves.
        a.sync_apply_roster("acc-a", &roster(&[("acc-a", Role::Editor), ("acc-b", Role::Owner)])).unwrap();
        assert_eq!(a.role(), Some(Role::Editor));
        assert!(a.member("acc-r").unwrap().unwrap().removed_at.is_some());
        // Refused: no owner, two owners, the local id.
        assert!(a.sync_apply_roster("acc-a", &roster(&[("acc-a", Role::Editor)])).is_err());
        assert!(a.sync_apply_roster("acc-a", &roster(&[("acc-a", Role::Owner), ("acc-b", Role::Owner)])).is_err());
        assert!(a.sync_apply_roster("acc-a", &roster(&[("local", Role::Owner)])).is_err());
        // A fresh store opened as a reader account: it may not edit.
        let mut r = store(&dir, "r", "acc-r");
        r.sync_apply_roster("acc-r", &roster(&[("acc-a", Role::Owner), ("acc-r", Role::Reader)])).unwrap();
        assert_eq!(r.role(), Some(Role::Reader));
        assert!(r.create_page(None, "no").is_err());
    }

    /// After the first roster, a handle opened with the default member acts as the account (the app
    /// opens its writer and readers that way); a restored copy keeps acting as it but loses the link.
    #[test]
    fn published_notebook_reopens_as_the_account() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("p.db");
        let opts = || StoreOptions { synchronous: Synchronous::Off, ..Default::default() };
        let mut a = Store::create(&path, opts()).unwrap();
        a.create_page(None, "P").unwrap();
        assert_eq!(a.kv_get(crate::KV_SYNC_MEMBER).unwrap(), None);
        a.sync_apply_roster("acc-a", &roster(&[("acc-a", Role::Owner)])).unwrap();
        a.kv_set("local.sync.notebook", b"nb-1").unwrap();
        a.kv_set("local.sync.cursor", b"7").unwrap();
        assert_eq!(a.kv_get(crate::KV_SYNC_MEMBER).unwrap().as_deref(), Some(&b"acc-a"[..]));
        let device = a.actor().device;
        drop(a);
        let mut b = Store::open(&path, opts()).unwrap();
        assert_eq!(b.actor().member, "acc-a");
        assert_eq!(b.actor().device, device, "one device id per file");
        assert_eq!(b.role(), Some(Role::Owner));
        b.create_page(None, "still editable").unwrap();
        // Another explicit member is not overridden.
        drop(b);
        let r = Store::open(&path, StoreOptions { member: "acc-r".into(), ..opts() }).unwrap();
        assert_eq!(r.actor().member, "acc-r");
        assert_eq!(r.role(), None);
        drop(r);
        // A restore (the marker `backup.rs` leaves): new device, no cloud link, same member.
        std::fs::File::create(crate::store::new_device_marker(&path)).unwrap();
        let c = Store::open(&path, opts()).unwrap();
        assert_ne!(c.actor().device, device);
        assert_eq!(c.kv_get("local.sync.notebook").unwrap(), None);
        assert_eq!(c.kv_get("local.sync.cursor").unwrap(), None);
        assert_eq!(c.actor().member, "acc-a");
        assert_eq!(c.role(), Some(Role::Owner));
    }

    /// Unlinked, the copy is its holder's alone: even a reader's, with every change theirs, conflicts still to
    /// settle and nothing left of the link.
    #[test]
    fn unlinking_makes_the_notebook_local_again() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = store(&dir, "a", crate::LOCAL_MEMBER);
        let page = a.create_page(None, "P").unwrap().id;
        let b0 = format!("{page}_b0");
        a.sync_apply_roster("acc-a", &roster(&[("acc-a", Role::Owner), ("acc-b", Role::Editor)])).unwrap();
        let mut b = store(&dir, "b", "acc-b");
        b.sync_apply_roster("acc-b", &roster(&[("acc-a", Role::Owner), ("acc-b", Role::Editor)])).unwrap();
        b.crdt_import(&a.crdt_export_all().unwrap()).unwrap();
        a.delete_block(&page, &b0).unwrap();
        b.update_block_text(&page, &b0, "still here").unwrap();
        b.crdt_import(&a.crdt_export_all().unwrap()).unwrap();
        assert_eq!(b.crdt_conflicts().unwrap().len(), 1);
        b.sync_apply_roster("acc-b", &roster(&[("acc-a", Role::Owner), ("acc-b", Role::Reader)])).unwrap();
        b.kv_set("local.sync.notebook", b"nb-1").unwrap();
        assert!(b.create_page(None, "no").is_err());

        b.sync_unlink().unwrap();
        assert_eq!(b.actor().member, crate::LOCAL_MEMBER);
        assert_eq!(b.role(), Some(Role::Owner));
        assert!(b.member("acc-a").unwrap().is_none() && b.member("acc-b").unwrap().is_none());
        assert_eq!(b.kv_get("local.sync.notebook").unwrap(), None);
        assert_eq!(b.kv_get(crate::KV_SYNC_MEMBER).unwrap(), None);
        let others: i64 = b.conn.query_row("SELECT COUNT(*) FROM crdt_peers WHERE member <> 'local'", [], |r| r.get(0)).unwrap();
        assert_eq!(others, 0);
        let c = b.crdt_conflicts().unwrap();
        assert!(b.resolve_conflict(c[0].id, crate::Resolution::Keep).unwrap());
        assert_eq!(b.load_blocks(&page).unwrap()[0].text, "still here");
        assert!(b.check_crdt_consistency().unwrap().is_empty());
        // Again, and on a notebook that never was in the cloud: nothing happens.
        b.sync_unlink().unwrap();
        assert_eq!(b.role(), Some(Role::Owner));
        // Published again by someone else.
        assert!(b.sync_apply_roster("acc-c", &roster(&[("acc-c", Role::Owner)])).unwrap());
        assert_eq!(b.actor().member, "acc-c");
    }

    /// A handle acting as another member than the roster's `me` leaves the mark alone.
    #[test]
    fn roster_mark_only_for_this_handles_member() {
        let dir = tempfile::tempdir().unwrap();
        let mut r = store(&dir, "r", "acc-r");
        r.sync_apply_roster("acc-x", &roster(&[("acc-a", Role::Owner), ("acc-r", Role::Reader)])).unwrap();
        assert_eq!(r.kv_get(crate::KV_SYNC_MEMBER).unwrap(), None);
    }

    #[test]
    fn unbuilt_pages_are_built_for_sync() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = store(&dir, "a", crate::LOCAL_MEMBER);
        a.create_page(None, "first").unwrap();
        let pages = vec![crate::NewPage {
            id: "bulk1".into(),
            parent: None,
            title: "Bulk".into(),
            emoji: None,
            extra: Default::default(),
            blocks: vec![Block { id: "bb1".into(), kind: "paragraph".into(), text: "imported".into(), depth: 0, checked: None, extra: Default::default() }],
            attachment_refs: Vec::new(),
        }];
        a.insert_pages(&pages, &|| false).unwrap();
        assert!(!a.crdt_doc_ids().unwrap().contains(&"page:bulk1".to_string()));
        assert_eq!(a.sync_build_missing().unwrap(), 1);
        assert!(a.crdt_doc_ids().unwrap().contains(&"page:bulk1".to_string()));
        assert_eq!(a.sync_build_missing().unwrap(), 0);
        let mut b = store(&dir, "b", crate::LOCAL_MEMBER);
        b.crdt_import(&a.sync_outbox_batch(1 << 24).unwrap().unwrap().envelope).unwrap();
        assert_eq!(b.load_blocks("bulk1").unwrap()[0].text, "imported");
    }

    /// Text zstd and Loro cannot shrink much, with marks and characters of several bytes.
    fn prose(n: usize, seed: u64) -> String {
        let mut x = seed | 1;
        let mut s = String::with_capacity(n + 8);
        while s.len() < n {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            match x % 23 {
                0 => s.push_str(" ñ"),
                1 => s.push_str(" 𝄞"),
                2 => s.push_str(" **b** "),
                _ => s.push(char::from(b'a' + (x >> 32) as u8 % 26)),
            }
        }
        s
    }

    /// Send everything waiting in `a` to `b`, in batches of `max`. Returns how many there were.
    fn drain(a: &mut Store, b: &mut Store, max: usize) -> usize {
        let mut n = 0;
        while let Some(batch) = a.sync_outbox_batch(max).unwrap() {
            assert!(batch.change_bytes <= max.max(super::MIN_SPLIT), "{} bytes", batch.change_bytes);
            let rep = b.crdt_import(&batch.envelope).unwrap();
            assert!(rep.rejected.is_empty() && !rep.pending, "{rep:?}");
            match &batch.part {
                Some(p) => a.sync_outbox_part_acked(batch.upto_seq, p).unwrap(),
                None => a.sync_outbox_acked(batch.upto_seq).unwrap(),
            }
            n += 1;
        }
        n
    }

    fn same(a: &Store, b: &Store, page: &str) {
        assert_eq!(a.crdt_digest().unwrap(), b.crdt_digest().unwrap());
        assert_eq!(a.load_blocks(page).unwrap(), b.load_blocks(page).unwrap());
        assert!(b.check_crdt_consistency().unwrap().is_empty());
        assert!(b.crdt_conflicts().unwrap().is_empty());
    }

    /// One long text, many blocks, and edits after them: in parts, with the sender closed between two of them
    /// and a part sent twice.
    #[test]
    fn a_change_over_the_limit_goes_in_parts() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = store(&dir, "a", crate::LOCAL_MEMBER);
        let mut b = store(&dir, "b", crate::LOCAL_MEMBER);
        let page = a.create_page(None, "P").unwrap().id;
        let b0 = format!("{page}_b0");
        let long = prose(500_000, 7);
        a.update_block_text(&page, &b0, &long).unwrap();
        let blocks: Vec<Block> = (0..1500)
            .map(|i| Block { id: format!("k{i}"), kind: "paragraph".into(), text: prose(200, i + 1), depth: 0, checked: None, extra: Default::default() })
            .collect();
        let big = crate::NewPage { id: "bulk".into(), parent: None, title: "Bulk".into(), emoji: None, extra: Default::default(), blocks, attachment_refs: Vec::new() };
        a.insert_pages(&[big], &|| false).unwrap();
        a.sync_build_missing().unwrap();
        a.update_block_text(&page, &b0, &format!("{long} and the end")).unwrap();
        a.update_block_text("bulk", "k3", "edited after").unwrap();
        // The first big part goes twice (its ack was lost), then the sender is opened again.
        let mut parts = 0;
        loop {
            let batch = a.sync_outbox_batch(100_000).unwrap().unwrap();
            b.crdt_import(&batch.envelope).unwrap();
            let Some(p) = &batch.part else {
                a.sync_outbox_acked(batch.upto_seq).unwrap();
                continue;
            };
            assert_eq!(a.sync_outbox_batch(100_000).unwrap().unwrap().envelope.len(), batch.envelope.len(), "the same part until its ack");
            b.crdt_import(&batch.envelope).unwrap();
            a.sync_outbox_part_acked(batch.upto_seq, p).unwrap();
            parts += 1;
            if parts == 2 {
                break;
            }
        }
        drop(a);
        let o = StoreOptions { synchronous: Synchronous::Off, device: Some("a".into()), member: crate::LOCAL_MEMBER.into(), ..Default::default() };
        let mut a = Store::open(dir.path().join("a.db"), o).unwrap();
        assert!(drain(&mut a, &mut b, 100_000) > 3);
        same(&a, &b, &page);
        same(&a, &b, "bulk");
        assert_eq!(a.kv_get(super::KV_OUTBOX_PART).unwrap(), None);
        // Going on from there, both ways.
        b.update_block_text("bulk", "k9", "from b").unwrap();
        drain(&mut b, &mut a, 1 << 20);
        same(&a, &b, "bulk");
    }

    /// Cut at every single operation, in documents with marks, moves, deletions, JSON and two authors: nothing
    /// waits for something later, and the end is the same.
    #[test]
    fn parts_may_end_at_any_operation() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = store(&dir, "a", crate::LOCAL_MEMBER);
        let mut b = store(&dir, "b", crate::LOCAL_MEMBER);
        let page = a.create_page(None, "P").unwrap().id;
        let b0 = format!("{page}_b0");
        a.update_block_text(&page, &b0, "a **bold _both_** and `code` [link](https://x.test) ñ𝄞").unwrap();
        a.insert_block(&page, Some(&b0), None, &Block { id: "t".into(), kind: "task".into(), text: r#"{"title":"do **it**","subtasks":[{"id":"s1","title":"one"}]}"#.into(), depth: 0, checked: None, extra: Default::default() }).unwrap();
        b.crdt_import(&a.crdt_export_all().unwrap()).unwrap();
        b.update_block_text(&page, &b0, "a **bold _both_** and more ==marks== here").unwrap();
        a.crdt_import(&b.crdt_export_all().unwrap()).unwrap();
        a.update_block_text(&page, &b0, "**all bold now** and more").unwrap();
        a.insert_block(&page, None, None, &Block { id: "z".into(), kind: "bulleted_list".into(), text: "~~z~~".into(), depth: 1, checked: None, extra: Default::default() }).unwrap();
        a.delete_block(&page, "t").unwrap();
        for id in a.crdt_doc_ids().unwrap() {
            let doc = crate::crdt::io::load_plain(&a.conn, &id).unwrap().unwrap();
            let all = doc.export(loro::ExportMode::all_updates()).unwrap();
            let runs = super::runs(&doc, &Default::default(), &doc.oplog_vv()).unwrap();
            let total: usize = runs.iter().map(|s| (s.counter.end - s.counter.start) as usize).sum();
            assert!(total > 0);
            let step = crate::crdt::io::new_doc();
            let mut from = None;
            let mut n = 0;
            loop {
                // A limit nothing fits in: one operation each time.
                let (bytes, next) = super::next_part(&doc, &all, from, 1).unwrap();
                let st = step.import(&bytes).unwrap();
                assert!(st.pending.is_none(), "{id}: operation {n} waits for a later one");
                let _ = step.get_deep_value();
                n += 1;
                from = next;
                if from.is_none() {
                    break;
                }
            }
            assert_eq!(n, total);
            assert_eq!(step.get_deep_value(), doc.get_deep_value());
            assert_eq!(step.oplog_vv(), doc.oplog_vv());
            for cut in 1..total {
                let half = crate::crdt::io::new_doc();
                let first = doc.export(loro::ExportMode::updates_in_range(super::take_ops(&runs, cut))).unwrap();
                assert!(half.import(&first).unwrap().pending.is_none());
                if id.starts_with("page:") {
                    let _ = crate::crdt::page::PageView::read(&half);
                }
                half.import(&all).unwrap();
                assert_eq!(half.get_deep_value(), doc.get_deep_value(), "{id} cut at {cut}");
            }
        }
    }

    /// A big attachment goes and comes in parts; what is not what its hash says is not kept.
    #[test]
    fn an_attachment_in_parts() {
        let dir = tempfile::tempdir().unwrap();
        let content: Vec<u8> = (0..250_000u32).map(|i| (i * 7 / 3) as u8).collect();
        let part = 100_000u64;
        let mut a = store(&dir, "a", crate::LOCAL_MEMBER);
        let info = a.add_attachment_bytes(&content, Some("m.wav"), Some("audio/wav")).unwrap();
        let pass = uuid::Uuid::new_v4().to_string();
        let o = || StoreOptions { synchronous: Synchronous::Off, ..Default::default() };
        let locked = Store::create_encrypted_with(dir.path().join("e.db"), o(), &pass, crate::KdfParams::insecure_fast_for_tests()).unwrap();
        for mut b in [store(&dir, "b", crate::LOCAL_MEMBER), locked] {
            for n in 0..3u64 {
                let len = part.min(info.size - n * part) as usize;
                let p = a.sync_attachment_part(&info.hash, n, part, len).unwrap();
                assert!(!b.sync_has_part(&info.hash, n).unwrap());
                b.sync_put_part(&info.hash, n, &p).unwrap();
                assert!(b.sync_has_part(&info.hash, n).unwrap());
                if b.is_encrypted() {
                    let raw = std::fs::read(b.part_path(&info.hash, n).unwrap()).unwrap();
                    assert!(!raw.windows(64).any(|w| w == &p[..64]), "a part in the clear");
                }
            }
            assert!(b.sync_join_parts(&info.hash, 3, Some("m.wav"), Some("audio/wav")).unwrap());
            assert_eq!(b.read_attachment(&info.hash).unwrap(), content);
            assert!((0..3).all(|n| !b.sync_has_part(&info.hash, n).unwrap()));
            // Another content under that name.
            let other = "ab".repeat(32);
            b.sync_put_part(&other, 0, b"not it").unwrap();
            assert!(!b.sync_join_parts(&other, 1, None, None).unwrap());
            assert!(b.attachment_info(&other).unwrap().is_none() && !b.sync_has_part(&other, 0).unwrap());
            assert!(b.sync_put_part("../x", 0, b"").is_err());
        }
    }

    /// What was made and deleted before it was sent goes in one batch with several changes of the page.
    #[test]
    fn a_batch_with_a_block_made_and_deleted() {
        let dir = tempfile::tempdir().unwrap();
        for seen in [false, true] {
            let mut a = store(&dir, &format!("a{seen}"), crate::LOCAL_MEMBER);
            let mut b = store(&dir, &format!("b{seen}"), crate::LOCAL_MEMBER);
            let page = a.create_page(None, "P").unwrap().id;
            let block = |id: &str| Block { id: id.into(), kind: "paragraph".into(), text: "x".into(), depth: 0, checked: None, extra: Default::default() };
            a.insert_block(&page, None, None, &block("m")).unwrap();
            if seen {
                b.crdt_import(&a.crdt_export_all().unwrap()).unwrap();
            }
            a.insert_block(&page, None, None, &block("n")).unwrap();
            a.delete_block(&page, "m").unwrap();
            a.create_page(None, "Q").unwrap();
            let batch = a.sync_outbox_batch(1 << 20).unwrap().unwrap();
            assert_eq!(batch.entries, a.sync_outbox_pending().unwrap().entries);
            b.crdt_import(&batch.envelope).unwrap();
            assert_eq!(b.load_blocks(&page).unwrap(), a.load_blocks(&page).unwrap());
            for p in a.page_tree().unwrap() {
                assert_eq!(b.load_blocks(&p.meta.id).unwrap(), a.load_blocks(&p.meta.id).unwrap());
            }
        }
    }

    /// What came from another device has no reference row here: the cleanup keeps it while a block shows it.
    #[test]
    fn the_cleanup_keeps_what_another_device_sent() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = store(&dir, "a", crate::LOCAL_MEMBER);
        let page = a.create_page(None, "P").unwrap().id;
        let image = a.add_attachment_bytes(b"picture", Some("i.png"), Some("image/png")).unwrap();
        let mut extra = serde_json::Map::new();
        extra.insert("url".into(), image.v1_relative_path().into());
        a.insert_block(&page, None, None, &Block { id: "m".into(), kind: "meeting_note".into(), text: String::new(), depth: 0, checked: None, extra: extra.into_iter().collect() }).unwrap();
        a.add_attachment_ref(&image.hash, &page, "m").unwrap();
        let mut b = store(&dir, "b", crate::LOCAL_MEMBER);
        b.crdt_import(&a.crdt_export_all().unwrap()).unwrap();
        b.sync_put_attachment(b"picture", Some("i.png"), Some("image/png")).unwrap();
        let loose = b.sync_put_attachment(b"nobody shows it", None, None).unwrap();
        let later = crate::store::now_ms() + 1000;
        b.gc_attachments_at(later, std::time::Duration::ZERO).unwrap();
        assert!(b.attachment_info(&image.hash).unwrap().is_some(), "a block shows it");
        assert!(b.attachment_info(&loose.hash).unwrap().is_none());
    }

    /// A meeting's recording stays on its device; anything else, and a recording another block uses, does not.
    #[test]
    fn recordings_are_not_shared() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = store(&dir, "a", crate::LOCAL_MEMBER);
        let page = a.create_page(None, "P").unwrap().id;
        let audio = a.add_attachment_bytes(b"RIFF synthetic", Some("m.wav"), Some("audio/wav")).unwrap();
        let image = a.add_attachment_bytes(b"picture", Some("i.png"), Some("image/png")).unwrap();
        let mut extra = serde_json::Map::new();
        extra.insert("url".into(), audio.v1_relative_path().into());
        extra.insert("other".into(), serde_json::json!({ "shot": image.v1_relative_path() }));
        a.insert_block(&page, None, None, &Block { id: "m".into(), kind: "meeting_note".into(), text: "Speaker 1: hello".into(), depth: 0, checked: None, extra: extra.clone().into_iter().collect() }).unwrap();
        assert_eq!(a.sync_attachments_referenced().unwrap(), vec![image.hash.clone()]);
        // Until the person says so for the notebook.
        let mut said = vec![audio.hash.clone(), image.hash.clone()];
        said.sort();
        for (v, want) in [(serde_json::json!({ "meetingAudio": true }), said), (serde_json::json!({ "meetingAudio": false }), vec![image.hash.clone()])] {
            a.kv_set("settings.notebook", v.to_string().as_bytes()).unwrap();
            assert_eq!(a.sync_attachments_referenced().unwrap(), want);
        }
        extra.remove("other");
        a.insert_block(&page, None, None, &Block { id: "f".into(), kind: "audio".into(), text: String::new(), depth: 0, checked: None, extra: extra.into_iter().collect() }).unwrap();
        let mut both = vec![audio.hash, image.hash];
        both.sort();
        assert_eq!(a.sync_attachments_referenced().unwrap(), both);
    }

    /// Blocks inside a block (columns), rows of a database: their attachments go too, a meeting's recording does not.
    #[test]
    fn attachments_inside_a_block_are_shared() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = store(&dir, "a", crate::LOCAL_MEMBER);
        let page = a.create_page(None, "P").unwrap().id;
        let mut add = |name: &str| a.add_attachment_bytes(name.as_bytes(), Some(name), None).unwrap();
        let (image, audio, file, deep, link) = (add("i.png"), add("m.wav"), add("f.pdf"), add("d.png"), add("l.png"));
        let inner = serde_json::json!({ "columns": [{ "blocks": [{ "id": "d", "type": "image", "text": deep.v1_relative_path() }] }] }).to_string();
        let columns = serde_json::json!({ "columns": [{ "blocks": [
            { "id": "i", "type": "image", "text": image.v1_relative_path() },
            { "id": "m", "type": "meeting_note", "text": "Speaker 1: hello", "url": audio.v1_relative_path() },
            { "id": "c", "type": "column_list", "text": inner },
        ] }] });
        let rows = serde_json::json!({ "rows": [{ "values": { "p": [format!("[f.pdf]({})", file.v1_relative_path())] } }] });
        let foreign = format!("![x]({}) https://example.test/attachments/{}.png", link.v1_relative_path(), "0".repeat(64));
        for (id, kind, text) in [("cl", "column_list", columns.to_string()), ("db", "database", rows.to_string()), ("md", "paragraph", foreign)] {
            a.insert_block(&page, None, None, &Block { id: id.into(), kind: kind.into(), text, depth: 0, checked: None, extra: Default::default() }).unwrap();
        }
        let mut want = vec![image.hash, file.hash, deep.hash, link.hash];
        want.sort();
        assert_eq!(a.sync_attachments_referenced().unwrap(), want);
    }

    #[test]
    fn referenced_attachments_and_put() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = store(&dir, "a", crate::LOCAL_MEMBER);
        let page = a.create_page(None, "P").unwrap().id;
        let info = a.add_attachment_bytes(b"picture", Some("p.png"), None).unwrap();
        let mut extra = serde_json::Map::new();
        extra.insert("src".into(), serde_json::Value::String(info.v1_relative_path()));
        a.insert_block(&page, None, None, &Block { id: "img".into(), kind: "image".into(), text: String::new(), depth: 0, checked: None, extra }).unwrap();
        assert_eq!(a.sync_attachments_referenced().unwrap(), vec![info.hash.clone()]);
        let mut r = store(&dir, "r", "acc-r");
        r.sync_apply_roster("acc-r", &roster(&[("acc-a", Role::Owner), ("acc-r", Role::Reader)])).unwrap();
        let got = r.sync_put_attachment(b"picture", Some("p.png"), None).unwrap();
        assert_eq!(got.hash, info.hash);
    }
}
