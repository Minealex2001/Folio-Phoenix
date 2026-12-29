//! Folio desktop (Rust rewrite of the Flutter app).
//! The user-visible product name lives in `theme::APP_NAME`.
//!
// A GUI program: no console window of its own on Windows (see `attach_parent_console`).
#![windows_subsystem = "windows"]

mod app;
mod app_menu;
mod ask;
#[cfg_attr(target_arch = "wasm32", path = "assist/none.rs")]
mod assist;
mod app_menu_ui;
mod crash;
mod deep_link;
mod far;
mod crash_ui;
mod desktop_only;
mod formula_view;
mod diag;
mod backups;
mod backup_ui;
mod updates;
mod update_ui;
mod file_assoc;
mod relocate;
mod relocate_ui;
mod autostart;
mod wording;
mod instance;
mod shell;
mod titlebar;
mod tray;
#[cfg(target_arch = "wasm32")]
mod web;
mod window_frame;
mod field;
mod textarea;
mod quill;
mod pc_load;
mod keymap;
mod keys_view;
mod keys;
mod quick_unlock;
mod lock;
mod cloud;
mod lock_app;
mod nbmeta;
mod onb_scene;
mod onboarding;
mod first_run;
mod first_week;
mod impex_glue;
mod impex_ui;
mod integrations_view;
mod recovery_pdf;
mod recovery_ui;
mod sec_dialogs;
mod settings_view;
mod settings_browser_search;
mod about_view;
mod strength;
mod clock;
mod home;
mod home_header;
mod home_hero;
mod home_image;
mod notified;
mod notebook_prefs;
mod overview;
mod screens;
mod tasks;
mod templates;
#[cfg(not(target_arch = "wasm32"))]
mod music;
#[cfg(target_arch = "wasm32")]
#[path = "music/none.rs"]
mod music;
mod meeting;
mod meet_far;
mod engine;
mod engine_fake;
mod engine_worker;
mod meetings_ui;
mod meetings_hub;
mod meeting_live;
mod meeting_audio;
mod meeting_page;
mod meeting_popup;
mod meeting_prefs;
mod voices;
mod voices_settings;
mod meeting_card;
mod meeting_settings;
mod meeting_models;
mod model_import;
mod model_source;
mod model_source_ui;
mod meetings_glue;
mod callout;
mod capture;
mod capture_into;
mod acct_secrets;
mod cal_account_dialog;
mod cal_accounts;
mod icon_pic;
mod sys_accent;
mod syscal;
mod cal_oauth;
mod cal_alarms;
mod cal_locked;
mod cal_meet;
mod call_detect;
mod cal_snapshot;
mod cal_sync;
mod follow;
mod links;
mod cal_composer;
mod cal_connect;
mod cal_data;
mod cal_home;
mod calendar_view;
mod cal_model;
mod cal_sheet;
use folio_store::dateparse;
#[cfg(test)]
mod demo_seed;
mod attach;
mod appearance;
mod block_cards;
mod bookmark;
mod embed_preview;
mod file_block;
mod kinds;
mod database;
use folio_interop::kanban;
mod kanban_board;
mod kanban_view;
use folio_interop::drive_data;
mod drive_view;
mod drive_glue;
mod page_agenda;
mod page_embed;
use folio_interop::page_embed as page_embed_data;
mod page_embed_glue;
mod drive_extra;
mod drive_viewer;
mod drive_dialogs;
mod columns;
mod composite_pictures;
mod composite_view;
mod composite_group;
mod kanban_sheet;
mod canvas_view;
mod canvas_paint;
mod canvas_ui;
mod canvas_host;
mod media_host;
mod movie_view;
mod pdf_view;
mod canvas_export;
mod canvas_clip;
mod canvas_raster;
mod canvas_preview;
mod canvas_cards;
use folio_interop::task_block;
mod task_view;
mod task_move;
mod task_repeat;
mod task_when;
use folio_interop::code;
mod mention;
mod paste;
mod web_save;
mod page_code;
mod image;
mod page_draw;
mod page_ext;
mod emoji_pop;
mod page_header;
mod page_live;
mod peers;
mod remarks;
mod page_header_pop;
mod page_props;
mod page_quill;
mod page_synced;
mod page_float;
mod registry;
mod rescue;
mod slash;
use folio_core::table;
mod chrome;
mod picker;
mod prefs;
mod tabs;
mod nav_history;
mod tree;
mod tree_dnd;
mod tree_state;
mod tree_ui;
mod move_dialog;
mod blocks;
mod doc;
mod edit;
mod editor;
mod fold;
mod full_page;
mod inline_math;
mod heights;
mod history;
mod history_model;
mod history_view;
mod global_keys;
mod graph_canvas;
use folio_store::{graph_layout, graph_model};
mod graph_preview;
mod graph_view;
mod links_view;
mod side_resize;
mod side_screens;
mod threads;
mod toasts;
mod trash_view;
mod ids;
mod markup;
mod model;
use folio_store::notebooks;
mod ops;
mod opener;
mod page;
mod paths;
mod perf;
mod phone;
mod text_menu;
mod fingers;
mod search;
mod selection;
mod shortcuts;
mod stress;
mod text;
mod theme;
mod trace;
mod writer;
#[cfg(test)]
mod sync_tests;

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use gpui::{App, Bounds, TitlebarOptions, WindowBounds, WindowOptions, prelude::*, px, size};

