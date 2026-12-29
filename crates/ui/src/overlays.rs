//! Panels and layers: side panel (tabs, chat pieces, outline), menus, popovers,
//! dialogs, toasts and the command palette shell.
//!
//! Everything is stateless and visual: selection comes in as data, clicks go out
//! through callbacks. Menus, popovers and dialogs are plain containers; use
//! [`floating`] to show any element as a real floating layer (anchored + deferred,
//! dismissed by a click outside or Escape), or place a [`Dialog`] with `.layer(true)`
//! as a child of a `relative` full-size root.
//!
//! # Motion
//!
//! Entrances are mount animations (see [`crate::motion`]): [`floating`], [`CommandPalette`]
//! and the [`Dialog`] card pop in, the dialog backdrop fades, a [`Toast`] slides in from the
//! right edge, the [`PanelRail`] mark slides to the open section, and [`SidePanel::animate_width`] slides the
//! column open or closed. The rows of a [`Menu`] follow one another by a few milliseconds and share one
//! highlight that slides under the pointer; so do the results of a [`CommandPalette`].
//!
//! Exit animations need the owner to keep the element mounted while it leaves. Keep a
//! [`Presence`] per overlay in the owning view:
//!
//! ```ignore
//! // open:   self.menu = Some(pos); self.menu_presence.set(true, t.motion_base, cx);
//! // close:  self.menu_presence.set(false, t.motion_base, cx);   // keeps it mounted ~120 ms
//! if let Some(layer) = floating_presence(pos, Menu::new()/* .. */, &self.menu_presence, dismiss, cx) {
//!     root = root.child(layer);
//! }
//! // Dialog / Toast: render while `presence.mounted()` and pass `.leaving(!presence.is_open())`
//! // and `.epoch(presence.epoch())` so the leave animation plays and a re-open replays the entrance.
//! ```

use std::rc::Rc;

use gpui::{
    Anchor, AnimationExt, AnyElement, App, ClickEvent, Div, Edges, ElementId, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Pixels, Point, RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window,
    anchored, canvas, deferred, div, prelude::FluentBuilder, px, relative, transparent_black,
};

use crate::interact::{Feel, GlideState, Handler, Live, alive, glide, handler, interactive, lively};
use crate::motion::{Edge, Presence, anim, blend, fade_in, glided, glided_bool, leave, pop_in, replay_id, slide_in, stagger, tween_bool};
use crate::primitives::{Button, ButtonVariant, ControlSize, Counter, IconButton, Kbd, Tooltip};
use crate::{Icon, IconName, Tokens, mix, tokens};

type ClickHandler = Handler;
type SelectHandler = Rc<dyn Fn(usize, &mut Window, &mut App)>;
type DismissHandler = Rc<dyn Fn(&mut Window, &mut App)>;

/// The surface shared by menus, popovers, dialogs and the palette.
fn raised(t: &Tokens) -> Div {
    div().bg(t.surface_raised).border_1().border_color(t.border).shadow(t.shadow_raised())
}

/// A handler for rows that should stay interactive (hover, focus) without an action.
fn noop_handler() -> ClickHandler {
    handler(|_, _, _| {})
}

/// Plain `ParentElement` boilerplate for the slot-based components.
macro_rules! slots {
    ($ty:ty) => {
        impl ParentElement for $ty {
            fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
                self.children.extend(elements);
            }
        }
    };
}

// ---------------------------------------------------------------------------
// Floating layer
// ---------------------------------------------------------------------------

/// Show `content` as a real floating layer with its top-left corner at `position`
/// (window coordinates, e.g. `ClickEvent::position()`). It stays inside the window,
/// pops in, and calls `on_dismiss` on a mouse press outside of it or on Escape.
///
/// The layer takes keyboard focus when it appears (that is how Escape reaches it, since GPUI
/// delivers key events only along the focused element's path); focus is not restored on close.
pub fn floating(
    position: Point<Pixels>,
    content: impl IntoElement,
    on_dismiss: impl Fn(&mut Window, &mut App) + 'static,
    _cx: &App,
) -> AnyElement {
    FloatingLayer {
        position,
        content: content.into_any_element(),
        on_dismiss: Rc::new(on_dismiss),
        mode: LayerMode::Pop,
        take_focus: true,
    }
    .into_any_element()
}

/// [`floating`] driven by a [`Presence`]: pops in when opened, plays the leave animation while
/// closing and returns `None` once the presence is unmounted. An open presence at epoch 0 shows
/// without an entrance animation.
pub fn floating_presence(
    position: Point<Pixels>,
    content: impl IntoElement,
    presence: &Presence,
    on_dismiss: impl Fn(&mut Window, &mut App) + 'static,
    _cx: &App,
) -> Option<AnyElement> {
    if !presence.mounted() {
        return None;
    }
    floating_layer(position, content, presence, on_dismiss, true)
}

/// [`floating_presence`] that does not take keyboard focus (a menu over a field that is being typed in).
/// Escape then reaches the layer's owner through the focused element's path, not the layer: the owner
/// handles it and calls the same dismiss.
pub fn floating_presence_passive(
    position: Point<Pixels>,
    content: impl IntoElement,
    presence: &Presence,
    on_dismiss: impl Fn(&mut Window, &mut App) + 'static,
) -> Option<AnyElement> {
    floating_layer(position, content, presence, on_dismiss, false)
}

fn floating_layer(
    position: Point<Pixels>,
    content: impl IntoElement,
    presence: &Presence,
    on_dismiss: impl Fn(&mut Window, &mut App) + 'static,
    take_focus: bool,
) -> Option<AnyElement> {
    if !presence.mounted() {
        return None;
    }
    let epoch = presence.epoch();
    let mode = if presence.is_open() { LayerMode::Open(epoch) } else { LayerMode::Leaving(epoch) };
    Some(
        FloatingLayer { position, content: content.into_any_element(), on_dismiss: Rc::new(on_dismiss), mode, take_focus }
            .into_any_element(),
    )
}

#[derive(Clone, Copy)]
enum LayerMode {
    Pop,
    Open(usize),
    Leaving(usize),
}

#[derive(IntoElement)]
struct FloatingLayer {
    position: Point<Pixels>,
    content: AnyElement,
    on_dismiss: DismissHandler,
    mode: LayerMode,
    /// Focus the layer when it appears (Escape reaches it); false for a layer that leaves focus alone.
    take_focus: bool,
}

impl RenderOnce for FloatingLayer {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx).clone();
        let key = ((f32::from(self.position.x).to_bits() as u64) << 32) | f32::from(self.position.y).to_bits() as u64;
        // A focus handle owned by this layer so Escape reaches it; focused once, when created.
        let take_focus = self.take_focus;
        let focus = window.use_keyed_state(ElementId::NamedInteger("floating-focus".into(), key), cx, |window, cx| {
            let handle = cx.focus_handle();
            if take_focus {
                let later = handle.clone();
                window.defer(cx, move |w, cx| later.focus(w, cx));
            }
            handle
        });
        let handle = focus.read(cx).clone();
        let leaving = matches!(self.mode, LayerMode::Leaving(_));
        let wrapper = div().key_context("FloatingLayer").occlude().child(self.content);
        let wrapper = if take_focus { wrapper.track_focus(&handle) } else { wrapper };
        let wrapper = if leaving {
            wrapper
        } else {
            let (on_esc, on_out) = (self.on_dismiss.clone(), self.on_dismiss.clone());
            wrapper
                .on_key_down(move |e, w, cx| {
                    if e.keystroke.key == "escape" {
                        cx.stop_propagation();
                        on_esc(w, cx);
                    }
                })
                .on_mouse_down_out(move |_, w, cx| on_out(w, cx))
        };
        let wrapper = match self.mode {
            LayerMode::Pop => pop_in(wrapper, replay_id("floating-in", key as usize), &t).into_any_element(),
            LayerMode::Open(0) => wrapper.into_any_element(),
            LayerMode::Open(epoch) => {
                pop_in(wrapper, replay_id("floating-in", (key as usize).wrapping_add(epoch)), &t).into_any_element()
            }
            LayerMode::Leaving(epoch) => leave(
                wrapper,
                replay_id("floating-out", (key as usize).wrapping_add(epoch)),
                &t,
                Edge::Bottom,
                px(6.),
            )
            .into_any_element(),
        };
        deferred(
            anchored()
                .position(self.position)
                .anchor(Anchor::TopLeft)
                .snap_to_window_with_margin(Edges::all(t.space_2))
                .child(wrapper),
        )
        .with_priority(1)
    }
}

// ---------------------------------------------------------------------------
// Side panel
// ---------------------------------------------------------------------------

/// The right column: fixed width, chrome background, left border; header slot
/// (usually [`PanelHeader`]), scrolling body slot and optional footer slot.
#[derive(IntoElement)]
pub struct SidePanel {
    id: ElementId,
    header: Option<AnyElement>,
    footer: Option<AnyElement>,
    slide: Option<(ElementId, bool)>,
    scroll: Option<gpui::ScrollHandle>,
    children: Vec<AnyElement>,
}

impl SidePanel {
    /// An empty panel.
    pub fn new() -> Self {
        Self { id: "side-panel".into(), header: None, footer: None, slide: None, scroll: None, children: Vec::new() }
    }
    /// Slide the column open (`true`) or closed (`false`) by animating its outer width. The
    /// content keeps its full `side_panel` (anchored to the right edge, clipped) so it
    /// does not reflow. `id` must be stable per panel. While closed the panel is 0 px wide.
    pub fn animate_width(mut self, id: impl Into<ElementId>, open: bool) -> Self {
        self.slide = Some((id.into(), open));
        self
    }
    /// Element id of the scrolling body; set it when two panels share a window.
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = id.into();
        self
    }
    /// Follow, and move, how far its body is scrolled.
    pub fn track_scroll(mut self, handle: &gpui::ScrollHandle) -> Self {
        self.scroll = Some(handle.clone());
        self
    }
    /// The header, normally [`PanelHeader`].
    pub fn header(mut self, header: impl IntoElement) -> Self {
        self.header = Some(header.into_any_element());
        self
    }
    /// Pinned below the body (for example a [`ChatComposer`]); gets the panel's side margins.
    pub fn footer(mut self, footer: impl IntoElement) -> Self {
        self.footer = Some(footer.into_any_element());
        self
    }
}

slots!(SidePanel);

impl RenderOnce for SidePanel {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx).clone();
        let column = div()
            .w(t.side_panel)
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .bg(t.bg_chrome)
            .border_l_1()
            .border_color(t.border_subtle)
            .text_color(t.text)
            .text_size(t.text_md)
            .children(self.header)
            .child(
                div()
                    .id(self.id)
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .when_some(self.scroll, |d, s| d.track_scroll(&s))
                    .px(t.space_3_5)
                    .py(t.space_4)
                    .flex()
                    .flex_col()
                    .gap(t.space_3_5)
                    .children(self.children),
            )
            .children(self.footer.map(|f| div().px(t.space_3_5).pb(t.space_3_5).child(f)));
        match self.slide {
            None => column.into_any_element(),
            Some((id, open)) => {
                let full = t.side_panel;
                let clip = div().h_full().flex_none().flex().justify_end().overflow_hidden().child(column);
                tween_bool(clip, id, &t, open, t.motion_slow, 0., move |e, v| e.w(full * v.clamp(0., 1.)))
                    .into_any_element()
            }
        }
    }
}

