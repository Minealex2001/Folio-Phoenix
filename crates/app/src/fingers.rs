//! The fingers on a touch screen, on the systems where GPUI 0.3.0 does not know them: on Windows and X11 it only
//! sees the mouse the system makes up for them (nothing scrolls), and under Wayland it sees nothing. Here they are
//! taken from the system and given to GPUI, which turns them into taps and scrolls; `folio_ui::touch` does the rest.
//!
//! In a browser GPUI already has them, and a Mac has no touch screen. A pen is a mouse for all of them.

use folio_ui::touch::Hands;
use futures::StreamExt;
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use gpui::{App, TouchPhase, Window, point, px};

#[cfg(target_os = "linux")]
mod wayland;
#[cfg(windows)]
mod windows;
#[cfg(target_os = "linux")]
mod x11;

/// A finger as the system tells it.
#[derive(Clone, Copy, Debug)]
#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
struct Finger {
    id: u64,
    phase: TouchPhase,
    x: f32,
    y: f32,
    /// In the screen's own pixels, not in the window's.
    device: bool,
}

type Tell = UnboundedSender<Finger>;

/// Start giving the fingers on `window` to it, until it closes.
pub(crate) fn watch(window: &mut Window, cx: &mut App) {
    let (tell, told) = unbounded();
    match system(window, tell) {
        Ok(true) => listen(told, window, cx),
        Ok(false) => {}
        Err(e) => crate::diag::warn("touch: the fingers cannot be read", &[("err", crate::diag::err(&e))]),
    }
}

fn listen(mut told: UnboundedReceiver<Finger>, window: &mut Window, cx: &mut App) {
    window
        .spawn(cx, async move |cx| {
            let mut hands = Hands::default();
            while let Some(f) = told.next().await {
                let gone = cx.update(|window, cx| {
                    let k = if f.device { window.scale_factor() } else { 1. };
                    if let Some(h) = hands.finger(f.id, f.phase, point(px(f.x / k), px(f.y / k))) {
                        h.send(window, cx);
                    }
                });
                if gone.is_err() {
                    return;
                }
            }
        })
        .detach();
}

/// `Ok(false)`: here GPUI has them, or there are none.
#[cfg(windows)]
fn system(window: &Window, tell: Tell) -> anyhow::Result<bool> {
    windows::watch(crate::shell::hwnd_of(window), tell).map(|()| true)
}

#[cfg(target_os = "linux")]
fn system(window: &Window, tell: Tell) -> anyhow::Result<bool> {
    use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
    let Ok(handle) = HasWindowHandle::window_handle(window) else { return Ok(false) };
    match handle.as_raw() {
        RawWindowHandle::Xcb(h) => x11::watch(h.window.get(), tell).map(|()| true),
        RawWindowHandle::Wayland(h) => match HasDisplayHandle::display_handle(window).map(|d| d.as_raw()) {
            Ok(RawDisplayHandle::Wayland(d)) => wayland::watch(d.display, h.surface, tell).map(|()| true),
            _ => Ok(false),
        },
        _ => Ok(false),
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
fn system(_: &Window, _: Tell) -> anyhow::Result<bool> {
    Ok(false)
}

/// A finger touched a text: the keyboard on the screen. (GPUI asks for it in a browser; under Wayland the system
/// brings it by itself when a text is being written.)
pub(crate) fn keyboard(window: &Window) {
    if folio_ui::touch::active() {
        #[cfg(windows)]
        windows::keyboard(crate::shell::hwnd_of(window));
        #[cfg(not(windows))]
        let _ = window;
    }
}