use app::FolioApp;
use opener::{Source, Startup};

const USAGE: &str = "usage: folio [--notebook ID_OR_NAME] [--open-largest] [--data-dir DIR] [--background]
  folio --background                     start in the notification area, without showing the window
                                         (one Folio runs per data folder: a second start shows the first one)
  folio                                  open the most recently used notebook
  folio --import V1_REPO_DIR             import a v1 vault into a NEW notebook and open it
  folio --import-name DISPLAY_NAME       same, for an old-app vault found by display name
  folio --new-synthetic PAGES BLOCKS     new synthetic notebook
  folio --huge-page N                    (with or without --new-synthetic) one page of N blocks
  folio --stress N                       in-memory synthetic page, nothing is stored
  folio --open-largest                   also open the page with the most blocks
  folio BACKUP.foliobackup               open Folio on the restore flow for that backup
  folio folio://open/PAGE                open Folio on that page
  folio --autostart on|off|status        start Folio with the session or not (as in Ajustes), print the
                                         state and quit (exit code 1 if it is not what was asked)
  folio --bench-open [N]                 in-memory synthetic page of N blocks (default 10000): print load and
                                         first-frame times (`bench-open:` line on stderr) and quit
  folio --quit-running [--data-dir DIR]  ask the Folio of that data folder to quit and wait: exit code 0 when it
                                         closed or none was running, 3 when it refused (a meeting is recording, a
                                         backup, an import or an export is running), 1 when it did not answer
  folio --wait-pid PID                   wait (up to 30 s) for that process to end before claiming the data folder
                                         (the copy that takes over after «Mover a Aplicaciones» / the installer)";

