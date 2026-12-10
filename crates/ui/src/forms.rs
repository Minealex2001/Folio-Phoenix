//! Form and settings building blocks: stepper, radio card, strength meter, slider, segmented
//! control, settings rows/groups, danger zone, check row and the recovery-key grid.
//! Everything reads [`crate::tokens`]; all components are stateless (the slider keeps only its
//! drag flag in element state).

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    AnyElement, App, Bounds, ClickEvent, ElementId, FontWeight, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, Window, canvas, div, prelude::*, px, relative,
};

use crate::interact::{Feel, Handler, handler, interactive};
use crate::motion::{blend, stagger, tween, tween_bool};
use crate::{Icon, IconName, tokens};

type SelectHandler = Rc<dyn Fn(usize, &mut Window, &mut App) + 'static>;
type ValueHandler = Rc<dyn Fn(u32, &mut Window, &mut App) + 'static>;

fn sub(id: &ElementId, name: &'static str) -> ElementId {
    ElementId::from((id.clone(), SharedString::from(name)))
}

// ---------------------------------------------------------------------------
// Stepper
// ---------------------------------------------------------------------------

/// Where a step of a [`Stepper`] stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepState {
    /// Not reached yet.
    Todo,
    /// The step being shown.
    Current,
    /// Finished (shows a check; clickable when the stepper has `on_select`).
    Done,
}

/// One entry of a [`Stepper`].
pub struct StepperItem {
    title: SharedString,
    subtitle: Option<SharedString>,
    state: StepState,
    icon: Option<IconName>,
}

impl StepperItem {
    /// A step with a title and its state.
    pub fn new(title: impl Into<SharedString>, state: StepState) -> Self {
        Self { title: title.into(), subtitle: None, state, icon: None }
    }
    /// Small text under the title.
    pub fn subtitle(mut self, s: impl Into<SharedString>) -> Self {
        self.subtitle = Some(s.into());
        self
    }
    /// Show this icon in the bubble instead of the step number (the final step).
    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }
}

/// Vertical list of numbered steps joined by a line that fills as steps finish.
#[derive(IntoElement)]
pub struct Stepper {
    id: ElementId,
    items: Vec<StepperItem>,
    on_select: Option<SelectHandler>,
}

impl Stepper {
    /// A stepper over `items`, in order.
    pub fn new(id: impl Into<ElementId>, items: Vec<StepperItem>) -> Self {
        Self { id: id.into(), items, on_select: None }
    }
    /// Called with the index of a finished step that was clicked.
    pub fn on_select(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Stepper {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx).clone();
        let n = self.items.len();
        let mut col = div().flex().flex_col().w_full();
        for (i, item) in self.items.into_iter().enumerate() {
            let id = ElementId::from((self.id.clone(), SharedString::from(format!("step-{i}"))));
            let (done, current) = (item.state == StepState::Done, item.state == StepState::Current);
            let (surface, border, accent, on_accent, soft) = (t.surface, t.border_strong, t.accent, t.on_accent, t.accent_soft);
            let bubble_size = px(22.);
            let inner: AnyElement = match (done, item.icon) {
                (true, _) => Icon::new(IconName::Check).size(t.icon_xs).color(on_accent).into_any_element(),
                (false, Some(icon)) => Icon::new(icon).size(t.icon_xs).color(if current { t.accent_text } else { t.text_faint }).into_any_element(),
                (false, None) => div()
                    .text_size(t.text_2xs)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(if current { t.accent_text } else { t.text_muted })
                    .child((i + 1).to_string())
                    .into_any_element(),
            };
            let bubble = div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(bubble_size)
                .rounded(t.radius_full)
                .border_1();
            let bubble = tween_bool(bubble, sub(&id, "bubble"), &t, done || current, t.motion_base, 0.2, move |d, v| {
                let fill = if done { accent } else { blend(surface, soft, v) };
                d.bg(fill).border_color(blend(border, accent, v))
            });
            let bubble = div().relative().size(bubble_size).child(bubble.into_any_element()).child(div().absolute().top_0().left_0().size(bubble_size).flex().items_center().justify_center().child(inner));
            let line_fill = if i + 1 < n && done {
                Some(t.accent)
            } else {
                None
            };
            let left = div()
                .flex()
                .flex_col()
                .items_center()
                .flex_none()
                .w(bubble_size)
                .child(div().relative().size(bubble_size).child(bubble))
                .when(i + 1 < n, |d| {
                    let line = div().w(px(2.)).flex_1().min_h(px(18.)).my(t.space_1).rounded(t.radius_full);
                    let line = tween_bool(line, sub(&id, "line"), &t, line_fill.is_some(), t.motion_slow, 0., {
                        let (a, b) = (t.border, t.accent);
                        move |l, v| l.bg(blend(a, b, v))
                    });
                    d.child(line)
                });
            let texts = div()
                .flex()
                .flex_col()
                .pb(t.space_3_5)
                .child(
                    div()
                        .text_size(t.text_md)
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if done || current { t.text_strong } else { t.text_secondary })
                        .child(item.title),
                )
                .children(item.subtitle.map(|s| div().text_size(t.text_xs).text_color(t.text_muted).child(s)));
            let row = div().id(id).flex().gap(t.space_3).items_start().child(left).child(texts);
            let click = match (&self.on_select, done) {
                (Some(f), true) => {
                    let f = f.clone();
                    Some(handler(move |_, w, cx| f(i, w, cx)))
                }
                _ => None,
            };
            col = col.child(interactive(row, &t, false, click, Feel::none()));
        }
        col.font_family(t.sans.clone())
    }
}

