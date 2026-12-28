//! Folio in the notification area (system tray): the icon, its menu and the hidden window that
//! receives the icon's messages. The window is an ordinary top-level window that is never shown (a
//! message-only window would miss Explorer's `TaskbarCreated` broadcast); a second launch finds it by
//! its class name (`instance::tray_class`). Its procedure runs on the UI thread inside gpui's message
//! loop, but outside any gpui update, so it only queues a [`Cmd`]; `shell.rs` carries it out.
//!
//! Tests drive it by posting the icon's callback message (`WM_TRAY` with `NIN_SELECT`, `WM_CONTEXTMENU`)
//! and `WM_COMMAND` with the menu ids to this window, found by the PID of the test's own process.

use std::cell::{Cell, RefCell};

use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};

/// What the tray asks the app to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmd {
    Show,
    Search,
    /// Quill over any program (`assist`), from the menu or its shortcut.
    Quill,
    /// «Oye Quill», on or off.
    Oye,
    NewMeeting,
    Lock,
    StopRecording,
    /// The shortcuts for any application (`global_keys.rs`).
    Toggle,
    QuickTask,
    ToggleMeeting,
    Quit,
    /// `folio --quit-running` (the installer, or a copy that takes over): quit unless something that must
    /// not be cut is running (a meeting, a backup, an import or export). The answer goes to
    /// `instance::answer_quit`.
    QuitIfIdle,
}

/// The icon's callback message (`lParam` low word: `NIN_SELECT`, `NIN_KEYSELECT`, `WM_CONTEXTMENU`...).
#[cfg(windows)]
pub const WM_TRAY: u32 = 0x8000 + 1; // WM_APP + 1
/// A second launch asks the running Folio to show its window.
#[cfg(windows)]
pub const WM_FOLIO_SHOW: u32 = 0x8000 + 2;
/// `folio --quit-running`: asks the running Folio to quit (answer: `WM_FOLIO_QUIT_STATUS`).
#[cfg(windows)]
pub const WM_FOLIO_QUIT: u32 = 0x8000 + 3;
/// Reads the answer to `WM_FOLIO_QUIT`: 0 not yet, 1 closing, 2 refused (busy). It is a separate message
/// because the window procedure only queues the command; the app answers from its own turn.
#[cfg(windows)]
pub const WM_FOLIO_QUIT_STATUS: u32 = 0x8000 + 4;

// Menu ids (tests post them as WM_COMMAND).
pub const ID_OPEN: usize = 1001;
pub const ID_SEARCH: usize = 1002;
pub const ID_MEETING: usize = 1003;
pub const ID_STOP: usize = 1004;
pub const ID_LOCK: usize = 1005;
pub const ID_QUIT: usize = 1006;
pub const ID_QUILL: usize = 1007;
pub const ID_OYE: usize = 1008;

/// The command for a menu id.
pub fn command_for(id: usize) -> Option<Cmd> {
    Some(match id {
        ID_OPEN => Cmd::Show,
        ID_SEARCH => Cmd::Search,
        ID_MEETING => Cmd::NewMeeting,
        ID_STOP => Cmd::StopRecording,
        ID_QUILL => Cmd::Quill,
        ID_OYE => Cmd::Oye,
        ID_LOCK => Cmd::Lock,
        ID_QUIT => Cmd::Quit,
        _ => return None,
    })
}

/// What the menu and the icon show, pushed by the app as it changes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    /// A notebook is open and unlocked (search and meetings need one).
    pub notebook: bool,
    /// A meeting is recording (or paused).
    pub recording: bool,
    /// The open notebook is encrypted, unlocked, and nothing stops it from locking now.
    pub can_lock: bool,
    /// Quill can be asked over any program.
    pub quill: bool,
    /// «Oye Quill» is on. `None`: it cannot be switched from here.
    pub oye: Option<bool>,
}

/// The menu entries for a state: (id, label, enabled); `None` is a separator.
pub fn menu_items(s: State) -> Vec<Option<(usize, &'static str, bool)>> {
    let mut v = vec![Some((ID_OPEN, folio_i18n::tr_static!("shell-tray-open"), true)), Some((ID_SEARCH, folio_i18n::tr_static!("shell-tray-search"), s.notebook))];
    if s.quill {
        v.insert(1, Some((ID_QUILL, folio_i18n::tr_static!("assist-pc-menu"), true)));
        if let Some(on) = s.oye {
            v.insert(2, Some((ID_OYE, if on { folio_i18n::tr_static!("assist-pc-oye-stop") } else { folio_i18n::tr_static!("assist-pc-oye-start") }, true)));
        }
    }
    if s.recording {
        v.push(Some((ID_STOP, folio_i18n::tr_static!("shell-tray-stop-recording"), true)));
    } else {
        v.push(Some((ID_MEETING, folio_i18n::tr_static!("shell-tray-new-meeting"), s.notebook)));
    }
    if s.can_lock {
        v.push(None);
        v.push(Some((ID_LOCK, folio_i18n::tr_static!("shell-tray-lock-now"), true)));
    }
    v.push(None);
    v.push(Some((ID_QUIT, folio_i18n::tr_static!("shell-tray-quit"), true)));
    v
}