/// One section of [`PanelRail`]: an icon, its name (tooltip and accessible label) and an
/// optional dot that says something there wants attention.
pub struct RailItem {
    icon: IconName,
    label: SharedString,
    dot: bool,
}

impl RailItem {
    /// A section with this icon and name.
    pub fn new(icon: IconName, label: impl Into<SharedString>) -> Self {
        Self { icon, label: label.into(), dot: false }
    }
    /// Show the attention dot (for example, links waiting in «Enlaces»).
    pub fn dot(mut self, on: bool) -> Self {
        self.dot = on;
        self
    }
}

/// The strip of icons at the right edge of the window that opens the side panel on one
/// of its sections (mockup `panel-derecho`, option A). Always visible, mirror of the sidebar.
///
/// `active` is the open section, `None` while the panel is closed. Clicking a section
/// calls `on_select` with its index; the owner opens it, or closes the panel when it
/// was already the open one. Items after `separate_after` get a thin divider before them.
#[derive(IntoElement)]
pub struct PanelRail {
    items: Vec<RailItem>,
    active: Option<usize>,
    separate_after: Option<usize>,
    on_select: Option<SelectHandler>,
}

impl PanelRail {
    /// A rail with these sections and none open.
    pub fn new(items: impl IntoIterator<Item = RailItem>) -> Self {
        Self { items: items.into_iter().collect(), active: None, separate_after: None, on_select: None }
    }
    /// The open section (`None`: panel closed).
    pub fn active(mut self, active: Option<usize>) -> Self {
        self.active = active;
        self
    }
    /// Draw a divider after the item with this index.
    pub fn separate_after(mut self, ix: usize) -> Self {
        self.separate_after = Some(ix);
        self
    }
    /// Called with the index of the clicked section.
    pub fn on_select(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(f));
        self
    }
}

/// Top of each item of the rail, from its top padding: `size` high, `gap` apart, and a divider (`rule` high
/// with its margins) after `separate_after`.
fn rail_tops(n: usize, separate_after: Option<usize>, pad: f32, size: f32, gap: f32, rule: f32) -> Vec<f32> {
    (0..n).map(|i| pad + i as f32 * (size + gap) + if separate_after.is_some_and(|s| i > s) { rule + gap } else { 0. }).collect()
}

impl RenderOnce for PanelRail {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx).clone();
        let on_select = self.on_select;
        // (with names, each item is wider and has its name below)
        let names = t.rail_names;
        let (wide, size) = if names { (t.panel_rail_width - t.space_1 * 2., t.control_md + t.text_2xs * 1.4) } else { (t.control_md, t.control_md) };
        let rule = px(1.);
        // One mark for the whole rail, the sidebar's selection in mirror: a soft fill and a bar on the window edge.
        let state = window.use_keyed_state("panel-rail-glide", cx, |_, _| GlideState::default());
        let tops = rail_tops(self.items.len(), self.separate_after, f32::from(t.space_2), f32::from(size), f32::from(t.space_1), f32::from(rule + t.space_1 * 2.));
        let edge = (t.panel_rail_width - wide) / 2.;
        let mark = div()
            .left(edge - px(1.))
            .w(wide)
            .rounded(t.radius_sm)
            .child(div().absolute().right(-edge).top(relative(0.25)).h(relative(0.5)).w(px(2.)).rounded(px(1.)).bg(t.accent));
        let mark = glide("panel-rail-mark".into(), &state, &t, self.active, t.accent_faint, mark, |ix| Some((*tops.get(ix)?, f32::from(size))), window, cx);
        let mut col = div()
            .id("panel-rail")
            .relative()
            .w(t.panel_rail_width)
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .items_center()
            .gap(t.space_1)
            .py(t.space_2)
            .bg(t.bg_chrome)
            .border_l_1()
            .border_color(t.border_subtle)
            .children(mark);
        for (ix, item) in self.items.into_iter().enumerate() {
            let active = self.active == Some(ix);
            let ink = glided_bool(("panel-rail-ink", ix), &t, active, t.motion_base, 0., window, cx);
            let el = div()
                .id(("panel-rail-item", ix))
                .relative()
                .w(wide)
                .h(size)
                .flex()
                .flex_col()
                .flex_none()
                .gap(t.space_0_5)
                .items_center()
                .justify_center()
                .rounded(t.radius_sm)
                .when(!names, |d| d.tooltip(Tooltip::text(item.label.clone())));
            let click = on_select.clone().map(|h| handler(move |_, w, cx| h(ix, w, cx)));
            let feel = if active { Feel::none() } else { Feel { active_bg: Some(t.chip), hover_bg: Some(t.surface_hover), ..Feel::none() } };
            let (el, live) = alive(el, &t, false, click, feel, window, cx);
            let quiet = blend(t.text_muted, t.text_strong, live.hover);
            let name = div().max_w_full().truncate().text_size(t.text_2xs).line_height(relative(1.2)).text_color(crate::motion::fade(quiet, t.text_strong, ink)).child(item.label);
            let dot = item.dot.then(|| {
                div().absolute().top(t.space_1_5).right((wide - t.control_md) / 2. + t.space_1_5).size(t.status_dot).rounded_full().bg(t.accent).border_1().border_color(t.bg_chrome)
            });
            col = col.child(el.child(lively(Icon::new(item.icon).size(t.icon_md).color(crate::motion::fade(quiet, t.accent, ink)), item.icon, live)).when(names, |d| d.child(name)).children(dot));
            if self.separate_after == Some(ix) {
                col = col.child(div().flex_none().w(t.space_5).h(rule).my(t.space_1).bg(t.border));
            }
        }
        col
    }
}

/// Header of the side panel: the name of the open section and a close button.
#[derive(IntoElement)]
pub struct PanelHeader {
    title: SharedString,
    count: Option<usize>,
    on_close: Option<ClickHandler>,
}

impl PanelHeader {
    /// A header with this title.
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self { title: title.into(), count: None, on_close: None }
    }
    /// A count after the title (not drawn for 0).
    pub fn count(mut self, n: usize) -> Self {
        self.count = Some(n);
        self
    }
    /// Show the close button and call this when it is clicked.
    pub fn on_close(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_close = Some(handler(f));
        self
    }
}

impl RenderOnce for PanelHeader {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx).clone();
        let close = self.on_close.map(|h| {
            div().ml_auto().child(IconButton::new("panel-close", IconName::X).sm().tooltip(folio_i18n::tr!("ui-panel-close")).on_click(move |e, w, cx| h(e, w, cx)))
        });
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(t.space_2)
            .h(t.tab_strip_height)
            .pl(t.space_3_5)
            .pr(t.space_2)
            .border_b_1()
            .border_color(t.border_subtle)
            .child(div().text_size(t.text_sm).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(self.title))
            .children(self.count.filter(|n| *n > 0).map(|n| Counter::new(if n > 99 { "99+".to_string() } else { n.to_string() }).animated("panel-count")))
            .children(close)
    }
}

// ---------------------------------------------------------------------------
// Chat pieces
// ---------------------------------------------------------------------------

/// The user's own message: accent fill, asymmetric radius, right aligned.
#[derive(IntoElement)]
pub struct ChatBubble {
    text: SharedString,
}

impl ChatBubble {
    /// A bubble with this text.
    pub fn new(text: impl Into<SharedString>) -> Self {
        Self { text: text.into() }
    }
}

impl RenderOnce for ChatBubble {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        div()
            .self_end()
            .max_w(relative(0.84))
            .px(t.space_3)
            .py(t.space_2)
            .rounded_tl(t.radius_lg)
            .rounded_tr(t.radius_lg)
            .rounded_bl(t.radius_lg)
            .rounded_br(t.radius_xs)
            .bg(t.accent_soft)
            .text_size(t.text_md)
            .line_height(relative(t.line_normal))
            .text_color(t.text_strong)
            .child(self.text)
    }
}

/// One item of a [`ChatReply`]: icon, bold title and muted description.
#[derive(IntoElement)]
pub struct ChatPoint {
    icon: IconName,
    title: SharedString,
    description: SharedString,
}

impl ChatPoint {
    /// A point with an icon, a title and a description.
    pub fn new(icon: IconName, title: impl Into<SharedString>, description: impl Into<SharedString>) -> Self {
        Self { icon, title: title.into(), description: description.into() }
    }
}

impl RenderOnce for ChatPoint {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        div()
            .flex()
            .gap(t.space_3)
            .child(div().pt(px(1.)).child(Icon::new(self.icon).size(t.icon_lg).color(t.text_secondary)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .line_height(relative(t.line_normal))
                    .child(
                        div()
                            .text_size(t.text_md)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text_strong)
                            .child(self.title),
                    )
                    .child(div().text_size(t.text_sm).text_color(t.text_muted).child(self.description)),
            )
    }
}

/// The assistant's answer: a card with intro text, [`ChatPoint`]s and a faint footer line.
#[derive(IntoElement)]
pub struct ChatReply {
    intro: SharedString,
    points: Vec<ChatPoint>,
    footer: Option<(IconName, SharedString)>,
}

impl ChatReply {
    /// A reply with this intro text.
    pub fn new(intro: impl Into<SharedString>) -> Self {
        Self { intro: intro.into(), points: Vec::new(), footer: None }
    }
    /// Append a point.
    pub fn point(mut self, point: ChatPoint) -> Self {
        self.points.push(point);
        self
    }
    /// Faint footer line with an icon, e.g. "2 notas consultadas · modelo local".
    pub fn footer(mut self, icon: IconName, text: impl Into<SharedString>) -> Self {
        self.footer = Some((icon, text.into()));
        self
    }
}

impl RenderOnce for ChatReply {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        div()
            .flex()
            .flex_col()
            .gap(t.space_3)
            .p(t.space_3_5)
            .rounded(t.radius_lg)
            .bg(t.surface_sunken)
            .border_1()
            .border_color(t.border)
            .child(
                div()
                    .text_size(t.text_md)
                    .line_height(relative(t.line_normal))
                    .text_color(t.text)
                    .child(self.intro),
            )
            .children(self.points)
            .children(self.footer.map(|(icon, text)| {
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_1_5)
                    .text_size(t.text_xs)
                    .text_color(t.text_faint)
                    .child(Icon::new(icon).size(t.icon_xs).color(t.text_faint))
                    .child(text)
            }))
    }
}

/// Message box of the assistant panel: placeholder, attach and dictate buttons,
/// a faint mode label and the send button. Visual only (no text editing).
#[derive(IntoElement)]
pub struct ChatComposer {
    placeholder: SharedString,
    label: Option<SharedString>,
    can_send: bool,
    on_attach: Option<ClickHandler>,
    on_dictate: Option<ClickHandler>,
    on_send: Option<ClickHandler>,
}