fn parse_args() -> Result<(Startup, Option<PathBuf>), String> {
    let mut args = std::env::args().skip(1).peekable();
    let mut stress = None;
    let mut notebook = None;
    let mut import = None;
    let mut import_name = None;
    let mut synth: Option<(usize, usize)> = None;
    let mut huge: Option<usize> = None;
    let mut open_largest = false;
    let mut data_dir = None;
    let mut bench = false;
    let mut open_backup = None;
    let num = |args: &mut dyn Iterator<Item = String>, what: &str| -> Result<usize, String> {
        let v = args.next().ok_or(format!("{what} needs a number"))?;
        v.parse::<usize>().map_err(|_| format!("invalid number: {v}"))
    };
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--stress" => stress = Some(num(&mut args, "--stress")?),
            "--notebook" => notebook = Some(args.next().ok_or("--notebook needs an id or name")?),
            "--import" => import = Some(PathBuf::from(args.next().ok_or("--import needs a directory")?)),
            "--import-name" => import_name = Some(args.next().ok_or("--import-name needs a name")?),
            "--new-synthetic" => {
                let p = num(&mut args, "--new-synthetic")?;
                let b = num(&mut args, "--new-synthetic")?;
                synth = Some((p, b));
            }
            "--huge-page" => huge = Some(num(&mut args, "--huge-page")?),
            "--open-largest" => open_largest = true,
            "--bench-open" => {
                bench = true;
                // Optional block count.
                stress = Some(
                    args.next_if(|a| a.parse::<usize>().is_ok())
                        .and_then(|a| a.parse().ok())
                        .unwrap_or(10_000),
                );
            }
            // Read by `main` (`background`): starts without showing the window.
            "--background" => {}
            // Passed by the relauncher after an update (macOS and Linux); the start itself tells.
            "--updated" => {}
            // Read by `main` (`quit_running_command`, `wait_pid_arg`) and `relocate::arrival`.
            "--quit-running" | "--relocated" => {}
            "--wait-pid" => {
                let v = args.next().ok_or("--wait-pid needs a process id")?;
                v.parse::<u32>().map_err(|_| format!("invalid process id: {v}"))?;
            }
            "--eject" => {
                args.next().ok_or("--eject needs a path")?;
            }
            "--data-dir" => data_dir = Some(PathBuf::from(args.next().ok_or("--data-dir needs a directory")?)),
            "-h" | "--help" => return Err(USAGE.into()),
            // A backup file (double-clicked in the file manager, or given by hand): the restore flow opens.
            // An address of ours from another program: like a backup, it goes to the running Folio if there is one.
            s if deep_link::is_link(s) => open_backup = Some(PathBuf::from(s)),
            s if file_assoc::backup_arg(s).is_some() => open_backup = file_assoc::backup_arg(s),
            s => return Err(format!("unknown argument: {s}
{USAGE}")),
        }
    }
    perf::set_bench_open(bench);
    let source = if let Some(n) = stress {
        Source::Stress(n)
    } else if let Some(r) = import {
        Source::Import(r)
    } else if let Some(n) = import_name {
        Source::ImportName(n)
    } else if synth.is_some() || huge.is_some() {
        let (pages, blocks_per_page) = synth.unwrap_or((20, 12));
        Source::Synthetic { pages, blocks_per_page, huge_page: huge }
    } else if let Some(n) = notebook {
        Source::Notebook(n)
    } else {
        Source::MostRecent
    };
    Ok((Startup { source, open_largest, data_dir }, open_backup))
}