/// The tooltip for a state.
pub fn tooltip(s: State) -> String {
    let nightly = folio_update::identity().edition == folio_update::Edition::Nightly;
    let name = if nightly { "Folio Nightly" } else { "Folio" };
    if s.recording { folio_i18n::tr!("shell-tray-tooltip-recording", name = name) } else { name.to_string() }
}

/// Tests set `FOLIO_TEST_NO_FOREGROUND=1` so a test window never takes the foreground from the person
/// at the computer.
#[cfg(windows)]
pub fn no_foreground() -> bool {
    std::env::var_os("FOLIO_TEST_NO_FOREGROUND").is_some()
}

#[cfg(windows)]
thread_local! {
    static TX: RefCell<Option<UnboundedSender<Cmd>>> = const { RefCell::new(None) };
    static STATE: Cell<State> = Cell::new(State::default());
    static SHOWN_LANG: Cell<Option<folio_i18n::Lang>> = const { Cell::new(None) };
    static HWND_: Cell<isize> = const { Cell::new(0) };
    static TASKBAR_CREATED: Cell<u32> = const { Cell::new(0) };
    static ICONS: Cell<[isize; 2]> = const { Cell::new([0, 0]) };
}

#[cfg(windows)]
fn send(c: Cmd) {
    TX.with(|t| {
        if let Some(t) = t.borrow().as_ref() {
            t.unbounded_send(c).ok();
        }
    });
}

/// RGBA pixels of the icon, `n`×`n`: the app icon itself (`assets/icon/folio.svg`, through
/// `folio-icons`), so the tray, the menu bar, the Dock, the taskbar and the installers all show the same
/// image; while recording, a red dot with a dark ring in the bottom-right corner (4×4 supersampled).
pub fn icon_pixels(n: usize, recording: bool) -> Vec<[u8; 4]> {
    const INK: [u8; 3] = [0x1b, 0x1c, 0x19];
    const RED: [u8; 3] = [0xe5, 0x47, 0x3a];
    let mut out = folio_icons::rgba(n as u32).unwrap_or_else(|_| vec![[0; 4]; n * n]);
    if !recording {
        return out;
    }
    let u = n as f32 / 16.0;
    for py in 0..n {
        for px in 0..n {
            let (mut acc, mut hits) = ([0f32; 3], 0f32);
            for sy in 0..4 {
                for sx in 0..4 {
                    let x = px as f32 + (sx as f32 + 0.5) / 4.0;
                    let y = py as f32 + (sy as f32 + 0.5) / 4.0;
                    let d = ((x - 12.0 * u).powi(2) + (y - 12.0 * u).powi(2)).sqrt();
                    if d <= 3.8 * u {
                        let c = if d <= 2.8 * u { RED } else { INK };
                        for i in 0..3 {
                            acc[i] += c[i] as f32;
                        }
                        hits += 1.0;
                    }
                }
            }
            if hits > 0.0 {
                // the dot over the icon, by coverage
                let k = hits / 16.0;
                let p = &mut out[py * n + px];
                let under = p[3] as f32 / 255.0;
                let alpha = k + under * (1.0 - k);
                for i in 0..3 {
                    let dot = acc[i] / hits;
                    p[i] = ((dot * k + p[i] as f32 * under * (1.0 - k)) / alpha.max(1e-6)).round() as u8;
                }
                p[3] = (alpha * 255.0).round() as u8;
            }
        }
    }
    out
}

