//! The one place where hover, pressed, focus-ring and disabled handling lives.
//!
//! - [`alive`] is for controls (buttons, chips, tabs, toggles): the fill, text and border glide to their
//!   hovered and pressed colours, the control sinks a pixel while held and springs back, and any change of
//!   its resting colours (selected, enabled) cross-fades.
//! - [`interactive`] is for rows of long or virtualised lists (tree, results, tables): the same colours,
//!   switched instantly by GPUI, with no state and no extra frames.
//! - [`Tap`] gives [`alive`]'s motion to a hand-made `div` of the app.

use std::rc::Rc;
use web_time::Instant;

use gpui::{
    AnyElement, App, BoxShadow, ClickEvent, Div, ElementId, Entity, Hsla, InteractiveElement, Interactivity, IntoElement,
    MouseButton, ParentElement, Position, RenderOnce, SharedString, SpringState, Stateful, StatefulInteractiveElement,
    StyleRefinement, Styled, Window, div, point, px,
};

use crate::motion::{Tug, fade, spring_for};
use crate::{Icon, IconName, Tokens, tokens};

/// A shared click callback.
pub(crate) type Handler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

/// Wrap a closure as a [`Handler`].
pub(crate) fn handler(f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Handler {
    Rc::new(move |e, window, cx| {
        cx.set_global(LastClick(window.mouse_position()));
        f(e, window, cx)
    })
}

/// Where a control was last pressed.
struct LastClick(gpui::Point<gpui::Pixels>);
impl gpui::Global for LastClick {}

/// The pointer has not left the control it pressed: its tooltip would come out over the menu it opened.
pub(crate) fn just_pressed(window: &Window, cx: &App) -> bool {
    let at = window.mouse_position();
    cx.try_global::<LastClick>().is_some_and(|c| (c.0.x - at.x).abs() < px(12.) && (c.0.y - at.y).abs() < px(12.))
}

/// Keyboard focus ring (with `focus_visible`), drawn inside the edge: an outer shadow is painted under the
/// whole element, so one without a background of its own (an icon button) was covered by a solid block.
pub(crate) fn focus_ring(t: &Tokens) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: t.focus_ring,
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: t.focus_ring_width,
        inset: true,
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

/// Everything that makes a stateful `div` behave like a control, with instant colours (see [`alive`] for
/// the animated version):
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
    operable(el, t, h)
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
}

/// Pointer, Tab stop, focus ring and click, without any colour.
fn operable(el: Stateful<Div>, t: &Tokens, h: Handler) -> Stateful<Div> {
    let ring = focus_ring(t);
    el.focusable()
        .tab_stop(true)
        .cursor_pointer()
        .focus_visible(move |s| s.shadow(ring))
        .on_click(move |e, w, cx| h(e, w, cx))
}

// ---------------------------------------------------------------------------
// Touch: what the pointer is doing to one control, as springs
// ---------------------------------------------------------------------------

/// The visible state of a control in this frame, 0 = at rest and 1 = fully there. `swing` follows the hover
/// with a slight overshoot (icons turning), `press` overshoots below 0 when the control is let go.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Live {
    pub hover: f32,
    pub press: f32,
    pub swing: f32,
    /// How small the icon still is after being replaced by another (see [`replaced`]); 0 = full size.
    pub pop: f32,
}

/// Colours and opacity of a control in one state.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Skin {
    bg: Hsla,
    fg: Hsla,
    border: Hsla,
    opacity: f32,
}

impl Skin {
    fn fade(self, to: Skin, p: f32) -> Skin {
        Skin {
            bg: fade(self.bg, to.bg, p),
            fg: fade(self.fg, to.fg, p),
            border: fade(self.border, to.border, p),
            opacity: self.opacity + (to.opacity - self.opacity) * p.clamp(0., 1.),
        }
    }
}

/// One spring and the target it had in the last frame.
#[derive(Clone, Copy)]
struct Track {
    at: SpringState,
    target: f32,
    config: gpui::SpringConfig,
}

impl Track {
    fn rest() -> Self {
        Self { at: SpringState { position: 0., velocity: 0. }, target: 0., config: gpui::SpringConfig::new(1., 1., 1.) }
    }
    /// Advance by `dt` toward the target of the last frame, then take the new one. True while it moves.
    fn step(&mut self, dt: f32, target: f32, config: gpui::SpringConfig, still: bool) -> bool {
        if self.at.position != self.target || self.at.velocity != 0. {
            self.at = self.config.step(self.at, self.target, dt);
        }
        (self.target, self.config) = (target, config);
        if still || config.is_settled(self.at, target, 0.004) {
            self.at = SpringState { position: target, velocity: 0. };
            return false;
        }
        true
    }
}

