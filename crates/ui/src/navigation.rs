//! Navigation chrome: sidebar pieces, tabs, breadcrumb, toolbar, status bar and the
//! account row. Everything is stateless; selection comes in as data, clicks go out
//! through `on_click` callbacks. Colours, sizes and radii come from [`Tokens`] only,
//! hover/focus/disabled handling from `crate::interact` (tree rows keep its instant version: a long tree is
//! virtualised), small parts from the primitives.

use gpui::{
    AnimationExt, AnyElement, App, ClickEvent, Div, ElementId, FontWeight, Hsla, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Pixels, RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::*, px,
};

use crate::interact::{Feel, Handler, alive, handler, interactive, lively};
use crate::motion::{blend, fade_color, tween_bool};
use crate::primitives::{Avatar, AvatarStack, Button, ControlSize, Counter, Divider, IconButton, InputShell, Kbd, Pill, Tone, Tooltip};
use crate::{Icon, IconName, Tokens, mix, tokens};

/// Hover tint for rows sitting on chrome, a step quieter than a selected row.
fn row_hover(t: &Tokens) -> Hsla {
    mix(t.surface_hover, t.bg_chrome, 0.6)
}

/// Whether a title does not fit in `room`: then a tooltip says it whole.
pub(crate) fn cut(label: &SharedString, size: Pixels, weight: FontWeight, room: Pixels, window: &Window) -> bool {
    let line = label.replace('\n', " ");
    let mut run = window.text_style().to_run(line.len());
    run.font.weight = weight;
    window.text_system().shape_line(line.into(), size, &[run], None).width > room
}

/// The actions a row of the tree shows under the pointer: over the end of its name, which has the whole row the
/// rest of the time. `fill` is the row's own colour, so that the name goes out behind them.
fn row_actions(actions: AnyElement, fill: Hsla, group: Option<&'static str>, t: &Tokens) -> impl IntoElement {
    let fade = div().h_full().w(t.space_4).bg(gpui::linear_gradient(90., gpui::linear_color_stop(clear(fill), 0.), gpui::linear_color_stop(fill, 1.)));
    let el = div().absolute().right_0().top_0().bottom_0().flex().items_center().child(fade).child(div().h_full().flex().items_center().pr(t.space_1).bg(fill).rounded_r(t.radius_sm).child(actions));
    match group {
        Some(g) => el.invisible().group_hover(g, |s| s.visible()),
        None => el,
    }
}

/// The same colour fully transparent, so fills fade in without a hue shift.
fn clear(c: Hsla) -> Hsla {
    Hsla { a: 0., ..c }
}

/// Wrap a handler so the click does not reach the parent row/tab.
fn stop(h: Handler) -> Handler {
    handler(move |e, w, cx| {
        cx.stop_propagation();
        h(e, w, cx)
    })
}

/// Stable id for a sub-element animation derived from the component id.
fn sub_id(id: &ElementId, name: &'static str) -> ElementId {
    ElementId::from((id.clone(), SharedString::from(name)))
}

// ---------------------------------------------------------------------------
// Sidebar shell
// ---------------------------------------------------------------------------

/// The left column: header, scrolling body and footer slots on the chrome surface.
#[derive(IntoElement)]
pub struct SidebarShell {
    header: Vec<AnyElement>,
    body: Vec<AnyElement>,
    virtual_body: Option<AnyElement>,
    footer: Vec<AnyElement>,
}

impl SidebarShell {
    /// An empty sidebar.
    pub fn new() -> Self {
        Self { header: Vec::new(), body: Vec::new(), virtual_body: None, footer: Vec::new() }
    }
    /// Add an element to the fixed header (brand, switcher, search, navigation).
    pub fn header(mut self, el: impl IntoElement) -> Self {
        self.header.push(el.into_any_element());
        self
    }
    /// Add an element to the scrolling body (the page tree).
    pub fn body(mut self, el: impl IntoElement) -> Self {
        self.body.push(el.into_any_element());
        self
    }
    /// Use l (a virtualised list that scrolls by itself) as the whole body instead of the scrolling column.
    pub fn virtual_body(mut self, el: impl IntoElement) -> Self {
        self.virtual_body = Some(el.into_any_element());
        self
    }
    /// Add an element to the fixed footer (player, account row).
    pub fn footer(mut self, el: impl IntoElement) -> Self {
        self.footer.push(el.into_any_element());
        self
    }
}

impl Default for SidebarShell {
    fn default() -> Self {
        Self::new()
    }
}

impl RenderOnce for SidebarShell {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let column = |gap: Pixels| div().flex().flex_col().flex_none().gap(gap);
        div()
            .w(t.sidebar)
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .gap(t.space_2)
            .p(t.space_3)
            .bg(t.bg_chrome)
            .border_r_1()
            .border_color(t.border_subtle)
            .text_color(t.text)
            // The header may shrink (and scroll) when the window is very low, so the footer
            // (trash, preferences) always stays on screen instead of being pushed out.
            .when(!self.header.is_empty(), |d| {
                d.child(
                    column(t.space_2_5)
                        .id("sidebar-header")
                        .flex_shrink(1.)
                        .min_h_0()
                        .overflow_y_scroll()
                        .children(self.header),
                )
            })
            .child(match self.virtual_body {
                Some(list) => div().flex_1().min_h_0().flex().flex_col().child(list).into_any_element(),
                None => div()
                    .id("sidebar-body")
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .overflow_y_scroll()
                    .children(self.body)
                    .into_any_element(),
            })
            .when(!self.footer.is_empty(), |d| d.child(column(t.space_3_5).children(self.footer)))
    }
}

/// A one-pixel horizontal rule between sidebar groups.
#[derive(IntoElement)]
pub struct SidebarSeparator;

impl RenderOnce for SidebarSeparator {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        Divider::horizontal()
    }
}

// ---------------------------------------------------------------------------
// Brand row
// ---------------------------------------------------------------------------

/// App mark: a leaf icon in the accent and the app name in the title family.
#[derive(IntoElement)]
pub struct BrandRow {
    name: SharedString,
    icon: IconName,
}

impl BrandRow {
    /// Brand row with the given name and the leaf icon.
    pub fn new(name: impl Into<SharedString>) -> Self {
        Self { name: name.into(), icon: IconName::Leaf }
    }
    /// Use another mark icon.
    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = icon;
        self
    }
}

impl RenderOnce for BrandRow {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        div()
            .flex()
            .items_center()
            .gap(t.space_2)
            .px(t.space_2)
            .py(t.space_0_5)
            .child(Icon::new(self.icon).size(t.icon_xl).color(t.accent))
            .child(
                div()
                    .font_family(t.title_family())
                    .text_size(t.text_brand)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.text_strong)
                    .child(self.name),
            )
    }
}

// ---------------------------------------------------------------------------
// Notebook switcher
// ---------------------------------------------------------------------------

/// The sidebar's first row: the leaf (it tilts when hovered), the notebook's name in the title family and a
/// chevron; opens the notebook menu.
#[derive(IntoElement)]
pub struct NotebookSwitcher {
    id: ElementId,
    name: SharedString,
    encrypted: bool,
    on_click: Option<Handler>,
}

impl NotebookSwitcher {
    /// Switcher for the notebook called `name`.
    pub fn new(id: impl Into<ElementId>, name: impl Into<SharedString>) -> Self {
        Self { id: id.into(), name: name.into(), encrypted: false, on_click: None }
    }
    /// The notebook is encrypted: a small lock next to its name.
    pub fn encrypted(mut self, encrypted: bool) -> Self {
        self.encrypted = encrypted;
        self
    }
    /// Called when the switcher is clicked.
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(handler(f));
        self
    }
}