#[cfg(windows)]
mod win {
    use super::*;
    use crate::instance::wide;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS, DeleteObject};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Shell::{
        NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_INFO, NIIF_RESPECT_QUIET_TIME, NIM_ADD, NIM_DELETE, NIM_MODIFY,
        NIM_SETVERSION, NIN_SELECT, NOTIFYICON_VERSION_4, NOTIFYICONDATAW, Shell_NotifyIconW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    const NIN_KEYSELECT: u32 = NIN_SELECT | 1; // WM_USER + 1
    /// The user clicked the balloon of a notice (`notify`): Folio comes to the front.
    const NIN_BALLOONUSERCLICK: u32 = 0x0400 + 5; // WM_USER + 5

    fn copy(dst: &mut [u16], s: &str) {
        let w: Vec<u16> = s.encode_utf16().take(dst.len() - 1).collect();
        dst[..w.len()].copy_from_slice(&w);
        dst[w.len()] = 0;
    }

    fn data(hwnd: HWND) -> NOTIFYICONDATAW {
        // SAFETY: a plain C struct; all-zero is its documented empty value.
        let mut d: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        d.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        d.hWnd = hwnd;
        d.uID = 1;
        d
    }

    fn make_icon(recording: bool) -> isize {
        // SAFETY: plain metrics query.
        let n = unsafe { GetSystemMetrics(SM_CXSMICON) }.clamp(16, 64) as usize;
        let px = icon_pixels(n, recording);
        // SAFETY: a top-down 32-bit DIB section of n×n; `bits` points at n*n*4 bytes owned by it; the
        // mask is an all-zero monochrome bitmap (the alpha channel decides). Both are freed after
        // CreateIconIndirect copied them.
        unsafe {
            let mut bi: BITMAPINFO = std::mem::zeroed();
            bi.bmiHeader = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: n as i32,
                biHeight: -(n as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..std::mem::zeroed()
            };
            let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
            let color = CreateDIBSection(std::ptr::null_mut(), &bi, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
            if color.is_null() || bits.is_null() {
                return 0;
            }
            let dst = std::slice::from_raw_parts_mut(bits as *mut u8, n * n * 4);
            for (i, p) in px.iter().enumerate() {
                dst[i * 4..i * 4 + 4].copy_from_slice(&[p[2], p[1], p[0], p[3]]);
            }
            let mask_bits = vec![0u8; n.div_ceil(16) * 2 * n];
            let mask = CreateBitmap(n as i32, n as i32, 1, 1, mask_bits.as_ptr().cast());
            let info = ICONINFO { fIcon: 1, xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
            let icon = CreateIconIndirect(&info);
            DeleteObject(color);
            DeleteObject(mask);
            icon as isize
        }
    }

    fn icon(recording: bool) -> isize {
        ICONS.with(|c| {
            let mut v = c.get();
            let i = recording as usize;
            if v[i] == 0 {
                v[i] = make_icon(recording);
                c.set(v);
            }
            v[i]
        })
    }

    fn add_icon(hwnd: HWND) -> bool {
        let s = STATE.with(Cell::get);
        let mut d = data(hwnd);
        d.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        d.uCallbackMessage = WM_TRAY;
        d.hIcon = icon(s.recording) as _;
        copy(&mut d.szTip, &tooltip(s));
        // SAFETY: a filled NOTIFYICONDATAW for our own window.
        unsafe {
            let ok = Shell_NotifyIconW(NIM_ADD, &d) != 0;
            d.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            Shell_NotifyIconW(NIM_SETVERSION, &d);
            ok
        }
    }

    fn show_menu(hwnd: HWND, wparam: WPARAM) {
        let s = STATE.with(Cell::get);
        // SAFETY: a menu we create, track and destroy here, on the thread that owns `hwnd`.
        unsafe {
            let menu = CreatePopupMenu();
            if menu.is_null() {
                return;
            }
            for item in menu_items(s) {
                match item {
                    Some((id, label, enabled)) => {
                        let w = wide(label);
                        AppendMenuW(menu, MF_STRING | if enabled { 0 } else { MF_GRAYED }, id, w.as_ptr());
                    }
                    None => {
                        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
                    }
                }
            }
            SetMenuDefaultItem(menu, ID_OPEN as u32, 0);
            // Version 4 puts the anchor in wParam; a test's posted message has none: use the cursor.
            let mut pt = POINT { x: (wparam & 0xffff) as i16 as i32, y: ((wparam >> 16) & 0xffff) as i16 as i32 };
            if wparam == 0 {
                GetCursorPos(&mut pt);
            }
            // The menu closes when the user clicks elsewhere only if our window is in front.
            if !no_foreground() {
                SetForegroundWindow(hwnd);
            }
            TrackPopupMenu(menu, TPM_RIGHTBUTTON | TPM_BOTTOMALIGN | TPM_RIGHTALIGN, pt.x, pt.y, 0, hwnd, std::ptr::null());
            PostMessageW(hwnd, WM_NULL, 0, 0);
            DestroyMenu(menu);
        }
    }

    unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        match msg {
            WM_TRAY => {
                match (lparam & 0xffff) as u32 {
                    NIN_SELECT | NIN_KEYSELECT | WM_LBUTTONDBLCLK | NIN_BALLOONUSERCLICK => send(Cmd::Show),
                    WM_CONTEXTMENU => show_menu(hwnd, wparam),
                    _ => {}
                }
                0
            }
            WM_FOLIO_SHOW => {
                send(Cmd::Show);
                0
            }
            WM_FOLIO_QUIT => {
                crate::instance::begin_quit_request();
                send(Cmd::QuitIfIdle);
                0
            }
            WM_FOLIO_QUIT_STATUS => crate::instance::quit_answer_code() as LRESULT,
            // A second launch hands over a backup file to open (see `instance::signal_running`).
            WM_COPYDATA => {
                use windows_sys::Win32::System::DataExchange::COPYDATASTRUCT;
                // SAFETY: for WM_COPYDATA, lParam points at a COPYDATASTRUCT valid during this call.
                let cds = unsafe { (lparam as *const COPYDATASTRUCT).as_ref() };
                match cds {
                    Some(c) if c.dwData == crate::instance::COPYDATA_OPEN_BACKUP && !c.lpData.is_null() && c.cbData < 65_536 => {
                        // SAFETY: cbData bytes at lpData, copied before returning.
                        let w = unsafe { std::slice::from_raw_parts(c.lpData as *const u16, c.cbData as usize / 2) };
                        let path = std::path::PathBuf::from(String::from_utf16_lossy(w));
                        if crate::deep_link::is_link(&path.to_string_lossy()) {
                            crate::deep_link::queue(&path.to_string_lossy());
                            send(Cmd::Show);
                        } else if crate::file_assoc::backup_arg(&path.to_string_lossy()).is_some() {
                            crate::file_assoc::queue_open(path);
                            send(Cmd::Show);
                        }
                        1
                    }
                    _ => 0,
                }
            }
            WM_COMMAND => {
                if let Some(c) = command_for(wparam & 0xffff) {
                    send(c);
                }
                0
            }
            // Closes an open menu (tests use it; a menu loop also cancels on it).
            WM_CANCELMODE => {
                // SAFETY: plain call on the menu's own thread.
                unsafe { EndMenu() };
                0
            }
            m if m != 0 && m == TASKBAR_CREATED.with(Cell::get) => {
                // Explorer restarted: the icon is gone; put it back.
                add_icon(hwnd);
                0
            }
            // SAFETY: default handling of a message for our own window.
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    /// Create the hidden window and the icon. Call once, on the UI thread.
    pub fn create(class: &str) -> Option<UnboundedReceiver<Cmd>> {
        let class_w = wide(class);
        let title = wide(crate::theme::app_name());
        // SAFETY: registering a class whose name and procedure outlive the window; creating a never-shown
        // top-level window of it.
        let hwnd = unsafe {
            let inst = GetModuleHandleW(std::ptr::null());
            let wc = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: inst, lpszClassName: class_w.as_ptr(), ..std::mem::zeroed() };
            RegisterClassW(&wc);
            TASKBAR_CREATED.with(|c| c.set(RegisterWindowMessageW(wide("TaskbarCreated").as_ptr())));
            CreateWindowExW(0, class_w.as_ptr(), title.as_ptr(), WS_OVERLAPPED, 0, 0, 0, 0, std::ptr::null_mut(), std::ptr::null_mut(), inst, std::ptr::null())
        };
        if hwnd.is_null() {
            crate::diag::error("tray: could not create the tray window", &[("windows_code", unsafe { windows_sys::Win32::Foundation::GetLastError() }.into())]);
            return None;
        }
        HWND_.with(|c| c.set(hwnd as isize));
        let (tx, rx) = unbounded();
        TX.with(|t| *t.borrow_mut() = Some(tx));
        if !add_icon(hwnd) {
            // Explorer may not be up yet (autostart); `TaskbarCreated` adds it when it is.
            crate::diag::warn("tray: the icon could not be added yet (Explorer may not be ready); retrying when it signals", &[]);
        } else {
            crate::diag::info("tray: icon created", &[]);
        }
        Some(rx)
    }

    fn hwnd() -> HWND {
        HWND_.with(Cell::get) as HWND
    }

    /// New menu state; the icon and tooltip follow the recording state.
    pub fn set_state(s: State) {
        let old = STATE.with(|c| c.replace(s));
        let h = hwnd();
        // The tooltip is written in the interface language: it is set again when that changes.
        let lang = folio_i18n::lang();
        let lang_changed = SHOWN_LANG.with(|c| c.replace(Some(lang))) != Some(lang);
        if h.is_null() || (old.recording == s.recording && !lang_changed) {
            return;
        }
        let mut d = data(h);
        d.uFlags = NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        d.hIcon = icon(s.recording) as _;
        copy(&mut d.szTip, &tooltip(s));
        // SAFETY: our own icon.
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &d) };
    }

    /// A Windows notification from the icon (a balloon; on Windows 11 it shows as a toast).
    pub fn notify(title: &str, text: &str) {
        let h = hwnd();
        if h.is_null() {
            crate::diag::warn("tray: system notification not shown, there is no tray window", &[]);
            return;
        }
        let mut d = data(h);
        d.uFlags = NIF_INFO;
        d.dwInfoFlags = NIIF_INFO | NIIF_RESPECT_QUIET_TIME;
        copy(&mut d.szInfoTitle, title);
        copy(&mut d.szInfo, text);
        // SAFETY: our own icon.
        let ok = unsafe { Shell_NotifyIconW(NIM_MODIFY, &d) };
        if ok == 0 {
            crate::diag::warn("tray: Windows did not accept the notification (is the icon missing from the tray?)", &[("windows_code", unsafe { windows_sys::Win32::Foundation::GetLastError() }.into())]);
        } else {
            crate::diag::debug("tray: notification sent to Windows", &[("title_chars", title.chars().count().into()), ("text_chars", text.chars().count().into())]);
        }
    }

    /// Like [`notify`]: a click on the balloon brings Folio to the front (`NIN_BALLOONUSERCLICK`).
    pub fn notify_open(title: &str, text: &str) {
        notify(title, text);
    }

    /// Remove the icon and the window (quitting).
    pub fn remove() {
        let h = hwnd();
        if h.is_null() {
            return;
        }
        HWND_.with(|c| c.set(0));
        let d = data(h);
        // SAFETY: our own icon and window, on their thread.
        unsafe {
            Shell_NotifyIconW(NIM_DELETE, &d);
            DestroyWindow(h);
        }
    }

    /// Show a window (restoring it when minimised) and, unless testing, bring it to the front.
    pub fn show_window(hwnd: isize) {
        let h = hwnd as HWND;
        // SAFETY: plain calls on a window handle of this process.
        unsafe {
            ShowWindow(h, if IsIconic(h) != 0 { SW_RESTORE } else { SW_SHOW });
            if !no_foreground() {
                SetForegroundWindow(h);
            }
        }
    }

    /// Hide a window (asynchronously: callers may be inside the window's own message handling).
    pub fn hide_window(hwnd: isize) {
        // SAFETY: plain call on a window handle of this process.
        unsafe { ShowWindowAsync(hwnd as HWND, SW_HIDE) };
    }

    pub fn is_minimized(hwnd: isize) -> bool {
        // SAFETY: plain query.
        unsafe { IsIconic(hwnd as HWND) != 0 }
    }

    pub fn is_visible(hwnd: isize) -> bool {
        // SAFETY: plain query.
        hwnd != 0 && unsafe { IsWindowVisible(hwnd as HWND) != 0 }
    }

    /// A yes/no question in a Windows message box, on its own thread (gpui's loop keeps running).
    /// Answers `true` for «Sí».
    pub fn ask(text: String) -> futures::channel::oneshot::Receiver<bool> {
        let (tx, rx) = futures::channel::oneshot::channel();
        std::thread::spawn(move || {
            let (t, c) = (wide(&text), wide(crate::theme::app_name()));
            // SAFETY: null-terminated strings; no owner (the main window may be hidden).
            let r = unsafe { MessageBoxW(std::ptr::null_mut(), t.as_ptr(), c.as_ptr(), MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2 | MB_TOPMOST | MB_SETFOREGROUND) };
            tx.send(r == IDYES).ok();
        });
        rx
    }
}

