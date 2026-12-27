//! The accent colour of the system, for «Del sistema». It is asked for at most when Folio starts, when it is chosen and
//! when the window comes back: nobody changes it more often.

use std::cell::Cell;

use gpui::App;

thread_local! {
    static KNOWN: Cell<Option<u32>> = const { Cell::new(None) };
}

/// The last one it said (`0xRRGGBB`).
pub fn known() -> Option<u32> {
    KNOWN.get()
}

/// Ask again, and `then` if it is another one.
pub fn ask(cx: &mut App, then: impl FnOnce(&mut App) + 'static) {
    #[cfg(target_os = "linux")]
    cx.spawn(async move |cx| {
        let got = sys::read().await;
        cx.update(|cx| keep(got, cx, then));
    })
    .detach();
    #[cfg(not(target_os = "linux"))]
    keep(sys::read(), cx, then);
}

fn keep(got: Option<u32>, cx: &mut App, then: impl FnOnce(&mut App)) {
    if got.is_some() && KNOWN.replace(got) != got {
        then(cx);
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn rgb([r, g, b]: [f64; 3]) -> u32 {
    let b8 = |v: f64| (v.clamp(0., 1.) * 255.).round() as u32;
    (b8(r) << 16) | (b8(g) << 8) | b8(b)
}

/// The desktop's portal (GNOME 47, KDE Plasma 6, elementary…).
#[cfg(target_os = "linux")]
mod sys {
    pub async fn read() -> Option<u32> {
        let c = ashpd::desktop::settings::Settings::new().await.ok()?.accent_color().await.ok()?;
        let all = [c.red(), c.green(), c.blue()];
        // Out of range: the desktop has none.
        all.iter().all(|v| (0. ..=1.).contains(v)).then(|| super::rgb(all))
    }
}

#[cfg(windows)]
mod sys {
    pub fn read() -> Option<u32> {
        use windows::UI::ViewManagement::{UIColorType, UISettings};
        let c = UISettings::new().ok()?.GetColorValue(UIColorType::Accent).ok()?;
        Some((u32::from(c.R) << 16) | (u32::from(c.G) << 8) | u32::from(c.B))
    }
}

#[cfg(target_os = "macos")]
mod sys {
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};

    pub fn read() -> Option<u32> {
        // SAFETY: documented class methods of NSColor and NSColorSpace (macOS 10.14), on the main thread.
        unsafe {
            let color: Option<Retained<AnyObject>> = msg_send![class!(NSColor), controlAccentColor];
            let space: Option<Retained<AnyObject>> = msg_send![class!(NSColorSpace), sRGBColorSpace];
            let c: Option<Retained<AnyObject>> = msg_send![&*color?, colorUsingColorSpace: &*space?];
            let c = c?;
            let all: [f64; 3] = [msg_send![&*c, redComponent], msg_send![&*c, greenComponent], msg_send![&*c, blueComponent]];
            Some(super::rgb(all))
        }
    }
}

#[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
mod sys {
    pub fn read() -> Option<u32> {
        None
    }
}