impl RenderOnce for NotebookSwitcher {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = &tokens(cx).clone();
        let el = div()
            .id(self.id)
            .flex()
            .items_center()
            .gap(t.space_2)
            .h(t.control_lg)
            .px(t.space_2)
            .rounded(t.radius_md)
            .text_color(t.text_strong);
        let (el, live) = alive(el, t, false, self.on_click, Feel::neutral(t), window, cx);
        el.child(lively(Icon::new(IconName::Leaf).size(t.icon_xl).color(t.accent), IconName::Leaf, live))
            .child(
                div().flex_1().min_w_0().truncate().font_family(t.title_family()).text_size(t.text_xl).font_weight(FontWeight::SEMIBOLD).child(self.name),
            )
            .when(self.encrypted, |d| d.child(Icon::new(IconName::Lock).size(t.icon_xs).color(t.text_faint)))
            .child(Icon::new(IconName::ChevronDown).size(t.icon_sm).color(t.text_faint))
    }
}

// ---------------------------------------------------------------------------
// Search button
// ---------------------------------------------------------------------------

/// Field-looking button that opens search ("Buscar o crear…" + "Ctrl K").
#[derive(IntoElement)]
pub struct SearchButton {
    id: ElementId,
    placeholder: SharedString,
    hint: Option<SharedString>,
    on_click: Option<Handler>,
}

impl SearchButton {
    /// Search button with the given placeholder text.
    pub fn new(id: impl Into<ElementId>, placeholder: impl Into<SharedString>) -> Self {
        Self { id: id.into(), placeholder: placeholder.into(), hint: None, on_click: None }
    }
    /// Keyboard shortcut hint shown on the right.
    pub fn hint(mut self, hint: impl Into<SharedString>) -> Self {
        self.hint = Some(hint.into());
        self
    }
    /// Called when the button is clicked.
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(handler(f));
        self
    }
}

impl RenderOnce for SearchButton {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let shell = InputShell::new(self.id)
            .size(ControlSize::Field)
            .icon(IconName::Search)
            .placeholder(self.placeholder)
            .when_some(self.hint, |s, hint| s.trailing(Kbd::new(hint)));
        match self.on_click {
            Some(h) => shell.on_click(move |e, w, cx| h(e, w, cx)),
            None => shell,
        }
    }
}

// ---------------------------------------------------------------------------
// Nav item
// ---------------------------------------------------------------------------

/// A primary navigation row: icon, label and an optional counter.
#[derive(IntoElement)]
pub struct NavItem {
    id: ElementId,
    icon: IconName,
    label: SharedString,
    counter: Option<SharedString>,
    dot: bool,
    selected: bool,
    disabled: bool,
    tooltip: Option<SharedString>,
    on_click: Option<Handler>,
}

impl NavItem {
    /// Navigation row with an icon and a label.
    pub fn new(id: impl Into<ElementId>, icon: IconName, label: impl Into<SharedString>) -> Self {
        Self { id: id.into(), icon, label: label.into(), counter: None, dot: false, selected: false, disabled: false, tooltip: None, on_click: None }
    }
    /// Show a small counter on the right.
    pub fn counter(mut self, counter: impl Into<SharedString>) -> Self {
        self.counter = Some(counter.into());
        self
    }
    /// Show a pulsing recording dot on the right (something is recording).
    pub fn dot(mut self, dot: bool) -> Self {
        self.dot = dot;
        self
    }
    /// Mark this row as the current destination.
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }
    /// Disable the row: dimmed, no hover, no click.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// Tooltip shown on hover (works on disabled rows too).
    pub fn tooltip(mut self, text: impl Into<SharedString>) -> Self {
        self.tooltip = Some(text.into());
        self
    }
    /// Called when the row is clicked.
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(handler(f));
        self
    }
}

impl RenderOnce for NavItem {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = &tokens(cx).clone();
        let selected = self.selected;
        let ink = fade_color(sub_id(&self.id, "ink"), t, if selected { t.accent } else { t.text_secondary }, window, cx);
        let feel = if selected {
            Feel::none()
        } else {
            Feel { hover_bg: Some(row_hover(t)), active_bg: Some(t.surface_hover), ..Feel::none() }
        };
        let el = div()
            .id(self.id)
            .flex()
            .items_center()
            .gap(t.space_2_5)
            .h(t.nav_row)
            .px(t.space_2_5)
            .rounded(t.radius_sm)
            .text_size(t.text_md)
            .text_color(if selected { t.text_strong } else { t.text_secondary })
            .when(selected, |d| d.bg(t.accent_soft));
        let (el, live) = alive(el, t, self.disabled, self.on_click, feel, window, cx);
        el.child(lively(Icon::new(self.icon).size(t.icon_md).color(ink), self.icon, live))
            .child(div().flex_1().min_w_0().truncate().child(self.label))
            .when_some(self.counter, |d, c| d.child(Counter::new(c).animated("nav-count")))
            .when(self.dot, |d| d.child(crate::primitives::StatusDot::new(crate::primitives::Tone::Danger).pulsing(true)))
            .when_some(self.tooltip, |d, text| d.tooltip(crate::primitives::Tooltip::text(text)))
    }
}

// ---------------------------------------------------------------------------
// Section header
// ---------------------------------------------------------------------------

/// Small label above a group of rows, with an optional "+" action.
#[derive(IntoElement)]
pub struct SectionHeader {
    label: SharedString,
    action: Option<(ElementId, IconName, Handler)>,
}

impl SectionHeader {
    /// Header with the given label.
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self { label: label.into(), action: None }
    }
    /// Add a trailing "+" button.
    pub fn action(mut self, id: impl Into<ElementId>, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.action = Some((id.into(), IconName::Plus, handler(f)));
        self
    }
    /// Change the icon of the trailing action (call after `action`).
    pub fn action_icon(mut self, icon: IconName) -> Self {
        if let Some(a) = self.action.as_mut() {
            a.1 = icon;
        }
        self
    }
}

impl RenderOnce for SectionHeader {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = &tokens(cx).clone();
        let label = div()
            .flex()
            .items_center()
            .justify_between()
            .w_full()
            .pl(t.space_2)
            .pr(t.space_1)
            .text_size(t.text_xs)
            .font_weight(FontWeight::MEDIUM)
            .text_color(t.text_faint)
            .child(self.label);
        match self.action {
            Some((id, icon, h)) => {
                let btn = div()
                    .id(id)
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(t.icon_lg)
                    .rounded(t.radius_xs);
                let (btn, live) = alive(btn, t, false, Some(h), Feel::neutral(t), window, cx);
                let ink = blend(t.text_faint, t.text_strong, live.hover);
                label.child(btn.child(lively(Icon::new(icon).size(t.icon_sm).color(ink), icon, live)))
            }
            None => label,
        }
    }
}

// ---------------------------------------------------------------------------
// Tree row
// ---------------------------------------------------------------------------

/// Expansion state of a [`TreeRow`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Disclosure {
    /// Leaf: no chevron (the slot stays reserved so labels align).
    None,
    /// Has children, currently collapsed.
    Collapsed,
    /// Has children, currently expanded.
    Expanded,
}

/// A page-tree row: indent, optional chevron, icon, label, hover actions.
#[derive(IntoElement)]
pub struct TreeRow {
    id: ElementId,
    label: SharedString,
    icon: Option<IconName>,
    emoji: Option<SharedString>,
    editor: Option<AnyElement>,
    depth: usize,
    disclosure: Disclosure,
    selected: bool,
    marked: bool,
    drop_target: bool,
    dimmed: bool,
    actions: Option<AnyElement>,
    on_click: Option<Handler>,
    on_toggle: Option<Handler>,
    on_aux: Option<Handler>,
    on_icon: Option<Handler>,
}