#[cfg(windows)]
pub use win::{create, notify, notify_open, remove, set_state};

/// The main window, by system. `native` is what `shell::native_of` read from the window: the `HWND` on
/// Windows, the X11 window id on Linux under X11, the `NSView` on macOS, 0 under Wayland.
///
/// - Windows: `ShowWindow(SW_HIDE)` / `SW_RESTORE` on the handle.
/// - macOS: `-[NSWindow orderOut:]` takes the window off screen (and out of the Window menu and the
///   Dock's window list) without hiding the rest of Folio, so the floating meeting window stays;
///   gpui's `activate_window` (`makeKeyAndOrderFront:`) brings it back. A miniaturised window is first
///   brought out of the Dock (`deminiaturize:`), so «minimizar a la barra de menús» leaves no Dock tile.
/// - Linux under X11: the window is withdrawn as ICCCM §4.1.4 says (unmap it, then a synthetic
///   `UnmapNotify` to the root window), which takes it off the taskbar; mapping it again shows it.
///   gpui maps every window it opens, so this is also what keeps `--background` without a window.
/// - Linux under Wayland: xdg-shell has no request that hides a toplevel while keeping it (only
///   destroying it), so the window is minimised instead.
pub mod window {
    use gpui::{AnyWindowHandle, App};

