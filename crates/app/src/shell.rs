//! The main window's life with the tray: closing hides it to the tray (a setting, on by default),
//! minimising can too, the tray's commands are carried out here, and quitting for real goes through
//! [`request_quit`], which asks first while a meeting records or is being processed.

use web_time::Duration;

use futures::StreamExt;
use futures::channel::mpsc::UnboundedReceiver;
use gpui::{App, Global, Window, WindowHandle, WindowVisibility};

use crate::app::FolioApp;
use crate::meeting_page::LiveCmd;
use crate::prefs::PrefsGlobal;
use crate::tray::{self, Cmd, State};

pub struct Shell {
    main: WindowHandle<FolioApp>,
    hwnd: isize,
    /// `request_quit` decided to quit: closing no longer hides.
    quitting: bool,
    /// The «grabación en curso» question is on screen.
    asking: bool,
}

impl Global for Shell {}

/// The native handle of a window that `tray::window` works with: the `HWND` on Windows, the X11 window
/// id on Linux under X11, the `NSView` on macOS; 0 when there is none (Wayland).
pub fn hwnd_of(window: &Window) -> isize {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
        Ok(RawWindowHandle::Xcb(h)) => h.window.get() as isize,
        Ok(RawWindowHandle::Xlib(h)) => h.window as isize,
        Ok(RawWindowHandle::AppKit(h)) => h.ns_view.as_ptr() as isize,
        _ => 0,
    }
}

/// Application-level events: on macOS, clicking the Dock icon or opening Folio again while it runs
/// (`reopen`) shows the window that «close to tray» hid; a file opened with Folio from Finder arrives as
/// a `file://` URL and goes to the restore queue (`instance::push_open_request`); a `folio://` address, to `deep_link`.
pub fn hooks(app: gpui::Application) -> gpui::Application {
    app.on_reopen(show_main);
    app.on_open_urls(|urls| {
        for u in urls {
            if crate::deep_link::is_link(&u) {
                crate::instance::push_open_request(u.into());
            } else if let Some(p) = file_url_path(&u) {
                crate::instance::push_open_request(p);
            }
        }
    });
    app
}

/// `file:///Users/x/copia%20de%20prueba.foliobackup` → its path (percent-decoded).
pub fn file_url_path(url: &str) -> Option<std::path::PathBuf> {
    let rest = url.strip_prefix("file://")?;
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    let (mut out, b) = (Vec::new(), rest.as_bytes());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && let Some(v) = b.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    Some(std::path::PathBuf::from(String::from_utf8(out).ok()?))
}

/// Start serving the tray for the main window.
pub fn install(main: WindowHandle<FolioApp>, hwnd: isize, rx: Option<UnboundedReceiver<Cmd>>, cx: &mut App) {
    cx.set_global(Shell { main, hwnd, quitting: false, asking: false });
    if let Some(mut rx) = rx {
        cx.spawn(async move |cx| {
            while let Some(c) = rx.next().await {
                cx.update(|cx| run(c, cx));
            }
        })
        .detach();
    }
    // The menu and the icon follow the app (recording, lock state).
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(Duration::from_millis(250)).await;
            let s = cx.update(|cx| state(cx));
            match s {
                Some(s) => tray::set_state(s),
                None => break,
            }
        }
    })
    .detach();
}

fn state(cx: &App) -> Option<State> {
    let main = cx.try_global::<Shell>()?.main;
    let app = main.read(cx).ok()?;
    let unlocked = app.db.is_some() && !app.is_locked();
    Some(State {
        notebook: unlocked && !app.in_memory,
        recording: app.meet.is_recording(),
        // Locking closes the notebook a recording is about to be stored in: not while one runs.
        quill: crate::assist::enabled(),
        oye: crate::assist::oye(cx),
        can_lock: unlocked && app.current_is_encrypted() && !app.meet.busy() && !app.sec.busy,
    })
}

pub(crate) fn main_window(cx: &App) -> Option<WindowHandle<FolioApp>> {
    cx.try_global::<Shell>().map(|s| s.main)
}

/// Show the main window (restoring it if minimised or hidden).
pub fn show_main(cx: &mut App) {
    if let Some(s) = cx.try_global::<Shell>() {
        let (hwnd, main) = (s.hwnd, s.main.into());
        tray::window::show(hwnd, main, cx);
    }
}

