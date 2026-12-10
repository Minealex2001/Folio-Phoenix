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
    NewMeeting,
    Lock,
    StopRecording,
    Quit,
}

/// The icon's callback message (`lParam` low word: `NIN_SELECT`, `NIN_KEYSELECT`, `WM_CONTEXTMENU`...).
pub const WM_TRAY: u32 = 0x8000 + 1; // WM_APP + 1
/// A second launch asks the running Folio to show its window.
pub const WM_FOLIO_SHOW: u32 = 0x8000 + 2;

// Menu ids (tests post them as WM_COMMAND).
pub const ID_OPEN: usize = 1001;
pub const ID_SEARCH: usize = 1002;
pub const ID_MEETING: usize = 1003;
pub const ID_STOP: usize = 1004;
pub const ID_LOCK: usize = 1005;
pub const ID_QUIT: usize = 1006;

/// The command for a menu id.
pub fn command_for(id: usize) -> Option<Cmd> {
    Some(match id {
        ID_OPEN => Cmd::Show,
        ID_SEARCH => Cmd::Search,
        ID_MEETING => Cmd::NewMeeting,
        ID_STOP => Cmd::StopRecording,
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
}

/// The menu entries for a state: (id, label, enabled); `None` is a separator.
pub fn menu_items(s: State) -> Vec<Option<(usize, &'static str, bool)>> {
    let mut v = vec![Some((ID_OPEN, "Abrir Folio", true)), Some((ID_SEARCH, "Buscar…", s.notebook))];
    if s.recording {
        v.push(Some((ID_STOP, "Detener la grabación", true)));
    } else {
        v.push(Some((ID_MEETING, "Nueva reunión", s.notebook)));
    }
    if s.can_lock {
        v.push(None);
        v.push(Some((ID_LOCK, "Bloquear ahora", true)));
    }
    v.push(None);
    v.push(Some((ID_QUIT, "Salir de Folio", true)));
    v
}

/// The tooltip for a state.
pub fn tooltip(s: State) -> &'static str {
    if s.recording { "Folio · Grabando una reunión" } else { "Folio" }
}

/// Tests set `FOLIO_TEST_NO_FOREGROUND=1` so a test window never takes the foreground from the person
/// at the computer.
pub fn no_foreground() -> bool {
    std::env::var_os("FOLIO_TEST_NO_FOREGROUND").is_some()
}

thread_local! {
    static TX: RefCell<Option<UnboundedSender<Cmd>>> = const { RefCell::new(None) };
    static STATE: Cell<State> = Cell::new(State::default());
    static HWND_: Cell<isize> = const { Cell::new(0) };
    static TASKBAR_CREATED: Cell<u32> = const { Cell::new(0) };
    static ICONS: Cell<[isize; 2]> = const { Cell::new([0, 0]) };
}

fn send(c: Cmd) {
    TX.with(|t| {
        if let Some(t) = t.borrow().as_ref() {
            t.unbounded_send(c).ok();
        }
    });
}

/// RGBA pixels of the icon, `n`×`n`: a rounded square in the moss accent with a dark «F»; while
/// recording, a red dot in the corner. Drawn here (4×4 supersampled) so no image file is needed.
pub fn icon_pixels(n: usize, recording: bool) -> Vec<[u8; 4]> {
    const GREEN: [u8; 3] = [0xa9, 0xc0, 0x6a];
    const INK: [u8; 3] = [0x1b, 0x1d, 0x17];
    const RED: [u8; 3] = [0xe5, 0x47, 0x3a];
    let u = n as f32 / 16.0;
    let rect = |x: f32, y: f32, x0: f32, y0: f32, x1: f32, y1: f32| x >= x0 * u && x < x1 * u && y >= y0 * u && y < y1 * u;
    let mut out = vec![[0u8; 4]; n * n];
    for py in 0..n {
        for px in 0..n {
            let mut acc = [0f32; 4];
            for sy in 0..4 {
                for sx in 0..4 {
                    let x = px as f32 + (sx as f32 + 0.5) / 4.0;
                    let y = py as f32 + (sy as f32 + 0.5) / 4.0;
                    // rounded square, 1 unit margin, radius 3.5 units
                    let (lo, hi, r) = (0.5 * u, 15.5 * u, 3.5 * u);
                    let cx = x.clamp(lo + r, hi - r);
                    let cy = y.clamp(lo + r, hi - r);
                    let inside = x >= lo && x < hi && y >= lo && y < hi && (x - cx).powi(2) + (y - cy).powi(2) <= r * r;
                    let mut c: Option<[u8; 3]> = inside.then_some(GREEN);
                    let f = rect(x, y, 4.5, 3.5, 7.0, 12.5) || rect(x, y, 4.5, 3.5, 11.5, 5.8) || rect(x, y, 4.5, 7.2, 10.2, 9.3);
                    if inside && f {
                        c = Some(INK);
                    }
                    if recording {
                        let d = ((x - 12.2 * u).powi(2) + (y - 12.2 * u).powi(2)).sqrt();
                        if d <= 3.6 * u {
                            c = Some(if d <= 2.6 * u { RED } else { INK });
                        }
                    }
                    if let Some(c) = c {
                        acc[0] += c[0] as f32;
                        acc[1] += c[1] as f32;
                        acc[2] += c[2] as f32;
                        acc[3] += 1.0;
                    }
                }
            }
            if acc[3] > 0.0 {
                let k = acc[3];
                out[py * n + px] = [(acc[0] / k) as u8, (acc[1] / k) as u8, (acc[2] / k) as u8, (k / 16.0 * 255.0).round() as u8];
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
        copy(&mut d.szTip, tooltip(s));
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
                    NIN_SELECT | NIN_KEYSELECT | WM_LBUTTONDBLCLK => send(Cmd::Show),
                    WM_CONTEXTMENU => show_menu(hwnd, wparam),
                    _ => {}
                }
                0
            }
            WM_FOLIO_SHOW => {
                send(Cmd::Show);
                0
            }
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
                        if crate::file_assoc::backup_arg(&path.to_string_lossy()).is_some() {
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
        let title = wide("Folio");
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
            eprintln!("[folio] could not create the tray window");
            return None;
        }
        HWND_.with(|c| c.set(hwnd as isize));
        let (tx, rx) = unbounded();
        TX.with(|t| *t.borrow_mut() = Some(tx));
        if !add_icon(hwnd) {
            // Explorer may not be up yet (autostart); `TaskbarCreated` adds it when it is.
            eprintln!("[folio] the tray icon could not be added yet");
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
        if h.is_null() || old.recording == s.recording {
            return;
        }
        let mut d = data(h);
        d.uFlags = NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        d.hIcon = icon(s.recording) as _;
        copy(&mut d.szTip, tooltip(s));
        // SAFETY: our own icon.
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &d) };
    }

    /// A Windows notification from the icon (a balloon; on Windows 11 it shows as a toast).
    pub fn notify(title: &str, text: &str) {
        let h = hwnd();
        if h.is_null() {
            return;
        }
        let mut d = data(h);
        d.uFlags = NIF_INFO;
        d.dwInfoFlags = NIIF_INFO | NIIF_RESPECT_QUIET_TIME;
        copy(&mut d.szInfoTitle, title);
        copy(&mut d.szInfo, text);
        // SAFETY: our own icon.
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &d) };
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
            let (t, c) = (wide(&text), wide("Folio"));
            // SAFETY: null-terminated strings; no owner (the main window may be hidden).
            let r = unsafe { MessageBoxW(std::ptr::null_mut(), t.as_ptr(), c.as_ptr(), MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2 | MB_TOPMOST | MB_SETFOREGROUND) };
            tx.send(r == IDYES).ok();
        });
        rx
    }
}

