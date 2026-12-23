//! What the account's space goes on, and the backups it keeps in the cloud (C4). A backup is the `.foliobackup` of
//! always, in pieces sealed with the account's key: it opens without the notebook, even when that is no longer in
//! the cloud.

use std::io::{Read as _, Write as _};
use std::path::Path;
use std::sync::Arc;

use anyhow::{Context as _, Result, anyhow, bail};
use folio_cloud_proto::Uuid;
use folio_cloud_proto::api::{BackupPolicy, Backups, CLEAN_CTX, Clean, CleanWhat, Cleaned, Signed, SpaceReport, StartBackup};
use folio_cloud_proto::backup::{self, About, MAX_PIECES, PIECE, Sealer};
use folio_cloud_proto::wire;
use sha2::{Digest as _, Sha256};

use crate::account::Account;
use crate::transport::{Unreachable, WsTransport};

/// Times a piece is tried when the connection fails.
const TRIES: u32 = 4;

/// Bytes done, of how many.
pub type Progress = Arc<dyn Fn(u64, u64) + Send + Sync>;

/// A backup in the cloud.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloudBackup {
    pub id: Uuid,
    pub notebook: Uuid,
    /// The notebook's name when it was made; `None`: its card cannot be read, and neither can the backup.
    pub about: Option<About>,
    pub at_ms: i64,
    pub bytes: u64,
    pub pieces: u32,
    pub locked_until_ms: i64,
    pub next_out: bool,
}

/// An upload under way. Dropped before it ends, the server is told not to wait for the rest.
struct Halfway(Option<(WsTransport, Uuid)>);

impl Drop for Halfway {
    fn drop(&mut self) {
        if let (Some((t, id)), Ok(rt)) = (self.0.take(), tokio::runtime::Handle::try_current()) {
            rt.spawn(async move {
                // What was being asked for may still be on its way there.
                tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                let _ = t.cbor::<(), ()>("DELETE", &format!("/backups/{id}"), None, true).await;
            });
        }
    }
}

/// Again after a while if the connection failed, a few times.
async fn insist<R, F: Future<Output = Result<R>>>(f: impl Fn() -> F) -> Result<R> {
    let mut n = 1;
    loop {
        match f().await {
            Err(e) if n < TRIES && e.is::<Unreachable>() => {
                tokio::time::sleep(std::time::Duration::from_millis(500 << (2 * n))).await;
                n += 1;
            }
            r => return r,
        }
    }
}

async fn work<R: Send + 'static>(f: impl FnOnce() -> Result<R> + Send + 'static) -> Result<R> {
    tokio::task::spawn_blocking(f).await.context("the task stopped")?
}

impl Account {
    /// What takes the account's space, one notebook at a time.
    pub async fn space(&self) -> Result<SpaceReport> {
        self.t.cbor::<(), _>("GET", "/account/space", None, true).await
    }

    /// Delete part of what a notebook of this account takes on the server. What the devices have stays. The bytes
    /// made free.
    pub async fn clean(&self, notebook: Uuid, what: CleanWhat) -> Result<u64> {
        let body = wire::encode(&Clean { notebook, what, at_ms: folio_log::now_ms() });
        let sig = self.device.signer().sign(&[CLEAN_CTX, &body].concat()).to_vec();
        let c: Cleaned = self.t.cbor("POST", &format!("/notebooks/{notebook}/clean"), Some(&Signed { body, sig }), true).await?;
        folio_log::info("sync: space made in the cloud", &[("what", folio_log::text(format!("{what:?}"))), ("bytes", c.bytes.into())]);
        Ok(c.bytes)
    }

    /// The account's backups, newest first, and what its plan says of them (`None`: it has none).
    pub async fn backups(&self) -> Result<(Option<BackupPolicy>, Vec<CloudBackup>)> {
        let b: Backups = self.t.cbor::<(), _>("GET", "/backups", None, true).await?;
        let rows = b
            .backups
            .into_iter()
            .map(|r| CloudBackup {
                about: Sealer::new(&self.ak, self.account, r.id).open_about(&r.about).ok(),
                id: r.id,
                notebook: r.notebook,
                at_ms: r.at_ms,
                bytes: r.bytes,
                pieces: r.pieces,
                locked_until_ms: r.locked_until_ms,
                next_out: r.next_out,
            })
            .collect();
        Ok((b.policy, rows))
    }

