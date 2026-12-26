//! «No perder datos», the app side: backup preferences of each notebook, automatic and manual backups
//! of the open notebook, restoring a backup as a new notebook, and the notebook trash. The engine is
//! `folio_store::backup`; the screens are in `backup_ui.rs`. Plain Rust and `std::path`: nothing here
//! depends on the operating system (the Documents folder comes from `dirs`).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use web_time::{Duration, Instant};

use folio_store::backup::{self, BackupEntry, BackupError, Manifest, Phase};
use folio_store::Dek;
use folio_ui::motion::Presence;
use folio_ui::tokens;
use gpui::prelude::*;
use gpui::{Context, Task};
use serde_json::{Value, json};

use crate::app::FolioApp;
use crate::clock::Clock;
use crate::notebooks::{self, NotebookInfo, TrashedNotebook};

/// Bounds of the interval between automatic backups, in minutes (5 minutes to 30 days).
pub const MIN_EVERY: u32 = 5;
pub const MAX_EVERY: u32 = 30 * 1440;
pub const DEFAULT_EVERY: u32 = 1440;
pub const DEFAULT_KEEP: u32 = 10;
pub const MAX_KEEP: u32 = 99;
/// Units of the interval field: label and minutes.
/// The units of the interval field: (Spanish name, kept for old callers; use [`unit_label`], minutes in one).
pub const UNITS: [(&str, u32); 3] = [("minutos", 1), ("horas", 60), ("días", 1440)];

/// The name of unit `i` of [`UNITS`] in the interface language.
pub fn unit_label(i: usize) -> &'static str {
    match i {
        0 => folio_i18n::tr_static!("data-backup-unit-minutes"),
        1 => folio_i18n::tr_static!("data-backup-unit-hours"),
        _ => folio_i18n::tr_static!("data-backup-unit-days"),
    }
}
/// How often the app checks whether an automatic backup is due.
const CHECK_EVERY: Duration = Duration::from_secs(60);

// ------------------------------------------------------------------ preferences

#[derive(Clone, Debug, PartialEq)]
pub struct LastBackup {
    pub ms: i64,
    pub size: u64,
    pub path: PathBuf,
    pub marker: i64,
}

/// Backup settings of one notebook, kept next to it (`<notebook folder>/backups.json`), not inside it.
#[derive(Clone, Debug, PartialEq)]
pub struct BackupPrefs {
    pub enabled: bool,
    pub every_minutes: u32,
    /// None: the default folder.
    pub folder: Option<PathBuf>,
    pub keep: u32,
    pub last: Option<LastBackup>,
    /// When and why the last attempt failed, and whether it was an automatic one.
    pub last_error: Option<(i64, String, bool)>,
    /// The last one sent to Folio Cloud from here: when, and the notebook's change marker.
    pub cloud_last: Option<(i64, i64)>,
    /// Why the last one could not be sent, if none was sent since.
    pub cloud_error: Option<String>,
    /// Also on the server or NAS of this computer, if there is one (`far.rs`).
    pub far: bool,
    pub far_last: Option<(i64, i64)>,
    pub far_error: Option<String>,
}

impl Default for BackupPrefs {
    fn default() -> Self {
        Self { enabled: true, every_minutes: DEFAULT_EVERY, folder: None, keep: DEFAULT_KEEP, last: None, last_error: None, cloud_last: None, cloud_error: None, far: true, far_last: None, far_error: None }
    }
}

impl BackupPrefs {
    pub fn to_json(&self) -> Value {
        json!({
            "enabled": self.enabled,
            "everyMinutes": self.every_minutes,
            "folder": self.folder.as_ref().map(|p| p.to_string_lossy().into_owned()),
            "keep": self.keep,
            "last": self.last.as_ref().map(|l| json!({"ms": l.ms, "size": l.size, "path": l.path.to_string_lossy(), "marker": l.marker})),
            "lastError": self.last_error.as_ref().map(|(ms, m, auto)| json!({"ms": ms, "message": m, "auto": auto})),
            "cloudLast": self.cloud_last,
            "cloudError": self.cloud_error,
            "far": self.far,
            "farLast": self.far_last,
            "farError": self.far_error,
        })
    }

    /// Lenient: missing or odd fields keep their defaults; numbers are clamped to the allowed range.
    pub fn from_json(v: &Value) -> Self {
        let d = Self::default();
        let last = v.get("last").filter(|l| l.is_object()).and_then(|l| {
            Some(LastBackup {
                ms: l.get("ms")?.as_i64()?,
                size: l.get("size")?.as_u64()?,
                path: PathBuf::from(l.get("path")?.as_str()?),
                marker: l.get("marker").and_then(Value::as_i64).unwrap_or(0),
            })
        });
        let last_error = v.get("lastError").filter(|l| l.is_object()).and_then(|l| {
            Some((l.get("ms")?.as_i64()?, l.get("message")?.as_str()?.to_string(), l.get("auto").and_then(Value::as_bool).unwrap_or(true)))
        });
        Self {
            enabled: v.get("enabled").and_then(Value::as_bool).unwrap_or(d.enabled),
            every_minutes: v.get("everyMinutes").and_then(Value::as_u64).map(|n| (n as u32).clamp(MIN_EVERY, MAX_EVERY)).unwrap_or(d.every_minutes),
            folder: v.get("folder").and_then(Value::as_str).filter(|s| !s.is_empty()).map(PathBuf::from),
            keep: v.get("keep").and_then(Value::as_u64).map(|n| (n as u32).clamp(1, MAX_KEEP)).unwrap_or(d.keep),
            last,
            last_error,
            cloud_last: v.get("cloudLast").and_then(|l| Some((l.get(0)?.as_i64()?, l.get(1)?.as_i64()?))),
            cloud_error: v.get("cloudError").and_then(Value::as_str).map(str::to_string),
            far: v.get("far").and_then(Value::as_bool).unwrap_or(d.far),
            far_last: v.get("farLast").and_then(|l| Some((l.get(0)?.as_i64()?, l.get(1)?.as_i64()?))),
            far_error: v.get("farError").and_then(Value::as_str).map(str::to_string),
        }
    }

    fn path(dir: &Path) -> PathBuf {
        dir.join("backups.json")
    }