impl ChatComposer {
    /// A composer showing this placeholder.
    pub fn new(placeholder: impl Into<SharedString>) -> Self {
        Self { placeholder: placeholder.into(), label: None, can_send: true, on_attach: None, on_dictate: None, on_send: None }
    }
    /// Faint label before the send button, e.g. "Local".
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }
    /// When false the send button is dimmed and inert.
    pub fn can_send(mut self, can_send: bool) -> Self {
        self.can_send = can_send;
        self
    }
    /// Called when the "+" button is clicked.
    pub fn on_attach(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_attach = Some(Rc::new(f));
        self
    }
    /// Called when the microphone button is clicked.
    pub fn on_dictate(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_dictate = Some(Rc::new(f));
        self
    }
    /// Called when the send button is clicked.
    pub fn on_send(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_send = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for ChatComposer {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx).clone();
        // Plain instant buttons: no motion on the composer.
        let mut attach = IconButton::new("composer-attach", IconName::Plus).size(ControlSize::Snug);
        if let Some(h) = self.on_attach {
            attach = attach.on_click(move |e, w, cx| h(e, w, cx));
        }
        let mut dictate = IconButton::new("composer-dictate", IconName::Mic).size(ControlSize::Snug);
        if let Some(h) = self.on_dictate {
            dictate = dictate.on_click(move |e, w, cx| h(e, w, cx));
        }
        let mut send =
            IconButton::new("composer-send", IconName::ArrowUp).size(ControlSize::Snug).filled().disabled(!self.can_send);
        if let Some(h) = self.on_send {
            send = send.on_click(move |e, w, cx| h(e, w, cx));
        }
        div()
            .flex()
            .flex_col()
            .gap(t.space_2)
            .pt(t.space_2_5)
            .pr(t.space_2_5)
            .pb(t.space_2)
            .pl(t.space_3)
            .rounded(t.radius_lg)
            .bg(t.surface_sunken)
            .border_1()
            .border_color(t.border)
            .child(
                div()
                    .h(t.control_snug)
                    .flex()
                    .items_center()
                    .text_size(t.text_md)
                    .text_color(t.text_faint)
                    .child(self.placeholder),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_1)
                    .child(attach)
                    .child(dictate)
                    .child(
                        div()
                            .ml_auto()
                            .mr(t.space_1)
                            .text_size(t.text_xs)
                            .text_color(t.text_faint)
                            .children(self.label),
                    )
                    .child(send),
            )
    }
}

// ---------------------------------------------------------------------------
// Outline
// ---------------------------------------------------------------------------

/// One heading of an [`OutlineList`].
pub struct OutlineItem {
    title: SharedString,
    level: usize,
    current: bool,
    on_click: Option<ClickHandler>,
}

impl OutlineItem {
    /// A heading at `level` (1 = top level).
    pub fn new(title: impl Into<SharedString>, level: usize) -> Self {
        Self { title: title.into(), level: level.max(1), current: false, on_click: None }
    }
    /// Mark it as the heading currently in view.
    pub fn current(mut self, current: bool) -> Self {
        self.current = current;
        self
    }
    /// Called when the row is clicked.
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }
}

/// Table of contents for the "Esquema" tab.
#[derive(IntoElement)]
pub struct OutlineList {
    id: SharedString,
    items: Vec<OutlineItem>,
}

impl OutlineList {
    /// A list of headings.
    pub fn new(items: impl IntoIterator<Item = OutlineItem>) -> Self {
        Self { id: "outline".into(), items: items.into_iter().collect() }
    }
    /// Id prefix, needed only if two lists share a window.
    pub fn id(mut self, id: impl Into<SharedString>) -> Self {
        self.id = id.into();
        self
    }
}

impl RenderOnce for OutlineList {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx).clone();
        let rows = self.items.into_iter().enumerate().map(|(ix, item)| {
            let indent = t.tree_indent * (item.level - 1) as f32;
            let weight = if item.current { FontWeight::MEDIUM } else { FontWeight::NORMAL };
            let room = t.side_panel - px(3.) - t.space_3_5 * 2. - t.space_2 * 2. - indent;
            let whole = crate::navigation::cut(&item.title, t.text_sm, weight, room, window);
            let row = div()
                .id(ElementId::NamedInteger(self.id.clone(), ix as u64))
                .h(t.tree_row)
                .w_full()
                .min_w_0()
                .flex()
                .items_center()
                .pl(t.space_2 + indent)
                .pr(t.space_2)
                .rounded(t.radius_sm)
                .border_l_2()
                .border_color(if item.current { t.accent } else { transparent_black() })
                .text_size(t.text_sm)
                .when(whole, |d| d.tooltip(Tooltip::text(item.title.clone())))
                .overflow_hidden();
            let (row, feel) = if item.current {
                (row.bg(t.accent_soft).text_color(t.text_strong).font_weight(FontWeight::MEDIUM), Feel::none())
            } else {
                (
                    row.text_color(if item.level == 1 { t.text_secondary } else { t.text_muted }),
                    Feel { hover_fg: Some(t.text_strong), ..Feel::neutral(&t) },
                )
            };
            interactive(row, &t, false, Some(item.on_click.unwrap_or_else(noop_handler)), feel)
                .child(div().min_w_0().truncate().child(item.title))
        });
        div().w_full().min_w_0().flex().flex_col().gap(t.space_0_5).children(rows)
    }
}

// ---------------------------------------------------------------------------
// Menu
// ---------------------------------------------------------------------------

/// A clickable row of a [`Menu`].
pub struct MenuItem {
    id: ElementId,
    label: SharedString,
    icon: Option<IconName>,
    shortcut: Option<SharedString>,
    selected: bool,
    checked: bool,
    disabled: bool,
    danger: bool,
    submenu: bool,
    on_click: Option<ClickHandler>,
    on_hover: Option<HoverHandler>,
}

type HoverHandler = Rc<dyn Fn(bool, &mut Window, &mut App)>;

impl MenuItem {
    /// An item with this label (the label doubles as its element id).
    pub fn new(label: impl Into<SharedString>) -> Self {
        let label = label.into();
        Self {
            id: ElementId::Name(label.clone()),
            label,
            icon: None,
            shortcut: None,
            selected: false,
            checked: false,
            disabled: false,
            danger: false,
            submenu: false,
            on_click: None,
            on_hover: None,
        }
    }
    /// Override the element id (when two menus share labels).
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = id.into();
        self
    }
    /// Leading icon.
    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }
    /// Shortcut hint shown at the right, e.g. "Ctrl+D".
    pub fn shortcut(mut self, shortcut: impl Into<SharedString>) -> Self {
        self.shortcut = Some(shortcut.into());
        self
    }
    /// Highlighted by keyboard navigation.
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }
    /// Show a check mark at the right (for radio/toggle entries).
    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }
    /// Dimmed and inert.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// Destructive action, drawn in the danger colour.
    pub fn danger(mut self, danger: bool) -> Self {
        self.danger = danger;
        self
    }
    /// Called when the item is clicked.
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }
    /// Opens a submenu: a chevron at the right instead of a shortcut.
    pub fn submenu(mut self, submenu: bool) -> Self {
        self.submenu = submenu;
        self
    }
    /// Called when the pointer enters (`true`) or leaves (`false`) the row (to open a submenu).
    pub fn on_hover(mut self, f: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_hover = Some(Rc::new(f));
        self
    }
}

/// A thin divider between groups of menu items.
pub struct MenuSeparator;

/// A small non-interactive group heading inside a menu.
pub struct MenuLabel(pub SharedString);

impl MenuLabel {
    /// A group heading.
    pub fn new(text: impl Into<SharedString>) -> Self {
        Self(text.into())
    }
}

/// Any row a [`Menu`] can contain.
pub enum MenuEntry {
    /// A clickable item.
    Item(MenuItem),
    /// A divider.
    Separator,
    /// A group heading.
    Label(SharedString),
}

impl From<MenuItem> for MenuEntry {
    fn from(v: MenuItem) -> Self {
        MenuEntry::Item(v)
    }
}
impl From<MenuSeparator> for MenuEntry {
    fn from(_: MenuSeparator) -> Self {
        MenuEntry::Separator
    }
}
impl From<MenuLabel> for MenuEntry {
    fn from(v: MenuLabel) -> Self {
        MenuEntry::Label(v.0)
    }
}

/// Context menu or dropdown: raised surface with items, separators and labels.
#[derive(IntoElement)]
pub struct Menu {
    entries: Vec<MenuEntry>,
    width: Option<Pixels>,
    animate: Option<ElementId>,
    within: bool,
}

impl Menu {
    /// One that is the end of a popover, which already has the frame.
    pub fn within(mut self) -> Self {
        self.within = true;
        self
    }
    /// An empty menu.
    pub fn new() -> Self {
        Self { entries: Vec::new(), width: None, animate: None, within: false }
    }
    /// Append an item, [`MenuSeparator`] or [`MenuLabel`].
    pub fn entry(mut self, entry: impl Into<MenuEntry>) -> Self {
        self.entries.push(entry.into());
        self
    }
    /// Append several entries.
    pub fn entries(mut self, entries: impl IntoIterator<Item = MenuEntry>) -> Self {
        self.entries.extend(entries);
        self
    }
    /// Fixed width (default: `menu_width`).
    pub fn width(mut self, width: Pixels) -> Self {
        self.width = Some(width);
        self
    }
    /// Pop in on mount (for menus placed in the layout; [`floating`] already pops its content).
    /// `id` must be unique among the siblings of the parent.
    pub fn animated(mut self, id: impl Into<ElementId>) -> Self {
        self.animate = Some(id.into());
        self
    }
}

/// Height of a group heading of a menu: fixed, so the highlight knows where every row is.
fn label_height(t: &Tokens) -> Pixels {
    t.icon_lg + t.space_2
}

/// Top and height of every entry, stacked without gaps from `pad`.
fn stacked(heights: impl IntoIterator<Item = f32>, pad: f32) -> Vec<(f32, f32)> {
    let mut y = pad;
    heights
        .into_iter()
        .map(|h| {
            let at = (y, h);
            y += h;
            at
        })
        .collect()
}

/// Longest a row of a menu waits for the ones above it, in rows: long menus do not trickle in.
const STAGGERED_ROWS: usize = 8;

