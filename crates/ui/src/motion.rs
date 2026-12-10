//! Motion helpers: the one place that wraps GPUI's animation machinery.
//!
//! # What GPUI can and cannot do (0.3.0)
//!
//! Declaratively, per element and without view state:
//! - **Mount animations**: [`AnimationExt::with_animation`] runs a one-shot animation the
//!   first frame an element id appears (and again if it unmounts and mounts later). Used by
//!   [`fade_in`], [`slide_in`], [`pop_in`]. Changing the id restarts it (see [`replay_id`]).
//! - **Loops**: `with_animation(.. .repeat())` ([`pulse`]); SVG spinners via
//!   `Icon::spin`, which GPUI runs on its paint clock without re-rendering the view.
//! - **Value transitions**: [`AnimationExt::with_spring`] keeps a spring per element id and
//!   retargets it with velocity when the target changes, so a re-render with a new state
//!   animates from the old value instead of jumping ([`tween`], [`tween_bool`]).
//! - Paint-only transforms exist only on SVGs (`Icon::rotate/scale`); plain `div`s cannot
//!   be scaled, so there is no true "scale-in": [`pop_in`] is fade + a few px of slide.
//!
//! Not possible declaratively:
//! - **Hover/press fills** cannot be transitioned: `.hover(..)` styles switch instantly.
//! - **Exit animations**: an element that is no longer rendered is gone. Use [`Presence`]
//!   in the owning view to keep it mounted while [`leave`] plays.
//! - Animating layout (height/width of content) is possible through springs on `Pixels`
//!   but the content still reflows each frame; clip it with `overflow_hidden`.
//!
//! `reduce_motion` (tokens) is honoured here: slides, springs and loops collapse to instant,
//! fades shrink to `motion_fast`.

use std::time::{Duration, Instant};

use gpui::{
    Animation, AnimationExt, App, Context, ElementId, InteractiveElement, IntoElement, Pixels, Styled, px,
    SpringAnimation, SpringConfig, SpringPlayback, SpringTarget, pulsating_between,
};

use crate::Tokens;

/// Easing curve (CSS cubic-bezier control points).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ease {
    /// Standard ease-out: fast start, long soft landing (entering).
    Out,
    /// Ease-in: slow start, quick finish (leaving).
    In,
    /// Ease-out with a slight overshoot (small things only).
    Emphasized,
    /// Constant rate.
    Linear,
}

impl Ease {
    fn points(self) -> Option<(f32, f32, f32, f32)> {
        match self {
            Ease::Out => Some((0.22, 1.0, 0.36, 1.0)),
            Ease::In => Some((0.55, 0.0, 0.85, 0.2)),
            Ease::Emphasized => Some((0.34, 1.45, 0.64, 1.0)),
            Ease::Linear => None,
        }
    }
    /// The easing function mapping 0..=1 time to progress.
    pub fn func(self) -> impl Fn(f32) -> f32 + 'static {
        let p = self.points();
        move |x| match p {
            Some((x1, y1, x2, y2)) => cubic_bezier(x1, y1, x2, y2, x),
            None => x,
        }
    }
}

/// Solve a CSS-style cubic bezier at time `x`.
fn cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32, x: f32) -> f32 {
    if x <= 0. {
        return 0.;
    }
    if x >= 1. {
        return 1.;
    }
    let bez = |a: f32, b: f32, s: f32| 3. * a * (1. - s) * (1. - s) * s + 3. * b * (1. - s) * s * s + s * s * s;
    let (mut lo, mut hi) = (0f32, 1f32);
    let mut s = x;
    for _ in 0..20 {
        let bx = bez(x1, x2, s);
        if (bx - x).abs() < 1e-4 {
            break;
        }
        if bx < x { lo = s } else { hi = s }
        s = (lo + hi) / 2.;
    }
    bez(y1, y2, s)
}

/// Edge an element enters from or leaves toward.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    /// Moves down into place.
    Top,
    /// Moves up into place.
    Bottom,
    /// Moves right into place.
    Left,
    /// Moves left into place.
    Right,
}

/// An animation of `duration` with the given easing; under reduced motion it lasts `motion_fast`.
pub fn anim(t: &Tokens, duration: Duration, ease: Ease) -> Animation {
    let d = if t.reduce_motion { t.motion_fast } else { duration };
    Animation::new(d).with_easing(ease.func())
}

/// Id that changes with `epoch`, so an animation replays when `epoch` increments.
pub fn replay_id(id: impl Into<gpui::SharedString>, epoch: usize) -> ElementId {
    ElementId::NamedInteger(id.into(), epoch as u64)
}

