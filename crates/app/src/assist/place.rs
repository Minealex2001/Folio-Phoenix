//! Where the pill stands on each system, and what each one needs for it to have the keyboard.
//!
//! - Windows: a tool window always on top, transparent, over the work area of the screen the pointer is on.
//! - macOS: a panel that does not bring Folio to the front, under the menu bar of that screen.
//! - X11: a window that the window manager does not see (gpui's `PopUp` is `override_redirect`), so the keyboard is taken and
//!   given back from here. Without a compositor nothing is transparent: the window is cut to the pill.
//! - Wayland: `layer_shell` where the compositor has it (KDE, wlroots); if not (GNOME), an ordinary window that it places.

use gpui::{App, Bounds, DisplayId, Pixels, WindowKind, point, px, size};

/// Wide enough for the light at both sides, high for the longest answer.
pub const W: f32 = 660.;
pub const FULL: f32 = 540.;
/// From the pill to the edge.
pub const EDGE: f32 = 12.;
/// Over the longest one, for the light and the shadow.
pub const OVER: f32 = 40.;

pub struct Spot {
    pub bounds: Bounds<Pixels>,
    pub display: Option<DisplayId>,
    pub kind: WindowKind,
    /// What is not painted is seen through.
    pub clear: bool,
}

/// `scale`: that of «Tamaño».
pub fn spot(top: bool, scale: f32, cx: &App) -> Spot {
    let (w, h) = ((W * scale).round(), ((FULL + EDGE + OVER) * scale).round());
    let (area, display) = area(cx);
    let (aw, ah) = (f32::from(area.size.width), f32::from(area.size.height));
    let (w, h) = (w.min(aw), h.min(ah));
    // At the top it is the light that goes past the edge, not the pill.
    let x = if top { aw - w } else { (aw - w) / 2. };
    let y = if top { 0. } else { ah - h };
    let bounds = Bounds::new(area.origin + point(px(x.round()), px(y.round())), size(px(w), px(h)));
    Spot { bounds, display, kind: kind(top, cx), clear: clear(cx) }
}

#[cfg(not(target_os = "linux"))]
fn kind(_: bool, _: &App) -> WindowKind {
    WindowKind::PopUp
}

#[cfg(target_os = "linux")]
fn kind(top: bool, cx: &App) -> WindowKind {
    use gpui::layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions};
    if cx.compositor_name() != "Wayland" {
        return WindowKind::PopUp;
    }
    WindowKind::LayerShell(LayerShellOptions {
        namespace: "folio-quill".into(),
        layer: Layer::Overlay,
        anchor: if top { Anchor::TOP | Anchor::RIGHT } else { Anchor::BOTTOM },
        // (with `OnDemand` some compositors only give it the keyboard once it is clicked)
        keyboard_interactivity: KeyboardInteractivity::Exclusive,
        ..Default::default()
    })
}

/// What is typed while the pill is on its way is for it.
pub fn hold(_cx: &App) {
    #[cfg(target_os = "linux")]
    if _cx.compositor_name() != "Wayland" {
        x11::hold();
    }
}

/// The usable part of the screen the pointer is on.
#[cfg(not(target_os = "linux"))]
fn area(cx: &App) -> (Bounds<Pixels>, Option<DisplayId>) {
    let at = pointer_screen();
    let all = cx.displays();
    let one = all.iter().find(|d| Some(u64::from(d.id())) == at).cloned().or_else(|| cx.primary_display());
    match one {
        Some(d) => (d.visible_bounds(), Some(d.id())),
        None => (Bounds::new(point(px(0.), px(0.)), size(px(1280.), px(720.))), None),
    }
}

#[cfg(windows)]
fn pointer_screen() -> Option<u64> {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromPoint};
    use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut p = POINT { x: 0, y: 0 };
    // SAFETY: a place of ours to write in; reads only.
    let m = unsafe { if GetCursorPos(&mut p) == 0 { return None } else { MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST) } };
    // gpui's ids of a screen are its `HMONITOR` (gpui_platform_windows, display.rs).
    (!m.is_null()).then_some(m as u64)
}

#[cfg(target_os = "macos")]
fn pointer_screen() -> Option<u64> {
    use std::ffi::c_void;
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct P {
        x: f64,
        y: f64,
    }
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGEventCreate(source: *const c_void) -> *mut c_void;
        fn CGEventGetLocation(event: *const c_void) -> P;
        fn CGGetDisplaysWithPoint(p: P, most: u32, ids: *mut u32, n: *mut u32) -> i32;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFRelease(o: *const c_void);
    }
    // SAFETY: the documented signatures; the event is ours and let go; gpui's ids are CoreGraphics' own.
    unsafe {
        let e = CGEventCreate(std::ptr::null());
        if e.is_null() {
            return None;
        }
        let p = CGEventGetLocation(e);
        CFRelease(e);
        let (mut id, mut n) = (0u32, 0u32);
        (CGGetDisplaysWithPoint(p, 1, &mut id, &mut n) == 0 && n > 0).then_some(u64::from(id))
    }
}

