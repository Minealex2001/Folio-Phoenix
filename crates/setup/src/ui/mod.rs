//! The installer's window (docs/INSTALADOR.md; mockup `crates/ui/mockup/instalador/index.html`, `WIN`): 780×480,
//! no system frame, its own bar (icon, title, language, minimise, close), and Quill's scene (`folio_ui::guide`) with
//! the screens in the card: Bienvenida / Actualizar, Opciones (+ the licence sheet), Folio está abierto, Instalando,
//! Listo, Error, Desinstalar, Desinstalando, Desinstalado. Quill says a written line on each screen and step (no
//! model runs), with the mockup's gestures. The work runs on a thread of its own; this view polls it.

mod parts;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use folio_i18n::{Lang, tr};
use folio_ui::guide::Guide;
use folio_ui::mascot::{Gesture, Mode};
use folio_ui::motion::{Edge, fade_in, pop_in, replay_id, slide_in};
use folio_ui::prelude::*;
use folio_ui::{Appearance, Assets, tap};
use gpui::{
    AnyElement, App, Bounds, Context, Div, Entity, FontWeight, PathPromptOptions, TitlebarOptions,
    Window, WindowAppearance, WindowBounds, WindowControlArea, WindowDecorations, WindowOptions,
    canvas, div, prelude::*, px, relative, size,
};

use crate::cli::ExitCode;
use crate::identity::{self, Identity};
use crate::install::{self, Env, FailKind, Failure, Plan, Report};
use crate::payload::Footer;
use crate::run::{Mode as RunMode, Start};
use crate::sys::System;
use parts::StepState;

const W: f32 = 780.;
const H: f32 = 480.;
const BAR: f32 = 36.;
/// The licence shown in the sheet: the repository's `LICENSE`, the same text Inno Setup showed.
const LICENSE: &str = include_str!("../../../../LICENSE");
/// The system this installer is for, in the texts that name it (see `installer.ftl`).
const SYSTEM: &str = "Windows";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Screen {
    Welcome,
    Update,
    Options,
    Busy,
    Progress,
    Done,
    Error,
    Uninstall,
    UProgress,
    UDone,
}

/// What the work thread tells the view.
#[derive(Default)]
struct Live {
    step: usize,
    done: u64,
    total: u64,
    result: Option<Result<(), Failure>>,
}

struct LiveReport(Arc<Mutex<Live>>);

impl Report for LiveReport {
    fn step(&mut self, step: usize) {
        if let Ok(mut l) = self.0.lock() {
            l.step = step;
        }
    }
    fn bytes(&mut self, done: u64, total: u64) {
        if let Ok(mut l) = self.0.lock() {
            (l.done, l.total) = (done, total);
        }
    }
}

struct Setup {
    sys: Arc<dyn System>,
    id: &'static Identity,
    exe: PathBuf,
    footer: Option<Footer>,
    /// `--relaunch`: Folio comes back with `--updated`.
    relaunch: bool,
    guide: Entity<Guide>,
    screen: Screen,
    /// Where the last screen came from (1: forward, -1: back), and a counter that replays the entrance.
    dir_sign: i32,
    epoch: usize,
    plan: Plan,
    /// «Abrir Folio al terminar».
    launch: bool,
    /// Uninstalling this folder (`None`: nothing installed was found).
    uninstall_dir: Option<PathBuf>,
    uninstalling: bool,
    live: Arc<Mutex<Live>>,
    cancel: Arc<AtomicBool>,
    working: bool,
    qstep: Option<usize>,
    progress: f32,
    failure: Option<Failure>,
    details: bool,
    license: bool,
    /// The payload's SHA-256 check, started when the window opens.
    verified: Arc<Mutex<Option<Result<(), Failure>>>>,
    /// The window was asked to close while working: close once the work has stopped.
    closing: bool,
    /// The title the window has now (set again when it changes).
    window_title: String,
    /// Whether the wake-up line has been said.
    awake: bool,
    /// Polls so far (the «Folio está abierto» check runs once a second).
    ticks: u32,
}

/// Opens the window and runs until it closes. Never returns: the process ends with the right exit code.
pub fn run(start: Start) -> i32 {
    let Start {
        sys,
        id,
        exe,
        footer,
        opts,
        mode,
        lang,
    } = start;
    let sys: Arc<dyn System> = Arc::from(sys);
    let reduce = sys.reduce_motion() || folio_reduce_motion(sys.as_ref(), id);
    let _ = LOG_DEST.set(opts.log.clone());
    gpui_platform::application()
        .with_assets(Assets)
        .run(move |cx: &mut App| {
            folio_ui::init(cx, Appearance::Dark);
            folio_ui::set_reduce_motion(cx, reduce);
            let bounds = Bounds::centered(None, size(px(W), px(H)), cx);
            let opened = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions {
                        title: Some(
                            window_title(id, matches!(mode, RunMode::Uninstall { .. })).into(),
                        ),
                        appears_transparent: true,
                        traffic_light_position: None,
                    }),
                    window_decorations: Some(WindowDecorations::Client),
                    is_resizable: false,
                    focus: true,
                    show: true,
                    ..Default::default()
                },
                move |window, cx| {
                    apply_appearance(window, cx);
                    cx.new(|cx| {
                        cx.observe_window_appearance(window, |_: &mut Setup, window, cx| {
                            apply_appearance(window, cx)
                        })
                        .detach();
                        let this = cx.entity().downgrade();
                        window.on_window_should_close(cx, move |_, cx| {
                            this.update(cx, |s, cx| s.request_close(cx)).unwrap_or(true)
                        });
                        Setup::new(sys, id, exe, footer, opts.relaunch, mode, lang, cx)
                    })
                },
            );
            cx.spawn(async move |cx| {
                if opened.await.is_err() {
                    cx.update(|_| finish(ExitCode::Error));
                }
            })
            .detach();
            cx.activate(true);
        });
    ExitCode::Ok as i32
}

/// Where `--log` asked for the log.
static LOG_DEST: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();

