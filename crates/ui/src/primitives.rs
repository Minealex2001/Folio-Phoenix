//! Primitive controls: buttons, chips, form controls, avatars, pills, progress,
//! dividers, input frame and tooltip. Everything reads [`crate::tokens`].

use gpui::{
    AnyElement, AnyView, App, ClickEvent, ElementId, FontWeight, Hsla, IntoElement,
    ParentElement, Pixels, Render, RenderOnce, SharedString, Styled, Window, div, prelude::*, px, relative, transparent_black,
};

use crate::interact::{Feel, Handler, Live, alive, focus_ring, handler, just_pressed, lively, replaced};
use crate::motion::{Edge, fade, fade_color, glided, glided_bool, pulse, slide_in, tween};
use crate::{Icon, IconName, Tokens, mix, tokens};

type ClickHandler = Handler;
type ChangeHandler = std::rc::Rc<dyn Fn(bool, &mut Window, &mut App) + 'static>;

// ---------------------------------------------------------------------------
// Shared helpers
// ---------------------------------------------------------------------------

/// Control size shared by buttons, icon buttons, avatars and input frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ControlSize {
    /// `control_sm` high.
    Sm,
    /// `control_snug` high (28, composer buttons).
    Snug,
    /// `control_md` high (default).
    #[default]
    Md,
    /// `control_field` high (34, the sidebar search button).
    Field,
    /// `control_lg` high.
    Lg,
    /// The one big button of a screen (44) and the fields of the first use.
    Xl,
}

impl ControlSize {
    fn height(self, t: &Tokens) -> Pixels {
        match self {
            ControlSize::Sm => t.control_sm,
            ControlSize::Snug => t.control_snug,
            ControlSize::Md => t.control_md,
            ControlSize::Field => t.control_field,
            ControlSize::Lg => t.control_lg,
            ControlSize::Xl => t.control_lg + t.space_2,
        }
    }
    fn text(self, t: &Tokens) -> Pixels {
        match self {
            ControlSize::Sm => t.text_xs,
            ControlSize::Snug | ControlSize::Md | ControlSize::Field | ControlSize::Lg => t.text_md,
            ControlSize::Xl => t.text_body,
        }
    }
    fn icon(self, t: &Tokens) -> Pixels {
        match self {
            ControlSize::Sm | ControlSize::Snug => t.icon_sm,
            ControlSize::Md | ControlSize::Field => t.icon_md,
            ControlSize::Lg | ControlSize::Xl => t.icon_lg,
        }
    }
    fn pad(self, t: &Tokens) -> Pixels {
        match self {
            ControlSize::Sm | ControlSize::Snug | ControlSize::Field => t.space_2_5,
            ControlSize::Md => t.space_3,
            ControlSize::Lg => t.space_4,
            ControlSize::Xl => t.space_5,
        }
    }
}

/// Semantic colour of a status chip, pill, dot or progress bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Tone {
    /// The user's accent colour.
    #[default]
    Accent,
    /// Neutral grey.
    Neutral,
    /// Errors, recording.
    Danger,
    /// Cautions.
    Warning,
    /// Informational.
    Info,
    /// Success.
    Success,
}

impl Tone {
    fn color(self, t: &Tokens) -> Hsla {
        match self {
            Tone::Accent => t.accent,
            Tone::Neutral => t.text_faint,
            Tone::Danger => t.danger,
            Tone::Warning => t.warning,
            Tone::Info => t.info,
            Tone::Success => t.success,
        }
    }
}

/// Clamp to 0..=1, treating NaN as 0.
fn clamp01(v: f32) -> f32 {
    if v.is_nan() { 0. } else { v.clamp(0., 1.) }
}

/// First alphanumeric character of a name, upper-cased (or `?`).
fn initial(name: &str) -> String {
    name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect()).unwrap_or_else(|| "?".into())
}

/// Stable palette slot for a name.
fn palette_index(name: &str, len: usize) -> usize {
    let h = name.bytes().fold(5381u32, |h, b| h.wrapping_mul(33).wrapping_add(b as u32));
    (h as usize) % len.max(1)
}

fn sub(id: &ElementId, name: &'static str) -> ElementId {
    ElementId::from((id.clone(), SharedString::from(name)))
}

// ---------------------------------------------------------------------------
// Button
// ---------------------------------------------------------------------------

/// Visual style of a [`Button`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ButtonVariant {
    /// Accent fill.
    Primary,
    /// Surface fill with a border.
    #[default]
    Secondary,
    /// No fill, no border until hovered.
    Ghost,
    /// Border only.
    Outline,
    /// Destructive action.
    Danger,
}

struct Look {
    bg: Hsla,
    fg: Hsla,
    border: Hsla,
    hover_bg: Hsla,
    hover_fg: Hsla,
    hover_border: Hsla,
    active_bg: Hsla,
}

fn button_look(t: &Tokens, v: ButtonVariant) -> Look {
    let none = transparent_black();
    match v {
        ButtonVariant::Primary => Look {
            bg: t.accent,
            fg: t.on_accent,
            border: none,
            hover_bg: mix(t.text_strong, t.accent, 0.14),
            hover_fg: t.on_accent,
            hover_border: none,
            active_bg: mix(t.text_strong, t.accent, 0.26),
        },
        ButtonVariant::Secondary => Look {
            bg: t.surface,
            fg: t.text,
            border: t.border,
            hover_bg: t.surface_hover,
            hover_fg: t.text_strong,
            hover_border: t.border_strong,
            active_bg: t.chip,
        },
        ButtonVariant::Ghost => Look {
            bg: none,
            fg: t.text_secondary,
            border: none,
            hover_bg: t.surface_hover,
            hover_fg: t.text_strong,
            hover_border: none,
            active_bg: t.chip,
        },
        ButtonVariant::Outline => Look {
            bg: none,
            fg: t.text,
            border: t.border_strong,
            hover_bg: t.surface_hover,
            hover_fg: t.text_strong,
            hover_border: t.border_strong,
            active_bg: t.chip,
        },
        ButtonVariant::Danger => Look {
            bg: t.danger_soft,
            fg: t.danger_text,
            border: t.danger_border,
            hover_bg: mix(t.danger, t.danger_soft, 0.2),
            hover_fg: t.danger_text,
            hover_border: t.danger,
            active_bg: mix(t.danger, t.danger_soft, 0.32),
        },
    }
}

/// A text button with optional leading and trailing icons.
#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    label: SharedString,
    variant: ButtonVariant,
    size: ControlSize,
    icon: Option<IconName>,
    trailing_icon: Option<IconName>,
    wide: bool,
    brand: Option<Hsla>,
    disabled: bool,
    busy: bool,
    tooltip: Option<SharedString>,
    on_click: Option<ClickHandler>,
}

impl Button {
    /// A secondary, medium button.
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            variant: ButtonVariant::default(),
            size: ControlSize::Md,
            icon: None,
            trailing_icon: None,
            wide: false,
            brand: None,
            disabled: false,
            busy: false,
            tooltip: None,
            on_click: None,
        }
    }
    /// Choose the visual variant.
    pub fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }
    /// Shorthand for the primary variant.
    pub fn primary(self) -> Self {
        self.variant(ButtonVariant::Primary)
    }
    /// Shorthand for the ghost variant.
    pub fn ghost(self) -> Self {
        self.variant(ButtonVariant::Ghost)
    }
    /// Shorthand for the outline variant.
    pub fn outline(self) -> Self {
        self.variant(ButtonVariant::Outline)
    }
    /// Shorthand for the danger variant.
    pub fn danger(self) -> Self {
        self.variant(ButtonVariant::Danger)
    }
    /// Choose the size.
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }
    /// Small (`control_sm`).
    pub fn wide(mut self) -> Self {
        self.wide = true;
        self
    }
    /// Small.
    pub fn sm(self) -> Self {
        self.size(ControlSize::Sm)
    }
    /// Icon before the label.
    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }
    /// Icon after the label.
    pub fn trailing_icon(mut self, icon: IconName) -> Self {
        self.trailing_icon = Some(icon);
        self
    }
    /// Fill with another service's colour (a primary button in, say, Teams purple) with white text.
    /// Only for actions that open that service, so its colour says where the click goes.
    pub fn brand(mut self, color: Hsla) -> Self {
        self.brand = Some(color);
        self
    }
    /// Dim the button and ignore input.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// Its action is under way: the leading icon becomes a spinner and clicks are ignored.
    pub fn busy(mut self, busy: bool) -> Self {
        self.busy = busy;
        self
    }
    /// Tooltip text shown on hover.
    pub fn tooltip(mut self, text: impl Into<SharedString>) -> Self {
        self.tooltip = Some(text.into());
        self
    }
    /// Called on click or Enter/Space when focused.
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(handler(f));
        self
    }
}

