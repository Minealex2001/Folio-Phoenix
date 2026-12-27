//! The updater as the app uses it: one per data folder, shared between the interface and background
//! work (`Arc<Updater>`; every method is blocking and safe to call from a background thread).
//!
//! check → (offer) → download → Ready («Reiniciar para actualizar») → apply → the app quits → next
//! start settles the outcome (`start_outcome`).

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;

#[cfg(feature = "backups")]
use crate::apply::Applied;
use crate::apply::{self, InstallKind};
use crate::channel::{Channel, Edition, Identity, identity};
use crate::download::{self, Fetcher, VerifiedFile};
use crate::error::{Result, UpdateError};
#[cfg(feature = "backups")]
use crate::gate::{self, GateNotebook};
use crate::index::{self, MAX_SIGNED_LEN, ReleaseIndex, TrustedKeys};
use crate::policy::{self, Decision, Offer};
use crate::state::{Phase, StartOutcome, Target, UpdateState};
use crate::version::{Version, current_version};

/// Where the signed indexes are published: a release tagged `update-index` holding
/// `folio-update-<channel>.json` (see `.github/workflows/release.yml`).
pub const INDEX_BASE_URL: &str = "https://github.com/Minealex2001/Folio-Phoenix/releases/download/update-index";
/// The server's own lists, `folio-cloud-update-<channel>.json`. Its files are `cloud-<system>` in them.
pub const SERVER_LIST: &str = "folio-cloud-update";
/// Where people download Folio by hand (a copy that cannot update itself points there).
pub const RELEASES_PAGE_URL: &str = "https://github.com/Minealex2001/Folio-Phoenix/releases";
/// Automatic checks: at most this often.
pub const AUTO_CHECK_EVERY_MS: i64 = 6 * 60 * 60 * 1000;

/// What Folio is doing that an update must not interrupt.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Busy {
    pub meeting: bool,
    pub backup: bool,
    pub import: bool,
}

impl Busy {
    pub fn reason(&self) -> Option<&'static str> {
        if self.meeting {
            Some(folio_i18n::tr_static!("store-update-busy-meeting"))
        } else if self.backup {
            Some(folio_i18n::tr_static!("store-update-busy-backup"))
        } else if self.import {
            Some(folio_i18n::tr_static!("store-update-busy-import"))
        } else {
            None
        }
    }
}

/// How the app reports the progress of applying.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApplyStep {
    /// Backing up notebook `i` of `n` (only before a newer notebook format).
    BackingUp { done: usize, of: usize },
    /// Checking the file and handing it over.
    Installing,
}

pub struct Updater {
    dir: PathBuf,
    identity: &'static Identity,
    installed: Version,
    keys: Option<TrustedKeys>,
    fetcher: Fetcher,
    base_url: String,
    platform: String,
    /// The first part of the lists' names: `<list>-<channel>.json`.
    list: &'static str,
    install: InstallKind,
    state: Mutex<UpdateState>,
    outcome: StartOutcome,
}

impl Updater {
    /// The updater of this build for a data folder. Settles an update in flight (see `start_outcome`).
    pub fn open(data_dir: &Path) -> Updater {
        Self::with(
            data_dir,
            identity(),
            current_version(),
            TrustedKeys::release().ok(),
            Fetcher::github(),
            INDEX_BASE_URL.into(),
            index::current_platform(),
            apply::detect_install(),
        )
    }

    /// Everything injectable (tests).
    #[allow(clippy::too_many_arguments)]
    pub fn with(
        data_dir: &Path,
        identity: &'static Identity,
        installed: Version,
        keys: Option<TrustedKeys>,
        fetcher: Fetcher,
        base_url: String,
        platform: String,
        install: InstallKind,
    ) -> Updater {
        let dir = data_dir.join("updates");
        let mut state = UpdateState::load(&dir);
        let outcome = state.on_start(&installed);
        if outcome != StartOutcome::Nothing {
            let _ = state.save(&dir);
            if matches!(outcome, StartOutcome::Updated { .. }) {
                clean_downloads(&dir);
            }
        }
        Updater { dir, identity, installed, keys, fetcher, base_url, platform, list: "folio-update", install, state: Mutex::new(state), outcome }
    }

