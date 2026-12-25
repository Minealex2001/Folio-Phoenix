//! What Folio in a browser cannot do yet: a dialog that says so and leads to the page Folio is downloaded from.

use folio_i18n::tr;
use folio_ui::motion::Presence;
use folio_ui::overlays::{Dialog, DialogButton, DialogButtonKind};
use folio_ui::{IconName, tokens};
use gpui::prelude::*;
use gpui::{AnyElement, Context, EventEmitter, FocusHandle, Render, Subscription, Task, Window, div, px};
use web_time::Duration;

use crate::app::FolioApp;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DesktopOnly {
    Meetings,
    Calendars,
}

pub(crate) type Open = (gpui::Entity<DesktopDialog>, Subscription);

/// Folio's website, where it is downloaded (another repository), in the language of the interface.
pub(crate) fn download_url() -> &'static str {
    match folio_i18n::lang() {
        folio_i18n::Lang::Es => "https://minealexgames.com/es/folio",
        folio_i18n::Lang::En => "https://minealexgames.com/en/folio",
    }
}

/// The browser can make an app of this page now (`crates/app/web/page.js`).
pub(crate) fn can_install() -> bool {
    #[cfg(target_arch = "wasm32")]
    return !crate::web::is_away() && crate::web::installer().is_some();
    #[cfg(not(target_arch = "wasm32"))]
    false
}

/// The browser asks the user, and does it.
pub(crate) fn install() {
    #[cfg(target_arch = "wasm32")]
    if let Some(f) = crate::web::installer() {
        let _ = f.call0(&wasm_bindgen::JsValue::UNDEFINED);
    }
}

impl FolioApp {
    pub(crate) fn desktop_only(&mut self, what: DesktopOnly, cx: &mut Context<Self>) {
        let v = cx.new(|cx| DesktopDialog::new(what, cx));
        let sub = cx.subscribe(&v, |this, _, _: &Ended, cx| {
            this.desktop_only = None;
            cx.notify();
        });
        self.desktop_only = Some((v, sub));
        cx.notify();
    }

    pub(crate) fn desktop_only_overlay(&self) -> Option<AnyElement> {
        self.desktop_only.as_ref().filter(|_| !self.is_locked()).map(|(v, _)| v.clone().into_any_element())
    }
}

pub struct Ended;

pub struct DesktopDialog {
    what: DesktopOnly,
    presence: Presence,
    focus: FocusHandle,
    before: Option<FocusHandle>,
    focus_request: bool,
    leaving: Option<Task<()>>,
}

impl EventEmitter<Ended> for DesktopDialog {}

impl DesktopDialog {
    fn new(what: DesktopOnly, cx: &mut Context<Self>) -> Self {
        let mut presence = Presence::new(false);
        presence.set(true, tokens(cx).motion_base, cx);
        Self { what, presence, focus: cx.focus_handle(), before: None, focus_request: true, leaving: None }
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        if !self.presence.is_open() {
            return;
        }
        let hold = tokens(cx).motion_base;
        self.presence.set(false, hold, cx);
        self.leaving = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(hold + Duration::from_millis(40)).await;
            this.update(cx, |_, cx| cx.emit(Ended)).ok();
        }));
        cx.notify();
    }
}

impl Render for DesktopDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.presence.is_open()
            && let Some(f) = self.before.take()
        {
            window.focus(&f, cx);
        }
        if !self.presence.mounted() {
            return div().into_any_element();
        }
        if std::mem::take(&mut self.focus_request) {
            self.before = window.focused(cx);
            window.focus(&self.focus, cx);
        }
        let (title, text) = match self.what {
            DesktopOnly::Meetings => (tr!("shell-app-desktop-meetings"), tr!("shell-app-desktop-meetings-text")),
            DesktopOnly::Calendars => (tr!("shell-app-desktop-calendars"), tr!("shell-app-desktop-calendars-text")),
        };
        let d = Dialog::new(title)
            .icon(IconName::Download, false)
            .width(px(380.))
            .beside()
            .child(text)
            .action(DialogButton::new(tr!("shell-app-desktop-later")).on_click(cx.listener(|this, _, _, cx| this.close(cx))))
            .action(DialogButton::new(tr!("shell-app-desktop-download")).kind(DialogButtonKind::Primary).on_click(cx.listener(|this, _, _, cx| {
                crate::kinds::open_url(cx, download_url());
                this.close(cx);
            })))
            .layer(true)
            .leaving(!self.presence.is_open())
            .epoch(self.presence.epoch());
        let me = cx.weak_entity();
        crate::cloud::sync_dialog::modal(d, &self.focus, move |_, _, cx| {
            me.update(cx, |this, cx| this.close(cx)).ok();
        })
    }
}
