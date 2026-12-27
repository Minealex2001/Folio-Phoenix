//! Form and settings building blocks: stepper, radio card, strength meter, slider, segmented
//! control, settings rows/groups, danger zone, check row and the recovery-key grid.
//! Everything reads [`crate::tokens`]; all components are stateless (the slider keeps only its
//! drag in element state).

use std::cell::Cell;
use std::rc::Rc;
use web_time::{Duration, Instant};

use gpui::{
    AnyElement, App, Bounds, ClickEvent, ElementId, FontWeight, InteractiveElement, IntoElement, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, RenderOnce, SharedString, SpringState,
    Styled, TextRun, Window, canvas, div, font, prelude::*, px, relative,
};

use crate::interact::{Feel, Handler, alive, focus_ring, handler, interactive, lively};
use crate::motion::{blend, fade, glided, glided_bool, spring_for, stagger, tween_bool};
use crate::primitives::{radio_dot, still_alive, tick_box};
use crate::{Icon, IconName, Tokens, tokens};

type SelectHandler = Rc<dyn Fn(usize, &mut Window, &mut App) + 'static>;
type ValueHandler = Rc<dyn Fn(u32, &mut Window, &mut App) + 'static>;
type ValueLabel = Rc<dyn Fn(u32) -> SharedString>;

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
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx).clone();
        let sel = self.selected;
        let v = glided_bool(sub(&self.id, "dot"), &t, sel, t.motion_slow, 0.35, window, cx);
        let card = div()
            .id(self.id)
            .flex()
            .items_start()
            .gap(t.space_3_5)
            .w_full()
            .p(t.space_4)
            .rounded(t.radius_lg)
            .border_1()
            .font_family(t.sans.clone())
            .bg(if sel { t.accent_faint } else { t.surface })
            .border_color(if sel { t.accent } else { t.border });
        let feel = if sel { Feel::none() } else { Feel { hover_border: Some(t.border_strong), ..Feel::bg(t.surface_hover, t.chip) } };
        let (card, live) = alive(card, &t, false, self.on_select, feel, window, cx);
        let dot = radio_dot(&t, px(18.), px(8.), v, live).bg(gpui::transparent_black());
        let tile = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(38.))
            .rounded(t.radius_md)
            .bg(fade(t.chip, t.accent_soft, v))
            .child(lively(Icon::new(self.icon).size(t.icon_lg).color(fade(t.text_muted, t.accent_text, v)), self.icon, live));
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
        card.child(tile).child(body).child(dot)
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

/// Where a pointer at `x` stands on the track (0..=1), without snapping.
fn slider_frac(x: f32, left: f32, width: f32) -> f32 {
    if width <= 0. { 0. } else { ((x - left) / width).clamp(0., 1.) }
}

/// The value a key moves the slider to; `None` for any other key.
fn slider_key(key: &str, value: u32, min: u32, max: u32) -> Option<u32> {
    let page = ((max.saturating_sub(min)) / 10).max(1);
    let v = match key {
        "left" | "down" => value.saturating_sub(1),
        "right" | "up" => value.saturating_add(1),
        "pagedown" => value.saturating_sub(page),
        "pageup" => value.saturating_add(page),
        "home" => min,
        "end" => max,
        _ => return None,
    };
    Some(v.clamp(min, max.max(min)))
}

/// Where `v` sits along a slider over `min..=max` (0..=1).
fn scale_frac(v: u32, min: u32, max: u32) -> f32 {
    if max > min { (v.clamp(min, max) - min) as f32 / (max - min) as f32 } else { 0. }
}

/// A slider with this many steps or fewer shows a mark at each one.
const MARKED_STEPS: u32 = 10;

/// A horizontal slider over whole numbers with a scale of labels underneath. The thumb sticks to the pointer
/// while dragged and settles on the nearest value when let go; a click far away makes it glide there. With
/// the keyboard: arrows, page keys, home and end.
#[derive(IntoElement)]
pub struct Slider {
    id: ElementId,
    min: u32,
    max: u32,
    value: u32,
    disabled: bool,
    hues: bool,
    scale: Vec<(u32, SharedString)>,
    label: Option<ValueLabel>,
    on_change: Option<ValueHandler>,
}