impl TreeRow {
    /// Tree row with a label, at depth 0, without chevron.
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: None,
            emoji: None,
            editor: None,
            depth: 0,
            disclosure: Disclosure::None,
            selected: false,
            marked: false,
            drop_target: false,
            dimmed: false,
            actions: None,
            on_click: None,
            on_toggle: None,
            on_aux: None,
            on_icon: None,
        }
    }
    /// Leading icon.
    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }
    /// The page's own icon (an emoji), shown instead of the leading icon.
    pub fn emoji(mut self, emoji: Option<SharedString>) -> Self {
        self.emoji = emoji.filter(|e| !e.trim().is_empty());
        self
    }
    /// Make the leading icon (or emoji) a button of its own: a press on it neither selects nor drags
    /// the row, a click calls this (for example to change the icon).
    pub fn on_icon_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_icon = Some(handler(f));
        self
    }
    /// Show this element (an inline rename field) instead of the label; the hover actions hide.
    pub fn editor(mut self, editor: impl IntoElement) -> Self {
        self.editor = Some(editor.into_any_element());
        self
    }
    /// Highlight the row as the place a dragged page would go into.
    pub fn drop_target(mut self, on: bool) -> Self {
        self.drop_target = on;
        self
    }
    /// Fade the row (the page being dragged and its subpages).
    pub fn dimmed(mut self, on: bool) -> Self {
        self.dimmed = on;
        self
    }
    /// Nesting level; each level indents by `tree_indent`.
    pub fn depth(mut self, depth: usize) -> Self {
        self.depth = depth;
        self
    }
    /// Chevron state.
    pub fn disclosure(mut self, disclosure: Disclosure) -> Self {
        self.disclosure = disclosure;
        self
    }
    /// Mark this row as the open page.
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }
    /// The list paints the selection behind the rows (a mark that glides between them): the selected row
    /// only changes its text.
    pub fn list_mark(mut self, on: bool) -> Self {
        self.marked = on;
        self
    }
    /// Elements shown on the right only while the row is hovered (add, more...).
    pub fn actions(mut self, actions: impl IntoElement) -> Self {
        self.actions = Some(actions.into_any_element());
        self
    }
    /// Called when the row is clicked.
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(handler(f));
        self
    }
    /// Called on a middle or right click (check ClickEvent::is_middle_click / is_right_click).
    pub fn on_aux_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_aux = Some(handler(f));
        self
    }
    /// Called when the chevron is clicked.
    pub fn on_toggle(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_toggle = Some(handler(f));
        self
    }
}

impl RenderOnce for TreeRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        // What is left for the name: the sidebar without its margins and borders, the row's own and what goes before.
        let before = t.space_3 * 2. + px(3.) + t.space_2 + t.tree_indent * self.depth as f32 + t.space_1 + t.icon_xs + t.space_1_5;
        let before = before + if self.emoji.is_some() { t.icon_md + t.space_1_5 } else if self.icon.is_some() { t.icon_sm + t.space_1_5 } else { px(0.) };
        let whole = cut(&self.label, t.text_sm, FontWeight::NORMAL, t.sidebar - before, window).then(|| self.label.clone());
        let under = match (self.selected, self.marked) {
            (true, true) => t.accent_soft,
            (true, false) => t.surface_hover,
            _ => row_hover(t),
        };
        let selected = self.selected;
        let feel = if selected {
            Feel::none()
        } else {
            Feel { hover_bg: Some(row_hover(t)), active_bg: Some(t.surface_hover), ..Feel::none() }
        };
        let fill_id = sub_id(&self.id, "fill");
        let dim_id = sub_id(&self.id, "dim");
        let icon_id = sub_id(&self.id, "icon");
        let (fill, quiet, strong) = (if self.marked { clear(t.surface_hover) } else { t.surface_hover }, t.text_secondary, t.text_strong);

        let slot = div().flex_none().w(t.icon_xs).h(t.tree_row).flex().items_center().justify_center();
        let slot = match self.disclosure {
            Disclosure::None => slot,
            d => {
                // One right-pointing chevron that turns a quarter turn when expanded.
                let chevron = tween_bool(
                    Icon::new(IconName::ChevronRight).size(t.icon_xs).color(t.text_faint),
                    sub_id(&self.id, "chevron"),
                    t,
                    d == Disclosure::Expanded,
                    t.motion_base,
                    0.,
                    |i, v| i.rotate(0.25 * v),
                );
                let btn = div()
                    .id(sub_id(&self.id, "toggle"))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
                let btn = interactive(btn, t, false, self.on_toggle.clone().map(stop), Feel::none()).child(chevron);
                slot.child(btn)
            }
        };
        let el = div()
            .id(self.id)
            .group("tree-row")
            .flex()
            .items_center()
            .gap(t.space_1_5)
            .h(t.tree_row)
            .pl(t.space_2 + t.tree_indent * self.depth as f32)
            .pr(t.space_1)
            .relative()
            .rounded(t.radius_sm)
            .text_size(t.text_sm)
            .when_some(whole, |d, name| d.tooltip(Tooltip::text(name)))
            .when_some(self.on_aux, |d, h| d.on_aux_click(move |e, w, cx| h(e, w, cx)));
        let editing = self.editor.is_some();
        let lead = match (self.emoji, self.icon) {
            (Some(e), _) => Some(
                div()
                    .flex_none()
                    .w(t.icon_md)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(t.text_sm)
                    .line_height(t.tree_row)
                    .overflow_hidden()
                    .child(crate::Glyph::new(e).size(t.icon_md))
                    .into_any_element(),
            ),
            (None, Some(icon)) => {
                Some(Icon::new(icon).size(t.icon_sm).color(if selected { t.accent } else { t.text_muted }).into_any_element())
            }
            (None, None) => None,
        };
        let lead = match (lead, self.on_icon) {
            (Some(lead), Some(h)) => {
                let btn = div()
                    .id(icon_id)
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    // The hit area and its fill reach a little past the icon without moving the label.
                    .h(t.icon_md + t.space_1)
                    .px(t.space_0_5)
                    .mx(-t.space_0_5)
                    .rounded(t.radius_sm)
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(lead);
                Some(interactive(btn, t, false, Some(stop(h)), Feel::bg(t.surface_raised_hover, t.chip)).into_any_element())
            }
            (lead, _) => lead,
        };
        let el = interactive(el, t, false, self.on_click, feel)
            .child(slot)
            .children(lead)
            .child(match self.editor {
                Some(editor) => div().flex_1().min_w_0().child(editor),
                None => div().flex_1().min_w_0().truncate().child(self.label),
            })
            .when_some(self.actions.filter(|_| !editing), |d, actions| {
                d.child(row_actions(actions, under, Some("tree-row"), t))
            });
        let (target_fill, target_border) = (t.accent_soft, t.accent);
        let target = self.drop_target;
        // One spring for the fill: the selection's, or the accent of a drop target (with its border).
        let el = tween_bool(el.border_1(), fill_id, t, selected || target, t.motion_base, 0., move |d, v| {
            let to = if target { target_fill } else { fill };
            let border = if target { blend(clear(target_border), target_border, v) } else { clear(target_border) };
            d.bg(blend(clear(to), to, v)).border_color(border).text_color(blend(quiet, strong, v))
        });
        tween_bool(div().w_full().flex().flex_col().child(el), dim_id, t, self.dimmed, t.motion_fast, 0., |d, v| {
            d.opacity(1. - 0.55 * v)
        })
    }
}

// ---------------------------------------------------------------------------
// Tree section row
// ---------------------------------------------------------------------------

/// The header of a section of the page tree (like Notion's teamspaces): a row as tall as a [`TreeRow`], in
/// the small label style of [`SectionHeader`], with an optional emoji, a chevron shown on hover and while
/// folded (it turns as the section opens or folds) and hover actions («…», «+»). A click folds or unfolds
/// it: a section is not a page that opens.
#[derive(IntoElement)]
pub struct TreeSectionRow {
    id: ElementId,
    label: SharedString,
    emoji: Option<SharedString>,
    editor: Option<AnyElement>,
    open: bool,
    drop_target: bool,
    dimmed: bool,
    /// Keep the actions shown (its menu is open).
    pinned: bool,
    actions: Option<AnyElement>,
    on_click: Option<Handler>,
    on_aux: Option<Handler>,
    on_icon: Option<Handler>,
}

