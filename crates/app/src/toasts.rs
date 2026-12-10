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

const MAX_TOASTS: usize = 3;
/// Toasts with an action stay long enough to read and click it.
const SHOW_PLAIN: Duration = Duration::from_secs(4);
const SHOW_ACTION: Duration = Duration::from_secs(9);

pub struct ToastItem {
    id: u64,
    message: SharedString,
    tone: ToastTone,
    action: Option<(SharedString, ToastFn)>,
    presence: Presence,
}

#[derive(Default)]
pub struct Toasts {
    items: Vec<ToastItem>,
    next_id: u64,
}

impl Toasts {
    /// Messages of the toasts that are showing (not leaving), oldest first.
    pub fn messages(&self) -> Vec<String> {
        self.items.iter().filter(|t| t.presence.is_open()).map(|t| t.message.to_string()).collect()
    }
}

impl FolioApp {
    /// Show a toast. `action`: label and what clicking it does.
    pub(crate) fn toast(
        &mut self,
        message: impl Into<SharedString>,
        tone: ToastTone,
        action: Option<(&str, ToastFn)>,
        cx: &mut Context<Self>,
    ) {
        let message = message.into();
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
        let has_action = action.is_some();
        // First rendered open with epoch 1 so the entrance animation plays.
        let mut presence = Presence::new(false);
        presence.set(true, hold, cx);
        self.toasts.items.push(ToastItem {
            id,
            message,
            tone,
            action: action.map(|(l, f)| (SharedString::from(l.to_string()), f)),
            presence,
        });
        let show = if has_action { SHOW_ACTION } else { SHOW_PLAIN };
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(show).await;
            this.update(cx, |this, cx| this.dismiss_toast(id, cx)).ok();
        })
        .detach();
        cx.notify();
    }

    /// Informational toast without an action.
    pub(crate) fn toast_info(&mut self, message: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.toast(message, ToastTone::Neutral, None, cx);
    }

    /// Error toast without an action.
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
    pub(crate) fn render_toasts(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let mounted: Vec<&ToastItem> = self.toasts.items.iter().filter(|t| t.presence.mounted()).collect();
        if mounted.is_empty() {
            return None;
        }
        let mut stack = ToastStack::new().floating(true);
        for t in mounted {
            let id = t.id;
            let mut toast = Toast::new(t.message.clone())
                .id(SharedString::from(format!("toast-{id}")))
                .tone(t.tone)
                .leaving(!t.presence.is_open())
                .epoch(t.presence.epoch())
                .on_dismiss(cx.listener(move |this, _, _, cx| this.dismiss_toast(id, cx)));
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
