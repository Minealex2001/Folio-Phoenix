//! Effects added for the security screens, re-exported from [`crate::motion`]: the
//! wrong-password shake and staggered entrances. Both honour `reduce_motion`.

use std::time::Duration;

use gpui::{Animation, AnimationExt, ElementId, IntoElement, Styled, px};

use crate::Tokens;

/// Duration of the wrong-password shake.
pub const SHAKE: Duration = Duration::from_millis(400);

/// Horizontal offset (px) of the shake at progress `v` in 0..=1: a decaying sine, three swings.
pub fn shake_offset(v: f32) -> f32 {
    let v = v.clamp(0., 1.);
    (v * std::f32::consts::PI * 6.).sin() * (1. - v) * 8.
}

/// Shake an element sideways for [`SHAKE`] on mount; use `replay_id` so each failure replays it.
/// Under reduced motion the element does not move (the error colour carries the message).
pub fn shake<E: IntoElement + Styled + 'static>(el: E, id: impl Into<ElementId>, t: &Tokens) -> impl IntoElement {
    let still = t.reduce_motion;
    el.with_animation(id, Animation::new(SHAKE), move |e, v| {
        e.relative().left(if still { px(0.) } else { px(shake_offset(v)) })
    })
}

/// Progress (0..=1) of item `index` of a staggered group at group progress `v`: item `i` starts
/// `step` after item `i - 1` and then takes `dur`.
pub fn stagger_progress(v: f32, index: usize, step: Duration, dur: Duration) -> f32 {
    let total = dur + step * index as u32;
    let elapsed = v.clamp(0., 1.) * total.as_secs_f32();
    ((elapsed - step.as_secs_f32() * index as f32) / dur.as_secs_f32().max(1e-3)).clamp(0., 1.)
}

/// Fade and rise the `index`-th item of a group `step` after the previous one (replay with
/// `replay_id`). Under reduced motion every item just fades in over `motion_fast`.
pub fn stagger<E: IntoElement + Styled + 'static>(
    el: E,
    id: impl Into<ElementId>,
    t: &Tokens,
    index: usize,
    step: Duration,
    dur: Duration,
) -> impl IntoElement {
    let still = t.reduce_motion;
    let (step, dur) = if still { (Duration::ZERO, t.motion_fast) } else { (step, dur) };
    let total = dur + step * index as u32;
    let ease = t.ease_out.func();
    el.with_animation(id, Animation::new(total), move |e, v| {
        let p = ease(stagger_progress(v, index, step, dur));
        e.relative().top(if still { px(0.) } else { px(8.) * (1. - p) }).opacity(p)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shake_starts_and_ends_at_rest() {
        assert!(shake_offset(0.).abs() < 1e-4);
        assert!(shake_offset(1.).abs() < 1e-4);
        assert!((0..100).any(|i| shake_offset(i as f32 / 100.).abs() > 3.));
    }

    #[test]
    fn stagger_items_start_one_after_another() {
        let (step, dur) = (Duration::from_millis(40), Duration::from_millis(200));
        assert_eq!(stagger_progress(0., 3, step, dur), 0.);
        assert!(stagger_progress(1., 7, step, dur) > 0.999);
        let total = dur + step * 7;
        let at = |ms: u64| Duration::from_millis(ms).as_secs_f32() / total.as_secs_f32();
        assert!(stagger_progress(at(100), 0, step, dur) > stagger_progress(at(100), 2, step, dur));
        assert_eq!(stagger_progress(at(30), 1, step, dur), 0.);
    }
}
