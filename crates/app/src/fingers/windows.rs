//! Windows: the pointer messages of the window, read before GPUI's own procedure. Those of a finger stop here, so the
//! system makes up no mouse for them; those of a pen go on, and it arrives as the mouse it always was.

use anyhow::{Context as _, bail};
use gpui::TouchPhase;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
use windows_sys::Win32::UI::Input::Pointer::GetPointerType;
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{PT_PEN, PT_TOUCH, WM_NCDESTROY, WM_POINTERCAPTURECHANGED, WM_POINTERDOWN, WM_POINTERUP, WM_POINTERUPDATE};

use super::{Finger, Tell};

/// Any number: it tells this procedure from others of the same window.
const ID: usize = 0xF0110;
/// Flags in the high word of `wparam`.
const IN_CONTACT: usize = 0x0004;
const CANCELED: usize = 0x8000;

pub fn watch(hwnd: isize, tell: Tell) -> anyhow::Result<()> {
    if hwnd == 0 {
        bail!("no window handle");
    }
    let data = Box::into_raw(Box::new(tell));
    // SAFETY: the window is alive and of this thread; `data` is given back in WM_NCDESTROY, its last message.
    if unsafe { SetWindowSubclass(hwnd as HWND, Some(proc), ID, data as usize) } == 0 {
        drop(unsafe { Box::from_raw(data) });
        bail!("SetWindowSubclass failed");
    }
    Ok(())
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM, _: usize, data: usize) -> LRESULT {
    let next = || unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };
    match msg {
        WM_POINTERDOWN | WM_POINTERUPDATE | WM_POINTERUP | WM_POINTERCAPTURECHANGED => {
            let id = (wparam & 0xFFFF) as u32;
            let mut kind = 0;
            if unsafe { GetPointerType(id, &mut kind) } == 0 {
                return next();
            }
            if kind == PT_PEN {
                folio_ui::touch::saw_pen();
            }
            if kind != PT_TOUCH {
                return next();
            }
            let flags = (wparam >> 16) & 0xFFFF;
            let phase = match msg {
                WM_POINTERDOWN => TouchPhase::Started,
                WM_POINTERUPDATE if flags & IN_CONTACT == 0 => return 0,
                WM_POINTERUPDATE => TouchPhase::Moved,
                WM_POINTERUP if flags & CANCELED == 0 => TouchPhase::Ended,
                _ => TouchPhase::Cancelled,
            };
            // The low and high words are signed: a screen to the left of the first one has negative places.
            let mut p = POINT { x: (lparam & 0xFFFF) as u16 as i16 as i32, y: ((lparam >> 16) & 0xFFFF) as u16 as i16 as i32 };
            unsafe { ScreenToClient(hwnd, &mut p) };
            // SAFETY: `watch` made it and only WM_NCDESTROY takes it away.
            let tell = unsafe { &*(data as *const Tell) };
            tell.unbounded_send(Finger { id: id.into(), phase, x: p.x as f32, y: p.y as f32, device: true }).ok();
            0
        }
        WM_NCDESTROY => {
            unsafe { RemoveWindowSubclass(hwnd, Some(proc), ID) };
            drop(unsafe { Box::from_raw(data as *mut Tell) });
            next()
        }
        _ => next(),
    }
}

/// The touch keyboard. Windows does not show it by itself for a text it did not draw.
pub fn keyboard(hwnd: isize) {
    if let Err(e) = show(hwnd) {
        crate::diag::debug("touch: the keyboard did not show", &[("err", crate::diag::err(&e))]);
    }
}

fn show(hwnd: isize) -> anyhow::Result<()> {
    use windows::UI::ViewManagement::InputPane;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::WinRT::IInputPaneInterop;
    let pane: InputPane = unsafe { windows::core::factory::<InputPane, IInputPaneInterop>()?.GetForWindow(HWND(hwnd as _)) }.context("input pane")?;
    pane.TryShow()?;
    Ok(())
}