#[cfg(not(target_os = "linux"))]
fn clear(_: &App) -> bool {
    true
}

#[cfg(target_os = "linux")]
fn clear(cx: &App) -> bool {
    // Debug: drawn as if there were a compositor, to see the light on a screen without one.
    cx.compositor_name() == "Wayland" || crate::quill::service::debug_env("FOLIO_ASSIST_CLEAR").is_some() || x11::composited()
}

#[cfg(target_os = "linux")]
fn area(cx: &App) -> (Bounds<Pixels>, Option<DisplayId>) {
    let d = cx.primary_display().or_else(|| cx.displays().first().cloned());
    let whole = d.as_ref().map_or_else(|| Bounds::new(point(px(0.), px(0.)), size(px(1280.), px(720.))), |d| d.bounds());
    let id = d.map(|d| d.id());
    if cx.compositor_name() == "Wayland" {
        return (whole, id);
    }
    // gpui sees one screen as big as all of them.
    let Some((x, y, w, h, root)) = x11::area() else { return (whole, id) };
    let k = f32::from(whole.size.width) / root as f32;
    (Bounds::new(point(px(x as f32 * k), px(y as f32 * k)), size(px(w as f32 * k), px(h as f32 * k))), id)
}

#[cfg(target_os = "linux")]
pub use x11::Grip;

/// The window, for what gpui does not do: who has the keyboard (X11), and that nothing but the card takes the pointer.
#[cfg(not(target_os = "linux"))]
pub struct Grip {
    window: isize,
    through: std::cell::Cell<bool>,
}

#[cfg(not(target_os = "linux"))]
impl Grip {
    pub fn take(window: isize) -> Option<Self> {
        (window != 0).then(|| {
            untinted(window);
            Self { window, through: std::cell::Cell::new(false) }
        })
    }
    /// The others give the keyboard by themselves, and take it back.
    pub fn again(&self) {}
    pub fn has_it(&self) -> bool {
        false
    }
    pub fn give_back(&self) {}
    pub fn cut(&self, _: (i32, i32, i32, i32), _: i32) {}
    pub fn reach(&self, _: (i32, i32, i32, i32), _: i32) {}

    /// Out of the card the window lets the pointer through to what is under it. These systems only know of whole windows,
    /// so it follows the pointer: with each picture, whether it is over the card (in pixels of the window).
    pub fn follow(&self, (x, y, w, h): (i32, i32, i32, i32)) {
        let Some((px, py)) = pointer_in(self.window) else { return };
        let out = !((x..x + w).contains(&px) && (y..y + h).contains(&py));
        if self.through.replace(out) != out {
            let_through(self.window, out);
        }
    }
}

/// Windows: gpui makes an overlapped window, which always has a frame, and asks for a tinted background. Neither is seen in one
/// that is filled, but in this one, empty but for the card, they are a lighter rectangle with a shadow around it. This is the
/// background, before it is seen; [`bare`], the frame.
#[cfg(not(any(windows, target_os = "linux")))]
fn untinted(_: isize) {}

#[cfg(windows)]
fn untinted(window: isize) {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use windows_sys::Win32::UI::WindowsAndMessaging::{GWL_EXSTYLE, GetWindowLongPtrW, WS_EX_NOREDIRECTIONBITMAP};
    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmSetWindowAttribute(hwnd: HWND, attribute: u32, value: *const core::ffi::c_void, size: u32) -> i32;
    }
    /// `ACCENT_POLICY` and its envelope, as gpui writes them (gpui_platform_windows, window.rs): not documented by Microsoft.
    #[repr(C)]
    struct Accent {
        state: u32,
        flags: u32,
        color: u32,
        animation: u32,
    }
    #[repr(C)]
    struct Data {
        what: u32,
        value: *mut Accent,
        size: usize,
    }
    let w = window as HWND;
    // SAFETY: our own window, alive, on its own thread; every pointer is to something of this function, of the size that is told.
    unsafe {
        // (without DirectComposition the tint is what makes it see-through)
        if GetWindowLongPtrW(w, GWL_EXSTYLE) & WS_EX_NOREDIRECTIONBITMAP as isize == 0 {
            return;
        }
        let user32: Vec<u16> = "user32.dll\0".encode_utf16().collect();
        if let Some(f) = GetProcAddress(GetModuleHandleW(user32.as_ptr()), c"SetWindowCompositionAttribute".as_ptr().cast()) {
            let f: unsafe extern "system" fn(HWND, *mut Data) -> i32 = std::mem::transmute(f);
            let mut none = Accent { state: 0, flags: 0, color: 0, animation: 0 };
            f(w, &mut Data { what: 19, value: &mut none, size: size_of::<Accent>() });
        }
        // https://learn.microsoft.com/windows/win32/api/dwmapi/ne-dwmapi-dwmwindowattribute (what a Windows does not know, it refuses):
        // no frame of the system's, square corners, no edge, no material.
        for (attribute, value) in [(2u32, 1u32), (33, 1), (34, 0xFFFF_FFFE), (38, 1)] {
            DwmSetWindowAttribute(w, attribute, (&raw const value).cast(), 4);
        }
    }
}

