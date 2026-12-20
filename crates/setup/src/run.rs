//! From the command line to the work: `--pack`, the silent modes and the interface.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use folio_i18n::Lang;

use crate::cli::{self, Action, ExitCode, Options};
use crate::identity::{self, Identity};
use crate::install::{self, Env, Existing, FailKind, Failure, Plan};
use crate::payload::{self, Footer};
use crate::sys::{self, System};

/// What the interface (or the silent mode) starts from.
pub struct Start {
    pub sys: Box<dyn System>,
    pub id: &'static Identity,
    pub exe: PathBuf,
    pub footer: Option<Footer>,
    pub opts: Options,
    pub mode: Mode,
    pub lang: Lang,
}

pub enum Mode {
    Install {
        plan: Plan,
    },
    /// `dir`: the installation to remove (`None`: none was found).
    Uninstall {
        dir: Option<PathBuf>,
    },
}

impl Start {
    pub fn env(&self) -> Env<'_> {
        Env {
            sys: self.sys.as_ref(),
            id: self.id,
            exe: self.exe.clone(),
            footer: self.footer.clone(),
        }
    }
}

pub fn main() -> i32 {
    let opts = match cli::parse(std::env::args().skip(1)) {
        Ok(o) => o,
        Err(e) => {
            attach_console();
            eprintln!("folio-setup: {e}");
            return ExitCode::Error as i32;
        }
    };
    match &opts.action {
        Action::Help => {
            attach_console();
            print!("{}", cli::USAGE);
            return 0;
        }
        Action::Pack { src, out } => {
            attach_console();
            return pack(src, out);
        }
        _ => {}
    }
    let Some(sys) = sys::current() else {
        eprintln!(
            "folio-setup is Folio's installer for Windows. To try it elsewhere, set FOLIO_SETUP_FAKE=<folder>."
        );
        return ExitCode::Error as i32;
    };
    let id = identity::identity();
    let log_dir = sys.temp_dir().join(format!("{} Setup", id.title));
    let _ = std::fs::create_dir_all(&log_dir);
    let _ = folio_log::init(&log_dir);
    let code = run(sys, id, opts.clone());
    if let Some(dest) = &opts.log {
        // The whole log of this run (and the ones before it) where `--log` / `/LOG=` asked.
        let _ = std::fs::copy(log_dir.join(folio_log::FILE_NAME), dest);
    }
    code
}

fn run(sys: Box<dyn System>, id: &'static Identity, opts: Options) -> i32 {
    let exe = match std::env::current_exe() {
        Ok(e) => e,
        Err(e) => {
            folio_log::error(
                "setup: no executable path",
                &[("error", folio_log::err(&e))],
            );
            return ExitCode::Error as i32;
        }
    };
    let footer = match payload::read_footer(&exe) {
        Ok(f) => f,
        Err(e) => {
            folio_log::error(
                "setup: unreadable payload footer",
                &[("error", folio_log::err(&e))],
            );
            None
        }
    };
    folio_log::info(
        "setup: start",
        &[
            ("version", folio_log::text(identity::version())),
            ("channel", id.channel.into()),
            ("silent", opts.silent.into()),
            ("payload", footer.is_some().into()),
            ("ignored", folio_log::text(opts.ignored.join(" "))),
        ],
    );
    let existing = install::find_existing(sys.as_ref(), id);
    let folio_lang = install::folio_lang(sys.as_ref(), id);
    let lang = install::pick_lang(
        opts.lang,
        folio_lang,
        existing.as_ref(),
        folio_i18n::system_lang(),
    );
    folio_i18n::set_lang(lang);
    // Without a payload this program is `uninstall.exe`.
    let uninstalling = opts.action == Action::Uninstall || footer.is_none();
    let mode = if uninstalling {
        Mode::Uninstall {
            dir: uninstall_dir(&opts, &exe, existing.as_ref()),
        }
    } else {
        Mode::Install {
            plan: plan_for(sys.as_ref(), id, &opts, existing, lang),
        }
    };
    let start = Start {
        sys,
        id,
        exe,
        footer,
        opts,
        mode,
        lang,
    };
    if start.opts.silent {
        silent(&start)
    } else {
        crate::ui::run(start)
    }
}