    /// Looks at the lists of the server instead of the app's: each is published when it is ready.
    pub fn of_the_server(mut self) -> Updater {
        self.list = SERVER_LIST;
        self
    }

    pub fn start_outcome(&self) -> &StartOutcome {
        &self.outcome
    }

    pub fn installed(&self) -> &Version {
        &self.installed
    }

    pub fn identity(&self) -> &'static Identity {
        self.identity
    }

    pub fn install_kind(&self) -> &InstallKind {
        &self.install
    }

    /// A copy of the state for the interface.
    pub fn state(&self) -> UpdateState {
        self.state.lock().unwrap().clone()
    }

    fn update_state<R>(&self, f: impl FnOnce(&mut UpdateState) -> R) -> R {
        let mut s = self.state.lock().unwrap();
        let r = f(&mut s);
        if let Err(e) = s.save(&self.dir) {
            eprintln!("[folio] could not save the updater state: {e}");
        }
        r
    }

    pub fn channel(&self) -> Channel {
        self.state.lock().unwrap().channel.unwrap_or(self.identity.default_channel)
    }

    /// Follow another channel. A download for a channel no longer followed is dropped.
    pub fn set_channel(&self, c: Channel) {
        self.update_state(|s| {
            s.channel = Some(c);
            let stale = match &s.phase {
                Phase::Downloading { target, file } | Phase::Ready { target, file } => {
                    (!c.sources().contains(&target.channel)).then(|| file.clone())
                }
                _ => None,
            };
            if let Some(f) = stale {
                let _ = std::fs::remove_file(download::partial_path(&f));
                let _ = std::fs::remove_file(&f);
                s.phase = Phase::Idle;
            }
        });
    }

    pub fn set_auto_check(&self, on: bool) {
        self.update_state(|s| s.auto_check = on);
    }

    /// Clear «Folio se ha actualizado» once shown.
    pub fn dismiss_just_updated(&self) {
        self.update_state(|s| s.just_updated = None);
    }

    /// Where the system installs what was downloaded (Android), nothing says how it went: a download that is not newer
    /// than what runs now is no longer needed. Call once at start.
    pub fn forget_installed(&self) {
        let done = match &self.state.lock().unwrap().phase {
            Phase::Downloading { target, .. } | Phase::Ready { target, .. } => Version::parse(&target.version).is_none_or(|v| v <= self.installed),
            _ => false,
        };
        if done {
            clean_downloads(&self.dir);
            self.update_state(|s| s.phase = Phase::Idle);
        }
    }

    /// Why this build cannot update itself, if it cannot.
    pub fn blocker(&self) -> Option<UpdateError> {
        if self.identity.edition == Edition::Dev {
            return Some(UpdateError::DevBuild);
        }
        if self.keys.is_none() {
            return Some(UpdateError::NoReleaseKey);
        }
        None
    }

    pub fn auto_check_due(&self, now_ms: i64) -> bool {
        let s = self.state.lock().unwrap();
        s.auto_check && !crate::store::packaged() && self.blocker().is_none() && s.last_check_ms.is_none_or(|t| now_ms - t >= AUTO_CHECK_EVERY_MS || now_ms < t)
    }

    fn record<T>(&self, r: Result<T>) -> Result<T> {
        let msg = r.as_ref().err().map(|e| e.to_string());
        self.update_state(|s| s.last_error = msg);
        r
    }

    /// Fetch and verify the indexes of the channel followed and decide (network; blocking).
    pub fn check(&self, now_ms: i64) -> Result<Decision> {
        let t0 = web_time::Instant::now();
        folio_log::info("update: checking", &[("channel", folio_log::text(self.channel().id())), ("installed_version", folio_log::text(self.installed.to_string())), ("index_host", download::host_of(&self.base_url))]);
        let r = self.check_inner(now_ms);
        match &r {
            Ok(d) => folio_log::info("update: check done", &[("result", folio_log::text(decision_word(d))), ("ms", folio_log::since(t0))]),
            Err(e) => folio_log::warn("update: check failed", &[("error", folio_log::err(e)), ("ms", folio_log::since(t0))]),
        }
        self.update_state(|s| s.last_check_ms = Some(now_ms));
        self.record(r)
    }

    fn check_inner(&self, _now_ms: i64) -> Result<Decision> {
        if let Some(b) = self.blocker() {
            return Err(b);
        }
        let keys = self.keys.as_ref().expect("checked by blocker");
        let followed = self.channel();
        let mut indexes: Vec<ReleaseIndex> = Vec::new();
        let mut last_err = None;
        for &ch in followed.sources() {
            match self.fetch_index(ch, keys) {
                Ok(i) => indexes.push(i),
                // A channel with nothing published yet (Estable during early access).
                Err(UpdateError::Http(404)) => folio_log::debug("update: that channel has nothing published", &[("channel", folio_log::text(ch.id()))]),
                Err(e) => last_err = Some(e),
            }
        }
        if indexes.is_empty()
            && let Some(e) = last_err
        {
            return Err(e);
        }
        Ok(policy::decide(&self.installed, self.identity.edition, followed, &indexes, &self.platform))
    }

    fn fetch_index(&self, ch: Channel, keys: &TrustedKeys) -> Result<ReleaseIndex> {
        let url = format!("{}/{}-{}.json", self.base_url, self.list, ch.id());
        let bytes = self.fetcher.get_small(&url, MAX_SIGNED_LEN as u64)?;
        let idx = match index::verify(&bytes, keys) {
            Ok(i) => {
                folio_log::debug("update: index signature verified", &[("channel", folio_log::text(ch.id())), ("bytes", bytes.len().into())]);
                i
            }
            Err(e) => {
                folio_log::error("update: index failed verification", &[("channel", folio_log::text(ch.id())), ("bytes", bytes.len().into()), ("reason", folio_log::err(&e))]);
                return Err(e);
            }
        };
        if idx.channel != ch {
            folio_log::warn("update: index is for another channel", &[("asked", folio_log::text(ch.id())), ("got", folio_log::text(idx.channel.id()))]);
            return Err(UpdateError::WrongChannel { asked: ch.label(), got: idx.channel.label() });
        }
        let fresh = self.update_state(|s| s.accept_index_time(ch, idx.published_ms));
        if !fresh {
            folio_log::warn("update: index is older than one already accepted", &[("channel", folio_log::text(ch.id()))]);
            return Err(UpdateError::StaleIndex);
        }
        Ok(idx)
    }

    /// Download an offer (resuming a cut download of the same file). Blocking.
    pub fn download(&self, offer: &Offer, progress: download::Progress, cancel: &AtomicBool) -> Result<VerifiedFile> {
        let target = Target {
            channel: offer.index.channel,
            version: offer.version.to_string(),
            date: offer.index.date.clone(),
            notes: offer.index.notes.clone(),
            notebook_format: offer.index.notebook_format,
            platform: offer.platform.clone(),
            asset: offer.asset.clone(),
            side_install: offer.side_install,
        };
        self.download_target(target, progress, cancel)
    }

    /// Resume the download left in the state (after a restart), if any.
    pub fn resume_download(&self, progress: download::Progress, cancel: &AtomicBool) -> Option<Result<VerifiedFile>> {
        let target = match &self.state.lock().unwrap().phase {
            Phase::Downloading { target, .. } => target.clone(),
            _ => return None,
        };
        folio_log::info("update: resuming an interrupted download", &[("version", folio_log::text(&target.version))]);
        Some(self.download_target(target, progress, cancel))
    }

    fn download_target(&self, target: Target, progress: download::Progress, cancel: &AtomicBool) -> Result<VerifiedFile> {
        if let Some(b) = self.blocker() {
            return self.record(Err(b));
        }
        let file = self.dir.join(file_name_for(&target));
        // Already downloaded and still intact? (Hashed without holding the state lock.)
        let phase = self.state.lock().unwrap().phase.clone();
        if let Phase::Ready { target: t, file: f } = phase
            && t == target
            && let Ok(v) = download::reverify(&f, t.asset.size, &t.asset.sha256)
        {
            return Ok(v);
        }
        self.update_state(|s| s.phase = Phase::Downloading { target: target.clone(), file: file.clone() });
        let r = self.fetcher.download(&target.asset, &file, progress, cancel);
        match &r {
            Ok(_) => self.update_state(|s| s.phase = Phase::Ready { target, file }),
            // Kept for a resume: network, cancel, disk.
            Err(UpdateError::Network(_) | UpdateError::Cancelled | UpdateError::Http(_) | UpdateError::Io(_)) => {}
            Err(_) => self.update_state(|s| s.phase = Phase::Idle),
        }
        if matches!(r, Err(UpdateError::Cancelled)) {
            return r;
        }
        self.record(r)
    }

    /// The verified download waiting for «Reiniciar para actualizar», re-hashed now.
    pub fn ready(&self) -> Option<(Target, VerifiedFile)> {
        let (target, file) = match &self.state.lock().unwrap().phase {
            Phase::Ready { target, file } => (target.clone(), file.clone()),
            _ => return None,
        };
        match download::reverify(&file, target.asset.size, &target.asset.sha256) {
            Ok(v) => Some((target, v)),
            Err(e) => {
                folio_log::warn("update: downloaded file is no longer the verified one, discarding it", &[("error", folio_log::err(&e))]);
                self.update_state(|s| {
                    s.phase = Phase::Idle;
                    s.last_error = Some(e.to_string());
                });
                let _ = std::fs::remove_file(&file);
                None
            }
        }
    }

    #[cfg(feature = "backups")]
    /// Whether applying the ready release will back up every notebook first.
    pub fn ready_needs_backup(&self) -> bool {
        matches!(&self.state.lock().unwrap().phase, Phase::Ready { target, .. } if !target.side_install && gate::needs_backup(target.notebook_format))
    }

    #[cfg(feature = "backups")]
    /// Apply the ready release: refuse while `busy`; back up every notebook first if it writes a newer
    /// notebook format (all or nothing); hand over to the installer. On `Applied::QuitNow` the app
    /// must quit at once. Blocking.
    #[allow(clippy::too_many_arguments)]
    pub fn apply(
        &self,
        busy: Busy,
        notebooks: &[GateNotebook],
        backups_root: &Path,
        now_ms: i64,
        stamp: &str,
        progress: &(dyn Fn(ApplyStep) + Sync),
        cancel: &AtomicBool,
    ) -> Result<Applied> {
        let t0 = web_time::Instant::now();
        folio_log::info("update: applying", &[("notebooks_to_back_up", notebooks.len().into())]);
        let r = self.apply_inner(busy, notebooks, backups_root, now_ms, stamp, progress, cancel);
        match &r {
            Ok(Applied::QuitNow) => folio_log::info("update: handed to the installer, Folio quits", &[("ms", folio_log::since(t0))]),
            Ok(Applied::SideInstalled(_)) => folio_log::info("update: the other install was installed side by side", &[("ms", folio_log::since(t0))]),
            Err(UpdateError::Cancelled) => folio_log::info("update: apply cancelled", &[("ms", folio_log::since(t0))]),
            Err(e) => folio_log::error("update: could not apply", &[("error", folio_log::err(e)), ("ms", folio_log::since(t0))]),
        }
        if let Err(e) = &r {
            let msg = e.to_string();
            self.update_state(|s| {
                if let Phase::Applying { target, .. } = &s.phase {
                    let file = self.dir.join(file_name_for(target));
                    s.phase = Phase::Ready { target: target.clone(), file };
                }
                s.last_error = Some(msg);
            });
        }
        r
    }

    #[cfg(feature = "backups")]
    #[allow(clippy::too_many_arguments)]
    fn apply_inner(
        &self,
        busy: Busy,
        notebooks: &[GateNotebook],
        backups_root: &Path,
        now_ms: i64,
        stamp: &str,
        progress: &(dyn Fn(ApplyStep) + Sync),
        cancel: &AtomicBool,
    ) -> Result<Applied> {
        if let Some(b) = self.blocker() {
            return Err(b);
        }
        if let Some(why) = busy.reason() {
            return Err(UpdateError::Busy(why.into()));
        }
        if let InstallKind::Unsupported(why) = &self.install {
            return Err(UpdateError::NotInstalled(why.clone()));
        }
        let (target, file) = self.ready().ok_or_else(|| UpdateError::Apply(folio_i18n::tr!("store-update-apply-nothing-downloaded")))?;
        folio_log::info("update: installing", &[("version", folio_log::text(&target.version)), ("channel", folio_log::text(target.channel.id())), ("side_by_side", target.side_install.into()), ("pre_backup", (!target.side_install && gate::needs_backup(target.notebook_format)).into())]);
        if !target.side_install && gate::needs_backup(target.notebook_format) {
            let folder = gate::backup_folder(backups_root, &target.version);
            let p = |done: usize, of: usize| progress(ApplyStep::BackingUp { done, of });
            gate::backup_all(notebooks, &folder, &self.installed.to_string(), now_ms, stamp, &p, cancel)?;
        }
        progress(ApplyStep::Installing);
        self.update_state(|s| s.phase = Phase::Applying { target: target.clone(), from_version: self.installed.to_string(), started_ms: now_ms });
        let applied = apply::apply(&file, &target, self.identity, &self.install)?;
        if let Applied::SideInstalled(_) = applied {
            self.update_state(|s| {
                s.phase = Phase::Idle;
                s.last_error = None;
            });
        }
        Ok(applied)
    }
}