impl RenderOnce for Menu {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx).clone();
        let base = t.surface_raised;
        let places = stacked(
            self.entries.iter().map(|e| {
                f32::from(match e {
                    MenuEntry::Separator => px(1.) + t.space_1 * 2.,
                    MenuEntry::Label(_) => label_height(&t),
                    MenuEntry::Item(_) => t.tree_row,
                })
            }),
            f32::from(t.space_1),
        );
        // A menu has no id of its own: its highlight goes by its first row, which siblings do not share.
        let first = self.entries.iter().find_map(|e| if let MenuEntry::Item(i) = e { Some(i.id.clone()) } else { None }).unwrap_or_else(|| "menu".into());
        let key = |part: &str| ElementId::from((first.clone(), SharedString::from(format!("menu-{part}"))));
        let state = window.use_keyed_state(key("glide"), cx, |_, _| GlideState::default());
        let chosen = self.entries.iter().position(|e| matches!(e, MenuEntry::Item(i) if i.selected && !i.disabled));
        // The pointer wins over the keyboard's choice while it is on a row that can be used.
        let over = state.read(cx).over.filter(|ix| matches!(self.entries.get(*ix), Some(MenuEntry::Item(i)) if !i.disabled));
        let at = over.or(chosen);
        let danger = matches!(at.and_then(|ix| self.entries.get(ix)), Some(MenuEntry::Item(i)) if i.danger);
        let mark = div().left(t.space_1).right(t.space_1).rounded(t.radius_sm);
        let fill = if danger { t.danger_soft } else { t.surface_raised_hover };
        let mark = glide(key("mark"), &state, &t, at, fill, mark, |ix| places.get(ix).copied(), window, cx);
        let mut rows = Vec::with_capacity(self.entries.len());
        for (ix, entry) in self.entries.into_iter().enumerate() {
            let row = match entry {
                MenuEntry::Separator => div().flex_none().h_px().mx(t.space_1).my(t.space_1).bg(t.border_subtle).into_any_element(),
                MenuEntry::Label(text) => div()
                    .flex_none()
                    .h(label_height(&t))
                    .flex()
                    .items_end()
                    .px(t.space_2)
                    .pb(t.space_0_5)
                    .text_size(t.text_xs)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.text_faint)
                    .child(text)
                    .into_any_element(),
                MenuEntry::Item(item) => {
                    let (fg, icon_fg) = if item.danger { (t.danger_text, t.danger) } else { (t.text, t.text_secondary) };
                    let lit = glided_bool(key(&format!("lit-{ix}")), &t, at == Some(ix), t.motion_hover, 0., window, cx).clamp(0., 1.);
                    // The icon answers to the highlight, so the keyboard moves it too.
                    let live = Live { hover: lit, swing: lit, ..Live::default() };
                    let icon_fg = if item.danger { icon_fg } else { blend(icon_fg, t.text_strong, lit) };
                    let row = div()
                        .id(item.id)
                        .flex_none()
                        .h(t.tree_row)
                        .flex()
                        .items_center()
                        .gap(t.space_2)
                        .px(t.space_2)
                        .rounded(t.radius_sm)
                        .text_size(t.text_sm)
                        .text_color(fg)
                        .children(item.icon.map(|i| lively(Icon::new(i).size(t.icon_md).color(icon_fg), i, live)))
                        .child(div().flex_1().truncate().child(item.label))
                        .children(item.shortcut.filter(|_| t.phone.is_none()).map(|s| div().text_size(t.text_caption).text_color(t.text_faint).child(s)))
                        .children(item.checked.then(|| Icon::new(IconName::Check).size(t.icon_sm).color(t.accent)))
                        .children(item.submenu.then(|| Icon::new(IconName::ChevronRight).size(t.icon_sm).color(icon_fg)));
                    let feel = Feel { active_bg: Some(if item.danger { mix(t.danger, base, 0.22) } else { t.chip }), ..Feel::none() };
                    let state = state.clone();
                    let on_hover = item.on_hover.filter(|_| !item.disabled);
                    interactive(row, &t, item.disabled, Some(item.on_click.unwrap_or_else(noop_handler)), feel)
                        .on_hover(move |on, window, cx| {
                            if let Some(f) = &on_hover {
                                f(*on, window, cx);
                            }
                            state.update(cx, |s, cx| {
                                if *on {
                                    s.over = Some(ix);
                                } else if s.over == Some(ix) {
                                    s.over = None;
                                } else {
                                    return;
                                }
                                cx.notify();
                            })
                        })
                        .into_any_element()
                }
            };
            rows.push(if t.reduce_motion {
                row
            } else {
                stagger(div().flex_none().child(row), key(&format!("in-{ix}")), &t, ix.min(STAGGERED_ROWS), t.motion_fast / 8, t.motion_base).into_any_element()
            });
        }
        let menu = if self.within { div() } else { raised(&t) }
            .relative()
            .w(self.width.unwrap_or(t.menu_width))
            .p(t.space_1)
            .rounded(t.radius_md)
            .flex()
            .flex_col()
            .children(mark)
            .children(rows)
            .id(key("menu"))
            // Its taller rows may not fit in a phone, nor a long list in any window: then it scrolls.
            .when(t.phone.is_some() || px(places.last().map_or(0., |p| p.0 + p.1)) > window.viewport_size().height - t.space_8, |d| {
                let covered = crate::touch::covered(window);
                d.max_h(window.viewport_size().height - covered.top - covered.bottom - t.space_4).overflow_y_scroll()
            });
        match self.animate {
            Some(id) => pop_in(menu, id, &t).into_any_element(),
            None => menu.into_any_element(),
        }
    }
}

// ---------------------------------------------------------------------------
// Popover
// ---------------------------------------------------------------------------

/// Raised container for arbitrary content, with the same surface as a menu.
#[derive(IntoElement)]
pub struct Popover {
    width: Option<Pixels>,
    padding: Option<Pixels>,
    animate: Option<ElementId>,
    children: Vec<AnyElement>,
}

impl Popover {
    /// An empty popover.
    pub fn new() -> Self {
        Self { width: None, padding: None, animate: None, children: Vec::new() }
    }
    /// Fixed width (default: content size).
    pub fn width(mut self, width: Pixels) -> Self {
        self.width = Some(width);
        self
    }
    /// Inner padding (default: 12 px step).
    pub fn padding(mut self, padding: Pixels) -> Self {
        self.padding = Some(padding);
        self
    }
    /// Pop in on mount (for popovers placed in the layout; [`floating`] already pops its content).
    pub fn animated(mut self, id: impl Into<ElementId>) -> Self {
        self.animate = Some(id.into());
        self
    }
}

slots!(Popover);

impl RenderOnce for Popover {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let mut el = raised(t)
            .rounded(t.radius_lg)
            .p(self.padding.unwrap_or(t.space_3))
            .text_size(t.text_sm)
            .text_color(t.text)
            .flex()
            .flex_col()
            .gap(t.space_2);
        if let Some(w) = self.width {
            el = el.w(w);
        }
        let el = el.children(self.children);
        match self.animate {
            Some(id) => pop_in(el, id, t).into_any_element(),
            None => el.into_any_element(),
        }
    }
}

// ---------------------------------------------------------------------------
// Dialog
// ---------------------------------------------------------------------------

/// Visual weight of a [`DialogButton`].
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DialogButtonKind {
    /// Outlined, for cancel and secondary actions.
    Secondary,
    /// Accent fill, for the main action.
    Primary,
    /// Danger fill, for destructive confirmation.
    Danger,
}

/// Button for dialog action rows: a thin wrapper over [`Button`] (the label is its element id).
#[derive(IntoElement)]
pub struct DialogButton {
    label: SharedString,
    kind: DialogButtonKind,
    on_click: Option<ClickHandler>,
}

impl DialogButton {
    /// A secondary button.
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self { label: label.into(), kind: DialogButtonKind::Secondary, on_click: None }
    }
    /// Pick the visual kind.
    pub fn kind(mut self, kind: DialogButtonKind) -> Self {
        self.kind = kind;
        self
    }
    /// Called when the button is clicked.
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(handler(f));
        self
    }
}

impl RenderOnce for DialogButton {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let variant = match self.kind {
            DialogButtonKind::Secondary => ButtonVariant::Secondary,
            DialogButtonKind::Primary => ButtonVariant::Primary,
            DialogButtonKind::Danger => ButtonVariant::Danger,
        };
        let mut b = Button::new(ElementId::Name(self.label.clone()), self.label).variant(variant);
        if let Some(h) = self.on_click {
            b = b.on_click(move |e, w, cx| h(e, w, cx));
        }
        b
    }
}

/// Backdrop plus a centred raised card: title, body slot and an actions row.
/// It fills its (positioned) parent: put it in a `relative` frame, or use
/// `.layer(true)` to defer it above everything inside a full-size root.
#[derive(IntoElement)]
pub struct Dialog {
    title: SharedString,
    subtitle: Option<SharedString>,
    icon: Option<(IconName, bool)>,
    width: Option<Pixels>,
    layer: bool,
    leaving: bool,
    epoch: usize,
    place: Place,
    step: Option<(usize, bool)>,
    on_backdrop: Option<ClickHandler>,
    actions: Vec<AnyElement>,
    banner: Option<(Pixels, AnyElement)>,
    children: Vec<AnyElement>,
}

/// Where a [`Dialog`] goes. On a phone it is always the sheet on the bottom edge.
#[derive(Clone, Copy, PartialEq)]
enum Place {
    /// In the middle, over the dimmed window: only for what has to be answered before going on.
    Center,
    /// A card next to where the pointer was when it opened, as a menu.
    Beside,
    /// A column on the right edge of its parent, this far from its top and bottom; the rest can still be used.
    Side(Pixels, Pixels),
}

/// What a stepped [`Dialog`] remembers between frames: the height its body asks for, the step it opened at.
struct StepSize {
    natural: Option<Pixels>,
    first: usize,
}

impl Dialog {
    /// A dialog with this title.
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            subtitle: None,
            icon: None,
            width: None,
            layer: false,
            leaving: false,
            epoch: 0,
            place: Place::Center,
            step: None,
            on_backdrop: None,
            actions: Vec::new(),
            banner: None,
            children: Vec::new(),
        }
    }
    /// A picture over everything else, from edge to edge and this high; it stays while the steps change. It rounds its own upper corners.
    pub fn banner(mut self, height: Pixels, el: impl IntoElement) -> Self {
        self.banner = Some((height, el.into_any_element()));
        self
    }
    /// A dialog of several steps: changing `n` slides the new contents in (from the right going `forward`,
    /// else from the left), and the body's height glides whenever its contents change size.
    pub fn step(mut self, n: usize, forward: bool) -> Self {
        self.step = Some((n, forward));
        self
    }
    /// Card width (default: `dialog_width`).
    pub fn width(mut self, width: Pixels) -> Self {
        self.width = Some(width);
        self
    }
    /// Explanatory line under the title.
    pub fn subtitle(mut self, text: impl Into<SharedString>) -> Self {
        self.subtitle = Some(text.into());
        self
    }
    /// A tinted icon tile before the title (`danger`: red instead of the accent).
    pub fn icon(mut self, icon: IconName, danger: bool) -> Self {
        self.icon = Some((icon, danger));
        self
    }
    /// As a card next to the pointer, like a menu: nothing is dimmed and a press outside calls
    /// `on_backdrop_click`. For a choice made on something just clicked. It needs `epoch`.
    pub fn beside(mut self) -> Self {
        self.place = Place::Beside;
        self
    }
    /// As a column on the right edge of the (positioned) parent: nothing is dimmed and the rest of the app can
    /// be used. A press outside does nothing: it closes with its buttons (and Escape, if its owner handles it). `top` and `bottom`: what it
    /// leaves free of the parent (the tab strip and the status bar, for the whole window).
    pub fn side(mut self, top: Pixels, bottom: Pixels) -> Self {
        self.place = Place::Side(top, bottom);
        self
    }
    /// Draw above everything else (deferred); the parent must be a full-size root.
    pub fn layer(mut self, layer: bool) -> Self {
        self.layer = layer;
        self
    }
    /// Play the leave animation (backdrop fades out, card sinks) instead of the entrance. Render the
    /// dialog while a [`Presence`] is mounted and pass `!presence.is_open()`.
    pub fn leaving(mut self, leaving: bool) -> Self {
        self.leaving = leaving;
        self
    }
    /// Animation epoch (`Presence::epoch`): changing it replays the entrance.
    pub fn epoch(mut self, epoch: usize) -> Self {
        self.epoch = epoch;
        self
    }
    /// Add a button (or any element) to the actions row, left to right.
    pub fn action(mut self, action: impl IntoElement) -> Self {
        self.actions.push(action.into_any_element());
        self
    }
    /// Called when the dimmed backdrop (outside the card) is clicked.
    pub fn on_backdrop_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_backdrop = Some(handler(f));
        self
    }
}