// ---------------------------------------------------------------------------
// RadioCard
// ---------------------------------------------------------------------------

/// A large selectable option (icon tile, title with optional chip, description, radio dot).
#[derive(IntoElement)]
pub struct RadioCard {
    id: ElementId,
    icon: IconName,
    title: SharedString,
    description: SharedString,
    chip: Option<SharedString>,
    selected: bool,
    on_select: Option<Handler>,
}

impl RadioCard {
    /// A card in the given selection state.
    pub fn new(
        id: impl Into<ElementId>,
        icon: IconName,
        title: impl Into<SharedString>,
        description: impl Into<SharedString>,
        selected: bool,
    ) -> Self {
        Self { id: id.into(), icon, title: title.into(), description: description.into(), chip: None, selected, on_select: None }
    }
    /// A small accent label after the title ("Recomendada").
    pub fn chip(mut self, s: impl Into<SharedString>) -> Self {
        self.chip = Some(s.into());
        self
    }
    /// Called when the card is chosen.
    pub fn on_select(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(handler(f));
        self
    }
}

impl RenderOnce for RadioCard {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx).clone();
        let sel = self.selected;
        let (border, accent, surface, faint) = (t.border, t.accent, t.surface, t.accent_faint);
        let dot = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(18.))
            .rounded(t.radius_full)
            .border_1()
            .border_color(if sel { t.accent } else { t.border_strong })
            .child(div().size(px(8.)).rounded(t.radius_full).bg(if sel { t.accent } else { gpui::transparent_black() }));
        let tile = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(38.))
            .rounded(t.radius_md)
            .bg(if sel { t.accent_soft } else { t.chip })
            .child(Icon::new(self.icon).size(t.icon_lg).color(if sel { t.accent_text } else { t.text_muted }));
        let title = div()
            .flex()
            .items_center()
            .gap(t.space_2)
            .text_size(t.text_lg)
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(t.text_strong)
            .child(self.title)
            .children(self.chip.map(|c| {
                div()
                    .px(t.space_1_5)
                    .py(px(1.))
                    .rounded(t.radius_full)
                    .bg(t.accent_soft)
                    .text_size(t.text_2xs)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.accent_text)
                    .child(c)
            }));
        let body = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(t.space_1)
            .child(title)
            .child(div().text_size(t.text_sm).line_height(relative(t.line_normal)).text_color(t.text_muted).child(self.description));
        let card = div()
            .id(sub(&self.id, "card"))
            .flex()
            .items_start()
            .gap(t.space_3_5)
            .w_full()
            .p(t.space_4)
            .rounded(t.radius_lg)
            .border_1()
            .font_family(t.sans.clone())
            .child(tile)
            .child(body)
            .child(dot);
        let card = tween_bool(card, sub(&self.id, "sel"), &t, sel, t.motion_base, 0., move |d, v| {
            d.border_color(blend(border, accent, v)).bg(blend(surface, faint, v))
        });
        let wrapper = div().id(self.id).w_full().child(card);
        interactive(wrapper, &t, false, self.on_select, Feel::none())
    }
}

// ---------------------------------------------------------------------------
// StrengthMeter
// ---------------------------------------------------------------------------