/// Ends the process: the log copied where `--log` asked, and the exit code.
fn finish(code: ExitCode) -> ! {
    folio_log::info("setup: window closed", &[("exit", (code as i32).into())]);
    if let (Some(Some(dest)), Some(dir)) = (LOG_DEST.get(), folio_log::dir()) {
        let _ = std::fs::copy(dir.join(folio_log::FILE_NAME), dest);
    }
    std::process::exit(code as i32)
}

/// The system's light or dark look (`FOLIO_SETUP_THEME=light|dark` forces one, for screenshots).
fn apply_appearance(window: &Window, cx: &mut App) {
    let forced = std::env::var("FOLIO_SETUP_THEME").ok();
    let dark = match forced.as_deref() {
        Some("light") => false,
        Some("dark") => true,
        _ => matches!(
            window.appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        ),
    };
    folio_ui::set_appearance(
        cx,
        if dark {
            Appearance::Dark
        } else {
            Appearance::Light
        },
    );
}

/// Folio's own «Reducir movimiento» (`settings.json`, `reduceMotion`), if Folio is already there.
fn folio_reduce_motion(sys: &dyn System, id: &Identity) -> bool {
    let Some(p) = install::data_dir(sys, id).map(|d| d.join("settings.json")) else {
        return false;
    };
    std::fs::read(p)
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .and_then(|v| v.get("reduceMotion").and_then(|r| r.as_bool()))
        .unwrap_or(false)
}

fn window_title(id: &Identity, uninstall: bool) -> String {
    if uninstall {
        tr!("installer-window-uninstall", app = id.title)
    } else {
        tr!("installer-window-install", app = id.title)
    }
}

fn mb(bytes: u64) -> u64 {
    bytes.div_ceil(1024 * 1024)
}