slots!(Dialog);

/// Windows that drew a modal surface (a [`Dialog`] or a sheet) in their last frame. Tooltips read it.
#[derive(Default)]
struct ModalWindows(std::collections::HashSet<gpui::WindowId>);
impl gpui::Global for ModalWindows {}

/// Say that a modal surface covers this window in the frame being drawn: tooltips are hidden while it
/// does. GPUI checks a shown tooltip against its element's bounds, not against what covers it, so a
/// tooltip from under a dialog's backdrop would otherwise stay on top until the mouse leaves that
/// element. [`Dialog`] calls this itself; call it from any other full-window modal (a sheet). The mark
/// lasts until the next frame, when the modal marks it again while it is still drawn.
pub fn mark_modal(window: &mut Window, cx: &mut App) {
    let id = window.window_handle().window_id();
    if cx.default_global::<ModalWindows>().0.insert(id) {
        window.on_next_frame(move |_, cx| {
            cx.default_global::<ModalWindows>().0.remove(&id);
        });
    }
}

/// Whether a modal surface covers this window (see [`mark_modal`]).
pub fn modal_shown(window: &Window, cx: &App) -> bool {
    cx.try_global::<ModalWindows>().is_some_and(|m| m.0.contains(&window.window_handle().window_id()))
}

impl RenderOnce for Dialog {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx).clone();
        let place = if t.phone.is_some() { Place::Center } else { self.place };
        if place == Place::Center {
            mark_modal(window, cx);
        }
        let outside = self.on_backdrop.clone();
        // `occlude` keeps hover and clicks from reaching whatever sits under the backdrop; the
        // card occludes too, so a click on it never reaches the backdrop handler.
        let mut backdrop = div()
            .id("dialog-backdrop")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .flex()
            .map(|d| if t.phone.is_some() { d.items_end() } else { d.items_center() })
            .justify_center()
            .bg(t.backdrop)
            // In what the keyboard on the screen (and, on a phone, the system) leaves.
            .map(|d| {
                let covered = crate::touch::covered(window);
                if t.phone.is_some() { d.pt(covered.top).pb(crate::touch::keyboard_height(window)) } else { d.pb(crate::touch::keyboard_height(window)) }
            });
        if let (Some(h), false) = (self.on_backdrop, self.leaving) {
            backdrop = backdrop.on_click(move |e, w, cx| h(e, w, cx));
        }
        let step = self.step.map(|(n, forward)| {
            let size = window.use_keyed_state("dialog-step-size", cx, |_, _| StepSize { natural: None, first: n });
            let (natural, first) = (size.read(cx).natural, size.read(cx).first);
            let height = natural.map(|h| px(glided("dialog-step-h", &t, f32::from(h), t.motion_slow, 0., window, cx)));
            // The first step comes in with the card.
            ((n != first).then_some((n, forward)), size, height)
        });
        let stepped = step.is_some();
        let bare = self.title.is_empty() && self.icon.is_none();
        let contents = div()
            .flex()
            .flex_col()
            .min_h_0()
            .gap(t.space_3)
            .children((!bare).then(|| {
                let heading = div()
                    .flex()
                    .flex_col()
                    .gap(t.space_1)
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .font_family(if self.icon.is_some() { t.title_family() } else { t.sans.clone() })
                            .text_size(t.text_xl)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text_strong)
                            .child(self.title),
                    )
                    .children(self.subtitle.map(|s| {
                        div().text_size(t.text_md).line_height(relative(t.line_relaxed)).text_color(t.text_muted).child(s)
                    }));
                match self.icon {
                    Some((icon, danger)) => div()
                        .flex()
                        .items_start()
                        .gap(t.space_3)
                        .child(
                            div()
                                .flex()
                                .flex_none()
                                .items_center()
                                .justify_center()
                                .size(px(38.))
                                .rounded(t.radius_md)
                                .bg(if danger { t.danger_soft } else { t.accent_soft })
                                .child(Icon::new(icon).size(t.icon_xl).color(if danger { t.danger } else { t.accent_text })),
                        )
                        .child(heading)
                        .into_any_element(),
                    // In a row: in the column its `flex_1` would take height from the body.
                    None => div().flex().flex_none().child(heading).into_any_element(),
                }
            }))
            .child(
                // The body scrolls when the card would not fit the window (the card is capped at 90 % of
                // it; title and actions stay put). GPUI pitfall: a scrolling column whose only child is
                // `flex_none`, or nothing overflows.
                div()
                    .id("dialog-body")
                    .flex()
                    .flex_col()
                    .map(|d| match step.as_ref().and_then(|s| s.2) {
                        Some(h) => d.flex_initial().h(h),
                        None => d.flex_1(),
                    })
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_none()
                            .gap(t.space_2)
                            .text_size(t.text_md)
                            .line_height(relative(t.line_relaxed))
                            .text_color(t.text_secondary)
                            .relative()
                            .children(self.children)
                            .children(step.as_ref().map(|(_, size, _)| {
                                let size = size.clone();
                                canvas(
                                    move |b, window, cx| {
                                        if size.read(cx).natural != Some(b.size.height) {
                                            size.update(cx, |s, _| s.natural = Some(b.size.height));
                                            window.request_animation_frame();
                                        }
                                    },
                                    |_, _, _, _| (),
                                )
                                .absolute()
                                .top_0()
                                .left_0()
                                .size_full()
                            })),
                    ),
            )
            .child(div().flex().flex_none().when(t.phone.is_some(), |d| d.flex_wrap()).justify_end().gap(t.space_2).pt(t.space_2).children(self.actions));
        let contents = match step.and_then(|s| s.0) {
            Some((n, forward)) => {
                let edge = if forward { Edge::Right } else { Edge::Left };
                slide_in(contents, replay_id("dialog-step-in", n), &t, edge, t.space_4, t.motion_slow).into_any_element()
            }
            None => contents.into_any_element(),
        };
        let contents = match self.banner {
            // It stays while the steps slide under it.
            Some((h, el)) => div()
                .flex()
                .flex_col()
                .min_h_0()
                .gap(t.space_5)
                .child(div().relative().flex_none().h(h).mt(-t.space_5).mx(-t.space_5).overflow_hidden().child(el))
                .child(contents)
                .into_any_element(),
            None => contents,
        };
        if place != Place::Center {
            let card = raised(&t).id("dialog-card").occlude().flex().flex_col().when(stepped, |d| d.overflow_hidden()).text_color(t.text).child(contents);
            let view = window.viewport_size();
            let Place::Side(top, bottom) = place else {
                // Where the pointer was: it stays there while the pointer moves.
                let at = *window.use_keyed_state(replay_id("dialog-at", self.epoch), cx, |window, _| window.mouse_position()).read(cx);
                let card = card.p(t.space_4).rounded(t.radius_lg).w(self.width.unwrap_or(px(360.)).min(view.width * 0.94)).max_h(view.height * 0.8);
                let card = if self.leaving {
                    leave(card, replay_id("dialog-card-out", self.epoch), &t, Edge::Bottom, px(6.)).into_any_element()
                } else {
                    let card = card.when_some(outside, |d, h| d.on_mouse_down_out(move |_, w, cx| h(&ClickEvent::default(), w, cx)));
                    pop_in(card, replay_id("dialog-card-in", self.epoch), &t).into_any_element()
                };
                return deferred(gpui::anchored().position(at).snap_to_window_with_margin(px(8.)).child(card)).with_priority(2).into_any_element();
            };
            let card = card.size_full().p(t.space_5).rounded(t.radius_lg);
            let card = if self.leaving {
                leave(card, replay_id("dialog-card-out", self.epoch), &t, Edge::Right, px(24.)).into_any_element()
            } else {
                slide_in(card, replay_id("dialog-card-in", self.epoch), &t, Edge::Right, px(24.), t.motion_slow).into_any_element()
            };
            // The frame does not occlude: only the column takes the mouse.
            let el = div()
                .absolute()
                .top(top)
                .right(t.space_2)
                .bottom(bottom)
                .w(self.width.unwrap_or(t.dialog_width))
                .max_w(relative(0.94))
                .child(card);
            return if self.layer { deferred(el).with_priority(1).into_any_element() } else { el.into_any_element() };
        }
        let card = raised(&t)
            .id("dialog-card")
            .occlude()
            .max_h(relative(0.9))
            .p(t.space_5)
            .map(|d| match t.phone {
                // On the bottom edge (or the keyboard), where the thumb is.
                Some(_) => d.w_full().rounded_t(px(22.)).pb(t.space_5 + crate::touch::home_bar(window)),
                None => d.w(self.width.unwrap_or(t.dialog_width)).max_w(relative(0.94)).rounded(t.radius_lg),
            })
            .flex()
            .flex_col()
            .when(stepped, |d| d.overflow_hidden())
            .text_color(t.text)
            .child(contents);
        // Entrance: backdrop fades, card pops. Leave: backdrop fades out (opacity only, so its
        // `absolute` positioning survives), card sinks.
        let el = if self.leaving {
            let fade = replay_id("dialog-out", self.epoch);
            let card = leave(card, replay_id("dialog-card-out", self.epoch), &t, Edge::Bottom, px(6.));
            backdrop
                .child(card)
                .with_animation(fade, anim(&t, t.motion_base, t.ease_in), |e, v| e.opacity(1. - v))
                .into_any_element()
        } else {
            let card = pop_in(card, replay_id("dialog-card-in", self.epoch), &t);
            fade_in(backdrop.child(card), replay_id("dialog-in", self.epoch), &t).into_any_element()
        };
        match (self.layer, t.phone) {
            // A phone's sheet goes over the whole screen, also when a part of it shows it (the bars stay under).
            (true, Some(_)) => {
                let all = div().relative().w(window.viewport_size().width).h(window.viewport_size().height).child(el);
                deferred(gpui::anchored().position(gpui::point(px(0.), px(0.))).child(all)).with_priority(2).into_any_element()
            }
            (true, None) => deferred(el).with_priority(2).into_any_element(),
            _ => el,
        }
    }
}

/// Ready-made confirmation dialog: title, message, cancel and confirm buttons.
#[derive(IntoElement)]
pub struct ConfirmDialog {
    title: SharedString,
    message: SharedString,
    confirm_label: SharedString,
    cancel_label: SharedString,
    danger: bool,
    layer: bool,
    leaving: bool,
    epoch: usize,
    on_confirm: Option<ClickHandler>,
    on_cancel: Option<ClickHandler>,
}