impl RenderOnce for Button {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = &tokens(cx).clone();
        let look = match self.brand {
            Some(c) => {
                let white = gpui::white();
                Look {
                    bg: c,
                    fg: white,
                    border: transparent_black(),
                    hover_bg: mix(white, c, 0.12),
                    hover_fg: white,
                    hover_border: transparent_black(),
                    active_bg: mix(gpui::black(), c, 0.18),
                }
            }
            None => button_look(t, self.variant),
        };
        let icon_size = if self.size == ControlSize::Sm { t.icon_sm } else { t.icon_md };
        let feel = Feel {
            hover_bg: Some(look.hover_bg),
            hover_fg: Some(look.hover_fg),
            hover_border: Some(look.hover_border),
            active_bg: Some(look.active_bg),
        };
        let lead = if self.busy { Some(IconName::LoaderCircle) } else { self.icon };
        let pop = replaced(sub(&self.id, "icon"), lead, t, window, cx);
        let el = div()
            .id(self.id)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .gap(t.space_1_5)
            .h(self.size.height(t))
            .px(self.size.pad(t))
            .rounded(if self.size == ControlSize::Xl { t.radius_lg } else { t.radius_sm })
            .border_1()
            .border_color(look.border)
            .bg(look.bg)
            .text_color(look.fg)
            .font_family(t.sans.clone())
            .text_size(self.size.text(t))
            .whitespace_nowrap()
            .when(self.wide, |d| d.w_full().flex_shrink(1.).min_w_0());
        let (el, live) = if self.busy && !self.disabled {
            (crate::interact::resting(el, t, window, cx), Live::default())
        } else {
            alive(el, t, self.disabled, self.on_click, feel, window, cx)
        };
        // Icons follow the label as it lights up.
        let ink = fade(look.fg, look.hover_fg, live.hover);
        let busy = self.busy;
        el.children(lead.map(|i| {
            let icon = Icon::new(i).size(icon_size).color(ink);
            if busy { icon.spin(true).into_any_element() } else { lively(icon, i, Live { pop, ..live }) }
        }))
            .child(self.label)
            .children(self.trailing_icon.map(|i| lively(Icon::new(i).size(icon_size).color(ink), i, live)))
            .when_some(self.tooltip, |d, text| d.tooltip(Tooltip::text(text)))
    }
}

// ---------------------------------------------------------------------------
// IconButton
// ---------------------------------------------------------------------------

/// A square button holding one icon.
#[derive(IntoElement)]
pub struct IconButton {
    id: ElementId,
    icon: IconName,
    size: ControlSize,
    filled: bool,
    selected: bool,
    disabled: bool,
    spin: bool,
    tooltip: Option<SharedString>,
    on_click: Option<ClickHandler>,
}

impl IconButton {
    /// A ghost, medium icon button.
    pub fn new(id: impl Into<ElementId>, icon: IconName) -> Self {
        Self {
            id: id.into(),
            icon,
            size: ControlSize::Md,
            filled: false,
            selected: false,
            disabled: false,
            spin: false,
            tooltip: None,
            on_click: None,
        }
    }
    /// Spin the icon while something it started is working (still with «Reducir movimiento»).
    pub fn spin(mut self, spin: bool) -> Self {
        self.spin = spin;
        self
    }
    /// Choose the size.
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }
    /// Small (`control_sm`).
    pub fn sm(self) -> Self {
        self.size(ControlSize::Sm)
    }
    /// Accent-filled variant (the send button).
    pub fn filled(mut self) -> Self {
        self.filled = true;
        self
    }
    /// Show the pressed/selected look (toggle buttons).
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }
    /// Dim the button and ignore input.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// Tooltip text shown on hover.
    pub fn tooltip(mut self, text: impl Into<SharedString>) -> Self {
        self.tooltip = Some(text.into());
        self
    }
    /// Called on click or Enter/Space when focused.
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(handler(f));
        self
    }
}

impl RenderOnce for IconButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = &tokens(cx).clone();
        let (bg, fg, hover_fg, hover_bg, active_bg) = if self.filled {
            (t.accent, t.on_accent, t.on_accent, mix(t.text_strong, t.accent, 0.14), mix(t.text_strong, t.accent, 0.26))
        } else if self.selected {
            (t.accent_soft, t.accent, t.accent, t.accent_soft, t.accent_highlight)
        } else {
            (transparent_black(), t.text_secondary, t.text_strong, t.surface_hover, t.chip)
        };
        let pop = replaced(sub(&self.id, "icon"), Some(self.icon), t, window, cx);
        let fg = fade_color(sub(&self.id, "ink"), t, fg, window, cx);
        let el = div()
            .id(self.id)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(self.size.height(t))
            .rounded(t.radius_sm)
            .bg(bg);
        let (el, live) = alive(el, t, self.disabled, self.on_click, Feel::bg(hover_bg, active_bg), window, cx);
        let icon = Icon::new(self.icon).size(self.size.icon(t)).color(fade(fg, hover_fg, live.hover));
        el.child(if self.spin { icon.spin(true).into_any_element() } else { lively(icon, self.icon, Live { pop, ..live }) })
            .when_some(self.tooltip, |d, text| d.tooltip(Tooltip::text(text)))
    }
}

// ---------------------------------------------------------------------------
// Chip, StatusChip, Counter, Kbd
// ---------------------------------------------------------------------------

/// A small neutral tag such as "#producto".
#[derive(IntoElement)]
pub struct Chip {
    label: SharedString,
    icon: Option<IconName>,
    selected: bool,
    solid: bool,
    on_click: Option<(ElementId, ClickHandler)>,
}

impl Chip {
    /// A neutral chip.
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self { label: label.into(), icon: None, selected: false, solid: false, on_click: None }
    }
    /// Make it a choice that can be clicked; `id` must be unique among its siblings.
    pub fn on_click(mut self, id: impl Into<ElementId>, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some((id.into(), handler(f)));
        self
    }
    /// When selected, fill with the solid accent instead of the soft tint (for chips that sit
    /// on an accent-tinted surface, where the soft tint would not stand out).
    pub fn solid(mut self, solid: bool) -> Self {
        self.solid = solid;
        self
    }
    /// Leading icon.
    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }
    /// Accent-tinted look.
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }
}

