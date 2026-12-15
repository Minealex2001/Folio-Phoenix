//! Numbers that travel: where something is on its way from one place to another, by the clock. The scene
//! moves many things at once (Quill, the card, the notebook) and asks them all in each frame, so they are
//! plain values here and not an animation per element.

use std::time::{Duration, Instant};

use folio_ui::motion::cubic_bezier;

/// The shape of a movement.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Curve {
    /// Fast, then a long landing: cards, panels, fades.
    Out,
    /// Passes its place a little and comes back: the notebook, small things.
    Spring,
    /// Quill's hops between places.
    Hop,
}

impl Curve {
    pub fn at(self, x: f32) -> f32 {
        let (a, b, c, d) = match self {
            Curve::Out => (0.22, 1., 0.36, 1.),
            Curve::Spring => (0.34, 1.45, 0.64, 1.),
            Curve::Hop => (0.3, 1.25, 0.5, 1.),
        };
        cubic_bezier(a, b, c, d, x)
    }
}

/// How a [`Glide`] goes to its next place.
#[derive(Clone, Copy, Debug)]
pub struct How {
    pub ms: u64,
    pub curve: Curve,
}

pub const fn out(ms: u64) -> How {
    How { ms, curve: Curve::Out }
}
pub const fn spring(ms: u64) -> How {
    How { ms, curve: Curve::Spring }
}
pub const fn hop(ms: u64) -> How {
    How { ms, curve: Curve::Hop }
}

/// `N` numbers travelling together.
#[derive(Clone, Copy, Debug)]
pub struct Glide<const N: usize> {
    from: [f32; N],
    to: [f32; N],
    start: Instant,
    how: How,
}

impl<const N: usize> Glide<N> {
    /// At rest.
    pub fn new(at: [f32; N]) -> Self {
        Self { from: at, to: at, start: Instant::now(), how: out(0) }
    }

    /// The last one before a frame draws: go to `to` from wherever it is now.
    pub fn go(&mut self, to: [f32; N], how: How, now: Instant) {
        if to != self.to {
            self.from = self.at(now);
            (self.to, self.start, self.how) = (to, now, how);
        }
    }

    /// Be there at once.
    pub fn jump(&mut self, to: [f32; N]) {
        (self.from, self.to) = (to, to);
    }

    fn progress(&self, now: Instant) -> f32 {
        let total = self.how.ms as f32 / 1000.;
        if total <= 0. { 1. } else { (now.saturating_duration_since(self.start).as_secs_f32() / total).min(1.) }
    }

    pub fn moving(&self, now: Instant) -> bool {
        self.from != self.to && self.progress(now) < 1.
    }

    pub fn at(&self, now: Instant) -> [f32; N] {
        let p = self.progress(now);
        if p >= 1. || self.from == self.to {
            return self.to;
        }
        let v = self.how.curve.at(p);
        std::array::from_fn(|i| self.from[i] + (self.to[i] - self.from[i]) * v)
    }

    /// Where it comes from and where it goes.
    pub fn ends(&self) -> ([f32; N], [f32; N]) {
        (self.from, self.to)
    }
}

/// Progress 0..=1 of something that started `at` and takes `ms` after `delay` ms.
pub fn since(at: Instant, delay: u64, ms: u64, curve: Curve, now: Instant) -> f32 {
    let t = now.saturating_duration_since(at).saturating_sub(Duration::from_millis(delay)).as_secs_f32();
    curve.at((t * 1000. / ms.max(1) as f32).min(1.))
}

pub fn lerp(a: f32, b: f32, k: f32) -> f32 {
    a + (b - a) * k
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_goes_from_where_it_is_and_stops_there() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let mut g = Glide::new([0., 10.]);
        assert!(!g.moving(t0));
        g.go([100., 10.], out(100), t0);
        assert!(g.moving(ms(50)));
        let half = g.at(ms(50))[0];
        assert!(half > 50. && half < 100., "an ease-out is past the middle: {half}");
        // Turned back half way: it starts from there.
        g.go([0., 10.], out(100), ms(50));
        assert!((g.at(ms(50))[0] - half).abs() < 0.01);
        assert_eq!(g.at(ms(150)), [0., 10.]);
        assert!(!g.moving(ms(150)));
        // The same place again does not start anything.
        g.go([0., 10.], out(100), ms(200));
        assert!(!g.moving(ms(201)));
    }
}