/// Four segments that fill (red, amber, accent, green) with a coloured label under them.
#[derive(IntoElement)]
pub struct StrengthMeter {
    id: ElementId,
    level: usize,
    label: SharedString,
}

impl StrengthMeter {
    /// A meter at `level` (0 = empty .. 4 = strong) with its caption.
    pub fn new(id: impl Into<ElementId>, level: usize, label: impl Into<SharedString>) -> Self {
        Self { id: id.into(), level: level.min(4), label: label.into() }
    }
}

impl RenderOnce for StrengthMeter {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx).clone();
        let color = match self.level {
            1 => t.danger,
            2 => t.warning,
            3 => t.accent,
            4 => t.success,
            _ => t.text_faint,
        };
        let level = self.level;
        let mut row = div().flex().gap(t.space_1_5).w_full();
        for i in 0..4 {
            let seg = div().flex_1().h(px(4.)).rounded(t.radius_full);
            let (off, c) = (t.border, color);
            let seg = tween_bool(seg, sub(&self.id, if i == 0 { "s0" } else if i == 1 { "s1" } else if i == 2 { "s2" } else { "s3" }), &t, i < level, t.motion_base, 0., move |d, v| {
                d.bg(blend(off, c, v))
            });
            row = row.child(seg);
        }
        div()
            .flex()
            .flex_col()
            .gap(t.space_1_5)
            .w_full()
            .child(row)
            .child(div().text_size(t.text_xs).font_family(t.sans.clone()).text_color(if level == 0 { t.text_muted } else { color }).child(self.label))
    }
}

// ---------------------------------------------------------------------------
// Slider
// ---------------------------------------------------------------------------

/// Value of a slider for a pointer at `x`, on a track starting at `left` and `width` wide,
/// snapped to whole numbers in `min..=max`.
pub fn slider_value(x: f32, left: f32, width: f32, min: u32, max: u32) -> u32 {
    if width <= 0. || max <= min {
        return min;
    }
    let f = ((x - left) / width).clamp(0., 1.);
    min + (f * (max - min) as f32).round() as u32
}

/// A horizontal slider over whole numbers with a scale of labels underneath.
#[derive(IntoElement)]
pub struct Slider {
    id: ElementId,
    min: u32,
    max: u32,
    value: u32,
    disabled: bool,
    scale: Vec<SharedString>,
    on_change: Option<ValueHandler>,
}

impl Slider {
    /// A slider over `min..=max` showing `value`.
    pub fn new(id: impl Into<ElementId>, min: u32, max: u32, value: u32) -> Self {
        Self { id: id.into(), min, max, value: value.clamp(min, max.max(min)), disabled: false, scale: Vec::new(), on_change: None }
    }
    /// Labels spread evenly under the track.
    pub fn scale(mut self, labels: impl IntoIterator<Item = impl Into<SharedString>>) -> Self {
        self.scale = labels.into_iter().map(Into::into).collect();
        self
    }
    /// Dim the slider and ignore input.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// Called with the new value while the thumb is dragged or the track is clicked.
    pub fn on_change(mut self, f: impl Fn(u32, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }
}

/// Track bounds and drag flag of a slider, kept in element state (not part of the app's data).
#[derive(Default)]
struct SliderCell {
    bounds: Cell<Option<Bounds<Pixels>>>,
    drag: Cell<bool>,
}

impl RenderOnce for Slider {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx).clone();
        let state = window.use_keyed_state(sub(&self.id, "state"), cx, |_, _| Rc::new(SliderCell::default()));
        let cell: Rc<SliderCell> = state.read(cx).clone();
        let (min, max, value, disabled) = (self.min, self.max, self.value, self.disabled);
        let frac = if max > min { (value - min) as f32 / (max - min) as f32 } else { 0. };
        let thumb = px(16.);
        let track_h = px(4.);

        let from_pos = {
            let cell = cell.clone();
            move |x: Pixels| -> Option<u32> {
                let b = cell.bounds.get()?;
                Some(slider_value(f32::from(x), f32::from(b.origin.x), f32::from(b.size.width), min, max))
            }
        };