/// Without a console of its own, text output would be lost when Folio is started from a
/// terminal. Borrow the parent's console if there is one; do nothing when started from the
/// shell or when output is already redirected to a pipe or file.
#[cfg(windows)]
fn attach_parent_console() {
    unsafe extern "system" {
        fn AttachConsole(process_id: u32) -> i32;
    }
    const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
    // SAFETY: plain Win32 call with no pointers; failure (no parent console) is harmless.
    unsafe {
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

#[cfg(not(windows))]
fn attach_parent_console() {}

/// `folio --autostart on|off|status [--data-dir DIR]`: the same switch as Ajustes › General, without a
/// window (the CI smoke tests use it with `FOLIO_AUTOSTART_NAME`). `None` when not asked.
fn autostart_command() -> Option<i32> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let i = args.iter().position(|a| a == "--autostart")?;
    let dir = args.iter().position(|a| a == "--data-dir").and_then(|j| args.get(j + 1)).map(PathBuf::from);
    let want = match args.get(i + 1).map(String::as_str) {
        Some("on") => Some(true),
        Some("off") => Some(false),
        Some("status") => None,
        _ => {
            eprintln!("--autostart needs on, off or status\n{USAGE}");
            return Some(2);
        }
    };
    let now = match want {
        Some(on) => autostart::set_enabled(on, dir.as_deref()),
        None => autostart::is_enabled(dir.as_deref()),
    };
    println!("autostart: {}", if now { "on" } else { "off" });
    Some(if want.is_some_and(|w| w != now) { 1 } else { 0 })
}

/// `folio --quit-running [--data-dir DIR]`: asks the running Folio of that data folder to quit and waits for it
/// (the Windows installer and the copy that takes over use it). `None` when not asked.
fn quit_running_command() -> Option<i32> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if !args.iter().any(|a| a == "--quit-running") {
        return None;
    }
    let dir = args.iter().position(|a| a == "--data-dir").and_then(|j| args.get(j + 1)).map(PathBuf::from).or_else(|| paths::data_dir().ok());
    let Some(dir) = dir else {
        eprintln!("--quit-running: no data folder");
        return Some(1);
    };
    let q = instance::quit_running(&instance::key_for(&dir), web_time::Duration::from_secs(30));
    println!("quit-running: {}", match q {
        instance::Quit::NotRunning => "not running",
        instance::Quit::Closed => "closed",
        instance::Quit::Busy => "busy",
        instance::Quit::Failed => "no answer",
    });
    Some(q.exit_code())
}

/// `--wait-pid PID`, when given (`parse_args` already checked the number).
fn wait_pid_arg() -> Option<u32> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let i = args.iter().position(|a| a == "--wait-pid")?;
    args.get(i + 1)?.parse().ok()
}

/// When the process started: the startup times of the log count from here.
pub static START: std::sync::OnceLock<web_time::Instant> = std::sync::OnceLock::new();

