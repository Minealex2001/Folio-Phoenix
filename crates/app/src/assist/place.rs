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

/// Only X11 needs it: the others give the keyboard and take it back by themselves.
#[cfg(not(target_os = "linux"))]
pub struct Grip;

#[cfg(not(target_os = "linux"))]
impl Grip {
    pub fn take(_: isize) -> Option<Self> {
        None
    }
    pub fn cut(&self, _: (i32, i32, i32, i32), _: i32) {}
    pub fn again(&self) {}
    pub fn has_it(&self) -> bool {
        false
    }
    pub fn give_back(&self) {}
}

#[cfg(target_os = "linux")]
mod x11 {
    use x11rb::connection::Connection;
    use x11rb::protocol::randr::ConnectionExt as _;
    use x11rb::protocol::shape::{ConnectionExt as _, SK, SO};
    use x11rb::protocol::xproto::{Atom, AtomEnum, ClipOrdering, ConnectionExt as _, InputFocus, Rectangle, Window};
    use x11rb::rust_connection::RustConnection;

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
            let rows = rounded(at, radius);
            let _ = self.c.shape_rectangles(SO::SET, SK::BOUNDING, ClipOrdering::UNSORTED, self.window, 0, 0, &rows);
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