        let (c_fill, c_track) = (t.accent, t.border);
        let fill = div().h_full().rounded(t.radius_full).bg(c_fill);
        let fill = tween(fill, sub(&self.id, "fill"), &t, frac, t.motion_fast, 0., |d, v| d.w(relative(v.clamp(0., 1.))));
        // The thumb travels inside a layer inset by half its size, so it never leaves the track.
        let thumb_dot = div()
            .absolute()
            .top(-(thumb - track_h) / 2.)
            .ml(-(thumb / 2.))
            .size(thumb)
            .rounded(t.radius_full)
            .bg(t.accent)
            .border_2()
            .border_color(t.bg_content)
            .shadow_sm();
        let thumb_dot = tween(thumb_dot, sub(&self.id, "thumb"), &t, frac, t.motion_fast, 0., |d, v| {
            d.left(relative(v.clamp(0., 1.)))
        });
        let thumb_el = div().absolute().top_0().bottom_0().left(thumb / 2.).right(thumb / 2.).child(thumb_dot);

        let on_change = self.on_change.clone();
        let track = div()
            .id(sub(&self.id, "track"))
            .relative()
            .w_full()
            .h(track_h)
            .rounded(t.radius_full)
            .bg(c_track)
            .child(div().size_full().overflow_hidden().rounded(t.radius_full).child(fill))
            .child(thumb_el)
            .child({
                let (cell, on_change, from_pos) = (cell.clone(), on_change.clone(), from_pos.clone());
                canvas(
                    {
                        let cell = cell.clone();
                        move |bounds, _, _| cell.bounds.set(Some(bounds))
                    },
                    move |_, _, window, _| {
                        let (cell1, cb1, fp1) = (cell.clone(), on_change.clone(), from_pos.clone());
                        window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
                            if phase != gpui::DispatchPhase::Bubble || !cell1.drag.get() {
                                return;
                            }
                            if ev.pressed_button != Some(MouseButton::Left) {
                                cell1.drag.set(false);
                                return;
                            }
                            if let (Some(v), Some(f)) = (fp1(ev.position.x), &cb1) {
                                f(v, window, cx);
                            }
                        });
                        let cell2 = cell.clone();
                        window.on_mouse_event(move |_: &MouseUpEvent, _, _, _| cell2.drag.set(false));
                    },
                )
                .absolute()
                .size_full()
            });
        // The hit area is taller than the visible track so it is easy to grab.
        let hit = div()
            .id(sub(&self.id, "hit"))
            .w_full()
            .h(px(22.))
            .flex()
            .items_center()
            .when(!disabled, |d| d.cursor_pointer())
            .when(!disabled, {
                let (cell, from_pos) = (cell.clone(), from_pos.clone());
                move |d| {
                    d.on_mouse_down(MouseButton::Left, move |ev: &MouseDownEvent, window, cx| {
                        cell.drag.set(true);
                        if let (Some(v), Some(f)) = (from_pos(ev.position.x), &on_change) {
                            f(v, window, cx);
                        }
                    })
                }
            })
            .child(track);
        let scale = div()
            .flex()
            .justify_between()
            .w_full()
            .pt(t.space_1)
            .text_size(t.text_xs)
            .text_color(t.text_faint)
            .children(self.scale.into_iter().map(|s| div().child(s)));
        div()
            .id(self.id)
            .w_full()
            .font_family(t.sans.clone())
            .when(disabled, |d| d.opacity(t.disabled_opacity))
            .child(hit)
            .child(scale)
    }
}

// ---------------------------------------------------------------------------
// Segmented control
// ---------------------------------------------------------------------------

/// A row of equal-width options with a thumb that slides to the selected one.
#[derive(IntoElement)]
pub struct Segmented {
    id: ElementId,
    options: Vec<(SharedString, Option<IconName>)>,
    selected: usize,
    on_select: Option<SelectHandler>,
}

