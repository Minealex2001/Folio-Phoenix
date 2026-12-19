//! The frame Folio draws around its main window when the system leaves it to the app (Linux with client-side
//! decorations, as GNOME on Wayland does): a transparent margin with the shadow, the rounded top corners, and the
//! edges and corners to resize from (maqueta `crates/ui/mockup/marco/`, «Ver zonas»).
//!
//! Everything here is gpui: on Windows, macOS and Linux with a system frame `window_decorations()` is `Server`
//! and [`wrap`] gives the content back untouched. The approach (margin given to the compositor with
//! `set_client_inset`, resize started with `start_window_resize`) is the one Zed uses in
//! `client_side_decorations` (zed-industries/zed, crates/workspace/src/workspace.rs); the code is Folio's own.

use std::cell::Cell;

use gpui::{
    AnyElement, BoxShadow, Corners, CursorStyle, Decorations, HitboxBehavior, InteractiveElement, IntoElement, MouseButton, ParentElement,
    Pixels, Point, ResizeEdge, Size, Styled, Tiling, Window, canvas, div, hsla, point, prelude::*, px,
};

/// The transparent margin around the window: room for the shadow and the grip of the edges.
const MARGIN: Pixels = px(10.);
/// The top corners (the mockup rounds only those: the bottom of the window is square).
const RADIUS: Pixels = px(12.);

thread_local! {
    /// The edge under the pointer the last time it moved: the cursor is redrawn when it changes.
    static EDGE: Cell<Option<ResizeEdge>> = const { Cell::new(None) };
}

fn tiling(window: &Window) -> Option<Tiling> {
    match window.window_decorations() {
        Decorations::Client { tiling } => Some(tiling),
        Decorations::Server => None,
    }
}

/// Folio draws the window buttons itself (client-side decorations).
pub(crate) fn client_drawn(window: &Window) -> bool {
    tiling(window).is_some()
}

/// The radius of the window's top corners, when Folio rounds them (a free window with its own frame).
pub(crate) fn corner(window: &Window) -> Option<Pixels> {
    tiling(window).filter(|t| !t.is_tiled()).map(|_| RADIUS)
}

/// What the frame takes from the window on each axis (both sides together).
pub(crate) fn taken(window: &Window) -> Size<Pixels> {
    let Some(t) = tiling(window) else { return Size::default() };
    let side = |tiled: bool| if tiled { px(0.) } else { MARGIN };
    gpui::size(side(t.left) + side(t.right), side(t.top) + side(t.bottom))
}

/// The edge or corner of the window at `pos`, if it is one to resize from.
fn edge_at(pos: Point<Pixels>, window: Size<Pixels>, t: Tiling) -> Option<ResizeEdge> {
    let grip = MARGIN * 1.5;
    let (left, right) = (!t.left && pos.x < grip, !t.right && pos.x > window.width - grip);
    let (top, bottom) = (!t.top && pos.y < grip, !t.bottom && pos.y > window.height - grip);
    // The corners are a bit larger than the edges (easier to catch), and only where both sides are free.
    let corner = grip * 2.;
    let (near_left, near_right) = (!t.left && pos.x < corner, !t.right && pos.x > window.width - corner);
    let (near_top, near_bottom) = (!t.top && pos.y < corner, !t.bottom && pos.y > window.height - corner);
    let on_edge = left || right || top || bottom;
    Some(match () {
        _ if on_edge && near_top && near_left => ResizeEdge::TopLeft,
        _ if on_edge && near_top && near_right => ResizeEdge::TopRight,
        _ if on_edge && near_bottom && near_left => ResizeEdge::BottomLeft,
        _ if on_edge && near_bottom && near_right => ResizeEdge::BottomRight,
        _ if top => ResizeEdge::Top,
        _ if bottom => ResizeEdge::Bottom,
        _ if left => ResizeEdge::Left,
        _ if right => ResizeEdge::Right,
        _ => return None,
    })
}

fn cursor(edge: ResizeEdge) -> CursorStyle {
    match edge {
        ResizeEdge::Top | ResizeEdge::Bottom => CursorStyle::ResizeUpDown,
        ResizeEdge::Left | ResizeEdge::Right => CursorStyle::ResizeLeftRight,
        ResizeEdge::TopLeft | ResizeEdge::BottomRight => CursorStyle::ResizeUpLeftDownRight,
        ResizeEdge::TopRight | ResizeEdge::BottomLeft => CursorStyle::ResizeUpRightDownLeft,
    }
}

/// The main window's content inside Folio's frame (or as it is, when the system draws the frame).
pub(crate) fn wrap(content: AnyElement, window: &mut Window) -> AnyElement {
    let Some(t) = tiling(window) else { return content };
    window.set_client_inset(MARGIN);
    let free = !t.is_tiled();
    window.set_client_corner_radii(if free { Corners { top_left: RADIUS, top_right: RADIUS, ..Default::default() } } else { Corners::default() });
    let inner = div()
        .size_full()
        .cursor(CursorStyle::Arrow)
        .when(free, |d| {
            d.rounded_t(RADIUS).shadow(vec![BoxShadow {
                color: hsla(0., 0., 0., 0.45),
                offset: point(px(0.), px(2.)),
                blur_radius: MARGIN * 0.8,
                spread_radius: px(0.),
                inset: false,
            }])
        })
        .child(content);
    div()
        .id("window-frame")
        .size_full()
        .when(!t.top, |d| d.pt(MARGIN))
        .when(!t.bottom, |d| d.pb(MARGIN))
        .when(!t.left, |d| d.pl(MARGIN))
        .when(!t.right, |d| d.pr(MARGIN))
        .on_mouse_move(move |e, window, _| {
            let edge = edge_at(e.position, window.viewport_size(), t);
            if EDGE.with(|c| c.replace(edge)) != edge {
                window.refresh();
            }
        })
        .on_mouse_down(MouseButton::Left, move |e, window, _| {
            if let Some(edge) = edge_at(e.position, window.viewport_size(), t) {
                window.start_window_resize(edge);
            }
        })
        .child(inner)
        // The resize cursor, over everything while the pointer is on an edge.
        .child(
            canvas(
                |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                move |_, hitbox, window, _| {
                    if let Some(edge) = edge_at(window.mouse_position(), window.viewport_size(), t) {
                        window.set_cursor_style(cursor(edge), &hitbox);
                    }
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edges_and_corners_are_found_only_where_the_window_is_free() {
        let win = gpui::size(px(800.), px(600.));
        let free = Tiling::default();
        assert_eq!(edge_at(point(px(400.), px(300.)), win, free), None);
        assert_eq!(edge_at(point(px(400.), px(2.)), win, free), Some(ResizeEdge::Top));
        assert_eq!(edge_at(point(px(2.), px(2.)), win, free), Some(ResizeEdge::TopLeft));
        assert_eq!(edge_at(point(px(798.), px(598.)), win, free), Some(ResizeEdge::BottomRight));
        assert_eq!(edge_at(point(px(798.), px(300.)), win, free), Some(ResizeEdge::Right));
        let left_half = Tiling { left: true, top: true, bottom: true, right: false };
        assert_eq!(edge_at(point(px(2.), px(300.)), win, left_half), None);
        assert_eq!(edge_at(point(px(798.), px(2.)), win, left_half), Some(ResizeEdge::Right));
    }
}