/// Hide the main window to the tray (`--background` on Linux, where gpui maps every window it opens).
pub fn hide_main(cx: &mut App) {
    if let Some(s) = cx.try_global::<Shell>() {
        let (native, main) = (s.hwnd, s.main.into());
        tray::window::hide(native, main, cx);
    }
}

/// The main window became active while hidden in the tray: show it.
pub fn show_if_hidden(cx: &mut App) {
    if let Some(s) = cx.try_global::<Shell>()
        && !tray::window::is_visible(s.hwnd)
    {
        let (hwnd, main) = (s.hwnd, s.main.into());
        tray::window::show(hwnd, main, cx);
    }
}

pub(crate) fn run(c: Cmd, cx: &mut App) {
    let Some(main) = cx.try_global::<Shell>().map(|s| s.main) else { return };
    crate::diag::info(
        "tray: menu or icon action",
        &[("action", match c { Cmd::Show => "show", Cmd::Search => "search", Cmd::Quill => "ask Quill", Cmd::Oye => "wake phrase", Cmd::Toggle => "show or hide", Cmd::QuickTask => "quick task", Cmd::ToggleMeeting => "start or stop a meeting", Cmd::NewMeeting => "new meeting", Cmd::Lock => "lock", Cmd::StopRecording => "stop recording", Cmd::Quit => "quit", Cmd::QuitIfIdle => "quit if idle" }.into())],
    );
    match c {
        Cmd::Show => show_main(cx),
        Cmd::Toggle => {
            // In front of the person: put it away. Anywhere else (also behind another window): bring it.
            let front = cx.active_window().is_some_and(|w| w == main.into());
            if front { hide_main(cx) } else { show_main(cx) }
        }
        Cmd::QuickTask => {
            show_main(cx);
            main.update(cx, |app, window, cx| {
                if app.db.is_some() && !app.is_locked() {
                    app.quick_task_action(window, cx);
                }
            })
            .ok();
        }
        Cmd::ToggleMeeting => {
            let state = state(cx).unwrap_or_default();
            if state.recording {
                main.update(cx, |app, _, cx| app.meet_live_cmd(LiveCmd::Stop, cx)).ok();
            } else if state.notebook {
                run(Cmd::NewMeeting, cx);
            }
        }
        Cmd::Quill => crate::assist::toggle(cx),
        Cmd::Oye => crate::assist::toggle_oye(cx),
        Cmd::Search => {
            show_main(cx);
            main.update(cx, |app, window, cx| app.open_search(window, cx)).ok();
        }
        Cmd::NewMeeting => {
            show_main(cx);
            main.update(cx, |app, _, cx| app.meet_open_sheet(cx)).ok();
        }
        Cmd::Lock => {
            main.update(cx, |app, _, cx| app.lock_now(cx)).ok();
        }
        Cmd::StopRecording => {
            main.update(cx, |app, _, cx| app.meet_live_cmd(LiveCmd::Stop, cx)).ok();
        }
        Cmd::Quit => request_quit(cx),
        Cmd::QuitIfIdle => {
            // Not through `request_quit`: that one asks about a meeting, and nobody is looking at the window.
            let busy = main.update(cx, |app, _, cx| app.update_busy(cx).reason().is_some()).unwrap_or(false);
            crate::diag::info("shutdown: asked to quit from outside", &[("refused_busy", busy.into())]);
            crate::instance::answer_quit(!busy);
            if !busy {
                quit_now(cx);
            }
        }
    }
}

/// The main window's close button (or Alt+F4, or `WM_CLOSE`). Returns whether gpui may close it.
pub fn should_close(cx: &mut App) -> bool {
    let Some(s) = cx.try_global::<Shell>() else { return true };
    if s.quitting {
        return true;
    }
    let (hwnd, main, prefs) = (s.hwnd, s.main.into(), cx.global::<PrefsGlobal>().0.clone());
    if prefs.close_to_tray && tray::SUPPORTED {
        crate::diag::info("tray: closing the window to the tray", &[("notice_already_shown", prefs.tray_notice_shown.into())]);
        tray::window::hide(hwnd, main, cx);
        if !prefs.tray_notice_shown {
            let (title, body) = crate::wording::tray_notice();
            tray::notify(&title, &body);
            // Not from inside the window's own close handling (see CLAUDE.md, «Actualizar una ventana desde su propio clic»).
            cx.defer(|cx| {
                let Some(main) = cx.try_global::<Shell>().map(|s| s.main) else { return };
                main.update(cx, |app, window, cx| {
                    let mut s = app.settings.clone();
                    s.tray_notice_shown = true;
                    let sys = crate::prefs::system_appearance(window.appearance());
                    app.apply_settings(s, sys, cx);
                })
                .ok();
            });
        }
        return false;
    }
    crate::diag::info("tray: closing the window (the close-to-tray setting is off or there is no tray)", &[]);
    cx.defer(request_quit);
    false
}

