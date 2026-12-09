//! Folio desktop — phase-0 GPUI prototype (Rust rewrite of the Flutter app).
//! The user-visible product name lives in `theme::APP_NAME`.
//!
//! Usage:
//!   folio [REPO_DIR]                 open the vault repo directory
//!   folio                            open the discovered vault with most pages
//!   folio --vault-name NAME          open the discovered vault named NAME
//!   folio --open-largest             also open the page with the most blocks
//!   folio --stress N                 synthetic page of N blocks (no vault)

mod app;
mod blocks;
mod doc;
mod editor;
mod history;
mod ids;
mod markup;
mod model;
mod ops;
mod page;
mod perf;
mod shortcuts;
mod sidebar;
mod stress;
mod text;
mod theme;

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use gpui::{App, Bounds, TitlebarOptions, WindowBounds, WindowOptions, prelude::*, px, size};

use app::{FolioApp, Source, Startup};

fn parse_args() -> Result<Startup, String> {
    let mut args = std::env::args().skip(1);
    let mut stress = None;
    let mut vault_name = None;
    let mut repo = None;
    let mut open_largest = false;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--stress" => {
                let n = args.next().ok_or("--stress needs a block count")?;
                stress = Some(
                    n.parse::<usize>()
                        .map_err(|_| format!("invalid block count: {n}"))?,
                );
            }
            "--vault-name" => {
                vault_name = Some(args.next().ok_or("--vault-name needs a name")?);
            }
            "--open-largest" => open_largest = true,
            "-h" | "--help" => {
                return Err("usage: folio [REPO_DIR] [--vault-name NAME] [--open-largest] \
                            [--stress N]"
                    .into());
            }
            s if s.starts_with("--") => return Err(format!("unknown option: {s}")),
            s => repo = Some(PathBuf::from(s)),
        }
    }
    let source = match (stress, repo) {
        (Some(n), _) => Source::Stress(n),
        (None, Some(repo)) => Source::Repo(repo),
        (None, None) => Source::Discover { vault_name },
    };
    Ok(Startup {
        source,
        open_largest,
    })
}

fn main() {
    let startup = match parse_args() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    };

    gpui_platform::application().run(move |cx: &mut App| {
        let theme = theme::Theme::dark(cx);
        eprintln!(
            "[folio] fonts: serif={}, sans={}, mono={}",
            theme.serif, theme.sans, theme.mono
        );
        cx.set_global(theme);
        editor::bind_keys(cx);
        page::bind_keys(cx);

        let bounds = Bounds::centered(None, size(px(1280.), px(800.)), cx);
        let perf = Rc::new(RefCell::new(perf::Perf::default()));
        let opened = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some(theme::APP_NAME.into()),
                    ..Default::default()
                }),
                focus: true,
                ..Default::default()
            },
            move |_, cx| cx.new(|cx| FolioApp::new(startup, perf, cx)),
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
                cx.quit();
            }
        })
        .detach();
        cx.activate(true);
    });
}