/// Milliseconds since the process started, for the log.
pub fn since_start() -> diag::Value {
    START.get().map(|t| diag::since(*t)).unwrap_or(diag::Value::Word("-"))
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    START.get_or_init(web_time::Instant::now);
    attach_parent_console();
    if let Some(code) = autostart_command() {
        std::process::exit(code);
    }
    if let Some(code) = quit_running_command() {
        std::process::exit(code);
    }
    let (startup, open_backup) = match parse_args() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    };

    // A copy that takes over (after «Mover a Aplicaciones» or an installer): the old process quits first, so the
    // data folder is free to claim. Bounded: a process that never ends must not keep Folio from opening.
    if let Some(pid) = wait_pid_arg()
        && !instance::wait_for_exit(pid, web_time::Duration::from_secs(30))
    {
        eprintln!("[folio] process {pid} did not end in 30 s; going on");
    }
    let settings_dir = startup.data_dir.clone().or_else(|| paths::data_dir().ok());
    let background = autostart::started_by_the_system();
    // One Folio per data folder: a second start shows the running one and exits. Its other arguments
    // are not forwarded (see `instance.rs`). In-memory runs (--stress, --bench-open) are not instances.
    let instance_key = settings_dir.as_deref().filter(|_| !matches!(startup.source, Source::Stress(_))).map(instance::key_for);
    let _instance_guard = match instance_key.as_deref().map(|k| instance::claim(k, !background, open_backup.as_deref())) {
        Some(instance::Claim::Second) => {
            eprintln!("[folio] Folio is already running with this data folder; showing it");
            return;
        }
        Some(instance::Claim::First(g)) => Some(g),
        None => None,
    };
    // The log, the clean-exit marker and the panic hook belong to the one Folio of this data folder.
    if let (Some(dir), Some(_)) = (settings_dir.as_deref(), _instance_guard.as_ref()) {
        // The language of folder and keychain-entry names, fixed per installation (before the log
        // folder exists: an existing log is how an old installation is told apart).
        // A new installation takes the language chosen in the installer (`install.json`), as the interface does below.
        let forced = std::env::var("FOLIO_LANG").ok();
        let exe_dir = std::env::current_exe().ok().and_then(|e| e.parent().map(PathBuf::from));
        let installer = relocate::language_to_store(None, exe_dir.as_deref());
        folio_i18n::set_names_lang(prefs::names_language_at_start(dir, folio_i18n::resolve(forced.as_deref().or(installer))));
        crash::init(dir);
        // Warnings of gpui, wgpu, reqwest… reach the log (scrubbed like the rest).
        diag::install_log_bridge();
        diag::info(
            "system: environment",
            &[
                ("os", std::env::consts::OS.into()),
                ("arch", std::env::consts::ARCH.into()),
                ("data", dir.into()),
                ("background", background.into()),
            ],
        );
        // The switches only (their values may be paths or notebook names).
        let flags: Vec<String> = std::env::args().skip(1).filter(|a| a.starts_with("--")).collect();
        diag::info(
            "startup: details",
            &[
                ("version", env!("CARGO_PKG_VERSION").into()),
                ("debug", cfg!(debug_assertions).into()),
                ("flags", diag::text(flags.join(" "))),
                ("opens_backup", open_backup.is_some().into()),
                ("origin", match startup.source {
                    Source::Stress(_) => "in-memory stress test",
                    Source::Import(_) | Source::ImportName(_) => "import",
                    Source::Synthetic { .. } => "synthetic notebook",
                    Source::Notebook(_) => "chosen notebook",
                    Source::MostRecent => "most recent",
                }.into()),
            ],
        );
    }
    // Where the public models live (Quill's engine, Whisper, «Origen de los modelos»), known from the start
    // and not only once the meetings engine has been found.
    // The interface language, before any text is made (tray, menus, first window). `FOLIO_LANG=en|es`
    // overrides the setting (tests and screenshots).
    {
        let mut stored = settings_dir.as_deref().map(prefs::Settings::load).and_then(|s| s.language);
        // The language chosen in the installer (`install.json` next to the executable) is the initial one when none is stored.
        let exe_dir = std::env::current_exe().ok().and_then(|e| e.parent().map(PathBuf::from));
        if let (Some(code), Some(dir)) = (relocate::language_to_store(stored.as_deref(), exe_dir.as_deref()), settings_dir.as_deref()) {
            let mut s = prefs::Settings::load(dir);
            s.language = Some(code.to_string());
            match s.save(dir) {
                Ok(()) => {
                    diag::info("startup: language taken from install.json", &[("lang", diag::text(code))]);
                    stored = Some(code.to_string());
                }
                Err(e) => diag::warn("startup: could not store the language of install.json", &[("error", diag::err(&e))]),
            }
        }
        let forced = std::env::var("FOLIO_LANG").ok();
        folio_i18n::set_lang(folio_i18n::resolve(forced.as_deref().or(stored.as_deref())));
        diag::info("startup: language", &[("lang", diag::text(folio_i18n::lang().code())), ("names", diag::text(folio_i18n::names_lang().code()))]);
    }
    if let Some(dir) = settings_dir.as_deref() {
        meeting_models::init(dir);
    }
    // A notebook opened by a newer Folio's format change is backed up first (folio_store calls this).
    folio_store::set_migration_backup_hook(backups::backup_before_migration);
    if let Some(p) = open_backup {
        match p.to_str().filter(|s| deep_link::is_link(s)) {
            Some(link) => deep_link::queue(link),
            None => file_assoc::queue_open(p),
        }
    }
    // Double-clicking a backup in Explorer opens Folio on it (Windows; see file_assoc.rs for the others).
    // Never during cargo test: this is the real program only.
    crate::threads::spawn(file_assoc::ensure_registered);
    // Started by «Mover a Aplicaciones» from a disk image: this copy ejects the disk (macOS; nothing elsewhere).
    relocate::after_arrival(&relocate::arrival());
    run_window(gpui_platform::application(), startup, settings_dir, instance_key, background);
}