impl TreeSectionRow {
    /// A section header, open.
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            emoji: None,
            editor: None,
            open: true,
            drop_target: false,
            dimmed: false,
            pinned: false,
            actions: None,
            on_click: None,
            on_aux: None,
            on_icon: None,
        }
    }
    /// The section's icon (an emoji); without one the label stands alone.
    pub fn emoji(mut self, emoji: Option<SharedString>) -> Self {
        self.emoji = emoji.filter(|e| !e.trim().is_empty());
        self
    }
    /// Whether its pages show.
    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }
    /// Show this element (an inline rename field) instead of the label.
    pub fn editor(mut self, editor: impl IntoElement) -> Self {
        self.editor = Some(editor.into_any_element());
        self
    }
    /// Highlight it as the place a dragged page would go into.
    pub fn drop_target(mut self, on: bool) -> Self {
        self.drop_target = on;
        self
    }
    /// Fade it (the section being dragged).
    pub fn dimmed(mut self, on: bool) -> Self {
        self.dimmed = on;
        self
    }
    /// Keep the actions visible without hover (while its menu is open).
    pub fn pinned(mut self, on: bool) -> Self {
        self.pinned = on;
        self
    }
    /// Elements shown on the right while hovered.
    pub fn actions(mut self, actions: impl IntoElement) -> Self {
        self.actions = Some(actions.into_any_element());
        self
    }
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(handler(f));
        self
    }
    /// Middle or right click.
    pub fn on_aux_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_aux = Some(handler(f));
        self
    }
    /// Make the emoji a button of its own (change the icon).
    pub fn on_icon_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_icon = Some(handler(f));
        self
    }
}

impl RenderOnce for TreeSectionRow {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        const GROUP: &str = "tree-section";
        let feel = Feel { hover_bg: Some(row_hover(t)), hover_fg: Some(t.text_secondary), active_bg: Some(t.surface_hover), ..Feel::none() };
        let editing = self.editor.is_some();
        let el = div()
            .id(self.id.clone())
            .group(GROUP)
            .relative()
            .flex()
            .items_center()
            .gap(t.space_1_5)
            .h(t.tree_row)
            .pl(t.space_2)
            .pr(t.space_1)
            .rounded(t.radius_sm)
            .text_size(t.text_xs)
            .font_weight(FontWeight::MEDIUM)
            .when_some(self.on_aux, |d, h| d.on_aux_click(move |e, w, cx| h(e, w, cx)));
        let lead = self.emoji.map(|e| {
            let icon = div().flex_none().w(t.icon_md).flex().items_center().justify_center().text_size(t.text_sm).line_height(t.tree_row).child(crate::Glyph::new(e).size(t.icon_md));
            match self.on_icon.clone() {
                Some(h) => {
                    let btn = div()
                        .id(sub_id(&self.id, "icon"))
                        .flex_none()
                        .flex()
                        .items_center()
                        .h(t.icon_md + t.space_1)
                        .px(t.space_0_5)
                        .mx(-t.space_0_5)
                        .rounded(t.radius_sm)
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(icon);
                    interactive(btn, t, false, Some(stop(h)), Feel::bg(t.surface_raised_hover, t.chip)).into_any_element()
                }
                None => icon.into_any_element(),
            }
        });
        // Pointing right while folded, a quarter turn down while open; shown on hover and while folded.
        let chevron = tween_bool(
            Icon::new(IconName::ChevronRight).size(t.icon_xs).color(t.text_faint),
            sub_id(&self.id, "chevron"),
            t,
            self.open,
            t.motion_base,
            0.,
            |i, v| i.rotate(0.25 * v),
        );
        let chevron = div().flex_none().when(self.open && !self.pinned, |d| d.invisible().group_hover(GROUP, |s| s.visible())).child(chevron);
        let el = interactive(el, t, false, self.on_click, feel)
            .children(lead)
            .child(match self.editor {
                Some(editor) => div().flex_1().min_w_0().text_size(t.text_sm).font_weight(FontWeight::NORMAL).child(editor),
                None => div().min_w_0().truncate().child(self.label),
            })
            .when(!editing, |d| d.child(chevron).child(div().flex_1()))
            .when_some(self.actions.filter(|_| !editing), |d, actions| {
                d.child(row_actions(actions, row_hover(t), (!self.pinned).then_some(GROUP), t))
            });
        let (faint, accent, soft) = (t.text_faint, t.accent, t.accent_soft);
        let target = self.drop_target;
        let el = tween_bool(el.border_1(), sub_id(&self.id, "fill"), t, target, t.motion_base, 0., move |d, v| {
            d.bg(blend(clear(soft), soft, v)).border_color(blend(clear(accent), accent, v)).text_color(blend(faint, accent, v))
        });
        tween_bool(div().w_full().flex().flex_col().child(el), sub_id(&self.id, "dim"), t, self.dimmed, t.motion_fast, 0., |d, v| {
            d.opacity(1. - 0.55 * v)
        })
    }
}

// ---------------------------------------------------------------------------
// Tabs
// ---------------------------------------------------------------------------

/// One document tab. Active tabs are a "folder tab" on the content surface.
#[derive(IntoElement)]
pub struct Tab {
    id: ElementId,
    title: SharedString,
    icon: Option<IconName>,
    emoji: Option<SharedString>,
    active: bool,
    max_width: Option<Pixels>,
    leaving: bool,
    on_click: Option<Handler>,
    on_close: Option<Handler>,
    on_aux: Option<Handler>,
}

impl Tab {
    /// Tab with a title.
    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>) -> Self {
        Self { id: id.into(), title: title.into(), icon: None, emoji: None, active: false, max_width: None, leaving: false, on_click: None, on_close: None, on_aux: None }
    }
    /// Leading icon.
    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }
    /// The page's own icon (an emoji), shown instead of the leading icon.
    pub fn emoji(mut self, emoji: Option<SharedString>) -> Self {
        self.emoji = emoji.filter(|e| !e.trim().is_empty());
        self
    }
    /// Mark this tab as the visible document.
    pub fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }
    /// The tab was closed: play its way out (the owner drops it after `motion_base`).
    pub fn leaving(mut self, leaving: bool) -> Self {
        self.leaving = leaving;
        self
    }
    /// Upper bound for the tab width; longer titles are truncated.
    pub fn max_width(mut self, width: Pixels) -> Self {
        self.max_width = Some(width);
        self
    }
    /// Called when the tab is clicked.
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(handler(f));
        self
    }
    /// Called on a middle or right click (check ClickEvent::is_middle_click).
    pub fn on_aux_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_aux = Some(handler(f));
        self
    }
    /// Show a close button and call this when it is clicked.
    pub fn on_close(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_close = Some(handler(f));
        self
    }
}