/// Pointer state and springs of one control, kept in element state under the control's id.
struct Touch {
    hovered: bool,
    pressed: bool,
    hover: Track,
    press: Track,
    swing: Track,
    /// Cross-fade after the resting colours changed.
    swap: Track,
    rest: Option<Skin>,
    from: Option<Skin>,
    last: Instant,
    tug: Tug,
}

impl Touch {
    fn new() -> Self {
        let z = Track::rest();
        Self { hovered: false, pressed: false, hover: z, press: z, swing: z, swap: z, rest: None, from: None, last: Instant::now(), tug: Tug::default() }
    }
    /// Advance every spring to `now`. Returns the live values, the resting skin to draw, and whether
    /// another frame is needed.
    fn frame(&mut self, now: Instant, rest: Skin, t: &Tokens) -> (Live, Skin, bool) {
        let dt = now.saturating_duration_since(self.last).as_secs_f32();
        self.last = now;
        let still = t.reduce_motion;
        let on = |b: bool| if b { 1. } else { 0. };
        let lit = self.hovered || self.pressed;
        let mut moving = self.hover.step(dt, on(lit), spring_for(if lit { t.motion_hover } else { t.motion_leave }, 0.), still);
        moving |= self.swing.step(dt, on(lit), spring_for(t.motion_slower, 0.25), still);
        let press = if self.pressed { spring_for(t.motion_fast, 0.) } else { spring_for(t.motion_slow, 0.45) };
        moving |= self.press.step(dt, on(self.pressed), press, still);
        let still = self.tug.pulled(self.rest.is_some_and(|old| old != rest)) || still;
        // New resting colours: fade from what is on screen now.
        match self.rest {
            Some(old) if old != rest => {
                self.from = Some(self.shown_rest(old));
                self.swap = Track { target: 1., ..Track::rest() };
                self.swap.config = spring_for(t.motion_base, 0.);
                self.swap.step(0., 1., self.swap.config, still);
                moving |= !still;
            }
            _ if self.from.is_some() => moving |= self.swap.step(dt, 1., spring_for(t.motion_base, 0.), still),
            _ => {}
        }
        self.rest = Some(rest);
        let shown = self.shown_rest(rest);
        if self.swap.at.position >= 1. {
            self.from = None;
        }
        (Live { hover: self.hover.at.position, press: self.press.at.position, swing: self.swing.at.position, pop: 0. }, shown, moving)
    }
    fn shown_rest(&self, rest: Skin) -> Skin {
        match self.from {
            Some(from) => from.fade(rest, self.swap.at.position),
            None => rest,
        }
    }
}

/// The colour a control shows: rest, then hover over it, then pressed over both.
fn layered(rest: Hsla, hover: Option<Hsla>, active: Option<Hsla>, live: Live) -> Hsla {
    let c = hover.map_or(rest, |h| fade(rest, h, live.hover));
    active.map_or(c, |a| fade(c, a, live.press))
}

type HoverListener = Rc<dyn Fn(&bool, &mut Window, &mut App)>;