impl Setup {
    #[allow(clippy::too_many_arguments)]
    fn new(
        sys: Arc<dyn System>,
        id: &'static Identity,
        exe: PathBuf,
        footer: Option<Footer>,
        relaunch: bool,
        mode: RunMode,
        _lang: Lang,
        cx: &mut Context<Self>,
    ) -> Self {
        let guide = cx.new(Guide::new);
        let (screen, plan, uninstall_dir, uninstalling) = match mode {
            RunMode::Install { plan } => {
                let update = plan
                    .existing
                    .as_ref()
                    .is_some_and(|e| same(&e.dir, &plan.dir));
                (
                    if update {
                        Screen::Update
                    } else {
                        Screen::Welcome
                    },
                    plan,
                    None,
                    false,
                )
            }
            RunMode::Uninstall { dir } => {
                let plan = Plan {
                    dir: dir.clone().unwrap_or_default(),
                    start_menu: false,
                    desktop: false,
                    lang: folio_i18n::lang(),
                    relaunch: false,
                    existing: None,
                };
                (
                    if dir.is_some() {
                        Screen::Uninstall
                    } else {
                        Screen::Error
                    },
                    plan,
                    dir,
                    true,
                )
            }
        };
        let mut s = Setup {
            sys,
            id,
            exe,
            footer,
            relaunch,
            guide,
            screen,
            dir_sign: 1,
            epoch: 0,
            plan,
            launch: true,
            uninstall_dir,
            uninstalling,
            live: Arc::default(),
            cancel: Arc::default(),
            working: false,
            qstep: None,
            progress: 0.,
            failure: None,
            details: false,
            license: false,
            verified: Arc::default(),
            closing: false,
            window_title: String::new(),
            awake: false,
            ticks: 0,
        };
        if s.screen == Screen::Error {
            s.failure = Some(Failure {
                kind: FailKind::NotInstalled,
                detail: "uninstall: no installation found".into(),
            });
        }
        if !s.uninstalling {
            s.start_verify();
        }
        // Quill sleeps on the hill and wakes up when the window opens (the mockup's `wake()`).
        let wake = if folio_ui::tokens(cx).reduce_motion {
            0
        } else {
            1300
        };
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(wake))
                .await;
            let _ = this.update(cx, |s, cx| {
                s.awake = true;
                s.say_screen(cx);
            });
        })
        .detach();
        // The work and the checks are polled from here.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
                if this.update(cx, |s, cx| s.tick(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        s
    }

    fn start_verify(&self) {
        let verified = self.verified.clone();
        let (sys, id, exe, footer) = (
            self.sys.clone(),
            self.id,
            self.exe.clone(),
            self.footer.clone(),
        );
        std::thread::spawn(move || {
            let env = Env {
                sys: sys.as_ref(),
                id,
                exe,
                footer,
            };
            let r = crate::run::verify(&env);
            if let Ok(mut v) = verified.lock() {
                *v = Some(r);
            }
        });
    }

    fn is_update(&self) -> bool {
        self.plan
            .existing
            .as_ref()
            .is_some_and(|e| same(&e.dir, &self.plan.dir))
    }

    fn is_inno(&self) -> bool {
        self.is_update()
            && matches!(
                self.plan.existing.as_ref().map(|e| &e.kind),
                Some(install::Kind::Inno { .. })
            )
    }

    fn version_from(&self) -> String {
        self.plan
            .existing
            .as_ref()
            .and_then(|e| e.version.clone())
            .unwrap_or_else(|| "?".into())
    }

    // ----- Moving between screens -----

    fn go(&mut self, screen: Screen, sign: i32, talk: bool, cx: &mut Context<Self>) {
        self.screen = screen;
        self.dir_sign = sign;
        self.epoch += 1;
        self.details = false;
        let p = match screen {
            Screen::Done | Screen::UDone => 1.,
            Screen::Progress | Screen::UProgress => self.progress,
            _ => 0.,
        };
        self.guide.update(cx, |g, cx| {
            g.set_progress(p, cx);
            g.turn(cx);
        });
        if talk {
            self.say_screen(cx);
        }
        cx.notify();
    }

    /// Quill's line for the screen (the mockup's `WIN[…].q`).
    fn say_screen(&mut self, cx: &mut Context<Self>) {
        if !self.awake {
            return;
        }
        let nightly = self.id.channel == "nightly";
        let (text, mode, gesture) = match self.screen {
            Screen::Welcome if nightly => (
                tr!("installer-q-welcome-nightly"),
                Mode::Idle,
                Some(Gesture::Hello),
            ),
            Screen::Welcome => (tr!("installer-q-welcome"), Mode::Idle, Some(Gesture::Hello)),
            Screen::Update => (
                tr!("installer-q-update", version = identity::version()),
                Mode::Idle,
                Some(Gesture::Hello),
            ),
            Screen::Options => (tr!("installer-q-options"), Mode::Idle, None),
            Screen::Busy => (tr!("installer-q-busy"), Mode::Idle, Some(Gesture::Oops)),
            Screen::Progress => return,
            Screen::Done if self.is_update() => (
                tr!("installer-q-done-update", version = identity::version()),
                Mode::Idle,
                Some(Gesture::Happy),
            ),
            Screen::Done => (tr!("installer-q-done"), Mode::Idle, Some(Gesture::Happy)),
            Screen::Error => (self.error_line(), Mode::Idle, Some(Gesture::Oops)),
            Screen::Uninstall => (tr!("installer-q-uninstall"), Mode::Idle, None),
            Screen::UProgress => (tr!("installer-q-uninstalling"), Mode::Writing, None),
            Screen::UDone => (tr!("installer-q-udone"), Mode::Sleeping, None),
        };
        self.guide
            .update(cx, |g, cx| g.say(text, mode, gesture, cx));
    }

    fn say(&mut self, text: String, gesture: Option<Gesture>, cx: &mut Context<Self>) {
        self.guide.update(cx, |g, cx| {
            let mode = g.quill().read(cx).mode();
            g.say(text, mode, gesture, cx);
        });
    }

    fn error_line(&self) -> String {
        match self.failure.as_ref().map(|f| &f.kind) {
            Some(FailKind::NoSpace { .. }) => tr!("installer-q-error-space"),
            Some(FailKind::Folder) => tr!("installer-q-error-folder"),
            Some(FailKind::Damaged) => tr!("installer-q-error-damaged"),
            Some(FailKind::Inno) => tr!("installer-q-error-inno"),
            Some(FailKind::NotInstalled) => tr!("installer-q-error-not-installed"),
            _ => tr!("installer-q-error-other"),
        }
    }

    fn set_lang(&mut self, cx: &mut Context<Self>) {
        let next = if folio_i18n::lang() == Lang::Es {
            Lang::En
        } else {
            Lang::Es
        };
        folio_i18n::set_lang(next);
        self.plan.lang = next;
        folio_log::info("setup: language changed", &[("lang", next.code().into())]);
        self.guide.update(cx, |g, cx| g.turn(cx));
        let line = tr!("installer-lang-said");
        self.say(line, Some(Gesture::Happy), cx);
        cx.notify();
    }

    fn toggle(&mut self, which: &'static str, cx: &mut Context<Self>) {
        let on = match which {
            "start" => {
                self.plan.start_menu = !self.plan.start_menu;
                self.plan.start_menu
            }
            "desk" => {
                self.plan.desktop = !self.plan.desktop;
                self.plan.desktop
            }
            _ => {
                self.launch = !self.launch;
                self.launch
            }
        };
        let line = match (which, on) {
            ("start", true) => tr!("installer-q-start-on"),
            ("start", false) => tr!("installer-q-start-off"),
            ("desk", true) => tr!("installer-q-desktop-on"),
            ("desk", false) => tr!("installer-q-desktop-off"),
            (_, true) => tr!("installer-q-launch-on"),
            (_, false) => tr!("installer-q-launch-off"),
        };
        self.say(line, on.then_some(Gesture::Happy), cx);
        cx.notify();
    }

    fn open_license(&mut self, open: bool, cx: &mut Context<Self>) {
        self.license = open;
        if open {
            self.say(tr!("installer-q-license"), None, cx);
        } else {
            self.say_screen(cx);
        }
        cx.notify();
    }

    fn pick_dir(&mut self, cx: &mut Context<Self>) {
        let title = self.id.title;
        let pick = move |p: PathBuf| {
            if p.file_name()
                .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(title))
            {
                p
            } else {
                p.join(title)
            }
        };
        // Tests: no system dialog.
        if let Some(p) = std::env::var_os("FOLIO_SETUP_TEST_PICK_DIR") {
            self.plan.dir = pick(PathBuf::from(p));
            cx.notify();
            return;
        }
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(tr!("installer-options-pick", app = title).into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(p) = paths.into_iter().next()
            {
                // Like Inno Setup's AppendDefaultDirName: a folder chosen gets «Folio» inside it.
                let _ = this.update(cx, |s, cx| {
                    s.plan.dir = pick(p);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    // ----- The work -----

    fn start_install(&mut self, cx: &mut Context<Self>) {
        if self.working {
            return;
        }
        self.cancel.store(false, Ordering::Relaxed);
        *self.live.lock().unwrap() = Live::default();
        self.working = true;
        self.qstep = None;
        self.progress = 0.;
        self.failure = None;
        self.go(Screen::Progress, 1, false, cx);
        let (live, cancel, verified) = (
            self.live.clone(),
            self.cancel.clone(),
            self.verified.clone(),
        );
        let (sys, id, exe, footer, plan) = (
            self.sys.clone(),
            self.id,
            self.exe.clone(),
            self.footer.clone(),
            self.plan.clone(),
        );
        let plan = Plan {
            relaunch: false,
            ..plan
        };
        std::thread::spawn(move || {
            // The payload is checked before anything else (it started when the window opened).
            let checked = loop {
                if let Some(r) = verified.lock().ok().and_then(|v| v.clone()) {
                    break r;
                }
                std::thread::sleep(Duration::from_millis(50));
            };
            let env = Env {
                sys: sys.as_ref(),
                id,
                exe,
                footer,
            };
            let r = checked.and_then(|_| {
                install::install(&env, &plan, &mut LiveReport(live.clone()), &cancel)
            });
            if let Ok(mut l) = live.lock() {
                l.result = Some(r);
            }
        });
    }

    fn start_uninstall(&mut self, cx: &mut Context<Self>) {
        let Some(dir) = self.uninstall_dir.clone() else {
            return;
        };
        if self.working {
            return;
        }
        *self.live.lock().unwrap() = Live::default();
        self.working = true;
        self.qstep = None;
        self.progress = 0.;
        self.go(Screen::UProgress, 1, true, cx);
        let live = self.live.clone();
        let (sys, id, exe, footer) = (
            self.sys.clone(),
            self.id,
            self.exe.clone(),
            self.footer.clone(),
        );
        std::thread::spawn(move || {
            let env = Env {
                sys: sys.as_ref(),
                id,
                exe,
                footer,
            };
            let r = install::uninstall(&env, &dir, &mut LiveReport(live.clone()));
            if let Ok(mut l) = live.lock() {
                l.result = Some(r);
            }
        });
    }

    fn cancel_install(&mut self, cx: &mut Context<Self>) {
        self.cancel.store(true, Ordering::Relaxed);
        cx.notify();
    }

    /// Every 50 ms: the payload check, the work's progress and its end, and «Folio está abierto» waiting.
    fn tick(&mut self, cx: &mut Context<Self>) {
        if !self.working {
            if !self.uninstalling
                && self.screen != Screen::Error
                && let Some(Err(f)) = self.verified.lock().ok().and_then(|v| v.clone())
                && f.kind == FailKind::Damaged
                && matches!(
                    self.screen,
                    Screen::Welcome | Screen::Update | Screen::Options
                )
            {
                self.failure = Some(f);
                self.go(Screen::Error, 1, true, cx);
            }
            self.ticks = self.ticks.wrapping_add(1);
            if self.screen == Screen::Busy && self.ticks.is_multiple_of(20) {
                self.busy_poll(cx);
            }
            return;
        }
        let (step, done, total, result) = {
            let mut l = self.live.lock().unwrap();
            (l.step, l.done, l.total, l.result.take())
        };
        let frac = if total > 0 {
            done as f32 / total as f32
        } else {
            0.
        };
        let p = if self.uninstalling {
            [0.05, 0.1 + 0.7 * frac, 0.92]
                .get(step)
                .copied()
                .unwrap_or(0.95)
        } else {
            [0.01, 0.02 + 0.92 * frac, 0.02 + 0.92 * frac, 0.96, 0.98]
                .get(step)
                .copied()
                .unwrap_or(0.99)
        };
        if (p - self.progress).abs() > 0.001 {
            self.progress = p;
            self.guide.update(cx, |g, cx| g.set_progress(p, cx));
            cx.notify();
        }
        if self.qstep != Some(step) && result.is_none() {
            self.qstep = Some(step);
            if !self.uninstalling {
                let (mode, line) = match step {
                    0 => (Mode::Idle, tr!("installer-q-step-close")),
                    1 => (Mode::Writing, tr!("installer-q-step-copy")),
                    2 => (Mode::Thinking, tr!("installer-q-step-engines")),
                    3 => (Mode::Writing, tr!("installer-q-step-shortcuts")),
                    _ => (
                        Mode::Writing,
                        tr!("installer-q-step-register", system = SYSTEM),
                    ),
                };
                if self.awake {
                    self.guide.update(cx, |g, cx| g.say(line, mode, None, cx));
                }
            }
            cx.notify();
        }
        if let Some(r) = result {
            self.working = false;
            self.finished(r, cx);
        }
    }

    fn finished(&mut self, r: Result<(), Failure>, cx: &mut Context<Self>) {
        if self.closing {
            let code = match &r {
                Ok(()) => ExitCode::Ok,
                Err(f) => crate::run::exit_code(f),
            };
            finish(code);
        }
        match r {
            Ok(()) if self.uninstalling => {
                self.progress = 1.;
                self.go(Screen::UDone, 1, true, cx);
            }
            Ok(()) => {
                self.progress = 1.;
                self.go(Screen::Done, 1, true, cx);
                cx.activate(true);
                if self.launch || self.relaunch {
                    // A moment for Quill's jump, then Folio, where the first use goes on.
                    let wait = if folio_ui::tokens(cx).reduce_motion {
                        1200
                    } else {
                        2600
                    };
                    cx.spawn(async move |this, cx| {
                        cx.background_executor()
                            .timer(Duration::from_millis(wait))
                            .await;
                        let _ = this.update(cx, |s, _| s.open_folio_and_quit());
                    })
                    .detach();
                }
            }
            Err(f) if f.kind == FailKind::Cancelled => {
                let back = if self.is_update() {
                    Screen::Update
                } else {
                    Screen::Welcome
                };
                self.go(back, -1, false, cx);
                self.guide.update(cx, |g, cx| {
                    g.say(tr!("installer-q-cancelled"), Mode::Idle, None, cx)
                });
            }
            Err(f) if f.kind == FailKind::Busy => {
                self.go(Screen::Busy, 1, true, cx);
            }
            Err(f) => {
                self.failure = Some(f);
                self.go(Screen::Error, 1, true, cx);
            }
        }
    }

    /// «Folio está abierto»: once Folio has closed by itself (the meeting ended), carry on.
    fn busy_poll(&mut self, cx: &mut Context<Self>) {
        let dir = if self.uninstalling {
            self.uninstall_dir.clone()
        } else {
            Some(self.plan.dir.clone())
        };
        let Some(dir) = dir else { return };
        let me = std::process::id();
        if self.sys.processes_in(&dir).into_iter().all(|p| p == me) {
            if self.uninstalling {
                self.start_uninstall(cx)
            } else {
                self.start_install(cx)
            }
        }
    }

    fn open_folio_and_quit(&mut self) -> ! {
        install::launch(self.sys.as_ref(), &self.plan.dir, self.relaunch);
        finish(ExitCode::Ok)
    }

    /// The close button (or Alt+F4): while working, cancel first and close when the work has undone itself.
    fn request_close(&mut self, cx: &mut Context<Self>) -> bool {
        if self.working {
            self.closing = true;
            self.cancel.store(true, Ordering::Relaxed);
            cx.notify();
            return false;
        }
        let code = match self.screen {
            Screen::Done | Screen::UDone => ExitCode::Ok,
            Screen::Error => ExitCode::Error,
            _ => ExitCode::Cancelled,
        };
        finish(code)
    }

    // ----- Drawing -----

    fn title_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = folio_ui::tokens(cx).clone();
        let uninstall = self.uninstalling;
        let title = window_title(self.id, uninstall);
        if title != self.window_title {
            window.set_window_title(&title);
            self.window_title = title.clone();
        }
        let logo = div()
            .flex_none()
            .size(px(18.))
            .rounded(px(5.))
            .bg(gpui::rgb(0x1b1c19))
            .border_1()
            .border_color(gpui::rgb(0x33342f))
            .flex()
            .items_center()
            .justify_center()
            .child(
                Icon::new(IconName::Leaf)
                    .size(px(12.))
                    .color(gpui::rgb(0xa9c06a).into()),
            );
        let nightly = (self.id.channel == "nightly").then(|| {
            div()
                .flex_none()
                .px(px(6.))
                .py(px(1.))
                .rounded(px(9.))
                .bg(gpui::rgb(0x3b3354))
                .text_color(gpui::rgb(0xd8ccff))
                .text_size(px(10.5))
                .font_weight(FontWeight::SEMIBOLD)
                .child("Nightly")
        });
        let drag = div()
            .id("bar-drag")
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .items_center()
            .gap(px(9.))
            .pl(px(12.))
            .child(logo)
            .child(div().min_w_0().truncate().child(title))
            .children(nightly);
        let drag = if cfg!(windows) {
            drag.window_control_area(WindowControlArea::Drag)
        } else {
            drag.on_mouse_down(gpui::MouseButton::Left, |_, window, _| {
                window.start_window_move()
            })
        };
        let lang = tap("bar-lang")
            .flex_none()
            .flex()
            .items_center()
            .gap(px(6.))
            .h(px(26.))
            .px(px(9.))
            .mr(px(6.))
            .rounded(px(7.))
            .text_color(t.text_secondary)
            .text_size(t.text_xs)
            .hover(|s| s.bg(t.surface_hover).text_color(t.text_strong))
            .tooltip(Tooltip::text(tr!("installer-lang-tip")))
            .on_click(cx.listener(|s, _, _, cx| s.set_lang(cx)))
            .child(
                Icon::new(IconName::Languages)
                    .size(px(14.))
                    .color(t.text_secondary),
            )
            .child(folio_i18n::lang().native_name());
        let ctl = |id: &'static str, icon: IconName, close: bool, area: WindowControlArea| {
            let b = tap(id)
                .flex_none()
                .w(px(46.))
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(t.text_secondary)
                .child(Icon::new(icon).size(px(14.)).color(t.text_secondary));
            let b = if close {
                b.hover(|s| s.bg(gpui::rgb(0xc42b1c)).text_color(gpui::white()))
            } else {
                b.hover(|s| s.bg(t.surface_hover))
            };
            if cfg!(windows) {
                b.window_control_area(area)
            } else {
                b
            }
        };
        let min = ctl("bar-min", IconName::Minus, false, WindowControlArea::Min)
            .tooltip(Tooltip::text(tr!("installer-minimize")))
            .on_click(|_, window, _| {
                if !cfg!(windows) {
                    window.minimize_window();
                }
            });
        let close = ctl("bar-close", IconName::X, true, WindowControlArea::Close)
            .tooltip(Tooltip::text(tr!("installer-close")))
            .on_click(cx.listener(|s, _, _, cx| {
                if !cfg!(windows) {
                    s.request_close(cx);
                }
            }));
        div()
            .flex_none()
            .h(px(BAR))
            .flex()
            .items_center()
            .bg(t.bg_chrome)
            .border_b_1()
            .border_color(t.border_subtle)
            .text_size(t.text_meta)
            .text_color(t.text_secondary)
            .child(drag)
            .child(lang)
            .child(min)
            .child(close)
            .into_any_element()
    }

    fn license_line(&self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let link = tap("lic-link")
            .text_color(parts::link_color(t))
            .underline()
            .hover(|s| s.text_color(t.text_strong))
            .on_click(cx.listener(|s, _, _, cx| s.open_license(true, cx)))
            .child(tr!("installer-license-link"));
        div()
            .flex()
            .flex_wrap()
            .gap(px(4.))
            .child(tr!("installer-license-before"))
            .child(
                div()
                    .flex()
                    .child(link)
                    .child(tr!("installer-license-after")),
            )
            .into_any_element()
    }

    fn card(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = folio_ui::tokens(cx).clone();
        let t = &t;
        let app = self.id.title;
        let size_mb = self.footer.as_ref().map(|f| mb(f.unpacked)).unwrap_or(0);
        let primary = |id: &'static str, label: String| Button::new(id, label).primary();
        let ghost = |id: &'static str, label: String| Button::new(id, label).ghost();
        let body = div()
            .size_full()
            .flex()
            .flex_col()
            .px(px(28.))
            .pt(px(26.))
            .pb(px(20.));
        let content: Div = match self.screen {
            Screen::Welcome => body
                .child(parts::chip(
                    t,
                    IconName::User,
                    tr!("installer-welcome-chip"),
                    false,
                ))
                .child(parts::title(
                    t,
                    tr!("installer-welcome-title", app = app),
                    true,
                ))
                .child(parts::lead(t, {
                    let mut l = tr!("installer-welcome-lead");
                    if self.id.channel == "nightly" {
                        l = format!("{l} {}", tr!("installer-welcome-lead-nightly"));
                    }
                    l
                }))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .mt(px(4.))
                        .child(parts::fact(
                            t,
                            IconName::Download,
                            tr!("installer-welcome-size", mb = size_mb),
                        ))
                        .child(parts::fact(
                            t,
                            IconName::ShieldCheck,
                            tr!("installer-welcome-private"),
                        )),
                )
                .child(parts::grow())
                .child(parts::foot(
                    t,
                    self.license_line(t, cx),
                    vec![
                        ghost("w-options", tr!("installer-options"))
                            .icon(IconName::SlidersHorizontal)
                            .on_click(cx.listener(|s, _, _, cx| s.go(Screen::Options, 1, true, cx)))
                            .into_any_element(),
                        primary("w-install", tr!("installer-install"))
                            .trailing_icon(IconName::ArrowRight)
                            .on_click(cx.listener(|s, _, _, cx| s.start_install(cx)))
                            .into_any_element(),
                    ],
                )),
            Screen::Update => body
                .child(parts::chip(
                    t,
                    IconName::RefreshCw,
                    tr!(
                        "installer-update-chip",
                        from = self.version_from(),
                        to = identity::version()
                    ),
                    true,
                ))
                .child(parts::title(
                    t,
                    tr!("installer-update-title", app = app),
                    true,
                ))
                .child(parts::lead(t, tr!("installer-update-lead")))
                .child(parts::callout(t, IconName::ShieldCheck, false, {
                    let mut l = tr!("installer-update-callout");
                    if self.is_inno() {
                        l = format!("{l} {}", tr!("installer-update-callout-inno"));
                    }
                    l
                }))
                .child(parts::grow())
                .child(parts::foot(
                    t,
                    self.license_line(t, cx),
                    vec![
                        primary("u-update", tr!("installer-update"))
                            .trailing_icon(IconName::ArrowRight)
                            .on_click(cx.listener(|s, _, _, cx| s.start_install(cx)))
                            .into_any_element(),
                    ],
                )),
            Screen::Options => {
                let free = self.sys.free_space(
                    crate::sys::existing_ancestor(&self.plan.dir).unwrap_or(&self.plan.dir),
                );
                // Under 1 GB in MB, so a full disk never reads «0,0 GB» (the unit goes with the number).
                let free = free.unwrap_or(0) as f64;
                let gb = free / (1024. * 1024. * 1024.);
                let gb = if gb >= 10. {
                    format!("{} GB", gb.round() as u64)
                } else if gb >= 1. {
                    format!("{} GB", folio_i18n::decimal(gb, 1))
                } else {
                    format!("{} MB", (free / (1024. * 1024.)).floor() as u64)
                };
                let toggle = |id: &'static str,
                              which: &'static str,
                              on: bool,
                              label: String,
                              sub: Option<String>,
                              cx: &mut Context<Self>| {
                    tap(id)
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .py(px(9.))
                        .border_t_1()
                        .border_color(t.border_subtle)
                        .on_click(cx.listener(move |s, _, _, cx| s.toggle(which, cx)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_size(t.text_md)
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(t.text_strong)
                                        .child(label),
                                )
                                .children(sub.map(|s| {
                                    div().text_size(t.text_xs).text_color(t.text_muted).child(s)
                                })),
                        )
                        .child(Switch::new((id, 1usize), on))
                };
                body.child(parts::title(t, tr!("installer-options-title"), false))
                    .child(parts::label(t, tr!("installer-options-where")))
                    .child(parts::field(
                        t,
                        self.plan.dir.display().to_string(),
                        Button::new("o-change", tr!("installer-options-change"))
                            .sm()
                            .on_click(cx.listener(|s, _, _, cx| s.pick_dir(cx)))
                            .into_any_element(),
                    ))
                    .child(parts::hint(
                        t,
                        tr!(
                            "installer-options-space",
                            need = size_mb,
                            free = gb,
                            drive = self.sys.drive_name(&self.plan.dir)
                        ),
                    ))
                    .child(toggle(
                        "o-start",
                        "start",
                        self.plan.start_menu,
                        tr!("installer-options-start"),
                        Some(tr!("installer-options-start-sub")),
                        cx,
                    ))
                    .child(toggle(
                        "o-desk",
                        "desk",
                        self.plan.desktop,
                        tr!("installer-options-desktop"),
                        None,
                        cx,
                    ))
                    .child(
                        toggle(
                            "o-launch",
                            "launch",
                            self.launch,
                            tr!("installer-options-launch", app = app),
                            None,
                            cx,
                        )
                        .border_b_1(),
                    )
                    .child(parts::grow())
                    .child(parts::foot(
                        t,
                        div(),
                        vec![
                            ghost("o-back", tr!("installer-back"))
                                .icon(IconName::ArrowLeft)
                                .on_click(cx.listener(|s, _, _, cx| {
                                    let back = if s.is_update() {
                                        Screen::Update
                                    } else {
                                        Screen::Welcome
                                    };
                                    s.go(back, -1, true, cx)
                                }))
                                .into_any_element(),
                            primary("o-install", tr!("installer-install"))
                                .trailing_icon(IconName::ArrowRight)
                                .on_click(cx.listener(|s, _, _, cx| s.start_install(cx)))
                                .into_any_element(),
                        ],
                    ))
            }
            Screen::Busy => body
                .child(parts::chip(
                    t,
                    IconName::TriangleAlert,
                    tr!("installer-busy-chip"),
                    false,
                ))
                .child(parts::title(
                    t,
                    tr!("installer-busy-title", app = app),
                    false,
                ))
                .child(parts::lead(
                    t,
                    if self.uninstalling {
                        tr!("installer-busy-lead-uninstall")
                    } else {
                        tr!("installer-busy-lead")
                    },
                ))
                .child(parts::callout(
                    t,
                    IconName::TriangleAlert,
                    true,
                    tr!("installer-busy-callout"),
                ))
                .child(parts::grow())
                .child(parts::foot(
                    t,
                    div(),
                    vec![
                        ghost("b-cancel", tr!("installer-cancel"))
                            .on_click(cx.listener(|s, _, _, cx| {
                                let back = if s.uninstalling {
                                    Screen::Uninstall
                                } else if s.is_update() {
                                    Screen::Update
                                } else {
                                    Screen::Welcome
                                };
                                s.go(back, -1, true, cx)
                            }))
                            .into_any_element(),
                        primary("b-go", tr!("installer-busy-continue", app = app))
                            .trailing_icon(IconName::ArrowRight)
                            .on_click(cx.listener(|s, _, _, cx| {
                                if s.uninstalling {
                                    s.start_uninstall(cx)
                                } else {
                                    s.start_install(cx)
                                }
                            }))
                            .into_any_element(),
                    ],
                )),
            Screen::Progress | Screen::UProgress => {
                let u = self.screen == Screen::UProgress;
                let (step, done, total) = {
                    let l = self.live.lock().unwrap();
                    (l.step, l.done, l.total)
                };
                let names: Vec<String> = if u {
                    vec![
                        tr!("installer-ustep-close"),
                        tr!("installer-ustep-files"),
                        tr!("installer-ustep-entries"),
                    ]
                } else {
                    vec![
                        tr!("installer-step-close"),
                        tr!("installer-step-copy"),
                        tr!("installer-step-engines"),
                        tr!("installer-step-shortcuts"),
                        tr!("installer-step-register", system = SYSTEM),
                    ]
                };
                let heading = if u {
                    tr!("installer-progress-uninstalling")
                } else if self.is_update() {
                    tr!("installer-progress-updating")
                } else {
                    tr!("installer-progress-installing")
                };
                let cancelling = self.cancel.load(Ordering::Relaxed);
                let steps = div().flex().flex_col().gap(px(7.)).children(
                    names.into_iter().enumerate().map(|(i, name)| {
                        let state = if i < step || self.progress >= 1. {
                            StepState::Done
                        } else if i == step {
                            StepState::Now
                        } else {
                            StepState::Waiting
                        };
                        let note = (!u && i == 1 && step == 1 && total > 0)
                            .then(|| tr!("installer-step-mb", done = mb(done), total = mb(total)));
                        parts::step(t, i, state, name, note)
                    }),
                );
                let mut foot_buttons = Vec::new();
                if !u {
                    foot_buttons.push(
                        Button::new(
                            "p-cancel",
                            if cancelling {
                                tr!("installer-progress-cancelling")
                            } else {
                                tr!("installer-cancel")
                            },
                        )
                        .ghost()
                        .busy(cancelling)
                        .on_click(cx.listener(|s, _, _, cx| s.cancel_install(cx)))
                        .into_any_element(),
                    );
                }
                body.child(parts::title(t, heading, false))
                    .child(parts::pct(t, self.progress))
                    .child(parts::bar(t, self.progress))
                    .child(steps)
                    .child(parts::grow())
                    .child(parts::foot(
                        t,
                        if u {
                            String::new()
                        } else {
                            tr!("installer-progress-note")
                        },
                        foot_buttons,
                    ))
            }
            Screen::Done => {
                let where_ = match (self.plan.start_menu, self.plan.desktop) {
                    (true, true) => tr!("installer-done-where-both"),
                    (true, false) => tr!("installer-done-where-start"),
                    (false, true) => tr!("installer-done-where-desktop"),
                    (false, false) => tr!(
                        "installer-done-where-folder",
                        dir = self.plan.dir.display().to_string()
                    ),
                };
                let lead = if self.is_update() {
                    where_
                } else {
                    format!("{where_} {}", tr!("installer-done-first"))
                };
                body.child(parts::big_mark(t, true, "done-mark"))
                    .child(parts::title(
                        t,
                        tr!("installer-done-title", app = app),
                        false,
                    ))
                    .child(parts::lead(t, lead))
                    .child(parts::grow())
                    .child(parts::foot(
                        t,
                        div(),
                        vec![
                            ghost("d-close", tr!("installer-close"))
                                .on_click(cx.listener(|s, _, _, cx| {
                                    s.request_close(cx);
                                }))
                                .into_any_element(),
                            primary("d-open", tr!("installer-open", app = app))
                                .trailing_icon(IconName::ArrowRight)
                                .on_click(cx.listener(|s, _, _, _| s.open_folio_and_quit()))
                                .into_any_element(),
                        ],
                    ))
            }
            Screen::Error => {
                let f = self.failure.clone().unwrap_or(Failure {
                    kind: FailKind::Other,
                    detail: String::new(),
                });
                let lead = match &f.kind {
                    FailKind::NoSpace { drive, need, free } => tr!(
                        "installer-error-space",
                        drive = drive.as_str(),
                        need = mb(*need),
                        free = free / (1024 * 1024)
                    ),
                    FailKind::Folder => tr!("installer-error-folder"),
                    FailKind::Damaged => tr!("installer-error-damaged"),
                    FailKind::Inno => tr!("installer-error-inno"),
                    FailKind::NotInstalled => tr!("installer-error-not-installed", app = app),
                    _ => tr!("installer-error-other"),
                };
                let retry = !matches!(f.kind, FailKind::Damaged | FailKind::NotInstalled);
                let other_folder = !self.uninstalling
                    && matches!(
                        f.kind,
                        FailKind::NoSpace { .. } | FailKind::Folder | FailKind::Other
                    );
                let mut buttons = Vec::new();
                if other_folder {
                    buttons.push(
                        ghost("e-folder", tr!("installer-another-folder"))
                            .icon(IconName::Folder)
                            .on_click(
                                cx.listener(|s, _, _, cx| s.go(Screen::Options, -1, true, cx)),
                            )
                            .into_any_element(),
                    );
                }
                if retry {
                    buttons.push(
                        primary("e-retry", tr!("installer-retry"))
                            .icon(IconName::RefreshCw)
                            .on_click(cx.listener(|s, _, _, cx| {
                                if s.uninstalling {
                                    s.start_uninstall(cx)
                                } else {
                                    s.start_install(cx)
                                }
                            }))
                            .into_any_element(),
                    );
                } else {
                    buttons.push(
                        primary("e-close", tr!("installer-close"))
                            .on_click(cx.listener(|s, _, _, cx| {
                                s.request_close(cx);
                            }))
                            .into_any_element(),
                    );
                }
                let details_link = tap("e-details")
                    .text_color(parts::link_color(t))
                    .underline()
                    .hover(|s| s.text_color(t.text_strong))
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.details = !s.details;
                        cx.notify();
                    }))
                    .child(tr!("installer-details"));
                let show_callout = f.kind != FailKind::NotInstalled;
                body.child(parts::big_mark(t, false, "error-mark"))
                    .child(parts::title(
                        t,
                        if self.uninstalling {
                            tr!("installer-error-title-uninstall")
                        } else {
                            tr!("installer-error-title")
                        },
                        false,
                    ))
                    .child(parts::lead(t, lead))
                    .when(show_callout, |d| {
                        d.child(parts::callout(
                            t,
                            IconName::ShieldCheck,
                            false,
                            tr!("installer-error-callout"),
                        ))
                    })
                    .when(self.details, |d| {
                        d.child(parts::details(t, folio_log::scrub(&f.detail)))
                    })
                    .child(parts::grow())
                    .child(parts::foot(t, div().flex().child(details_link), buttons))
            }
            Screen::Uninstall => body
                .child(parts::title(
                    t,
                    tr!("installer-uninstall-title", app = app),
                    true,
                ))
                .child(parts::lead(
                    t,
                    tr!("installer-uninstall-lead", system = SYSTEM),
                ))
                .child(parts::callout(
                    t,
                    IconName::ShieldCheck,
                    false,
                    div()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.text_strong)
                                .child(tr!("installer-uninstall-callout-strong")),
                        )
                        .child(tr!("installer-uninstall-callout")),
                ))
                .child(parts::grow())
                .child(parts::foot(
                    t,
                    div(),
                    vec![
                        ghost("un-cancel", tr!("installer-cancel"))
                            .on_click(cx.listener(|s, _, _, cx| {
                                s.request_close(cx);
                            }))
                            .into_any_element(),
                        Button::new("un-go", tr!("installer-uninstall"))
                            .brand(t.danger)
                            .on_click(cx.listener(|s, _, _, cx| s.start_uninstall(cx)))
                            .into_any_element(),
                    ],
                )),
            Screen::UDone => {
                let open = tap("ud-data")
                    .text_color(parts::link_color(t))
                    .underline()
                    .hover(|s| s.text_color(t.text_strong))
                    .on_click(cx.listener(|s, _, _, _| {
                        if let Some(d) = install::data_dir(s.sys.as_ref(), s.id) {
                            let notebooks = d.join("notebooks");
                            let _ =
                                s.sys
                                    .open_folder(if notebooks.is_dir() { &notebooks } else { &d });
                        }
                    }))
                    .child(tr!("installer-udone-open-data"));
                body.child(parts::big_mark(t, true, "udone-mark"))
                    .child(parts::title(
                        t,
                        tr!("installer-udone-title", app = app),
                        false,
                    ))
                    .child(parts::lead(t, tr!("installer-udone-lead")))
                    .child(parts::grow())
                    .child(parts::foot(
                        t,
                        div().flex().child(open),
                        vec![
                            primary("ud-close", tr!("installer-close"))
                                .on_click(cx.listener(|s, _, _, cx| {
                                    s.request_close(cx);
                                }))
                                .into_any_element(),
                        ],
                    ))
            }
        };
        let edge = if self.dir_sign >= 0 {
            Edge::Right
        } else {
            Edge::Left
        };
        slide_in(
            content,
            replay_id("screen", self.epoch),
            t,
            edge,
            px(14.),
            t.motion_slow,
        )
        .into_any_element()
    }

    fn license_sheet(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = folio_ui::tokens(cx).clone();
        let sheet = div()
            .w(px(560.))
            .h(px(330.))
            .flex()
            .flex_col()
            .rounded(px(14.))
            .bg(t.surface)
            .border_1()
            .border_color(t.border)
            .shadow(folio_ui::guide::card_shadow(&t))
            .child(
                div()
                    .px(px(18.))
                    .pt(px(16.))
                    .pb(px(8.))
                    .font_family(t.serif.clone())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(19.))
                    .text_color(t.text_strong)
                    .child(tr!("installer-license-title")),
            )
            .child(
                div()
                    .id("lic-text")
                    .flex_1()
                    .min_h_0()
                    .mx(px(18.))
                    .px(px(14.))
                    .py(px(12.))
                    .rounded(px(9.))
                    .bg(t.bg_content)
                    .border_1()
                    .border_color(t.border_subtle)
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex_none()
                            .text_size(t.text_meta)
                            .line_height(relative(1.5))
                            .text_color(t.text_secondary)
                            .whitespace_normal()
                            .child(LICENSE),
                    ),
            )
            .child(
                div().flex().justify_end().px(px(18.)).py(px(12.)).child(
                    Button::new("lic-close", tr!("installer-close"))
                        .primary()
                        .on_click(cx.listener(|s, _, _, cx| s.open_license(false, cx))),
                ),
            );
        let veil = div()
            .id("lic-veil")
            .absolute()
            .top(px(BAR))
            .left_0()
            .right_0()
            .bottom_0()
            .bg(gpui::black().opacity(0.53))
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .child(pop_in(sheet, "lic-sheet", &t));
        fade_in(veil, "lic-fade", &t).into_any_element()
    }
}

impl Render for Setup {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = folio_ui::tokens(cx).clone();
        let bar = self.title_bar(window, cx);
        let card = self.card(cx);
        let scene = self.guide.update(cx, |g, cx| g.compose(card, window, cx));
        let sheet = self.license.then(|| self.license_sheet(cx));
        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(t.bg_window)
            .font_family(t.sans.clone())
            .text_color(t.text)
            .child(bar)
            .child(div().flex_1().relative().child(scene))
            .children(sheet)
            // Painted last: Quill knows the window is still being drawn.
            .child(
                canvas(
                    |_, _, _| (),
                    |_, _, window, cx| folio_ui::mascot::frame_drawn(window, cx),
                )
                .absolute()
                .size_0(),
            )
    }
}

fn same(a: &std::path::Path, b: &std::path::Path) -> bool {
    let n = |p: &std::path::Path| {
        p.to_string_lossy()
            .trim_end_matches(['\\', '/'])
            .replace('/', "\\")
            .to_lowercase()
    };
    n(a) == n(b)
}