impl RenderOnce for Chip {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = &tokens(cx).clone();
        let (bg, fg) = match (self.selected, self.solid) {
            (true, true) => (t.accent, t.on_accent),
            (true, false) => (t.accent_soft, t.text_strong),
            _ => (t.chip, t.text_secondary),
        };
        let chip = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(t.space_1)
            .px(t.space_2)
            .py(t.space_0_5)
            .rounded(t.radius_sm)
            .bg(bg)
            .text_color(fg)
            .font_family(t.sans.clone())
            .text_size(t.text_xs)
            .whitespace_nowrap();
        let icon = self.icon.map(|i| Icon::new(i).size(t.icon_xs).color(fg));
        let Some((id, h)) = self.on_click else { return chip.children(icon).child(self.label).into_any_element() };
        let feel = match (self.selected, self.solid) {
            (true, true) => Feel::bg(mix(t.text_strong, t.accent, 0.14), mix(t.text_strong, t.accent, 0.26)),
            (true, false) => Feel::bg(t.accent_highlight, t.accent_highlight),
            _ => Feel { hover_fg: Some(t.text_strong), ..Feel::bg(mix(t.text_strong, t.chip, 0.08), mix(t.text_strong, t.chip, 0.14)) },
        };
        let (chip, _) = alive(chip.id(id), t, false, Some(h), feel, window, cx);
        chip.children(icon).child(self.label).into_any_element()
    }
}

/// A filled status label such as "En desarrollo".
#[derive(IntoElement)]
pub struct StatusChip {
    label: SharedString,
    tone: Tone,
    icon: Option<IconName>,
}

impl StatusChip {
    /// An accent status chip.
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self { label: label.into(), tone: Tone::Accent, icon: None }
    }
    /// Choose the tone.
    pub fn tone(mut self, tone: Tone) -> Self {
        self.tone = tone;
        self
    }
    /// Leading icon.
    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }
}

impl RenderOnce for StatusChip {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let (bg, fg) = match self.tone {
            Tone::Neutral => (t.chip, t.text_secondary),
            tone => (tone.color(t), t.on_accent),
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(t.space_1)
            .px(t.space_2)
            .py(t.space_0_5)
            .rounded(t.radius_sm)
            .bg(bg)
            .text_color(fg)
            .font_family(t.sans.clone())
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(t.text_xs)
            .whitespace_nowrap()
            .children(self.icon.map(|i| Icon::new(i).size(t.icon_xs).color(fg)))
            .child(self.label)
    }
}

/// A small count badge such as the "3" in the navigation.
#[derive(IntoElement)]
pub struct Counter {
    value: SharedString,
    accent: bool,
    id: Option<ElementId>,
}

impl Counter {
    /// A neutral counter; accepts numbers or text.
    pub fn new(value: impl ToString) -> Self {
        Self { value: value.to_string().into(), accent: false, id: None }
    }
    /// Roll to each new value (up when it grows, down when it shrinks); `id` must be unique among its siblings.
    pub fn animated(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }
    /// Accent-filled look.
    pub fn accent(mut self, accent: bool) -> Self {
        self.accent = accent;
        self
    }
}

/// Whether a counter going from `old` to `new` rolls up (it grew, or it is not a number).
fn rolls_up(old: &str, new: &str) -> bool {
    match (old.parse::<f64>(), new.parse::<f64>()) {
        (Ok(a), Ok(b)) => b >= a,
        _ => true,
    }
}

/// What an animated [`Counter`] remembers: its value, the one before, and how many times it has changed.
struct Roll {
    value: SharedString,
    old: SharedString,
    turn: usize,
}

impl RenderOnce for Counter {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = &tokens(cx).clone();
        let (bg, fg) = if self.accent { (t.accent, t.on_accent) } else { (t.chip, t.text_secondary) };
        let pill = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .min_w(t.icon_lg)
            .h(t.icon_lg)
            .px(t.space_1_5)
            .rounded(t.radius_full)
            .bg(bg)
            .text_color(fg)
            .font_family(t.sans.clone())
            .text_size(t.text_caption);
        let Some(id) = self.id else { return pill.child(self.value) };
        let value = self.value;
        let state = window.use_keyed_state(sub(&id, "roll"), cx, |_, _| Roll { value: value.clone(), old: value.clone(), turn: 0 });
        if state.read(cx).value != value {
            state.update(cx, |r, _| {
                r.old = std::mem::replace(&mut r.value, value.clone());
                r.turn += 1;
            });
        }
        let (old, turn) = {
            let r = state.read(cx);
            (r.old.clone(), r.turn)
        };
        // The spring runs from one whole turn to the next; in between, the old value leaves and the new one enters.
        let left = turn as f32 - glided(id, t, turn as f32, t.motion_slow, 0., window, cx);
        if left <= 0. {
            return pill.child(value);
        }
        let (left, h) = (left.min(1.), f32::from(t.icon_lg));
        let way = if rolls_up(&old, &value) { 1. } else { -1. };
        pill.relative()
            .overflow_hidden()
            .child(div().relative().top(px(way * h * left)).opacity(1. - left).child(value))
            .child(div().absolute().inset_0().flex().items_center().justify_center().top(px(way * h * (left - 1.))).opacity(left).child(old))
    }
}

/// A keyboard hint such as "Ctrl K".
#[derive(IntoElement)]
pub struct Kbd {
    keys: SharedString,
}

impl Kbd {
    /// A keyboard hint showing `keys` as given.
    pub fn new(keys: impl Into<SharedString>) -> Self {
        Self { keys: keys.into() }
    }
}

impl RenderOnce for Kbd {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        div()
            .flex()
            .flex_none()
            .items_center()
            .px(t.space_1_5)
            .rounded(t.radius_xs)
            .border_1()
            .border_color(t.border_strong)
            .text_color(t.text_faint)
            .font_family(t.sans.clone())
            .text_size(t.text_caption)
            .whitespace_nowrap()
            .child(self.keys)
    }
}

// ---------------------------------------------------------------------------
// Checkbox, Switch, Radio
// ---------------------------------------------------------------------------

/// A checkbox with an optional label. Stateless: pass `checked` in, receive the new value.
#[derive(IntoElement)]
pub struct Checkbox {
    id: ElementId,
    checked: bool,
    disabled: bool,
    label: Option<SharedString>,
    on_change: Option<ChangeHandler>,
}

impl Checkbox {
    /// A checkbox in the given state.
    pub fn new(id: impl Into<ElementId>, checked: bool) -> Self {
        Self { id: id.into(), checked, disabled: false, label: None, on_change: None }
    }
    /// Text shown beside the box.
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }
    /// Dim the control and ignore input.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// Called with the requested new value.
    pub fn on_change(mut self, f: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(std::rc::Rc::new(f));
        self
    }
}

/// The box of a [`Checkbox`] (and of rows that hold one): the tick is drawn from left to right, the box gives
/// under the finger and swells a little when it is ticked. `v` is the state, 0..=1 with a slight overshoot.
pub(crate) fn tick_box(t: &Tokens, v: f32, live: Live) -> gpui::Div {
    let full = t.checkbox_size;
    let side = full * (1. - 0.1 * live.press + 0.35 * (v - 1.).max(0.));
    let border = fade(t.border_strong, t.text_faint, live.hover);
    let drawn = v.clamp(0., 1.);
    // The tick keeps its place while the box around it changes size.
    let tick = div().absolute().inset_0().flex().items_center().justify_center().child(
        div().relative().flex_none().size(t.icon_xs).child(
            div().absolute().top_0().left_0().h_full().w(t.icon_xs * drawn).overflow_hidden().child(Icon::new(IconName::Check).size(t.icon_xs).color(t.on_accent)),
        ),
    );
    div()
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(full)
        .child(div().flex_none().size(side).rounded(t.radius_xs).border(t.border_thick).bg(fade(t.surface, t.accent, v)).border_color(fade(border, t.accent, v)))
        .when(drawn > 0., |d| d.child(tick))
}

impl RenderOnce for Checkbox {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = &tokens(cx).clone();
        let (checked, disabled) = (self.checked, self.disabled);
        let v = glided_bool(sub(&self.id, "box"), t, checked, t.motion_slow, 0.35, window, cx);
        let el = div()
            .id(self.id)
            .flex()
            .flex_none()
            .items_center()
            .gap(t.space_2)
            .rounded(t.radius_xs)
            .font_family(t.sans.clone())
            .text_size(t.text_md)
            .text_color(t.text);
        let click = self.on_change.map(|f| handler(move |_, w, cx| f(!checked, w, cx)));
        let (el, live) = still_alive(el, t, disabled, click, window, cx);
        el.child(tick_box(t, v, live)).children(self.label)
    }
}

