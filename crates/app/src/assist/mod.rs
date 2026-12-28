//! Quill over any program of the computer, like Siri on a Mac: a pill that listens, does and answers without taking the
//! place of what the person is doing (dueño, 2026-12-28; `docs/ASISTENTE.md`, maqueta `crates/ui/mockup/asistente/`).
//!
//! - `brain.rs`: what is understood and what is done next, with no window nor system (its rules are tested there).
//! - `view.rs`, `view/draw.rs`: the pill. `voice.rs`: what it says aloud.
//! - `place.rs`: where it stands and who has the keyboard, on each system.
//! - `hands.rs`: what it does to the computer (`folio-hands`). `work.rs`: to the notebook. `bells.rs`: timers and alarms.
//! - `likes.rs`: what was chosen for this computer. `settings.rs`: Ajustes › Quill › «En el ordenador».
//!
//! Tests (debug builds only): `FOLIO_ASSIST_FAKE=<file>` opens, sends, sounds and switches off nothing: it writes there what
//! it would have done, and the files it finds are the ones beside it. `FOLIO_ASSIST_HEAR=<file>` is what is heard, a line each time it
//! listens. `FOLIO_ASSIST_CLEAR=1` paints the pill as with a
//! compositor on an X11 without one.

mod bells;
mod brain;
mod hands;
mod likes;
mod place;
pub mod settings;
mod view;
mod voice;
mod work;

use std::cell::RefCell;
use std::sync::{Arc, Mutex};

use folio_hands::Program;
use gpui::prelude::*;
use gpui::{App, Window, WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowOptions};
use web_time::{Duration, Instant};

use hands::Hands;
use view::Pill;

thread_local! {
    static PILL: RefCell<Option<WindowHandle<Pill>>> = const { RefCell::new(None) };
    /// It is being opened: a second press does not open another.
    static OPENING: RefCell<bool> = const { RefCell::new(false) };
}

/// Once, when Folio's window is there.
pub fn install(cx: &mut App) {
    likes::load(cx);
    settings::install(cx);
    bells::wait(cx);
}

pub fn enabled() -> bool {
    likes::ON.load(std::sync::atomic::Ordering::Relaxed)
}

/// The keys that open it.
pub(crate) fn key_of(cx: &App) -> crate::global_keys::Key {
    let keys = cx.try_global::<crate::prefs::PrefsGlobal>().map(|p| p.0.global_shortcuts.clone()).unwrap_or_default();
    crate::global_keys::of(&keys, "quill")
}

pub(crate) fn set_key(on: bool, cx: &mut App) {
    let key = crate::global_keys::Key { on, ..key_of(cx) };
    let Some(main) = crate::shell::main_window(cx) else { return };
    main.update(cx, |app, window, cx| {
        let mut s = app.settings.clone();
        s.global_shortcuts.insert("quill".into(), key);
        let sys = crate::prefs::system_appearance(window.appearance());
        app.apply_settings(s, sys, cx);
    })
    .ok();
}

/// Its shortcut, its line in the menus: open it, or close it if it is there.
pub fn toggle(cx: &mut App) {
    if !enabled() {
        return;
    }
    if let Some(p) = PILL.take() {
        let was = p.update(cx, |p, _, cx| {
            let going = p.is_going();
            p.close(cx);
            going
        });
        if was.is_ok_and(|going| !going) {
            return;
        }
    }
    open(cx);
}

/// In its window, if it is there.
fn with_pill(cx: &mut App, f: impl FnOnce(&mut Window, &mut App)) {
    if let Some(p) = PILL.with_borrow(|p| *p) {
        gpui::AnyWindowHandle::from(p).update(cx, |_, window, cx| f(window, cx)).ok();
    }
}

fn open(cx: &mut App) {
    let Some(main) = crate::shell::main_window(cx) else { return };
    if OPENING.replace(true) {
        return;
    }
    place::hold(cx);
    let l = likes::get(cx);
    let spot = place::spot(l.top, view::scale(folio_ui::tokens(cx)), cx);
    let offer = !l.offered && !key_of(cx).on;
    crate::diag::info("assistant: opened", &[("top", l.top.into()), ("see_through", spot.clear.into())]);
    let (top, clear) = (l.top, spot.clear);
    let opts = |kind| WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(spot.bounds)),
        titlebar: None,
        focus: true,
        show: true,
        kind,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        display_id: spot.display,
        window_background: if clear { WindowBackgroundAppearance::Transparent } else { WindowBackgroundAppearance::Opaque },
        window_decorations: Some(gpui::WindowDecorations::Client),
        ..Default::default()
    };
    let build = move |window: &mut Window, cx: &mut App| {
        crate::fingers::watch(window, cx);
        cx.new(|cx| Pill::new(main, top, clear, offer, window, cx))
    };
    let first = cx.open_window(opts(spot.kind.clone()), build);
    let second = opts(gpui::WindowKind::Normal);
    cx.spawn(async move |cx| {
        let opened = match first.await {
            // GNOME has no `layer_shell`: an ordinary window, where the desktop wants it.
            Err(e) if cfg!(target_os = "linux") => {
                crate::diag::info("assistant: an ordinary window", &[("reason", crate::diag::err(&e))]);
                cx.update(|cx| cx.open_window(second, build)).await
            }
            r => r,
        };
        OPENING.set(false);
        match opened {
            Ok(p) => PILL.set(Some(p)),
            Err(e) => crate::diag::warn("assistant: could not open its window", &[("error", crate::diag::err(&e))]),
        }
    })
    .detach();
}

/// The programs of the computer: to look at them all takes its time.
fn programs(h: &Arc<dyn Hands>) -> Vec<Program> {
    static KEPT: Mutex<Option<(Instant, Vec<Program>)>> = Mutex::new(None);
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    match &*kept {
        Some((at, all)) if at.elapsed() < Duration::from_secs(300) => all.clone(),
        _ => {
            let all = h.apps();
            *kept = Some((Instant::now(), all.clone()));
            all
        }
    }
}