impl ConfirmDialog {
    /// A confirmation with a title and a message; buttons read "Aceptar" / "Cancelar".
    pub fn new(title: impl Into<SharedString>, message: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            message: message.into(),
            confirm_label: folio_i18n::tr!("ui-dialog-confirm").into(),
            cancel_label: folio_i18n::tr!("common-cancel").into(),
            danger: false,
            layer: false,
            leaving: false,
            epoch: 0,
            on_confirm: None,
            on_cancel: None,
        }
    }
    /// Label of the confirm button.
    pub fn confirm_label(mut self, label: impl Into<SharedString>) -> Self {
        self.confirm_label = label.into();
        self
    }
    /// Label of the cancel button.
    pub fn cancel_label(mut self, label: impl Into<SharedString>) -> Self {
        self.cancel_label = label.into();
        self
    }
    /// Draw the confirm button in the danger colour.
    pub fn danger(mut self, danger: bool) -> Self {
        self.danger = danger;
        self
    }
    /// Draw above everything else; see [`Dialog::layer`].
    pub fn layer(mut self, layer: bool) -> Self {
        self.layer = layer;
        self
    }
    /// Play the leave animation; see [`Dialog::leaving`].
    pub fn leaving(mut self, leaving: bool) -> Self {
        self.leaving = leaving;
        self
    }
    /// Animation epoch; see [`Dialog::epoch`].
    pub fn epoch(mut self, epoch: usize) -> Self {
        self.epoch = epoch;
        self
    }
    /// Called when the confirm button is clicked.
    pub fn on_confirm(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_confirm = Some(Rc::new(f));
        self
    }
    /// Called when cancel is clicked or the backdrop is clicked.
    pub fn on_cancel(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_cancel = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for ConfirmDialog {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let mut cancel = DialogButton::new(self.cancel_label);
        let mut confirm = DialogButton::new(self.confirm_label)
            .kind(if self.danger { DialogButtonKind::Danger } else { DialogButtonKind::Primary });
        let mut dialog = Dialog::new(self.title).layer(self.layer).leaving(self.leaving).epoch(self.epoch);
        if let Some(h) = self.on_cancel {
            let (h1, h2) = (h.clone(), h);
            cancel = cancel.on_click(move |e, w, cx| h1(e, w, cx));
            dialog = dialog.on_backdrop_click(move |e, w, cx| h2(e, w, cx));
        }
        if let Some(h) = self.on_confirm {
            confirm = confirm.on_click(move |e, w, cx| h(e, w, cx));
        }
        dialog.child(self.message).action(cancel).action(confirm)
    }
}

// ---------------------------------------------------------------------------
// Toast
// ---------------------------------------------------------------------------

/// Colour family of a [`Toast`].
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ToastTone {
    /// Informational.
    Neutral,
    /// Something worked.
    Success,
    /// Something failed.
    Danger,
}

/// A short notification: icon, message, optional action and dismiss button.
#[derive(IntoElement)]
pub struct Toast {
    message: SharedString,
    id: Option<ElementId>,
    leaving: bool,
    epoch: usize,
    tone: ToastTone,
    icon: Option<IconName>,
    action: Option<SharedString>,
    on_action: Option<ClickHandler>,
    on_dismiss: Option<ClickHandler>,
    below: Option<AnyElement>,
}

impl Toast {
    /// A neutral toast with this message.
    pub fn new(message: impl Into<SharedString>) -> Self {
        Self {
            message: message.into(),
            id: None,
            leaving: false,
            epoch: 0,
            tone: ToastTone::Neutral,
            icon: None,
            action: None,
            on_action: None,
            on_dismiss: None,
            below: None,
        }
    }
    /// Something under the message (a row of choices, e.g. the type of a bookmark just added).
    pub fn below(mut self, e: impl IntoElement) -> Self {
        self.below = Some(e.into_any_element());
        self
    }
    /// Stable id for the toast (default: derived from the message); needed when two toasts share text.
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }
    /// Play the leave animation (slides back out) instead of the entrance; render the toast
    /// while a [`Presence`] is mounted and pass `!presence.is_open()`.
    pub fn leaving(mut self, leaving: bool) -> Self {
        self.leaving = leaving;
        self
    }
    /// Animation epoch (`Presence::epoch`): changing it replays the entrance.
    pub fn epoch(mut self, epoch: usize) -> Self {
        self.epoch = epoch;
        self
    }
    /// Pick the tone (also selects the default icon).
    pub fn tone(mut self, tone: ToastTone) -> Self {
        self.tone = tone;
        self
    }
    /// Override the icon.
    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }
    /// Label of the inline action, e.g. "Deshacer".
    pub fn action(mut self, label: impl Into<SharedString>) -> Self {
        self.action = Some(label.into());
        self
    }
    /// Called when the action is clicked.
    pub fn on_action(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_action = Some(Rc::new(f));
        self
    }
    /// Show a close button and call this when it is clicked.
    pub fn on_dismiss(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_dismiss = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Toast {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx).clone();
        let (bg, border, fg, icon_fg, default_icon) = match self.tone {
            ToastTone::Neutral => (t.surface_raised, t.border, t.text, t.text_secondary, IconName::Info),
            ToastTone::Success => (t.surface_raised, t.border, t.text, t.success, IconName::CircleCheck),
            ToastTone::Danger => (t.danger_soft, t.danger_border, t.danger_text, t.danger, IconName::TriangleAlert),
        };
        let danger = self.tone == ToastTone::Danger;
        let key: SharedString = match &self.id {
            Some(ElementId::Name(n)) => n.clone(),
            _ => self.message.clone(),
        };
        let action = self.action.map(|label| {
            let feel = if danger {
                Feel::bg(mix(t.danger, bg, 0.14), mix(t.danger, bg, 0.24))
            } else {
                Feel::bg(t.surface_raised_hover, t.chip)
            };
            let a = div()
                .id(ElementId::Name(SharedString::from(format!("toast-action-{label}"))))
                .flex_none()
                .px(t.space_2)
                .h(t.control_sm)
                .flex()
                .items_center()
                .rounded(t.radius_sm)
                .text_size(t.text_sm)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if danger { t.danger_text } else { t.accent_text });
            alive(a, &t, false, Some(self.on_action.unwrap_or_else(noop_handler)), feel, window, cx).0.child(label)
        });
        let dismiss = self.on_dismiss.map(|h| {
            IconButton::new(ElementId::Name(SharedString::from(format!("toast-dismiss-{key}"))), IconName::X).sm().on_click(move |e, w, cx| h(e, w, cx))
        });
        let toast = div()
            // A click on a toast (its «Deshacer» included) must not reach what is under it.
            .occlude()
            .w(t.toast_width)
            .flex()
            .items_center()
            .gap(t.space_2_5)
            .py(t.space_2_5)
            .pl(t.space_3_5)
            .pr(t.space_2_5)
            .rounded(t.radius_md)
            .bg(bg)
            .border_1()
            .border_color(border)
            .shadow(t.shadow_raised())
            .child(Icon::new(self.icon.unwrap_or(default_icon)).size(t.icon_md).color(icon_fg))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(t.text_sm)
                    .line_height(relative(t.line_normal))
                    .text_color(fg)
                    .child(self.message),
            )
            .children(action)
            .children(dismiss);
        // what goes under the message takes the toast's whole width
        let toast = match self.below {
            Some(b) => toast.flex_wrap().child(div().w_full().child(b)),
            None => toast,
        };
        if self.leaving {
            let id = replay_id(format!("toast-out-{key}"), self.epoch);
            leave(toast, id, &t, Edge::Right, px(24.)).into_any_element()
        } else {
            let id = replay_id(format!("toast-in-{key}"), self.epoch);
            slide_in(toast, id, &t, Edge::Right, px(24.), t.motion_slow).into_any_element()
        }
    }
}

/// Vertical stack of toasts; with `.floating(true)` it pins itself to the
/// bottom-right of its positioned parent.
#[derive(IntoElement)]
pub struct ToastStack {
    floating: bool,
    children: Vec<AnyElement>,
}

impl ToastStack {
    /// An empty stack.
    pub fn new() -> Self {
        Self { floating: false, children: Vec::new() }
    }
    /// Pin to the bottom-right corner of the parent.
    pub fn floating(mut self, floating: bool) -> Self {
        self.floating = floating;
        self
    }
}

slots!(ToastStack);

impl RenderOnce for ToastStack {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let el = div().flex().flex_col().items_end().gap(t.space_2).children(self.children);
        if self.floating { el.absolute().right(t.space_4).bottom(t.space_4) } else { el }
    }
}

// ---------------------------------------------------------------------------
// Command palette
// ---------------------------------------------------------------------------

/// One result row of the [`CommandPalette`].
pub struct PaletteItem {
    icon: IconName,
    /// Shown instead of the icon (a page's own emoji).
    emoji: Option<SharedString>,
    title: SharedString,
    detail: Option<SharedString>,
    /// Byte ranges of `detail` drawn stronger (search hits).
    detail_hits: Vec<std::ops::Range<usize>>,
    shortcut: Option<SharedString>,
    /// Heading drawn above the row (the first result of a group).
    section: Option<SharedString>,
    selected: bool,
    on_click: Option<ClickHandler>,
}

impl PaletteItem {
    /// A result with an icon and a title.
    pub fn new(icon: IconName, title: impl Into<SharedString>) -> Self {
        Self { icon, emoji: None, title: title.into(), detail: None, detail_hits: Vec::new(), shortcut: None, section: None, selected: false, on_click: None }
    }
    /// The page's own icon (an emoji), shown instead of the icon.
    pub fn emoji(mut self, emoji: Option<SharedString>) -> Self {
        self.emoji = emoji.filter(|e| !e.trim().is_empty());
        self
    }
    /// Secondary text (path, notebook) after the title.
    pub fn detail(mut self, detail: impl Into<SharedString>) -> Self {
        self.detail = Some(detail.into());
        self
    }
    /// Secondary text with some ranges (bytes) emphasised: the words a search matched.
    pub fn detail_hits(mut self, detail: impl Into<SharedString>, hits: Vec<std::ops::Range<usize>>) -> Self {
        let d: SharedString = detail.into();
        self.detail_hits = hits.into_iter().filter(|r| r.start < r.end && r.end <= d.len() && d.is_char_boundary(r.start) && d.is_char_boundary(r.end)).collect();
        self.detail = Some(d);
        self
    }
    /// A small heading above this row, to start a group of results.
    pub fn section(mut self, label: impl Into<SharedString>) -> Self {
        self.section = Some(label.into());
        self
    }
    /// Shortcut hint chip at the right.
    pub fn shortcut(mut self, shortcut: impl Into<SharedString>) -> Self {
        self.shortcut = Some(shortcut.into());
        self
    }
    /// Highlight as the active result.
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }
    /// Called when the row is clicked.
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }
}

/// Centred raised panel with a search row and a list of results. Visual only.
#[derive(IntoElement)]
pub struct CommandPalette {
    placeholder: SharedString,
    query: Option<SharedString>,
    items: Vec<PaletteItem>,
    footer: Option<SharedString>,
    width: Option<Pixels>,
    animate: Option<ElementId>,
    input: Option<AnyElement>,
    message: Option<SharedString>,
}

impl CommandPalette {
    /// A palette showing this placeholder while the query is empty.
    pub fn new(placeholder: impl Into<SharedString>) -> Self {
        Self { placeholder: placeholder.into(), query: None, items: Vec::new(), footer: None, width: None, animate: Some("command-palette".into()), input: None, message: None }
    }
    /// A live input element (for example a text editor) shown in the search row instead of the static query text.
    pub fn input(mut self, input: impl IntoElement) -> Self {
        self.input = Some(input.into_any_element());
        self
    }
    /// Faint line in the results area (hint, No results).
    pub fn message(mut self, message: impl Into<SharedString>) -> Self {
        self.message = Some(message.into());
        self
    }
    /// The text typed so far (replaces the placeholder).
    pub fn query(mut self, query: impl Into<SharedString>) -> Self {
        self.query = Some(query.into());
        self
    }
    /// Append a result row.
    pub fn item(mut self, item: PaletteItem) -> Self {
        self.items.push(item);
        self
    }
    /// Faint hint line under the results, e.g. keyboard instructions.
    pub fn footer(mut self, footer: impl Into<SharedString>) -> Self {
        self.footer = Some(footer.into());
        self
    }
    /// Fixed width (default: `palette_width`).
    pub fn width(mut self, width: Pixels) -> Self {
        self.width = Some(width);
        self
    }
    /// Id of the entrance animation (it pops in on mount); change it to replay. Default: "command-palette".
    pub fn animated(mut self, id: impl Into<ElementId>) -> Self {
        self.animate = Some(id.into());
        self
    }
    /// Show without the entrance animation.
    pub fn still(mut self) -> Self {
        self.animate = None;
        self
    }
}