/// Animate `el` with the pointer: colours from its own style to `feel`'s, a pixel of depth while pressed.
/// `active` false leaves it at rest (disabled) but keeps fading its resting colours.
fn touch(
    mut el: Stateful<Div>,
    t: &Tokens,
    feel: Feel,
    hover_opacity: Option<f32>,
    active: bool,
    also: Option<HoverListener>,
    window: &mut Window,
    cx: &mut App,
) -> (Stateful<Div>, Live) {
    let Some(id) = el.interactivity().element_id.clone() else { return (el, Live::default()) };
    let state: Entity<Touch> = window.use_keyed_state(ElementId::from((id, SharedString::from("touch"))), cx, |_, _| Touch::new());
    let style = el.style();
    let clear = gpui::transparent_black();
    let bg = style.background.as_ref().and_then(|f| f.color()).and_then(|b| b.as_solid());
    let rest = Skin {
        bg: bg.unwrap_or(clear),
        fg: style.text.color.unwrap_or_else(|| window.text_style().color),
        border: style.border_color.unwrap_or(clear),
        opacity: style.opacity.unwrap_or(1.),
    };
    let gradient = style.background.is_some() && bg.is_none();
    // What the caller left to its surroundings stays so: the text colour a component inherits is not known while
    // the component itself is being built.
    let (has_bg, has_fg, has_border) = (bg.is_some() || feel.hover_bg.is_some() || feel.active_bg.is_some(), style.text.color.is_some() || feel.hover_fg.is_some(), style.border_color.is_some() || feel.hover_border.is_some());
    let placed = style.position == Some(Position::Absolute) || style.inset.top.is_some();
    let (live, shown, moving) = state.update(cx, |s, _| {
        if !active {
            (s.hovered, s.pressed) = (false, false);
        }
        s.frame(Instant::now(), rest, t)
    });
    if moving {
        window.request_animation_frame();
    }
    let fading = shown != rest;
    if !gradient && (has_bg || fading) {
        el = el.bg(layered(shown.bg, feel.hover_bg, feel.active_bg, live));
    }
    if has_fg {
        el = el.text_color(layered(shown.fg, feel.hover_fg, None, live));
    }
    if has_border || fading {
        el = el.border_color(layered(shown.border, feel.hover_border, None, live));
    }
    let opacity = hover_opacity.map_or(shown.opacity, |o| shown.opacity + (o - shown.opacity) * live.hover.clamp(0., 1.));
    if opacity != 1. {
        el = el.opacity(opacity);
    }
    if !active {
        return (el, live);
    }
    if !placed && live.press != 0. {
        el = el.relative().top(t.press_depth * live.press);
    }
    let (over, down, up, out) = (state.clone(), state.clone(), state.clone(), state);
    let set = |s: &Entity<Touch>, on: bool, cx: &mut App| {
        if s.read(cx).pressed != on {
            s.update(cx, |s, cx| {
                s.pressed = on;
                cx.notify();
            });
        }
    };
    let el = el
        .on_hover(move |on, window, cx| {
            over.update(cx, |s, cx| {
                s.hovered = *on;
                cx.notify();
            });
            if let Some(f) = &also {
                f(on, window, cx);
            }
        })
        .on_mouse_down(MouseButton::Left, move |_, _, cx| set(&down, true, cx))
        // In the capture phase: a drop, or a child that keeps the click to itself, must not leave it held down.
        .capture_any_mouse_up(move |_, _, cx| set(&up, false, cx))
        .on_mouse_up_out(MouseButton::Left, move |_, _, cx| set(&out, false, cx));
    (el, live)
}

/// [`interactive`] with motion, for controls. The resting colours are the ones `el` already has. It takes
/// the element's `on_hover`; the returned [`Live`] says how far hover and press are, for icons and marks.
pub(crate) fn alive(
    el: Stateful<Div>,
    t: &Tokens,
    disabled: bool,
    on_click: Option<Handler>,
    feel: Feel,
    window: &mut Window,
    cx: &mut App,
) -> (Stateful<Div>, Live) {
    if disabled {
        let (el, live) = touch(el.opacity(t.disabled_opacity), t, feel, None, false, None, window, cx);
        return (el.cursor_not_allowed(), live);
    }
    let Some(h) = on_click else { return (el, Live::default()) };
    touch(operable(el, t, h), t, feel, None, true, None, window, cx)
}

/// A control that is out of play for a moment without looking disabled (its action is running).
pub(crate) fn resting(el: Stateful<Div>, t: &Tokens, window: &mut Window, cx: &mut App) -> Stateful<Div> {
    touch(el, t, Feel::none(), None, false, None, window, cx).0
}

/// The light of [`alive`] on something that is not a control by itself (the frame of a text field): colours
/// only, with no cursor, focus or depth.
pub(crate) fn glow(el: Stateful<Div>, t: &Tokens, feel: Feel, window: &mut Window, cx: &mut App) -> (Stateful<Div>, Live) {
    let (el, live) = touch(el, t, feel, None, true, None, window, cx);
    (el.top(px(0.)), live)
}

// ---------------------------------------------------------------------------
// Icons that answer
// ---------------------------------------------------------------------------