    thread_local! {
        static HIDDEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    pub fn show(native: isize, main: AnyWindowHandle, cx: &mut App) {
        #[cfg(windows)]
        {
            let _ = (main, cx);
            super::win::show_window(native);
        }
        #[cfg(not(windows))]
        {
            HIDDEN.with(|h| h.set(false));
            #[cfg(target_os = "linux")]
            if native != 0 {
                x11::map(native as u32);
            }
            #[cfg(target_os = "macos")]
            let _ = native;
            cx.activate(true);
            main.update(cx, |_, w, _| w.activate_window()).ok();
        }
    }

    pub fn hide(native: isize, main: AnyWindowHandle, cx: &mut App) {
        #[cfg(windows)]
        {
            let _ = (main, cx);
            super::win::hide_window(native);
        }
        #[cfg(not(windows))]
        {
            HIDDEN.with(|h| h.set(true));
            #[cfg(target_os = "macos")]
            {
                let _ = cx;
                if !mac::order_out(native) {
                    main.update(cx, |_, w, _| w.minimize_window()).ok();
                }
            }
            #[cfg(not(target_os = "macos"))]
            {
                #[cfg(target_os = "linux")]
                if native != 0 && x11::withdraw(native as u32) {
                    return;
                }
                main.update(cx, |_, w, _| w.minimize_window()).ok();
            }
        }
    }

    /// Whether the window is minimised (iconic): «minimizar a la bandeja» hides it then.
    pub fn is_minimized(native: isize) -> bool {
        #[cfg(windows)]
        return super::win::is_minimized(native);
        #[cfg(target_os = "macos")]
        return mac::is_miniaturized(native);
        #[cfg(target_os = "linux")]
        return native != 0 && x11::is_iconic(native as u32);
        // Wayland (native 0) and other systems cannot tell: minimised stays minimised.
        #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
        {
            let _ = native;
            false
        }
    }

    pub fn is_visible(native: isize) -> bool {
        #[cfg(windows)]
        return super::win::is_visible(native);
        #[cfg(not(windows))]
        {
            let _ = native;
            !HIDDEN.with(|h| h.get())
        }
    }

    /// A yes/no question («Sí» is `true`): a Windows message box (the window may be hidden); elsewhere
    /// the system dialog of the main window, shown first.
    pub fn ask(text: String, native: isize, main: AnyWindowHandle, cx: &mut App) -> futures::channel::oneshot::Receiver<bool> {
        #[cfg(windows)]
        {
            let _ = (native, main, cx);
            super::win::ask(text)
        }
        #[cfg(not(windows))]
        {
            let (tx, rx) = futures::channel::oneshot::channel();
            show(native, main, cx);
            let answer = main.update(cx, |_, w, cx| w.prompt(gpui::PromptLevel::Warning, &text, None, &[folio_i18n::tr_static!("common-yes"), folio_i18n::tr_static!("common-no")], cx)).ok();
            cx.spawn(async move |_| {
                let yes = match answer {
                    Some(a) => a.await.ok() == Some(0),
                    None => false,
                };
                tx.send(yes).ok();
            })
            .detach();
            rx
        }
    }

    /// AppKit calls on the main window's `NSWindow` (from its content `NSView`). Apple's reference:
    /// NSWindow `orderOut(_:)`, `isMiniaturized`, `deminiaturize(_:)`; NSView `window`.
    #[cfg(target_os = "macos")]
    mod mac {
        use objc2::msg_send;
        use objc2::runtime::AnyObject;

        fn ns_window(view: isize) -> Option<*mut AnyObject> {
            let view = view as *mut AnyObject;
            if view.is_null() {
                return None;
            }
            // SAFETY: `view` is the live content view gpui gave through raw-window-handle, used on the
            // main thread; `-[NSView window]` returns its window (or nil).
            let w: *mut AnyObject = unsafe { msg_send![view, window] };
            (!w.is_null()).then_some(w)
        }

        pub fn order_out(view: isize) -> bool {
            let Some(w) = ns_window(view) else { return false };
            // SAFETY: a live NSWindow on the main thread; both messages take a nullable sender.
            unsafe {
                let mini: bool = msg_send![w, isMiniaturized];
                if mini {
                    let _: () = msg_send![w, deminiaturize: std::ptr::null_mut::<AnyObject>()];
                }
                let _: () = msg_send![w, orderOut: std::ptr::null_mut::<AnyObject>()];
            }
            true
        }

        pub fn is_miniaturized(view: isize) -> bool {
            // SAFETY: as above.
            ns_window(view).is_some_and(|w| unsafe { msg_send![w, isMiniaturized] })
        }
    }

    /// A connection of Folio's own to the X server (window ids are server-wide, so gpui's window can be
    /// withdrawn and mapped from it). Opened on first use, on the UI thread.
    #[cfg(target_os = "linux")]
    mod x11 {
        use x11rb::connection::Connection;
        use x11rb::protocol::xproto::{Atom, ConnectionExt as _, EventMask, UNMAP_NOTIFY_EVENT, UnmapNotifyEvent, Window};
        use x11rb::rust_connection::RustConnection;

        struct X {
            conn: RustConnection,
            root: Window,
            wm_state: Atom,
        }

        thread_local! {
            static X11: std::cell::OnceCell<Option<X>> = const { std::cell::OnceCell::new() };
        }

        fn with<R>(f: impl FnOnce(&X) -> Option<R>) -> Option<R> {
            X11.with(|c| {
                c.get_or_init(|| {
                    let (conn, screen) = x11rb::connect(None).map_err(|e| crate::diag::warn("tray: could not connect to X11 (hide to the tray)", &[("error", crate::diag::err(&e))])).ok()?;
                    let root = conn.setup().roots.get(screen)?.root;
                    let wm_state = conn.intern_atom(false, b"WM_STATE").ok()?.reply().ok()?.atom;
                    Some(X { conn, root, wm_state })
                })
                .as_ref()
                .and_then(f)
            })
        }

        /// ICCCM §4.1.4 «Changing Window State»: Normal → Withdrawn is an unmap followed by a synthetic
        /// `UnmapNotify` on the root with SubstructureRedirect|SubstructureNotify.
        pub fn withdraw(win: u32) -> bool {
            with(|x| {
                x.conn.unmap_window(win).ok()?;
                let ev = UnmapNotifyEvent { response_type: UNMAP_NOTIFY_EVENT, sequence: 0, event: x.root, window: win, from_configure: false };
                x.conn.send_event(false, x.root, EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY, ev).ok()?;
                x.conn.flush().ok()
            })
            .is_some()
        }

        /// Withdrawn → Normal: map it again (ICCCM §4.1.4).
        pub fn map(win: u32) {
            with(|x| {
                x.conn.map_window(win).ok()?;
                x.conn.flush().ok()
            });
        }

        /// `WM_STATE` (set by the window manager, ICCCM §4.1.3.1) says IconicState (3).
        pub fn is_iconic(win: u32) -> bool {
            with(|x| {
                let r = x.conn.get_property(false, win, x.wm_state, x.wm_state, 0, 2).ok()?.reply().ok()?;
                let state = r.value32()?.next()?;
                Some(state == 3)
            })
            .unwrap_or(false)
        }
    }
}

/// Whether this system has a tray icon (Windows' notification area; on macOS a menu-bar item, on Linux a
/// StatusNotifierItem), so «close to tray» leaves a way back to the window.
pub const SUPPORTED: bool = cfg!(not(target_arch = "wasm32"));

/// macOS and Linux: `tray-icon` (menu-bar status item on macOS; StatusNotifierItem over D-Bus on Linux,
/// its `ksni` backend, so no GTK). Same menu, icon and tooltip as on Windows. Its event handlers may run
/// on any thread, so commands go through a `Mutex`ed sender. Showing and hiding the main window is done
/// by `shell.rs` with gpui (there is no window handle to pass here: `hwnd` is 0).
#[cfg(target_arch = "wasm32")]
mod browser {
    //! A page has no tray. Notices stay inside Folio (`tray::notify` is only for when nobody looks at it).
    use super::*;

