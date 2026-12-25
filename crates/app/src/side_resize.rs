//! The inner edges of the sidebar and of the side panel: dragged, they change its width; a double click gives
//! back Folio's own. The width is kept in `settings.json` when the edge is let go.

use folio_ui::{PANEL_RANGE, SIDEBAR_RANGE, Tokens, tap, tokens};
use gpui::prelude::*;
use gpui::{AnyElement, Context, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Window, div, px};

use crate::app::FolioApp;

/// How wide the place to grab is.
const GRIP: f32 = 7.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    Tree,
    Panel,
}

/// An edge being dragged: which one, and the pointer and the width it had at the start.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Resize {
    side: Side,
    from: Pixels,
    width: Pixels,
}

/// The width for a pointer that went from `from` to `at`, within `range` and what the window leaves (`room`).
fn dragged(side: Side, width: f32, from: f32, at: f32, range: (f32, f32), room: f32) -> f32 {
    let by = if side == Side::Tree { at - from } else { from - at };
    (width + by).clamp(range.0, range.1.min(room).max(range.0)).round()
}

impl FolioApp {
    /// The two places to grab, over the edges, and while one is held a layer that follows the pointer anywhere.
    /// `rail` is what the strip of icons takes.
    pub(crate) fn render_side_grips(&self, t: &Tokens, rail: Pixels, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if t.phone.is_some() || self.zen.is_some() {
            return Vec::new();
        }
        let grip = |side: Side| {
            let held = self.resize.is_some_and(|r| r.side == side);
            let line = div().h_full().w(px(2.)).bg(if held { t.accent } else { gpui::transparent_black() });
            tap(match side {
                Side::Tree => "grip-tree",
                Side::Panel => "grip-panel",
            })
            .absolute()
            .top_0()
            .bottom_0()
            .w(px(GRIP))
            .flex()
            .justify_center()
            .occlude()
            .cursor_col_resize()
            .bg(gpui::transparent_black())
            .hover(|s| s.bg(t.accent.opacity(0.22)))
            .child(line)
            .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                window.prevent_default();
                if ev.click_count == 2 {
                    return this.side_reset(side, window, cx);
                }
                let t = tokens(cx);
                this.resize = Some(Resize { side, from: ev.position.x, width: if side == Side::Tree { t.sidebar } else { t.side_panel } });
                cx.notify();
            }))
            // (a quick click is let go before the layer below is there)
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, window, cx| this.side_drag_end(window, cx)))
        };
        let half = px(GRIP / 2.);
        let mut all = vec![grip(Side::Tree).left(t.sidebar - half - px(0.5)).into_any_element()];
        if self.panel.is_open() && self.side_panel_shown() {
            all.push(grip(Side::Panel).right(rail + t.side_panel - half - px(0.5)).into_any_element());
        }
        all
    }

    /// While an edge is held, everything the pointer does is for it.
    pub(crate) fn render_side_drag(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let side = self.resize?.side;
        Some(
            div()
                .id("side-drag")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .cursor_col_resize()
                .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                    if ev.click_count == 2 {
                        this.side_reset(side, window, cx);
                    }
                }))
                .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, window, cx| {
                    if ev.pressed_button == Some(MouseButton::Left) {
                        this.side_drag_to(ev.position.x, window, cx);
                    } else {
                        this.side_drag_end(window, cx); // let go outside the window
                    }
                }))
                .on_mouse_up(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, window, cx| this.side_drag_end(window, cx)))
                .into_any_element(),
        )
    }

    /// Give an edge back its usual width.
    fn side_reset(&mut self, side: Side, window: &mut Window, cx: &mut Context<Self>) {
        self.resize = None;
        self.update_settings(window, |s| if side == Side::Tree { s.sidebar_width = None } else { s.panel_width = None }, cx);
    }

    fn side_drag_to(&mut self, x: Pixels, window: &mut Window, cx: &mut Context<Self>) {
        let Some(r) = self.resize else { return };
        let mut t = tokens(cx).clone();
        let view = window.viewport_size().width;
        // The page keeps enough for the panel to stay beside it (`narrow` in chrome.rs).
        let page = t.content_max_width * 0.7;
        let panel = if self.panel.is_open() { t.side_panel } else { px(0.) };
        let (range, room) = match r.side {
            Side::Tree => (SIDEBAR_RANGE, view - panel - page),
            Side::Panel => (PANEL_RANGE, view - t.sidebar - page),
        };
        // (a pixel less than where it would fold away)
        let mut room = f32::from(room) - 1.;
        if room < f32::from(r.width) {
            // The panel is over the page already: there is nothing to keep beside it, only some of the page in sight.
            room = f32::from(if r.side == Side::Tree { view - page } else { view - t.sidebar - page * 0.3 }).max(f32::from(r.width));
        }
        let w = dragged(r.side, f32::from(r.width), f32::from(r.from), f32::from(x), range, room);
        let (tree, side) = t.own_widths;
        let own = if r.side == Side::Tree { (Some(w), side) } else { (tree, Some(w)) };
        if own != t.own_widths {
            t.set_widths(own.0, own.1);
            cx.set_global(t);
            cx.notify();
        }
    }

    fn side_drag_end(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.resize.take().is_none() {
            return;
        }
        let (tree, panel) = tokens(cx).own_widths;
        self.update_settings(
            window,
            |s| {
                s.sidebar_width = tree.map(|w| w as u32);
                s.panel_width = panel.map(|w| w as u32);
            },
            cx,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_edge_follows_the_pointer_within_its_limits() {
        let tree = |at: f32, room: f32| dragged(Side::Tree, 256., 256., at, SIDEBAR_RANGE, room);
        assert_eq!(tree(300., 900.), 300.);
        assert_eq!(tree(20., 900.), SIDEBAR_RANGE.0);
        assert_eq!(tree(2000., 900.), SIDEBAR_RANGE.1);
        assert_eq!(tree(400., 330.), 330.);
        assert_eq!(tree(400., 100.), SIDEBAR_RANGE.0, "a window with no room");
        // the panel grows to the left
        assert_eq!(dragged(Side::Panel, 340., 900., 860., PANEL_RANGE, 900.), 380.);
    }
}
