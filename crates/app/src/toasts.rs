//! Toasts of the window: a short message with an optional action ("Deshacer"), shown bottom
//! right, dismissed after a few seconds. Enter and leave animate through `Presence`
//! (collapsed to a fade under reduced motion by the design system).

use std::rc::Rc;
use std::time::Duration;

use folio_ui::motion::Presence;
use folio_ui::overlays::{Toast, ToastStack, ToastTone};
use folio_ui::tokens;
use gpui::prelude::*;
use gpui::{AnyElement, Context, SharedString};

use crate::app::FolioApp;

/// What a toast's action does.
pub type ToastFn = Rc<dyn Fn(&mut FolioApp, &mut Context<FolioApp>)>;
/// Draws something under a toast's message on every render (it can change while the toast is up).
pub type ToastExtra = Rc<dyn Fn(&FolioApp, &mut Context<FolioApp>) -> Option<AnyElement>>;

const MAX_TOASTS: usize = 3;
/// Toasts with an action stay long enough to read and click it.
const SHOW_PLAIN: Duration = Duration::from_secs(4);
const SHOW_ACTION: Duration = Duration::from_secs(9);

pub struct ToastItem {
    id: u64,
    message: SharedString,
    tone: ToastTone,
    action: Option<(SharedString, ToastFn)>,
    extra: Option<ToastExtra>,
    presence: Presence,
}

#[derive(Default)]
pub struct Toasts {
    items: Vec<ToastItem>,
    next_id: u64,
}

impl FolioApp {
    /// Show a toast. `action`: label and what clicking it does.
    #[track_caller]
    pub(crate) fn toast(
        &mut self,
        message: impl Into<SharedString>,
        tone: ToastTone,
        action: Option<(&str, ToastFn)>,
        cx: &mut Context<Self>,
    ) {
        let message = message.into();
        if matches!(tone, ToastTone::Danger) {
            // The text may name a page or a calendar: the log gets where in the code it was raised and
            // how long it was, so the entry before it (the real cause) can be found.
            let at = std::panic::Location::caller();
            crate::diag::warn("sistema: aviso de error mostrado al usuario", &[("en", crate::diag::text(format!("{}:{}", at.file(), at.line()))), ("caracteres", message.chars().count().into())]);
        }
        let show = if action.is_some() { SHOW_ACTION } else { SHOW_PLAIN };
        let action = action.map(|(l, f)| (SharedString::from(l.to_string()), f));
        self.push_toast(message, tone, action, None, show, cx);
    }

    fn push_toast(&mut self, message: SharedString, tone: ToastTone, action: Option<(SharedString, ToastFn)>, extra: Option<ToastExtra>, show: Duration, cx: &mut Context<Self>) -> u64 {
        crate::trace!("toast: {message}");
        let hold = tokens(cx).motion_base;
        self.toasts.items.retain(|t| t.presence.mounted());
        // Too many: the oldest leaves.
        let open: Vec<u64> = self.toasts.items.iter().filter(|t| t.presence.is_open()).map(|t| t.id).collect();
        for id in open.iter().take(open.len().saturating_sub(MAX_TOASTS - 1)) {
            if let Some(t) = self.toasts.items.iter_mut().find(|t| t.id == *id) {
                t.presence.set(false, hold, cx);
            }
        }
        let id = self.toasts.next_id;
        self.toasts.next_id += 1;
        // First rendered open with epoch 1 so the entrance animation plays.
        let mut presence = Presence::new(false);
        presence.set(true, hold, cx);
        self.toasts.items.push(ToastItem { id, message, tone, action, extra, presence });
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(show).await;
            this.update(cx, |this, cx| this.dismiss_toast(id, cx)).ok();
        })
        .detach();
        cx.notify();
        id
    }

    /// A toast with something drawn under its message (`extra`, asked again on every render: it can
    /// change while the toast is up), shown for `show`. Returns its id.
    pub(crate) fn toast_with(&mut self, message: impl Into<SharedString>, tone: ToastTone, extra: ToastExtra, show: Duration, cx: &mut Context<Self>) -> u64 {
        self.push_toast(message.into(), tone, None, Some(extra), show, cx)
    }

    /// Informational toast without an action.
    #[track_caller]
    pub(crate) fn toast_info(&mut self, message: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.toast(message, ToastTone::Neutral, None, cx);
    }

    /// Error toast without an action.
    #[track_caller]
    pub(crate) fn toast_error(&mut self, message: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.toast(message, ToastTone::Danger, None, cx);
    }

    pub(crate) fn dismiss_toast(&mut self, id: u64, cx: &mut Context<Self>) {
        let hold = tokens(cx).motion_base;
        if let Some(t) = self.toasts.items.iter_mut().find(|t| t.id == id) {
            t.presence.set(false, hold, cx);
        }
    }

    /// The floating stack, or `None` when no toast is mounted.
    /// The toasts; `floating`: pinned to the bottom-right corner (otherwise the caller places them, under
    /// the meeting cards: `chrome.rs`).
    pub(crate) fn render_toasts(&self, floating: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        let mounted: Vec<&ToastItem> = self.toasts.items.iter().filter(|t| t.presence.mounted()).collect();
        if mounted.is_empty() {
            return None;
        }
        let mut stack = ToastStack::new().floating(floating);
        for t in mounted {
            let id = t.id;
            let mut toast = Toast::new(t.message.clone())
                .id(SharedString::from(format!("toast-{id}")))
                .tone(t.tone)
                .leaving(!t.presence.is_open())
                .epoch(t.presence.epoch())
                .on_dismiss(cx.listener(move |this, _, _, cx| this.dismiss_toast(id, cx)));
            if let Some(extra) = t.extra.clone()
                && let Some(e) = extra(self, cx)
            {
                toast = toast.below(e);
            }
            if let Some((label, f)) = &t.action {
                let f = f.clone();
                toast = toast.action(label.clone()).on_action(cx.listener(move |this, _, _, cx| {
                    this.dismiss_toast(id, cx);
                    f(this, cx);
                }));
            }
            stack = stack.child(toast);
        }
        Some(stack.into_any_element())
    }
}