/// Fade in on mount.
pub fn fade_in<E: IntoElement + Styled + 'static>(
    el: E,
    id: impl Into<ElementId>,
    t: &Tokens,
) -> impl IntoElement {
    el.with_animation(id, anim(t, t.motion_base, t.ease_out), |e, v| e.opacity(v))
}

fn offset(edge: Edge, dist: Pixels, remaining: f32) -> (Pixels, Pixels) {
    let d = dist * remaining;
    match edge {
        Edge::Top => (px(0.), -d),
        Edge::Bottom => (px(0.), d),
        Edge::Left => (-d, px(0.)),
        Edge::Right => (d, px(0.)),
    }
}

/// Fade and slide `dist` px in from `edge` on mount (`dist` 4..8 px). Under reduced motion: fade only.
pub fn slide_in<E: IntoElement + Styled + 'static>(
    el: E,
    id: impl Into<ElementId>,
    t: &Tokens,
    edge: Edge,
    dist: Pixels,
    duration: Duration,
) -> impl IntoElement {
    let still = t.reduce_motion;
    el.with_animation(id, anim(t, duration, t.ease_out), move |e, v| {
        let (x, y) = if still { (px(0.), px(0.)) } else { offset(edge, dist, 1. - v) };
        e.relative().left(x).top(y).opacity(v)
    })
}

/// Entrance for popovers, menus, palette and dialog cards: fade + 6 px rise.
/// (GPUI cannot scale a `div`, so this stands in for scale-in.)
pub fn pop_in<E: IntoElement + Styled + 'static>(el: E, id: impl Into<ElementId>, t: &Tokens) -> impl IntoElement {
    slide_in(el, id, t, Edge::Bottom, px(6.), t.motion_slow)
}

/// Leave animation (fade + slide toward `edge`, ease-in); pair with [`Presence`].
pub fn leave<E: IntoElement + Styled + 'static>(
    el: E,
    id: impl Into<ElementId>,
    t: &Tokens,
    edge: Edge,
    dist: Pixels,
) -> impl IntoElement {
    let still = t.reduce_motion;
    el.with_animation(id, anim(t, t.motion_base, t.ease_in), move |e, v| {
        let (x, y) = if still { (px(0.), px(0.)) } else { offset(edge, dist, v) };
        e.relative().left(x).top(y).opacity(1. - v)
    })
}

/// Looping fade between `min` and 1.0 (recording dot). Static under reduced motion.
pub fn pulse<E: IntoElement + Styled + 'static>(
    el: E,
    id: impl Into<ElementId>,
    t: &Tokens,
    min: f32,
) -> impl IntoElement {
    if t.reduce_motion {
        return el.with_animation(id, Animation::new(Duration::from_millis(1)), |e, _| e);
    }
    el.with_animation(
        id,
        Animation::new(Duration::from_millis(1600)).repeat().with_easing(pulsating_between(min, 1.0)),
        |e, v| e.opacity(v),
    )
}

/// Colour between `from` (phase 0) and `to` (phase 1); phases outside 0..=1 are clamped.
pub fn blend(from: gpui::Hsla, to: gpui::Hsla, phase: f32) -> gpui::Hsla {
    let p = phase.clamp(0., 1.);
    if p <= 0. {
        return from;
    }
    // Keep alpha too: interpolate in HSLA like GPUI's own `Interpolate` for Hsla.
    <gpui::Hsla as gpui::Interpolate>::interpolate(from, to, p)
}

/// Spring settings that settle in about `duration`. `bounce` 0 = critically damped, ~0.3 = slight overshoot.
pub fn spring_for(duration: Duration, bounce: f32) -> SpringConfig {
    let omega = 6.6 / duration.as_secs_f32().max(0.03);
    let k = omega * omega;
    let c = 2. * k.sqrt() * (1. - bounce.clamp(0., 0.8));
    SpringConfig::new(k, c, 1.)
}

/// Animate a value toward `target`. Re-rendering with a new target retargets the spring (keeping
/// velocity), so the value glides from where it is. `id` must be stable per element.
pub fn tween<E, T>(
    el: E,
    id: impl Into<ElementId>,
    t: &Tokens,
    target: T,
    duration: Duration,
    bounce: f32,
    apply: impl FnOnce(E, T::Output) -> E + 'static,
) -> impl IntoElement
where
    E: IntoElement + 'static,
    T: SpringTarget,
    T::Output: 'static,
{
    let mut a = SpringAnimation::new(spring_for(duration, bounce)).to(target).with_epsilon(0.002);
    if t.reduce_motion {
        a = a.playback(SpringPlayback::Completed);
    }
    el.with_spring(id, a, apply)
}