    /// Send a backup file. `name` and `locked`: the notebook's name, and whether opening it asks for a password.
    /// Given up halfway (dropped, or an error), what came of it does not count and the server forgets it.
    pub async fn send_backup(&self, notebook: Uuid, file: &Path, name: &str, locked: bool, device: &str, progress: Progress) -> Result<Uuid> {
        let path = file.to_path_buf();
        let (len, sha256) = work(move || {
            let mut f = std::fs::File::open(&path)?;
            let mut h = Sha256::new();
            let (mut buf, mut len) = (vec![0; 1 << 20], 0u64);
            loop {
                let n = f.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                h.update(&buf[..n]);
                len += n as u64;
            }
            Ok((len, h.finalize().to_vec()))
        })
        .await?;
        let pieces = u32::try_from(backup::pieces(len)).ok().filter(|n| *n <= MAX_PIECES).context("the backup is too large")?;
        let id = Uuid::new_v4();
        let sealer = Arc::new(Sealer::new(&self.ak, self.account, id));
        let about = sealer.seal_about(&About { name: name.into(), len, sha256, made_ms: folio_log::now_ms(), locked, device: device.into() }).map_err(|e| anyhow!("{e}"))?;
        let bytes = backup::sealed_len(len);
        let mut halfway = Halfway(Some((self.t.clone(), id)));
        self.t.cbor::<_, ()>("POST", "/backups", Some(&StartBackup { id, notebook, bytes, pieces, about }), true).await?;
        let r = self.send_pieces(id, file, sealer, len, pieces, &progress).await;
        halfway.0 = None;
        if let Err(e) = r {
            let _ = self.delete_backup(id).await;
            return Err(e);
        }
        folio_log::info("sync: backup sent", &[("bytes", len.into()), ("pieces", i64::from(pieces).into())]);
        Ok(id)
    }

    async fn send_pieces(&self, id: Uuid, file: &Path, sealer: Arc<Sealer>, len: u64, pieces: u32, progress: &Progress) -> Result<()> {
        let mut f = std::fs::File::open(file)?;
        progress(0, len);
        for n in 0..pieces {
            let want = (len - u64::from(n) * PIECE as u64).min(PIECE as u64) as usize;
            let s = sealer.clone();
            let (back, sealed) = work(move || {
                let mut data = vec![0; want];
                f.read_exact(&mut data).context("the backup changed while it was being sent")?;
                Ok((f, s.seal(n, pieces, &data)))
            })
            .await?;
            f = back;
            insist(|| async {
                let (s, b) = self.t.call("PUT", &format!("/backups/{id}/piece/{n}"), Some(("application/octet-stream", sealed.clone())), true).await?;
                WsTransport::check(s, &b)
            })
            .await?;
            progress((u64::from(n) + 1) * PIECE as u64, len);
        }
        let done = format!("/backups/{id}/done");
        insist(|| self.t.cbor::<(), ()>("POST", &done, None, true)).await
    }

    /// Bring a backup to `dest`, which is only there when it is whole and is what was sent.
    pub async fn fetch_backup(&self, b: &CloudBackup, dest: &Path, progress: Progress) -> Result<()> {
        let about = b.about.clone().context("the backup is not of this account")?;
        if u64::from(b.pieces) != backup::pieces(about.len) {
            bail!("the backup is damaged");
        }
        let sealer = Arc::new(Sealer::new(&self.ak, self.account, b.id));
        let part = dest.with_extension("part");
        let r = self.fetch_pieces(b, &about, sealer, &part, &progress).await.and_then(|()| std::fs::rename(&part, dest).map_err(Into::into));
        if r.is_err() {
            let _ = std::fs::remove_file(&part);
        }
        r
    }

    async fn fetch_pieces(&self, b: &CloudBackup, about: &About, sealer: Arc<Sealer>, part: &Path, progress: &Progress) -> Result<()> {
        let mut f = std::fs::File::create(part)?;
        let mut h = Sha256::new();
        let mut left = about.len;
        progress(0, about.len);
        for n in 0..b.pieces {
            let sealed = insist(|| async {
                let (s, d) = self.t.call("GET", &format!("/backups/{}/piece/{n}", b.id), None, true).await?;
                WsTransport::check(s, &d)?;
                Ok(d)
            })
            .await?;
            let (s, of) = (sealer.clone(), b.pieces);
            (f, h, left) = work(move || {
                let data = s.open(n, of, &sealed).map_err(|e| anyhow!("a piece of the backup: {e}"))?;
                let data = &data[..data.len().min(usize::try_from(left).unwrap_or(usize::MAX))];
                f.write_all(data)?;
                h.update(data);
                Ok((f, h, left - data.len() as u64))
            })
            .await?;
            progress(about.len - left, about.len);
        }
        if left != 0 || h.finalize().as_slice() != about.sha256 {
            bail!("the backup is damaged");
        }
        work(move || Ok(f.sync_all()?)).await
    }

    /// [`http_status`](crate::http_status) 409: it is still protected.
    pub async fn delete_backup(&self, id: Uuid) -> Result<()> {
        self.t.cbor::<(), ()>("DELETE", &format!("/backups/{id}"), None, true).await
    }
}