/// [`alive`] for a control whose mark moves but whose body stays put (checkbox, switch, radio, slider cards):
/// no colours of its own and no sinking.
pub(crate) fn still_alive(el: gpui::Stateful<gpui::Div>, t: &Tokens, disabled: bool, on_click: Option<Handler>, window: &mut Window, cx: &mut App) -> (gpui::Stateful<gpui::Div>, Live) {
    let (el, live) = alive(el, t, disabled, on_click, Feel::none(), window, cx);
    (el.top(px(0.)), live)
}

/// An on/off switch. Stateless: pass `on` in, receive the new value.
#[derive(IntoElement)]
pub struct Switch {
    id: ElementId,
    on: bool,
    disabled: bool,
    label: Option<SharedString>,
    on_change: Option<ChangeHandler>,
}

impl Switch {
    /// A switch in the given state.
    pub fn new(id: impl Into<ElementId>, on: bool) -> Self {
        Self { id: id.into(), on, disabled: false, label: None, on_change: None }
    }
    /// Text shown beside the switch.
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }
    /// Dim the control and ignore input.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// Called with the requested new value.
    pub fn on_change(mut self, f: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(std::rc::Rc::new(f));
        self
    }
}

/// Left edge and width of a switch's thumb. `v` is the state (0..=1, overshooting), `press` how far it is held:
/// it stretches while held and while it travels, and flattens against the end it runs into.
fn thumb_shape(v: f32, press: f32, thumb: f32, travel: f32) -> (f32, f32) {
    let on = v.clamp(0., 1.);
    let stretch = 4. * press.max(0.) + 4. * (on * std::f32::consts::PI).sin() * (1. - press.clamp(0., 1.));
    let over = (v - on).abs() * travel;
    let w = (thumb + stretch - over).max(thumb * 0.7);
    // Anchored to the end it is at, so it grows toward the middle.
    (on * (travel + thumb - w), w)
}

impl RenderOnce for Switch {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = &tokens(cx).clone();
        let (on, disabled) = (self.on, self.disabled);
        let v = glided_bool(sub(&self.id, "track"), t, on, t.motion_slow, 0.28, window, cx);
        let el = div()
            .id(self.id)
            .flex()
            .flex_none()
            .items_center()
            .gap(t.space_2)
            .rounded(t.radius_full)
            .font_family(t.sans.clone())
            .text_size(t.text_md)
            .text_color(t.text);
        let click = self.on_change.map(|f| handler(move |_, w, cx| f(!on, w, cx)));
        let (el, live) = still_alive(el, t, disabled, click, window, cx);
        let travel = t.switch_width - t.switch_thumb - (t.space_0_5 + px(1.)) * 2.;
        let (x, w) = thumb_shape(v, live.press, f32::from(t.switch_thumb), f32::from(travel));
        let track = div()
            .flex()
            .flex_none()
            .items_center()
            .w(t.switch_width)
            .h(t.switch_height)
            .p(t.space_0_5)
            .rounded(t.radius_full)
            .border_1()
            .bg(fade(fade(t.chip, t.accent, v), t.text_strong, 0.08 * live.hover))
            .border_color(fade(fade(t.border_strong, t.text_faint, live.hover), t.accent, v))
            .child(div().flex_none().ml(px(x)).w(px(w)).h(t.switch_thumb).rounded(t.radius_full).bg(fade(t.text_secondary, t.on_accent, v)));
        el.child(track).children(self.label)
    }
}

/// A radio button. Grouping is the caller's business; `on_select` fires when chosen.
#[derive(IntoElement)]
pub struct Radio {
    id: ElementId,
    selected: bool,
    disabled: bool,
    label: Option<SharedString>,
    on_select: Option<ClickHandler>,
}

impl Radio {
    /// A radio in the given state.
    pub fn new(id: impl Into<ElementId>, selected: bool) -> Self {
        Self { id: id.into(), selected, disabled: false, label: None, on_select: None }
    }
    /// Text shown beside the radio.
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }
    /// Dim the control and ignore input.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// Called when the user picks this option.
    pub fn on_select(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(handler(f));
        self
    }
}

/// The circle of a [`Radio`] (and of the cards that hold one): the dot grows from its centre with a small bounce.
pub(crate) fn radio_dot(t: &Tokens, side: Pixels, dot: Pixels, v: f32, live: Live) -> gpui::Div {
    let ring = fade(t.border_strong, t.text_faint, live.hover);
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(side)
        .rounded(t.radius_full)
        .border_1()
        .border_color(fade(ring, t.accent, v))
        .bg(t.surface)
        .when(v > 0.02, |d| d.child(div().flex_none().size(dot * (v * (1. - 0.2 * live.press))).rounded(t.radius_full).bg(t.accent)))
}

impl RenderOnce for Radio {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = &tokens(cx).clone();
        let v = glided_bool(sub(&self.id, "dot"), t, self.selected, t.motion_slow, 0.35, window, cx);
        let el = div()
            .id(self.id)
            .flex()
            .flex_none()
            .items_center()
            .gap(t.space_2)
            .rounded(t.radius_full)
            .font_family(t.sans.clone())
            .text_size(t.text_md)
            .text_color(t.text);
        let (el, live) = still_alive(el, t, self.disabled, self.on_select, window, cx);
        el.child(radio_dot(t, t.icon_md, t.space_2, v, live)).children(self.label)
    }
}

// ---------------------------------------------------------------------------
// Avatar, AvatarStack
// ---------------------------------------------------------------------------

fn avatar_color(t: &Tokens, name: &str) -> Hsla {
    let palette = [t.accent, t.info, t.warning, t.violet, t.danger];
    palette[palette_index(name, palette.len())]
}

fn avatar_side(t: &Tokens, size: ControlSize) -> (Pixels, Pixels) {
    match size {
        ControlSize::Sm => (t.icon_xl, t.text_2xs),
        ControlSize::Md | ControlSize::Snug => (t.control_md, t.text_sm),
        ControlSize::Field | ControlSize::Lg | ControlSize::Xl => (t.control_lg, t.text_md),
    }
}

/// A circle with the initial of a name.
#[derive(IntoElement)]
pub struct Avatar {
    name: SharedString,
    size: ControlSize,
    diameter: Option<Pixels>,
    color: Option<Hsla>,
    text_color: Option<Hsla>,
    soft: bool,
    ring: Option<Hsla>,
}

impl Avatar {
    /// An avatar for `name`; its colour is derived from the name.
    pub fn new(name: impl Into<SharedString>) -> Self {
        Self { name: name.into(), size: ControlSize::Md, diameter: None, color: None, text_color: None, soft: false, ring: None }
    }
    /// Choose the size (Sm 22, Md 30, Lg 36).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }
    /// Override the fill colour.
    pub fn color(mut self, color: Hsla) -> Self {
        self.color = Some(color);
        self
    }
    /// Override the diameter (the text size still follows `size`).
    pub fn diameter(mut self, diameter: Pixels) -> Self {
        self.diameter = Some(diameter);
        self
    }
    /// Soft accent look: `accent_soft` fill with `accent_text` initial (the account avatar).
    pub fn soft(mut self) -> Self {
        self.color = None;
        self.text_color = None;
        self.soft = true;
        self
    }
    /// Draw a ring of this colour around the circle (use the background colour).
    pub fn ring(mut self, ring: Hsla) -> Self {
        self.ring = Some(ring);
        self
    }
}

impl RenderOnce for Avatar {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let (side, text) = avatar_side(t, self.size);
        let (bg, fg) = if self.soft {
            (t.accent_soft, t.accent_text)
        } else {
            (self.color.unwrap_or_else(|| avatar_color(t, &self.name)), self.text_color.unwrap_or(t.on_accent))
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(self.diameter.unwrap_or(side))
            .rounded(t.radius_full)
            .bg(bg)
            .text_color(fg)
            .font_family(t.sans.clone())
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(text)
            .when_some(self.ring, |d, ring| d.border_2().border_color(ring))
            .child(initial(&self.name))
    }
}