/// Like [`tween`] for a boolean state: `apply` receives a 0..=1 phase (may overshoot with `bounce`).
pub fn tween_bool<E>(
    el: E,
    id: impl Into<ElementId>,
    t: &Tokens,
    on: bool,
    duration: Duration,
    bounce: f32,
    apply: impl FnOnce(E, f32) -> E + 'static,
) -> impl IntoElement
where
    E: IntoElement + 'static,
{
    let target = if on { 1.0f32 } else { 0.0 };
    tween(el, id, t, target, duration, bounce, apply)
}

/// Keeps an element mounted while its leave animation plays. Store one in the owning view.
///
/// ```ignore
/// self.panel.set(false, t.motion_base, cx);      // start closing
/// if self.panel.mounted() { /* render; use `.is_open()` to pick enter vs leave */ }
/// ```
pub struct Presence {
    open: bool,
    leave_until: Option<Instant>,
    epoch: usize,
}

impl Presence {
    /// A presence that starts open or closed (no animation on the first render).
    pub fn new(open: bool) -> Self {
        Self { open, leave_until: None, epoch: 0 }
    }
    /// Whether the element should be in the tree right now (open, or still leaving).
    pub fn mounted(&self) -> bool {
        self.open || self.leave_until.is_some_and(|u| Instant::now() < u)
    }
    /// Whether the state is open (false while leaving).
    pub fn is_open(&self) -> bool {
        self.open
    }
    /// Increments on every change; use it to restart animations (see [`replay_id`]).
    pub fn epoch(&self) -> usize {
        self.epoch
    }
    /// Open or close. Closing keeps the element mounted for `hold` and then re-renders `cx`'s view
    /// once to drop it. Idle afterwards: no timer, no repaint.
    pub fn set<V: 'static>(&mut self, open: bool, hold: Duration, cx: &mut Context<V>) {
        if open == self.open {
            return;
        }
        self.open = open;
        self.epoch += 1;
        if open {
            self.leave_until = None;
        } else {
            self.leave_until = Some(Instant::now() + hold);
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(hold + Duration::from_millis(30)).await;
                this.update(cx, |_, cx| cx.notify()).ok();
            })
            .detach();
        }
        cx.notify();
    }
    /// Flip the state (see [`Presence::set`]).
    pub fn toggle<V: 'static>(&mut self, hold: Duration, cx: &mut Context<V>) {
        self.set(!self.open, hold, cx);
    }
}

/// Wrap `el` for a [`Presence`]: entering animation while open, leave animation while closing.
/// Returns `None` once unmounted. `first_render` open states should skip the entrance by
/// constructing the presence open and calling [`Presence::epoch`] == 0 (no animation then).
pub fn present<E: IntoElement + Styled + InteractiveElement + 'static>(
    p: &Presence,
    el: E,
    id: impl Into<gpui::SharedString>,
    t: &Tokens,
    edge: Edge,
    dist: Pixels,
    _cx: &App,
) -> Option<gpui::AnyElement> {
    if !p.mounted() {
        return None;
    }
    let id = replay_id(id, p.epoch());
    Some(if p.is_open() {
        if p.epoch() == 0 {
            el.into_any_element()
        } else {
            slide_in(el, id, t, edge, dist, t.motion_slow).into_any_element()
        }
    } else {
        leave(el, id, t, edge, dist).into_any_element()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bezier_endpoints_and_monotone_out() {
        let f = Ease::Out.func();
        assert_eq!(f(0.), 0.);
        assert_eq!(f(1.), 1.);
        assert!(f(0.3) > 0.3 && f(0.3) < 1.);
        assert!(f(0.5) > f(0.3));
    }

    #[test]
    fn emphasized_overshoots() {
        let f = Ease::Emphasized.func();
        assert!((0..100).any(|i| f(i as f32 / 100.) > 1.0));
    }

    #[test]
    fn spring_is_critically_damped_without_bounce() {
        let c = spring_for(Duration::from_millis(160), 0.);
        let (_, zeta) = c.canonical();
        assert!((zeta - 1.).abs() < 1e-3);
    }
}

pub use crate::motion_fx::{SHAKE, shake, shake_offset, stagger, stagger_progress};