impl Slider {
    /// A slider over `min..=max` showing `value`.
    pub fn new(id: impl Into<ElementId>, min: u32, max: u32, value: u32) -> Self {
        Self { id: id.into(), min, max, value: value.clamp(min, max.max(min)), disabled: false, hues: false, scale: Vec::new(), label: None, on_change: None }
    }
    /// Labels under the track, each under its own value (`(25, "25")` sits where the thumb is at 25).
    pub fn scale(mut self, labels: impl IntoIterator<Item = (u32, impl Into<SharedString>)>) -> Self {
        self.scale = labels.into_iter().map(|(v, l)| (v, l.into())).collect();
        self
    }
    /// How the bubble over the thumb writes a value while dragging ("15 min"); by default, the number alone.
    pub fn value_label(mut self, f: impl Fn(u32) -> SharedString + 'static) -> Self {
        self.label = Some(Rc::new(f));
        self
    }
    /// The track shows the colours of the wheel, to choose one of them.
    pub fn hues(mut self) -> Self {
        self.hues = true;
        self
    }
    /// Dim the slider and ignore input.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// Called with the new value while the thumb is dragged, the track is clicked or a key moves it.
    pub fn on_change(mut self, f: impl Fn(u32, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }
}

/// What a slider remembers between frames (not part of the app's data).
struct SliderCell {
    /// The stretch the thumb's centre travels, in the window.
    bounds: Cell<Option<Bounds<Pixels>>>,
    /// Where the pointer holds the thumb (0..=1) while dragging.
    held: Cell<Option<f32>>,
    /// Distance between the thumb on screen and where it belongs; it springs to 0.
    lag: Cell<SpringState>,
    /// Where the thumb belonged in the last frame.
    home: Cell<f32>,
    last: Cell<Instant>,
}

impl SliderCell {
    fn new(frac: f32) -> Self {
        Self {
            bounds: Cell::new(None),
            held: Cell::new(None),
            lag: Cell::new(SpringState { position: 0., velocity: 0. }),
            home: Cell::new(frac),
            last: Cell::new(Instant::now()),
        }
    }
    /// The thumb now belongs at `home`; what it was away from it becomes lag to glide over.
    fn leap(&self, home: f32) {
        self.lag.set(SpringState { position: self.home.get() + self.lag.get().position - home, velocity: 0. });
        self.home.set(home);
    }
    /// Where to draw the thumb in this frame, and whether it still moves. `frac` is the value's own place.
    fn frame(&self, frac: f32, now: Instant, glide: Duration, still: bool) -> (f32, bool) {
        let dt = now.saturating_duration_since(self.last.replace(now)).as_secs_f32();
        let spring = spring_for(glide, 0.);
        let mut lag = self.lag.get();
        if lag.position != 0. || lag.velocity != 0. {
            lag = spring.step(lag, 0., dt);
            self.lag.set(lag);
        }
        match self.held.get() {
            // Held: exactly under the pointer, plus whatever is left of the first jump.
            Some(at) => self.home.set(at),
            None if (self.home.get() - frac).abs() > 1e-4 => self.leap(frac),
            None => {}
        }
        let moving = !still && !spring.is_settled(self.lag.get(), 0., 0.001);
        if !moving {
            self.lag.set(SpringState { position: 0., velocity: 0. });
        }
        ((self.home.get() + self.lag.get().position).clamp(0., 1.), moving)
    }
}

impl RenderOnce for Slider {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx).clone();
        let (min, max, value, disabled) = (self.min, self.max, self.value, self.disabled);
        let frac = if max > min { (value - min) as f32 / (max - min) as f32 } else { 0. };
        let state = window.use_keyed_state(sub(&self.id, "state"), cx, |_, _| Rc::new(SliderCell::new(frac)));
        let cell: Rc<SliderCell> = state.read(cx).clone();
        let (at, moving) = cell.frame(frac, Instant::now(), t.motion_base, t.reduce_motion);
        if moving {
            window.request_animation_frame();
        }
        let held = cell.held.get().is_some();
        let grip = glided_bool(sub(&self.id, "grip"), &t, held, t.motion_base, 0.2, window, cx);

        let ring = focus_ring(&t);
        let hit = div()
            .id(sub(&self.id, "hit"))
            .relative()
            // Taller than the track so it is easy to grab, and a little wider so the focus ring clears it.
            .mx(-t.space_1_5)
            .h(t.icon_xl)
            .flex()
            .items_center()
            .rounded(t.radius_full);
        let hit = if disabled { hit } else { hit.focusable().tab_stop(true).cursor_pointer().focus_visible(move |s| s.shadow(ring)) };
        let (hit, live) = if disabled { (hit, Default::default()) } else { crate::interact::glow(hit, &t, Feel::none(), window, cx) };