#[cfg(windows)]
pub use win::{ask, create, hide_window, is_minimized, is_visible, notify, remove, set_state, show_window};

#[cfg(not(windows))]
mod other {
    use super::*;
    pub fn create(_: &str) -> Option<UnboundedReceiver<Cmd>> {
        None
    }
    pub fn set_state(_: State) {}
    pub fn notify(_: &str, _: &str) {}
    pub fn remove() {}
    pub fn show_window(_: isize) {}
    pub fn hide_window(_: isize) {}
    pub fn is_minimized(_: isize) -> bool {
        false
    }
    pub fn is_visible(_: isize) -> bool {
        true
    }
    pub fn ask(_: String) -> futures::channel::oneshot::Receiver<bool> {
        let (tx, rx) = futures::channel::oneshot::channel();
        tx.send(true).ok();
        rx
    }
}
#[cfg(not(windows))]
pub use other::*;

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(s: State) -> Vec<&'static str> {
        menu_items(s).into_iter().map(|i| i.map(|(_, l, _)| l).unwrap_or("-")).collect()
    }

    #[test]
    fn the_menu_offers_what_can_be_done_now() {
        let idle = State { notebook: true, recording: false, can_lock: false };
        assert_eq!(labels(idle), ["Abrir Folio", "Buscar…", "Nueva reunión", "-", "Salir de Folio"]);
        let rec = State { recording: true, ..idle };
        assert_eq!(labels(rec), ["Abrir Folio", "Buscar…", "Detener la grabación", "-", "Salir de Folio"]);
        let enc = State { can_lock: true, ..idle };
        assert_eq!(labels(enc), ["Abrir Folio", "Buscar…", "Nueva reunión", "-", "Bloquear ahora", "-", "Salir de Folio"]);
        // without a notebook (locked, first run) search and meetings are greyed, not hidden
        let none = State::default();
        let items = menu_items(none);
        assert!(items.iter().flatten().filter(|i| i.0 == ID_SEARCH || i.0 == ID_MEETING).all(|i| !i.2));
        assert_eq!(tooltip(rec), "Folio · Grabando una reunión");
        assert_eq!(tooltip(idle), "Folio");
    }

    #[test]
    fn every_menu_id_maps_to_its_command() {
        for (id, c) in [(ID_OPEN, Cmd::Show), (ID_SEARCH, Cmd::Search), (ID_MEETING, Cmd::NewMeeting), (ID_STOP, Cmd::StopRecording), (ID_LOCK, Cmd::Lock), (ID_QUIT, Cmd::Quit)] {
            assert_eq!(command_for(id), Some(c));
        }
        assert_eq!(command_for(0), None);
    }

    #[test]
    fn the_icon_is_opaque_inside_clear_outside_and_marks_recording() {
        let n = 32;
        let a = icon_pixels(n, false);
        let r = icon_pixels(n, true);
        assert_eq!(a[0][3], 0, "the corner is transparent");
        assert_eq!(a[n / 2 * n + n - 4][3], 255);
        let c = (n * 12 / 16) * n + n * 12 / 16;
        assert!(r[c][0] > 200 && r[c][1] < 100, "the recording dot is red");
        assert_ne!(a[c], r[c]);
    }
}