    pub fn load(dir: &Path) -> Self {
        folio_store::fs::read(Self::path(dir)).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).map(|v| Self::from_json(&v)).unwrap_or_default()
    }

    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        let tmp = dir.join("backups.json.tmp");
        folio_store::fs::write(&tmp, serde_json::to_vec_pretty(&self.to_json())?)?;
        folio_store::fs::rename(&tmp, Self::path(dir))
    }

    /// The folder in use.
    pub fn folder_in_use(&self) -> Option<PathBuf> {
        self.folder.clone().or_else(default_folder)
    }

    /// The last attempt failed (no success since).
    pub fn failed(&self) -> bool {
        match (&self.last_error, &self.last) {
            (Some((e, ..)), Some(l)) => *e > l.ms,
            (Some(_), None) => true,
            _ => false,
        }
    }
}

/// `Documents/Folio/Copias de seguridad` or `…/Backups`, by the installation's [`folio_i18n::names_lang`] (`Documents/Folio Nightly/…` for Folio Nightly, which keeps
/// everything apart from Folio) in the real Documents folder of the system, or `FOLIO_BACKUP_DIR`
/// (tests: never the owner's Documents).
pub fn default_folder() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("FOLIO_BACKUP_DIR").filter(|d| !d.is_empty()) {
        return Some(PathBuf::from(d));
    }
    // Linux without `user-dirs.dirs` (minimal desktops, containers) has no XDG Documents folder:
    // `~/Documents` is what xdg-user-dirs itself would create (its `user-dirs.defaults`).
    dirs::document_dir()
        .or_else(|| dirs::home_dir().map(|h| h.join("Documents")))
        .map(|d| d.join(crate::theme::app_name()).join(folio_i18n::tr_name!("names-backups")))
}

/// An automatic backup is due: on, and either none yet, or the interval has passed AND something changed.
pub fn is_due(p: &BackupPrefs, now_ms: i64, marker: i64) -> bool {
    p.enabled
        && match &p.last {
            None => true,
            Some(l) => marker != l.marker && now_ms - l.ms >= p.every_minutes as i64 * 60_000,
        }
}

/// The interval as the field shows it: (number, unit index into [`UNITS`]).
pub fn split_every(minutes: u32) -> (u32, usize) {
    if minutes.is_multiple_of(1440) {
        (minutes / 1440, 2)
    } else if minutes.is_multiple_of(60) {
        (minutes / 60, 1)
    } else {
        (minutes, 0)
    }
}

/// Minutes for what the person typed, or the sentence that says what is allowed.
pub fn parse_every(text: &str, unit: usize) -> Result<u32, &'static str> {
    let n: u64 = text.trim().parse().map_err(|_| folio_i18n::tr_static!("data-backup-every-integer"))?;
    let m = n.saturating_mul(UNITS[unit.min(2)].1 as u64);
    if m < MIN_EVERY as u64 || m > MAX_EVERY as u64 {
        return Err(folio_i18n::tr_static!("data-backup-every-range"));
    }
    Ok(m as u32)
}

/// «cada día», «cada 6 horas», «cada 30 minutos».
pub fn every_label(minutes: u32) -> String {
    let (n, u) = split_every(minutes);
    let count = n as i64;
    match u {
        0 => folio_i18n::tr!("data-backup-every-minutes", count = count),
        1 => folio_i18n::tr!("data-backup-every-hours", count = count),
        _ => folio_i18n::tr!("data-backup-every-days", count = count),
    }
}

/// Folder of the copies made before a notebook changes format: `Antes del formato <to>` in the backups
/// folder, or inside the notebook's own folder when there is no Documents folder.
fn migration_backup_dir(db: &Path, to: i64) -> PathBuf {
    let name = folio_i18n::tr_name!("names-before-format", version = to);
    match default_folder() {
        Some(root) => root.join(name),
        None => db.parent().unwrap_or(Path::new(".")).join(name),
    }
}

