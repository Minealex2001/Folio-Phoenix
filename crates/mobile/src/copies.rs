//! Backups of a notebook: on this phone, on a server or NAS (WebDAV) and in Folio Cloud, each every so often if
//! something changed; restoring one, always as a new notebook; and what can be read of a damaged one. How often and how
//! many is kept next to the notebook, as on the desktop (`folio_store::backup_prefs`).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::Context as _;
use folio_cloud_proto::wire::Reject;
use folio_i18n::tr;
use folio_store::backup::{self, BackupError, BackupSource};
use folio_store::backup_far::{self, FarBackup};
use folio_store::backup_prefs::{self as prefs, BackupPrefs, LastBackup};
use folio_store::{Store, notebooks, rescue};
use folio_sync::far::{self, Config};
use folio_sync::{CloudBackup, Rejected};
use zeroize::Zeroizing;

use crate::carry::Carrying;
use crate::notebook::Notebook;
use crate::{Folio, Inner, Problem, Res, Result, lock};

const SECRET: &str = "backups/server";
const FILE: &str = "backup-server.json";
const DAY_MS: i64 = 86_400_000;
/// The first of a notebook that never had one, and after a failure, wait this.
const RETRY: Duration = Duration::from_secs(1800);
const QUIET_MS: i64 = 3 * DAY_MS;

/// One at a time.
pub(crate) static BUSY: Mutex<()> = Mutex::new(());
/// Until when the server and the cloud are left alone.
static WAIT: Mutex<[Option<Instant>; 2]> = Mutex::new([None; 2]);

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum CopyAt {
    Here,
    Server,
    Cloud,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct CopyRow {
    pub at: CopyAt,
    pub id: String,
    /// The name it had. `None`: its card cannot be read, and neither can the backup.
    pub notebook: Option<String>,
    pub made_ms: i64,
    pub size: String,
    /// Until when it cannot be deleted.
    pub kept_until_ms: Option<i64>,
}

/// How those of a notebook are made.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct CopyPlans {
    pub on: bool,
    pub every_minutes: u32,
    pub keep: u32,
    pub last_ms: Option<i64>,
    pub error: Option<String>,
    /// Where the server is, if there is one.
    pub server: Option<String>,
    pub server_on: bool,
    pub server_ms: Option<i64>,
    pub server_error: Option<String>,
    pub cloud_on: bool,
    pub cloud_ms: Option<i64>,
    pub cloud_error: Option<String>,
}

/// What a file is, once checked whole.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct CopyLook {
    pub notebook: String,
    pub made_ms: i64,
    pub size: String,
    pub locked: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct RescuedNow {
    pub notebook: String,
    pub pages: u32,
    /// Part of it could not be read.
    pub lost: bool,
}

fn now() -> i64 {
    notebooks::now_ms() as i64
}

pub(crate) fn stamp(ms: i64) -> String {
    prefs::file_stamp(ms, crate::calendar::offset_at(ms))
}

/// A folder inside `at`, gone with this.
struct Room(PathBuf);