impl RenderOnce for CommandPalette {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx).clone();
        let query = self.query.filter(|q| !q.is_empty());
        let (row_h, head_h) = (t.control_lg + t.space_1, label_height(&t));
        // The chosen result is one mark that slides with the arrows. A message over the list has no known
        // height, so with one the row paints itself.
        let state = window.use_keyed_state("palette-glide", cx, |_, _| GlideState::default());
        let slides = self.message.is_none();
        let mut places = Vec::with_capacity(self.items.len());
        let mut y = f32::from(t.space_1_5);
        for item in &self.items {
            if item.section.is_some() {
                y += f32::from(head_h + t.space_0_5);
            }
            places.push((y, f32::from(row_h)));
            y += f32::from(row_h + t.space_0_5);
        }
        let chosen = self.items.iter().position(|i| i.selected).filter(|_| slides);
        let mark = div().left(t.space_1_5).right(t.space_1_5).rounded(t.radius_md);
        let mark = glide("palette-mark".into(), &state, &t, chosen, t.accent_soft, mark, |ix| places.get(ix).copied(), window, cx);
        let rows = self.items.into_iter().enumerate().map(|(ix, mut item)| {
            let section = item.section.take();
            let row = div()
                .id(("palette-item", ix))
                .flex_none()
                .h(row_h)
                .flex()
                .items_center()
                .gap(t.space_3)
                .px(t.space_3)
                .rounded(t.radius_md)
                .child(match item.emoji.take() {
                    Some(e) => div()
                        .flex_none()
                        .w(t.icon_md)
                        .flex()
                        .justify_center()
                        .text_size(t.text_md)
                        .child(crate::Glyph::new(e).size(t.icon_md))
                        .into_any_element(),
                    None => Icon::new(item.icon)
                        .size(t.icon_md)
                        .color(if item.selected { t.accent } else { t.text_secondary })
                        .into_any_element(),
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_baseline()
                        .gap(t.space_2)
                        .child(
                            div()
                                .flex_none()
                                .text_size(t.text_md)
                                .text_color(t.text_strong)
                                .child(item.title),
                        )
                        .children(item.detail.map(|d| {
                            let hit = gpui::HighlightStyle { color: Some(t.text_strong), font_weight: Some(FontWeight::SEMIBOLD), ..Default::default() };
                            let text = gpui::StyledText::new(d).with_highlights(item.detail_hits.into_iter().map(|r| (r, hit)));
                            div().min_w_0().truncate().text_size(t.text_xs).text_color(t.text_faint).child(text)
                        })),
                )
                .children(item.shortcut.map(Kbd::new));
            let (row, feel) = if item.selected {
                (row.when(!slides, |d| d.bg(t.accent_soft)), Feel { active_bg: Some(t.accent_highlight), ..Feel::none() })
            } else {
                (row, Feel::bg(t.surface_raised_hover, t.chip))
            };
            let row = interactive(row, &t, false, Some(item.on_click.unwrap_or_else(noop_handler)), feel);
            match section {
                Some(label) => div()
                    .flex()
                    .flex_col()
                    .gap(t.space_0_5)
                    .child(div().flex_none().h(head_h).flex().items_end().px(t.space_3).pb(t.space_0_5).text_size(t.text_xs).text_color(t.text_faint).child(label))
                    .child(row)
                    .into_any_element(),
                None => row.into_any_element(),
            }
        });
        let palette = raised(&t)
            .w(self.width.unwrap_or(t.palette_width))
            .rounded(t.radius_lg)
            .overflow_hidden()
            .flex()
            .flex_col()
            .text_color(t.text)
            .child(
                div()
                    .h(t.control_lg + t.space_4)
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(t.space_3)
                    .px(t.space_4)
                    .border_b_1()
                    .border_color(t.border_subtle)
                    .child(Icon::new(IconName::Search).size(t.icon_lg).color(t.text_muted))
                    .child(match (self.input, query) {
                        (Some(input), _) => div().flex_1().min_w_0().text_size(t.text_xl).text_color(t.text_strong).child(input),
                        (None, Some(q)) => div().text_size(t.text_xl).text_color(t.text_strong).child(q),
                        (None, None) => div().text_size(t.text_xl).text_color(t.text_faint).child(self.placeholder),
                    }),
            )
            .child(
                div()
                    .relative()
                    .p(t.space_1_5)
                    .flex()
                    .flex_col()
                    .gap(t.space_0_5)
                    .children(mark)
                    .children(self.message.map(|m| {
                        div().px(t.space_3).py(t.space_2).text_size(t.text_md).text_color(t.text_faint).child(m)
                    }))
                    .children(rows),
            )
            .children(self.footer.map(|f| {
                div()
                    .px(t.space_4)
                    .py(t.space_2)
                    .border_t_1()
                    .border_color(t.border_subtle)
                    .text_size(t.text_xs)
                    .text_color(t.text_faint)
                    .child(f)
            }));
        match self.animate {
            Some(id) => pop_in(palette, id, &t).into_any_element(),
            None => palette.into_any_element(),
        }
    }
}

// ---------------------------------------------------------------------------
// Gallery
// ---------------------------------------------------------------------------

struct Demo {
    menu: Option<Point<Pixels>>,
    popover: Option<Point<Pixels>>,
    panel_open: bool,
    last: SharedString,
}

fn group(t: &Tokens, title: &str, content: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(t.space_3)
        .child(div().text_size(t.text_xs).font_weight(FontWeight::SEMIBOLD).text_color(t.text_faint).child(title.to_string()))
        .child(content)
}

fn caption(t: &Tokens, text: &str) -> Div {
    div().text_size(t.text_xs).text_color(t.text_faint).child(text.to_string())
}

/// A bordered frame (on the content background) for components that normally float.
fn frame(t: &Tokens) -> Div {
    div().p(t.space_4).rounded(t.radius_lg).border_1().border_color(t.border_subtle).bg(t.bg_content)
}

fn demo_menu(t: &Tokens) -> Menu {
    let _ = t;
    Menu::new()
        .entry(MenuLabel::new("Página"))
        .entry(MenuItem::new("Renombrar").icon(IconName::Pencil).shortcut("F2"))
        .entry(MenuItem::new("Duplicar").icon(IconName::Copy).shortcut("Ctrl+D").selected(true))
        .entry(MenuItem::new("Fijar arriba").icon(IconName::Pin))
        .entry(MenuItem::new("Mover a…").icon(IconName::Folder).disabled(true))
        .entry(MenuSeparator)
        .entry(MenuItem::new("Mover a la papelera").icon(IconName::Trash2).shortcut("Supr").danger(true))
}