/// Overlapping avatars with a ring in the background colour and a "+N" overflow.
#[derive(IntoElement)]
pub struct AvatarStack {
    names: Vec<SharedString>,
    size: ControlSize,
    ring: Hsla,
    max: usize,
}

impl AvatarStack {
    /// A stack for these names; `ring` must be the colour behind the stack.
    pub fn new(names: impl IntoIterator<Item = impl Into<SharedString>>, ring: Hsla) -> Self {
        Self { names: names.into_iter().map(Into::into).collect(), size: ControlSize::Sm, ring, max: 4 }
    }
    /// Choose the size.
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }
    /// Show at most `max` avatars, then "+N".
    pub fn max(mut self, max: usize) -> Self {
        self.max = max.max(1);
        self
    }
}

impl RenderOnce for AvatarStack {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let (side, text) = avatar_side(t, self.size);
        let shown = self.names.len().min(self.max);
        let extra = self.names.len() - shown;
        let overlap = -t.space_1_5;
        let (chip, chip_fg, font) = (t.chip, t.text_secondary, t.sans.clone());
        let radius = t.radius_full;
        let ring = self.ring;
        div()
            .flex()
            .flex_none()
            .items_center()
            .children(self.names.into_iter().take(shown).enumerate().map(|(i, name)| {
                div().when(i > 0, move |d| d.ml(overlap)).child(Avatar::new(name).size(self.size).ring(ring))
            }))
            .when(extra > 0, move |d| {
                d.child(
                    div()
                        .ml(overlap)
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(side)
                        .rounded(radius)
                        .border_2()
                        .border_color(ring)
                        .bg(chip)
                        .text_color(chip_fg)
                        .font_family(font)
                        .text_size(text)
                        .child(format!("+{extra}")),
                )
            })
    }
}

// ---------------------------------------------------------------------------
// Pill, StatusDot
// ---------------------------------------------------------------------------

/// A small round status dot, optionally pulsing (recording).
#[derive(IntoElement)]
pub struct StatusDot {
    tone: Tone,
    large: bool,
    pulsing: bool,
}

impl StatusDot {
    /// A dot of the given tone.
    pub fn new(tone: Tone) -> Self {
        Self { tone, large: false, pulsing: false }
    }
    /// Use the larger size.
    pub fn large(mut self, large: bool) -> Self {
        self.large = large;
        self
    }
    /// Fade gently in and out (ignored when `reduce_motion` is set).
    pub fn pulsing(mut self, pulsing: bool) -> Self {
        self.pulsing = pulsing;
        self
    }
}

impl RenderOnce for StatusDot {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let side = if self.large { t.space_2 } else { t.status_dot };
        let dot = div().flex_none().size(side).rounded(t.radius_full).bg(self.tone.color(t));
        if self.pulsing {
            pulse(dot, "status-dot-pulse", t, 0.4).into_any_element()
        } else {
            dot.into_any_element()
        }
    }
}

/// A fully rounded button with a status dot (the "Reunión · 12:34" recording pill).
#[derive(IntoElement)]
pub struct Pill {
    id: ElementId,
    label: SharedString,
    tone: Tone,
    dot: bool,
    pulsing: bool,
    disabled: bool,
    leading: Option<AnyElement>,
    tooltip: Option<SharedString>,
    on_click: Option<ClickHandler>,
}

impl Pill {
    /// A neutral pill with a dot.
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self { id: id.into(), label: label.into(), tone: Tone::Neutral, dot: true, pulsing: false, disabled: false, leading: None, tooltip: None, on_click: None }
    }
    /// Replace the status dot with a custom leading element (an icon or spinner).
    pub fn leading(mut self, el: impl IntoElement) -> Self {
        self.leading = Some(el.into_any_element());
        self
    }
    /// Choose the tone.
    pub fn tone(mut self, tone: Tone) -> Self {
        self.tone = tone;
        self
    }
    /// Show or hide the status dot.
    pub fn dot(mut self, dot: bool) -> Self {
        self.dot = dot;
        self
    }
    /// Make the dot pulse (recording).
    pub fn pulsing(mut self, pulsing: bool) -> Self {
        self.pulsing = pulsing;
        self
    }
    /// Dim the pill and ignore input.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// Tooltip text shown on hover.
    pub fn tooltip(mut self, text: impl Into<SharedString>) -> Self {
        self.tooltip = Some(text.into());
        self
    }
    /// Called on click or Enter/Space when focused.
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(handler(f));
        self
    }
}

impl RenderOnce for Pill {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = &tokens(cx).clone();
        let (bg, border, fg, hover_bg) = match self.tone {
            Tone::Danger => (t.danger_soft, t.danger_border, t.danger_text, mix(t.danger, t.danger_soft, 0.2)),
            Tone::Neutral => (t.surface, t.border, t.text_secondary, t.surface_hover),
            Tone::Accent => (t.accent_soft, t.accent_border, t.text_strong, t.accent_highlight),
            Tone::Warning => (t.warning_soft, t.warning_border, t.text_strong, mix(t.warning, t.warning_soft, 0.2)),
            Tone::Info => (t.info_soft, t.info_border, t.text_strong, mix(t.info, t.info_soft, 0.2)),
            Tone::Success => (t.accent_soft, t.accent_border, t.text_strong, t.accent_highlight),
        };
        let el = div()
            .id(self.id)
            .flex()
            .flex_none()
            .items_center()
            .gap(t.space_1_5)
            .h(t.control_sm)
            .px(t.space_2_5)
            .rounded(t.radius_full)
            .border_1()
            .border_color(border)
            .bg(bg)
            .text_color(fg)
            .font_family(t.sans.clone())
            .text_size(t.text_xs)
            .whitespace_nowrap();
        alive(el, t, self.disabled, self.on_click, Feel::bg(hover_bg, mix(t.text_strong, hover_bg, 0.06)), window, cx)
            .0
            .when(self.dot && self.leading.is_none(), |d| d.child(StatusDot::new(self.tone).pulsing(self.pulsing)))
            .children(self.leading)
            .child(self.label)
            .when_some(self.tooltip, |d, text| d.tooltip(Tooltip::text(text)))
    }
}

// ---------------------------------------------------------------------------
// ProgressBar, Divider, SectionLabel
// ---------------------------------------------------------------------------

/// A thin progress bar, value 0..=1. Give it an id with [`ProgressBar::animated`] to ease between values.
#[derive(IntoElement)]
pub struct ProgressBar {
    value: f32,
    tone: Tone,
    id: Option<ElementId>,
}

impl ProgressBar {
    /// A bar filled to `value` (clamped to 0..=1).
    pub fn new(value: f32) -> Self {
        Self { value: clamp01(value), tone: Tone::Accent, id: None }
    }
    /// Choose the fill tone.
    pub fn tone(mut self, tone: Tone) -> Self {
        self.tone = tone;
        self
    }
    /// Ease the fill toward each new value; `id` must be stable for this bar.
    pub fn animated(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }
}

impl RenderOnce for ProgressBar {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let fill = div().h_full().rounded(t.radius_full).bg(self.tone.color(t));
        let fill = match self.id {
            Some(id) => tween(fill, id, t, self.value, t.motion_slow, 0., |d, v| d.w(relative(v.clamp(0., 1.)))).into_any_element(),
            None => fill.w(relative(self.value)).into_any_element(),
        };
        div().w_full().h(t.progress_height).rounded(t.radius_full).bg(t.border).overflow_hidden().child(fill)
    }
}

/// A one-pixel separator line.
#[derive(IntoElement)]
pub struct Divider {
    vertical: bool,
    strong: bool,
}