/// A popup has no caption nor frame, and so no shadow. What is drawn stays where it was. Never from inside an update of gpui: Windows
/// calls the window back before this ends.
#[cfg(not(windows))]
pub fn bare(_: isize) {}

#[cfg(windows)]
pub fn bare(window: isize) {
    use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
    use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    let w = window as HWND;
    if w.is_null() {
        return;
    }
    // SAFETY: our own window, alive, on its own thread, and places of ours to write in.
    unsafe {
        let (mut r, mut at): (RECT, POINT) = (std::mem::zeroed(), std::mem::zeroed());
        if GetClientRect(w, &mut r) == 0 || ClientToScreen(w, &mut at) == 0 {
            return;
        }
        let style = GetWindowLongPtrW(w, GWL_STYLE);
        let frame = (WS_CAPTION | WS_THICKFRAME | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX) as isize;
        SetWindowLongPtrW(w, GWL_STYLE, (style & !frame) | WS_POPUP as isize);
        SetWindowPos(w, std::ptr::null_mut(), at.x, at.y, r.right, r.bottom, SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
    }
}

/// In pixels, from the corner of the window.
#[cfg(windows)]
fn pointer_in(window: isize) -> Option<(i32, i32)> {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
    use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut p = POINT { x: 0, y: 0 };
    // SAFETY: a place of ours to write in; the window is alive while the pill is.
    (unsafe { GetCursorPos(&mut p) != 0 && ScreenToClient(window as _, &mut p) != 0 }).then_some((p.x, p.y))
}

/// As winit's `set_cursor_hittest`: a layered and transparent window is not seen by the pointer.
/// https://learn.microsoft.com/windows/win32/winmsg/window-features#layered-windows
#[cfg(windows)]
fn let_through(window: isize, yes: bool) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GWL_EXSTYLE, GetWindowLongPtrW, SetWindowLongPtrW, WS_EX_LAYERED, WS_EX_TRANSPARENT};
    let bits = (WS_EX_LAYERED | WS_EX_TRANSPARENT) as isize;
    // SAFETY: our own window's style, on its own thread.
    unsafe {
        let now = GetWindowLongPtrW(window as _, GWL_EXSTYLE);
        SetWindowLongPtrW(window as _, GWL_EXSTYLE, if yes { now | bits } else { now & !bits });
    }
}

#[cfg(target_os = "macos")]
fn pointer_in(view: isize) -> Option<(i32, i32)> {
    use objc2::msg_send;
    use objc2::runtime::AnyObject;
    use objc2_foundation::{NSPoint, NSRect};
    let view = view as *mut AnyObject;
    // SAFETY: the view of our window, alive while the pill is; documented AppKit messages, on the main thread.
    unsafe {
        let w: *mut AnyObject = msg_send![view, window];
        if w.is_null() {
            return None;
        }
        // (from its lower left corner, in points)
        let p: NSPoint = msg_send![w, mouseLocationOutsideOfEventStream];
        let b: NSRect = msg_send![view, bounds];
        let k: f64 = msg_send![w, backingScaleFactor];
        Some(((p.x * k) as i32, ((b.size.height - p.y) * k) as i32))
    }
}

/// https://developer.apple.com/documentation/appkit/nswindow/ignoresmouseevents
#[cfg(target_os = "macos")]
fn let_through(view: isize, yes: bool) {
    use objc2::msg_send;
    use objc2::runtime::AnyObject;
    // SAFETY: as above.
    unsafe {
        let w: *mut AnyObject = msg_send![view as *mut AnyObject, window];
        if !w.is_null() {
            let _: () = msg_send![w, setIgnoresMouseEvents: yes];
        }
    }
}