impl Segmented {
    /// A control over `options` (label, optional icon) with `selected` chosen.
    pub fn new(id: impl Into<ElementId>, options: Vec<(SharedString, Option<IconName>)>, selected: usize) -> Self {
        Self { id: id.into(), options, selected, on_select: None }
    }
    /// Called with the index of the option clicked.
    pub fn on_select(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Segmented {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx).clone();
        let n = self.options.len().max(1);
        let sel = self.selected.min(n - 1);
        let inset = px(2.);
        let thumb = div().absolute().top(inset).bottom(inset).rounded(t.radius_sm).bg(t.surface_raised).border_1().border_color(t.border).shadow_sm();
        let thumb = tween(thumb, sub(&self.id, "thumb"), &t, sel as f32, t.motion_base, 0.15, move |d, v| {
            d.left(relative(v / n as f32)).w(relative(1. / n as f32))
        });
        let mut buttons = div().relative().flex().w_full().h_full();
        for (i, (label, icon)) in self.options.into_iter().enumerate() {
            let on = i == sel;
            let id = ElementId::from((self.id.clone(), SharedString::from(format!("opt-{i}"))));
            let b = div()
                .id(id)
                .flex_none().w(px(86.)).whitespace_nowrap()
                .flex()
                .items_center()
                .justify_center()
                .gap(t.space_1_5)
                .h_full()
                .rounded(t.radius_sm)
                .text_size(t.text_sm)
                .font_weight(if on { FontWeight::MEDIUM } else { FontWeight::NORMAL })
                .text_color(if on { t.text_strong } else { t.text_muted })
                .children(icon.map(|ic| Icon::new(ic).size(t.icon_sm).color(if on { t.accent_text } else { t.text_faint })))
                .child(label);
            let click = self.on_select.clone().map(|f| handler(move |_, w, cx| f(i, w, cx)));
            buttons = buttons.child(interactive(b, &t, false, click, Feel::none()));
        }
        div()
            .relative()
            .flex()
            .flex_none()
            .h(px(32.)).w(px(86. * n as f32 + 8.))
            .p(inset)
            .rounded(t.radius_md)
            .bg(t.surface_sunken)
            .border_1()
            .border_color(t.border)
            .font_family(t.sans.clone())
            .child(div().absolute().top(inset).bottom(inset).left(inset).right(inset).child(thumb))
            .child(buttons)
    }
}

// ---------------------------------------------------------------------------
// CheckRow
// ---------------------------------------------------------------------------

/// A checkbox with a title and an optional second line, clickable as a whole row.
#[derive(IntoElement)]
pub struct CheckRow {
    id: ElementId,
    checked: bool,
    title: SharedString,
    detail: Option<SharedString>,
    on_change: Option<Rc<dyn Fn(bool, &mut Window, &mut App) + 'static>>,
}

impl CheckRow {
    /// A row in the given state.
    pub fn new(id: impl Into<ElementId>, checked: bool, title: impl Into<SharedString>) -> Self {
        Self { id: id.into(), checked, title: title.into(), detail: None, on_change: None }
    }
    /// Fainter second line.
    pub fn detail(mut self, s: impl Into<SharedString>) -> Self {
        self.detail = Some(s.into());
        self
    }
    /// Called with the requested new value.
    pub fn on_change(mut self, f: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for CheckRow {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx).clone();
        let checked = self.checked;
        let (surface, border, accent, on_accent) = (t.surface, t.border_strong, t.accent, t.on_accent);
        let (icon_xs, size, radius, thick) = (t.icon_xs, t.checkbox_size, t.radius_xs, t.border_thick);
        let boxed = div().flex().flex_none().items_center().justify_center().size(size).mt(px(1.)).rounded(radius).border(thick);
        let boxed = tween_bool(boxed, sub(&self.id, "box"), &t, checked, t.motion_base, 0.35, move |d, v| {
            d.bg(blend(surface, accent, v)).border_color(blend(border, accent, v)).child(
                Icon::new(IconName::Check).size(icon_xs).color(on_accent).scale(0.4 + 0.6 * v.max(0.)).opacity(v.clamp(0., 1.)),
            )
        });
        let texts = div()
            .flex()
            .flex_col()
            .child(div().text_size(t.text_md).font_weight(FontWeight::MEDIUM).text_color(t.text_strong).child(self.title))
            .children(self.detail.map(|d| div().text_size(t.text_meta).text_color(t.text_faint).child(d)));
        let el = div().id(self.id).flex().items_start().gap(t.space_2_5).font_family(t.sans.clone()).child(boxed).child(texts);
        let click = self.on_change.map(|f| handler(move |_, w, cx| f(!checked, w, cx)));
        interactive(el, &t, false, click, Feel::none())
    }
}

// ---------------------------------------------------------------------------
// Settings rows, groups, danger zone
// ---------------------------------------------------------------------------

/// A row of a settings group: title, description and the control on the right.
#[derive(IntoElement)]
pub struct SettingsRow {
    title: SharedString,
    badge: Option<AnyElement>,
    description: Option<SharedString>,
    danger: bool,
    stacked: bool,
    control: Option<AnyElement>,
    extra: Vec<AnyElement>,
}