        let thumb = t.slider_thumb;
        let reach = thumb / 2.;
        let place = relative(at);
        let side = thumb + px(2.) * live.hover + px(3.) * grip;
        let centred = |size: Pixels| div().absolute().left(place).top_1_2().ml(-(size / 2.)).mt(-(size / 2.)).size(size).rounded(t.radius_full);
        let halo = side + px(10.) * grip.max(0.);
        let marks = (max > min && max - min <= MARKED_STEPS).then(|| {
            let n = max - min;
            let mark = px(6.);
            // Not under the thumb, where a dimmed slider would show it through.
            (0..=n).map(move |i| i as f32 / n as f32).filter(move |f| (f - at).abs() > 0.02).map(move |f| (f, mark)).collect::<Vec<_>>()
        });
        let bubble = (grip > 0.02).then(|| {
            let shown = match (cell.held.get(), min < max) {
                (Some(at), true) => min + (at * (max - min) as f32).round() as u32,
                _ => value,
            };
            let text = self.label.as_ref().map_or_else(|| shown.to_string().into(), |f| f(shown));
            let g = grip.clamp(0., 1.);
            // A box wider than any value, centred on the thumb, so the bubble centres whatever its text.
            div().absolute().left(place).ml(px(-60.)).w(px(120.)).bottom(t.icon_xl + px(4.) * g).flex().justify_center().opacity(g).child(
                div()
                    .px(t.space_2)
                    .py(t.space_0_5)
                    .rounded(t.radius_sm)
                    .bg(t.surface_raised)
                    .border_1()
                    .border_color(t.border_strong)
                    .shadow(t.shadow_raised())
                    .text_size(t.text_xs)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.text_strong)
                    .whitespace_nowrap()
                    .child(text),
            )
        });

        let bar = || div().absolute().top_1_2().mt(-(t.slider_track / 2.)).h(t.slider_track).rounded(t.radius_full);
        // Everything is placed in the stretch the thumb's centre travels: the track minus half a thumb at each end.
        let lane = div()
            .absolute()
            .top_0()
            .bottom_0()
            .left(reach + t.space_1_5)
            .right(reach + t.space_1_5)
            .when(!self.hues, |d| d.child(bar().left(-reach).w(reach + t.slider_track).bg(t.accent)).child(bar().left_0().w(place).bg(t.accent)))
            .when(self.hues, |d| {
                let hue = |i: u8| gpui::hsla(f32::from(i) / 6., 0.62, 0.55, 1.);
                let part = |i: u8| div().flex_1().h_full().bg(gpui::linear_gradient(90., gpui::linear_color_stop(hue(i), 0.), gpui::linear_color_stop(hue(i + 1), 1.)));
                d.child(div().absolute().top_1_2().mt(-t.slider_track).left_0().right_0().h(t.slider_track * 2.).flex().children((0..6).map(part)))
            })
            .children(marks.into_iter().flatten().map(|(f, m)| {
                div().absolute().left(relative(f)).top_1_2().ml(-(m / 2.)).mt(-(m / 2.)).size(m).rounded(t.radius_full).bg(if f <= at + 0.001 { t.accent } else { t.border_strong })
            }))
            .when(grip > 0.02, |d| d.child(centred(halo).bg(t.accent.opacity(0.22 * grip.clamp(0., 1.)))))
            .child(centred(side).bg(t.accent).border_2().border_color(t.bg_content).shadow_sm())
            .children(bubble)
            .children((!disabled).then(crate::touch::direct))
            .child({
                let (cell, on_change, state) = (cell.clone(), self.on_change.clone(), state.clone());
                canvas(
                    {
                        let cell = cell.clone();
                        move |bounds, _, _| cell.bounds.set(Some(bounds))
                    },
                    move |_, _, window, _| {
                        // Always listening, not only while held: the button can come up before the next frame.
                        if disabled {
                            return;
                        }
                        // Let go: the thumb settles on its value.
                        let release = {
                            let (cell, state) = (cell.clone(), state.clone());
                            move |cx: &mut App| {
                                if cell.held.take().is_some() {
                                    state.update(cx, |_, cx| cx.notify());
                                }
                            }
                        };
                        let let_go = release.clone();
                        window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
                            if phase != gpui::DispatchPhase::Bubble || cell.held.get().is_none() {
                                return;
                            }
                            if ev.pressed_button != Some(MouseButton::Left) {
                                return let_go(cx);
                            }
                            let Some(b) = cell.bounds.get() else { return };
                            let (x, left, width) = (f32::from(ev.position.x), f32::from(b.origin.x), f32::from(b.size.width));
                            cell.held.set(Some(slider_frac(x, left, width)));
                            state.update(cx, |_, cx| cx.notify());
                            let v = slider_value(x, left, width, min, max);
                            if let Some(f) = on_change.as_ref().filter(|_| v != value) {
                                f(v, window, cx);
                            }
                        });
                        window.on_mouse_event(move |_: &MouseUpEvent, _, _, cx| release(cx));
                    },
                )
                .absolute()
                .size_full()
            });
        let hit = hit
            .when(!disabled, |d| {
                let (cell, state, on_change, on_key) = (cell.clone(), state.clone(), self.on_change.clone(), self.on_change.clone());
                d.on_mouse_down(MouseButton::Left, move |ev: &MouseDownEvent, window, cx| {
                    let Some(b) = cell.bounds.get() else { return };
                    let (x, left, width) = (f32::from(ev.position.x), f32::from(b.origin.x), f32::from(b.size.width));
                    let at = slider_frac(x, left, width);
                    cell.leap(at);
                    cell.held.set(Some(at));
                    state.update(cx, |_, cx| cx.notify());
                    let v = slider_value(x, left, width, min, max);
                    if let Some(f) = on_change.as_ref().filter(|_| v != value) {
                        f(v, window, cx);
                    }
                })
                .on_key_down(move |ev: &KeyDownEvent, window, cx| {
                    if ev.keystroke.modifiers.modified() {
                        return;
                    }
                    let Some(v) = slider_key(&ev.keystroke.key, value, min, max) else { return };
                    cx.stop_propagation();
                    if let Some(f) = on_key.as_ref().filter(|_| v != value) {
                        f(v, window, cx);
                    }
                })
            })
            .child(bar().left(t.space_1_5).right(t.space_1_5).bg(fade(t.border, t.border_strong, live.hover)))
            .child(lane);
        // In the same stretch as the thumb's centre; the end labels line up with the ends of the track instead.
        let scale = (!self.scale.is_empty()).then(|| {
            div().relative().h(t.text_xs * 1.5).mt(t.space_1).mx(reach).text_size(t.text_xs).text_color(t.text_faint).children(self.scale.into_iter().map(move |(v, s)| {
                let f = scale_frac(v, min, max);
                let label = div().absolute().top_0().whitespace_nowrap();
                if f <= 0. {
                    label.left(-reach).child(s)
                } else if f >= 1. {
                    label.right(-reach).child(s)
                } else {
                    label.left(relative(f)).ml(px(-60.)).w(px(120.)).flex().justify_center().child(s)
                }
            }))
        });
        div()
            .id(self.id)
            .w_full()
            .font_family(t.sans.clone())
            .when(disabled, |d| d.opacity(t.disabled_opacity))
            .child(hit)
            .children(scale)
    }
}