impl Room {
    fn new(at: &Path) -> Res<Self> {
        let p = at.join(format!("copy-{}", folio_cloud_proto::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&p)?;
        Ok(Self(p))
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn cancelled(e: &anyhow::Error) -> bool {
    matches!(e.downcast_ref(), Some(BackupError::Cancelled))
}

/// Why, for the person.
fn why(e: anyhow::Error) -> String {
    if let Some(b) = e.downcast_ref::<BackupError>() {
        return b.to_string();
    }
    if let Some(Rejected(Reject::QuotaExceeded { .. })) = e.downcast_ref() {
        return tr!("cloud-copy-err-space");
    }
    Problem::from(e).to_string()
}

fn cloud_made(b: &CloudBackup) -> i64 {
    b.about.as_ref().map_or(b.at_ms, |a| a.made_ms)
}

fn far_id(b: &FarBackup) -> String {
    format!("{}/{}/{}", b.device, b.manifest.notebook_id, b.manifest.created_ms)
}

impl Inner {
    fn copies_dir(&self) -> PathBuf {
        self.data.join("backups")
    }

    fn server(&self) -> Option<Config> {
        serde_json::from_slice(&std::fs::read(self.data.join(FILE)).ok()?).ok()
    }

    fn server_open(&self, c: &Config) -> Res<Box<dyn backup_far::Place>> {
        let kept = self.place.secrets.get(SECRET).ok().flatten();
        c.open(kept.as_ref().and_then(|k| std::str::from_utf8(k).ok()))
    }
}

impl Notebook {
    fn source(&self) -> BackupSource<'_> {
        let i = self.info();
        BackupSource { db: &i.db, dek: self.key(), notebook_id: &i.id, notebook_name: &i.name, app_version: env!("CARGO_PKG_VERSION") }
    }

    fn note(&self, f: impl FnOnce(&mut BackupPrefs)) {
        let dir = &self.info().dir;
        let mut p = BackupPrefs::load(dir);
        f(&mut p);
        if let Err(e) = p.save(dir) {
            folio_log::warn("backups: could not save how they are made", &[("error", folio_log::err(&e))]);
        }
    }

    fn make(&self, me: &Inner, keep: usize, job: &Carrying) -> Res<()> {
        let dir = me.copies_dir();
        std::fs::create_dir_all(&dir)?;
        let at = now();
        let r = backup::create_backup(&self.source(), &dir, at, &stamp(at), &|_, a, b| job.told(a, b), &job.stop);
        match r {
            Ok(done) => {
                // Only now, with the new one verified, the oldest go.
                if let Err(e) = backup::prune_backups(&dir, &self.info().id, keep) {
                    folio_log::warn("backups: could not delete old backups", &[("error", folio_log::err(&e))]);
                }
                folio_log::info("backups: backup done", &[("bytes", done.size.into())]);
                self.note(|p| {
                    p.last = Some(LastBackup { ms: done.manifest.created_ms, size: done.size, path: done.path, marker: done.manifest.change_marker });
                    p.last_error = None;
                });
                Ok(())
            }
            Err(e) => {
                if !cancelled(&e) {
                    folio_log::warn("backups: backup failed", &[("error", folio_log::err(&e))]);
                    let text = prefs::explain(&e);
                    self.note(|p| p.last_error = Some((at, text, true)));
                }
                Err(e)
            }
        }
    }

    fn send(&self, me: &Inner, keep: usize, auto: bool, job: &Carrying) -> Res<()> {
        let c = me.server().context("there is no server")?;
        let r = (|| {
            let place = me.server_open(&c)?;
            let room = Room::new(&me.data)?;
            backup_far::send(&self.source(), &me.device, &*place, &room.0, now(), keep, &|_, a, b| job.told(a, b), &job.stop)
        })();
        match r {
            Ok(s) => self.note(|p| {
                p.far_last = Some((s.manifest.created_ms, s.manifest.change_marker));
                p.far_error = None;
            }),
            Err(e) => {
                lock(&WAIT)[0] = Some(Instant::now() + RETRY);
                if !cancelled(&e) {
                    folio_log::warn("backups: one did not get to the server", &[("error", folio_log::err(&e))]);
                    let text = far::explain(&e);
                    let last = BackupPrefs::load(&self.info().dir).far_last;
                    // Out of reach for a while: the next one goes, so nobody is told until it lasts.
                    if !(auto && far::away(&e) && last.is_some_and(|(ms, _)| now() - ms < QUIET_MS)) {
                        self.note(|p| p.far_error = Some(text.clone()));
                    }
                    return Err(anyhow::anyhow!(text));
                }
                return Err(e);
            }
        }
        Ok(())
    }

    fn raise(&self, me: &Inner, auto: bool, job: &Arc<Carrying>) -> Res<()> {
        let (a, nb) = (me.account().context("no account")?, self.cloud().context("the notebook is not in the cloud")?);
        let r = (|| {
            let (policy, all) = me.rt.block_on(a.backups())?;
            // Another device may have sent the one of today; and the plan may have none.
            if policy.is_none() || (auto && all.iter().any(|b| b.notebook == nb && now() - cloud_made(b) < DAY_MS)) {
                return Ok(None);
            }
            let room = Room::new(&me.data)?;
            let at = now();
            let made = backup::create_backup(&self.source(), &room.0, at, &stamp(at), &|_, a, b| job.told(a, b), &job.stop)?;
            let told = job.clone();
            me.rt.block_on(a.send_backup(nb, &made.path, &self.info().name, self.key().is_some(), &me.device, Arc::new(move |a, b| told.told(a, b))))?;
            anyhow::Ok(Some(made.manifest))
        })();
        match r {
            Ok(None) => {
                lock(&WAIT)[1] = Some(Instant::now() + RETRY);
                Ok(())
            }
            Ok(Some(m)) => {
                self.note(|p| {
                    p.cloud_last = Some((m.created_ms, m.change_marker));
                    p.cloud_error = None;
                });
                Ok(())
            }
            Err(e) => {
                lock(&WAIT)[1] = Some(Instant::now() + RETRY);
                if cancelled(&e) {
                    return Err(e);
                }
                folio_log::warn("cloud: a backup was not sent", &[("error", folio_log::err(&e))]);
                let gone = e.is::<folio_sync::Unreachable>();
                let text = why(e);
                if !(auto && gone) {
                    self.note(|p| p.cloud_error = Some(text.clone()));
                }
                Err(anyhow::anyhow!(text))
            }
        }
    }
}

/// An error that is already in words.
fn said(e: anyhow::Error) -> Problem {
    Problem::Other { text: prefs::explain(&e) }
}

#[uniffi::export]
impl Notebook {
    pub fn copy_plans(&self) -> Result<CopyPlans> {
        let me = self.folio().ok_or_else(Problem::again)?;
        let p = BackupPrefs::load(&self.info().dir);
        let cloud_on = crate::more::prefs(&self.store())?.get("cloudCopies").and_then(|v| v.as_bool()).unwrap_or(false);
        Ok(CopyPlans {
            on: p.enabled,
            every_minutes: p.every_minutes,
            keep: p.keep,
            last_ms: p.last.as_ref().map(|l| l.ms),
            error: p.last_error.as_ref().filter(|_| p.failed()).map(|e| e.1.clone()),
            server: me.server().map(|c| c.label()),
            server_on: p.far,
            server_ms: p.far_last.map(|l| l.0),
            server_error: p.far_error,
            cloud_on,
            cloud_ms: p.cloud_last.map(|l| l.0),
            cloud_error: p.cloud_error,
        })
    }

    pub fn set_copies(&self, on: bool, every_minutes: u32, keep: u32) {
        self.note(|p| (p.enabled, p.every_minutes, p.keep) = (on, every_minutes.clamp(prefs::MIN_EVERY, prefs::MAX_EVERY), keep.clamp(1, prefs::MAX_KEEP)));
    }

    /// Whether this notebook goes to the server.
    pub fn set_server_copies(&self, on: bool) {
        self.note(|p| (p.far, p.far_error) = (on, None));
    }

    /// Whether it goes to Folio Cloud: a setting of the notebook, on every device.
    pub fn set_cloud_copies(&self, on: bool) -> Result<()> {
        lock(&WAIT)[1] = None;
        self.note(|p| p.cloud_error = None);
        self.write(|s| {
            let mut p = crate::more::prefs(s)?;
            p.insert("cloudCopies".into(), on.into());
            crate::more::set_prefs(s, &p)
        })
    }

    /// Those there are at `at`, the newest first. The server and the cloud are asked: never on the thread of the screen.
    pub fn copies(&self, at: CopyAt) -> Result<Vec<CopyRow>> {
        let me = self.folio().ok_or_else(Problem::again)?;
        let row = |id: String, name: Option<String>, made_ms, bytes| CopyRow { at, id, notebook: name, made_ms, size: prefs::size_label(bytes), kept_until_ms: None };
        let mut out: Vec<CopyRow> = match at {
            CopyAt::Here => backup::list_backups(&me.copies_dir(), Some(&self.info().id)).into_iter().map(|b| row(b.path.to_string_lossy().into_owned(), Some(b.manifest.notebook_name), b.manifest.created_ms, b.size)).collect(),
            CopyAt::Server => {
                let c = me.server().context("there is no server")?;
                let all = me.server_open(&c).and_then(|p| backup_far::list(&*p, Some(&self.info().id))).map_err(|e| Problem::Other { text: far::explain(&e) })?;
                all.into_iter().map(|b| row(far_id(&b), Some(b.manifest.notebook_name.clone()), b.manifest.created_ms, b.manifest.total_bytes())).collect()
            }
            CopyAt::Cloud => {
                let (a, nb) = (me.account().ok_or_else(Problem::again)?, self.cloud().context("the notebook is not in the cloud")?);
                let (_, all) = me.rt.block_on(a.backups())?;
                all.into_iter().filter(|b| b.notebook == nb).map(|b| CopyRow { kept_until_ms: Some(b.locked_until_ms).filter(|l| *l > now()), ..row(b.id.to_string(), b.about.as_ref().map(|a| a.name.clone()), cloud_made(&b), b.bytes) }).collect()
            }
        };
        out.sort_by_key(|r| std::cmp::Reverse(r.made_ms));
        Ok(out)
    }

    /// Make one now, at `at`.
    pub fn copy_now(&self, at: CopyAt, job: Arc<Carrying>) -> Result<()> {
        let me = self.folio().ok_or_else(Problem::again)?;
        if me.hearing.busy() {
            return Err(Problem::Other { text: tr!("data-backup-after-meeting") });
        }
        let _one = lock(&BUSY);
        let keep = BackupPrefs::load(&self.info().dir).keep as usize;
        match at {
            CopyAt::Here => self.make(&me, keep, &job),
            CopyAt::Server => self.send(&me, keep, false, &job),
            CopyAt::Cloud => self.raise(&me, false, &job),
        }
        .map_err(said)
    }

    /// Those that are due. Now and then while it is open: what fails is told in [`Self::copy_plans`].
    /// `true`: one of them failed just now.
    pub fn copy_if_due(&self) -> bool {
        let Some(me) = self.folio() else { return false };
        let Ok(_one) = BUSY.try_lock() else { return false };
        if me.hearing.busy() {
            return false;
        }
        let p = BackupPrefs::load(&self.info().dir);
        let marker = match backup::change_marker(&self.info().db, self.key()) {
            Ok(m) => m,
            Err(e) => {
                folio_log::warn("backups: could not check whether a backup is due", &[("error", folio_log::err(&e))]);
                return false;
            }
        };
        let job = Carrying::new();
        let mut failed = false;
        let waits = |i: usize| lock(&WAIT)[i].is_some_and(|w| Instant::now() < w);
        if prefs::is_due(&p, now(), marker) && !p.last_error.as_ref().is_some_and(|(at, ..)| p.failed() && now() - at < RETRY.as_millis() as i64) {
            failed |= self.make(&me, p.keep as usize, &job).is_err();
        }
        if p.far && me.server().is_some() && !waits(0) && prefs::far_due(&p, now(), marker) {
            failed |= self.send(&me, p.keep as usize, true, &job).is_err();
        }
        let cloud = crate::more::prefs(&self.store()).ok().and_then(|m| m.get("cloudCopies").and_then(|v| v.as_bool())).unwrap_or(false);
        if cloud && self.cloud().is_some() && me.account().is_some() && !waits(1) && p.cloud_last.is_none_or(|(ms, m)| m != marker && now() - ms >= DAY_MS) {
            failed |= self.raise(&me, true, &job).is_err();
        }
        failed
    }

    /// One of this phone or of the cloud goes. Those of the server go by themselves, the oldest first.
    pub fn delete_copy(&self, at: CopyAt, id: String) -> Result<()> {
        let me = self.folio().ok_or_else(Problem::again)?;
        match at {
            CopyAt::Here => {
                // Only one of the list.
                let b = backup::list_backups(&me.copies_dir(), Some(&self.info().id)).into_iter().find(|b| b.path.to_string_lossy() == id).context("the backup is gone")?;
                std::fs::remove_file(&b.path).map_err(anyhow::Error::from)?;
                Ok(())
            }
            CopyAt::Server => Err(Problem::again()),
            CopyAt::Cloud => {
                let a = me.account().ok_or_else(Problem::again)?;
                let id = id.parse().context("not a backup")?;
                me.rt.block_on(a.delete_backup(id)).map_err(|e| if folio_sync::http_status(&e) == Some(409) { Problem::Other { text: tr!("cloud-copy-err-locked") } } else { e.into() })
            }
        }
    }
}

#[uniffi::export]
impl Folio {
    /// Backups go to this WebDAV server from now on, if it lets write there.
    pub fn use_server(&self, address: String, user: String, password: String) -> Result<()> {
        use folio_sync::far::AddressError;
        let me = &self.0;
        let password = Zeroizing::new(password);
        let address = far::address(&address).map_err(|e| Problem::Other { text: match e { AddressError::Invalid => tr!("data-backup-far-err-address"), AddressError::NotSecure => tr!("data-backup-far-err-insecure") } })?;
        let c = Config::Dav { address, user: user.trim().into() };
        c.open(Some(&password)).and_then(|p| backup_far::try_out(&*p)).map_err(|e| Problem::Other { text: far::explain(&e) })?;
        if me.place.secrets.put(SECRET, password.as_bytes()).is_err() {
            return Err(Problem::Other { text: tr!("data-backup-far-err-password") });
        }
        folio_log::info("backups: the server for them changed", &[]);
        std::fs::write(me.data.join(FILE), serde_json::to_vec_pretty(&c).map_err(anyhow::Error::from)?).map_err(anyhow::Error::from)?;
        *lock(&WAIT) = [None; 2];
        self.forget_sent()
    }

    /// No server. What it has stays there.
    pub fn leave_server(&self) -> Result<()> {
        let me = &self.0;
        let _ = me.place.secrets.delete(SECRET);
        let f = me.data.join(FILE);
        if f.is_file() {
            std::fs::remove_file(f).map_err(anyhow::Error::from)?;
        }
        self.forget_sent()
    }

    /// Bring one to `scratch`, a folder of the app: where it is.
    pub fn bring_copy(&self, at: CopyAt, id: String, scratch: String, job: Arc<Carrying>) -> Result<String> {
        let me = &self.0;
        let dest = |ms| PathBuf::from(&scratch).join(format!("Folio {}.foliobackup", stamp(ms)));
        let path = match at {
            CopyAt::Here => PathBuf::from(id),
            CopyAt::Server => {
                let c = me.server().context("there is no server")?;
                (|| {
                    let p = me.server_open(&c)?;
                    let nb = id.split('/').nth(1);
                    let b = backup_far::list(&*p, nb)?.into_iter().find(|b| far_id(b) == id).context("the backup is gone")?;
                    let to = dest(b.manifest.created_ms);
                    backup_far::bring(&*p, &b, &to, &|_, a, b| job.told(a, b), &job.stop)?;
                    anyhow::Ok(to)
                })()
                .map_err(|e| Problem::Other { text: far::explain(&e) })?
            }
            CopyAt::Cloud => {
                let a = me.account().ok_or_else(Problem::again)?;
                let b = me.rt.block_on(a.backups())?.1.into_iter().find(|b| b.id.to_string() == id).context("the backup is gone")?;
                let (to, told) = (dest(cloud_made(&b)), job.clone());
                me.rt.block_on(a.fetch_backup(&b, &to, Arc::new(move |a, b| told.told(a, b))))?;
                to
            }
        };
        Ok(path.to_string_lossy().into_owned())
    }

    /// Whether a file is a backup, whole, and of what.
    pub fn look_copy(&self, file: String, job: Arc<Carrying>) -> Result<CopyLook> {
        let m = backup::verify_file(Path::new(&file), &|_, a, b| job.told(a, b), &job.stop).map_err(said)?;
        Ok(CopyLook { made_ms: m.created_ms, size: prefs::size_label(m.total_bytes()), locked: m.encrypted, notebook: m.notebook_name })
    }

    /// A new notebook out of a backup. Its id: it is not opened.
    pub fn restore_copy(&self, file: String, job: Arc<Carrying>) -> Result<String> {
        let file = Path::new(&file);
        let m = backup::read_manifest(file).map_err(said)?;
        let n = notebooks::create(&self.0.data, &prefs::restored_name(&m, crate::calendar::offset_at(m.created_ms))).map_err(anyhow::Error::from)?;
        match backup::restore_backup(file, &n.db, &|_, a, b| job.told(a, b), &job.stop).and_then(|_| Ok(notebooks::mark_unopened(&n)?)) {
            Ok(()) => Ok(n.id),
            Err(e) => {
                let _ = std::fs::remove_dir_all(&n.dir);
                Err(said(e))
            }
        }
    }

    /// The newest backup on this phone of a notebook that does not open.
    pub fn last_copy(&self, id: String) -> Option<CopyRow> {
        let b = backup::list_backups(&self.0.copies_dir(), Some(&id)).into_iter().max_by_key(|b| b.manifest.created_ms)?;
        Some(CopyRow { at: CopyAt::Here, id: b.path.to_string_lossy().into_owned(), made_ms: b.manifest.created_ms, size: prefs::size_label(b.size), notebook: Some(b.manifest.notebook_name), kept_until_ms: None })
    }

    /// What can still be read of a damaged notebook, into a new one with the same password. The damaged one is not touched.
    pub fn rescue(&self, id: String, password: Option<String>) -> Result<RescuedNow> {
        let me = &self.0;
        let n = notebooks::list(&me.data).into_iter().find(|n| n.id == id).context("the notebook is not here")?;
        let password = password.map(Zeroizing::new);
        let key = match &password {
            Some(p) => Some(Store::key_with_password(&n.db, p)?),
            None if crate::is_encrypted(&n.db) => return Err(folio_store::CryptoError::PasswordRequired).map_err(anyhow::Error::from)?,
            None => None,
        };
        let new = notebooks::create(&me.data, &tr!("data-rescue-name", name = n.name.as_str())).map_err(anyhow::Error::from)?;
        let made = rescue::rescue(&n.db, key.as_ref(), &new.db, &tr!("data-rescue-lost-page"));
        match made {
            Ok(r) => Ok(RescuedNow { notebook: new.id, pages: r.pages as u32, lost: r.damaged }),
            Err(e) => {
                let _ = std::fs::remove_dir_all(&new.dir);
                Err(Problem::Other { text: tr!("data-rescue-failed", error = prefs::explain(&e)) })
            }
        }
    }
}

impl Folio {
    /// Another server, or none: what was sent to the one before does not count.
    fn forget_sent(&self) -> Result<()> {
        for n in notebooks::list(&self.0.data) {
            let mut p = BackupPrefs::load(&n.dir);
            if p.far_last.is_some() || p.far_error.is_some() {
                (p.far_last, p.far_error) = (None, None);
                p.save(&n.dir).map_err(anyhow::Error::from)?;
            }
        }
        Ok(())
    }
}