/// The page starts it once its storage is open (`web::start`).
#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(target_arch = "wasm32")]
fn run_app() {
    START.get_or_init(web_time::Instant::now);
    let dir = PathBuf::from(web::DATA);
    let theirs = web::language();
    folio_i18n::set_names_lang(prefs::names_language_at_start(&dir, folio_i18n::resolve(theirs.as_deref())));
    let stored = prefs::Settings::load(&dir).language;
    folio_i18n::set_lang(folio_i18n::resolve(stored.as_deref().or(theirs.as_deref())));
    let startup = Startup { source: Source::MostRecent, open_largest: false, data_dir: Some(dir.clone()) };
    run_window(gpui_platform::single_threaded_web(), startup, Some(dir), None, false);
}

fn run_window(app: gpui::Application, startup: Startup, settings_dir: Option<PathBuf>, instance_key: Option<String>, background: bool) {
    // shell::hooks: Dock reopen, and files macOS hands to the running app (they reach file_assoc's queue).
    shell::hooks(app.with_assets(folio_ui::Assets)).run(move |cx: &mut App| {
        // Tokens first (they register the bundled fonts); the Theme adapter follows them.
        let settings = settings_dir.as_deref().map(prefs::Settings::load).unwrap_or_default();
        folio_ui::init(cx, folio_ui::Appearance::Dark);
        icon_pic::init(cx);
        settings.apply(folio_ui::Appearance::Dark, cx);
        theme::install(cx);
        cx.set_global(prefs::PrefsGlobal(settings));
        {
            let theme = cx.global::<theme::Theme>();
            diag::info("startup: fonts", &[("headings", diag::text(theme.heading.to_string())), ("text", diag::text(theme.sans.to_string())), ("mono", diag::text(theme.mono.to_string()))]);
        }
        keymap::bind_all(cx);

        crate::app_menu::install(cx);

        let bounds = Bounds::centered(None, size(px(1280.), px(800.)), cx);
        // Test hook (debug builds only): `FOLIO_TEST_WINDOW=390x760`, the size of a phone (`phone.rs`).
        let test: Option<(f32, f32)> = std::env::var("FOLIO_TEST_WINDOW").ok().filter(|_| cfg!(debug_assertions)).and_then(|v| {
            let (w, h) = v.split_once('x')?;
            Some((w.parse().ok()?, h.parse().ok()?))
        });
        let bounds = test.map_or(bounds, |(w, h)| Bounds::new(gpui::point(px(0.), px(0.)), size(px(w), px(h))));
        let row = folio_ui::tokens(cx).tab_strip_height;
        let perf = Rc::new(RefCell::new(perf::Perf::default()));
        let opened = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                // Folio draws its own title bar on the three systems (`titlebar.rs`, `window_frame.rs`).
                titlebar: Some(TitlebarOptions {
                    title: Some(theme::window_title().into()),
                    appears_transparent: true,
                    traffic_light_position: Some(titlebar::traffic_light_position(row)),
                }),
                app_owns_titlebar_drag: true,
                window_decorations: Some(gpui::WindowDecorations::Client),
                focus: !background,
                // `--background` (autostart): only the tray icon until the user opens the window.
                show: !background,
                // Below this the chrome (sidebar, tabs, right panel) leaves the screens too little
                // room; the old Flutter app's minimum was 1280x720, this one tolerates a little less.
                window_min_size: test.is_none().then_some(size(px(960.), px(600.))),
                ..Default::default()
            },
            move |window, cx| {
                // The notebook opens on the background executor once the app
                // exists; warm the text system while that runs.
                // Follow the system look (when the settings say so) now and whenever it changes.
                crash::set_gpu(window.gpu_specs());
                let sys = prefs::system_appearance(window.appearance());
                cx.global::<prefs::PrefsGlobal>().0.clone().apply(sys, cx);
                prefs::follow_accent(cx);
                window
                    .observe_window_appearance(|window, cx| {
                        let s = cx.global::<prefs::PrefsGlobal>().0.clone();
                        s.apply(prefs::system_appearance(window.appearance()), cx);
                    })
                    .detach();
                window.on_window_should_close(cx, |_, cx| shell::should_close(cx));
                fingers::watch(window, cx);
                window.observe_window_visibility(|vis, _, cx| shell::visibility_changed(vis, cx)).detach();
                let app = cx.new(|cx| {
                    // Something activated the hidden window (the floating meeting window's «Abrir en
                    // Folio»): show it too.
                    cx.observe_window_activation(window, |_, window, cx| {
                        if window.is_window_active() {
                            shell::show_if_hidden(cx);
                            prefs::follow_accent(cx);
                        }
                        // The title bar dims with the window.
                        cx.notify();
                    })
                    .detach();
                    FolioApp::new(startup, perf, settings_dir, cx)
                });
                let t0 = web_time::Instant::now();
                cx.global::<theme::Theme>().warm_text(window);
                trace!("warm_text: {:.1} ms", t0.elapsed().as_secs_f64() * 1000.);
                app
            },
        );
        let tray_class = instance_key.as_deref().map(instance::tray_class);
        cx.spawn(async move |cx| match opened.await {
            Err(e) => {
                diag::error("startup: could not open the main window (GPU or graphics driver?)", &[("error", diag::err(&e)), ("since_start_ms", since_start())]);
                cx.update(|cx| cx.quit());
            }
            Ok(main) => cx.update(|cx| {
                diag::info("startup: window open", &[("since_start_ms", since_start())]);
                #[cfg(target_arch = "wasm32")]
                {
                    web::painted();
                    web::shown(main, cx);
                }
                if let Ok(c) = main.read(cx).map(|a| a.cloud.clone()) {
                    cx.set_global(cloud::boxes::CloudGlobal(c));
                }
                let hwnd = main.update(cx, |_, window, _| shell::hwnd_of(window)).unwrap_or(0);
                // The tray window carries the instance's class name, so a second start can find it.
                let rx = tray::create(tray_class.as_deref().unwrap_or("Folio.Tray"));
                shell::install(main, hwnd, rx, cx);
                assist::install(cx);
                // gpui ignores `show: false` on Linux (it maps every window it opens): hide it now.
                if background && cfg!(target_os = "linux") {
                    shell::hide_main(cx);
                }
                // Debug builds: FOLIO_DEBUG_ERROR=<ms> panics on a background thread, an error Folio survives.
                if let Some(after) = crash::debug_error_after() {
                    crate::threads::Builder::new()
                        .name("folio-debug-error".into())
                        .spawn(move || {
                            std::thread::sleep(after);
                            panic!("FOLIO_DEBUG_ERROR: error provocado a propósito en segundo plano");
                        })
                        .ok();
                }
                // Debug builds: FOLIO_DEBUG_PANIC=<ms> crashes the UI thread on purpose (tools/ci/smoke.sh).
                if let Some(after) = crash::debug_panic_after() {
                    cx.spawn(async move |cx| {
                        cx.background_executor().timer(after).await;
                        cx.update(|_| panic!("FOLIO_DEBUG_PANIC: fallo provocado a propósito para probar los informes"));
                    })
                    .detach();
                }
            }),
        })
        .detach();
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                diag::info("shutdown: the last window was closed", &[("since_start_ms", since_start())]);
                // Everything queued is written before the process goes away.
                if let Some(g) = cx.try_global::<app::WriterGlobal>() {
                    g.shutdown();
                }
                cloud::boxes::on_quit(cx);
                movie_view::drop_copies();
                crash::clean_exit();
                cx.quit();
            }
        })
        .detach();
        cx.on_app_quit(|cx| {
            diag::info("shutdown: the application is ending", &[("since_start_ms", since_start())]);
            tray::remove();
            if let Some(g) = cx.try_global::<app::WriterGlobal>() {
                g.shutdown();
            }
            cloud::boxes::on_quit(cx);
                movie_view::drop_copies();
            crash::clean_exit();
            async {}
        })
        .detach();
        cx.activate(true);
    });
}