impl RenderOnce for Tab {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = &tokens(cx).clone();
        let active = self.active;
        let ink = fade_color(sub_id(&self.id, "ink"), t, if active { t.accent } else { t.text_muted }, window, cx);
        let feel = if active {
            Feel::none()
        } else {
            Feel { hover_bg: Some(row_hover(t)), hover_fg: Some(t.text_secondary), ..Feel::none() }
        };
        let room = self.max_width.unwrap_or(t.sidebar_width) - t.space_2_5 - t.space_1_5 - px(2.) - (t.space_2 * 2. + t.icon_sm + t.icon_lg);
        let whole = cut(&self.title, t.text_sm, FontWeight::NORMAL, room, window);
        // Every tab carries the (transparent) border so activating one does not shift widths.
        let el = div()
            .id(self.id.clone())
            .group("tab")
            .flex()
            .flex_shrink_1().min_w_0().overflow_hidden()
            .items_center()
            .gap(t.space_2)
            .h(t.control_snug)
            .pl(t.space_2_5)
            .pr(t.space_1_5)
            .text_size(t.text_sm)
            .rounded(t.radius_sm)
            .border_1()
            .text_color(if active { t.text_strong } else { t.text_muted })
            .when(active, |d| d.bg(t.bg_content).border_color(t.border))
            .when(whole, |d| d.tooltip(Tooltip::text(self.title.clone())))
            .when_some(self.on_aux, |d, h| d.on_aux_click(move |e, w, cx| h(e, w, cx)));
        let close_id = sub_id(&self.id, "close");
        // The fill and border fade in when a tab becomes active.
        let (el, _) = alive(el, t, false, self.on_click, feel, window, cx);
        let el = el
            .when_some(self.emoji.clone(), |d, e| d.child(div().flex_none().text_size(t.text_sm).child(crate::Glyph::new(e).size(t.icon_sm))))
            .when_some(self.icon.filter(|_| self.emoji.is_none()), |d, icon| {
                d.child(Icon::new(icon).size(t.icon_sm).color(ink))
            })
            .child(div().flex_1().min_w_0().truncate().child(self.title))
            .when_some(self.on_close, |d, h| {
                let close = div()
                    .id(close_id)
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(t.icon_lg)
                    .rounded(t.radius_xs)
                    .when(!active, |d| d.map(crate::touch::hidden).group_hover("tab", |s| s.visible()))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
                let (close, live) = alive(close, t, false, Some(stop(h)), Feel::bg(t.surface_raised_hover, t.chip), window, cx);
                let ink = blend(t.text_faint, t.text_strong, live.hover);
                d.child(close.child(lively(Icon::new(IconName::X).size(t.icon_xs).color(ink), IconName::X, live)))
            });
        // It opens to its width when it appears and closes the same way (`leaving`).
        let (leaving, still, max) = (self.leaving, t.reduce_motion, self.max_width.unwrap_or(t.sidebar_width));
        let (id, dur, ease) = if leaving { (sub_id(&self.id, "out"), t.motion_base, t.ease_in) } else { (sub_id(&self.id, "in"), t.motion_slow, t.ease_out) };
        div().flex().flex_shrink_1().min_w_0().overflow_hidden().child(el).with_animation(id, crate::motion::anim(t, dur, ease), move |d, v| {
            let k = if leaving { 1. - v } else { v };
            d.max_w(if still { max } else { max * k }).opacity(k)
        })
    }
}

/// The strip holding the tabs, a "+" button and a trailing slot.
#[derive(IntoElement)]
pub struct TabStrip {
    tabs: Vec<AnyElement>,
    new_tab: Option<Handler>,
    leading: Option<AnyElement>,
    trailing: Option<AnyElement>,
    filler: Option<AnyElement>,
    embedded: bool,
}

impl TabStrip {
    /// Empty strip.
    pub fn new() -> Self {
        Self { tabs: Vec::new(), new_tab: None, leading: None, trailing: None, filler: None, embedded: false }
    }
    /// Fills the free room after the tabs and "+" (the app's title bar makes it the place to drag the window).
    /// It is laid out `flex_1`, full height.
    pub fn filler(mut self, el: impl IntoElement) -> Self {
        self.filler = Some(el.into_any_element());
        self
    }
    /// Part of a bigger bar that paints the background and the bottom line: the strip only lays out its
    /// content and takes the room it is given.
    pub fn embedded(mut self) -> Self {
        self.embedded = true;
        self
    }
    /// Append a tab.
    pub fn tab(mut self, tab: Tab) -> Self {
        self.tabs.push(tab.into_any_element());
        self
    }
    /// Controls before the first tab (back and forward).
    pub fn leading(mut self, el: impl IntoElement) -> Self {
        self.leading = Some(el.into_any_element());
        self
    }
    /// Show the "+" button; the callback opens a new tab.
    pub fn on_new_tab(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.new_tab = Some(handler(f));
        self
    }
    /// Right-aligned content (meeting pill, avatars, share button...).
    pub fn trailing(mut self, el: impl IntoElement) -> Self {
        self.trailing = Some(el.into_any_element());
        self
    }
}

impl Default for TabStrip {
    fn default() -> Self {
        Self::new()
    }
}

impl RenderOnce for TabStrip {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let strip = div().id("tab-strip").flex().items_center().gap(t.space_0_5).pl(t.space_2);
        let strip = if self.embedded {
            // No padding on the right: the filler reaches whatever follows the strip (the window buttons).
            strip.flex_1().min_w_0().h_full()
        } else {
            strip.pr(t.space_2).h(t.tab_strip_height).w_full().flex_none().bg(t.bg_chrome).border_b_1().border_color(t.border_subtle)
        };
        let embedded = self.embedded;
        strip
            .when_some(self.leading, |d, el| d.child(div().flex_none().flex().items_center().mr(t.space_1).child(el)))
            .child(div().min_w_0().flex().items_center().gap(t.space_0_5).children(self.tabs))
            .when_some(self.new_tab, |d, h| {
                d.child(
                    div().flex_none().flex().items_center().child(
                        IconButton::new("new-tab", IconName::Plus).sm().on_click(move |e, w, cx| h(e, w, cx)),
                    ),
                )
            })
            .when_some(self.filler, |d, el| d.child(div().flex_1().min_w(px(24.)).h_full().flex().child(el)))
            .when_some(self.trailing, |d, el| {
                d.child(div().ml_auto().flex_none().self_center().flex().items_center().gap(t.space_3).when(embedded, |d| d.mr(t.space_2)).child(el))
            })
    }
}

// ---------------------------------------------------------------------------
// Breadcrumb
// ---------------------------------------------------------------------------

struct Crumb {
    label: SharedString,
    on_click: Option<Handler>,
}

/// Path of the open page: segments separated by "/", the last one stronger.
#[derive(IntoElement)]
pub struct Breadcrumb {
    id: ElementId,
    segments: Vec<Crumb>,
}

impl Breadcrumb {
    /// Empty breadcrumb.
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self { id: id.into(), segments: Vec::new() }
    }
    /// Append a plain (non-clickable) segment.
    pub fn segment(mut self, label: impl Into<SharedString>) -> Self {
        self.segments.push(Crumb { label: label.into(), on_click: None });
        self
    }
    /// Append a clickable segment.
    pub fn link(mut self, label: impl Into<SharedString>, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.segments.push(Crumb { label: label.into(), on_click: Some(handler(f)) });
        self
    }
}

impl RenderOnce for Breadcrumb {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = &tokens(cx).clone();
        let last = self.segments.len().saturating_sub(1);
        let mut row = div()
            .id(self.id)
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .gap(t.space_1_5)
            .text_size(t.text_meta)
            .text_color(t.text_faint);
        for (ix, seg) in self.segments.into_iter().enumerate() {
            if ix > 0 {
                row = row.child(div().flex_none().child("/"));
            }
            let base = div()
                .id(("crumb", ix))
                // (what does not fit is cut from the last one, never over what is at its side)
                .map(|d| if ix == last { d.min_w_0().truncate() } else { d.flex_none() })
                .rounded(t.radius_xs)
                .text_color(if ix == last { t.text_secondary } else { t.text_faint });
            let feel = Feel { hover_fg: Some(t.text_strong), ..Feel::none() };
            row = row.child(alive(base, t, false, seg.on_click, feel, window, cx).0.child(seg.label));
        }
        row
    }
}

// ---------------------------------------------------------------------------
// Toolbar
// ---------------------------------------------------------------------------

/// The row under the tabs: formatting buttons on the left, a slot on the right.
#[derive(IntoElement)]
pub struct Toolbar {
    left: Vec<AnyElement>,
    right: Vec<AnyElement>,
}