impl SettingsRow {
    /// A row with this title.
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self { title: title.into(), badge: None, description: None, danger: false, stacked: false, control: None, extra: Vec::new() }
    }
    /// Smaller text under the title.
    pub fn description(mut self, s: impl Into<SharedString>) -> Self {
        self.description = Some(s.into());
        self
    }
    /// A chip next to the title.
    pub fn badge(mut self, el: impl IntoElement) -> Self {
        self.badge = Some(el.into_any_element());
        self
    }
    /// Tint the title as destructive.
    pub fn danger(mut self, danger: bool) -> Self {
        self.danger = danger;
        self
    }
    /// The control, aligned to the right of the text.
    pub fn control(mut self, el: impl IntoElement) -> Self {
        self.control = Some(el.into_any_element());
        self
    }
    /// Full-width content under the text (the control then sits beside the title only).
    pub fn below(mut self, el: impl IntoElement) -> Self {
        self.stacked = true;
        self.extra.push(el.into_any_element());
        self
    }
}

impl RenderOnce for SettingsRow {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx).clone();
        let title = div()
            .flex()
            .items_center()
            .gap(t.space_2)
            .text_size(t.text_md)
            .font_weight(FontWeight::MEDIUM)
            .text_color(if self.danger { t.danger_text } else { t.text_strong })
            .child(self.title)
            .children(self.badge);
        let texts = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(t.space_0_5)
            .child(title)
            .children(self.description.map(|d| {
                div().text_size(t.text_sm).line_height(relative(t.line_normal)).text_color(t.text_muted).child(d)
            }));
        let head = div()
            .flex()
            .items_center()
            .gap(t.space_5)
            .child(texts)
            .children(self.control.map(|c| div().flex().flex_none().items_center().gap(t.space_2).child(c)));
        div()
            .flex()
            .flex_col()
            .gap(t.space_3)
            .px(t.space_4)
            .py(t.space_3_5)
            .font_family(t.sans.clone())
            .child(head)
            .children(self.extra)
    }
}

/// A card that stacks [`SettingsRow`]s (or any element) separated by hairlines.
#[derive(IntoElement)]
pub struct SettingsGroup {
    rows: Vec<AnyElement>,
    danger: bool,
}

impl SettingsGroup {
    /// An empty group; add rows with `.row(..)`.
    pub fn new() -> Self {
        Self { rows: Vec::new(), danger: false }
    }
    /// Append a row.
    pub fn row(mut self, el: impl IntoElement) -> Self {
        self.rows.push(el.into_any_element());
        self
    }
    /// Use the destructive look (red border and wash): the danger zone.
    pub fn danger(mut self, danger: bool) -> Self {
        self.danger = danger;
        self
    }
}

impl Default for SettingsGroup {
    fn default() -> Self {
        Self::new()
    }
}

impl RenderOnce for SettingsGroup {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx).clone();
        let (bg, border, line) = if self.danger {
            (t.danger_soft, t.danger_border, t.danger_border)
        } else {
            (t.surface, t.border, t.border_subtle)
        };
        let mut col = div().w_full().flex().flex_col().rounded(t.radius_lg).border_1().border_color(border).bg(bg).overflow_hidden();
        for (i, r) in self.rows.into_iter().enumerate() {
            if i > 0 {
                col = col.child(div().h_px().w_full().bg(line));
            }
            col = col.child(r);
        }
        col
    }
}

/// A titled block of a settings page: small uppercase heading and its content.
#[derive(IntoElement)]
pub struct SettingsSection {
    heading: Option<SharedString>,
    children: Vec<AnyElement>,
}

impl SettingsSection {
    /// A section with a heading.
    pub fn new(heading: impl Into<SharedString>) -> Self {
        Self { heading: Some(heading.into()), children: Vec::new() }
    }
    /// A section without heading.
    pub fn bare() -> Self {
        Self { heading: None, children: Vec::new() }
    }
    /// Add content.
    pub fn child(mut self, el: impl IntoElement) -> Self {
        self.children.push(el.into_any_element());
        self
    }
}

impl RenderOnce for SettingsSection {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx).clone();
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(t.space_2)
            .children(self.heading.map(|h| {
                div()
                    .px(t.space_1)
                    .text_size(t.text_caption)
                    .font_family(t.sans.clone())
                    .text_color(t.text_faint)
                    .child(h.to_uppercase())
            }))
            .children(self.children)
    }
}