    pub fn post(_: Cmd) {}
    pub fn create(_: &str) -> Option<UnboundedReceiver<Cmd>> {
        None
    }
    pub fn set_state(_: State) {}
    pub fn notify(_: &str, _: &str) {}
    pub fn notify_open(_: &str, _: &str) {}
    pub fn remove() {}
}
#[cfg(target_arch = "wasm32")]
pub use browser::{create, notify, notify_open, post, remove, set_state};

#[cfg(unix)]
mod other {
    use super::*;
    use std::sync::Mutex;
    use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
    use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

    static TX: Mutex<Option<UnboundedSender<Cmd>>> = Mutex::new(None);

    thread_local! {
        static ICON: RefCell<Option<TrayIcon>> = const { RefCell::new(None) };
        static SHOWN: Cell<Option<(State, folio_i18n::Lang)>> = const { Cell::new(None) };
    }

    /// Queue a command from any thread (the tray's handlers, `instance.rs`'s listener).
    pub fn post(c: Cmd) {
        if let Some(t) = TX.lock().unwrap().as_ref() {
            t.unbounded_send(c).ok();
        }
    }

    fn icon(recording: bool) -> Option<Icon> {
        const N: usize = 32;
        Icon::from_rgba(icon_pixels(N, recording).concat(), N as u32, N as u32).ok()
    }