// ---------------------------------------------------------------------------
// Segmented control
// ---------------------------------------------------------------------------

/// Left edge and width of each option of a segmented control, from the width of what each one holds: the
/// same air on both sides of every label, and none narrower than `min`.
fn segments(contents: &[f32], pad: f32, min: f32) -> Vec<(f32, f32)> {
    let mut x = 0.;
    contents
        .iter()
        .map(|c| {
            let w = (c + pad * 2.).ceil().max(min);
            let at = (x, w);
            x += w;
            at
        })
        .collect()
}

/// Width of one line of text in the interface font.
fn text_width(text: &SharedString, size: Pixels, weight: FontWeight, t: &Tokens, window: &Window) -> f32 {
    let run = TextRun {
        len: text.len(),
        font: gpui::Font { weight, ..font(t.sans.clone()) },
        color: t.text,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    f32::from(window.text_system().shape_line(text.clone(), size, &[run], None).width)
}

/// A row of options with a pill that slides to the selected one. Each option is as wide as its label asks for.
#[derive(IntoElement)]
pub struct Segmented {
    id: ElementId,
    options: Vec<(SharedString, Option<IconName>)>,
    selected: usize,
    width: Option<Pixels>,
    on_select: Option<SelectHandler>,
}

impl Segmented {
    /// A control over `options` (label, optional icon) with `selected` chosen.
    pub fn new(id: impl Into<ElementId>, options: Vec<(SharedString, Option<IconName>)>, selected: usize) -> Self {
        Self { id: id.into(), options, selected, width: None, on_select: None }
    }
    /// This wide in all, every option the same (a form where the rows line up).
    pub fn width(mut self, width: Pixels) -> Self {
        self.width = Some(width);
        self
    }
    /// Called with the index of the option clicked.
    pub fn on_select(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(f));
        self
    }
}