// ---------------------------------------------------------------------------
// KeyGrid
// ---------------------------------------------------------------------------

/// The recovery key as numbered groups in a box; groups rise in one after another.
#[derive(IntoElement)]
pub struct KeyGrid {
    id: ElementId,
    groups: Vec<SharedString>,
    epoch: usize,
    columns: usize,
}

impl KeyGrid {
    /// A grid of key groups (four columns by default).
    pub fn new(id: impl Into<ElementId>, groups: Vec<SharedString>) -> Self {
        Self { id: id.into(), groups, epoch: 0, columns: 4 }
    }
    /// Animation epoch: change it to replay the staggered entrance.
    pub fn epoch(mut self, epoch: usize) -> Self {
        self.epoch = epoch;
        self
    }
    /// Groups per row.
    pub fn columns(mut self, n: usize) -> Self {
        self.columns = n.max(1);
        self
    }
}

impl RenderOnce for KeyGrid {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx).clone();
        let mut grid = div().w_full().flex().flex_col().gap(t.space_2);
        let mut it = self.groups.into_iter().enumerate().peekable();
        while it.peek().is_some() {
            let mut row = div().flex().gap(t.space_2).w_full();
            for _ in 0..self.columns {
                let Some((i, g)) = it.next() else {
                    row = row.child(div().flex_1());
                    continue;
                };
                let cell = div()
                    .flex_1()
                    .min_w_0()
                    .relative()
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(px(44.))
                    .rounded(t.radius_md)
                    .bg(t.surface_sunken)
                    .border_1()
                    .border_color(t.border_subtle)
                    .child(
                        div()
                            .absolute()
                            .top(px(3.))
                            .left(px(6.))
                            .text_size(t.text_2xs)
                            .text_color(t.text_faint)
                            .child((i + 1).to_string()),
                    )
                    .child(
                        div()
                            .font_family(t.mono.clone())
                            .text_size(t.text_xl)
                            .font_weight(FontWeight::BOLD)
                            .text_color(t.text_strong)
                            .child(g),
                    );
                let id = crate::motion::replay_id(format!("{:?}-g{i}", self.id), self.epoch);
                row = row.child(
                    div().flex_1().min_w_0().child(stagger(cell, id, &t, i, Duration::from_millis(45), Duration::from_millis(240))),
                );
            }
            grid = grid.child(row);
        }
        grid
    }
}

// ---------------------------------------------------------------------------
// Gallery
// ---------------------------------------------------------------------------