impl Divider {
    /// A full-width horizontal line.
    pub fn horizontal() -> Self {
        Self { vertical: false, strong: false }
    }
    /// A vertical line that stretches along a flex row.
    pub fn vertical() -> Self {
        Self { vertical: true, strong: false }
    }
    /// Use the stronger border colour.
    pub fn strong(mut self) -> Self {
        self.strong = true;
        self
    }
}

impl RenderOnce for Divider {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let color = if self.strong { t.border_strong } else { t.border_subtle };
        let line = div().flex_none().bg(color);
        if self.vertical { line.w_px().self_stretch().min_h(t.icon_md) } else { line.h_px().w_full() }
    }
}

/// A small uppercase faint label such as "ESPACIOS", with an optional trailing slot.
#[derive(IntoElement)]
pub struct SectionLabel {
    label: SharedString,
    trailing: Option<AnyElement>,
}

impl SectionLabel {
    /// A section label; the text is upper-cased.
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self { label: label.into(), trailing: None }
    }
    /// An element on the right, e.g. an [`IconButton`].
    pub fn trailing(mut self, el: impl IntoElement) -> Self {
        self.trailing = Some(el.into_any_element());
        self
    }
}

impl RenderOnce for SectionLabel {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        div()
            .flex()
            .items_center()
            .justify_between()
            .w_full()
            .px(t.space_2)
            .pb(t.space_1_5)
            .text_color(t.text_faint)
            .font_family(t.sans.clone())
            .text_size(t.text_caption)
            .child(self.label.to_uppercase())
            .children(self.trailing)
    }
}

// ---------------------------------------------------------------------------
// InputShell
// ---------------------------------------------------------------------------

/// The visual frame of a single-line field. Look only; text editing comes from the caller.
#[derive(IntoElement)]
pub struct InputShell {
    id: ElementId,
    size: ControlSize,
    icon: Option<IconName>,
    placeholder: Option<SharedString>,
    value: Option<SharedString>,
    content: Option<AnyElement>,
    trailing: Option<AnyElement>,
    focused: bool,
    invalid: bool,
    disabled: bool,
    /// Grows with its content (several lines) instead of keeping one line's height.
    grow: bool,
    on_click: Option<ClickHandler>,
}

impl InputShell {
    /// An empty medium field frame.
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            size: ControlSize::Md,
            icon: None,
            placeholder: None,
            value: None,
            content: None,
            trailing: None,
            focused: false,
            invalid: false,
            disabled: false,
            grow: false,
            on_click: None,
        }
    }
    /// Let the frame grow with a content of several lines (at least one line's height).
    pub fn grow(mut self, grow: bool) -> Self {
        self.grow = grow;
        self
    }
    /// Choose the size.
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }
    /// Leading icon.
    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }
    /// Faint text shown while there is no value.
    pub fn placeholder(mut self, text: impl Into<SharedString>) -> Self {
        self.placeholder = Some(text.into());
        self
    }
    /// Static text value (use [`InputShell::content`] for a live editor).
    pub fn value(mut self, text: impl Into<SharedString>) -> Self {
        self.value = Some(text.into());
        self
    }
    /// Replace the text area with a custom element (the real editor).
    pub fn content(mut self, el: impl IntoElement) -> Self {
        self.content = Some(el.into_any_element());
        self
    }
    /// An element on the right, e.g. a [`Kbd`].
    pub fn trailing(mut self, el: impl IntoElement) -> Self {
        self.trailing = Some(el.into_any_element());
        self
    }
    /// Show the focused look (accent border and ring).
    pub fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }
    /// Show the error look (danger border), e.g. after a wrong password.
    pub fn invalid(mut self, invalid: bool) -> Self {
        self.invalid = invalid;
        self
    }
    /// Dim the field.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// Make the whole frame clickable (a search button that opens a palette).
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(handler(f));
        self
    }
}

impl RenderOnce for InputShell {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = &tokens(cx).clone();
        let lit = glided_bool(sub(&self.id, "focus"), t, self.focused, t.motion_base, 0., window, cx).clamp(0., 1.);
        let hover_border = t.border_strong;
        let text = if let Some(v) = self.value {
            Some((v, t.text))
        } else {
            self.placeholder.map(|p| (p, t.text_faint))
        };
        let el = div()
            .id(self.id)
            .flex()
            .items_center()
            .gap(t.space_2)
            .w_full()
            .map(|d| if self.grow { d.min_h(self.size.height(t)) } else { d.h(self.size.height(t)) })
            .px(t.space_2_5)
            .rounded(t.radius_md)
            .border_1()
            .border_color(if self.invalid { t.danger } else if self.focused { t.accent } else { t.border })
            .bg(t.surface_sunken)
            .font_family(t.sans.clone())
            .text_size(if self.size == ControlSize::Xl { t.text_body } else { t.text_md })
            .when(lit > 0., |d| {
                // The ring grows in with the colour.
                let mut ring = focus_ring(t);
                for s in &mut ring {
                    s.color = s.color.opacity(lit);
                    s.spread_radius = s.spread_radius * lit;
                }
                d.shadow(ring)
            });
        let feel = Feel { hover_border: (!self.focused && !self.invalid).then_some(hover_border), ..Feel::none() };
        let (el, live) = if self.on_click.is_some() || self.disabled {
            alive(el, t, self.disabled, self.on_click, feel, window, cx)
        } else {
            crate::interact::glow(el, t, feel, window, cx)
        };
        let ink = fade(t.text_faint, t.text_secondary, lit.max(0.6 * live.hover));
        el.children(self.icon.map(|i| Icon::new(i).size(t.icon_md).color(ink)))
            .child(match self.content {
                Some(el) => div().flex_1().min_w_0().child(el),
                None => div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .when_some(text, |d, (s, c)| d.text_color(c).child(s)),
            })
            .children(self.trailing)
    }
}

// ---------------------------------------------------------------------------
// Tooltip
// ---------------------------------------------------------------------------

/// Tooltip view for GPUI's `.tooltip(...)`: `.tooltip(Tooltip::text("Guardar"))`.
pub struct Tooltip {
    text: SharedString,
    kbd: Option<SharedString>,
    /// Nothing is drawn: its control has just been pressed.
    quiet: bool,
}

impl Tooltip {
    /// Builder for a plain-text tooltip.
    pub fn text(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
        let text = text.into();
        move |w, cx| {
            let quiet = just_pressed(w, cx);
            cx.new(|_| Tooltip { text: text.clone(), kbd: None, quiet }).into()
        }
    }
    /// Builder for a tooltip with a keyboard hint.
    pub fn with_kbd(
        text: impl Into<SharedString>,
        kbd: impl Into<SharedString>,
    ) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
        let (text, kbd) = (text.into(), kbd.into());
        move |w, cx| {
            let quiet = just_pressed(w, cx);
            cx.new(|_| Tooltip { text: text.clone(), kbd: Some(kbd.clone()), quiet }).into()
        }
    }
}

impl Render for Tooltip {
    fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        // A dialog or sheet opened over the element: the tooltip is not drawn on top of it.
        if self.quiet || crate::overlays::modal_shown(window, cx) {
            return div().into_any_element();
        }
        let t = tokens(cx);
        let tip = div()
            .flex()
            .items_center()
            .gap(t.space_2)
            .px(t.space_2)
            .py(t.space_1)
            .rounded(t.radius_sm)
            .border_1()
            .border_color(t.border)
            .bg(t.surface_raised)
            .shadow(t.shadow_raised())
            .text_color(t.text)
            .font_family(t.sans.clone())
            .text_size(t.text_xs)
            .child(self.text.clone())
            .children(self.kbd.clone().map(Kbd::new));
        slide_in(tip, "tooltip-in", t, Edge::Top, px(3.), t.motion_base).into_any_element()
    }
}