    fn menu(s: State) -> Menu {
        let m = Menu::new();
        for item in menu_items(s) {
            let _ = match item {
                Some((id, label, enabled)) => m.append(&MenuItem::with_id(id.to_string(), label, enabled, None)),
                None => m.append(&PredefinedMenuItem::separator()),
            };
        }
        m
    }

    pub fn create(_: &str) -> Option<UnboundedReceiver<Cmd>> {
        let (tx, rx) = unbounded();
        *TX.lock().unwrap() = Some(tx);
        MenuEvent::set_event_handler(Some(std::sync::Arc::new(|e: MenuEvent| {
            if let Some(c) = e.id.0.parse().ok().and_then(command_for) {
                post(c);
            }
        })));
        TrayIconEvent::set_event_handler(Some(|e: TrayIconEvent| {
            if matches!(e, TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. }) {
                post(Cmd::Show);
            }
        }));
        let s = State::default();
        let built = icon(false).ok_or_else(|| "icon".to_string()).and_then(|i| {
            TrayIconBuilder::new().with_menu(Box::new(menu(s))).with_tooltip(tooltip(s)).with_icon(i).build().map_err(|e| e.to_string())
        });
        match built {
            Ok(t) => {
                ICON.with(|c| *c.borrow_mut() = Some(t));
                SHOWN.with(|c| c.set(Some((s, folio_i18n::lang()))));
                crate::diag::info("tray: icon created", &[]);
            }
            Err(e) => crate::diag::error("tray: could not create the tray icon", &[("error", crate::diag::text(&e))]),
        }
        Some(rx)
    }

    pub fn set_state(s: State) {
        // Rebuilt when the state or the interface language changes (the menu is built once, in words).
        let lang = folio_i18n::lang();
        if SHOWN.with(|c| c.get()) == Some((s, lang)) {
            return;
        }
        ICON.with(|c| {
            if let Some(t) = c.borrow().as_ref() {
                let _ = t.set_menu(Some(Box::new(menu(s))));
                let _ = t.set_icon(icon(s.recording));
                let _ = t.set_tooltip(Some(tooltip(s)));
                SHOWN.with(|c| c.set(Some((s, lang))));
            }
        });
    }

    /// macOS: tells notify-rust which app sends the notices. Left to itself it looks the id up with
    /// an AppleScript (`id of application "use_default"`), and macOS answers that with a
    /// «Where is use_default?» app chooser before every first notice.
    fn mac_sender() {
        #[cfg(target_os = "macos")]
        {
            static ONCE: std::sync::Once = std::sync::Once::new();
            ONCE.call_once(|| {
                let in_bundle = std::env::current_exe()
                    .map(|p| p.to_string_lossy().contains(".app/Contents/MacOS/"))
                    .unwrap_or(false);
                // Outside Folio.app (cargo run) the id is not registered: send as Finder, as the
                // library did after the chooser.
                let id = if in_bundle { folio_update::identity().bundle_id } else { "com.apple.Finder" };
                let _ = notify_rust::set_application(id);
            });
        }
    }