impl Toolbar {
    /// Empty toolbar.
    pub fn new() -> Self {
        Self { left: Vec::new(), right: Vec::new() }
    }
    /// Append an element (button, separator, select) on the left.
    pub fn child(mut self, el: impl IntoElement) -> Self {
        self.left.push(el.into_any_element());
        self
    }
    /// Append an element to the right-aligned slot.
    pub fn right(mut self, el: impl IntoElement) -> Self {
        self.right.push(el.into_any_element());
        self
    }
}

impl Default for Toolbar {
    fn default() -> Self {
        Self::new()
    }
}

impl RenderOnce for Toolbar {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(t.space_0_5)
            .w_full()
            .flex_none()
            .min_h(t.toolbar_height)
            .px(t.space_3_5)
            .border_b_1()
            .border_color(t.border_subtle)
            .children(self.left)
            .when(!self.right.is_empty(), |d| {
                d.child(div().ml_auto().flex().items_center().gap(t.space_1).children(self.right))
            })
    }
}

/// Square icon button for the toolbar.
#[derive(IntoElement)]
pub struct ToolbarButton {
    id: ElementId,
    icon: IconName,
    selected: bool,
    disabled: bool,
    tooltip: Option<SharedString>,
    on_click: Option<Handler>,
}

impl ToolbarButton {
    /// Icon button.
    pub fn new(id: impl Into<ElementId>, icon: IconName) -> Self {
        Self { id: id.into(), icon, selected: false, disabled: false, tooltip: None, on_click: None }
    }
    /// Show as pressed/active (bold on, list on...).
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }
    /// Disable the button: dimmed, no hover, no click.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// Tooltip shown on hover.
    pub fn tooltip(mut self, text: impl Into<SharedString>) -> Self {
        self.tooltip = Some(text.into());
        self
    }
    /// Called when the button is clicked.
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(handler(f));
        self
    }
}

impl RenderOnce for ToolbarButton {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let mut btn = IconButton::new(self.id, self.icon).selected(self.selected).disabled(self.disabled);
        if let Some(text) = self.tooltip {
            btn = btn.tooltip(text);
        }
        match self.on_click {
            Some(h) => btn.on_click(move |e, w, cx| h(e, w, cx)),
            None => btn,
        }
    }
}

/// Thin vertical divider between toolbar groups.
#[derive(IntoElement)]
pub struct ToolbarSeparator;

impl RenderOnce for ToolbarSeparator {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        div().flex_none().flex().h(t.icon_lg).mx(t.space_1_5).child(Divider::vertical().strong())
    }
}

/// Filled "Texto v" button that opens the block type menu.
#[derive(IntoElement)]
pub struct BlockTypeSelect {
    id: ElementId,
    label: SharedString,
    disabled: bool,
    on_click: Option<Handler>,
}

impl BlockTypeSelect {
    /// Select showing the current block type.
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self { id: id.into(), label: label.into(), disabled: false, on_click: None }
    }
    /// Disable the select (no block is being edited).
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// Called when the select is clicked.
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(handler(f));
        self
    }
}

impl RenderOnce for BlockTypeSelect {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let btn = Button::new(self.id, self.label).trailing_icon(IconName::ChevronDown).disabled(self.disabled);
        match self.on_click {
            Some(h) => btn.on_click(move |e, w, cx| h(e, w, cx)),
            None => btn,
        }
    }
}

// ---------------------------------------------------------------------------
// Status bar
// ---------------------------------------------------------------------------

/// One entry of the status bar: optional icon and text.
#[derive(IntoElement)]
pub struct StatusItem {
    text: SharedString,
    icon: Option<IconName>,
    spin: bool,
    color: Option<Hsla>,
    on_click: Option<Handler>,
}

impl StatusItem {
    /// Status entry with text.
    pub fn new(text: impl Into<SharedString>) -> Self {
        Self { text: text.into(), icon: None, spin: false, color: None, on_click: None }
    }
    /// Leading icon.
    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }
    /// Spin the icon (a working indicator).
    pub fn spin(mut self, spin: bool) -> Self {
        self.spin = spin;
        self
    }
    /// Colour of text and icon (default: faint).
    pub fn color(mut self, color: Hsla) -> Self {
        self.color = Some(color);
        self
    }
    /// Make the entry clickable.
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(handler(f));
        self
    }
}

impl RenderOnce for StatusItem {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = &tokens(cx).clone();
        let base = div()
            .id(self.text.clone())
            .flex()
            .flex_none()
            .items_center()
            .gap(t.space_1_5)
            .rounded(t.radius_xs)
            .when_some(self.color, |d, c| d.text_color(c));
        let feel = Feel { hover_fg: Some(self.color.map_or(t.text, |c| mix(t.text_strong, c, 0.3))), ..Feel::none() };
        alive(base, t, false, self.on_click, feel, window, cx)
            .0
            .when_some(self.icon, |d, icon| {
                d.child(Icon::new(icon).size(t.icon_xs).color(self.color.unwrap_or(t.text_faint)).spin(self.spin))
            })
            .child(self.text)
    }
}

/// Bottom bar with items on the left and on the right.
#[derive(IntoElement)]
pub struct StatusBar {
    left: Vec<AnyElement>,
    right: Vec<AnyElement>,
}

impl StatusBar {
    /// Empty status bar.
    pub fn new() -> Self {
        Self { left: Vec::new(), right: Vec::new() }
    }
    /// Append an item on the left.
    pub fn left(mut self, item: impl IntoElement) -> Self {
        self.left.push(item.into_any_element());
        self
    }
    /// Append an item on the right.
    pub fn right(mut self, item: impl IntoElement) -> Self {
        self.right.push(item.into_any_element());
        self
    }
}

impl Default for StatusBar {
    fn default() -> Self {
        Self::new()
    }
}

impl RenderOnce for StatusBar {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        div()
            .flex()
            .items_center()
            .gap(t.space_4)
            .w_full()
            .flex_none()
            .h(t.status_bar_height)
            .px(t.space_4)
            .border_t_1()
            .border_color(t.border_subtle)
            .text_size(t.text_xs)
            .text_color(t.text_faint)
            .children(self.left)
            .child(div().flex_1())
            .children(self.right)
    }
}

// ---------------------------------------------------------------------------
// Account row
// ---------------------------------------------------------------------------

/// Sidebar footer row: avatar initial, name, outlined badge and a settings button.
#[derive(IntoElement)]
pub struct AccountRow {
    id: ElementId,
    name: SharedString,
    initial: Option<SharedString>,
    badge: Option<SharedString>,
    on_settings: Option<Handler>,
}

impl AccountRow {
    /// Account row; the avatar shows the first letter of `name` unless overridden.
    pub fn new(id: impl Into<ElementId>, name: impl Into<SharedString>) -> Self {
        Self { id: id.into(), name: name.into(), initial: None, badge: None, on_settings: None }
    }
    /// Override the avatar text.
    pub fn initial(mut self, initial: impl Into<SharedString>) -> Self {
        self.initial = Some(initial.into());
        self
    }
    /// Outlined badge after the name ("320 de tinta").
    pub fn badge(mut self, badge: impl Into<SharedString>) -> Self {
        self.badge = Some(badge.into());
        self
    }
    /// Show the settings button and call this when it is clicked.
    pub fn on_settings(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_settings = Some(handler(f));
        self
    }
}

impl RenderOnce for AccountRow {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let initial = self.initial.unwrap_or_else(|| self.name.clone());
        div()
            .id(self.id)
            .flex()
            .items_center()
            .gap(t.space_2)
            .px(t.space_1)
            .text_size(t.text_sm)
            .text_color(t.text_secondary)
            .child(Avatar::new(initial).size(ControlSize::Sm).diameter(t.space_6).soft())
            .child(div().min_w_0().truncate().child(self.name))
            .when_some(self.badge, |d, b| {
                d.child(
                    div()
                        .flex_none()
                        .px(t.space_1_5)
                        .rounded(t.radius_full)
                        .border_1()
                        .border_color(t.border)
                        .text_size(t.text_2xs)
                        .text_color(t.text_faint)
                        .child(b),
                )
            })
            .when_some(self.on_settings, |d, h| {
                d.child(
                    div().ml_auto().flex_none().child(
                        IconButton::new("account-settings", IconName::SlidersHorizontal)
                            .sm()
                            .on_click(move |e, w, cx| h(e, w, cx)),
                    ),
                )
            })
    }
}