/// Hook of `folio_store::set_migration_backup_hook`: a full backup of the notebook before its format
/// changes (e.g. Quill's index tables). Without it, the open fails and the notebook stays as it was.
pub fn backup_before_migration(db: &Path, dek: Option<&Dek>, _from: i64, to: i64) -> anyhow::Result<()> {
    let dir = migration_backup_dir(db, to);
    folio_store::fs::create_dir_all(&dir)?;
    let nb_dir = db.parent().unwrap_or(Path::new("."));
    let id = nb_dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "notebook".into());
    let name = folio_store::fs::read(nb_dir.join("notebook.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|m| m.get("name").and_then(Value::as_str).map(str::to_string))
        .unwrap_or_else(|| id.clone());
    let now = crate::keys::now_ms();
    let src = backup::BackupSource { db, dek, notebook_id: &id, notebook_name: &name, app_version: env!("CARGO_PKG_VERSION") };
    backup::create_backup(&src, &dir, now, &file_stamp(now, 0), &|_, _, _| {}, &AtomicBool::new(false))?;
    Ok(())
}

/// Local `YYYY-MM-DD HH-MM-SS` (file names: no `:`).
pub fn file_stamp(ms: i64, offset_ms: i64) -> String {
    let local = ms + offset_ms;
    let (y, m, d) = folio_store::queries::civil_from_days(local.div_euclid(86_400_000));
    let s = local.rem_euclid(86_400_000) / 1000;
    format!("{y:04}-{m:02}-{d:02} {:02}-{:02}-{:02}", s / 3600, s / 60 % 60, s % 60)
}

/// «10 dic 2026, 14:30» in local time.
pub fn date_time_label(ms: i64, offset_ms: i64) -> String {
    let local = ms + offset_ms;
    let (y, m, d) = folio_store::queries::civil_from_days(local.div_euclid(86_400_000));
    let s = local.rem_euclid(86_400_000) / 1000;
    let month = folio_i18n::tr(&format!("common-month-short-{}", (m as usize).clamp(1, 12)));
    let time = format!("{:02}:{:02}", s / 3600, s / 60 % 60);
    folio_i18n::tr!("data-backup-datetime", day = d, month = month.as_str(), year = y, time = time.as_str())
}

/// «12,4 MB».
pub fn size_label(bytes: u64) -> String {
    let b = bytes as f64;
    let (v, u) = if b >= 1e9 { (b / 1e9, "GB") } else if b >= 1e6 { (b / 1e6, "MB") } else if b >= 1e3 { (b / 1e3, "kB") } else { (b, "bytes") };
    if u == "bytes" { folio_i18n::tr!("data-backup-size-bytes", count = bytes as i64) } else { format!("{} {u}", folio_i18n::decimal(v, 1)) }
}

/// The name of a restored notebook: «<nombre> (restaurada <fecha de la copia>)». The backup's date, not
/// today's: two copies restored the same day keep different names, and the name says which one it is.
pub fn restored_name(m: &Manifest, offset_ms: i64) -> String {
    folio_i18n::tr!("data-backup-restored-name", name = m.notebook_name.as_str(), date = date_time_label(m.created_ms, offset_ms).as_str())
}

/// A sentence for the person.
pub fn explain(e: &anyhow::Error) -> String {
    match e.downcast_ref::<BackupError>() {
        Some(b) => b.to_string(),
        None => format!("{e:#}"),
    }
}

// ------------------------------------------------------------------ state

/// Progress shared with a background job.
#[derive(Default)]
pub struct Prog {
    phase: AtomicU8,
    done: AtomicU64,
    total: AtomicU64,
}

impl Prog {
    pub fn set(&self, phase: Phase, done: u64, total: u64) {
        self.phase.store(phase as u8, Ordering::Relaxed);
        self.done.store(done, Ordering::Relaxed);
        self.total.store(total, Ordering::Relaxed);
    }
    pub fn fraction(&self) -> f32 {
        let t = self.total.load(Ordering::Relaxed);
        if t == 0 { 0. } else { (self.done.load(Ordering::Relaxed) as f64 / t as f64).clamp(0., 1.) as f32 }
    }
    pub fn phase(&self) -> Phase {
        match self.phase.load(Ordering::Relaxed) {
            1 => Phase::Verifying,
            2 => Phase::Restoring,
            _ => Phase::Copying,
        }
    }
}

/// A backup being made.
pub struct Job {
    pub notebook_id: String,
    pub prog: Arc<Prog>,
    pub cancel: Arc<AtomicBool>,
    _task: Task<()>,
}

pub enum RestoreStep {
    /// One of Folio Cloud: whether to bring it.
    CloudConfirm(folio_sync::CloudBackup),
    /// The same, one of the server or NAS.
    FarConfirm(folio_store::backup_far::FarBackup),
    Fetching,
    Checking,
    Confirm { manifest: Manifest, size: u64, new_name: String },
    Restoring { new_name: String },
    Done { info: NotebookInfo, encrypted: bool },
    Failed(String),
    /// Getting what can be read of a damaged notebook into a new one (`rescue.rs`), and how it went.
    Rescuing { name: String },
    Rescued { info: NotebookInfo, out: folio_store::rescue::Rescued },
}

/// The restore dialog.
pub struct RestoreFlow {
    pub path: PathBuf,
    pub step: RestoreStep,
    pub prog: Arc<Prog>,
    pub cancel: Arc<AtomicBool>,
    pub(crate) task: Option<Task<()>>,
    /// Where a backup brought from Folio Cloud is, and that it was already said yes to.
    pub(crate) brought: Option<crate::cloud::copies::Scratch>,
}

/// What the open notebook needs to be backed up, captured so it can run after the notebook closes.
#[derive(Clone)]
pub struct Target {
    pub db: PathBuf,
    pub dir: PathBuf,
    pub id: String,
    pub name: String,
    pub dek: Option<Dek>,
}

pub struct BackupState {
    pub job: Option<Job>,
    /// Preferences of the open notebook (cached; written through on every change).
    pub prefs: Option<(PathBuf, BackupPrefs)>,
    /// The folder in use exists (checked now and then, not on every frame).
    pub folder_ok: bool,
    pub list: Vec<BackupEntry>,
    pub list_task: Option<Task<()>>,
    last_check: Option<Instant>,
    check_task: Option<Task<()>>,
    pub restore: Option<RestoreFlow>,
    pub restore_presence: Presence,
    /// «Papelera de libretas»: the list while the dialog shows.
    pub trash: Vec<TrashedNotebook>,
    pub trash_presence: Presence,
    pub purge_target: Option<TrashedNotebook>,
    pub purge_presence: Presence,
    /// The notebook could not be opened: the main area offers a way out.
    pub open_error: Option<String>,
    /// … because its file is damaged.
    pub open_damaged: bool,
    /// The notebook being opened (`rescue.rs`: what can be done if it does not open), with its latest backup.
    pub opening: Option<(NotebookInfo, Option<BackupEntry>)>,
    /// Looks now and then whether the file of the open notebook is sound.
    pub health: Option<Task<()>>,
    /// The first open finished (opened, needs a password, none exists, or failed): a backup file given
    /// at start may be shown from now on (never over the unlock screen).
    pub settled: bool,
}

impl BackupState {
    /// The notebook closes: a backup under way stops.
    pub(crate) fn stop_job(&self) {
        if let Some(j) = &self.job {
            j.cancel.store(true, Ordering::Relaxed);
        }
    }
}

impl Default for BackupState {
    fn default() -> Self {
        Self {
            job: None,
            prefs: None,
            folder_ok: true,
            list: Vec::new(),
            list_task: None,
            last_check: None,
            check_task: None,
            restore: None,
            restore_presence: Presence::new(false),
            trash: Vec::new(),
            trash_presence: Presence::new(false),
            purge_target: None,
            purge_presence: Presence::new(false),
            open_error: None,
            open_damaged: false,
            opening: None,
            health: None,
            settled: false,
        }
    }
}

/// What the settings ask for.
#[derive(Clone, Debug)]
pub enum BackupAction {
    SetEnabled(bool),
    SetEvery(u32),
    SetKeep(u32),
    ChangeFolder,
    DefaultFolder,
    OpenFolder,
    CreateNow,
    Cancel,
    Restore(PathBuf),
    RestoreFromFile,
    OpenTrash,
    DeleteNotebook,
    /// The pane is on screen: ask for what Folio Cloud has.
    Shown,
    CloudNow,
    CloudCancel,
    CloudRestore(folio_sync::CloudBackup),
    CloudDelete(folio_sync::CloudBackup),
    /// The server or NAS: the one to use from now on (it already answered), or none.
    FarSet(Option<crate::far::Config>),
    FarOn(bool),
    FarNow,
    FarCancel,
    FarRestore(folio_store::backup_far::FarBackup),
}

/// A snapshot of everything the settings pane shows.
#[derive(Clone, Debug, Default)]
pub struct BackupPane {
    pub has_notebook: bool,
    pub notebook_name: String,
    pub notebook_id: String,
    pub encrypted: bool,
    pub prefs: BackupPrefs,
    pub folder: Option<PathBuf>,
    pub folder_ok: bool,
    pub custom_folder: bool,
    pub list: Vec<BackupEntry>,
    /// (label, fraction) of the backup running for this notebook.
    pub running: Option<(String, f32)>,
    pub meeting_busy: bool,
    pub offset_ms: i64,
    /// `None`: the notebook is not in Folio Cloud.
    pub cloud: Option<crate::cloud::copies::CloudPane>,
    /// `None`: none was set up.
    pub far: Option<crate::far::FarPane>,
}

fn progress_label(p: &Prog, what: &str) -> String {
    let pct = (p.fraction() * 100.).round() as u32;
    match p.phase() {
        Phase::Verifying => folio_i18n::tr!("data-backup-progress-verifying", what = what, pct = pct),
        _ => folio_i18n::tr!("data-backup-progress-copying", what = what, pct = pct),
    }
}

// ------------------------------------------------------------------ the app

impl FolioApp {
    /// The open notebook, for a backup (None: none open, locked, or in memory).
    pub(crate) fn backup_target(&self) -> Option<Target> {
        let db = self.db.clone().filter(|_| !self.in_memory)?;
        let dir = db.parent()?.to_path_buf();
        let dek = if self.current_is_encrypted() { Some(crate::keys::key_of(&db)?) } else { None };
        Some(Target { db, dir, id: self.notebook_id.clone()?, name: self.notebook_name.to_string(), dek })
    }

    /// A notebook was opened: load its backup settings and list.
    pub(crate) fn backup_notebook_opened(&mut self, cx: &mut Context<Self>) {
        self.bk.prefs = self.db.as_ref().and_then(|db| db.parent()).map(|d| (d.to_path_buf(), BackupPrefs::load(d)));
        self.bk.last_check = None;
        self.bk.open_error = None;
        self.cloud_ui.copies.look_again();
        self.far.look_again();
        self.refresh_backup_folder_state();
        self.refresh_backup_list(cx);
    }

    /// Look at once whether something is due.
    pub(crate) fn backup_check_now(&mut self) {
        self.cloud_ui.copies.look_again();
        self.far.look_again();
        self.bk.last_check = None;
    }

    fn refresh_backup_folder_state(&mut self) {
        // The default folder is created on use; a chosen one must exist.
        self.bk.folder_ok = match self.bk.prefs.as_ref().map(|(_, p)| p.folder.clone()) {
            Some(Some(f)) => folio_store::fs::is_dir(&f),
            _ => true,
        };
    }

    /// Edit the open notebook's backup settings and save them.
    pub(crate) fn edit_backup_prefs(&mut self, f: impl FnOnce(&mut BackupPrefs), cx: &mut Context<Self>) {
        let Some((dir, p)) = self.bk.prefs.as_mut() else { return };
        f(p);
        if let Err(e) = p.save(dir) {
            crate::diag::warn("backups: could not save backup settings", &[("notebook", dir.as_path().into()), ("error", crate::diag::err(&e))]);
        }
        self.refresh_backup_folder_state();
        self.push_backup_pane(cx);
        cx.notify();
    }

    /// Record the outcome of a backup in the settings of the notebook in `dir` (open or not).
    pub(crate) fn record_backup(&mut self, dir: &Path, f: impl FnOnce(&mut BackupPrefs), cx: &mut Context<Self>) {
        match self.bk.prefs.as_ref().filter(|(d, _)| d == dir) {
            Some(_) => self.edit_backup_prefs(f, cx),
            None => {
                let mut p = BackupPrefs::load(dir);
                f(&mut p);
                if folio_store::fs::is_dir(&dir) {
                    let _ = p.save(dir);
                }
            }
        }
    }

    pub(crate) fn refresh_backup_list(&mut self, cx: &mut Context<Self>) {
        let Some((_, p)) = &self.bk.prefs else {
            self.bk.list.clear();
            return;
        };
        let (Some(folder), Some(id)) = (p.folder_in_use(), self.notebook_id.clone()) else { return };
        self.bk.list_task = Some(cx.spawn(async move |this, cx| {
            let list = cx.background_spawn(async move { backup::list_backups(&folder, Some(&id)) }).await;
            this.update(cx, |this, cx| {
                this.bk.list = list;
                this.push_backup_pane(cx);
            })
            .ok();
        }));
    }

    /// What the settings pane shows now.
    pub(crate) fn backup_pane(&self, cx: &Context<Self>) -> BackupPane {
        let prefs = self.bk.prefs.as_ref().map(|(_, p)| p.clone()).unwrap_or_default();
        let running = self.bk.job.as_ref().filter(|j| Some(&j.notebook_id) == self.notebook_id.as_ref()).map(|j| (progress_label(&j.prog, &folio_i18n::tr!("data-backup-what-notebook")), j.prog.fraction()));
        BackupPane {
            has_notebook: self.bk.prefs.is_some(),
            notebook_name: self.notebook_name.to_string(),
            notebook_id: self.notebook_id.clone().unwrap_or_default(),
            encrypted: self.current_is_encrypted(),
            folder: prefs.folder_in_use(),
            custom_folder: prefs.folder.is_some(),
            folder_ok: self.bk.folder_ok,
            prefs,
            list: self.bk.list.clone(),
            running,
            meeting_busy: self.meet.busy(),
            offset_ms: Clock::now().offset_ms,
            cloud: self.cloud_copies_pane(cx),
            far: self.far_pane(),
        }
    }

    pub(crate) fn push_backup_pane(&mut self, cx: &mut Context<Self>) {
        if let Some(v) = self.sec.settings.clone() {
            let pane = self.backup_pane(cx);
            v.update(cx, |v, cx| v.set_backups(pane, cx));
        }
    }

    /// Every 120 ms (from `tick`): progress, files to open, and now and then the automatic backup.
    pub(crate) fn backup_tick(&mut self, cx: &mut Context<Self>) {
        if self.bk.job.is_some() || self.cloud_ui.copies.job.is_some() || self.far.running() {
            self.push_backup_pane(cx);
            cx.notify();
        }
        if matches!(self.bk.restore.as_ref().map(|r| &r.step), Some(RestoreStep::Fetching | RestoreStep::Checking | RestoreStep::Restoring { .. } | RestoreStep::Rescuing { .. })) {
            cx.notify();
        }
        // A backup file given on the command line, by a second launch or by the OS: never over the
        // unlock screen (the lock is not bypassed), and only once the start has settled.
        if self.bk.settled && !self.is_locked() && !self.bk.restore_presence.is_open() && crate::file_assoc::has_pending() {
            let mut files = crate::file_assoc::take_pending();
            if let Some(first) = (!files.is_empty()).then(|| files.remove(0)) {
                for f in files {
                    crate::file_assoc::queue_open(f);
                }
                // The CI smoke tests look for this line on stderr (no path: logs may be shared).
                eprintln!("[folio] restore flow opened for a backup file");
                crate::diag::info("backups: opening the restore flow for a backup file", &[("file", first.as_path().into())]);
                self.start_restore(first, cx);
            }
        }
        let due = self.bk.last_check.is_none_or(|t| t.elapsed() >= CHECK_EVERY);
        if due && self.bk.prefs.is_some() {
            self.bk.last_check = Some(Instant::now());
            self.refresh_backup_folder_state();
            if let Some(t) = self.backup_target() {
                self.maybe_auto_backup(t.clone(), cx);
                self.maybe_cloud_copy(t.clone(), cx);
                self.maybe_far_copy(t, cx);
            }
        }
    }

    /// Run an automatic backup of `t` if one is due (also called when the notebook closes or locks).
    pub(crate) fn maybe_auto_backup(&mut self, t: Target, cx: &mut Context<Self>) {
        // A browser has no folder of the user's to leave them in.
        if cfg!(target_arch = "wasm32") {
            return;
        }
        if self.bk.job.is_some() || self.bk.check_task.is_some() || self.meet.busy() || self.sec.busy {
            return;
        }
        let prefs = BackupPrefs::load(&t.dir);
        if !prefs.enabled {
            return;
        }
        let (db, dek) = (t.db.clone(), t.dek.clone());
        self.bk.check_task = Some(cx.spawn(async move |this, cx| {
            let marker = cx.background_spawn(async move { backup::change_marker(&db, dek.as_ref()) }).await;
            this.update(cx, |this, cx| {
                this.bk.check_task = None;
                match marker {
                    Ok(m) if is_due(&prefs, crate::keys::now_ms(), m) => this.start_backup(t, true, cx),
                    Ok(_) => {}
                    Err(e) => crate::diag::warn("backups: could not check whether a backup is due", &[("error", crate::diag::err(&e))]),
                }
            })
            .ok();
        }));
    }

    /// Make a backup of `t` now (automatic or «Crear copia ahora»).
    pub(crate) fn start_backup(&mut self, t: Target, auto: bool, cx: &mut Context<Self>) {
        if self.bk.job.is_some() {
            return;
        }
        if self.meet.busy() {
            if !auto {
                self.toast_info(folio_i18n::tr!("data-backup-after-meeting"), cx);
            }
            return;
        }
        let prefs = BackupPrefs::load(&t.dir);
        let Some(folder) = prefs.folder_in_use() else {
            self.backup_failed(&t.dir, folio_i18n::tr!("data-backup-no-documents-choose"), auto, cx);
            return;
        };
        if prefs.folder.is_none() {
            if let Err(e) = folio_store::fs::create_dir_all(&folder) {
                self.backup_failed(&t.dir, folio_i18n::tr!("data-backup-folder-create-failed", folder = folder.display().to_string().as_str(), error = e.to_string().as_str()), auto, cx);
                return;
            }
        } else if !folio_store::fs::is_dir(&folder) {
            self.backup_failed(&t.dir, folio_i18n::tr!("data-backup-folder-unavailable", folder = folder.display().to_string().as_str()), auto, cx);
            return;
        }
        crate::diag::info("backups: backup started", &[("kind", if auto { "auto" } else { "manual" }.into()), ("encrypted", t.dek.is_some().into()), ("dir", folder.as_path().into()), ("keep", prefs.keep.into())]);
        let prog = Arc::new(Prog::default());
        let cancel = Arc::new(AtomicBool::new(false));
        let (p2, c2, keep) = (prog.clone(), cancel.clone(), prefs.keep as usize);
        let (id, dir) = (t.id.clone(), t.dir.clone());
        let stamp = file_stamp(crate::keys::now_ms(), Clock::now().offset_ms);
        let t0 = Instant::now();
        let task = cx.spawn(async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    let src = backup::BackupSource {
                        db: &t.db,
                        dek: t.dek.as_ref(),
                        notebook_id: &t.id,
                        notebook_name: &t.name,
                        app_version: env!("CARGO_PKG_VERSION"),
                    };
                    let done = backup::create_backup(&src, &folder, crate::keys::now_ms(), &stamp, &|ph, d, tot| p2.set(ph, d, tot), &c2)?;
                    // Only now, with the new one verified, the oldest go.
                    if let Err(e) = backup::prune_backups(&folder, &t.id, keep) {
                        crate::diag::warn("backups: could not delete old backups", &[("dir", folder.as_path().into()), ("keep", keep.into()), ("error", crate::diag::err(&e))]);
                    }
                    anyhow::Ok(done)
                })
                .await;
            this.update(cx, |this, cx| {
                this.bk.job = None;
                match res {
                    Ok(done) => {
                        crate::diag::info("backups: backup done", &[("kind", if auto { "auto" } else { "manual" }.into()), ("path", done.path.as_path().into()), ("bytes", done.size.into()), ("ms", crate::diag::since(t0))]);
                        let last = LastBackup { ms: done.manifest.created_ms, size: done.size, path: done.path.clone(), marker: done.manifest.change_marker };
                        this.record_backup(&dir, |p| {
                            p.last = Some(last);
                            p.last_error = None;
                        }, cx);
                        if !auto {
                            this.toast_info(folio_i18n::tr!("data-backup-created", size = size_label(done.size).as_str()), cx);
                        }
                    }
                    Err(e) if matches!(e.downcast_ref::<BackupError>(), Some(BackupError::Cancelled)) => {
                        crate::diag::info("backups: backup cancelled by the user", &[("kind", if auto { "auto" } else { "manual" }.into()), ("ms", crate::diag::since(t0))]);
                        this.toast_info(folio_i18n::tr!("data-backup-cancelled"), cx);
                    }
                    Err(e) => {
                        crate::diag::error("backups: backup failed", &[("kind", if auto { "auto" } else { "manual" }.into()), ("cause", crate::diag::err(&e)), ("ms", crate::diag::since(t0))]);
                        this.backup_failed(&dir, explain(&e), auto, cx)
                    }
                }
                this.refresh_backup_list(cx);
                this.push_backup_pane(cx);
                cx.notify();
            })
            .ok();
        });
        self.bk.job = Some(Job { notebook_id: id, prog, cancel, _task: task });
        self.push_backup_pane(cx);
        cx.notify();
    }

    fn backup_failed(&mut self, dir: &Path, message: String, auto: bool, cx: &mut Context<Self>) {
        crate::diag::warn("backups: failed-backup notice recorded in the notebook", &[("automatic", auto.into()), ("chars", message.chars().count().into())]);
        let now = crate::keys::now_ms();
        self.record_backup(dir, |p| p.last_error = Some((now, message.clone(), auto)), cx);
        self.connect.update(cx, |l, cx| l.trouble(folio_i18n::tr!("connect-say-copy-failed"), cx));
        if !auto {
            self.toast_error(folio_i18n::tr!("data-backup-failed", message = message.as_str()), cx);
        }
        cx.notify();
    }

    /// The notebook closes or locks: back it up if a backup is due (runs after it closed).
    pub(crate) fn backup_on_leave(&mut self, t: Option<Target>, cx: &mut Context<Self>) {
        if let Some(t) = t {
            self.maybe_auto_backup(t, cx);
        }
    }

    // -- settings ----------------------------------------------------------------------------

    pub(crate) fn backup_action(&mut self, a: BackupAction, cx: &mut Context<Self>) {
        match a {
            BackupAction::SetEnabled(on) => self.edit_backup_prefs(|p| p.enabled = on, cx),
            BackupAction::SetEvery(m) => self.edit_backup_prefs(|p| p.every_minutes = m.clamp(MIN_EVERY, MAX_EVERY), cx),
            BackupAction::SetKeep(n) => self.edit_backup_prefs(|p| p.keep = n.clamp(1, MAX_KEEP), cx),
            BackupAction::DefaultFolder => {
                self.edit_backup_prefs(|p| p.folder = None, cx);
                self.refresh_backup_list(cx);
            }
            BackupAction::ChangeFolder => {
                let forced = test_pick("FOLIO_TEST_PICK_FOLDER");
                let ask = forced.is_none().then(|| {
                    crate::picker::paths(cx, gpui::PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some(folio_i18n::tr!("data-backup-use-folder").into()) })
                });
                cx.spawn(async move |this, cx| {
                    let picked = match (forced, ask) {
                        (Some(p), _) => Some(p),
                        (None, Some(rx)) => rx.await.ok().and_then(|r| r.ok()).flatten().and_then(|v| v.into_iter().next()),
                        _ => None,
                    };
                    let Some(dir) = picked else { return };
                    this.update(cx, |this, cx| {
                        this.edit_backup_prefs(|p| p.folder = Some(dir), cx);
                        this.refresh_backup_list(cx);
                    })
                    .ok();
                })
                .detach();
            }
            BackupAction::OpenFolder => {
                let Some(folder) = self.bk.prefs.as_ref().and_then(|(_, p)| p.folder_in_use()) else { return };
                if self.bk.prefs.as_ref().is_some_and(|(_, p)| p.folder.is_none()) {
                    let _ = folio_store::fs::create_dir_all(&folder);
                }
                if folio_store::fs::is_dir(&folder) {
                    crate::kinds::open_path(cx, &folder);
                } else {
                    self.toast_error(folio_i18n::tr!("data-backup-folder-na"), cx);
                }
            }
            BackupAction::CreateNow => {
                if let Some(t) = self.backup_target() {
                    self.start_backup(t, false, cx);
                }
            }
            BackupAction::Cancel => {
                if let Some(j) = &self.bk.job {
                    j.cancel.store(true, Ordering::Relaxed);
                }
            }
            BackupAction::Restore(p) => self.start_restore(p, cx),
            BackupAction::RestoreFromFile => self.pick_backup_file(cx),
            BackupAction::OpenTrash => self.open_notebook_trash(cx),
            BackupAction::DeleteNotebook => {
                if let Some(id) = self.notebook_id.clone() {
                    self.trash_notebook(&id, cx);
                }
            }
            BackupAction::Shown => {
                self.cloud.update(cx, |c, cx| c.refresh_info(cx));
                self.load_cloud_copies(cx);
                self.load_far_copies(cx);
            }
            BackupAction::CloudNow => {
                if let Some(t) = self.backup_target() {
                    self.send_cloud_copy(t, false, cx);
                }
            }
            BackupAction::CloudCancel => self.cancel_cloud_copy(cx),
            BackupAction::CloudRestore(b) => self.ask_cloud_restore(b, cx),
            BackupAction::CloudDelete(b) => self.delete_cloud_copy(b, cx),
            BackupAction::FarSet(c) => self.set_far(c, cx),
            BackupAction::FarOn(on) => {
                self.edit_backup_prefs(|p| p.far = on, cx);
                self.far.look_again();
                self.backup_check_now();
            }
            BackupAction::FarNow => {
                if let Some(t) = self.backup_target() {
                    self.send_far_copy(t, false, cx);
                }
            }
            BackupAction::FarCancel => self.far.cancel(),
            BackupAction::FarRestore(b) => self.ask_far_restore(b, cx),
        }
    }

    /// «Restaurar desde un archivo…»: pick a `.foliobackup`, then the restore flow.
    pub(crate) fn pick_backup_file(&mut self, cx: &mut Context<Self>) {
        let forced = test_pick("FOLIO_TEST_PICK_BACKUP");
        let ask = forced.is_none().then(|| {
            crate::picker::paths(cx, gpui::PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some(folio_i18n::tr!("data-backup-restore-prompt").into()) })
        });
        cx.spawn(async move |this, cx| {
            let picked = match (forced, ask) {
                (Some(p), _) => Some(p),
                (None, Some(rx)) => rx.await.ok().and_then(|r| r.ok()).flatten().and_then(|v| v.into_iter().next()),
                _ => None,
            };
            if let Some(p) = picked {
                this.update(cx, |this, cx| this.start_restore(p, cx)).ok();
            }
        })
        .detach();
    }

    // -- restore -----------------------------------------------------------------------------

    /// Check a backup file and show what it is; nothing is created until the person confirms.
    pub(crate) fn start_restore(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.restore_running() {
            self.toast_info(folio_i18n::tr!("data-backup-already-restoring"), cx);
            return;
        }
        self.check_restore(path, None, cx);
    }

    /// One is being brought, checked or restored.
    pub(crate) fn restore_running(&self) -> bool {
        matches!(self.bk.restore.as_ref().map(|r| &r.step), Some(RestoreStep::Fetching | RestoreStep::Checking | RestoreStep::Restoring { .. } | RestoreStep::Rescuing { .. }))
    }

    /// `brought`: it comes from Folio Cloud, and restoring it was already asked.
    pub(crate) fn check_restore(&mut self, path: PathBuf, brought: Option<crate::cloud::copies::Scratch>, cx: &mut Context<Self>) {
        let prog = Arc::new(Prog::default());
        let cancel = Arc::new(AtomicBool::new(false));
        let (p2, c2, file) = (prog.clone(), cancel.clone(), path.clone());
        let task = cx.spawn(async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    let m = backup::verify_file(&file, &|ph, d, t| p2.set(ph, d, t), &c2)?;
                    let size = folio_store::fs::metadata(&file)?.len();
                    anyhow::Ok((m, size))
                })
                .await;
            this.update(cx, |this, cx| {
                let Some(flow) = this.bk.restore.as_mut() else { return };
                flow.step = match res {
                    Ok((manifest, size)) => {
                        let new_name = restored_name(&manifest, Clock::now().offset_ms);
                        RestoreStep::Confirm { manifest, size, new_name }
                    }
                    Err(e) if matches!(e.downcast_ref::<BackupError>(), Some(BackupError::Cancelled)) => {
                        this.close_restore(cx);
                        return;
                    }
                    Err(e) => {
                        crate::diag::warn("backups: backup file is not valid", &[("cause", crate::diag::err(&e))]);
                        RestoreStep::Failed(explain(&e))
                    }
                };
                flow.task = None;
                if flow.brought.is_some() {
                    this.confirm_restore(cx);
                }
                cx.notify();
            })
            .ok();
        });
        self.only_flow(crate::ask::Flow::Restore, cx);
        self.bk.restore = Some(RestoreFlow { path, step: RestoreStep::Checking, prog, cancel, task: Some(task), brought });
        let hold = tokens(cx).motion_base;
        self.bk.restore_presence.set(true, hold, cx);
        cx.notify();
    }

    /// «Restaurar como libreta nueva».
    pub(crate) fn confirm_restore(&mut self, cx: &mut Context<Self>) {
        let Some(data) = self.data_dir_for_menu() else { return };
        let Some(flow) = self.bk.restore.as_mut() else { return };
        let RestoreStep::Confirm { new_name, manifest, .. } = &flow.step else { return };
        let (name, encrypted) = (new_name.clone(), manifest.encrypted);
        flow.step = RestoreStep::Restoring { new_name: name.clone() };
        flow.prog = Arc::new(Prog::default());
        let (p2, c2, file) = (flow.prog.clone(), flow.cancel.clone(), flow.path.clone());
        let t0 = Instant::now();
        flow.task = Some(cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { restore_as_new_notebook(&data, &file, &name, &|ph, d, t| p2.set(ph, d, t), &c2) }).await;
            this.update(cx, |this, cx| {
                let Some(flow) = this.bk.restore.as_mut() else { return };
                flow.task = None;
                flow.step = match res {
                    Ok(info) => {
                        crate::diag::info("backups: backup restored as a new notebook", &[("notebook", info.db.as_path().into()), ("encrypted", encrypted.into()), ("ms", crate::diag::since(t0))]);
                        RestoreStep::Done { info, encrypted }
                    }
                    Err(e) if matches!(e.downcast_ref::<BackupError>(), Some(BackupError::Cancelled)) => {
                        this.close_restore(cx);
                        return;
                    }
                    Err(e) => {
                        crate::diag::error("backups: could not restore backup", &[("cause", crate::diag::err(&e)), ("ms", crate::diag::since(t0))]);
                        RestoreStep::Failed(explain(&e))
                    }
                };
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    pub(crate) fn cancel_restore(&mut self, cx: &mut Context<Self>) {
        match self.bk.restore.as_ref().map(|r| &r.step) {
            // Dropping the task stops it.
            Some(RestoreStep::Fetching) => {
                if let Some(r) = &mut self.bk.restore {
                    r.cancel.store(true, Ordering::Relaxed);
                    r.task = None;
                }
                self.close_restore(cx);
            }
            Some(RestoreStep::Checking | RestoreStep::Restoring { .. }) => {
                if let Some(r) = &self.bk.restore {
                    r.cancel.store(true, Ordering::Relaxed);
                }
            }
            _ => self.close_restore(cx),
        }
    }

    pub(crate) fn close_restore(&mut self, cx: &mut Context<Self>) {
        let hold = tokens(cx).motion_base;
        // The dialog keeps its content while it leaves (`backup_overlays` drops it afterwards).
        self.bk.restore_presence.set(false, hold, cx);
        cx.notify();
    }

    /// «Abrir» after restoring: an encrypted one asks for its password, as any other.
    pub(crate) fn open_restored(&mut self, cx: &mut Context<Self>) {
        let Some(RestoreStep::Done { info, .. } | RestoreStep::Rescued { info, .. }) = self.bk.restore.as_ref().map(|r| &r.step) else { return };
        let id = info.id.clone();
        self.close_restore(cx);
        self.leave_create_flow(cx);
        self.cloud_ui.space = None;
        self.close_settings_tab(cx);
        self.switch_notebook(&id, cx);
    }

    // -- notebook trash ----------------------------------------------------------------------

    pub(crate) fn open_notebook_trash(&mut self, cx: &mut Context<Self>) {
        self.bk.trash = self.data_dir_for_menu().map(|d| notebooks::list_trash(&d)).unwrap_or_default();
        let hold = tokens(cx).motion_base;
        self.bk.trash_presence.set(true, hold, cx);
        cx.notify();
    }

    pub(crate) fn close_notebook_trash(&mut self, cx: &mut Context<Self>) {
        let hold = tokens(cx).motion_base;
        self.bk.trash_presence.set(false, hold, cx);
    }

    pub(crate) fn restore_trashed(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(data) = self.data_dir_for_menu() else { return };
        let name = self.bk.trash.iter().find(|t| t.id == id).map(|t| t.name.clone()).unwrap_or_default();
        match notebooks::restore_from_trash(&data, id) {
            Ok(()) => {
                self.bk.trash = notebooks::list_trash(&data);
                self.toast_info(folio_i18n::tr!("data-backup-nb-restored", name = name.as_str()), cx);
                // With nothing open (the create screen), open it straight away.
                if self.notebook_id.is_none() && !self.is_locked() {
                    self.close_notebook_trash(cx);
                    self.leave_create_flow(cx);
                    self.switch_notebook(id, cx);
                }
            }
            Err(e) => self.toast_error(folio_i18n::tr!("data-backup-nb-restore-failed", name = name.as_str(), error = e.to_string().as_str()), cx),
        }
        cx.notify();
    }

    pub(crate) fn ask_purge(&mut self, id: &str, cx: &mut Context<Self>) {
        self.bk.purge_target = self.bk.trash.iter().find(|t| t.id == id).cloned();
        let hold = tokens(cx).motion_base;
        self.bk.purge_presence.set(true, hold, cx);
    }

    pub(crate) fn cancel_purge(&mut self, cx: &mut Context<Self>) {
        let hold = tokens(cx).motion_base;
        self.bk.purge_presence.set(false, hold, cx);
    }

    pub(crate) fn do_purge(&mut self, cx: &mut Context<Self>) {
        self.cancel_purge(cx);
        let (Some(t), Some(data)) = (self.bk.purge_target.clone(), self.data_dir_for_menu()) else { return };
        match notebooks::purge(&data, &t.id) {
            Ok(()) => self.toast_info(folio_i18n::tr!("data-backup-nb-purged", name = t.name.as_str()), cx),
            Err(e) => self.toast_error(folio_i18n::tr!("data-backup-nb-purge-failed", name = t.name.as_str(), error = e.to_string().as_str()), cx),
        }
        self.bk.trash = notebooks::list_trash(&data);
        cx.notify();
    }
}

/// Make the new notebook and restore into it; on any error the half-made folder goes.
pub fn restore_as_new_notebook(data: &Path, file: &Path, name: &str, progress: backup::Progress, cancel: &AtomicBool) -> anyhow::Result<NotebookInfo> {
    crate::paths::guard_not_old_app_data(data).map_err(|e| anyhow::anyhow!(e))?;
    let info = notebooks::create(data, name)?;
    match backup::restore_backup(file, &info.db, progress, cancel).and_then(|_| Ok(notebooks::mark_unopened(&info)?)) {
        Ok(()) => Ok(info),
        Err(e) => {
            // Only ever the folder this call just created inside our own data dir.
            if let Err(r) = folio_store::fs::remove_dir_all(&info.dir) {
                crate::diag::warn("backups: could not clean up the folder of a failed restore", &[("dir", info.dir.as_path().into()), ("error", crate::diag::err(&r))]);
            }
            Err(e)
        }
    }
}

/// Debug builds: a path given by the environment instead of the native picker (automated runs).
pub(crate) fn test_pick(var: &str) -> Option<PathBuf> {
    if !cfg!(debug_assertions) {
        return None;
    }
    std::env::var_os(var).filter(|v| !v.is_empty()).map(PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_bounds() {
        let d = BackupPrefs::default();
        assert!(d.enabled && d.every_minutes == 1440 && d.keep == 10 && d.folder.is_none());
        let odd = BackupPrefs::from_json(&json!({"everyMinutes": 1, "keep": 500, "enabled": "yes"}));
        assert_eq!((odd.every_minutes, odd.keep, odd.enabled), (MIN_EVERY, MAX_KEEP, true));
        let p = BackupPrefs { folder: Some("X:/copias".into()), keep: 3, last: Some(LastBackup { ms: 5, size: 9, path: "a".into(), marker: 2 }), last_error: Some((7, "x".into(), true)), ..d };
        assert_eq!(BackupPrefs::from_json(&p.to_json()), p);
        assert!(p.failed());
    }

    #[test]
    fn the_interval_is_a_number_and_a_unit() {
        assert_eq!(parse_every("1", 2), Ok(1440));
        assert_eq!(parse_every(" 6 ", 1), Ok(360));
        assert_eq!(parse_every("5", 0), Ok(5));
        assert!(parse_every("4", 0).is_err());
        assert!(parse_every("31", 2).is_err());
        assert!(parse_every("x", 0).is_err());
        assert_eq!(split_every(1440), (1, 2));
        assert_eq!(split_every(360), (6, 1));
        assert_eq!(split_every(90), (90, 0));
        assert_eq!(every_label(1440), "cada día");
        assert_eq!(every_label(360), "cada 6 horas");
        assert_eq!(every_label(30), "cada 30 minutos");
    }

    #[test]
    fn due_only_after_the_interval_and_a_change() {
        let mut p = BackupPrefs::default();
        assert!(is_due(&p, 0, 0), "first backup");
        p.last = Some(LastBackup { ms: 0, size: 1, path: "a".into(), marker: 10 });
        let day = 86_400_000;
        assert!(!is_due(&p, day - 1, 11), "interval not over");
        assert!(!is_due(&p, day, 10), "nothing changed");
        assert!(is_due(&p, day, 11));
        p.enabled = false;
        assert!(!is_due(&p, day, 11));
    }

    #[test]
    fn labels() {
        assert_eq!(file_stamp(0, 3_600_000), "1970-01-01 01-00-00");
        assert_eq!(date_time_label(0, 0), "1 ene 1970, 00:00");
        assert_eq!(size_label(12_400_000), "12,4 MB");
        assert_eq!(size_label(10), "10 bytes");
    }
}
