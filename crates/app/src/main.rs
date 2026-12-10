//! Folio desktop (Rust rewrite of the Flutter app).
//! The user-visible product name lives in `theme::APP_NAME`.
//!
// A GUI program: no console window of its own on Windows (see `attach_parent_console`).
#![windows_subsystem = "windows"]

mod app;
mod field;
mod keys;
mod lock;
mod lock_app;
mod nbmeta;
mod onboarding;
mod recovery_pdf;
mod recovery_ui;
mod sec_dialogs;
mod settings_view;
mod strength;
mod clock;
mod home;
mod overview;
mod screens;
mod tasks;
mod meeting;
mod engine;
mod engine_fake;
mod engine_worker;
mod meetings_ui;
mod meetings_hub;
mod meeting_live;
mod meeting_page;
mod meeting_popup;
mod meeting_prefs;
mod meeting_card;
mod meeting_settings;
mod meeting_models;
mod meetings_glue;
mod capture;
mod cal_composer;
mod cal_data;
mod calendar_view;
mod cal_model;
mod dateparse;
mod attach;
mod appearance;
mod block_cards;
mod bookmark;
mod file_block;
mod kinds;
mod kanban;
mod kanban_board;
mod kanban_view;
mod kanban_sheet;
mod task_block;
mod task_view;
mod code;
mod mention;
mod paste;
mod page_code;
mod image;
mod page_ext;
mod slash;
mod table;
mod chrome;
mod prefs;
mod tabs;
mod tree;
mod blocks;
mod doc;
mod edit;
mod editor;
mod fold;
mod heights;
mod history;
mod history_model;
mod history_view;
mod graph_canvas;
mod graph_layout;
mod graph_model;
mod graph_panel;
mod graph_preview;
mod graph_view;
mod links_view;
mod maintenance;
mod side_screens;
mod toasts;
mod trash_view;
mod ids;
mod markup;
mod model;
mod notebooks;
mod ops;
mod opener;
mod page;
mod paths;
mod perf;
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

const USAGE: &str = "usage: folio [--notebook ID_OR_NAME] [--open-largest] [--data-dir DIR]
  folio                                  open the most recently used notebook
  folio --import V1_REPO_DIR             import a v1 vault into a NEW notebook and open it
  folio --import-name DISPLAY_NAME       same, for an old-app vault found by display name
  folio --new-synthetic PAGES BLOCKS     new synthetic notebook
  folio --huge-page N                    (with or without --new-synthetic) one page of N blocks
  folio --stress N                       in-memory synthetic page, nothing is stored
  folio --open-largest                   also open the page with the most blocks
  folio --bench-open [N]                 in-memory synthetic page of N blocks (default 10000): print load and
                                         first-frame times (`bench-open:` line on stderr) and quit";

fn parse_args() -> Result<Startup, String> {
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
            "--data-dir" => data_dir = Some(PathBuf::from(args.next().ok_or("--data-dir needs a directory")?)),
            "-h" | "--help" => return Err(USAGE.into()),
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
    Ok(Startup { source, open_largest, data_dir })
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

fn main() {
    attach_parent_console();
    let startup = match parse_args() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    };

    let settings_dir = startup.data_dir.clone().or_else(|| paths::data_dir().ok());
    gpui_platform::application().with_assets(folio_ui::Assets).run(move |cx: &mut App| {
        // Tokens first (they register the bundled fonts); the Theme adapter follows them.
        let settings = settings_dir.as_deref().map(prefs::Settings::load).unwrap_or_default();
        folio_ui::init(cx, folio_ui::Appearance::Dark);
        settings.apply(folio_ui::Appearance::Dark, cx);
        theme::install(cx);
        cx.set_global(prefs::PrefsGlobal(settings));
        {
            let theme = cx.global::<theme::Theme>();
            eprintln!(
                "[folio] fonts: title={}, sans={}, mono={}",
                theme.heading, theme.sans, theme.mono
            );
        }
        editor::bind_keys(cx);
        page::bind_keys(cx);
        app::bind_keys(cx);

        let bounds = Bounds::centered(None, size(px(1280.), px(800.)), cx);
        let perf = Rc::new(RefCell::new(perf::Perf::default()));
        let opened = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some(theme::WINDOW_TITLE.into()),
                    ..Default::default()
                }),
                focus: true,
                // Below this the chrome (sidebar, tabs, right panel) leaves the screens too little
                // room; the old Flutter app's minimum was 1280x720, this one tolerates a little less.
                window_min_size: Some(size(px(960.), px(600.))),
                ..Default::default()
            },
            move |window, cx| {
                // The notebook opens on the background executor once the app
                // exists; warm the text system while that runs.
                // Follow the system look (when the settings say so) now and whenever it changes.
                let sys = prefs::system_appearance(window.appearance());
                cx.global::<prefs::PrefsGlobal>().0.clone().apply(sys, cx);
                window
                    .observe_window_appearance(|window, cx| {
                        let s = cx.global::<prefs::PrefsGlobal>().0.clone();
                        s.apply(prefs::system_appearance(window.appearance()), cx);
                    })
                    .detach();
                let app = cx.new(|cx| FolioApp::new(startup, perf, settings_dir, cx));
                let t0 = std::time::Instant::now();
                cx.global::<theme::Theme>().warm_text(window);
                trace!("warm_text: {:.1} ms", t0.elapsed().as_secs_f64() * 1000.);
                app
            },
        );
        cx.spawn(async move |cx| {
            if let Err(e) = opened.await {
                eprintln!("[folio] could not open window: {e:#}");
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                // Everything queued is written before the process goes away.
                if let Some(g) = cx.try_global::<app::WriterGlobal>() {
                    g.shutdown();
                }
                cx.quit();
            }
        })
        .detach();
        cx.on_app_quit(|cx| {
            if let Some(g) = cx.try_global::<app::WriterGlobal>() {
                g.shutdown();
            }
            async {}
        })
        .detach();
        cx.activate(true);
    });
}