/// What an icon does while its control is hovered: turns (in full turns) and shift (in px). Only icons whose
/// drawing suggests a movement have one.
fn gesture(icon: IconName) -> (f32, f32, f32) {
    use IconName::*;
    match icon {
        Plus | X => (0.25, 0., 0.),
        Settings => (0.17, 0., 0.),
        RefreshCw => (0.5, 0., 0.),
        Undo2 => (-0.06, 0., 0.),
        Redo2 => (0.06, 0., 0.),
        Trash2 | Pencil | Feather | Wand | Brain | Bell | Leaf => (-0.035, 0., 0.),
        Star | Sparkles | Pin => (0.05, 0., 0.),
        ChevronRight | ChevronsRight | Send | LogIn | LogOut | SkipForward => (0., 2., 0.),
        ChevronLeft | SkipBack => (0., -2., 0.),
        ChevronDown | Download => (0., 0., 1.5),
        ChevronUp | Upload | ArrowUp => (0., 0., -1.5),
        ArrowRight => (0., 2., 0.),
        ArrowLeft => (0., -2., 0.),
        ArrowDown => (0., 0., 1.5),
        ExternalLink | ArrowUpRight | Rocket => (0., 1., -1.),
        _ => (0., 0., 0.),
    }
}

/// Draw `icon` answering to its control: its gesture while hovered, and a small squeeze while pressed.
/// Nothing around it moves.
pub(crate) fn lively(icon: Icon, name: IconName, live: Live) -> AnyElement {
    let (turns, x, y) = gesture(name);
    let icon = if live.press != 0. || live.pop != 0. { icon.scale(1. - 0.12 * live.press - live.pop) } else { icon };
    let icon = if turns != 0. && live.swing != 0. { icon.rotate(turns * live.swing) } else { icon };
    if (x, y) == (0., 0.) {
        return icon.into_any_element();
    }
    div().relative().flex_none().left(px(x * live.swing)).top(px(y * live.swing)).child(icon).into_any_element()
}

/// For a control whose icon stands for a state (play and pause, copy and done): how small the new icon still
/// is while it pops in. 0 until the icon changes for the first time.
pub(crate) fn replaced(id: ElementId, icon: Option<IconName>, t: &Tokens, window: &mut Window, cx: &mut App) -> f32 {
    let state = window.use_keyed_state(id, cx, |_, _| (icon, None::<Instant>));
    let (last, mut since) = *state.read(cx);
    if last != icon {
        since = Some(Instant::now());
        state.update(cx, |s, _| *s = (icon, since));
    }
    let Some(since) = since.filter(|_| !t.reduce_motion) else { return 0. };
    let p = since.elapsed().as_secs_f32() / t.motion_slow.as_secs_f32();
    if p >= 1. {
        return 0.;
    }
    window.request_animation_frame();
    0.45 * (1. - t.ease_emphasized.func()(p))
}

// ---------------------------------------------------------------------------
// Tap
// ---------------------------------------------------------------------------

/// A drop-in for a hand-made `div().id(..)` control of the app: the colours given to `.hover(..)` and
/// `.active(..)` glide instead of switching, and it sinks a pixel while pressed. Everything else is a `div`.
///
/// Do not use it for the rows of long or virtualised lists; those keep GPUI's instant hover.
#[derive(IntoElement)]
pub struct Tap {
    el: Stateful<Div>,
    feel: Feel,
    hover_opacity: Option<f32>,
    also: Option<HoverListener>,
}

/// An empty [`Tap`]; `id` must be stable and unique among its siblings.
pub fn tap(id: impl Into<ElementId>) -> Tap {
    Tap { el: div().id(id), feel: Feel::none(), hover_opacity: None, also: None }
}

impl Styled for Tap {
    fn style(&mut self) -> &mut StyleRefinement {
        self.el.style()
    }
}

impl ParentElement for Tap {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.el.extend(elements);
    }
}

/// The plain colour of a refinement, taken out of it.
fn take_bg(s: &mut StyleRefinement) -> Option<Hsla> {
    let c = s.background.as_ref().and_then(|f| f.color()).and_then(|b| b.as_solid())?;
    s.background = None;
    Some(c)
}

impl InteractiveElement for Tap {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.el.interactivity()
    }
    fn hover(mut self, f: impl FnOnce(StyleRefinement) -> StyleRefinement) -> Self {
        let mut s = f(StyleRefinement::default());
        self.feel.hover_bg = take_bg(&mut s);
        self.feel.hover_fg = s.text.color.take();
        self.feel.hover_border = s.border_color.take();
        self.hover_opacity = s.opacity.take();
        self.el = self.el.hover(move |_| s);
        self
    }
}