// ---------------------------------------------------------------------------
// Gallery
// ---------------------------------------------------------------------------

fn noop(_: &ClickEvent, _: &mut Window, _: &mut App) {}

fn group(t: &Tokens, title: &str, content: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(t.space_2)
        .child(div().text_size(t.text_xs).text_color(t.text_faint).child(title.to_uppercase()))
        .child(content)
}

fn labelled(t: &Tokens, label: &str, el: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(t.space_1)
        .child(div().text_size(t.text_2xs).text_color(t.text_faint).child(label.to_string()))
        .child(el)
}

/// A surface sized like the sidebar, for showing sidebar parts on the chrome colour.
fn chrome_box(t: &Tokens) -> Div {
    div()
        .w(t.sidebar_width)
        .flex_none()
        .flex()
        .flex_col()
        .gap(t.space_1)
        .p(t.space_3)
        .bg(t.bg_chrome)
        .border_1()
        .border_color(t.border_subtle)
        .rounded(t.radius_md)
}

fn tab_trailing(t: &Tokens) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap(t.space_3)
        .child(Pill::new("meeting-pill", "Reunión · 12:34").tone(Tone::Danger).pulsing(true).on_click(noop))
        .child(AvatarStack::new(["Marta", "Luis"], t.bg_chrome))
        .child(Button::new("share-button", "Compartir").outline().sm().on_click(noop))
}

fn full_toolbar() -> Toolbar {
    Toolbar::new()
        .child(ToolbarButton::new("tb-undo", IconName::Undo2).on_click(noop))
        .child(ToolbarSeparator)
        .child(BlockTypeSelect::new("tb-block", "Texto").on_click(noop))
        .child(ToolbarButton::new("tb-bold", IconName::Bold).on_click(noop))
        .child(ToolbarButton::new("tb-italic", IconName::Italic).on_click(noop))
        .child(ToolbarButton::new("tb-link", IconName::Link).on_click(noop))
        .child(ToolbarButton::new("tb-code", IconName::Code).on_click(noop))
        .child(ToolbarButton::new("tb-list", IconName::List).on_click(noop))
        .child(ToolbarButton::new("tb-task", IconName::CircleCheck).on_click(noop))
        .right(ToolbarButton::new("tb-star", IconName::Star).on_click(noop))
        .right(ToolbarButton::new("tb-more", IconName::Ellipsis).on_click(noop))
        .right(ToolbarButton::new("tb-panel", IconName::PanelRight).on_click(noop))
}

fn assembled_sidebar(t: &Tokens) -> impl IntoElement {
    let row = |id: &'static str, label: &'static str, depth: usize, icon: IconName, d: Disclosure, sel: bool| {
        TreeRow::new(id, label).depth(depth).icon(icon).disclosure(d).selected(sel).on_click(noop).on_toggle(noop)
    };
    SidebarShell::new()
        .header(NotebookSwitcher::new("asm-notebook", "Libreta personal").on_click(noop))
        .header(SearchButton::new("asm-search", "Buscar o crear…").hint("Ctrl K").on_click(noop))
        .header(
            crate::sidebar_nav::SidebarNav::new("asm-nav", crate::sidebar_nav::NavLayout::Row)
                .item(crate::sidebar_nav::NavEntry::new(IconName::House, "Inicio").on_click(noop))
                .item(crate::sidebar_nav::NavEntry::new(IconName::CircleCheck, "Tareas").counter(Some("3")).on_click(noop))
                .item(crate::sidebar_nav::NavEntry::new(IconName::Calendar, "Calendario").on_click(noop))
                .item(crate::sidebar_nav::NavEntry::new(IconName::Video, "Reuniones").on_click(noop)),
        )
        .body(SectionHeader::new("Notas").action("asm-new-space", noop))
        .body(row("asm-t1", "Personal", 0, IconName::Folder, Disclosure::Expanded, false))
        .body(row("asm-t2", "Ideas", 1, IconName::FileText, Disclosure::None, false))
        .body(row("asm-t3", "Proyectos", 1, IconName::Folder, Disclosure::Expanded, false))
        .body(row("asm-t4", "Plan de migración a Rust", 2, IconName::FileText, Disclosure::None, true))
        .body(row("asm-t5", "Sistema de diseño", 2, IconName::FileText, Disclosure::None, false))
        .body(row("asm-t6", "Trabajo", 0, IconName::Folder, Disclosure::Collapsed, false))
        .body(row("asm-t7", "Universidad", 0, IconName::Folder, Disclosure::Collapsed, false))
        .footer(
            div()
                .h(t.space_10 + t.space_10)
                .w_full()
                .flex()
                .items_center()
                .justify_center()
                .rounded(t.radius_lg)
                .border_1()
                .border_dashed()
                .border_color(t.border_strong)
                .bg(t.surface_sunken)
                .text_size(t.text_xs)
                .text_color(t.text_faint)
                .child("Reproductor (otro módulo)"),
        )
        .footer(crate::sidebar_nav::SidebarFooter::new(2).on_trash(noop).on_settings(noop))
}

fn assembled_main(t: &Tokens) -> impl IntoElement {
    div()
        .flex_1()
        .min_w_0()
        .h_full()
        .flex()
        .flex_col()
        .bg(t.bg_content)
        .child(
            TabStrip::new()
                .tab(Tab::new("asm-tab1", "Plan de migración a Rust").icon(IconName::FileText).active(true).on_click(noop).on_close(noop))
                .tab(Tab::new("asm-tab2", "Hoy, 10 de diciembre").icon(IconName::Calendar).on_click(noop).on_close(noop))
                .on_new_tab(noop)
                .trailing(tab_trailing(t)),
        )
        .child(full_toolbar())
        .child(
            div().flex_1().min_h_0().px(t.space_10).pt(t.space_5).child(
                Breadcrumb::new("asm-crumb")
                    .link("Personal", noop)
                    .link("Proyectos", noop)
                    .segment("Plan de migración a Rust"),
            ),
        )
        .child(
            StatusBar::new()
                .left(StatusItem::new("Libreta cifrada").icon(IconName::Lock))
                .left(StatusItem::new("Guardado hace 2 s"))
                .left(StatusItem::new("Sincronizado · 2 dispositivos"))
                .right(StatusItem::new("1.240 palabras"))
                .right(StatusItem::new("Español"))
                .right(StatusItem::new("2").icon(IconName::Bell)),
        )
}

fn nav_demo(id: &'static str, layout: crate::sidebar_nav::NavLayout, active: Option<usize>) -> crate::sidebar_nav::SidebarNav {
    use crate::sidebar_nav::{NavEntry, SidebarNav};
    SidebarNav::new(id, layout)
        .active(active)
        .item(NavEntry::new(IconName::House, "Inicio").on_click(noop))
        .item(NavEntry::new(IconName::CircleCheck, "Tareas").counter(Some("3")).on_click(noop))
        .item(NavEntry::new(IconName::Calendar, "Calendario").on_click(noop))
        .item(NavEntry::new(IconName::Video, "Reuniones").dot(true).on_click(noop))
}