// ---------------------------------------------------------------------------
// Gallery
// ---------------------------------------------------------------------------

fn group(t: &Tokens, title: &str, items: Vec<AnyElement>) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .max_w(t.content_max_width)
        .gap(t.space_2)
        .child(div().text_size(t.text_xs).text_color(t.text_faint).child(title.to_string()))
        .child(div().flex().flex_wrap().items_center().gap(t.space_3).children(items))
        .into_any_element()
}

fn noop(_: &ClickEvent, _: &mut Window, _: &mut App) {}

/// Everything this module offers, laid out for the gallery.
pub fn gallery(window: &mut Window, cx: &mut App) -> AnyElement {
    let checked = window.use_keyed_state("prim-gallery-check", cx, |_, _| true);
    let switched = window.use_keyed_state("prim-gallery-switch", cx, |_, _| true);
    let radio = window.use_keyed_state("prim-gallery-radio", cx, |_, _| 0usize);
    let count = window.use_keyed_state("prim-gallery-count", cx, |_, _| 3i32);
    let chip_on = window.use_keyed_state("prim-gallery-chip", cx, |_, _| false);
    let busy = window.use_keyed_state("prim-gallery-busy", cx, |_, _| false);
    let (count_now, chip_now, busy_now) = (*count.read(cx), *chip_on.read(cx), *busy.read(cx));
    let (n1, n2, n3) = (count.clone(), count, chip_on);
    let (b1, b2) = (busy.clone(), busy);
    let t = tokens(cx).clone();
    let t = &t;

    let variants = [
        (ButtonVariant::Primary, "Guardar"),
        (ButtonVariant::Secondary, "Cancelar"),
        (ButtonVariant::Ghost, "Más tarde"),
        (ButtonVariant::Outline, "Compartir"),
        (ButtonVariant::Danger, "Eliminar"),
    ];
    let buttons_md: Vec<AnyElement> = variants
        .iter()
        .map(|&(v, l)| Button::new(l, l).variant(v).on_click(noop).into_any_element())
        .collect();
    let buttons_sm: Vec<AnyElement> = variants
        .iter()
        .map(|&(v, l)| Button::new(format!("sm-{l}"), l).variant(v).sm().on_click(noop).into_any_element())
        .collect();
    let buttons_icon: Vec<AnyElement> = vec![
        Button::new("ic1", "Nueva nota").primary().icon(IconName::Plus).on_click(noop).into_any_element(),
        Button::new("ic2", "Exportar").icon(IconName::Download).on_click(noop).into_any_element(),
        Button::new("ic3", "Abrir").outline().trailing_icon(IconName::ExternalLink).on_click(noop).into_any_element(),
        Button::new("ic4", "Más").ghost().sm().icon(IconName::Plus).trailing_icon(IconName::ChevronDown).on_click(noop).into_any_element(),
        Button::new("ic5", "Con ayuda").tooltip("Un tooltip de prueba").on_click(noop).into_any_element(),
        Button::new("ic6", "Siguiente").trailing_icon(IconName::ChevronRight).on_click(noop).into_any_element(),
        Button::new("ic7", if busy_now { "Trabajando…" } else { "Empezar" }).icon(IconName::RefreshCw).busy(busy_now).on_click(move |_, _, cx| b1.update(cx, |b, cx| {
            *b = true;
            cx.notify()
        })).into_any_element(),
        Button::new("ic8", "Parar").ghost().disabled(!busy_now).on_click(move |_, _, cx| b2.update(cx, |b, cx| {
            *b = false;
            cx.notify()
        })).into_any_element(),
    ];
    let buttons_disabled: Vec<AnyElement> = variants
        .iter()
        .map(|&(v, l)| Button::new(format!("dis-{l}"), l).variant(v).disabled(true).into_any_element())
        .collect();

    let icon_buttons: Vec<AnyElement> = vec![
        IconButton::new("ib1", IconName::Settings).tooltip("Ajustes").on_click(noop).into_any_element(),
        IconButton::new("ib2", IconName::Settings).sm().tooltip("Ajustes").on_click(noop).into_any_element(),
        IconButton::new("ib3", IconName::PanelRight).selected(true).tooltip("Panel").on_click(noop).into_any_element(),
        IconButton::new("ib4", IconName::ArrowUp).filled().tooltip("Enviar").on_click(noop).into_any_element(),
        IconButton::new("ib5", IconName::ArrowUp).filled().sm().on_click(noop).into_any_element(),
        IconButton::new("ib6", IconName::Trash2).disabled(true).into_any_element(),
        IconButton::new("ib7", IconName::ArrowUp).filled().disabled(true).into_any_element(),
    ];

    let chips: Vec<AnyElement> = vec![
        Chip::new("#producto").into_any_element(),
        Chip::new("#rust").icon(IconName::Hash).into_any_element(),
        Chip::new("#seleccionado").selected(true).into_any_element(),
        StatusChip::new("En desarrollo").into_any_element(),
        StatusChip::new("Pausado").tone(Tone::Neutral).into_any_element(),
        StatusChip::new("Bloqueado").tone(Tone::Danger).into_any_element(),
        StatusChip::new("Revisión").tone(Tone::Warning).into_any_element(),
        StatusChip::new("Informativo").tone(Tone::Info).icon(IconName::Info).into_any_element(),
        StatusChip::new("Hecho").tone(Tone::Success).into_any_element(),
        Counter::new(3).into_any_element(),
        Counter::new(12).accent(true).into_any_element(),
        Counter::new(count_now).animated("ct-live").into_any_element(),
        Counter::new(count_now).accent(true).animated("ct-live-accent").into_any_element(),
        Button::new("ct-up", "Sumar").sm().icon(IconName::Plus).on_click(move |_, _, cx| n1.update(cx, |n, cx| {
            *n += 1;
            cx.notify()
        })).into_any_element(),
        Button::new("ct-down", "Restar").sm().icon(IconName::Minus).on_click(move |_, _, cx| n2.update(cx, |n, cx| {
            *n -= 1;
            cx.notify()
        })).into_any_element(),
        Chip::new("Elegible (clic)").selected(chip_now).on_click("chip-live", move |_, _, cx| n3.update(cx, |n, cx| {
            *n = !*n;
            cx.notify()
        })).into_any_element(),
        Kbd::new("Ctrl K").into_any_element(),
        Kbd::new("Ctrl Mayús P").into_any_element(),
    ];

    let (c1, c2, c3) = (checked.clone(), switched.clone(), radio.clone());
    let (r0, r1) = (radio.clone(), radio.clone());
    let radio_now = *radio.read(cx);
    let checked_now = *checked.read(cx);
    let switched_now = *switched.read(cx);
    let forms: Vec<AnyElement> = vec![
        Checkbox::new("cb1", checked_now)
            .label("Activa (clic)")
            .on_change(move |v, _, cx| c1.update(cx, |s, cx| {
                *s = v;
                cx.notify()
            }))
            .into_any_element(),
        Checkbox::new("cb2", false).label("Sin marcar").on_change(|_, _, _| {}).into_any_element(),
        Checkbox::new("cb3", true).label("Desactivada").disabled(true).into_any_element(),
        Checkbox::new("cb4", false).label("Desactivada").disabled(true).into_any_element(),
        Switch::new("sw1", switched_now)
            .label("Interruptor (clic)")
            .on_change(move |v, _, cx| c2.update(cx, |s, cx| {
                *s = v;
                cx.notify()
            }))
            .into_any_element(),
        Switch::new("sw2", false).label("Apagado").on_change(|_, _, _| {}).into_any_element(),
        Switch::new("sw3", true).label("Desactivado").disabled(true).into_any_element(),
        Radio::new("rd0", radio_now == 0)
            .label("Opción A")
            .on_select(move |_, _, cx| r0.update(cx, |s, cx| {
                *s = 0;
                cx.notify()
            }))
            .into_any_element(),
        Radio::new("rd1", radio_now == 1)
            .label("Opción B")
            .on_select(move |_, _, cx| r1.update(cx, |s, cx| {
                *s = 1;
                cx.notify()
            }))
            .into_any_element(),
        Radio::new("rd2", false).label("Desactivada").disabled(true).into_any_element(),
        Radio::new("rd3", true).label("Desactivada").disabled(true).into_any_element(),
    ];
    let _ = c3;

    let avatars: Vec<AnyElement> = vec![
        Avatar::new("Ana").size(ControlSize::Sm).into_any_element(),
        Avatar::new("Ana").into_any_element(),
        Avatar::new("Beto").into_any_element(),
        Avatar::new("Carla").into_any_element(),
        Avatar::new("Diego").into_any_element(),
        Avatar::new("Elena").size(ControlSize::Lg).into_any_element(),
        div()
            .flex()
            .p(t.space_2)
            .rounded(t.radius_md)
            .bg(t.bg_chrome)
            .child(AvatarStack::new(["Ana", "Beto", "Carla"], t.bg_chrome))
            .into_any_element(),
        div()
            .flex()
            .p(t.space_2)
            .rounded(t.radius_md)
            .bg(t.bg_chrome)
            .child(AvatarStack::new(["Ana", "Beto", "Carla", "Diego", "Elena", "Fer"], t.bg_chrome).max(3))
            .into_any_element(),
        div()
            .flex()
            .p(t.space_2)
            .rounded(t.radius_md)
            .bg(t.bg_content)
            .border_1()
            .border_color(t.border_subtle)
            .child(AvatarStack::new(["Ana", "Beto"], t.bg_content).size(ControlSize::Lg))
            .into_any_element(),
    ];

    let pills: Vec<AnyElement> = vec![
        Pill::new("pl1", "Reunión · 12:34").tone(Tone::Danger).on_click(noop).into_any_element(),
        Pill::new("pl2", "Sin conexión").on_click(noop).into_any_element(),
        Pill::new("pl3", "Sincronizado").tone(Tone::Accent).on_click(noop).into_any_element(),
        Pill::new("pl4", "Pendiente").tone(Tone::Warning).on_click(noop).into_any_element(),
        Pill::new("pl5", "Información").tone(Tone::Info).dot(false).on_click(noop).into_any_element(),
        Pill::new("pl6", "Desactivada").tone(Tone::Danger).disabled(true).into_any_element(),
        StatusDot::new(Tone::Accent).into_any_element(),
        StatusDot::new(Tone::Danger).large(true).into_any_element(),
        StatusDot::new(Tone::Warning).into_any_element(),
        StatusDot::new(Tone::Info).into_any_element(),
        StatusDot::new(Tone::Neutral).into_any_element(),
    ];

    let bar = |v: f32, tone: Tone| div().w(t.sidebar_width).child(ProgressBar::new(v).tone(tone)).into_any_element();
    let progress: Vec<AnyElement> = vec![
        bar(0.0, Tone::Accent),
        bar(0.35, Tone::Accent),
        bar(0.7, Tone::Info),
        bar(1.0, Tone::Success),
        bar(0.5, Tone::Danger),
    ];

    let layout: Vec<AnyElement> = vec![
        div().w(t.sidebar_width).child(Divider::horizontal()).into_any_element(),
        div().w(t.sidebar_width).child(Divider::horizontal().strong()).into_any_element(),
        div()
            .flex()
            .items_center()
            .gap(t.space_3)
            .child("Uno")
            .child(Divider::vertical())
            .child("Dos")
            .child(Divider::vertical().strong())
            .child("Tres")
            .into_any_element(),
        div()
            .w(t.sidebar_width)
            .child(
                SectionLabel::new("Espacios")
                    .trailing(IconButton::new("sl-add", IconName::Plus).sm().tooltip("Nuevo espacio")),
            )
            .into_any_element(),
        div().w(t.sidebar_width).child(SectionLabel::new("Favoritos")).into_any_element(),
    ];

    let w = |el: InputShell| div().w(t.side_panel_width).child(el).into_any_element();
    let inputs: Vec<AnyElement> = vec![
        w(InputShell::new("in1").icon(IconName::Search).placeholder("Buscar o crear…").trailing(Kbd::new("Ctrl K")).on_click(noop)),
        w(InputShell::new("in2").placeholder("Título de la nota")),
        w(InputShell::new("in3").value("Reunión semanal").icon(IconName::FileText)),
        w(InputShell::new("in4").icon(IconName::Search).value("producto").focused(true)),
        w(InputShell::new("in5").placeholder("Pequeño").size(ControlSize::Sm)),
        w(InputShell::new("in6").icon(IconName::Lock).placeholder("Desactivado").disabled(true)),
        div()
            .flex()
            .gap(t.space_2)
            .child(IconButton::new("tt1", IconName::Copy).tooltip("Copiar"))
            .child(Button::new("tt2", "Buscar").icon(IconName::Search).tooltip("Abrir el buscador").on_click(noop))
            .into_any_element(),
    ];

    div()
        .flex()
        .flex_wrap()
        .items_start()
        .gap_x(t.space_8)
        .gap_y(t.space_6)
        .child(group(t, "Botones · variantes (md)", buttons_md))
        .child(group(t, "Botones · pequeños (sm)", buttons_sm))
        .child(group(t, "Botones · con icono y tooltip", buttons_icon))
        .child(group(t, "Botones · desactivados", buttons_disabled))
        .child(group(t, "Botones de icono: md, sm, seleccionado, relleno, desactivados", icon_buttons))
        .child(group(t, "Etiquetas, estados, contadores y atajos", chips))
        .child(group(t, "Casilla, interruptor y radio", forms))
        .child(group(t, "Avatares y pila de avatares", avatars))
        .child(group(t, "Píldoras y puntos de estado", pills))
        .child(group(t, "Barras de progreso", progress))
        .child(group(t, "Divisores y etiqueta de sección", layout))
        .child(group(t, "Campos (marco) y tooltips (pasa el cursor)", inputs))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_thumb_stays_inside_the_track() {
        let (thumb, travel) = (14., 12.);
        for i in -20..=130 {
            for p in [-0.2, 0., 0.5, 1.] {
                let (x, w) = thumb_shape(i as f32 / 100., p, thumb, travel);
                assert!(x >= 0. && x + w <= thumb + travel + 1e-3, "{i} {p}: {x} {w}");
            }
        }
        assert_eq!(thumb_shape(0., 0., thumb, travel), (0., thumb));
        let (x, w) = thumb_shape(1., 0., thumb, travel);
        assert!((x - travel).abs() < 1e-3 && (w - thumb).abs() < 1e-3);
        assert!(thumb_shape(0.5, 0., thumb, travel).1 > thumb);
    }

    #[test]
    fn counters_roll_with_their_value() {
        assert!(rolls_up("9", "10"));
        assert!(!rolls_up("10", "9"));
        assert!(rolls_up("99", "99+"));
    }

    #[test]
    fn clamp_handles_edges() {
        assert_eq!(clamp01(-1.), 0.);
        assert_eq!(clamp01(2.), 1.);
        assert_eq!(clamp01(f32::NAN), 0.);
        assert_eq!(clamp01(0.4), 0.4);
    }

    #[test]
    fn initial_skips_symbols_and_uppercases() {
        assert_eq!(initial("ana"), "A");
        assert_eq!(initial("  #beto"), "B");
        assert_eq!(initial("élan"), "É");
        assert_eq!(initial("--"), "?");
        assert_eq!(initial(""), "?");
    }

    #[test]
    fn palette_index_is_stable_and_in_range() {
        for n in ["Ana", "Beto", "", "Zoë"] {
            assert!(palette_index(n, 5) < 5);
            assert_eq!(palette_index(n, 5), palette_index(n, 5));
        }
        assert_eq!(palette_index("x", 0), 0);
    }
}
