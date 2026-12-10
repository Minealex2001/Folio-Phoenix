//! The one place where hover, pressed, focus-ring and disabled handling lives.
//! Every clickable component in the crate goes through [`interactive`].

use std::rc::Rc;

use gpui::{
    App, BoxShadow, ClickEvent, Div, Hsla, InteractiveElement, Stateful, StatefulInteractiveElement, Styled, Window,
    point, px,
};

use crate::Tokens;

/// A shared click callback.
pub(crate) type Handler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

/// Wrap a closure as a [`Handler`].
pub(crate) fn handler(f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Handler {
    Rc::new(f)
}

/// Keyboard focus ring (drawn outside the element, with `focus_visible`).
pub(crate) fn focus_ring(t: &Tokens) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: t.focus_ring,
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: t.focus_ring_width,
        inset: false,
    }]
}

/// Colours an interactive element takes while hovered or pressed.
/// `None` leaves that property unchanged.
#[derive(Clone, Copy, Default)]
pub(crate) struct Feel {
    pub hover_bg: Option<Hsla>,
    pub hover_fg: Option<Hsla>,
    pub hover_border: Option<Hsla>,
    pub active_bg: Option<Hsla>,
}

impl Feel {
    /// Neutral row on content or chrome: `surface_hover` when hovered, `chip` when pressed.
    pub fn neutral(t: &Tokens) -> Self {
        Self { hover_bg: Some(t.surface_hover), active_bg: Some(t.chip), ..Self::default() }
    }
    /// Hover and pressed backgrounds only.
    pub fn bg(hover: Hsla, active: Hsla) -> Self {
        Self { hover_bg: Some(hover), active_bg: Some(active), ..Self::default() }
    }
    /// No visual change (focus ring and cursor only).
    pub fn none() -> Self {
        Self::default()
    }
}

/// Everything that makes a stateful `div` behave like a control:
/// - disabled: dimmed with `disabled_opacity`, not-allowed cursor, no input;
/// - enabled with a handler: pointer cursor, hover/pressed colours, Tab stop,
///   focus ring on keyboard focus, click (and Enter/Space) calls the handler;
/// - enabled without a handler: left static (no cursor, no hover).
pub(crate) fn interactive(
    el: Stateful<Div>,
    t: &Tokens,
    disabled: bool,
    on_click: Option<Handler>,
    feel: Feel,
) -> Stateful<Div> {
    if disabled {
        return el.opacity(t.disabled_opacity).cursor_not_allowed();
    }
    let Some(h) = on_click else { return el };
    let ring = focus_ring(t);
    el.focusable()
        .tab_stop(true)
        .cursor_pointer()
        .hover(move |mut s| {
            if let Some(c) = feel.hover_bg {
                s = s.bg(c);
            }
            if let Some(c) = feel.hover_fg {
                s = s.text_color(c);
            }
            if let Some(c) = feel.hover_border {
                s = s.border_color(c);
            }
            s
        })
        .active(move |s| match feel.active_bg {
            Some(c) => s.bg(c),
            None => s,
        })
        .focus_visible(move |s| s.shadow(ring))
        .on_click(move |e, w, cx| h(e, w, cx))
}