/// The main window became hidden or shown: minimising hides it to the tray when the setting says so.
pub fn visibility_changed(vis: WindowVisibility, cx: &mut App) {
    let Some((hwnd, main)) = cx.try_global::<Shell>().map(|s| (s.hwnd, s.main.into())) else { return };
    if vis == WindowVisibility::Hidden && tray::window::is_minimized(hwnd) && cx.global::<PrefsGlobal>().0.minimize_to_tray {
        crate::diag::debug("tray: minimizing to the tray", &[]);
        tray::window::hide(hwnd, main, cx);
    }
}

/// «Salir de Folio» and closing with the tray setting off. While a meeting records or is processed,
/// ask first; «Sí» stops it, waits until it is stored, then quits.
pub fn request_quit(cx: &mut App) {
    let Some(s) = cx.try_global::<Shell>() else {
        cx.quit();
        return;
    };
    if s.asking || s.quitting {
        return;
    }
    let main = s.main;
    let (busy, recording) = main.read(cx).map(|a| (a.meet.busy(), a.meet.is_recording())).unwrap_or((false, false));
    if !busy {
        quit_now(cx);
        return;
    }
    crate::diag::info("shutdown: quit requested with a meeting in progress, asking", &[("recording", recording.into())]);
    cx.global_mut::<Shell>().asking = true;
    let text = if recording {
        folio_i18n::tr!("shell-misc-quit-recording")
    } else {
        folio_i18n::tr!("shell-misc-quit-processing")
    };
    let hwnd = cx.global::<Shell>().hwnd;
    let answer = tray::window::ask(text, hwnd, main.into(), cx);
    cx.spawn(async move |cx| {
        let yes = answer.await.unwrap_or(false);
        cx.update(|cx| cx.global_mut::<Shell>().asking = false);
        crate::diag::info("shutdown: answer to the quit-with-meeting question", &[("quit", yes.into())]);
        if !yes {
            return;
        }
        cx.update(|cx| {
            cx.global_mut::<Shell>().quitting = true;
            main.update(cx, |app, _, cx| app.meet_live_cmd(LiveCmd::Stop, cx)).ok();
        });
        // Wait for the engine to finish (transcript and audio handed to the app)...
        loop {
            cx.background_executor().timer(Duration::from_millis(300)).await;
            let busy = cx.update(|cx| main.read(cx).map(|a| a.meet.busy()).unwrap_or(false));
            if !busy {
                break;
            }
        }
        // ...and for the app to queue them into the notebook (`meet_finish` runs off the UI thread);
        // the writer is flushed on quit. ponytail: fixed grace; if it is ever too short, the engine
        // keeps its copy and the recording is offered for recovery on the next start.
        cx.background_executor().timer(Duration::from_secs(3)).await;
        cx.update(quit_now);
    })
    .detach();
}

/// Quit at once (no question, never to the tray): also when an update takes over.
pub(crate) fn quit_now(cx: &mut App) {
    crate::diag::info("shutdown: Folio is quitting", &[]);
    if cx.has_global::<Shell>() {
        cx.global_mut::<Shell>().quitting = true;
    }
    tray::remove();
    cx.quit();
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_file_url_gives_its_path() {
        assert_eq!(super::file_url_path("file:///Users/x/copia%20de%20prueba.foliobackup").unwrap(), std::path::PathBuf::from("/Users/x/copia de prueba.foliobackup"));
        assert_eq!(super::file_url_path("file://localhost/tmp/a%C3%B1o.foliobackup").unwrap(), std::path::PathBuf::from("/tmp/año.foliobackup"));
        assert!(super::file_url_path("https://folio.app").is_none());
    }
}