#[cfg(target_os = "linux")]
mod x11 {
    use x11rb::connection::Connection;
    use x11rb::protocol::randr::ConnectionExt as _;
    use x11rb::protocol::shape::{ConnectionExt as _, SK, SO};
    use x11rb::protocol::xproto::{Atom, AtomEnum, ClipOrdering, ConnectionExt as _, GrabMode, GrabStatus, InputFocus, MapState, Rectangle, Window};
    use x11rb::rust_connection::RustConnection;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::{Duration, Instant};

    fn atom(c: &RustConnection, name: &str) -> Option<Atom> {
        Some(c.intern_atom(true, name.as_bytes()).ok()?.reply().ok()?.atom).filter(|a| *a != 0)
    }

    /// Whether somebody puts the windows together, and so there is something behind what is transparent.
    pub fn composited() -> bool {
        (|| {
            let (c, screen) = x11rb::connect(None).ok()?;
            let a = atom(&c, &format!("_NET_WM_CM_S{screen}"))?;
            Some(c.get_selection_owner(a).ok()?.reply().ok()?.owner != 0)
        })()
        .unwrap_or(false)
    }

    /// The usable part of the monitor the pointer is on, in pixels (x, y, width, height), and the width of it all.
    pub fn area() -> Option<(i32, i32, i32, i32, i32)> {
        let (c, screen) = x11rb::connect(None).ok()?;
        let s = c.setup().roots.get(screen)?;
        let (root, all_w, all_h) = (s.root, i32::from(s.width_in_pixels), i32::from(s.height_in_pixels));
        let p = c.query_pointer(root).ok()?.reply().ok()?;
        let (px, py) = (i32::from(p.root_x), i32::from(p.root_y));
        let monitors: Vec<(i32, i32, i32, i32)> = c
            .randr_get_monitors(root, true)
            .ok()
            .and_then(|r| r.reply().ok())
            .map(|r| r.monitors.iter().map(|m| (i32::from(m.x), i32::from(m.y), i32::from(m.width), i32::from(m.height))).collect())
            .unwrap_or_default();
        let on = monitors.into_iter().find(|(x, y, w, h)| (*x..x + w).contains(&px) && (*y..y + h).contains(&py)).unwrap_or((0, 0, all_w, all_h));
        let work = atom(&c, "_NET_WORKAREA").and_then(|a| {
            let r = c.get_property(false, root, a, AtomEnum::CARDINAL, 0, 4).ok()?.reply().ok()?;
            let v: Vec<i32> = r.value32()?.map(|v| v as i32).collect();
            (v.len() == 4 && v[2] > 0 && v[3] > 0).then(|| (v[0], v[1], v[2], v[3]))
        });
        let (x, y, w, h) = cross(on, work.unwrap_or(on));
        Some((x, y, w, h, all_w))
    }

    fn cross(a: (i32, i32, i32, i32), b: (i32, i32, i32, i32)) -> (i32, i32, i32, i32) {
        let (x, y) = (a.0.max(b.0), a.1.max(b.1));
        let (r, d) = ((a.0 + a.2).min(b.0 + b.2), (a.1 + a.3).min(b.1 + b.3));
        // (a work area that leaves nothing is another monitor's: panels are told for all of them at once)
        if r - x < a.2 / 2 || d - y < a.3 / 2 { a } else { (x, y, r - x, d - y) }
    }

    static PILL: AtomicU32 = AtomicU32::new(0);

    /// What is typed from the shortcut until the pill has the keyboard waits in the server and goes to the pill, not to the program
    /// that was there. For a moment at most, whatever happens: with the connection closed, the keyboard is free.
    pub fn hold() {
        PILL.store(0, Ordering::Relaxed);
        crate::threads::spawn(|| {
            let since = Instant::now();
            let mut held = false;
            let ran = (|| -> Option<()> {
                let (c, screen) = x11rb::connect(None).ok()?;
                let root = c.setup().roots.get(screen)?.root;
                while since.elapsed() < Duration::from_millis(900) {
                    // (it is of the shortcut while its keys are still down)
                    if !held {
                        let r = c.grab_keyboard(false, root, x11rb::CURRENT_TIME, GrabMode::ASYNC, GrabMode::SYNC).ok()?.reply().ok()?;
                        held = r.status == GrabStatus::SUCCESS;
                    }
                    let w = PILL.load(Ordering::Relaxed);
                    if w != 0 && c.get_window_attributes(w).ok()?.reply().ok()?.map_state == MapState::VIEWABLE {
                        c.set_input_focus(InputFocus::PARENT, w, x11rb::CURRENT_TIME).ok()?;
                        if held && c.get_input_focus().ok()?.reply().ok()?.focus == w {
                            break;
                        }
                    }
                    std::thread::sleep(Duration::from_millis(4));
                }
                c.ungrab_keyboard(x11rb::CURRENT_TIME).ok()?.check().ok()
            })();
            crate::diag::debug("assistant: keyboard", &[("held", held.into()), ("done", ran.is_some().into()), ("ms", (since.elapsed().as_millis() as u64).into())]);
        });
    }

