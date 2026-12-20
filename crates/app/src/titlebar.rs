//! Folio's own title bar (dueño, 2026-12-19; maqueta `crates/ui/mockup/marco/`): the system bar goes away on
//! the three systems and the tab strip takes its place. One row the width of the window:
//! [cell over the sidebar: «≡» (Windows, Linux) or room for the traffic lights (macOS), then ← →]
//! [the tabs, and an empty filler that moves the window] [the window buttons].
//!
//! - Windows: the empty parts are `WindowControlArea::Drag` and the buttons `Min/Max/Close`, so Windows does
//!   the rest (Snap layouts over «maximizar», Aero Snap, double click, the system menu on a right click).
//!   gpui answers the hit test with any area under the pointer (`mouse_hit_test.ids.contains`), so a Drag area
//!   is only ever an empty filler, never the parent of something clickable.
//! - macOS: the system traffic lights, inside the row (`traffic_light_position`); the app moves the window
//!   itself (`app_owns_titlebar_drag`, `start_window_move`) and a double click does what the system says.
//! - Linux: with client-side decorations Folio draws round buttons (Adwaita) and the frame
//!   (`window_frame.rs`); with a system frame, no buttons of its own.

use std::cell::Cell;
use std::sync::OnceLock;

use folio_ui::prelude::Tooltip;
use folio_ui::{Icon, IconName, Tokens, tap};
use gpui::{
    AnyElement, App, Context, Div, InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels, Point, Stateful,
    StatefulInteractiveElement, Styled, Window, WindowControlArea, div, point, prelude::*, px, rgb, white,
};

use crate::app::FolioApp;

/// Height of a macOS traffic light's frame: the lights are centred in the row with it.
const MAC_LIGHT_H: f32 = 16.;
/// From the window's left edge to the first light (the mockup's 8 px of padding plus 6).
const MAC_LIGHT_X: f32 = 14.;

/// Where the traffic lights go in a title row `row` high (gpui's convention: `y` is the room above them).
pub(crate) fn traffic_light_position(row: Pixels) -> Point<Pixels> {
    point(px(MAC_LIGHT_X), ((row - px(MAC_LIGHT_H)) / 2.).max(px(0.)))
}

thread_local! {
    /// A left press on an empty part of the bar: the next move with the button down moves the window.
    static PRESSED: Cell<bool> = const { Cell::new(false) };
}

/// An empty part of the title row: moves the window, maximizes it on a double click and opens the window menu on
/// a right click. Never put anything clickable in it (see the module notes).
pub(crate) fn drag_area(id: &'static str) -> Stateful<Div> {
    let area = div().id(id).flex_1().min_w_0().h_full();
    if cfg!(target_os = "windows") {
        return area.window_control_area(WindowControlArea::Drag);
    }
    area.on_mouse_down(MouseButton::Left, |_, _, _| PRESSED.set(true))
        .on_mouse_up(MouseButton::Left, |_, _, _| PRESSED.set(false))
        .on_mouse_move(|e, window, _| {
            if e.pressed_button == Some(MouseButton::Left) && PRESSED.replace(false) {
                window.start_window_move();
            }
        })
        .on_click(|e, window, _| {
            if e.click_count() == 2 {
                if cfg!(target_os = "macos") { window.titlebar_double_click() } else { window.zoom_window() }
            }
        })
        .on_mouse_down(MouseButton::Right, |e, window, _| {
            if window.window_controls().window_menu {
                window.show_window_menu(e.position);
            }
        })
}

/// The icon font of Windows' own caption buttons: Segoe Fluent Icons (Windows 11), else Segoe MDL2 Assets.
fn caption_font(cx: &App) -> &'static str {
    static FONT: OnceLock<&'static str> = OnceLock::new();
    FONT.get_or_init(|| {
        if cx.text_system().all_font_names().iter().any(|f| f == "Segoe Fluent Icons") { "Segoe Fluent Icons" } else { "Segoe MDL2 Assets" }
    })
}

/// Windows: a caption button, 46 px wide and the row's height. Windows handles the click (it knows the area).
fn windows_button(id: &'static str, glyph: &'static str, tip: &'static str, area: WindowControlArea, t: &Tokens, active: bool, cx: &App) -> AnyElement {
    let close = area == WindowControlArea::Close;
    let (hover_bg, hover_fg) = if close { (rgb(0xc42b1c).into(), white()) } else { (t.surface_hover, t.text_strong) };
    tap(id)
        .window_control_area(area)
        .occlude()
        .flex_none()
        .w(px(46.))
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .font_family(caption_font(cx))
        .text_size(px(10.))
        .text_color(if active { t.text_secondary } else { t.text_faint })
        .hover(move |s| s.bg(hover_bg).text_color(hover_fg))
        .tooltip(Tooltip::text(tip))
        .child(glyph)
        .into_any_element()
}