/// Every component of this module, live, for the component gallery.
pub fn gallery(window: &mut Window, cx: &mut App) -> AnyElement {
    let t = tokens(cx).clone();
    let slider = window.use_keyed_state("forms-gallery-slider", cx, |_, _| 15u32);
    let seg = window.use_keyed_state("forms-gallery-seg", cx, |_, _| 0usize);
    let radio = window.use_keyed_state("forms-gallery-radio", cx, |_, _| 0usize);
    let check = window.use_keyed_state("forms-gallery-check", cx, |_, _| true);
    let step = window.use_keyed_state("forms-gallery-step", cx, |_, _| 1usize);
    let epoch = window.use_keyed_state("forms-gallery-epoch", cx, |_, _| 0usize);

    let cell = |label: &str, body: AnyElement| {
        div()
            .flex()
            .flex_col()
            .gap(t.space_2)
            .w(px(420.))
            .child(div().text_size(t.text_xs).text_color(t.text_faint).child(label.to_string()))
            .child(body)
            .into_any_element()
    };

    let st = *step.read(cx);
    let names = ["Tu libreta", "Protección", "Contraseña", "Clave de recuperación"];
    let items: Vec<StepperItem> = names
        .iter()
        .enumerate()
        .map(|(i, n)| {
            StepperItem::new(*n, if i < st { StepState::Done } else if i == st { StepState::Current } else { StepState::Todo })
                .subtitle("Subtítulo")
        })
        .collect();
    let step_w = step.clone();
    let stepper = Stepper::new("g-stepper", items).on_select(move |i, _, cx| step_w.update(cx, |v, _| *v = i));

    let r = *radio.read(cx);
    let (ra, rb) = (radio.clone(), radio.clone());
    let radios = div()
        .flex()
        .flex_col()
        .gap(t.space_2)
        .child(
            RadioCard::new("g-radio-a", IconName::Lock, "Cifrada con contraseña", "Se abre solo con tu contraseña.", r == 0)
                .chip("Recomendada")
                .on_select(move |_, _, cx| ra.update(cx, |v, _| *v = 0)),
        )
        .child(
            RadioCard::new("g-radio-b", IconName::FileText, "Sin cifrar", "Se abre al instante.", r == 1)
                .on_select(move |_, _, cx| rb.update(cx, |v, _| *v = 1)),
        )
        .into_any_element();

    let strength = div()
        .flex()
        .flex_col()
        .gap(t.space_2)
        .child(StrengthMeter::new("g-str-1", 1, "Débil"))
        .child(StrengthMeter::new("g-str-2", 2, "Aceptable"))
        .child(StrengthMeter::new("g-str-4", 4, "Fuerte"))
        .into_any_element();

    let sv = *slider.read(cx);
    let sl = slider.clone();
    let slider_el = div()
        .flex()
        .flex_col()
        .gap(t.space_1)
        .child(div().text_size(t.text_sm).child(format!("{sv} min")))
        .child(
            Slider::new("g-slider", 1, 60, sv)
                .scale(["1 min", "15", "30", "60 min"])
                .on_change(move |v, _, cx| sl.update(cx, |x, _| *x = v)),
        )
        .into_any_element();

    let sg = seg.clone();
    let segmented = Segmented::new(
        "g-seg",
        vec![("Sistema".into(), Some(IconName::Monitor)), ("Oscuro".into(), Some(IconName::Moon)), ("Claro".into(), Some(IconName::Sun))],
        *seg.read(cx),
    )
    .on_select(move |i, _, cx| sg.update(cx, |x, _| *x = i))
    .into_any_element();

    let ck = check.clone();
    let check_el = CheckRow::new("g-check", *check.read(cx), "Entiendo lo que cambia")
        .detail("Una casilla con texto de apoyo.")
        .on_change(move |v, _, cx| ck.update(cx, |x, _| *x = v))
        .into_any_element();

    let settings = SettingsSection::new("Sección de ajustes")
        .child(
            SettingsGroup::new()
                .row(SettingsRow::new("Una opción").description("Con su descripción.").control(Segmented::new(
                    "g-set-seg",
                    vec![("Serif".into(), None), ("Sans".into(), None)],
                    0,
                )))
                .row(SettingsRow::new("Otra opción").description("Sin control a la derecha.")),
        )
        .into_any_element();
    let danger = SettingsSection::new("Zona de peligro")
        .child(
            SettingsGroup::new()
                .danger(true)
                .row(SettingsRow::new("Quitar contraseña").description("Una acción destructiva.").danger(true)),
        )
        .into_any_element();

    let ep = *epoch.read(cx);
    let ep_w = epoch.clone();
    let key = div()
        .flex()
        .flex_col()
        .gap(t.space_2)
        .child(KeyGrid::new(
            "g-key",
            ["ABCD", "EFGH", "JKMN", "PQRS", "TVWX", "YZ01", "2345", "6789"].iter().map(|g| SharedString::from(*g)).collect(),
        )
        .epoch(ep))
        .child(crate::prelude::Button::new("g-key-replay", "Repetir").sm().on_click(move |_, _, cx| ep_w.update(cx, |v, _| *v += 1)))
        .into_any_element();

    div()
        .flex()
        .flex_wrap()
        .gap(t.space_8)
        .child(cell("Stepper (clic en un paso hecho)", stepper.into_any_element()))
        .child(cell("RadioCard", radios))
        .child(cell("StrengthMeter", strength))
        .child(cell("Slider", slider_el))
        .child(cell("Segmented", segmented))
        .child(cell("CheckRow", check_el))
        .child(cell("SettingsSection / Group / Row", settings))
        .child(cell("Zona de peligro", danger))
        .child(cell("KeyGrid", key))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slider_value_snaps_and_clamps() {
        assert_eq!(slider_value(100., 100., 200., 1, 60), 1);
        assert_eq!(slider_value(300., 100., 200., 1, 60), 60);
        assert_eq!(slider_value(200., 100., 200., 1, 60), 31); // halfway: 1 + round(29.5) = 31
        assert_eq!(slider_value(-50., 100., 200., 1, 60), 1);
        assert_eq!(slider_value(900., 100., 200., 1, 60), 60);
        assert_eq!(slider_value(10., 0., 0., 1, 60), 1);
    }
}
