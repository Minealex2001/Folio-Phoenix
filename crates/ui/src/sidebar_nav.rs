//! The sidebar's fixed parts with a life of their own: the primary navigation in its two layouts (a row of
//! icons that opens the current one, or a short list), and the footer (trash and settings).
//!
//! Both layouts share one pill that glides to the current destination. With no current destination (a note
//! is open) the pill fades where it was: the sidebar never marks two places at once.

use gpui::prelude::*;
use gpui::{App, ClickEvent, ElementId, FontWeight, SharedString, Window, div, px, relative};

use crate::interact::{Feel, Handler, alive, handler, lively};
use crate::motion::{blend, tween, tween_bool};
use crate::primitives::{Counter, StatusDot, Tone, Tooltip};
use crate::{Icon, IconName, mix, tokens};

/// How the primary navigation is laid out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum NavLayout {
    /// One row of icons; the current one opens and shows its name.
    #[default]
    Row,
    /// One line per destination, with its name.
    List,
}

/// How much wider the open item of the row is than a closed one.
const GROW: f32 = 2.6;

/// Widths of the row: (closed item, open item, item when none is open).
fn row_widths(total: f32, gap: f32, n: usize) -> (f32, f32, f32) {
    let n = n.max(1) as f32;
    let free = (total - gap * (n - 1.)).max(0.);
    let unit = free / (n - 1. + GROW);
    (unit, unit * GROW, free / n)
}

/// One destination of [`SidebarNav`].
pub struct NavEntry {
    icon: IconName,
    label: SharedString,
    counter: Option<SharedString>,
    dot: bool,
    on_click: Option<Handler>,
}

impl NavEntry {
    /// A destination with an icon and a name.
    pub fn new(icon: IconName, label: impl Into<SharedString>) -> Self {
        Self { icon, label: label.into(), counter: None, dot: false, on_click: None }
    }
    /// A number next to it (open tasks).
    pub fn counter(mut self, counter: Option<impl Into<SharedString>>) -> Self {
        self.counter = counter.map(Into::into);
        self
    }
    /// A pulsing dot: something is recording there.
    pub fn dot(mut self, dot: bool) -> Self {
        self.dot = dot;
        self
    }
    /// Called when it is clicked.
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(handler(f));
        self
    }
}

/// The primary navigation of the sidebar.
#[derive(IntoElement)]
pub struct SidebarNav {
    id: SharedString,
    layout: NavLayout,
    items: Vec<NavEntry>,
    active: Option<usize>,
    width: Option<f32>,
}

impl SidebarNav {
    /// An empty navigation; `id` must be unique in the window.
    pub fn new(id: impl Into<SharedString>, layout: NavLayout) -> Self {
        Self { id: id.into(), layout, items: Vec::new(), active: None, width: None }
    }
    /// Append a destination.
    pub fn item(mut self, item: NavEntry) -> Self {
        self.items.push(item);
        self
    }
    /// The current destination (`None`: somewhere else, a note for example).
    pub fn active(mut self, active: Option<usize>) -> Self {
        self.active = active;
        self
    }
    /// Width in px; by default the sidebar's inner width.
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }
}

impl RenderOnce for SidebarNav {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let row = self.layout == NavLayout::Row;
        let key = |part: &str, ix: usize| ElementId::from((SharedString::from(format!("{}-{}-{part}", self.id, if row { "row" } else { "list" })), ix));
        // Where the pill fades out when nothing is current any more.
        let last = window.use_keyed_state(key("last", 0), cx, |_, _| self.active.unwrap_or(0));
        let at = self.active.unwrap_or(*last.read(cx)).min(self.items.len().saturating_sub(1));
        if *last.read(cx) != at {
            last.update(cx, |l, _| *l = at);
        }
        let t = tokens(cx).clone();
        let t = &t;
        // (one px of the sidebar is its border)
        let total = self.width.unwrap_or(f32::from(t.sidebar - t.space_3 * 2.) - 1.);
        let gap = f32::from(t.space_0_5);
        let (closed, open, even) = row_widths(total, gap, self.items.len());
        let height = if row { t.control_field } else { t.nav_row };
        let any = self.active.is_some();
        // What the open one has for its name.
        let room = px(open) - t.icon_lg - px(8.) - t.space_2;

        let pill = div().absolute().h(height).rounded(t.radius_md).bg(t.accent_soft);
        let pill = if row {
            let pill = tween(pill, key("pill-w", 0), t, if any { open } else { even }, t.motion_slow, 0., |d, w| d.w(px(w)));
            let x = at as f32 * ((if any { closed } else { even }) + gap);
            tween(div().absolute().top_0().child(pill), key("pill-x", 0), t, x, t.motion_slow, 0., |d, x| d.left(px(x))).into_any_element()
        } else {
            let y = at as f32 * (f32::from(height) + gap);
            tween(div().absolute().left_0().child(pill.w(px(total))), key("pill-y", 0), t, y, t.motion_slow, 0., |d, y| d.top(px(y))).into_any_element()
        };
        let pill = tween_bool(div().absolute().top_0().left_0().child(pill), key("pill-in", 0), t, any, t.motion_base, 0., |d, v| d.opacity(v.clamp(0., 1.)));

