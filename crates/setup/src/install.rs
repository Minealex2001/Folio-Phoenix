//! Installing, updating and uninstalling (docs/INSTALADOR.md, «Lo que deja instalado», «Folio abierto»,
//! «Desinstalar», «Paso desde Inno Setup»). No window here: the interface and `--silent` both call this.
//!
//! Nothing is left half done. The payload is unpacked into a sibling folder first (the long part, where a full disk
//! or a cancel happens); only then is an Inno Setup installation retired and the files moved into place, one
//! top-level entry at a time, with every move written down so a failure moves everything back. Shortcuts and the
//! «Aplicaciones» entry keep what they replaced until the end for the same reason. Folio's data folder is never
//! touched.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, anyhow};
use folio_i18n::Lang;
use serde::{Deserialize, Serialize};

use crate::identity::{self, Identity};
use crate::payload::{self, Footer};
use crate::sys::{Exit, RegValue, RegValues, Shortcut, System};

pub const INSTALL_JSON: &str = "install.json";
pub const UNINSTALL_EXE: &str = "uninstall.exe";
pub const FOLIO_EXE: &str = "folio.exe";
pub const PUBLISHER: &str = "Alejandro Sánchez Pinto";

/// `install.json`, next to `folio.exe`. Folio reads `lang` (its first language) and the updater looks for this file
/// to know the installation is this installer's.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallJson {
    pub version: String,
    /// `main` or `nightly`.
    pub channel: String,
    /// `es` or `en`.
    pub lang: String,
    /// Relative paths with `/`, `uninstall.exe` and `install.json` included.
    pub files: Vec<String>,
    /// Absolute paths of the shortcuts made.
    pub shortcuts: Vec<PathBuf>,
}

impl InstallJson {
    pub fn read(dir: &Path) -> Option<InstallJson> {
        std::fs::read(dir.join(INSTALL_JSON))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
    }
}

/// Who installed what is already there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// This installer (`install.json`).
    Ours,
    /// Inno Setup, versions before 2026-12-20: its uninstaller, to run silently.
    Inno { uninstaller: PathBuf },
}

/// An installation found in the registry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Existing {
    pub dir: PathBuf,
    pub version: Option<String>,
    pub kind: Kind,
    pub lang: Option<Lang>,
    pub start_menu: bool,
    pub desktop: bool,
}

/// The value of an `InstallLocation` / `UninstallString` as a path (quotes and a trailing separator removed).
fn reg_path(s: &str) -> PathBuf {
    let s = s.trim().trim_matches('"');
    let s = if s.len() > 3 {
        s.trim_end_matches(['\\', '/'])
    } else {
        s
    };
    PathBuf::from(s)
}

/// The installation of this edition, if there is one: this installer's entry first, then Inno Setup's.
pub fn find_existing(sys: &dyn System, id: &Identity) -> Option<Existing> {
    if let Some(v) = sys.reg_read(&identity::uninstall_key(id)) {
        let dir = v
            .get("InstallLocation")
            .and_then(RegValue::as_str)
            .map(reg_path)
            .filter(|d| d.join(FOLIO_EXE).is_file());
        if let Some(dir) = dir {
            let json = InstallJson::read(&dir);
            let has =
                |p: PathBuf| json.as_ref().is_some_and(|j| j.shortcuts.contains(&p)) && p.exists();
            let start = sys
                .start_menu_programs()
                .ok()
                .map(|p| p.join(format!("{}.lnk", id.title)));
            let desk = sys
                .desktop()
                .ok()
                .map(|p| p.join(format!("{}.lnk", id.title)));
            return Some(Existing {
                version: v
                    .get("DisplayVersion")
                    .and_then(RegValue::as_str)
                    .map(str::to_string),
                kind: Kind::Ours,
                lang: json.as_ref().and_then(|j| Lang::from_code(&j.lang)),
                start_menu: start.is_some_and(has),
                desktop: desk.is_some_and(has),
                dir,
            });
        }
    }
    let v = sys.reg_read(&identity::inno_key(id))?;
    let dir = reg_path(v.get("InstallLocation").and_then(RegValue::as_str)?);
    let uninstaller = v
        .get("UninstallString")
        .and_then(RegValue::as_str)
        .map(reg_path)
        .unwrap_or_else(|| dir.join("unins000.exe"));
    // Inno's shortcuts: {group}\<Title>.lnk (DefaultGroupName=<Title>) and, if chosen, {userdesktop}\<Title>.lnk.
    let start = sys
        .start_menu_programs()
        .ok()
        .is_some_and(|p| p.join(id.title).join(format!("{}.lnk", id.title)).exists());
    let desk = sys
        .desktop()
        .ok()
        .is_some_and(|p| p.join(format!("{}.lnk", id.title)).exists());
    Some(Existing {
        version: v
            .get("DisplayVersion")
            .and_then(RegValue::as_str)
            .map(str::to_string),
        kind: Kind::Inno { uninstaller },
        lang: None,
        start_menu: start,
        desktop: desk,
        dir,
    })
}

