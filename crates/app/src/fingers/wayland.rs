//! Wayland: the touches of the seats, read from GPUI's own connection (they only arrive to who made the surface) with a
//! queue apart. One thread for all the windows.

use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::Mutex;

use gpui::TouchPhase;
use wayland_backend::client::Backend;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_registry, wl_seat, wl_touch};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum};

use super::{Finger, Tell};

/// Who wants the touches of each surface. `None`: the thread has not started.
static WINDOWS: Mutex<Option<HashMap<usize, Tell>>> = Mutex::new(None);

pub fn watch(display: NonNull<c_void>, surface: NonNull<c_void>, tell: Tell) -> anyhow::Result<()> {
    let mut windows = WINDOWS.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(w) = windows.as_mut() {
        // Those of closed windows go: a new surface can be where an old one was.
        w.retain(|_, t| !t.is_closed());
        w.insert(surface.as_ptr() as usize, tell);
        return Ok(());
    }
    // SAFETY: it is GPUI's connection, which lives as long as Folio does.
    let connection = Connection::from_backend(unsafe { Backend::from_foreign_display(display.as_ptr().cast()) });
    let (globals, mut queue) = registry_queue_init::<Seats>(&connection)?;
    let handle = queue.handle();
    let mut seats = Seats::default();
    for g in globals.contents().clone_list().iter().filter(|g| g.interface == wl_seat::WlSeat::interface().name) {
        seats.add(globals.registry(), g.name, g.version, &handle);
    }
    std::thread::Builder::new().name("folio-touch".into()).spawn(move || {
        let end = loop {
            if let Err(e) = queue.blocking_dispatch(&mut seats) {
                break e;
            }
        };
        crate::diag::debug("touch: the compositor is gone", &[("err", crate::diag::err(&end))]);
    })?;
    *windows = Some(HashMap::from([(surface.as_ptr() as usize, tell)]));
    Ok(())
}

#[derive(Default)]
struct Seats {
    seats: HashMap<u32, (wl_seat::WlSeat, Option<wl_touch::WlTouch>)>,
    /// Where each finger is: the surface it started on keeps it until it leaves, and only its moves say where.
    fingers: HashMap<i32, (usize, f32, f32)>,
}

impl Seats {
    fn add(&mut self, registry: &wl_registry::WlRegistry, name: u32, version: u32, handle: &QueueHandle<Self>) {
        // (6: with the frames and the shapes of the fingers; nothing newer is used)
        let seat = registry.bind(name, version.min(6), handle, name);
        self.seats.insert(name, (seat, None));
    }

    fn tell(&self, id: i32, phase: TouchPhase) {
        let Some((surface, x, y)) = self.fingers.get(&id) else { return };
        let windows = WINDOWS.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(tell) = windows.as_ref().and_then(|w| w.get(surface)) {
            tell.unbounded_send(Finger { id: id as u64, phase, x: *x, y: *y, device: false }).ok();
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Seats {
    fn event(this: &mut Self, registry: &wl_registry::WlRegistry, e: wl_registry::Event, _: &GlobalListContents, _: &Connection, handle: &QueueHandle<Self>) {
        match e {
            wl_registry::Event::Global { name, interface, version } if interface == wl_seat::WlSeat::interface().name => this.add(registry, name, version, handle),
            wl_registry::Event::GlobalRemove { name } => {
                this.seats.remove(&name);
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_seat::WlSeat, u32> for Seats {
    fn event(this: &mut Self, seat: &wl_seat::WlSeat, e: wl_seat::Event, name: &u32, _: &Connection, handle: &QueueHandle<Self>) {
        // A screen can come and go (a tablet that is folded).
        if let wl_seat::Event::Capabilities { capabilities: WEnum::Value(has) } = e
            && let Some((_, touch)) = this.seats.get_mut(name)
        {
            match (has.contains(wl_seat::Capability::Touch), touch.is_some()) {
                (true, false) => *touch = Some(seat.get_touch(handle, ())),
                (false, true) => {
                    if let Some(t) = touch.take().filter(|t| t.version() >= 3) {
                        t.release();
                    }
                }
                _ => {}
            }
        }
    }
}

impl Dispatch<wl_touch::WlTouch, ()> for Seats {
    fn event(this: &mut Self, _: &wl_touch::WlTouch, e: wl_touch::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match e {
            wl_touch::Event::Down { surface, id, x, y, .. } => {
                this.fingers.insert(id, (surface.id().as_ptr() as usize, x as f32, y as f32));
                this.tell(id, TouchPhase::Started);
            }
            wl_touch::Event::Motion { id, x, y, .. } => {
                if let Some(f) = this.fingers.get_mut(&id) {
                    (f.1, f.2) = (x as f32, y as f32);
                }
                this.tell(id, TouchPhase::Moved);
            }
            wl_touch::Event::Up { id, .. } => {
                this.tell(id, TouchPhase::Ended);
                this.fingers.remove(&id);
            }
            wl_touch::Event::Cancel => {
                let ids: Vec<i32> = this.fingers.keys().copied().collect();
                for id in ids {
                    this.tell(id, TouchPhase::Cancelled);
                }
                this.fingers.clear();
            }
            _ => {}
        }
    }
}
