//! Quill as a guide: the landscape of Home over the whole surface, Quill standing on the hill at the left
//! with a speech bubble over it, and a card at the right with whatever the owner puts in it. The installer
//! of Windows (`folio-setup`) and Folio's own «out of place» screens (macOS, Linux) use it. Reference: the
//! mockup `crates/ui/mockup/instalador/index.html` (`.wbody`, `.qwrap`, `.say`, `.card`, `speak()`).
//!
//! It decides nothing and has no fixed text: the owner says what Quill says ([`Guide::say`]), how far the
//! work has gone ([`Guide::set_progress`]: the sun rises with it) and draws the card on every frame
//! ([`Guide::compose`]).
//!
//! ```ignore
//! // once
//! let guide = cx.new(Guide::new);
//! guide.update(cx, |g, cx| g.say(hello_line, Mode::Idle, Some(Gesture::Hello), cx));
//! // on every render of the owner (its own view), with the card of the screen it is on
//! let card = div().p(px(26.)).child(...);
//! let scene = self.guide.update(cx, |g, cx| g.compose(card, window, cx));
//! div().size_full().flex().flex_col().child(title_bar).child(div().flex_1().relative().child(scene))
//! // a new screen: the card's content fades in again
//! self.guide.update(cx, |g, cx| g.turn(cx));
//! ```
//!
//! The scene fills its parent (give it a size, e.g. `flex_1().relative()` under a title bar) and measures
//! itself, so Quill stands on the land wherever the parent is. While something moves (the line, the sun) it
//! asks for frames of the view being rendered (the owner's); Quill has its own clock. Theme and «Reducir
//! movimiento» come from the tokens: with less motion the line appears at once, the sun jumps and nothing
//! slides; Quill still speaks and makes its gestures (calmer, as everywhere).

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{
    AnimationExt, AnyElement, BoxShadow, Context, Div, Entity, FontWeight, HighlightStyle, SharedString, StyledText, Window, canvas, div, point, px, relative,
};

use crate::hero::{self, Ambient, Landscape, Look, Scene, Tint};
use crate::mascot::{Gesture, Mascot, Mode};
use crate::motion::{Ease, anim, fade_in, replay_id};
use crate::{Appearance, Tokens, tokens};

/// Quill's box (px).
pub const QUILL: f32 = 136.;
/// The card: width and margin from the edges (px).
pub const CARD_W: f32 = 410.;
pub const CARD_MARGIN: f32 = 20.;
const CARD_RADIUS: f32 = 18.;
/// The widest the bubble gets.
const SAY_W: f32 = 270.;
/// The layer of land Quill stands on (0 the farthest), as in the mockup.
const HILL: usize = 0;

/// The old line goes out in this long before the new one comes (the mockup's `speak()`).
const SAY_OFF: Duration = Duration::from_millis(140);
/// Each word of the line fades in this long, this much after the one before.
const WORD: Duration = Duration::from_millis(240);
const WORD_STEP: Duration = Duration::from_millis(26);
/// The sun goes to its place in this long.
const SUN: Duration = Duration::from_millis(900);

/// The hour of the landscape at progress `p` (0..=1): from the night, with the moon low, to midday.
pub fn hour_of(p: f32) -> f32 {
    5.4 + p.clamp(0., 1.) * 6.6
}

/// From `at`, how far (0..=1) an animation of `long` has gone at `now`.
fn since(at: Instant, long: Duration, now: Instant) -> f32 {
    (now.saturating_duration_since(at).as_secs_f32() / long.as_secs_f32().max(1e-3)).clamp(0., 1.)
}

/// The landscape, Quill with its line, and the card. Make it with `cx.new(Guide::new)`.
pub struct Guide {
    quill: Entity<Mascot>,
    scene: Scene,
    tint: Tint,
    /// The line shown, and when it starts to appear.
    line: SharedString,
    line_at: Instant,
    /// The line before, going out from that moment.
    old: Option<(SharedString, Instant)>,
    /// The sun: where it comes from, where it goes, since when.
    hour_from: f32,
    hour_to: f32,
    hour_at: Instant,
    /// Bumped by [`Guide::turn`]: the card's content fades in again.
    page: usize,
    /// The size of the scene, measured when it was last laid out.
    size: Rc<Cell<(f32, f32)>>,
}