impl StatefulInteractiveElement for Tap {
    fn active(mut self, f: impl FnOnce(StyleRefinement) -> StyleRefinement) -> Self {
        let mut s = f(StyleRefinement::default());
        self.feel.active_bg = take_bg(&mut s);
        self.el = self.el.active(move |_| s);
        self
    }
    fn on_hover(mut self, f: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.also = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Tap {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx).clone();
        touch(self.el, &t, self.feel, self.hover_opacity, true, self.also, window, cx).0
    }
}

// ---------------------------------------------------------------------------
// Glide: one highlight shared by the rows of a short list
// ---------------------------------------------------------------------------

/// Where the shared highlight of a list is: the row under the pointer, and the last one it marked.
#[derive(Default)]
pub(crate) struct GlideState {
    pub over: Option<usize>,
    last: Option<usize>,
    shown: bool,
    epoch: usize,
}

/// The highlight that slides between the rows of a menu or palette. `at` is the row to mark (`None` fades it
/// out where it was) and `place` gives a row's top and height. It appears on its row, and slides only from
/// one row to another.
pub(crate) fn glide(
    id: ElementId,
    state: &Entity<GlideState>,
    t: &Tokens,
    at: Option<usize>,
    fill: Hsla,
    el: Div,
    place: impl Fn(usize) -> Option<(f32, f32)>,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let (ix, epoch) = state.update(cx, |s, _| {
        if at.is_some() && !s.shown {
            s.epoch += 1;
        }
        s.shown = at.is_some();
        s.last = at.or(s.last);
        (s.last, s.epoch)
    });
    let (y, h) = place(ix?)?;
    let key = |part: &str| ElementId::from((id.clone(), SharedString::from(format!("{part}-{epoch}"))));
    use crate::motion::glided;
    let y = glided(key("y"), t, y, t.motion_base, 0., window, cx);
    let h = glided(key("h"), t, h, t.motion_base, 0., window, cx);
    let on = ElementId::from((id.clone(), SharedString::from("in")));
    let v = glided(on, t, if at.is_some() { 1. } else { 0. }, t.motion_hover, 0., window, cx).clamp(0., 1.);
    let fill = crate::motion::fade_color(ElementId::from((id.clone(), SharedString::from("fill"))), t, fill, window, cx);
    (v > 0.).then(|| el.absolute().top(px(y)).h(px(h)).bg(fill).opacity(v).into_any_element())
}

#[cfg(test)]
mod tests {
    use super::*;
    use web_time::Duration;

    fn run(track: &mut Track, target: f32, config: gpui::SpringConfig, ms: u64) -> bool {
        let mut moving = true;
        for _ in 0..ms / 8 {
            moving = track.step(0.008, target, config, false);
        }
        moving
    }

    #[test]
    fn a_track_at_rest_does_not_jump_after_a_long_pause() {
        let mut k = Track::rest();
        // an hour idle, then the pointer arrives
        assert!(k.step(3600., 1., spring_for(Duration::from_millis(120), 0.), false));
        assert_eq!(k.at.position, 0.);
    }

    #[test]
    fn a_track_settles_and_stops_asking_for_frames() {
        let mut k = Track::rest();
        assert!(!run(&mut k, 1., spring_for(Duration::from_millis(120), 0.), 400));
        assert_eq!(k.at.position, 1.);
    }

    #[test]
    fn letting_go_overshoots_a_little() {
        let mut k = Track::rest();
        run(&mut k, 1., spring_for(Duration::from_millis(90), 0.), 400);
        let mut low = 1f32;
        for _ in 0..100 {
            k.step(0.008, 0., spring_for(Duration::from_millis(240), 0.45), false);
            low = low.min(k.at.position);
        }
        assert!(low < -0.02 && low > -0.4, "{low}");
        assert_eq!(k.at.position, 0.);
    }

    #[test]
    fn pressed_wins_over_hover() {
        let c = |l: f32| Hsla { h: 0., s: 0., l, a: 1. };
        let at = |hover, press| layered(c(0.), Some(c(0.5)), Some(c(1.)), Live { hover, press, ..Live::default() });
        assert!(at(0., 0.).l < 0.01);
        assert!((at(1., 0.).l - 0.5).abs() < 0.01);
        assert!(at(1., 1.).l > 0.99);
    }
}