fn decision_word(d: &Decision) -> String {
    match d {
        Decision::UpToDate => "up to date".into(),
        Decision::NothingPublished => "nothing published".into(),
        Decision::Available(o) => format!("available {}", o.version),
        Decision::WaitForChannel { .. } => "waiting for the channel to reach the version".into(),
        Decision::NoAssetForPlatform { version } => format!("{version} has no installer for this system"),
    }
}

/// `<platform>-<version>-<file name of the URL>`, safe on every system.
fn file_name_for(t: &Target) -> String {
    let last = t.asset.url.rsplit('/').next().unwrap_or("folio-update");
    let raw = format!("{}-{}-{}", t.platform, t.version, last);
    raw.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '_' }).collect()
}

fn clean_downloads(dir: &Path) {
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            if e.file_name() != "state.json" && e.path().is_file() {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::channel::identity_of;
    use crate::index::{Asset, SecretKey, current_platform, sign};
    use crate::index::tests::sample;
    use crate::testserver::{Behaviour, TestServer};
    use sha2::{Digest, Sha256};

    struct Fixture {
        _server: TestServer,
        sk: SecretKey,
        dir: tempfile::TempDir,
        base: String,
    }

    fn payload() -> Vec<u8> {
        b"#!/bin/sh\necho new folio\n".to_vec()
    }

    /// A server with signed indexes for `channels` (version, published) and the payload at /f.
    fn fixture(channels: &[(Channel, &str, i64)], notebook_format_bump: i64) -> Fixture {
        let sk = SecretKey::generate();
        let body = payload();
        let server = TestServer::start(vec![("/f".into(), body.clone(), Behaviour::Normal)]);
        for (ch, v, published) in channels {
            let mut idx = sample(*ch, v, *published);
            idx.notebook_format += notebook_format_bump;
            idx.assets.insert(current_platform(), Asset { url: server.url("/f"), size: body.len() as u64, sha256: hex(&Sha256::digest(&body)) });
            server.add_route(&format!("/idx/folio-update-{}.json", ch.id()), sign(&idx.to_json(), &sk).unwrap(), Behaviour::Normal);
        }
        Fixture { base: server.url("/idx"), _server: server, sk, dir: tempfile::tempdir().unwrap() }
    }

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }

    fn updater(f: &Fixture, edition: Edition, installed: &str, install: InstallKind) -> Updater {
        Updater::with(
            f.dir.path(),
            identity_of(edition),
            Version::parse(installed).unwrap(),
            Some(TrustedKeys::new(vec![f.sk.public()])),
            Fetcher::for_tests(&["127.0.0.1"]),
            f.base.clone(),
            current_platform(),
            install,
        )
    }

    fn noprog() -> impl Fn(u64, u64) + Sync {
        |_, _| {}
    }

    #[test]
    fn check_download_ready_and_state_after_restart() {
        let f = fixture(&[(Channel::Beta, "0.2.0-beta.1", 10)], 0);
        let u = updater(&f, Edition::Main, "0.1.0", InstallKind::Unsupported("test".into()));
        assert_eq!(u.channel(), Channel::Beta);
        let d = u.check(1000).unwrap();
        let Decision::Available(offer) = d else { panic!("{d:?}") };
        assert!(!offer.side_install);
        let v = u.download(&offer, &noprog(), &AtomicBool::new(false)).unwrap();
        assert_eq!(std::fs::read(&v.path).unwrap(), payload());
        // Restart: a new Updater over the same folder still has it ready, verified.
        drop(u);
        let u = updater(&f, Edition::Main, "0.1.0", InstallKind::Unsupported("test".into()));
        let (t, again) = u.ready().expect("still ready after restart");
        assert_eq!(t.version, "0.2.0-beta.1");
        assert_eq!(again, v);
        // Damage it on disk: no longer offered as ready.
        std::fs::write(&v.path, b"tampered").unwrap();
        assert!(u.ready().is_none());
        assert!(u.state().last_error.is_some());
    }

    #[test]
    fn applying_refuses_while_busy_or_when_not_installed() {
        let f = fixture(&[(Channel::Beta, "0.2.0-beta.1", 10)], 0);
        let u = updater(&f, Edition::Main, "0.1.0", InstallKind::Unsupported("copia de desarrollo".into()));
        let Decision::Available(offer) = u.check(1).unwrap() else { panic!() };
        u.download(&offer, &noprog(), &AtomicBool::new(false)).unwrap();
        let busy = Busy { meeting: true, ..Default::default() };
        let r = u.apply(busy, &[], f.dir.path(), 1, "s", &|_| {}, &AtomicBool::new(false));
        assert!(matches!(r, Err(UpdateError::Busy(_))), "{r:?}");
        let r = u.apply(Busy::default(), &[], f.dir.path(), 1, "s", &|_| {}, &AtomicBool::new(false));
        assert!(matches!(r, Err(UpdateError::NotInstalled(_))), "{r:?}");
        assert!(u.ready().is_some(), "still ready after a refusal");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_backup_gate_runs_before_installing_and_blocks_on_failure() {
        let f = fixture(&[(Channel::Beta, "0.2.0-beta.1", 10)], 1);
        let img = f.dir.path().join("Folio.AppImage");
        std::fs::write(&img, b"old").unwrap();
        let u = updater(&f, Edition::Main, "0.1.0", InstallKind::AppImage { path: img.clone() });
        let Decision::Available(offer) = u.check(1).unwrap() else { panic!() };
        u.download(&offer, &noprog(), &AtomicBool::new(false)).unwrap();
        assert!(u.ready_needs_backup());
        // A notebook that cannot be backed up: nothing is installed.
        let missing = f.dir.path().join("gone/notebook.db");
        let nbs = [GateNotebook { db: &missing, id: "x", name: "Perdida", dek: None }];
        let r = u.apply(Busy::default(), &nbs, &f.dir.path().join("copias"), 1, "s", &|_| {}, &AtomicBool::new(false));
        assert!(matches!(r, Err(UpdateError::BackupFailed { .. })), "{r:?}");
        assert_eq!(std::fs::read(&img).unwrap(), b"old");
        assert!(u.ready().is_some());
        // With a notebook that backs up: backup first, then the AppImage is replaced.
        let nbdir = f.dir.path().join("nb");
        std::fs::create_dir_all(&nbdir).unwrap();
        let db = nbdir.join("notebook.db");
        drop(folio_store::Store::create(&db, folio_store::StoreOptions::default()).unwrap());
        let nbs = [GateNotebook { db: &db, id: "a", name: "Una", dek: None }];
        let steps = Mutex::new(vec![]);
        let r = u.apply(Busy::default(), &nbs, &f.dir.path().join("copias"), 1, "s", &|s| steps.lock().unwrap().push(s), &AtomicBool::new(false));
        // The relaunch helper waits for this (test) process to exit and is harmless.
        assert_eq!(r.unwrap(), Applied::QuitNow);
        assert_eq!(std::fs::read(&img).unwrap(), payload());
        let backups = gate::backup_folder(&f.dir.path().join("copias"), "0.2.0-beta.1");
        assert_eq!(std::fs::read_dir(&backups).unwrap().count(), 1);
        let steps = steps.into_inner().unwrap();
        assert!(matches!(steps.first(), Some(ApplyStep::BackingUp { .. })));
        assert_eq!(steps.last(), Some(&ApplyStep::Installing));
        // Next start on the new version: recognised as updated.
        assert!(matches!(u.state().phase, Phase::Applying { .. }));
        drop(u);
        let u = updater(&f, Edition::Main, "0.2.0-beta.1", InstallKind::AppImage { path: img });
        assert!(matches!(u.start_outcome(), StartOutcome::Updated { .. }));
    }

    #[test]
    fn a_stale_or_wrong_channel_index_is_refused() {
        let f = fixture(&[(Channel::Beta, "0.2.0-beta.1", 10)], 0);
        let u = updater(&f, Edition::Main, "0.1.0", InstallKind::Unsupported("t".into()));
        u.update_state(|s| {
            s.newest_index_ms.insert(Channel::Beta, 11);
        });
        assert!(matches!(u.check(1), Err(UpdateError::StaleIndex)));
        // The Estable index URL serving a Beta index.
        let g = fixture(&[(Channel::Beta, "0.2.0-beta.1", 10)], 0);
        let beta = g._server.body_of("/idx/folio-update-beta.json");
        g._server.add_route("/idx/folio-update-stable.json", beta, Behaviour::Normal);
        let u = updater(&g, Edition::Main, "0.1.0", InstallKind::Unsupported("t".into()));
        u.set_channel(Channel::Stable);
        assert!(matches!(u.check(1), Err(UpdateError::WrongChannel { .. })));
    }

    #[test]
    fn dev_builds_and_the_placeholder_key_never_update() {
        let f = fixture(&[(Channel::Beta, "0.2.0-beta.1", 10)], 0);
        let u = updater(&f, Edition::Dev, "0.1.0", InstallKind::Unsupported("t".into()));
        assert!(matches!(u.check(1), Err(UpdateError::DevBuild)));
        let u = Updater::with(
            f.dir.path(),
            identity_of(Edition::Main),
            Version::parse("0.1.0").unwrap(),
            TrustedKeys::from_constant(index::RELEASE_PUBLIC_KEY).ok(),
            Fetcher::for_tests(&["127.0.0.1"]),
            f.base.clone(),
            current_platform(),
            InstallKind::Unsupported("t".into()),
        );
        if index::RELEASE_PUBLIC_KEY.starts_with("PENDIENTE") {
            assert!(matches!(u.check(1), Err(UpdateError::NoReleaseKey)));
            assert!(!u.auto_check_due(1));
        }
    }

    #[test]
    fn switching_to_a_lower_channel_waits_instead_of_downgrading() {
        let f = fixture(&[(Channel::Stable, "0.2.0", 10), (Channel::Beta, "0.3.0-beta.1", 10)], 0);
        let u = updater(&f, Edition::Main, "0.3.0-beta.1", InstallKind::Unsupported("t".into()));
        assert_eq!(u.check(1).unwrap(), Decision::UpToDate);
        u.set_channel(Channel::Stable);
        assert!(matches!(u.check(2).unwrap(), Decision::WaitForChannel { .. }));
    }
}