impl Guide {
    /// Quill asleep on the hill, no line, the night.
    pub fn new(cx: &mut Context<Self>) -> Self {
        let quill = cx.new(|cx| {
            let mut m = Mascot::new(QUILL);
            m.set_mode(Mode::Sleeping, cx);
            m
        });
        let now = Instant::now();
        let night = hour_of(0.);
        Self {
            quill,
            scene: Scene::Hills,
            tint: Tint::Accent,
            line: SharedString::default(),
            line_at: now,
            old: None,
            hour_from: night,
            hour_to: night,
            hour_at: now,
            page: 0,
            size: Rc::new(Cell::new((0., 0.))),
        }
    }

    /// Quill says `text` (an empty one hides the bubble), in `mode`, after making `gesture`. The line before
    /// goes out and the new one comes word by word.
    pub fn say(&mut self, text: impl Into<SharedString>, mode: Mode, gesture: Option<Gesture>, cx: &mut Context<Self>) {
        let text = text.into();
        self.quill.update(cx, |q, cx| {
            q.set_mode(mode, cx);
            if let Some(g) = gesture {
                q.play(g, cx);
            }
        });
        if text == self.line {
            cx.notify();
            return;
        }
        let now = Instant::now();
        let still = tokens(cx).reduce_motion;
        // What is on screen now goes out (unless it had not appeared yet).
        let showing = !self.line.is_empty() && now >= self.line_at;
        self.old = (showing && !still).then(|| (std::mem::take(&mut self.line), now));
        self.line = text;
        self.line_at = if self.old.is_some() { now + SAY_OFF } else { now };
        cx.notify();
    }