/// Where the options go when they do not fit in `room` at their usual width: the same air around every one,
/// and whether the words have to be smaller (`smaller` times as wide). `None` when they fit.
fn squeezed(contents: &[f32], usual: f32, room: f32, smaller: f32) -> Option<(Vec<(f32, f32)>, bool)> {
    let n = contents.len() as f32;
    if usual <= room || contents.is_empty() {
        return None;
    }
    let words: f32 = contents.iter().sum();
    let small = (room - words) / n < 10.;
    let k = if small { smaller } else { 1. };
    let air = ((room - words * k) / n).max(0.);
    let mut x = 0.;
    let places = contents.iter().map(|c| { let w = c * k + air; let p = (x, w); x += w; p }).collect();
    Some((places, small))
}

impl RenderOnce for Segmented {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx).clone();
        let n = self.options.len().max(1);
        let sel = self.selected.min(n - 1);
        let contents: Vec<f32> = self
            .options
            .iter()
            .map(|(label, icon)| text_width(label, t.text_sm, FontWeight::MEDIUM, &t, window) + icon.map_or(0., |_| f32::from(t.icon_sm + t.space_1_5)))
            .collect();
        // On a phone a row with more words than room shares what is left, instead of cutting every option by the same.
        let usual = segments(&contents, f32::from(t.space_3), f32::from(t.control_lg + t.space_5));
        let tight = t.phone.filter(|_| self.width.is_none()).and_then(|w| squeezed(&contents, usual.iter().map(|p| p.1).sum(), f32::from(w) - 72., f32::from(t.text_xs) / f32::from(t.text_sm)));
        let size = if tight.as_ref().is_some_and(|x| x.1) { t.text_xs } else { t.text_sm };
        let mut places: Vec<(f32, f32)> = match self.width {
            _ if tight.is_some() => tight.map(|x| x.0).unwrap_or_default(),
            Some(w) => {
                // (its own border and padding are outside)
                let each = (f32::from(w - t.space_0_5 * 2.) - 2.) / n as f32;
                (0..n).map(|i| (i as f32 * each, each)).collect()
            }
            None => usual,
        };
        let total: f32 = places.iter().map(|p| p.1).sum();
        // On a phone it gives up room around its words before it goes out of the screen.
        // (A width that was asked for and fits is what it gets.)
        let asked = self.width.is_some_and(|own| t.phone.is_some_and(|w| own <= w - t.space_4 * 2.));
        let room = if asked { total } else { t.phone.map_or(total, |w| f32::from(w) - 48.) };
        let k = (room / total.max(1.)).min(1.);
        places.iter_mut().for_each(|p| *p = (p.0 * k, p.1 * k));
        let total = total * k;
        let (x, w) = places.get(sel).copied().unwrap_or((0., 0.));
        let x = glided(sub(&self.id, "thumb-x"), &t, x, t.motion_slow, 0.12, window, cx);
        let w = glided(sub(&self.id, "thumb-w"), &t, w, t.motion_slow, 0., window, cx);
        // The spring may overshoot a little, never past the ends.
        let x = x.clamp(0., (total - w).max(0.));
        let thumb = div().absolute().top_0().bottom_0().left(px(x)).w(px(w)).rounded(t.radius_sm).bg(t.surface_raised).border_1().border_color(t.border).shadow_sm();
        let mut row = div().relative().flex().h_full().w(px(total)).child(thumb);
        for (i, (label, icon)) in self.options.into_iter().enumerate() {
            let on = i == sel;
            let key = |part: &str| ElementId::from((self.id.clone(), SharedString::from(format!("{part}-{i}"))));
            let ink = glided_bool(key("ink"), &t, on, t.motion_base, 0., window, cx);
            let b = div()
                .id(key("opt"))
                .flex_none()
                .w(px(places[i].1))
                .whitespace_nowrap()
                .flex()
                .items_center()
                .justify_center()
                .gap(t.space_1_5)
                .h_full()
                .rounded(t.radius_sm)
                .text_size(size)
                .font_weight(FontWeight::MEDIUM)
                .text_color(if on { t.text_strong } else { t.text_muted });
            let click = self.on_select.clone().map(|f| handler(move |_, w, cx| f(i, w, cx)));
            let feel = if on { Feel::none() } else { Feel { hover_fg: Some(t.text), ..Feel::none() } };
            let (b, live) = alive(b, &t, false, click, feel, window, cx);
            row = row.child(
                b.children(icon.map(|ic| lively(Icon::new(ic).size(t.icon_sm).color(fade(t.text_faint, t.accent_text, ink)), ic, live))).child(label),
            );
        }
        div()
            .flex()
            .flex_none()
            .h(t.nav_row)
            .p(t.space_0_5)
            .rounded(t.radius_md)
            .bg(t.surface_sunken)
            .border_1()
            .border_color(t.border)
            .font_family(t.sans.clone())
            .child(row)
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
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx).clone();
        let checked = self.checked;
        let v = glided_bool(sub(&self.id, "box"), &t, checked, t.motion_slow, 0.35, window, cx);
        let texts = div()
            .flex()
            .flex_col()
            .child(div().text_size(t.text_md).font_weight(FontWeight::MEDIUM).text_color(t.text_strong).child(self.title))
            .children(self.detail.map(|d| div().text_size(t.text_meta).text_color(t.text_faint).child(d)));
        let el = div().id(self.id).flex().items_start().gap(t.space_2_5).rounded(t.radius_xs).font_family(t.sans.clone());
        let click = self.on_change.map(|f| handler(move |_, w, cx| f(!checked, w, cx)));
        let (el, live) = still_alive(el, &t, false, click, window, cx);
        el.child(tick_box(&t, v, live).mt(px(1.))).child(texts)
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
            .when(t.phone.is_some(), |d| d.flex_wrap().gap_y(t.space_1))
            .items_center()
            .gap_x(t.space_2)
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
            // On a phone what does not fit beside the text goes under it.
            .when(t.phone.is_some(), |d| d.flex_wrap().gap_x(t.space_3).gap_y(t.space_2))
            .child(texts.when(t.phone.is_some(), |d| d.min_w(px(200.))))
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
    /// Append the rows there are.
    pub fn rows(self, rows: impl IntoIterator<Item = impl IntoElement>) -> Self {
        rows.into_iter().fold(self, Self::row)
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
    let depth = window.use_keyed_state("forms-gallery-depth", cx, |_, _| 2u32);
    let long = window.use_keyed_state("forms-gallery-long", cx, |_, _| 0usize);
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
    let stepper = Stepper::new("g-stepper", items).on_select(move |i, _, cx| step_w.update(cx, |v, cx| {
            *v = i;
            cx.notify()
        }));

    let r = *radio.read(cx);
    let (ra, rb) = (radio.clone(), radio.clone());
    let radios = div()
        .flex()
        .flex_col()
        .gap(t.space_2)
        .child(
            RadioCard::new("g-radio-a", IconName::Lock, "Cifrada con contraseña", "Se abre solo con tu contraseña.", r == 0)
                .chip("Recomendada")
                .on_select(move |_, _, cx| ra.update(cx, |v, cx| {
            *v = 0;
            cx.notify()
        })),
        )
        .child(
            RadioCard::new("g-radio-b", IconName::FileText, "Sin cifrar", "Se abre al instante.", r == 1)
                .on_select(move |_, _, cx| rb.update(cx, |v, cx| {
            *v = 1;
            cx.notify()
        })),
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

    let dv = *depth.read(cx);
    let dl = depth.clone();
    let sv = *slider.read(cx);
    let sl = slider.clone();
    let slider_el = div()
        .flex()
        .flex_col()
        .gap(t.space_1)
        .child(div().text_size(t.text_sm).child(format!("{sv} min")))
        .child(
            Slider::new("g-slider", 1, 60, sv)
                .scale([(1, "1 min"), (15, "15"), (30, "30"), (60, "60 min")])
                .value_label(|v| format!("{v} min").into())
                .on_change(move |v, _, cx| sl.update(cx, |x, cx| {
                    *x = v;
                    cx.notify()
                })),
        )
        .child(div().pt(t.space_2).text_size(t.text_sm).child(format!("Profundidad: {dv}")))
        .child(Slider::new("g-slider-few", 1, 5, dv).on_change(move |v, _, cx| dl.update(cx, |x, cx| {
            *x = v;
            cx.notify()
        })))
        .child(Slider::new("g-slider-off", 1, 5, 3).disabled(true))
        .into_any_element();

    let sg = seg.clone();
    let segmented = Segmented::new(
        "g-seg",
        vec![("Sistema".into(), Some(IconName::Monitor)), ("Oscuro".into(), Some(IconName::Moon)), ("Claro".into(), Some(IconName::Sun))],
        *seg.read(cx),
    )
    .on_select(move |i, _, cx| sg.update(cx, |x, cx| {
        *x = i;
        cx.notify()
    }));
    let lg = long.clone();
    let labels = ["Fila de iconos", "Lista", "Réplica de la organización"];
    let segmented = div()
        .flex()
        .flex_col()
        .items_start()
        .gap(t.space_2)
        .child(segmented)
        .child(Segmented::new("g-seg-long", labels.iter().map(|l| (SharedString::from(*l), None)).collect(), *long.read(cx)).on_select(move |i, _, cx| {
            lg.update(cx, |x, cx| {
                *x = i;
                cx.notify()
            })
        }))
        .into_any_element();

    let ck = check.clone();
    let check_el = CheckRow::new("g-check", *check.read(cx), "Entiendo lo que cambia")
        .detail("Una casilla con texto de apoyo.")
        .on_change(move |v, _, cx| ck.update(cx, |x, cx| {
            *x = v;
            cx.notify()
        }))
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
        .child(crate::prelude::Button::new("g-key-replay", "Repetir").sm().on_click(move |_, _, cx| ep_w.update(cx, |v, cx| {
            *v += 1;
            cx.notify()
        })))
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
    fn options_are_as_wide_as_their_labels() {
        let p = segments(&[20., 90., 35.5], 12., 56.);
        assert_eq!(p, vec![(0., 56.), (56., 114.), (170., 60.)]);
        // Long labels keep their air on both sides.
        assert!(p[1].1 >= 90. + 24.);
        assert!(segments(&[], 12., 56.).is_empty());
    }

    #[test]
    fn keys_move_the_slider_within_its_range() {
        assert_eq!(slider_key("left", 1, 1, 60), Some(1));
        assert_eq!(slider_key("right", 59, 1, 60), Some(60));
        assert_eq!(slider_key("right", 60, 1, 60), Some(60));
        assert_eq!(slider_key("pageup", 10, 1, 60), Some(15));
        assert_eq!(slider_key("pagedown", 2, 0, 3), Some(1));
        assert_eq!(slider_key("home", 30, 1, 60), Some(1));
        assert_eq!(slider_key("end", 30, 1, 60), Some(60));
        assert_eq!(slider_key("a", 30, 1, 60), None);
    }

    fn cell_at(frac: f32) -> (SliderCell, Instant) {
        let c = SliderCell::new(frac);
        let t0 = c.last.get();
        (c, t0)
    }

    #[test]
    fn the_thumb_glides_to_a_far_click_and_sticks_while_dragged() {
        let glide = Duration::from_millis(160);
        let (c, t0) = cell_at(0.);
        let ms = |n: u64| t0 + Duration::from_millis(n);
        assert_eq!(c.frame(0., t0, glide, false), (0., false));
        // pressed far away: it starts where it was
        c.leap(0.8);
        c.held.set(Some(0.8));
        let (p, moving) = c.frame(0.8, ms(0), glide, false);
        assert!(p < 0.01 && moving);
        let (p, _) = c.frame(0.8, ms(60), glide, false);
        assert!(p > 0.1 && p < 0.8, "{p}");
        let (p, moving) = c.frame(0.8, ms(1000), glide, false);
        assert_eq!((p, moving), (0.8, false));
        // dragging: exactly where the pointer is, at once
        c.held.set(Some(0.43));
        assert_eq!(c.frame(0.5, ms(1010), glide, false), (0.43, false));
        // let go: it starts from there toward the value
        c.held.set(None);
        let (p, moving) = c.frame(0.5, ms(1020), glide, false);
        assert!((p - 0.43).abs() < 1e-3 && moving);
        assert_eq!(c.frame(0.5, ms(3000), glide, false), (0.5, false));
    }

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