    /// The keyboard of the desktop while the pill is open.
    pub struct Grip {
        c: RustConnection,
        window: Window,
        before: Option<Window>,
    }

    impl Grip {
        pub fn take(window: isize) -> Option<Self> {
            if window == 0 {
                return None;
            }
            let (c, _) = x11rb::connect(None).ok()?;
            let window = window as Window;
            // (an address of a Wayland surface is not one of these)
            c.get_window_attributes(window).ok()?.reply().ok()?;
            let before = c.get_input_focus().ok()?.reply().ok()?.focus;
            let me = Self { c, window, before: (before > 1 && before != window).then_some(before) };
            me.focus(window);
            PILL.store(window, Ordering::Relaxed);
            Some(me)
        }

        fn focus(&self, w: Window) {
            if self.c.set_input_focus(InputFocus::PARENT, w, x11rb::CURRENT_TIME).is_ok() {
                let _ = self.c.flush();
            }
        }

        /// The window was not on the screen yet the first time.
        pub fn again(&self) {
            if !self.has_it() {
                self.focus(self.window);
            }
        }

        pub fn has_it(&self) -> bool {
            self.c.get_input_focus().ok().and_then(|r| r.reply().ok()).is_none_or(|r| r.focus == self.window)
        }

        /// To whoever had it, unless the person has already gone elsewhere.
        pub fn give_back(&self) {
            if let Some(b) = self.before.filter(|_| self.has_it()) {
                self.focus(b);
            }
        }

        /// Only this much of the window is there: `at` in pixels, with round corners.
        pub fn cut(&self, at: (i32, i32, i32, i32), radius: i32) {
            self.shape(SK::BOUNDING, at, radius);
        }

        /// The pointer goes through the rest, to what is under it.
        pub fn reach(&self, at: (i32, i32, i32, i32), radius: i32) {
            self.shape(SK::INPUT, at, radius);
        }

        pub fn follow(&self, _: (i32, i32, i32, i32)) {}

        fn shape(&self, what: SK, at: (i32, i32, i32, i32), radius: i32) {
            let rows = rounded(at, radius);
            let _ = self.c.shape_rectangles(SO::SET, what, ClipOrdering::UNSORTED, self.window, 0, 0, &rows);
            let _ = self.c.flush();
        }
    }

    fn rounded((x, y, w, h): (i32, i32, i32, i32), r: i32) -> Vec<Rectangle> {
        let r = r.min(h / 2).min(w / 2).max(0);
        let row = |i: i32, y: i32| {
            let d = r as f32 - (i as f32 + 0.5);
            let inset = r as f32 - ((r * r) as f32 - d * d).max(0.).sqrt();
            let inset = inset.round() as i32;
            Rectangle { x: (x + inset) as i16, y: y as i16, width: (w - 2 * inset).max(1) as u16, height: 1 }
        };
        let mut out: Vec<Rectangle> = (0..r).flat_map(|i| [row(i, y + i), row(i, y + h - 1 - i)]).collect();
        out.push(Rectangle { x: x as i16, y: (y + r) as i16, width: w.max(1) as u16, height: (h - 2 * r).max(1) as u16 });
        out
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn the_monitor_without_the_taskbar() {
            assert_eq!(cross((0, 0, 1920, 1080), (0, 0, 1920, 1040)), (0, 0, 1920, 1040));
            // The second one: the work area is of both.
            assert_eq!(cross((1920, 0, 1280, 1024), (0, 0, 3200, 1040)), (1920, 0, 1280, 1024));
            assert_eq!(cross((1920, 0, 1280, 1024), (0, 0, 1920, 1040)), (1920, 0, 1280, 1024));
        }

        #[test]
        fn a_round_window() {
            let r = rounded((10, 5, 100, 40), 20);
            assert_eq!(r.len(), 41);
            assert!(r.iter().all(|r| r.x >= 10 && r.x as i32 + r.width as i32 <= 110 && r.y >= 5 && r.y as i32 + r.height as i32 <= 45));
            assert!(r[0].width < 70 && r[38].width == 100);
        }
    }
}