    /// A desktop notification (Notification Center on macOS, the freedesktop service on Linux), sent
    /// from its own thread: it can block for a moment.
    pub fn notify(title: &str, body: &str) {
        let (t, b) = (title.to_string(), body.to_string());
        std::thread::spawn(move || {
            mac_sender();
            if let Err(e) = notify_rust::Notification::new().summary(&t).body(&b).appname(crate::theme::app_name()).show() {
                crate::diag::warn("tray: the system did not show the notification", &[("error", crate::diag::err(&e))]);
            }
        });
    }

    /// Like [`notify`], and a click on the notice brings Folio to the front (with what it announced).
    /// Linux: the notice's default action, waited for on its thread (it ends when the notice closes).
    /// macOS: Notification Center already brings the app forward when its notice is clicked, and
    /// waiting for the click would need the main run loop from another thread: it is only shown.
    pub fn notify_open(title: &str, body: &str) {
        let (t, b) = (title.to_string(), body.to_string());
        std::thread::spawn(move || {
            mac_sender();
            let mut n = notify_rust::Notification::new();
            n.summary(&t).body(&b).appname(crate::theme::app_name());
            #[cfg(not(target_os = "macos"))]
            n.action("default", &folio_i18n::tr!("shell-tray-open"));
            match n.show() {
                #[cfg(not(target_os = "macos"))]
                Ok(h) => h.wait_for_action(|a| {
                    if a == "default" {
                        post(Cmd::Show);
                    }
                }),
                #[cfg(target_os = "macos")]
                Ok(_) => {}
                Err(e) => crate::diag::warn("tray: the system did not show the notification", &[("error", crate::diag::err(&e))]),
            }
        });
    }

    pub fn remove() {
        ICON.with(|c| c.borrow_mut().take());
    }
}
#[cfg(unix)]
pub use other::{create, notify, notify_open, post, remove, set_state};

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(s: State) -> Vec<&'static str> {
        menu_items(s).into_iter().map(|i| i.map(|(_, l, _)| l).unwrap_or("-")).collect()
    }

    #[test]
    fn the_menu_offers_what_can_be_done_now() {
        let idle = State { notebook: true, recording: false, can_lock: false, quill: false, oye: None };
        assert_eq!(labels(idle), ["Abrir Folio", "Buscar…", "Nueva reunión", "-", "Salir de Folio"]);
        let rec = State { recording: true, ..idle };
        assert_eq!(labels(rec), ["Abrir Folio", "Buscar…", "Detener la grabación", "-", "Salir de Folio"]);
        let enc = State { can_lock: true, ..idle };
        assert_eq!(labels(enc), ["Abrir Folio", "Buscar…", "Nueva reunión", "-", "Bloquear ahora", "-", "Salir de Folio"]);
        let quill = State { quill: true, ..State::default() };
        assert_eq!(labels(quill)[1], "Preguntar a Quill");
        assert!(menu_items(quill)[1].is_some_and(|i| i.2), "also with no notebook");
        assert_eq!(labels(State { oye: Some(true), ..quill })[2], "No escuchar «Oye Quill»");
        assert_eq!(labels(State { oye: Some(false), ..quill })[2], "Escuchar «Oye Quill»");
        // without a notebook (locked, first run) search and meetings are greyed, not hidden
        let none = State::default();
        let items = menu_items(none);
        assert!(items.iter().flatten().filter(|i| i.0 == ID_SEARCH || i.0 == ID_MEETING).all(|i| !i.2));
        assert_eq!(tooltip(rec), "Folio · Grabando una reunión");
        assert_eq!(tooltip(idle), "Folio");
        assert!(tooltip(rec).starts_with(crate::theme::app_name()) && tooltip(idle).starts_with(crate::theme::app_name()));
    }

    #[test]
    fn every_menu_id_maps_to_its_command() {
        for (id, c) in [(ID_OPEN, Cmd::Show), (ID_QUILL, Cmd::Quill), (ID_OYE, Cmd::Oye), (ID_SEARCH, Cmd::Search), (ID_MEETING, Cmd::NewMeeting), (ID_STOP, Cmd::StopRecording), (ID_LOCK, Cmd::Lock), (ID_QUIT, Cmd::Quit)] {
            assert_eq!(command_for(id), Some(c));
        }
        assert_eq!(command_for(0), None);
    }

    #[test]
    fn the_icon_is_the_app_icon_and_marks_recording() {
        let n = 32;
        let a = icon_pixels(n, false);
        let r = icon_pixels(n, true);
        assert_eq!(a, folio_icons::rgba(n as u32).unwrap(), "the tray shows the app icon");
        assert_eq!(a[0][3], 0, "the corner is transparent");
        assert_eq!(a[n / 2 * n + 4][3], 255);
        let c = (n * 12 / 16) * n + n * 12 / 16;
        assert!(r[c][0] > 200 && r[c][1] < 100 && r[c][3] == 255, "the recording dot is red");
        assert_ne!(a[c], r[c]);
        // away from the dot, nothing changes
        assert_eq!(a[n / 2 * n + 4], r[n / 2 * n + 4]);
    }
}