        let mut nav = div().relative().flex().flex_none().gap(px(gap)).w(px(total)).when(!row, |d| d.flex_col()).child(pill);
        for (ix, item) in self.items.into_iter().enumerate() {
            let on = self.active == Some(ix);
            let feel = if on { Feel::none() } else { Feel { hover_bg: Some(mix(t.surface_hover, t.bg_chrome, 0.6)), active_bg: Some(t.surface_hover), ..Feel::none() } };
            let base = div()
                .id(key("item", ix))
                .relative()
                .w_full()
                .h(height)
                .flex()
                .items_center()
                .rounded(t.radius_md)
                .text_size(t.text_md)
                .when(row, |d| d.justify_center())
                .when(!row, |d| d.gap(t.space_2_5).px(t.space_2_5))
                .when(row && !on, |d| d.tooltip(Tooltip::text(item.label.clone())));
            let (el, live) = alive(base, t, false, item.on_click, feel, window, cx);
            let (quiet, accent, strong) = (t.text_secondary, t.accent, t.text_strong);
            let (icon, size) = (item.icon, if row { t.icon_lg } else { t.icon_md });
            let el = el.child(tween_bool(div().flex_none(), key("ink", ix), t, on, t.motion_base, 0., move |d, v| d.child(lively(Icon::new(icon).size(size).color(blend(quiet, accent, v)), icon, live))));
            let label = div().min_w_0().overflow_hidden().whitespace_nowrap().child(item.label);
            let el = if row {
                el.child(tween_bool(label, key("label", ix), t, on, t.motion_slow, 0., move |d, v| {
                    let v = v.clamp(0., 1.);
                    d.max_w(room * v).ml(px(8. * v)).opacity(v).text_color(strong)
                }))
            } else {
                el.child(tween_bool(label.flex_1(), key("label", ix), t, on, t.motion_base, 0., move |d, v| d.text_color(blend(quiet, strong, v))))
            };
            let el = if row {
                // A badge on the icon's corner; it leaves while the item is open (its screen shows the number).
                let badge = item.counter.map(|n| {
                    let b = div()
                        .absolute()
                        .top(px(1.))
                        .left(relative(0.5))
                        .ml(px(4.))
                        .min_w(t.icon_sm)
                        .h(t.icon_sm)
                        .px(t.space_1)
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(t.accent)
                        .text_color(t.on_accent)
                        .text_size(px(10.))
                        .line_height(relative(1.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(n);
                    tween_bool(b, key("badge", ix), t, !on, t.motion_base, 0., |d, v| d.opacity(v.clamp(0., 1.)))
                });
                el.children(badge).when(item.dot, |d| d.child(div().absolute().top(t.space_1_5).right(t.space_1_5).child(StatusDot::new(Tone::Danger).pulsing(true))))
            } else {
                el.when_some(item.counter, |d, n| d.child(Counter::new(n))).when(item.dot, |d| d.child(StatusDot::new(Tone::Danger).pulsing(true)))
            };
            nav = nav.child(if row {
                let w = if !any { even } else if on { open } else { closed };
                tween(div().flex_none().child(el), key("w", ix), t, w, t.motion_slow, 0., |d, w| d.w(px(w))).into_any_element()
            } else {
                el.into_any_element()
            });
        }
        nav
    }
}

/// Footer of the sidebar: the trash (with how many pages it holds) and the settings gear.
#[derive(IntoElement)]
pub struct SidebarFooter {
    trash: usize,
    in_trash: bool,
    on_trash: Option<Handler>,
    on_settings: Option<Handler>,
}

impl SidebarFooter {
    /// The footer with `trash` pages in the trash.
    pub fn new(trash: usize) -> Self {
        Self { trash, in_trash: false, on_trash: None, on_settings: None }
    }
    /// The trash is what the main area shows.
    pub fn in_trash(mut self, on: bool) -> Self {
        self.in_trash = on;
        self
    }
    /// Called when the trash is clicked.
    pub fn on_trash(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_trash = Some(handler(f));
        self
    }
    /// Called when the gear is clicked.
    pub fn on_settings(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_settings = Some(handler(f));
        self
    }
}

impl RenderOnce for SidebarFooter {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx).clone();
        let t = &t;
        let feel = Feel { hover_bg: Some(t.surface_hover), hover_fg: Some(t.text_strong), active_bg: Some(t.chip), ..Feel::none() };
        let trash = div()
            .id("sidebar-trash")
            .flex()
            .items_center()
            .gap(t.space_2)
            .h(t.control_snug)
            .px(t.space_2)
            .rounded(t.radius_sm)
            .text_size(t.text_sm)
            .text_color(if self.in_trash { t.text_strong } else { t.text_muted })
            .when(self.in_trash, |d| d.bg(t.accent_soft));
        let (trash, live) = alive(trash, t, false, self.on_trash, if self.in_trash { Feel::none() } else { feel }, window, cx);
        let bin = Icon::new(IconName::Trash2).size(t.icon_sm).color(if self.in_trash { t.accent } else { t.text_muted });
        let trash = trash
            .child(lively(bin, IconName::Trash2, live))
            .child(folio_i18n::tr!("ui-sidebar-trash"))
            .when(self.trash > 0, |d| d.child(div().text_size(t.text_xs).text_color(t.text_faint).child(self.trash.to_string())));
        let gear = div().id("settings").size(t.control_snug).flex().flex_none().items_center().justify_center().rounded(t.radius_sm).tooltip(Tooltip::text(folio_i18n::tr!("common-settings")));
        let (gear, live) = alive(gear, t, false, self.on_settings, feel, window, cx);
        let gear = gear.child(lively(Icon::new(IconName::Settings).size(t.icon_md).color(t.text_muted), IconName::Settings, live));
        div().w_full().flex().items_center().justify_between().child(trash).child(gear)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_row_always_fills_its_width() {
        let (closed, open, even) = row_widths(231., 2., 4);
        assert!((closed * 3. + open + 6. - 231.).abs() < 0.01);
        assert!((even * 4. + 6. - 231.).abs() < 0.01);
        assert!(closed < even && even < open);
        // room for the icon, the gap and the longest name («Calendario»)
        assert!(open > 18. + 8. + 70., "{open}");
    }
}