/// Everything this module offers, laid out for the gallery.
pub fn gallery(window: &mut Window, cx: &mut App) -> AnyElement {
    let t = tokens(cx).clone();
    let demo = window.use_keyed_state("overlays-demo", cx, |_, _| Demo { menu: None, popover: None, panel_open: true, last: "—".into() });
    let noop = |_: &ClickEvent, _: &mut Window, _: &mut App| {};
    let panel_h = t.side_panel_width * 1.85;

    // --- Side panels -------------------------------------------------------
    let chat_panel = SidePanel::new()
        .id("gallery-panel-chat")
        .header(PanelHeader::new("Quill").on_close(noop))
        .child(ChatBubble::new("¿Qué falta para cerrar la fase 0?"))
        .child(
            ChatReply::new("Según esta nota y «Notas de reunión, 9 dic», quedan tres cosas:")
                .point(ChatPoint::new(
                    IconName::CircleCheck,
                    "Pasada manual",
                    "Probar atajos, papelera y búsqueda en la ventana real.",
                ))
                .point(ChatPoint::new(
                    IconName::Mic,
                    "Audio del sistema",
                    "Validar la captura con sonido real de una reunión.",
                ))
                .point(ChatPoint::new(IconName::Zap, "Primer fotograma", "Baja a 19 ms; el objetivo son 12 ms."))
                .footer(IconName::FileText, "2 notas consultadas · modelo local"),
        )
        .footer(ChatComposer::new("Pregunta sobre tus notas…").label("Local").on_send(noop));

    let outline_panel = SidePanel::new()
        .id("gallery-panel-outline")
        .header(PanelHeader::new("Esquema").on_close(noop))
        .child(OutlineList::new([
            OutlineItem::new("Fase 0: cimientos", 1),
            OutlineItem::new("Objetivos", 2),
            OutlineItem::new("Pasada manual", 2).current(true),
            OutlineItem::new("Audio del sistema", 2),
            OutlineItem::new("Rendimiento", 1),
            OutlineItem::new("Primer fotograma", 2),
            OutlineItem::new("Memoria en reposo", 3),
            OutlineItem::new("Próximos pasos", 1),
        ]));

    let panel_open = demo.read(cx).panel_open;
    let toggle = {
        let d = demo.clone();
        Button::new("demo-toggle-panel", if panel_open { "Cerrar panel" } else { "Abrir panel" }).on_click(move |_, _, cx| {
            d.update(cx, |d, cx| {
                d.panel_open = !d.panel_open;
                cx.notify();
            })
        })
    };
    let slide_panel = SidePanel::new()
        .id("gallery-panel-slide")
        .animate_width("gallery-panel-slide-width", panel_open)
        .header(PanelHeader::new("Quill"))
        .child(ChatBubble::new("El panel se desliza sin recolocar su contenido."));
    let slide_demo = div().flex().gap(t.space_4).items_start().child(toggle).child(
        div().h(t.side_panel_width).w(t.side_panel_width).flex().justify_end().rounded(t.radius_sm).overflow_hidden().border_1().border_color(t.border_subtle).child(slide_panel),
    );

    let panels = div().flex().gap(t.space_6).items_start().children([
        div().h(panel_h).flex().flex_col().gap(t.space_2).child(caption(&t, "Quill: conversación")).child(
            div().flex_1().min_h_0().rounded(t.radius_sm).overflow_hidden().border_1().border_color(t.border_subtle).child(chat_panel),
        ),
        div().h(panel_h).flex().flex_col().gap(t.space_2).child(caption(&t, "Esquema: tabla de contenidos")).child(
            div().flex_1().min_h_0().rounded(t.radius_sm).overflow_hidden().border_1().border_color(t.border_subtle).child(outline_panel),
        ),
    ]);

    let chat_parts = div()
        .flex()
        .flex_col()
        .gap(t.space_4)
        .child(
            div().w(t.side_panel_width).bg(t.bg_chrome).p(t.space_3_5).flex().flex_col().gap(t.space_3).rounded(t.radius_lg)
                .child(caption(&t, "Barra del panel con «Esquema» abierto y aviso en «Enlaces»"))
                .child(
                    div().h(px(220.)).flex().child(
                        PanelRail::new([
                            RailItem::new(IconName::Quill, "Quill"),
                            RailItem::new(IconName::List, "Esquema"),
                            RailItem::new(IconName::History, "Historial"),
                            RailItem::new(IconName::Link, "Enlaces").dot(true),
                            RailItem::new(IconName::GitBranch, "Grafo"),
                        ])
                        .active(Some(1))
                        .separate_after(0)
                        .on_select(|_, _, _| {}),
                    ),
                )
                .child(caption(&t, "Compositor sin texto, envío inactivo"))
                .child(ChatComposer::new("Pregunta sobre tus notas…").label("Local").can_send(false)),
        );

    // --- Menus and popover -------------------------------------------------
    let st = demo.clone();
    let st2 = demo.clone();
    let open_menu = Button::new("demo-open-menu", "Abrir menú flotante").icon(IconName::Ellipsis).on_click(
        move |e, _, cx| {
            let p = e.position();
            st.update(cx, |d, cx| {
                d.menu = Some(p);
                cx.notify();
            });
        },
    );
    let open_popover = Button::new("demo-open-popover", "Abrir popover flotante").icon(IconName::Info).on_click(
        move |e, _, cx| {
            let p = e.position();
            st2.update(cx, |d, cx| {
                d.popover = Some(p);
                cx.notify();
            });
        },
    );

    let (menu_pos, pop_pos, last) = {
        let d = demo.read(cx);
        (d.menu, d.popover, d.last.clone())
    };
    let mut layers: Vec<AnyElement> = Vec::new();
    if let Some(pos) = menu_pos {
        let pick = |label: &'static str| {
            let d = demo.clone();
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                d.update(cx, |d, cx| {
                    d.menu = None;
                    d.last = label.into();
                    cx.notify();
                })
            }
        };
        let close = {
            let d = demo.clone();
            move |_: &mut Window, cx: &mut App| {
                d.update(cx, |d, cx| {
                    d.menu = None;
                    cx.notify();
                })
            }
        };
        let menu = Menu::new()
            .entry(MenuItem::new("Abrir").id("m-open").icon(IconName::FileText).on_click(pick("Abrir")))
            .entry(MenuItem::new("Copiar enlace").id("m-copy").icon(IconName::Link).on_click(pick("Copiar enlace")))
            .entry(MenuSeparator)
            .entry(MenuItem::new("Eliminar").id("m-del").icon(IconName::Trash2).danger(true).on_click(pick("Eliminar")));
        layers.push(floating(pos, menu, close, cx));
    }
    if let Some(pos) = pop_pos {
        let close = {
            let d = demo.clone();
            move |_: &mut Window, cx: &mut App| {
                d.update(cx, |d, cx| {
                    d.popover = None;
                    cx.notify();
                })
            }
        };
        let pop = Popover::new()
            .width(t.menu_width)
            .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child("Flotante de verdad"))
            .child(div().text_color(t.text_muted).child("Anclado al clic y cerrado al pulsar fuera."));
        layers.push(floating(pos, pop, close, cx));
    }

    let menus = div()
        .flex()
        .flex_wrap()
        .gap(t.space_6)
        .items_start()
        .child(group(&t, "MENÚ: ESTADOS (normal, atajo, seleccionado, deshabilitado, peligro)", frame(&t).child(demo_menu(&t))))
        .child(group(
            &t,
            "MENÚ: MARCADO, ETIQUETAS Y ANCHO",
            frame(&t).child(
                Menu::new()
                    .width(t.sidebar_width)
                    .entry(MenuLabel::new("Ordenar por"))
                    .entry(MenuItem::new("Nombre").checked(true))
                    .entry(MenuItem::new("Fecha de edición"))
                    .entry(MenuItem::new("Fecha de creación"))
                    .entry(MenuSeparator)
                    .entry(MenuLabel::new("Vista"))
                    .entry(MenuItem::new("Lista").icon(IconName::List).checked(true))
                    .entry(MenuItem::new("Cuadrícula").icon(IconName::LayoutGrid)),
            ),
        ))
        .child(group(
            &t,
            "POPOVER: CONTENIDO LIBRE",
            frame(&t).child(
                Popover::new()
                    .width(t.menu_width)
                    .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child("Sincronización"))
                    .child(div().text_color(t.text_muted).child("Última copia hace 3 minutos. Todo está al día."))
                    .child(
                        div().flex().items_center().gap(t.space_1_5).text_size(t.text_xs).text_color(t.text_faint)
                            .child(Icon::new(IconName::RefreshCw).size(t.icon_xs).color(t.text_faint))
                            .child("Se actualiza solo"),
                    ),
            ),
        ))
        .child(group(
            &t,
            "CAPAS FLOTANTES REALES (clic)",
            div()
                .flex()
                .flex_col()
                .gap(t.space_2)
                .items_start()
                .child(open_menu)
                .child(open_popover)
                .child(caption(&t, &format!("Última acción: {last}")))
                .children(layers),
        ));

    // --- Dialogs -------------------------------------------------------------
    let dlg_frame = |content: AnyElement| {
        div()
            .relative()
            .w(t.side_panel_width * 1.6)
            .h(t.side_panel_width * 0.95)
            .rounded(t.radius_lg)
            .overflow_hidden()
            .border_1()
            .border_color(t.border_subtle)
            .bg(t.bg_content)
            .p(t.space_5)
            .flex()
            .flex_col()
            .gap(t.space_2)
            .child(div().text_size(t.text_h2).font_family(t.title_family()).text_color(t.text_strong).child("Notas de reunión"))
            .child(div().text_color(t.text_muted).child("Contenido de la página detrás del diálogo."))
            .child(content)
    };
    let dialogs = div()
        .flex()
        .flex_wrap()
        .gap(t.space_6)
        .child(group(
            &t,
            "CONFIRMDIALOG",
            dlg_frame(
                ConfirmDialog::new("¿Cerrar sin guardar?", "Los cambios de esta página se perderán.")
                    .confirm_label("Cerrar")
                    .cancel_label("Seguir editando")
                    .into_any_element(),
            ),
        ))
        .child(group(
            &t,
            "CONFIRMDIALOG: PELIGRO",
            dlg_frame(
                ConfirmDialog::new("Eliminar «Notas de reunión»", "Se moverá a la papelera. Podrás restaurarla durante 30 días.")
                    .confirm_label("Eliminar")
                    .danger(true)
                    .into_any_element(),
            ),
        ))
        .child(group(
            &t,
            "DIALOG: CUERPO Y ACCIONES LIBRES",
            dlg_frame(
                Dialog::new("Renombrar libreta")
                    .child(
                        div()
                            .h(t.control_lg)
                            .px(t.space_3)
                            .flex()
                            .items_center()
                            .rounded(t.radius_md)
                            .border_1()
                            .border_color(t.accent)
                            .bg(t.surface_sunken)
                            .text_color(t.text_strong)
                            .child("Diario de trabajo"),
                    )
                    .child(div().text_size(t.text_xs).text_color(t.text_faint).child("El nombre no cambia las carpetas en disco."))
                    .action(DialogButton::new("Cancelar"))
                    .action(DialogButton::new("Guardar").kind(DialogButtonKind::Primary))
                    .into_any_element(),
            ),
        ));

    // --- Toasts ----------------------------------------------------------------
    let toasts = div()
        .flex()
        .flex_wrap()
        .gap(t.space_6)
        .items_start()
        .child(group(
            &t,
            "TOASTS: NEUTRAL, ÉXITO, PELIGRO",
            frame(&t).child(
                ToastStack::new()
                    .child(Toast::new("Página movida a la papelera").action("Deshacer").on_action(noop))
                    .child(Toast::new("Copia de seguridad completada").tone(ToastTone::Success))
                    .child(
                        Toast::new("No se pudo guardar: el disco está lleno.")
                            .tone(ToastTone::Danger)
                            .action("Reintentar")
                            .on_dismiss(noop),
                    ),
            ),
        ))
        .child(group(
            &t,
            "TOAST: SOLO MENSAJE, ICONO PROPIO",
            frame(&t).child(
                ToastStack::new()
                    .child(Toast::new("Enlace copiado").icon(IconName::Link))
                    .child(Toast::new("Sincronizando 12 notas…").icon(IconName::RefreshCw).on_dismiss(noop)),
            ),
        ));

    // --- Palette -----------------------------------------------------------------
    let palette = div()
        .relative()
        .w(t.content_max_width)
        .h(t.side_panel_width * 1.35)
        .rounded(t.radius_lg)
        .overflow_hidden()
        .border_1()
        .border_color(t.border_subtle)
        .bg(t.backdrop)
        .flex()
        .justify_center()
        .items_start()
        .pt(t.space_8)
        .child(
            CommandPalette::new("Busca notas o escribe un comando…")
                .query("pas")
                .item(PaletteItem::new(IconName::FileText, "Pasada manual").detail("Diario de trabajo / Fase 0").selected(true))
                .item(PaletteItem::new(IconName::FileText, "Pasos siguientes").detail("Notas de reunión, 9 dic"))
                .item(PaletteItem::new(IconName::Pin, "Fijar página actual").detail("Comando").shortcut("Ctrl+Mayús+P"))
                .item(PaletteItem::new(IconName::Settings, "Abrir ajustes").detail("Comando").shortcut("Ctrl+,"))
                .item(PaletteItem::new(IconName::Moon, "Cambiar a tema oscuro"))
                .footer("↑ ↓ para moverte · Intro para abrir · Esc para cerrar"),
        );

    div()
        .flex()
        .flex_col()
        .gap(t.space_8)
        .child(group(&t, "PANEL LATERAL ENSAMBLADO", panels))
        .child(group(&t, "PIEZAS DEL PANEL", chat_parts))
        .child(group(&t, "PANEL: ABRIR Y CERRAR (ANIMADO)", slide_demo))
        .child(group(&t, "MENÚS Y POPOVER", menus))
        .child(group(&t, "DIÁLOGOS", dialogs))
        .child(group(&t, "AVISOS", toasts))
        .child(group(&t, "PALETA DE COMANDOS", palette))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outline_level_is_clamped_to_one() {
        assert_eq!(OutlineItem::new("x", 0).level, 1);
    }

    #[test]
    fn rows_know_their_place() {
        // label, item, separator, item
        assert_eq!(stacked([26., 28., 9., 28.], 4.), vec![(4., 26.), (30., 28.), (58., 9.), (67., 28.)]);
        assert_eq!(rail_tops(3, Some(0), 8., 30., 4., 9.), vec![8., 55., 89.]);
        assert_eq!(rail_tops(2, None, 8., 30., 4., 9.), vec![8., 42.]);
    }

    #[test]
    fn menu_entries_convert() {
        let m = Menu::new().entry(MenuItem::new("a")).entry(MenuSeparator).entry(MenuLabel::new("b"));
        assert_eq!(m.entries.len(), 3);
        assert!(matches!(m.entries[1], MenuEntry::Separator));
    }

    #[test]
    fn menu_item_id_defaults_to_label() {
        let item = MenuItem::new("Renombrar");
        assert_eq!(item.id, ElementId::Name("Renombrar".into()));
    }
}