/// `%LOCALAPPDATA%\Programs\<Título>`, as Inno Setup's `{localappdata}\Programs\{#AppTitle}`.
pub fn default_dir(sys: &dyn System, id: &Identity) -> anyhow::Result<PathBuf> {
    Ok(sys.local_app_data()?.join("Programs").join(id.title))
}

/// Folio's own data folder (never written; read for the language and «Abrir la carpeta de las libretas»).
pub fn data_dir(sys: &dyn System, id: &Identity) -> Option<PathBuf> {
    sys.local_app_data().ok().map(|d| d.join(id.data_dir_name))
}

/// The language Folio already uses, from its `settings.json` (`language`).
pub fn folio_lang(sys: &dyn System, id: &Identity) -> Option<Lang> {
    let p = data_dir(sys, id)?.join("settings.json");
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(p).ok()?).ok()?;
    v.get("language")
        .and_then(|l| l.as_str())
        .and_then(Lang::from_code)
}

/// The installer's language: asked for, else Folio's, else the installation's, else the system's (English if it
/// is not Spanish).
pub fn pick_lang(
    asked: Option<Lang>,
    folio: Option<Lang>,
    existing: Option<&Existing>,
    system: Lang,
) -> Lang {
    asked
        .or(folio)
        .or(existing.and_then(|e| e.lang))
        .unwrap_or(system)
}

/// What to install and how.
#[derive(Clone, Debug)]
pub struct Plan {
    pub dir: PathBuf,
    pub start_menu: bool,
    pub desktop: bool,
    pub lang: Lang,
    /// `folio.exe --updated` when done (the updater asks for it).
    pub relaunch: bool,
    /// What was there before (when `dir` is its folder).
    pub existing: Option<Existing>,
}

/// The steps the interface shows, in order (the mockup's `STEPS.install`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Step {
    Close = 0,
    Copy = 1,
    Engines = 2,
    Shortcuts = 3,
    Register = 4,
}

/// The steps of uninstalling (`STEPS.uninstall`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum UStep {
    Close = 0,
    Files = 1,
    Entries = 2,
}

/// What the work tells whoever shows it.
pub trait Report: Send {
    fn step(&mut self, step: usize);
    /// Bytes written of `total`.
    fn bytes(&mut self, done: u64, total: u64);
}

pub struct NoReport;
impl Report for NoReport {
    fn step(&mut self, _: usize) {}
    fn bytes(&mut self, _: u64, _: u64) {}
}

/// Why it did not work: a kind for the person (the interface says it in one sentence) and the technical detail in
/// English for «Detalles» and the log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FailKind {
    /// Folio would not close (recording a meeting, a backup…), or is still running.
    Busy,
    Cancelled,
    NoSpace {
        drive: String,
        need: u64,
        free: u64,
    },
    /// The payload's SHA-256 did not match.
    Damaged,
    /// The folder cannot be written (permissions, a file in use).
    Folder,
    /// Inno Setup's uninstaller did not finish.
    Inno,
    /// `uninstall.exe` without `install.json` next to it: nothing is deleted.
    NotInstalled,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub kind: FailKind,
    pub detail: String,
}

impl Failure {
    fn new(kind: FailKind, detail: impl Into<String>) -> Failure {
        Failure {
            kind,
            detail: detail.into(),
        }
    }
    fn from_err(kind: FailKind, e: &anyhow::Error) -> Failure {
        Failure {
            kind,
            detail: format!("{e:#}"),
        }
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}: {}", self.kind, self.detail)
    }
}

/// What has to be put back if the work stops.
enum Undo {
    /// A folder this run created (removed with what is inside).
    Created(PathBuf),
    /// `from` was moved to `to`: move it back.
    Moved { from: PathBuf, to: PathBuf },
    /// A file that was overwritten or deleted: its bytes (`None`: it did not exist).
    File {
        path: PathBuf,
        bytes: Option<Vec<u8>>,
    },
    /// A registry key's values before (`None`: it did not exist).
    Key {
        key: String,
        values: Option<RegValues>,
    },
}

struct Journal<'a> {
    sys: &'a dyn System,
    undo: Vec<Undo>,
}