/// Linux with Folio's frame: a round button in the Adwaita way.
fn round_button(id: &'static str, icon: IconName, tip: &'static str, t: &Tokens, active: bool, on_click: impl Fn(&mut Window, &mut App) + 'static) -> AnyElement {
    tap(id)
        .flex_none()
        .size(px(24.))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(t.surface_hover)
        .text_color(if active { t.text_secondary } else { t.text_faint })
        .hover(|s| s.bg(t.surface_raised_hover).text_color(t.text_strong))
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .on_click(move |_, window, cx| on_click(window, cx))
        .tooltip(Tooltip::text(tip))
        .child(Icon::new(icon).size(px(12.)))
        .into_any_element()
}

/// The window buttons Folio draws on this system and frame (none on macOS or under a system frame).
fn window_buttons(t: &Tokens, window: &Window, cx: &App) -> Option<AnyElement> {
    let active = window.is_window_active();
    let max_tip = if window.is_maximized() { folio_i18n::tr_static!("shell-chrome-restore") } else { folio_i18n::tr_static!("shell-chrome-maximize") };
    if cfg!(target_os = "windows") {
        let max_glyph = if window.is_maximized() { "\u{e923}" } else { "\u{e922}" };
        return Some(
            div()
                .flex_none()
                .h_full()
                .flex()
                .child(windows_button("caption-min", "\u{e921}", folio_i18n::tr_static!("shell-chrome-minimize"), WindowControlArea::Min, t, active, cx))
                .child(windows_button("caption-max", max_glyph, max_tip, WindowControlArea::Max, t, active, cx))
                .child(windows_button("caption-close", "\u{e8bb}", folio_i18n::tr_static!("shell-chrome-close"), WindowControlArea::Close, t, active, cx))
                .into_any_element(),
        );
    }
    if !crate::window_frame::client_drawn(window) {
        return None;
    }
    let can = window.window_controls();
    let max_icon = if window.is_maximized() { IconName::Copy } else { IconName::Square };
    Some(
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(10.))
            .pl(px(4.))
            .pr(px(12.))
            .when(can.minimize, |d| d.child(round_button("caption-min", IconName::Minus, folio_i18n::tr_static!("shell-chrome-minimize"), t, active, |window, _| window.minimize_window())))
            .when(can.maximize, |d| d.child(round_button("caption-max", max_icon, max_tip, t, active, |window, _| window.zoom_window())))
            .child(round_button("caption-close", IconName::X, folio_i18n::tr_static!("shell-chrome-close"), t, active, |window, cx| {
                // As the system's close button: Folio may go to the tray instead (`shell::should_close`), and not from
                // inside the window's own click (CLAUDE.md, «Actualizar una ventana desde su propio clic»).
                let handle = window.window_handle();
                cx.defer(move |cx| {
                    if crate::shell::should_close(cx) {
                        handle.update(cx, |_, window, _| window.remove_window()).ok();
                    }
                });
            }))
            .into_any_element(),
    )
}

impl FolioApp {
    /// The title row: the cell over the sidebar, the tabs (`tabs`, an embedded `TabStrip`) and the window buttons.
    pub(crate) fn render_title_row(&self, tabs: AnyElement, t: &Tokens, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let mac = cfg!(target_os = "macos");
        let left = div()
            .flex_none()
            .w(t.sidebar_width)
            .h_full()
            .flex()
            .items_center()
            .gap(t.space_0_5)
            .px(t.space_2)
            .border_r_1()
            .border_color(t.border_subtle)
            .children(if mac { None } else { self.app_menu_button(cx) })
            .child(drag_area("title-drag-left"))
            .child(self.render_nav_buttons(cx));
        let right = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .border_b_1()
            .border_color(t.border_subtle)
            .child(tabs)
            .children(window_buttons(t, window, cx));
        div()
            .id("title-row")
            .flex_none()
            .w_full()
            .h(t.tab_strip_height)
            .flex()
            .bg(t.bg_chrome)
            .when_some(crate::window_frame::corner(window), |d, r| d.rounded_t(r))
            .child(left)
            .child(right)
            .into_any_element()
    }
}