/// Where to uninstall from: `--dir`, this program's folder when it is an installation's `uninstall.exe`, or the
/// installation in the registry.
fn uninstall_dir(opts: &Options, exe: &Path, existing: Option<&Existing>) -> Option<PathBuf> {
    if let Some(d) = &opts.dir {
        return Some(d.clone());
    }
    if let Some(d) = exe.parent()
        && d.join(install::INSTALL_JSON).is_file()
    {
        return Some(d.to_path_buf());
    }
    existing
        .filter(|e| e.kind == install::Kind::Ours)
        .map(|e| e.dir.clone())
}

/// The plan from the command line and what is installed: the same folder and shortcuts as before unless asked.
pub fn plan_for(
    sys: &dyn System,
    id: &Identity,
    opts: &Options,
    existing: Option<Existing>,
    lang: Lang,
) -> Plan {
    let dir = opts
        .dir
        .clone()
        .or_else(|| existing.as_ref().map(|e| e.dir.clone()))
        .or_else(|| install::default_dir(sys, id).ok())
        .unwrap_or_else(|| PathBuf::from(id.title));
    Plan {
        start_menu: opts
            .start_menu
            .or(existing.as_ref().map(|e| e.start_menu))
            .unwrap_or(true),
        desktop: opts
            .desktop
            .or(existing.as_ref().map(|e| e.desktop))
            .unwrap_or(false),
        relaunch: opts.relaunch,
        lang,
        dir,
        existing,
    }
}

pub fn exit_code(f: &Failure) -> ExitCode {
    match f.kind {
        FailKind::Busy => ExitCode::Busy,
        FailKind::Cancelled => ExitCode::Cancelled,
        _ => ExitCode::Error,
    }
}

/// `--silent`: no window; the result is the exit code and the log.
fn silent(start: &Start) -> i32 {
    let env = start.env();
    let r = match &start.mode {
        Mode::Install { plan } => match verify(&env) {
            Ok(()) => install::install(&env, plan, &mut install::NoReport, &AtomicBool::new(false)),
            Err(f) => Err(f),
        },
        Mode::Uninstall { dir: Some(dir) } => install::uninstall(&env, dir, &mut install::NoReport),
        Mode::Uninstall { dir: None } => {
            folio_log::warn("setup: nothing to uninstall", &[]);
            Err(Failure {
                kind: FailKind::NotInstalled,
                detail: "no installation found".into(),
            })
        }
    };
    let code = match &r {
        Ok(()) => ExitCode::Ok,
        Err(f) => exit_code(f),
    };
    folio_log::info("setup: silent run ends", &[("exit", (code as i32).into())]);
    code as i32
}

/// The payload's SHA-256, before anything else.
pub fn verify(env: &Env) -> Result<(), Failure> {
    let Some(ft) = &env.footer else {
        return Err(Failure {
            kind: FailKind::Damaged,
            detail: "this program carries no payload".into(),
        });
    };
    payload::verify(&env.exe, ft, |_, _| {}).map_err(|e| {
        folio_log::error(
            "setup: payload check failed",
            &[("error", folio_log::err(&e))],
        );
        install::damaged(&e)
    })
}

fn pack(src: &Path, out: &Path) -> i32 {
    let level = std::env::var("FOLIO_SETUP_ZSTD_LEVEL")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(19);
    let exe = match std::env::current_exe() {
        Ok(e) => e,
        Err(e) => {
            eprintln!("folio-setup: {e}");
            return 1;
        }
    };
    let t = std::time::Instant::now();
    match payload::pack(&exe, src, out, level) {
        Ok(ft) => {
            println!(
                "{}: {} files, {} bytes unpacked, payload {} bytes (zstd {level}), sha256 {}, {:.1} s",
                out.display(),
                ft.files,
                ft.unpacked,
                ft.len,
                ft.sha256
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>(),
                t.elapsed().as_secs_f32()
            );
            0
        }
        Err(e) => {
            eprintln!("folio-setup: --pack failed: {e:#}");
            1
        }
    }
}

/// A GUI-subsystem program has no console: messages of `--pack` and `--help` go to the one that started it.
/// <https://learn.microsoft.com/en-us/windows/console/attachconsole>
fn attach_console() {
    #[cfg(windows)]
    unsafe {
        windows_sys::Win32::System::Console::AttachConsole(
            windows_sys::Win32::System::Console::ATTACH_PARENT_PROCESS,
        );
    }
}
