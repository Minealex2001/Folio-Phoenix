//! The views that draw the hub: the panel tab, the full screen, Ajustes › Quill and the sheets. Each one
//! observes the hub, so a streamed token repaints only Quill, not the whole window.

use gpui::prelude::*;
use gpui::{Context, Entity, Window, div};

use super::service::QuillHub;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Panel,
    Full,
    Settings,
    Overlays,
    /// «Quill en la esquina».
    Corner,
}

pub struct QuillView {
    hub: Entity<QuillHub>,
    place: Place,
    _sub: gpui::Subscription,
}

impl QuillView {
    pub fn new(hub: Entity<QuillHub>, place: Place, cx: &mut Context<Self>) -> Self {
        let sub = cx.observe(&hub, |_, _, cx| cx.notify());
        Self { hub, place, _sub: sub }
    }
}

impl Render for QuillView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let place = self.place;
        let el = self.hub.update(cx, |h, cx| match place {
            Place::Panel => Some(h.render_panel_body(window, cx)),
            Place::Full => Some(h.render_full(window, cx)),
            Place::Settings => Some(h.render_settings(window, cx)),
            Place::Overlays => h.render_overlays(window, cx),
            Place::Corner => h.render_corner(window, cx),
        });
        match (place, el) {
            (Place::Overlays, Some(el)) => div().absolute().top_0().left_0().size_full().child(el),
            (Place::Overlays, None) => div().absolute().size_0(),
            (Place::Settings, Some(el)) => div().w_full().child(el),
            (Place::Corner, Some(el)) => div().absolute().top_0().left_0().size_full().child(el),
            (Place::Corner, None) => div().absolute().size_0(),
            (_, Some(el)) => div().size_full().min_h_0().flex().flex_col().child(el),
            (_, None) => div(),
        }
    }
}

/// Run blocking work on a thread of its own and await it (keyring, HTTP, the hardware probe).
pub async fn run_blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = futures::channel::oneshot::channel();
    crate::threads::Builder::new()
        .name("folio-quill-io".into())
        .spawn(move || {
            let _ = tx.send(f());
        })
        .ok();
    match rx.await {
        Ok(v) => v,
        // The thread panicked (the crash hook reports it): leave the caller waiting rather than take the UI down.
        Err(_) => futures::future::pending().await,
    }
}