impl Journal<'_> {
    fn rollback(&mut self) -> usize {
        let n = self.undo.len();
        while let Some(u) = self.undo.pop() {
            let r: anyhow::Result<()> = (|| {
                match u {
                    Undo::Created(p) => {
                        if p.exists() {
                            std::fs::remove_dir_all(&p)?;
                        }
                    }
                    Undo::Moved { from, to } => std::fs::rename(&to, &from)?,
                    Undo::File {
                        path,
                        bytes: Some(b),
                    } => std::fs::write(&path, b)?,
                    Undo::File { path, bytes: None } => {
                        if path.exists() {
                            std::fs::remove_file(&path)?;
                        }
                    }
                    Undo::Key { key, values } => {
                        self.sys.reg_delete_tree(&key)?;
                        if let Some(v) = values {
                            self.sys.reg_write(&key, &v)?;
                        }
                    }
                }
                Ok(())
            })();
            if let Err(e) = r {
                folio_log::warn(
                    "setup: rollback step failed",
                    &[("error", folio_log::err(&e))],
                );
            }
        }
        n
    }

    /// Creates `dir` and the parents missing, writing each one down.
    fn create_dirs(&mut self, dir: &Path) -> anyhow::Result<()> {
        let mut missing: Vec<&Path> = dir
            .ancestors()
            .take_while(|p| !p.as_os_str().is_empty() && !p.exists())
            .collect();
        missing.reverse();
        for d in missing {
            std::fs::create_dir(d).with_context(|| format!("create folder {}", d.display()))?;
            self.undo.push(Undo::Created(d.to_path_buf()));
        }
        Ok(())
    }

    fn save_file(&mut self, path: &Path) {
        let bytes = std::fs::read(path).ok();
        self.undo.push(Undo::File {
            path: path.to_path_buf(),
            bytes,
        });
    }
}

/// The work's context: the system, the edition, this program and its payload.
pub struct Env<'a> {
    pub sys: &'a dyn System,
    pub id: &'static Identity,
    /// This program (its bytes before the payload become `uninstall.exe`).
    pub exe: PathBuf,
    pub footer: Option<Footer>,
}

const QUIT_TIMEOUT: Duration = Duration::from_secs(60);
const GONE_TIMEOUT: Duration = Duration::from_secs(30);
const INNO_TIMEOUT: Duration = Duration::from_secs(180);

