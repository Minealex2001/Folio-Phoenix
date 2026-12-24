//! X11: a connection of its own that asks for the touches of the window (XInput 2.2). With somebody asking for them, the
//! server makes up no mouse for the others on that window: GPUI does not see them twice.

use anyhow::bail;
use gpui::TouchPhase;
use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xinput::{self, ConnectionExt as _, XIEventMask};
use x11rb::protocol::xproto::{ChangeWindowAttributesAux, ConnectionExt as _, EventMask};

use super::{Finger, Tell};

/// Every master device (`XIAllMasterDevices`).
const ALL: u16 = 1;

pub fn watch(window: u32, tell: Tell) -> anyhow::Result<()> {
    let (x, _) = x11rb::connect(None)?;
    let v = x.xinput_xi_query_version(2, 2)?.reply()?;
    if (v.major_version, v.minor_version) < (2, 2) {
        bail!("XInput {}.{}", v.major_version, v.minor_version);
    }
    let mask = XIEventMask::TOUCH_BEGIN | XIEventMask::TOUCH_UPDATE | XIEventMask::TOUCH_END;
    x.xinput_xi_select_events(window, &[xinput::EventMask { deviceid: ALL, mask: vec![mask] }])?.check()?;
    // To know when it closes.
    x.change_window_attributes(window, &ChangeWindowAttributesAux::new().event_mask(EventMask::STRUCTURE_NOTIFY))?.check()?;
    x.flush()?;
    std::thread::Builder::new().name("folio-touch".into()).spawn(move || {
        while let Ok(e) = x.wait_for_event() {
            let (e, phase) = match e {
                Event::XinputTouchBegin(e) => (e, TouchPhase::Started),
                Event::XinputTouchUpdate(e) => (e, TouchPhase::Moved),
                Event::XinputTouchEnd(e) => (e, TouchPhase::Ended),
                Event::DestroyNotify(d) if d.window == window => return,
                _ => continue,
            };
            // 16.16 fixed point.
            let at = |v: i32| v as f32 / 65536.;
            if tell.unbounded_send(Finger { id: e.detail.into(), phase, x: at(e.event_x), y: at(e.event_y), device: true }).is_err() {
                return;
            }
        }
    })?;
    Ok(())
}