/// Everything this module offers, laid out for the gallery.
pub fn gallery(_window: &mut Window, cx: &mut App) -> AnyElement {
    let t = tokens(cx).clone();
    let t = &t;

    let wrap = |children: Vec<AnyElement>| div().flex().flex_wrap().items_start().gap(t.space_6).children(children);

    let sidebar_parts = wrap(vec![
        labelled(
            t,
            "BrandRow",
            chrome_box(t).child(BrandRow::new("Folio")),
        )
        .into_any_element(),
        labelled(
            t,
            "NotebookSwitcher (normal, cifrada)",
            chrome_box(t)
                .gap(t.space_2)
                .child(NotebookSwitcher::new("g-nb1", "Libreta personal").on_click(noop))
                .child(NotebookSwitcher::new("g-nb2", "Trabajo con un nombre de libreta muy largo").encrypted(true).on_click(noop)),
        )
        .into_any_element(),
        labelled(
            t,
            "SearchButton (con y sin atajo)",
            chrome_box(t)
                .gap(t.space_2)
                .child(SearchButton::new("g-s1", "Buscar o crear…").hint("Ctrl K").on_click(noop))
                .child(SearchButton::new("g-s2", "Buscar…").on_click(noop)),
        )
        .into_any_element(),
        labelled(
            t,
            "NavItem (normal, seleccionado, contador, deshabilitado)",
            chrome_box(t)
                .gap(t.space_0_5)
                .child(NavItem::new("g-n1", IconName::House, "Inicio").on_click(noop))
                .child(NavItem::new("g-n2", IconName::FileText, "Notas").selected(true).on_click(noop))
                .child(NavItem::new("g-n3", IconName::CircleCheck, "Tareas").counter("3").on_click(noop))
                .child(NavItem::new("g-n4", IconName::Sparkles, "Quill").disabled(true)),
        )
        .into_any_element(),
        labelled(t, "SidebarNav en fila (con y sin destino actual)", chrome_box(t).gap(t.space_2).child(nav_demo("g-nav1", crate::sidebar_nav::NavLayout::Row, Some(0))).child(nav_demo("g-nav2", crate::sidebar_nav::NavLayout::Row, None))).into_any_element(),
        labelled(t, "SidebarNav en lista corta", chrome_box(t).child(nav_demo("g-nav3", crate::sidebar_nav::NavLayout::List, Some(2)))).into_any_element(),
        labelled(t, "SidebarFooter", chrome_box(t).child(crate::sidebar_nav::SidebarFooter::new(3).on_trash(noop).on_settings(noop))).into_any_element(),
        labelled(
            t,
            "SectionHeader (con y sin acción)",
            chrome_box(t)
                .gap(t.space_2)
                .child(SectionHeader::new("Espacios").action("g-sh1", noop))
                .child(SectionHeader::new("Favoritas")),
        )
        .into_any_element(),
        labelled(
            t,
            "TreeRow (hoja, expandida, colapsada, seleccionada, acciones al pasar el ratón)",
            chrome_box(t)
                .child(TreeRow::new("g-tr1", "Personal").icon(IconName::Folder).disclosure(Disclosure::Expanded).on_click(noop).on_toggle(noop))
                .child(TreeRow::new("g-tr2", "Ideas").icon(IconName::FileText).depth(1).on_click(noop))
                .child(TreeRow::new("g-tr3", "Trabajo").icon(IconName::Folder).disclosure(Disclosure::Collapsed).on_click(noop).on_toggle(noop))
                .child(
                    TreeRow::new("g-tr4", "Plan de migración a Rust")
                        .icon(IconName::FileText)
                        .depth(1)
                        .selected(true)
                        .on_click(noop),
                )
                .child(
                    TreeRow::new("g-tr5", "Una página con un título tan largo que no cabe en la barra lateral")
                        .icon(IconName::FileText)
                        .depth(2)
                        .on_click(noop)
                        .actions(
                            div()
                                .flex()
                                .child(Icon::new(IconName::Plus).size(t.icon_sm).color(t.text_muted))
                                .child(Icon::new(IconName::Ellipsis).size(t.icon_sm).color(t.text_muted)),
                        ),
                ),
        )
        .into_any_element(),
        labelled(
            t,
            "AccountRow (con y sin ajustes)",
            chrome_box(t)
                .gap(t.space_3)
                .child(AccountRow::new("g-a1", "Mi cuenta").badge("320 de tinta").on_settings(noop))
                .child(AccountRow::new("g-a2", "Alejandro")),
        )
        .into_any_element(),
    ]);

    let tabs = div()
        .flex()
        .flex_col()
        .gap(t.space_3)
        .child(labelled(
            t,
            "TabStrip: activa con cierre, inactiva (cierre al pasar el ratón), título largo con puntos suspensivos, “+”, ranura derecha",
            div().border_1().border_color(t.border_subtle).rounded(t.radius_md).overflow_hidden().child(
                TabStrip::new()
                    .tab(Tab::new("g-tab1", "Plan de migración a Rust").icon(IconName::FileText).active(true).on_click(noop).on_close(noop))
                    .tab(Tab::new("g-tab2", "Hoy, 10 de diciembre").icon(IconName::Calendar).on_click(noop).on_close(noop))
                    .tab(
                        Tab::new("g-tab3", "Una nota con un título larguísimo que se recorta")
                            .icon(IconName::FileText)
                            .max_width(t.sidebar_width)
                            .on_click(noop)
                            .on_close(noop),
                    )
                    .on_new_tab(noop)
                    .trailing(tab_trailing(t)),
            ),
        ))
        .child(labelled(
            t,
            "Breadcrumb",
            Breadcrumb::new("g-bc").link("Personal", noop).link("Proyectos", noop).segment("Plan de migración a Rust"),
        ));

    let toolbar = labelled(
        t,
        "Toolbar: deshacer, separador, BlockTypeSelect, botones (normal, seleccionado, deshabilitado), ranura derecha",
        div().border_1().border_color(t.border_subtle).rounded(t.radius_md).bg(t.bg_content).child(
            Toolbar::new()
                .child(ToolbarButton::new("g-tb1", IconName::Undo2).on_click(noop))
                .child(ToolbarButton::new("g-tb2", IconName::Redo2).disabled(true))
                .child(ToolbarSeparator)
                .child(BlockTypeSelect::new("g-tb3", "Texto").on_click(noop))
                .child(ToolbarButton::new("g-tb4", IconName::Bold).selected(true).on_click(noop))
                .child(ToolbarButton::new("g-tb5", IconName::Italic).on_click(noop))
                .child(ToolbarButton::new("g-tb6", IconName::Link).on_click(noop))
                .child(ToolbarButton::new("g-tb7", IconName::Code).on_click(noop))
                .right(ToolbarButton::new("g-tb8", IconName::Star).on_click(noop))
                .right(ToolbarButton::new("g-tb9", IconName::Ellipsis).on_click(noop))
                .right(ToolbarButton::new("g-tb10", IconName::PanelRight).on_click(noop)),
        ),
    );

    let status = labelled(
        t,
        "StatusBar: elementos a la izquierda y a la derecha, con y sin icono",
        div().border_1().border_color(t.border_subtle).rounded(t.radius_md).bg(t.bg_content).child(
            StatusBar::new()
                .left(StatusItem::new("Libreta cifrada").icon(IconName::Lock))
                .left(StatusItem::new("Guardado hace 2 s"))
                .right(StatusItem::new("1.240 palabras"))
                .right(StatusItem::new("2").icon(IconName::Bell).on_click(noop)),
        ),
    );

    let assembled = div()
        .flex()
        .h(px(900.))
        .w_full()
        .overflow_hidden()
        .rounded(t.radius_lg)
        .border_1()
        .border_color(t.border)
        .bg(t.bg_window)
        .child(assembled_sidebar(t))
        .child(assembled_main(t));

    div()
        .flex()
        .flex_col()
        .gap(t.space_6)
        .child(group(t, "Barra lateral", sidebar_parts))
        .child(group(t, "Pestañas y ruta", tabs))
        .child(group(t, "Barra de herramientas", toolbar))
        .child(group(t, "Barra de estado", status))
        .child(group(t, "Montaje completo", assembled))
        .into_any_element()
}