    /// Quill's mode alone (the line stays).
    pub fn set_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        self.quill.update(cx, |q, cx| q.set_mode(mode, cx));
    }

    /// A gesture alone (the line stays).
    pub fn play(&mut self, gesture: Gesture, cx: &mut Context<Self>) {
        self.quill.update(cx, |q, cx| q.play(gesture, cx));
    }

    /// How far the work has gone, 0..=1: the sky goes from night to day and the sun rises with it.
    pub fn set_progress(&mut self, p: f32, cx: &mut Context<Self>) {
        let to = hour_of(p);
        if (to - self.hour_to).abs() < 1e-4 {
            return;
        }
        let now = Instant::now();
        self.hour_from = if tokens(cx).reduce_motion { to } else { self.hour(now) };
        self.hour_to = to;
        self.hour_at = now;
        cx.notify();
    }

    /// What the landscape shows (Home's by default: hills in the accent). Folio passes the user's.
    pub fn set_look(&mut self, scene: Scene, tint: Tint, cx: &mut Context<Self>) {
        if (scene, tint) != (self.scene, self.tint) {
            (self.scene, self.tint) = (scene, tint);
            cx.notify();
        }
    }

    /// A new screen in the card: its content fades in again.
    pub fn turn(&mut self, cx: &mut Context<Self>) {
        self.page += 1;
        cx.notify();
    }

    /// Quill itself (its mode, or the level of `Listening`).
    pub fn quill(&self) -> &Entity<Mascot> {
        &self.quill
    }

    /// The line being shown (empty: none).
    pub fn line(&self) -> &SharedString {
        &self.line
    }

    fn hour(&self, now: Instant) -> f32 {
        let k = Ease::Out.func()(since(self.hour_at, SUN, now));
        self.hour_from + (self.hour_to - self.hour_from) * k
    }

    fn moving(&self, now: Instant) -> bool {
        let words = self.line.split(' ').count() as u32;
        let line_done = self.line_at + (WORD_STEP * words + WORD).max(Duration::from_millis(260));
        now < line_done || now < self.hour_at + SUN
    }

    /// The whole scene, with `card` in the card. Call it on every render of the view that shows it
    /// (`guide.update(cx, |g, cx| g.compose(card, window, cx))`); it fills its parent, which must be
    /// `relative()` and have a size. More children can be added to what it returns (e.g. the version, at the
    /// bottom left).
    pub fn compose(&mut self, card: impl IntoElement, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let t = tokens(cx).clone();
        let t = &t;
        let now = Instant::now();
        if self.moving(now) {
            window.request_animation_frame();
        }
        let (mut w, mut h) = self.size.get();
        if w < 1. || h < 1. {
            let v = window.viewport_size();
            (w, h) = (f32::from(v.width), f32::from(v.height));
        }
        // Measure the real box: a title bar above it moves the land, and Quill with it.
        let size = self.size.clone();
        let probe = canvas(
            move |b, window, _| {
                let got = (f32::from(b.size.width), f32::from(b.size.height));
                if (got.0 - size.get().0).abs() > 0.5 || (got.1 - size.get().1).abs() > 0.5 {
                    size.set(got);
                    window.refresh();
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();

        // Quill on the nearest hill, in the middle of what the card leaves free.
        let free = (w - CARD_W - CARD_MARGIN * 2.).max(QUILL + 40.);
        let qx = (free * 0.46).round();
        let qtop = (hero::ground_of(self.scene, HILL, true, w, h, qx) - QUILL * 0.86).round();
        let say_left = (qx - QUILL).max(16.);
        let say_w = SAY_W.min(free - say_left - 8.).max(120.);
        let say_bottom = (h - qtop + 18.).round();
        // The sun and the moon go between the line and the card (as in the mockup), never behind Quill's head.
        let lane_left = (say_left + say_w + 30.).max(qx + QUILL * 0.6);
        let lane_right = (free - 34.).max(lane_left);

        let look = Look { scene: self.scene, tint: self.tint, hour: self.hour(now) };
        let land = Landscape::window_mirrored("guide-land", look)
            .animated()
            .ambient(Ambient { time: 20., pointer: (0., 0.) })
            .sky_lane(lane_left, lane_right);

        div()
            .size_full()
            .absolute()
            .top_0()
            .left_0()
            .overflow_hidden()
            .bg(t.bg_window)
            .child(probe)
            .child(land)
            .child(self.standing(qx, qtop, t))
            .children(self.bubble(say_left, say_bottom, say_w, t, now))
            .child(self.card(card.into_any_element(), t))
    }

    /// Quill, with its shade on the ground.
    fn standing(&self, x: f32, top: f32, t: &Tokens) -> AnyElement {
        let shade = BoxShadow {
            color: gpui::black().opacity(if t.appearance == Appearance::Dark { 0.3 } else { 0.18 }),
            offset: point(px(0.), px(0.)),
            blur_radius: px(QUILL * 0.035),
            spread_radius: px(QUILL * 0.015),
            inset: false,
        };
        div()
            .absolute()
            .left(px(x - QUILL / 2.))
            .top(px(top))
            .size(px(QUILL))
            .child(
                div()
                    .absolute()
                    .left(px(QUILL * 0.2))
                    .top(px(QUILL * 0.885))
                    .w(px(QUILL * 0.6))
                    .h(px(QUILL * 0.04))
                    .rounded_full()
                    .bg(gpui::black().opacity(0.12))
                    .shadow(vec![shade]),
            )
            .child(self.quill.clone())
            .into_any_element()
    }

    /// The line over Quill: the old one going out, or the new one coming word by word.
    fn bubble(&self, left: f32, bottom: f32, max_w: f32, t: &Tokens, now: Instant) -> Option<AnyElement> {
        let still = t.reduce_motion;
        let out = Ease::Out.func();
        let (text, opacity, drop, words) = if now < self.line_at {
            let (old, at) = self.old.as_ref()?;
            let k = since(*at, SAY_OFF, now);
            (old.clone(), 1. - k, 6. * k, Vec::new())
        } else {
            if self.line.is_empty() {
                return None;
            }
            let opacity = if still { 1. } else { out(since(self.line_at, t.motion_base, now)) };
            let drop = if still { 0. } else { 6. * (1. - out(since(self.line_at, t.motion_slow, now))) };
            // Word by word; the text is laid out whole from the start, so nothing jumps.
            let mut words = Vec::new();
            if !still {
                let mut from = 0;
                for (i, word) in self.line.split_inclusive(' ').enumerate() {
                    let to = from + word.len();
                    let v = out(since(self.line_at + WORD_STEP * i as u32, WORD, now));
                    if v < 1. {
                        words.push((from..to, HighlightStyle { color: Some(t.text_strong.opacity(v)), ..Default::default() }));
                    }
                    from = to;
                }
            }
            (self.line.clone(), opacity, drop, words)
        };
        if opacity < 0.01 {
            return None;
        }
        let shade = BoxShadow {
            color: gpui::black().opacity(if t.appearance == Appearance::Dark { 0.28 } else { 0.14 }),
            offset: point(px(0.), px(10.)),
            blur_radius: px(15.),
            spread_radius: px(0.),
            inset: false,
        };
        Some(
            div()
                .absolute()
                .left(px(left))
                .bottom(px(bottom - drop))
                .max_w(px(max_w))
                .px(px(15.))
                .py(px(10.))
                .rounded(px(16.))
                .rounded_bl(px(5.))
                .bg(t.surface_raised)
                .border_1()
                .border_color(t.border_strong)
                .shadow(vec![shade])
                .font_family(t.serif.clone())
                .text_size(t.text_body)
                .line_height(relative(1.4))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.text_strong)
                .opacity(opacity)
                .child(StyledText::new(text).with_highlights(words))
                .into_any_element(),
        )
    }

    /// The card at the right. It rises in once; its content fades in again with each [`Guide::turn`].
    fn card(&self, content: AnyElement, t: &Tokens) -> AnyElement {
        let inner = div().size_full().flex().flex_col();
        let body = div()
            .absolute()
            .right(px(CARD_MARGIN))
            .top(px(CARD_MARGIN))
            .bottom(px(CARD_MARGIN))
            .w(px(CARD_W))
            .rounded(px(CARD_RADIUS))
            .bg(t.surface)
            .border_1()
            .border_color(t.border)
            .shadow(card_shadow(t))
            .overflow_hidden()
            .child(fade_in(inner.child(content), replay_id("guide-page", self.page), t));
        // (it rises by its top and bottom: a relative offset would undo the absolute place)
        let still = t.reduce_motion;
        body.with_animation("guide-card", anim(t, t.motion_slower, Ease::Out), move |e, v| {
            let rise = if still { 0. } else { 14. * (1. - v) };
            e.top(px(CARD_MARGIN + rise)).bottom(px(CARD_MARGIN - rise)).opacity(v)
        })
        .into_any_element()
    }
}

/// The soft shadow of what floats over the landscape (the ink of the light theme's is its text's).
pub fn card_shadow(t: &Tokens) -> Vec<BoxShadow> {
    let dark = t.appearance == Appearance::Dark;
    let ink = if dark { gpui::black() } else { t.text };
    let one = |a, y, blur| BoxShadow { color: ink.opacity(a), offset: point(px(0.), px(y)), blur_radius: px(blur), spread_radius: px(0.), inset: false };
    if dark { vec![one(0.5, 24., 70.), one(0.3, 2., 8.)] } else { vec![one(0.22, 24., 70.), one(0.1, 2., 8.)] }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sun_rises_with_the_progress() {
        let night = hero::celestial(hour_of(0.));
        let day = hero::celestial(hour_of(1.));
        assert!(night.moon && !day.moon);
        let mut last = hour_of(0.);
        for i in 1..=20 {
            let h = hour_of(i as f32 / 20.);
            assert!(h > last);
            last = h;
        }
        assert_eq!(hour_of(-1.), hour_of(0.));
        assert_eq!(hour_of(2.), hour_of(1.));
    }

    #[test]
    fn quill_stands_on_the_land_of_the_mockup_window() {
        // The mockup's window: 780 x 444 under its bar; Quill's top near 186 px, the bubble above it.
        let (w, h) = (780., 444.);
        let free = w - CARD_W - CARD_MARGIN * 2.;
        let qx = free * 0.46;
        let top = hero::ground_of(Scene::Hills, HILL, true, w, h, qx) - QUILL * 0.86;
        assert!(top > 120. && top < 300., "{top}");
        assert!(qx + QUILL / 2. < w - CARD_W - CARD_MARGIN);
    }
}