fn wait_until(timeout: Duration, mut done: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    loop {
        if done() {
            return true;
        }
        if start.elapsed() >= timeout {
            return false;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// Closes the Folio running from `dir` (docs/INSTALADOR.md, «Folio abierto»). Nothing to do when nothing runs
/// there. When the updater launched this installer, Folio is already on its way out: a few seconds first. Then
/// `folio.exe --quit-running`, which only a Folio installed by this installer knows (an older `folio.exe` would
/// start instead of closing), and a wait until no process runs from `dir`.
pub fn close_folio(sys: &dyn System, dir: &Path) -> Result<(), Failure> {
    let me = std::process::id();
    let others = || {
        sys.processes_in(dir)
            .into_iter()
            .filter(|&p| p != me)
            .collect::<Vec<_>>()
    };
    if others().is_empty() {
        return Ok(());
    }
    folio_log::info(
        "setup: folio is running",
        &[("processes", others().len().into())],
    );
    if wait_until(Duration::from_secs(5), || others().is_empty()) {
        return Ok(());
    }
    let exe = dir.join(FOLIO_EXE);
    if dir.join(INSTALL_JSON).is_file() && exe.is_file() {
        match sys.run_wait(&exe, &["--quit-running"], QUIT_TIMEOUT) {
            Ok(Exit::Code(0)) => {}
            Ok(Exit::Code(3)) => {
                folio_log::info("setup: folio refused to close", &[]);
                return Err(Failure::new(
                    FailKind::Busy,
                    "folio --quit-running: exit 3 (busy)",
                ));
            }
            Ok(other) => folio_log::warn(
                "setup: --quit-running ended oddly",
                &[("exit", folio_log::text(format!("{other:?}")))],
            ),
            Err(e) => folio_log::warn(
                "setup: --quit-running could not start",
                &[("error", folio_log::err(&e))],
            ),
        }
    }
    if wait_until(GONE_TIMEOUT, || others().is_empty()) {
        Ok(())
    } else {
        Err(Failure::new(
            FailKind::Busy,
            format!(
                "{} process(es) still running from the folder",
                others().len()
            ),
        ))
    }
}

/// Is `dir` the place of an installation we may replace? (Empty, missing, ours or Inno's.) Anything else is
/// someone's folder: we add our files to it and never move theirs.
fn folder_entries(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .map(|r| {
            r.flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default()
}

fn sibling(dir: &Path, tag: &str) -> PathBuf {
    let name = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Folio".into());
    match dir.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.join(format!(".{name}.{tag}")),
        _ => dir.join(format!(".folio-setup.{tag}")),
    }
}

struct Extract<'r> {
    report: &'r mut dyn Report,
    done: u64,
    total: u64,
    engines: bool,
}

impl payload::Sink for Extract<'_> {
    fn file(&mut self, rel: &str) {
        if !self.engines && payload::is_engine(rel) {
            self.engines = true;
            self.report.step(Step::Engines as usize);
        }
    }
    fn bytes(&mut self, n: u64) {
        self.done += n;
        self.report.bytes(self.done, self.total);
        // Debug builds only: `FOLIO_SETUP_FAKE_SLOW=<ms per MB>` slows the copy down to see the progress screen.
        #[cfg(debug_assertions)]
        if let Some(ms) = std::env::var("FOLIO_SETUP_FAKE_SLOW")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
        {
            std::thread::sleep(Duration::from_millis(ms * n / (1024 * 1024)));
        }
    }
}

/// Installs (or updates) as `plan` says. On any failure or cancel, everything is as it was (`Failure` says why).
pub fn install(
    env: &Env,
    plan: &Plan,
    report: &mut dyn Report,
    cancel: &AtomicBool,
) -> Result<(), Failure> {
    let start = Instant::now();
    folio_log::info(
        "setup: install starts",
        &[
            ("version", folio_log::text(identity::version())),
            ("channel", env.id.channel.into()),
            ("dir", (&plan.dir).into()),
            ("update", plan.existing.is_some().into()),
            (
                "inno",
                matches!(
                    plan.existing.as_ref().map(|e| &e.kind),
                    Some(Kind::Inno { .. })
                )
                .into(),
            ),
            ("start_menu", plan.start_menu.into()),
            ("desktop", plan.desktop.into()),
        ],
    );
    let mut j = Journal {
        sys: env.sys,
        undo: Vec::new(),
    };
    let r = run_install(env, plan, report, cancel, &mut j);
    match &r {
        Ok(()) => folio_log::info("setup: installed", &[("took", folio_log::since(start))]),
        Err(f) => {
            let undone = j.rollback();
            let level = if matches!(f.kind, FailKind::Cancelled | FailKind::Busy) {
                folio_log::Level::Info
            } else {
                folio_log::Level::Error
            };
            folio_log::log(
                level,
                "setup: install did not finish",
                &[
                    ("kind", folio_log::text(format!("{:?}", f.kind))),
                    ("detail", folio_log::text(&f.detail)),
                    ("undone", undone.into()),
                ],
            );
        }
    }
    r
}

fn run_install(
    env: &Env,
    plan: &Plan,
    report: &mut dyn Report,
    cancel: &AtomicBool,
    j: &mut Journal,
) -> Result<(), Failure> {
    let sys = env.sys;
    let ft = env
        .footer
        .as_ref()
        .ok_or_else(|| Failure::new(FailKind::Damaged, "this program carries no payload"))?;
    let check = |c: &AtomicBool| {
        if c.load(Ordering::Relaxed) {
            Err(Failure::new(FailKind::Cancelled, "cancelled"))
        } else {
            Ok(())
        }
    };
    let dir = plan.dir.clone();

    // 1. Folio closed.
    report.step(Step::Close as usize);
    close_folio(sys, &dir)?;
    check(cancel)?;

    // 2. Room for the files (unpacked next to the folder before anything moves) plus some margin.
    let need = ft.unpacked + 16 * 1024 * 1024;
    let probe = crate::sys::existing_ancestor(&dir)
        .map(Path::to_path_buf)
        .unwrap_or_else(|| dir.clone());
    if let Some(free) = sys.free_space(&probe)
        && free < need
    {
        return Err(Failure::new(
            FailKind::NoSpace {
                drive: sys.drive_name(&dir),
                need: ft.unpacked,
                free,
            },
            format!("install: not enough space\nneeded={need} free={free}"),
        ));
    }

    // 3. Unpack into the sibling folder.
    report.step(Step::Copy as usize);
    let staging = sibling(&dir, "new");
    if staging.exists() {
        // Left by a run that was killed.
        std::fs::remove_dir_all(&staging).map_err(|e| {
            Failure::new(FailKind::Folder, format!("remove old staging folder: {e}"))
        })?;
    }
    j.create_dirs(&staging)
        .map_err(|e| Failure::from_err(FailKind::Folder, &e))?;
    let mut sink = Extract {
        report: &mut *report,
        done: 0,
        total: ft.unpacked,
        engines: false,
    };
    let mut files = payload::extract(&env.exe, ft, &staging, &mut sink, cancel).map_err(|e| {
        if e.downcast_ref::<payload::Cancelled>().is_some() {
            Failure::new(FailKind::Cancelled, "cancelled while copying")
        } else if is_disk_full(&e) {
            let free = sys.free_space(&probe).unwrap_or(0);
            Failure::new(
                FailKind::NoSpace {
                    drive: sys.drive_name(&dir),
                    need: ft.unpacked,
                    free,
                },
                format!("install: copy failed: {e:#}\nneeded={need} free={free}"),
            )
        } else {
            Failure::from_err(FailKind::Folder, &e)
        }
    })?;
    payload::write_stub(&env.exe, Some(ft), &staging.join(UNINSTALL_EXE))
        .map_err(|e| Failure::from_err(FailKind::Folder, &e))?;
    files.push(UNINSTALL_EXE.into());
    files.push(INSTALL_JSON.into());
    let start_lnk = sys
        .start_menu_programs()
        .map_err(|e| Failure::from_err(FailKind::Other, &e))?
        .join(format!("{}.lnk", env.id.title));
    let desk_lnk = sys
        .desktop()
        .map_err(|e| Failure::from_err(FailKind::Other, &e))?
        .join(format!("{}.lnk", env.id.title));
    let mut shortcuts = Vec::new();
    if plan.start_menu {
        shortcuts.push(start_lnk.clone());
    }
    if plan.desktop {
        shortcuts.push(desk_lnk.clone());
    }
    let json = InstallJson {
        version: identity::version().into(),
        channel: env.id.channel.into(),
        lang: plan.lang.code().into(),
        files: files.clone(),
        shortcuts: shortcuts.clone(),
    };
    std::fs::write(
        staging.join(INSTALL_JSON),
        serde_json::to_vec_pretty(&json).unwrap_or_default(),
    )
    .map_err(|e| Failure::new(FailKind::Folder, format!("write install.json: {e}")))?;
    check(cancel)?;

    // 4. An Inno Setup installation goes first (its uninstaller, silently). Past this point there is no cancel.
    let previous = plan.existing.as_ref().filter(|e| same_dir(&e.dir, &dir));
    let mut old_files: Vec<String> = Vec::new();
    match previous.map(|e| &e.kind) {
        Some(Kind::Inno { uninstaller }) => retire_inno(env, uninstaller, &dir)?,
        Some(Kind::Ours) => {
            old_files = InstallJson::read(&dir).map(|j| j.files).unwrap_or_default()
        }
        None => {}
    }

    // 5. Into place: what is there and ours goes to a sibling folder, the new files come in.
    let old = sibling(&dir, "old");
    if old.exists() {
        let _ = std::fs::remove_dir_all(&old);
    }
    j.create_dirs(&dir)
        .map_err(|e| Failure::from_err(FailKind::Folder, &e))?;
    j.create_dirs(&old)
        .map_err(|e| Failure::from_err(FailKind::Folder, &e))?;
    let new_top: Vec<String> = folder_entries(&staging);
    let mut to_move_away: Vec<String> = new_top.clone();
    for f in &old_files {
        let top = f.split('/').next().unwrap_or(f).to_string();
        if !to_move_away.iter().any(|t| t.eq_ignore_ascii_case(&top)) {
            to_move_away.push(top);
        }
    }
    for name in &to_move_away {
        let cur = dir.join(name);
        if cur.exists() {
            let to = old.join(name);
            std::fs::rename(&cur, &to).map_err(|e| {
                Failure::new(
                    if is_in_use(&e) {
                        FailKind::Busy
                    } else {
                        FailKind::Folder
                    },
                    format!("move aside {name}: {e}"),
                )
            })?;
            j.undo.push(Undo::Moved { from: cur, to });
        }
    }
    for name in &new_top {
        let from = staging.join(name);
        let to = dir.join(name);
        std::fs::rename(&from, &to)
            .map_err(|e| Failure::new(FailKind::Folder, format!("move into place {name}: {e}")))?;
        j.undo.push(Undo::Moved { from, to });
    }

    // 6. Shortcuts: the ones asked for; an earlier installation's that are no longer wanted go away.
    report.step(Step::Shortcuts as usize);
    let exe = dir.join(FOLIO_EXE);
    let sc = Shortcut {
        target: exe.clone(),
        working_dir: dir.clone(),
        description: env.id.title.to_string(),
        icon: exe.clone(),
        app_id: None,
    };
    for lnk in [&start_lnk, &desk_lnk] {
        let wanted = shortcuts.contains(lnk);
        if wanted {
            j.save_file(lnk);
            sys.create_shortcut(lnk, &sc)
                .map_err(|e| Failure::from_err(FailKind::Folder, &e))?;
        } else if previous.is_some() && lnk.exists() {
            j.save_file(lnk);
            let _ = std::fs::remove_file(lnk);
        }
    }

    // 7. «Aplicaciones» (HKCU): https://learn.microsoft.com/en-us/windows/win32/msi/uninstall-registry-key
    report.step(Step::Register as usize);
    let key = identity::uninstall_key(env.id);
    j.undo.push(Undo::Key {
        key: key.clone(),
        values: sys.reg_read(&key),
    });
    sys.reg_delete_tree(&key)
        .map_err(|e| Failure::from_err(FailKind::Other, &e))?;
    sys.reg_write(&key, &uninstall_values(env.id, &dir, ft.unpacked))
        .map_err(|e| Failure::from_err(FailKind::Other, &e))?;

    // Done: what was replaced goes for good (failing here leaves only a hidden folder, logged).
    j.undo.clear();
    for d in [&old, &staging] {
        if d.exists()
            && let Err(e) = std::fs::remove_dir_all(d)
        {
            folio_log::warn(
                "setup: could not remove a temporary folder",
                &[("dir", d.as_path().into()), ("error", folio_log::err(&e))],
            );
        }
    }
    sys.notify_shell();
    if plan.relaunch {
        launch(env.sys, &dir, true);
    }
    Ok(())
}

/// Starts the installed Folio (`--updated` after an update the updater started).
pub fn launch(sys: &dyn System, dir: &Path, updated: bool) {
    let args: &[&str] = if updated { &["--updated"] } else { &[] };
    match sys.spawn(&dir.join(FOLIO_EXE), args) {
        Ok(()) => folio_log::info("setup: folio started", &[("updated", updated.into())]),
        Err(e) => folio_log::warn(
            "setup: could not start folio",
            &[("error", folio_log::err(&e))],
        ),
    }
}

fn same_dir(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| {
        p.to_string_lossy()
            .trim_end_matches(['\\', '/'])
            .replace('/', "\\")
            .to_lowercase()
    };
    norm(a) == norm(b)
}

/// The values of the «Aplicaciones» entry.
pub fn uninstall_values(id: &Identity, dir: &Path, unpacked: u64) -> RegValues {
    let un = dir.join(UNINSTALL_EXE);
    let s = |v: String| RegValue::Str(v);
    let mut v = RegValues::new();
    v.insert("DisplayName".into(), s(id.title.into()));
    v.insert("DisplayVersion".into(), s(identity::version().into()));
    v.insert("Publisher".into(), s(PUBLISHER.into()));
    v.insert(
        "DisplayIcon".into(),
        s(format!("{},0", dir.join(FOLIO_EXE).display())),
    );
    v.insert("InstallLocation".into(), s(dir.display().to_string()));
    v.insert(
        "UninstallString".into(),
        s(format!("\"{}\" --uninstall", un.display())),
    );
    v.insert(
        "QuietUninstallString".into(),
        s(format!("\"{}\" --uninstall --silent", un.display())),
    );
    // In KB (DWORD), as «Aplicaciones» shows it.
    v.insert(
        "EstimatedSize".into(),
        RegValue::Dword(u32::try_from(unpacked / 1024).unwrap_or(u32::MAX)),
    );
    v.insert("NoModify".into(), RegValue::Dword(1));
    v.insert("NoRepair".into(), RegValue::Dword(1));
    v
}

/// Runs Inno Setup's uninstaller silently and waits until it is gone. Inno's uninstaller copies itself to %TEMP%
/// and the program started exits at once, so the wait is for its key and its `unins000.exe` to disappear:
/// <https://jrsoftware.org/ishelp/topic_uninstcmdline.htm>.
fn retire_inno(env: &Env, uninstaller: &Path, dir: &Path) -> Result<(), Failure> {
    let sys = env.sys;
    let key = identity::inno_key(env.id);
    folio_log::info("setup: retiring the inno setup installation", &[]);
    if uninstaller.is_file() {
        match sys.run_wait(
            uninstaller,
            &["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"],
            INNO_TIMEOUT,
        ) {
            Ok(Exit::Code(0)) | Ok(Exit::TimedOut) => {}
            Ok(Exit::Code(c)) => {
                return Err(Failure::new(
                    FailKind::Inno,
                    format!("unins000.exe exited with {c}"),
                ));
            }
            Err(e) => return Err(Failure::from_err(FailKind::Inno, &e)),
        }
        let gone = wait_until(INNO_TIMEOUT, || {
            !uninstaller.exists() && sys.reg_read(&key).is_none()
        });
        if !gone {
            return Err(Failure::new(
                FailKind::Inno,
                "unins000.exe did not finish in time",
            ));
        }
    } else {
        // Its uninstaller is missing: forget its entry; the files are replaced below.
        folio_log::warn("setup: inno uninstaller missing", &[]);
        sys.reg_delete_tree(&key)
            .map_err(|e| Failure::from_err(FailKind::Inno, &e))?;
    }
    let _ = dir;
    Ok(())
}

fn is_disk_full(e: &anyhow::Error) -> bool {
    e.chain()
        .filter_map(|c| c.downcast_ref::<std::io::Error>())
        .any(|io| {
            io.kind() == std::io::ErrorKind::StorageFull
            // ERROR_DISK_FULL (112), ERROR_HANDLE_DISK_FULL (39); ENOSPC (28) on Unix.
            || matches!(io.raw_os_error(), Some(112) | Some(39)) && cfg!(windows)
            || io.raw_os_error() == Some(28) && cfg!(unix)
        })
}

fn is_in_use(e: &std::io::Error) -> bool {
    // ERROR_SHARING_VIOLATION (32), ERROR_ACCESS_DENIED (5) on a running file.
    cfg!(windows) && matches!(e.raw_os_error(), Some(32) | Some(5))
}

// ---------- Uninstalling ----------

/// Uninstalls the installation in `dir` (docs/INSTALADOR.md, «Desinstalar»). The data folder is never touched.
/// When this program is the folder's `uninstall.exe`, it moves itself out to %TEMP% (a running program can be
/// renamed, not deleted) and leaves a hidden helper to delete that copy after it exits.
pub fn uninstall(env: &Env, dir: &Path, report: &mut dyn Report) -> Result<(), Failure> {
    let start = Instant::now();
    folio_log::info(
        "setup: uninstall starts",
        &[("channel", env.id.channel.into()), ("dir", dir.into())],
    );
    let mut j = Journal {
        sys: env.sys,
        undo: Vec::new(),
    };
    let r = run_uninstall(env, dir, report, &mut j);
    match &r {
        Ok(()) => folio_log::info("setup: uninstalled", &[("took", folio_log::since(start))]),
        Err(f) => {
            let undone = j.rollback();
            folio_log::error(
                "setup: uninstall did not finish",
                &[
                    ("kind", folio_log::text(format!("{:?}", f.kind))),
                    ("detail", folio_log::text(&f.detail)),
                    ("undone", undone.into()),
                ],
            );
        }
    }
    r
}

fn run_uninstall(
    env: &Env,
    dir: &Path,
    report: &mut dyn Report,
    j: &mut Journal,
) -> Result<(), Failure> {
    let sys = env.sys;
    let json = InstallJson::read(dir).ok_or_else(|| {
        Failure::new(
            FailKind::NotInstalled,
            format!("no {INSTALL_JSON} in the folder"),
        )
    })?;
    report.step(UStep::Close as usize);
    close_folio(sys, dir)?;

    // Files: moved to a sibling folder first (all or nothing), then deleted.
    report.step(UStep::Files as usize);
    let trash = sibling(dir, "removed");
    if trash.exists() {
        let _ = std::fs::remove_dir_all(&trash);
    }
    j.create_dirs(&trash)
        .map_err(|e| Failure::from_err(FailKind::Folder, &e))?;
    let me = std::env::current_exe()
        .ok()
        .and_then(|p| p.canonicalize().ok());
    let mut tops: Vec<String> = Vec::new();
    for f in &json.files {
        let top = f.split('/').next().unwrap_or(f).to_string();
        if !top.is_empty() && !tops.iter().any(|t| t.eq_ignore_ascii_case(&top)) {
            tops.push(top);
        }
    }
    let total = tops.len().max(1) as u64;
    let mut moved_self: Option<PathBuf> = None;
    for (i, name) in tops.iter().enumerate() {
        let cur = dir.join(name);
        if !cur.exists() {
            continue;
        }
        let is_me = me
            .as_ref()
            .is_some_and(|m| cur.canonicalize().ok().as_ref() == Some(m));
        if is_me {
            // This very program: out of the folder, to %TEMP%, deleted once it exits.
            let to = sys
                .temp_dir()
                .join(format!("folio-uninstall-{}.exe", std::process::id()));
            match std::fs::rename(&cur, &to) {
                Ok(()) => {
                    j.undo.push(Undo::Moved {
                        from: cur.clone(),
                        to: to.clone(),
                    });
                    moved_self = Some(to);
                }
                Err(e) => {
                    // Another volume: the helper deletes it where it is, and the folder after it.
                    folio_log::info(
                        "setup: uninstaller stays until exit",
                        &[("error", folio_log::err(&e))],
                    );
                    moved_self = Some(cur.clone());
                }
            }
            continue;
        }
        let to = trash.join(name);
        std::fs::rename(&cur, &to).map_err(|e| {
            Failure::new(
                if is_in_use(&e) {
                    FailKind::Busy
                } else {
                    FailKind::Folder
                },
                format!("remove {name}: {e}"),
            )
        })?;
        j.undo.push(Undo::Moved { from: cur, to });
        report.bytes(i as u64 + 1, total);
    }

    // Shortcuts, the «Aplicaciones» entry, the association and autostart (only what points here).
    report.step(UStep::Entries as usize);
    for lnk in &json.shortcuts {
        if lnk.exists() {
            j.save_file(lnk);
            let _ = std::fs::remove_file(lnk);
        }
    }
    let key = identity::uninstall_key(env.id);
    if let Some(v) = sys.reg_read(&key)
        && v.get("InstallLocation")
            .and_then(RegValue::as_str)
            .is_some_and(|l| same_dir(&reg_path(l), dir))
    {
        j.undo.push(Undo::Key {
            key: key.clone(),
            values: Some(v),
        });
        sys.reg_delete_tree(&key)
            .map_err(|e| Failure::from_err(FailKind::Other, &e))?;
    }
    // Past this point nothing fails for good: the cleanups below are best effort, as Inno's [Code] was.
    j.undo.clear();
    clean_registrations(sys, env.id, dir);
    if let Err(e) = std::fs::remove_dir_all(&trash) {
        folio_log::warn(
            "setup: could not delete the removed files",
            &[("error", folio_log::err(&e))],
        );
    }
    // The folder itself, if nothing of anyone else is left in it.
    let _ = std::fs::remove_dir(dir);
    sys.notify_shell();
    if let Some(me) = moved_self {
        let then_dir = me.starts_with(dir).then_some(dir);
        if let Err(e) = sys.delete_after_exit(&me, then_dir) {
            folio_log::warn(
                "setup: could not schedule the uninstaller's removal",
                &[("error", folio_log::err(&e))],
            );
        }
    }
    Ok(())
}

/// Folio's own registrations under HKCU, removed only when they point at `dir\folio.exe` (the other edition, side
/// by side, keeps its own): the `.foliobackup` association (crates/app/src/file_assoc.rs) and the `Run` value of
/// «Abrir al iniciar» (crates/app/src/autostart.rs). The same as the `[Code]` of the old `tools/windows/folio.iss`.
pub fn clean_registrations(sys: &dyn System, id: &Identity, dir: &Path) {
    let exe = dir.join(FOLIO_EXE).display().to_string().to_lowercase();
    let points_here = |v: &str| v.to_lowercase().contains(&exe);
    let classes = r"Software\Classes\";
    let cmd_key = format!("{classes}{}\\shell\\open\\command", id.prog_id);
    let default = |k: &str| {
        sys.reg_read(k)
            .and_then(|v| v.get("").and_then(RegValue::as_str).map(str::to_string))
    };
    let mut r: anyhow::Result<()> = Ok(());
    if default(&cmd_key).is_some_and(|v| points_here(&v)) {
        r = (|| {
            sys.reg_delete_tree(&format!("{classes}{}", id.prog_id))?;
            let ext = format!("{classes}.foliobackup");
            if default(&ext).as_deref() == Some(id.prog_id) {
                sys.reg_delete_value(&ext, "")?;
            }
            let owp = format!("{ext}\\OpenWithProgids");
            sys.reg_delete_value(&owp, id.prog_id)?;
            sys.reg_delete_if_empty(&owp)?;
            sys.reg_delete_if_empty(&ext)?;
            folio_log::info("setup: file association removed", &[]);
            Ok(())
        })();
    }
    // The `folio://` links: the key goes only if it opens this copy.
    let scheme = format!("{classes}folio");
    if default(&format!("{scheme}\\shell\\open\\command")).is_some_and(|v| points_here(&v)) {
        r = r.and_then(|_| sys.reg_delete_tree(&scheme));
    }
    let run = r"Software\Microsoft\Windows\CurrentVersion\Run";
    if sys
        .reg_read(run)
        .and_then(|v| {
            v.get(id.autostart_name)
                .and_then(RegValue::as_str)
                .map(points_here)
        })
        .unwrap_or(false)
    {
        r = r.and_then(|_| sys.reg_delete_value(run, id.autostart_name));
        folio_log::info("setup: autostart entry removed", &[]);
    }
    if let Err(e) = r {
        folio_log::warn(
            "setup: could not clean a registration",
            &[("error", folio_log::err(&e))],
        );
    }
}

/// For the silent mode and the interface: a damaged payload.
pub fn damaged(e: &anyhow::Error) -> Failure {
    Failure::from_err(FailKind::Damaged, &anyhow!("{e:#}"))
}

#[cfg(test)]
mod tests;
