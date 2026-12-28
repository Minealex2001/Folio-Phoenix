//! Quill of the assistant: the same drawing with a spring in every part, twelve gestures and the eighteen things he
//! takes out. The numbers are those of the mockup (`REST`, `POSE` and `PROPS` of
//! `crates/ui/mockup/asistente/index.html`) and of Android (`ui/QuillRig.kt`): change them in the three.
//!
//! [`Rig`] moves him and writes a frame as SVG over [`VIEW`]; [`light`] draws what shines around him.

use std::f32::consts::PI;
use std::fmt::Write;

use gpui::{Hsla, Rgba};
use resvg::{tiny_skia, usvg};

use super::render::{BODY, BROW, BROW_R, CLOSED, HAPPY, LEAF, MOUTH, RIB};
use crate::motion::cubic_bezier;

/// The part of the plane that is drawn: what he takes out goes well beyond his 200 by 200 box. Left, top and side.
pub const VIEW: (f32, f32, f32) = (-70., -150., 400.);

/// His place in the pill: always this wide and this high, whatever he does and whatever he holds, so that nothing beside him
/// moves and nothing is cut. He is drawn smaller to fit in it with what he takes out ([`Rig::boxed`]).
pub const BOX: (f32, f32) = (68., 61.);
/// The left side and the ground of what is drawn in [`BOX`]: nothing goes beyond (measured by a test).
const LEFT: f32 = -27.;
const GROUND: f32 = 202.;

/// How much of it all fits in [`BOX`], with `has` in his hand: from its measures, the highest and the farthest it goes.
fn fit(has: Option<Prop>) -> f32 {
    let (top, right) = match has {
        None => (-76., 250.),
        Some(Prop::Torch) => (-160., 334.),
        Some(Prop::Sun) => (-112., 288.),
        Some(Prop::Plane) => (-76., 334.),
        Some(Prop::Alarm) => (-76., 312.),
        Some(_) => (-76., 292.),
    };
    (BOX.0 / (right - LEFT)).min(BOX.1 / (GROUND - top))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pose {
    #[default]
    Idle,
    Listen,
    Think,
    Search,
    Speak,
    Done,
    Fail,
    Ask,
    Write,
    Call,
    Sleep,
    Poke,
}

impl Pose {
    pub const ALL: [Pose; 12] =
        [Pose::Idle, Pose::Listen, Pose::Think, Pose::Search, Pose::Speak, Pose::Done, Pose::Fail, Pose::Ask, Pose::Write, Pose::Call, Pose::Sleep, Pose::Poke];
}

/// What he takes out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Prop {
    Torch,
    Phone,
    Alarm,
    Timer,
    Mute,
    Speaker,
    Music,
    Plane,
    Calendar,
    Check,
    Book,
    Pin,
    Umbrella,
    Sun,
    Camera,
    Pencil,
    Window,
    Lock,
}

impl Prop {
    pub const ALL: [Prop; 18] = [
        Prop::Torch,
        Prop::Phone,
        Prop::Alarm,
        Prop::Timer,
        Prop::Mute,
        Prop::Speaker,
        Prop::Music,
        Prop::Plane,
        Prop::Calendar,
        Prop::Check,
        Prop::Book,
        Prop::Pin,
        Prop::Umbrella,
        Prop::Sun,
        Prop::Camera,
        Prop::Pencil,
        Prop::Window,
        Prop::Lock,
    ];

    /// He puts it on instead of holding it.
    pub fn worn(self) -> bool {
        matches!(self, Prop::Music | Prop::Sun)
    }
}

/// The four colours of Quill and of what shines around him.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hues(pub [[u8; 3]; 4]);

impl Hues {
    /// Those of the accent as it is over dark: one of the three of the mockup, or its neighbours in the wheel.
    pub fn of(accent: Hsla) -> Self {
        let deg = accent.h * 360.;
        if accent.s < 0.6 && (66. ..90.).contains(&deg) {
            return Self([[169, 192, 106], [222, 232, 160], [92, 150, 104], [216, 190, 98]]);
        }
        if (200. ..216.).contains(&deg) {
            return Self([[143, 182, 217], [200, 226, 245], [92, 128, 190], [150, 205, 200]]);
        }
        if (250. ..275.).contains(&deg) {
            return Self([[185, 165, 230], [226, 212, 250], [128, 120, 214], [222, 160, 200]]);
        }
        // over a light background the accent is darker: what shines keeps the light of the dark one
        let rgb = Rgba::from(Hsla { l: accent.l.max(0.62), ..accent });
        let (h, s, v) = to_hsv(rgb.r, rgb.g, rgb.b);
        let turned = |by: f32, ks: f32, kv: f32| from_hsv((h + by + 360.) % 360., (s * ks).min(1.), (v * kv).min(1.));
        Self([turned(0., 1., 1.), turned(-8., 0.5, 1.2), turned(38., 1.05, 0.8), turned(-34., 1., 1.05)])
    }

    fn css(&self, i: usize) -> String {
        let [r, g, b] = self.0[i];
        format!("#{r:02x}{g:02x}{b:02x}")
    }
}

fn to_hsv(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let d = max - min;
    let h = if d == 0. {
        0.
    } else if max == r {
        60. * (((g - b) / d + 6.) % 6.)
    } else if max == g {
        60. * ((b - r) / d + 2.)
    } else {
        60. * ((r - g) / d + 4.)
    };
    (h, if max == 0. { 0. } else { d / max }, max)
}

fn from_hsv(h: f32, s: f32, v: f32) -> [u8; 3] {
    let c = v * s;
    let x = c * (1. - ((h / 60.) % 2. - 1.).abs());
    let (r, g, b) = match (h / 60.) as u8 {
        0 => (c, x, 0.),
        1 => (x, c, 0.),
        2 => (0., c, x),
        3 => (0., x, c),
        4 => (x, 0., c),
        _ => (c, 0., x),
    };
    [r, g, b].map(|q| ((q + v - c) * 255.).round() as u8)
}

const X: usize = 0;
const Y: usize = 1;
const ROT: usize = 2;
const SQ: usize = 3;
const LEAFS: usize = 4;
const EX: usize = 5;
const EY: usize = 6;
const EYE: usize = 7;
const MOUTHS: usize = 8;
const SMILE: usize = 9;
const BROWS: usize = 10;
const BROW2: usize = 11;
const HAPPYS: usize = 12;
const SHUT: usize = 13;
const LENS: usize = 14;
const STAR: usize = 15;
const ZZ: usize = 16;
const PROP: usize = 17;
const PARTS: usize = 18;

const REST: [f32; PARTS] = {
    let mut r = [0.; PARTS];
    r[EYE] = 1.;
    r[MOUTHS] = 1.;
    r[SMILE] = 1.;
    r
};

/// How hard each spring pulls.
fn stiff(k: usize) -> f32 {
    match k {
        MOUTHS | HAPPYS | SHUT | STAR => 700.,
        PROP => 190.,
        EX | EY => 420.,
        LEAFS => 150.,
        _ => 260.,
    }
}

/// How soon it stops.
fn damp(k: usize) -> f32 {
    2. * stiff(k).sqrt()
        * match k {
            LEAFS => 0.3,
            Y | SQ | ROT | PROP => 0.5,
            _ => 1.,
        }
}

fn fade(t: f32, d: f32) -> f32 {
    (-t * d).exp()
}

fn hop(t: f32, p: f32, h: f32) -> f32 {
    -h * (PI * (t % p) / p * 2.).sin().max(0.)
}

pub struct Rig {
    pose: Pose,
    was: Pose,
    has: Option<Prop>,
    want: Option<Prop>,
    back: f32,
    t: f32,
    since: f32,
    blink: f32,
    lid: f32,
    kick: f32,
    typed: usize,
    still: bool,
    seed: u32,
    /// The size he is drawn in.
    fit: f32,
    v: [f32; PARTS],
    d: [f32; PARTS],
    g: [f32; PARTS],
}

impl Rig {
    pub fn new(seed: u32) -> Self {
        let mut v = REST;
        v[Y] = 90.;
        v[SQ] = -0.25;
        Self {
            pose: Pose::Idle,
            was: Pose::Idle,
            has: None,
            want: None,
            back: 0.,
            t: 0.,
            since: 0.,
            blink: 1.6,
            lid: 1.,
            kick: 0.,
            typed: 0,
            still: false,
            seed: seed | 1,
            fit: fit(None),
            v,
            d: [0.; PARTS],
            g: REST,
        }
    }

    pub fn pose(&self) -> Pose {
        self.pose
    }

    /// What he has out.
    pub fn has(&self) -> Option<Prop> {
        self.has
    }

    /// `again`: from the start, even if he was at it already.
    pub fn to(&mut self, p: Pose, again: bool) {
        if self.pose == Pose::Poke && p != Pose::Poke && self.back > 0. {
            self.was = p;
            return;
        }
        if p == self.pose && !again {
            return;
        }
        self.pose = p;
        self.t = 0.;
    }

    pub fn take(&mut self, p: Option<Prop>) {
        self.want = p;
    }

    pub fn poke(&mut self) {
        if self.pose != Pose::Poke {
            self.was = self.pose;
        }
        self.back = 1.25;
        self.to(Pose::Poke, true);
    }

    /// How many letters are written: he follows them.
    pub fn typed(&mut self, n: usize) {
        if n != self.typed {
            self.kick = 1.;
        }
        self.typed = n;
    }

    fn chance(&mut self) -> f32 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        (self.seed % 10_000) as f32 / 10_000.
    }

    /// `dt` seconds more, with the voice this `loud` (0 to 1).
    pub fn step(&mut self, dt: f32, loud: f32) {
        let dt = dt.clamp(0., 0.05);
        self.still = false;
        self.t += dt;
        self.kick *= (-dt * 9.).exp();
        if self.pose == Pose::Poke {
            self.back -= dt;
            if self.back < 0. {
                self.pose = self.was;
                self.t = 0.;
            }
        }
        self.aim(self.t, loud);
        self.blink -= dt;
        // what he had is put away before the next comes out; and as it comes out, he looks at it
        if self.has != self.want && self.v[PROP] < 0.12 {
            self.has = self.want;
            self.since = 0.;
            self.v[PROP] = 0.;
            self.d[PROP] = 0.;
        }
        self.since += dt;
        // (he makes room before it is out)
        let to = fit(self.has).min(fit(self.want));
        self.fit += (to - self.fit) * (1. - (-dt * if to < self.fit { 26. } else { 9. }).exp());
        self.g[PROP] = 0.;
        if let Some(p) = self.has.filter(|_| self.has == self.want && self.fit < to * 1.06) {
            self.g[PROP] = 1.;
            if !p.worn() {
                self.g[ROT] += 5.;
                if self.since < 1.1 {
                    self.g[EX] = 7.;
                    self.g[EY] = 1.;
                }
            }
        }
        if self.has == Some(Prop::Music) {
            self.g[ROT] += 7. * (self.t * 7.).sin();
        }
        if self.blink < -0.13 {
            self.blink = 1.4 + self.chance() * 3.6;
        }
        self.lid = if self.blink < 0. { 0.08 } else { 1. };
        let h = dt / 4.;
        for k in 0..PARTS {
            for _ in 0..4 {
                self.d[k] += ((self.g[k] - self.v[k]) * stiff(k) - self.d[k] * damp(k)) * h;
                self.v[k] += self.d[k] * h;
            }
        }
    }

    /// Where he would end up, with no movement.
    pub fn settle(&mut self) {
        self.still = true;
        if self.pose == Pose::Poke {
            self.pose = self.was;
        }
        self.aim(0.3, 0.4);
        self.has = self.want;
        self.fit = fit(self.has);
        self.g[PROP] = if self.has.is_some() { 1. } else { 0. };
        self.g[X] = 0.;
        self.g[Y] = 0.;
        self.v = self.g;
        self.d = [0.; PARTS];
        self.t = 0.3;
        self.lid = 1.;
    }

    fn aim(&mut self, t: f32, v: f32) {
        let (kick, typed) = (self.kick, self.typed as f32);
        let sin = |x: f32| x.sin();
        self.g = REST;
        let g = &mut self.g;
        match self.pose {
            Pose::Idle => {
                let l = t % 7.;
                let (right, left) = (l > 2.2 && l < 3.6, l > 3.6 && l < 4.6);
                g[ROT] = 1.5 * sin(t * 0.9);
                g[SQ] = 0.02 * sin(t * 2.);
                g[LEAFS] = 4. * sin(t * 1.3) + if l > 5. { 16. * sin((l - 5.) * 16.) * fade(l - 5., 2.5) } else { 0. };
                g[EX] = if right { 5. } else if left { -6. } else { 0. };
                g[EY] = if l > 2.2 && l < 4.6 { -3. } else { 0. };
                g[BROWS] = if right { -4. } else { 0. };
            }
            Pose::Listen => {
                g[X] = 2.;
                g[ROT] = 7. + 3. * sin(t * 1.6);
                g[SQ] = 0.03 + 0.07 * v;
                g[LEAFS] = -14. - 30. * v + 5. * sin(t * 7.) * v;
                g[EYE] = 1.16;
                g[EX] = 4.;
                g[EY] = -2.;
                g[BROWS] = -5. - 5. * v;
                g[BROW2] = -3. - 6. * v;
                g[MOUTHS] = 0.6 + 0.3 * v;
            }
            Pose::Think => {
                g[ROT] = -6. + 4. * sin(t * 2.1);
                g[Y] = hop(t, 1.5, 7.);
                g[LEAFS] = 15. * sin(t * 4.2);
                g[EX] = 7. * sin(t * 1.7);
                g[EY] = -8.;
                g[BROWS] = -8.;
                g[BROW2] = 3.;
                g[MOUTHS] = 0.35;
                g[SQ] = 0.03 * sin(t * 4.2);
            }
            Pose::Search => {
                let k = (t % 1.5) / 1.5;
                g[ROT] = 5. * sin(t * 1.4);
                g[Y] = -2. + 3. * sin(t * 4.2);
                g[EX] = -8. + 16. * k;
                g[EY] = if t % 3. > 1.5 { 7. } else { 3. };
                g[EYE] = 1.12;
                g[BROWS] = -5.;
                g[BROW2] = -6.;
                g[LEAFS] = 12. * sin(t * 3.);
                g[MOUTHS] = 0.5;
                g[LENS] = 1.;
            }
            Pose::Speak => {
                g[Y] = -9. * sin(t * 3.4).abs() * (0.4 + v);
                g[ROT] = 6. * sin(t * 1.7);
                g[LEAFS] = 12. * sin(t * 3.4 + 1.);
                g[MOUTHS] = 0.35 + 1.35 * (sin(t * 9.5) * sin(t * 3.1 + 1.)).abs();
                g[SMILE] = 1.12;
                g[EX] = 3. * sin(t * 0.8);
                g[BROWS] = -4. * sin(t * 1.7).abs();
                g[BROW2] = -3.;
                g[SQ] = 0.05 * sin(t * 6.8);
            }
            Pose::Done => {
                g[Y] = if t < 0.5 {
                    -34. * sin(PI * t / 0.5)
                } else if t < 0.85 {
                    -13. * sin(PI * (t - 0.5) / 0.35)
                } else {
                    0.
                };
                g[ROT] = if t < 0.85 { 12. * sin(t * 9.) } else { 2. * sin(t * 1.5) };
                g[LEAFS] = if t < 1.6 { 32. * sin(t * 13.) * fade(t, 1.3) } else { 4. * sin(t * 2.) };
                g[HAPPYS] = if t < 2.6 { 1. } else { 0. };
                g[MOUTHS] = if t < 2.6 { 1.35 } else { 1. };
                g[SMILE] = 1.2;
                g[STAR] = if t < 1.5 { (t * 4.).min(1.) * (1. - t / 1.5) } else { 0. };
            }
            Pose::Fail => {
                g[X] = if t < 1. { 13. * sin(t * 19.) * fade(t, 2.4) } else { 0. };
                g[ROT] = if t < 1. { 0. } else { -5. };
                g[LEAFS] = 46.;
                g[EY] = 7.;
                g[EX] = if t > 1.4 { -5. } else { 0. };
                g[BROWS] = 5.;
                g[BROW2] = -7.;
                g[MOUTHS] = -0.7;
                g[SQ] = -0.07;
                g[EYE] = 0.86;
            }
            Pose::Ask => {
                g[ROT] = -10. + 2. * sin(t * 1.8);
                g[LEAFS] = -12. + 7. * sin(t * 2.6);
                g[EX] = 3.;
                g[EY] = -9.;
                g[EYE] = 1.14;
                g[BROWS] = -10.;
                g[BROW2] = -8.;
                g[MOUTHS] = 0.55;
                g[Y] = hop(t, 3., 8.);
            }
            Pose::Write => {
                g[ROT] = 4. + 1.5 * sin(t * 2.);
                g[Y] = 2.;
                g[EX] = -6. + (typed * 0.7).min(12.);
                g[EY] = 8.;
                g[BROWS] = 2.;
                g[LEAFS] = kick * 24. + 3. * sin(t * 2.);
                g[SQ] = -0.03 - kick * 0.05;
                g[MOUTHS] = 0.6;
            }
            Pose::Call => {
                let rings = t % 1.8 < 0.9;
                g[ROT] = if rings { 7. * sin(t * 36.) } else { 0. };
                g[LEAFS] = if rings { 30. * sin(t * 30.) } else { 0. };
                g[EX] = 3.;
                g[EY] = -3.;
                g[BROWS] = -6.;
                g[EYE] = 1.1;
                g[MOUTHS] = 0.7;
            }
            Pose::Sleep => {
                g[Y] = 3.;
                g[ROT] = 4.;
                g[SQ] = 0.055 * sin(t * 1.5) - 0.03;
                g[LEAFS] = 24. + 5. * sin(t * 1.5);
                g[SHUT] = 1.;
                g[MOUTHS] = 0.3;
                g[ZZ] = 1.;
            }
            Pose::Poke => {
                g[SQ] = if t < 0.16 { -0.34 } else { 0.1 * sin(t * 22.) * fade(t, 3.) };
                g[Y] = if t > 0.16 && t < 0.62 { -24. * sin(PI * (t - 0.16) / 0.46) } else { 0. };
                g[ROT] = if t < 1. { 14. * sin(t * 15.) * fade(t, 2.) } else { 0. };
                g[LEAFS] = 36. * sin(t * 17.) * fade(t, 2.);
                g[HAPPYS] = 1.;
                g[MOUTHS] = 1.5;
                g[STAR] = if t < 0.9 { 0.8 * (1. - t / 0.9) } else { 0. };
            }
        }
    }

    // ---- drawing

    /// This moment, as SVG.
    pub fn svg(&self, hues: &Hues) -> String {
        let (x, y, side) = VIEW;
        self.over(hues, (x, y, side, side))
    }

    /// The same in [`BOX`]: with [`image_in`].
    pub fn boxed(&self, hues: &Hues) -> String {
        let (w, h) = (BOX.0 / self.fit, BOX.1 / self.fit);
        self.over(hues, (LEFT, GROUND - h, w, h))
    }

    fn over(&self, hues: &Hues, (x, y, wide, high): (f32, f32, f32, f32)) -> String {
        let (v, d) = (&self.v, &self.d);
        let mut o = String::with_capacity(6000);
        let _ = write!(
            o,
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="{wide}" height="{high}" viewBox="{x} {y} {wide} {high}"><defs><linearGradient id="ray" gradientUnits="userSpaceOnUse" x1="0" y1="-42" x2="0" y2="-241.5"><stop offset="0" stop-color="#fff3b0" stop-opacity=".95"/><stop offset=".5" stop-color="#f7e08a" stop-opacity=".42"/><stop offset="1" stop-color="#f7e08a" stop-opacity="0"/></linearGradient></defs>"##
        );
        let s = (v[SQ] + d[Y].abs() * 0.0004).clamp(-0.35, 0.35);
        let p = v[PROP];
        let behind = self.has.is_some_and(|h| !h.worn()) && p < 0.62;
        if behind {
            self.prop(&mut o, hues, p, s);
        }
        self.whole(&mut o, hues, s);
        if !behind {
            self.prop(&mut o, hues, p, s);
        }
        self.lens(&mut o);
        self.stars(&mut o, hues);
        self.zs(&mut o, hues);
        o.push_str("</svg>");
        o
    }

    fn body(&self, s: f32, up: f32) -> String {
        format!("translate({:.2} {:.2}) rotate({:.2} 100 181) translate(100 181) scale({:.3} {:.3}) translate(-100 -181)", self.v[X], self.v[Y] + up, self.v[ROT], 1. - s * 0.8, 1. + s)
    }

    fn whole(&self, o: &mut String, hues: &Hues, s: f32) {
        let v = &self.v;
        let line = |w: f32| format!(r#"fill="none" stroke="{INK}" stroke-width="{w}" stroke-linecap="round" stroke-linejoin="round""#);
        let _ = write!(
            o,
            r#"<g transform="{}"><g transform="rotate({:.2} 118 68) translate(118 68) scale(1.3) translate(-118 -68)"><path d="{LEAF}" fill="{}"/><path d="{LEAF}" {}/><path d="{RIB}" {}/></g><path d="{BODY}" fill="{CREAM}"/><path d="{BODY}" {}/>"#,
            self.body(s, 0.),
            v[LEAFS] - self.d[ROT] * 0.05,
            hues.css(0),
            line(7.),
            line(4.),
            line(7.)
        );
        for (k, path) in [(BROWS, BROW), (BROW2, BROW_R)] {
            let _ = write!(o, r#"<path d="{path}" {} transform="translate({:.2} {:.2})"/>"#, line(4.), v[EX] * 0.3, v[k]);
        }
        if v[HAPPYS] < 0.5 && v[SHUT] < 0.5 {
            for (x, y) in [(88, 110), (112, 118)] {
                let _ = write!(
                    o,
                    r#"<ellipse rx="6" ry="12" fill="{INK}" transform="translate({:.2} {:.2}) rotate(18) scale(1 {:.3})"/>"#,
                    x as f32 + v[EX],
                    y as f32 + v[EY],
                    (v[EYE] * self.lid).max(0.06)
                );
            }
        }
        for (k, path) in [(HAPPYS, HAPPY), (SHUT, CLOSED)] {
            if v[k] >= 0.5 {
                let _ = write!(o, r#"<path d="{path}" {}/>"#, line(4.));
            }
        }
        let _ = write!(
            o,
            r#"<path d="{MOUTH}" fill="{INK}" transform="translate({:.2} {:.2}) translate(102 136) scale({:.3} {:.3}) translate(-102 -136)"/></g>"#,
            v[EX] * 0.35,
            v[EY] * 0.25,
            v[SMILE],
            if v[MOUTHS].abs() < 0.12 { 0.12 } else { v[MOUTHS] }
        );
    }

    fn lens(&self, o: &mut String) {
        let v = &self.v;
        let l = v[LENS];
        if l < 0.02 {
            return;
        }
        let k = 0.5 + 0.5 * l;
        let _ = write!(
            o,
            r##"<g opacity="{:.3}" transform="translate({:.2} {:.2}) translate(134 128) scale({k:.3}) translate(-134 -128)"><circle cx="134" cy="128" r="26" fill="#cfe0ea" fill-opacity=".33"/><path d="M152 150 L172 176" stroke="{INK}" stroke-width="8" stroke-linecap="round"/><circle cx="134" cy="128" r="26" fill="none" stroke="{INK}" stroke-width="8"/></g>"##,
            (l * 1.4).min(1.),
            v[EX] * 1.5,
            v[EY] + v[Y] + (1. - l) * 50.
        );
    }

    fn stars(&self, o: &mut String, hues: &Hues) {
        let star = self.v[STAR];
        if star <= 0.03 {
            return;
        }
        for i in 0..5 {
            let a = -2.9 + i as f32 * 0.66;
            let k = 1. - star;
            let _ = write!(
                o,
                r#"<path d="M0 -15 L4 -4 L15 0 L4 4 L0 15 L-4 4 L-15 0 L-4 -4 Z" fill="{}" stroke="{INK}" stroke-width="3" stroke-linejoin="round" transform="translate({:.2} {:.2}) rotate({:.1}) scale({:.3})"/>"#,
                hues.css(1),
                100. + a.cos() * (78. + 50. * k),
                80. + a.sin() * (70. + 46. * k),
                self.t * 140. + i as f32 * 30.,
                star * (1. + 0.35 * (i % 2) as f32)
            );
        }
    }

    fn zs(&self, o: &mut String, hues: &Hues) {
        let zz = self.v[ZZ];
        if zz < 0.02 {
            return;
        }
        for i in 0..2 {
            let k = (self.t * 0.45 + i as f32 * 0.5) % 1.;
            let a = (zz * (PI * k).sin()).clamp(0., 1.);
            let _ = write!(
                o,
                r#"<path d="M0 -20 H18 V-16 L6 -4 H18 V0 H0 V-4 L12 -16 H0 Z" fill="{0}" stroke="{INK}" stroke-width="7" stroke-linejoin="round" paint-order="stroke" opacity="{a:.3}" transform="translate({1:.2} {2:.2}) scale({3:.3})"/>"#,
                hues.css(1),
                140. + 30. * k + 8. * (k * 9.).sin(),
                50. - 62. * k,
                0.6 + 0.6 * k
            );
        }
    }

    fn prop(&self, o: &mut String, hues: &Hues, p: f32, s: f32) {
        let Some(it) = self.has else { return };
        let a = (p * 5.).min(1.);
        if a <= 0. {
            return;
        }
        let at = if it.worn() {
            self.body(s, -48. * (1. - p))
        } else {
            format!(
                "translate({:.2} {:.2}) rotate({:.2}) scale({:.3})",
                100. + 104. * p,
                150. - 26. * p + self.v[Y] * 0.55 + 3. * (self.t * 2.3).sin(),
                -70. * (1. - p) + self.v[ROT] * 0.4,
                (0.15 + 0.85 * p).max(0.05)
            )
        };
        let _ = write!(o, r#"<g transform="{at}" opacity="{a:.3}">"#);
        for n in things(it) {
            self.node(o, hues, &n);
        }
        o.push_str("</g>");
    }

    fn node(&self, o: &mut String, hues: &Hues, n: &Node) {
        let mut shown = 1.;
        // a delay of the past is part of it already; one still to come leaves it as it is
        let clock = self.since - n.delay;
        let _ = write!(o, r#"<g transform="{}"#, n.fixed);
        if !self.still && n.mv != Move::None && clock >= 0. {
            // it only flies once it is sent: until then it gets ready
            let clock = if n.mv == Move::Fly && self.pose == Pose::Ask { clock % (Move::Fly.lasts() * 0.3) } else { clock };
            let at = n.mv.at(clock);
            shown = at.shown;
            let _ = write!(
                o,
                r#" translate({:.2} {:.2}) rotate({:.2} {ox} {oy}) translate({ox} {oy}) scale({:.3} {:.3}) translate({} {})" opacity="{:.3}">"#,
                at.x,
                at.y,
                at.turn,
                at.sx,
                at.sy,
                -n.ox,
                -n.oy,
                at.alpha.clamp(0., 1.),
                ox = n.ox,
                oy = n.oy,
            );
        } else {
            o.push_str("\">");
        }
        if !n.d.is_empty() {
            let color = |c: &str| match c {
                "" => "none".to_string(),
                "g1" => hues.css(0),
                "g2" => hues.css(1),
                c => c.to_string(),
            };
            let stroke = if shown <= 0. { "" } else { n.stroke };
            let _ = write!(o, r#"<path d="{}" fill="{}" stroke="{}" stroke-width="{}" stroke-linejoin="round" stroke-linecap="{}""#, n.d, color(n.fill), color(stroke), n.width.max(1.), if n.butt { "butt" } else { "round" });
            if shown < 1. {
                let _ = write!(o, r#" stroke-dasharray="{:.1} 400""#, (n.dash * shown).max(0.1));
            }
            o.push_str("/>");
        }
        for k in &n.kids {
            self.node(o, hues, k);
        }
        o.push_str("</g>");
    }
}

const INK: &str = "#0d0e0b";
const CREAM: &str = "#f6f4ea";
const GOLD: &str = "#f2d56b";
const DUSK: &str = "#565a4c";
const RED: &str = "#e5735f";
const SKY: &str = "#8fb6d9";
const MOSS: &str = "#626f3d";
const G1: &str = "g1";
const G2: &str = "g2";

struct Frame {
    x: f32,
    y: f32,
    turn: f32,
    sx: f32,
    sy: f32,
    alpha: f32,
    shown: f32,
}

type Curve = (f32, f32, f32, f32);
const EASE: Curve = (0.42, 0., 0.58, 1.);
const EASE_OUT: Curve = (0., 0., 0.58, 1.);
const FLY_OUT: Curve = (0.5, 0., 0.8, 0.5);
const HOP_OUT: Curve = (0.3, 0., 0.7, 1.);
const SPRINGY: Curve = (0.3, 1.35, 0.45, 1.);

fn curve(c: Curve, k: f32) -> f32 {
    cubic_bezier(c.0, c.1, c.2, c.3, k)
}

/// From `a` to `b` while `k` goes from `from` to `to`.
fn between(k: f32, from: f32, to: f32, a: f32, b: f32, c: Option<Curve>) -> f32 {
    let f = ((k - from) / (to - from)).clamp(0., 1.);
    a + (b - a) * c.map_or(f, |c| curve(c, f))
}

/// How a part of what he takes out moves by itself: the `@keyframes` of the mockup.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Move {
    None,
    Beam,
    Ring,
    Wave,
    Hand,
    Slow,
    Fly,
    Flip,
    Turn,
    Tick,
    Hop,
    Drop,
    Flash,
    Note,
    Scrib,
    Open,
}

impl Move {
    fn lasts(self) -> f32 {
        match self {
            Move::None | Move::Scrib => 1.,
            Move::Beam | Move::Tick | Move::Open => 2.6,
            Move::Ring => 1.6,
            Move::Wave => 1.2,
            Move::Hand | Move::Fly => 2.4,
            Move::Slow => 9.,
            Move::Flip => 1.8,
            Move::Turn => 1.5,
            Move::Hop => 2.2,
            Move::Drop => 0.9,
            Move::Flash => 2.,
            Move::Note => 1.7,
        }
    }

    fn at(self, t: f32) -> Frame {
        let k = (t / self.lasts()) % 1.;
        let mut o = Frame { x: 0., y: 0., turn: 0., sx: 1., sy: 1., alpha: 1., shown: 1. };
        let there_and_back = |c| curve(c, if k < 0.5 { k * 2. } else { 2. - k * 2. });
        match self {
            Move::None => {}
            Move::Beam => {
                o.alpha = if k < 0.08 {
                    between(k, 0., 0.08, 0., 0.9, Some(EASE))
                } else if k < 0.12 {
                    between(k, 0.08, 0.12, 0.9, 0.2, Some(EASE))
                } else {
                    between(k, 0.12, 0.18, 0.2, 1., Some(EASE))
                }
            }
            Move::Ring => {
                if k < 0.5 {
                    let q = k / 0.1 % 1.;
                    o.turn = 11.
                        * if q < 0.25 {
                            q * 4.
                        } else if q < 0.75 {
                            2. - q * 4.
                        } else {
                            q * 4. - 4.
                        };
                }
            }
            Move::Wave => o.alpha = if k < 0.35 { between(k, 0., 0.35, 0., 1., Some(EASE_OUT)) } else { between(k, 0.65, 1., 1., 0., Some(EASE_OUT)) },
            Move::Hand | Move::Slow => o.turn = 360. * k,
            Move::Fly => {
                if k < 0.3 {
                    let f = if k < 0.15 { between(k, 0., 0.15, 0., 1., Some(FLY_OUT)) } else { between(k, 0.15, 0.3, 1., 0., Some(FLY_OUT)) };
                    o.x = -8. * f;
                    o.y = 7. * f;
                } else if k < 0.62 {
                    let f = between(k, 0.3, 0.62, 0., 1., Some(FLY_OUT));
                    (o.x, o.y, o.sx, o.alpha) = (120. * f, -120. * f, 1. - 0.5 * f, 1. - f);
                    o.sy = o.sx;
                } else {
                    let f = between(k, 0.63, 0.82, 1., 0., Some(FLY_OUT));
                    (o.x, o.y, o.sx, o.alpha) = (-20. * f, 14. * f, 1. - 0.7 * f, 1. - f);
                    o.sy = o.sx;
                }
            }
            Move::Flip => {
                if k < 0.7 {
                    let f = between(k, 0.35, 0.7, 0., 1., Some(EASE));
                    o.sy = 1. - 1.5 * f;
                    o.alpha = 1. - f;
                } else {
                    o.alpha = between(k, 0.71, 1., 0., 1., Some(EASE));
                }
            }
            Move::Turn => o.sx = between(k, 0.15, 0.85, 1., -1., Some(EASE)),
            Move::Tick => o.shown = between(k, 0.12, 0.38, 0., 1., Some(EASE_OUT)),
            Move::Hop => o.y = -15. * there_and_back(HOP_OUT),
            Move::Drop => {
                o.y = -26. + 50. * k;
                o.alpha = if k < 0.3 { k / 0.3 } else { (1. - k) / 0.7 };
            }
            Move::Flash => {
                let f = if k < 0.62 { between(k, 0.55, 0.62, 0., 1., None) } else { between(k, 0.62, 0.75, 1., 0., None) };
                o.alpha = f;
                o.sx = 0.3 + 0.95 * f;
                o.sy = o.sx;
            }
            Move::Note => {
                let f = curve(EASE_OUT, k);
                o.y = 14. - 60. * f;
                o.turn = -14. + 30. * f;
                o.alpha = if k < 0.3 { between(k, 0., 0.3, 0., 1., Some(EASE_OUT)) } else { between(k, 0.3, 1., 1., 0., Some(EASE_OUT)) };
            }
            Move::Scrib => {
                let f = there_and_back(EASE);
                (o.x, o.y, o.turn) = (13. * f, -3. * f, 7. * f);
            }
            Move::Open => {
                let f = between(k, 0.2, 0.4, 0., 1., Some(SPRINGY));
                (o.y, o.turn) = (-9. * f, 24. * f);
            }
        }
        // a scale of nothing cannot be drawn
        let some = |s: f32| if s.abs() < 0.01 { 0.01 } else { s };
        (o.sx, o.sy) = (some(o.sx), some(o.sy));
        o
    }
}

/// A piece, or several that move together about (`ox`, `oy`).
struct Node {
    d: String,
    fill: &'static str,
    stroke: &'static str,
    width: f32,
    butt: bool,
    /// How long its line is, to draw it little by little.
    dash: f32,
    mv: Move,
    ox: f32,
    oy: f32,
    delay: f32,
    fixed: &'static str,
    kids: Vec<Node>,
}

impl Node {
    fn new(d: impl Into<String>, fill: &'static str, stroke: &'static str, width: f32) -> Self {
        Self { d: d.into(), fill, stroke, width, butt: false, dash: 70., mv: Move::None, ox: 0., oy: 0., delay: 0., fixed: "", kids: Vec::new() }
    }
    fn mv(mut self, m: Move, ox: f32, oy: f32) -> Self {
        (self.mv, self.ox, self.oy) = (m, ox, oy);
        self
    }
    fn late(mut self, by: f32) -> Self {
        self.delay = by;
        self
    }
    fn dash(mut self, v: f32) -> Self {
        self.dash = v;
        self
    }
    fn butt(mut self) -> Self {
        self.butt = true;
        self
    }
}

/// Filled, with its outline.
fn k(fill: &'static str, d: impl Into<String>) -> Node {
    Node::new(d, fill, INK, 6.)
}

fn bare(fill: &'static str, d: impl Into<String>) -> Node {
    Node::new(d, fill, "", 0.)
}

fn wave(d: &str, late: f32) -> Node {
    Node::new(d, "", G2, 7.).mv(Move::Wave, 0., 0.).late(late)
}

fn set(m: Move, ox: f32, oy: f32, kids: Vec<Node>) -> Node {
    let mut n = Node::new("", "", "", 0.).mv(m, ox, oy);
    n.kids = kids;
    n
}

fn fixed(at: &'static str, kids: Vec<Node>) -> Node {
    let mut n = Node::new("", "", "", 0.);
    n.fixed = at;
    n.kids = kids;
    n
}

fn disc(cx: f32, cy: f32, r: f32) -> String {
    format!("M{} {cy}a{r} {r} 0 1 0 {} 0a{r} {r} 0 1 0 {} 0z", cx - r, 2. * r, -2. * r)
}

fn things(p: Prop) -> Vec<Node> {
    match p {
        Prop::Torch => vec![fixed(
            "rotate(24 0 -97.8)",
            vec![
                bare("url(#ray)", "M-19 -42 L-74 -225 Q0 -258 74 -225 L19 -42 Z").mv(Move::Beam, 0., 0.),
                k(DUSK, "M-13 -8 H13 V46 H-13 Z"),
                k(G1, "M-22 -40 H22 L14 -8 H-14 Z"),
                k(GOLD, "M-22 -47 H22 V-38 H-22 Z"),
                bare(CREAM, disc(0., 12., 5.)),
            ],
        )],
        Prop::Phone => vec![
            set(
                Move::Ring,
                -28.9,
                -25.,
                vec![fixed(
                    "translate(12 12) translate(-41 -37) scale(3.25) translate(-12 -12)",
                    vec![Node::new(
                        "M22 16.92v3a2 2 0 0 1-2.18 2 19.79 19.79 0 0 1-8.63-3.07 19.5 19.5 0 0 1-6-6 19.79 19.79 0 0 1-3.07-8.67A2 2 0 0 1 4.11 2h3a2 2 0 0 1 2 1.72 12.84 12.84 0 0 0 .7 2.81 2 2 0 0 1-.45 2.11L8.09 9.91a16 16 0 0 0 6 6l1.27-1.27a2 2 0 0 1 2.11-.45 12.84 12.84 0 0 0 2.81.7A2 2 0 0 1 22 16.92z",
                        G1,
                        INK,
                        1.9,
                    )],
                )],
            ),
            wave("M8 -28 Q24 -24 28 -8", 0.),
            wave("M10 -48 Q42 -42 48 -10", 0.2),
        ],
        Prop::Alarm => vec![
            set(
                Move::Ring,
                0.,
                3.1,
                vec![k("", "M-22 32 L-32 46 M22 32 L32 46"), k(GOLD, "M-38 -22 A20 20 0 0 1 -10 -38 Z M38 -22 A20 20 0 0 0 10 -38 Z"), k(CREAM, disc(0., 4., 36.)), k("", "M0 -16 V4 L14 13")],
            ),
            wave("M-50 -34 L-60 -44", 0.),
            wave("M50 -34 L60 -44", 0.),
        ],
        Prop::Timer => vec![
            k(DUSK, "M-8 -48 H8 V-34 H-8 Z"),
            k(G1, disc(0., 6., 39.)),
            k(CREAM, disc(0., 6., 27.)),
            Node::new("M0 6 V-12", "", RED, 6.).mv(Move::Hand, 0., 6.),
            bare(INK, disc(0., 6., 5.)),
        ],
        Prop::Mute => vec![
            k(GOLD, "M-34 24 Q-24 14 -24 -8 A24 24 0 0 1 24 -8 Q24 14 34 24 Z"),
            k(DUSK, "M-9 26 A9 9 0 0 0 9 26 Z"),
            Node::new("M-36 -36 L36 36", "", RED, 9.).mv(Move::Tick, 0., 0.).dash(102.),
        ],
        Prop::Speaker => vec![k(G1, "M-40 -13 H-22 L4 -36 V36 L-22 13 H-40 Z"), wave("M18 -14 Q28 0 18 14", 0.), wave("M31 -27 Q50 0 31 27", 0.2)],
        Prop::Music => {
            let band = "M36 112 C30 22 170 22 164 112";
            let cup = |x: f32| format!("M{} 96h6a9 9 0 0 1 9 9v20a9 9 0 0 1 -9 9h-6a9 9 0 0 1 -9 -9v-20a9 9 0 0 1 9 -9z", x + 9.);
            vec![
                Node::new(band, "", INK, 15.).butt(),
                Node::new(band, "", G1, 8.).butt(),
                k(DUSK, cup(20.)),
                k(DUSK, cup(156.)),
                bare(G2, "M194 62 v-32 l20 -5 v30 a8 7 0 1 1 -5 -6 v-17 l-10 3 v27 a8 7 0 1 1 -5 -6 z").mv(Move::Note, 198.5, 47.2),
                bare(G2, "M224 84 v-28 h6 q2 8 10 10 v7 q-6 -1 -10 -4 v15 a8 7 0 1 1 -6 -6 z").mv(Move::Note, 227., 73.9).late(-0.85),
            ]
        }
        Prop::Plane => vec![set(Move::Fly, 1., 1., vec![k(CREAM, "M-42 -4 L44 -38 L16 40 L-2 12 Z"), k(G1, "M44 -38 L-2 12 L-6 36 L-14 8 Z")])],
        Prop::Calendar => vec![
            k(CREAM, "M-36 -28 H36 V40 H-36 Z"),
            set(
                Move::Flip,
                0.,
                -14.,
                vec![k(CREAM, "M-36 -14 H36 V40 H-36 Z"), bare(G1, "M-24 0 h12 v11 h-12 z M-6 0 h12 v11 h-12 z M12 0 h12 v11 h-12 z M-24 18 h12 v11 h-12 z")],
            ),
            k(G1, "M-36 -34 H36 V-14 H-36 Z"),
            k("", "M-18 -44 V-28 M18 -44 V-28"),
        ],
        Prop::Check => vec![
            k(G1, "M-32 -34 H32 V44 H-32 Z"),
            k(CREAM, "M-22 -24 H22 V34 H-22 Z"),
            k(DUSK, "M-13 -44 H13 V-26 H-13 Z"),
            Node::new("M-13 6 L-3 17 L15 -9", "", MOSS, 9.).mv(Move::Tick, 0., 0.),
        ],
        Prop::Book => vec![
            k(G1, "M-48 -26 Q-22 -38 0 -24 Q22 -38 48 -26 V32 Q22 20 0 34 Q-22 20 -48 32 Z"),
            k(CREAM, "M-40 -30 Q-18 -38 0 -24 V28 Q-18 14 -40 23 Z M40 -30 Q18 -38 0 -24 V28 Q18 14 40 23 Z"),
            k(CREAM, "M36 -32 Q18 -38 0 -24 V26 Q18 13 36 21 Z").mv(Move::Turn, 0., -3.9),
        ],
        Prop::Pin => vec![
            k(G1, "M-46 22 L-16 10 L16 22 L46 10 V40 L16 50 L-16 40 L-46 50 Z"),
            k("", "M-16 10 V40 M16 22 V50"),
            set(Move::Hop, 0., -8., vec![k(RED, "M0 28 C-34 -6 -26 -44 0 -44 C26 -44 34 -6 0 28 Z"), k(CREAM, disc(0., -18., 8.))]),
        ],
        Prop::Umbrella => {
            let drop = |x: &str, late: f32| bare(SKY, format!("M{x} q-6 10 0 14 q6 -4 0 -14 z")).mv(Move::Drop, 0., 0.).late(late);
            let handle = "M0 -10 V34 Q0 46 -12 44";
            vec![
                drop("-34 26", 0.),
                drop("24 24", -0.3),
                drop("42 30", -0.6),
                Node::new(handle, "", INK, 12.),
                Node::new(handle, "", CREAM, 5.),
                k(SKY, "M-52 0 C-46 -56 46 -56 52 0 Q38 -13 26 0 Q13 -13 0 0 Q-13 -13 -26 0 Q-38 -13 -52 0 Z"),
            ]
        }
        Prop::Sun => vec![
            Node::new("M212 -8 V2 M212 66 V76 M170 34 H180 M244 34 H254 M182 4 l7 7 M235 57 l7 7 M242 4 l-7 7 M189 57 l-7 7", "", GOLD, 8.).mv(Move::Slow, 212., 34.),
            k(GOLD, disc(212., 34., 20.)),
            fixed(
                "rotate(16 201 228.5)",
                vec![
                    k("", "M62 104 H140"),
                    bare(INK, "M68 102 H98 V114 Q94 128 82 127 Q70 125 68 112 Z M104 102 H134 V112 Q132 126 120 127 Q107 127 104 114 Z"),
                    Node::new("M75 108 l8 0 M111 108 l8 0", "", "#d0d0cf", 4.),
                ],
            ),
        ],
        Prop::Camera => vec![
            k(DUSK, "M-44 -20 H-22 L-14 -34 H14 L22 -20 H44 V34 H-44 Z"),
            k(CREAM, disc(0., 7., 19.)),
            k(SKY, disc(0., 7., 9.)),
            bare(GOLD, "M34 -70 L41 -46 L64 -52 L47 -34 L62 -16 L40 -22 L32 0 L26 -22 L4 -18 L20 -34 L6 -50 L28 -46 Z").mv(Move::Flash, 34., -35.),
        ],
        Prop::Pencil => vec![
            Node::new("M-36 40 Q-24 30 -14 40 T8 40", "", G2, 7.),
            set(
                Move::Scrib,
                0.,
                -7.,
                vec![fixed("rotate(34 0 -7)", vec![k(GOLD, "M-10 -44 H10 V18 L0 38 L-10 18 Z"), k(RED, "M-10 -52 H10 V-38 H-10 Z"), bare(CREAM, "M-7 19 H7 L0 32 Z")])],
            ),
        ],
        Prop::Window => vec![
            k(CREAM, "M-44 -32 H44 V36 H-44 Z"),
            k(G1, "M-44 -32 H44 V-14 H-44 Z"),
            bare(CREAM, disc(-34., -23., 3.5)),
            bare(CREAM, disc(-23., -23., 3.5)),
            Node::new("M-16 24 L16 -2 M-4 -3 H17 V17", "", MOSS, 8.).mv(Move::Tick, 0., 0.).dash(42.),
        ],
        Prop::Lock => {
            let bow = "M-18 -6 V-20 A18 18 0 0 1 18 -20 V-6";
            vec![
                Node::new(bow, "", INK, 15.).mv(Move::Open, 13.7, -6.),
                Node::new(bow, "", "#b4b5ab", 6.).mv(Move::Open, 13.7, -6.),
                k(GOLD, "M-32 -8 H32 V42 H-32 Z"),
                k("", "M0 12 V24"),
            ]
        }
    }
}

/// `svg` (drawn over [`VIEW`]) as a `px` by `px` picture.
pub fn pixmap(svg: &str, px: u32) -> Option<tiny_skia::Pixmap> {
    let px = px.clamp(1, 2048);
    let tree = usvg::Tree::from_str(svg, &usvg::Options::default()).ok()?;
    let mut pixmap = tiny_skia::Pixmap::new(px, px)?;
    let k = px as f32 / VIEW.2;
    resvg::render(&tree, tiny_skia::Transform::from_scale(k, k), &mut pixmap.as_mut());
    Some(pixmap)
}

/// What [`Rig::boxed`] draws, `k` pixels for each of [`BOX`].
fn pixmap_in(svg: &str, k: f32) -> Option<tiny_skia::Pixmap> {
    let tree = usvg::Tree::from_str(svg, &usvg::Options::default()).ok()?;
    let mut pixmap = tiny_skia::Pixmap::new((BOX.0 * k).ceil() as u32, (BOX.1 * k).ceil() as u32)?;
    let to = BOX.0 * k / tree.size().width();
    resvg::render(&tree, tiny_skia::Transform::from_scale(to, to), &mut pixmap.as_mut());
    Some(pixmap)
}

/// The same as the picture GPUI paints.
pub fn image_in(svg: &str, k: f32) -> Option<gpui::RenderImage> {
    let p = pixmap_in(svg, k.clamp(0.1, 16.))?;
    picture(p.width(), p.height(), p.take())
}

/// `svg` as the picture GPUI paints.
pub fn image(svg: &str, px: u32) -> Option<gpui::RenderImage> {
    let p = pixmap(svg, px)?;
    picture(p.width(), p.height(), p.take())
}

/// From premultiplied RGBA.
fn picture(w: u32, h: u32, rgba: Vec<u8>) -> Option<gpui::RenderImage> {
    let mut buf = image::ImageBuffer::<image::Rgba<u8>, Vec<u8>>::from_raw(w, h, rgba)?;
    for px in buf.chunks_exact_mut(4) {
        gpui::swap_rgba_pa_to_bgra(px);
    }
    Some(gpui::RenderImage::new(smallvec::SmallVec::from_elem(image::Frame::new(buf), 1)))
}

// ---- what shines around him

/// The light behind the pill: four soft spots that wander. `level` is how strong it is (0 to 1), `t` the seconds it has been
/// there. `w` by `h` is its size, drawn at a fifth of it (it is all blur). `below`: the pill is at the top, not at the bottom.
pub fn light(hues: &Hues, w: f32, h: f32, t: f32, level: f32, thinking: bool, below: bool) -> Option<gpui::RenderImage> {
    let (cols, rows, rgba) = light_rgba(hues, w, h, t, level, thinking, below);
    picture(cols, rows, rgba)
}

fn light_rgba(hues: &Hues, w: f32, h: f32, t: f32, level: f32, thinking: bool, below: bool) -> (u32, u32, Vec<u8>) {
    const STEP: f32 = 5.;
    let (cols, rows) = ((w / STEP).ceil() as u32, (h / STEP).ceil() as u32);
    let pace = if thinking { 2.1 } else { 0.7 };
    let r = 165. + 125. * level;
    let spots = [(0, 0.2, 0.), (2, 0.42, 1.7), (3, 0.62, 3.1), (1, 0.84, 4.6)].map(|(hue, p, off): (usize, f32, f32)| {
        let x = w * (p + 0.2 * (t * pace + off).sin());
        let y = h - 10. - 18. * level * (1.9 * t + off).sin();
        (hues.0[hue], x, y)
    });
    let strong = 0.24 + 0.47 * level;
    let mut out = Vec::with_capacity((cols * rows * 4) as usize);
    for row in 0..rows {
        let y = (row as f32 + 0.5) * STEP;
        let y = if below { h - y } else { y };
        for col in 0..cols {
            let x = (col as f32 + 0.5) * STEP;
            let mut c = [0f32; 4];
            for (rgb, sx, sy) in &spots {
                let q = ((x - sx).powi(2) + (y - sy).powi(2)).sqrt() / r;
                if q >= 1. {
                    continue;
                }
                let a = strong * if q < 0.5 { 1. - 0.62 * q / 0.5 } else { 0.38 * (1. - q) / 0.5 };
                for i in 0..3 {
                    c[i] += a * rgb[i] as f32 / 255.;
                }
                c[3] += a;
            }
            // it fades towards the sides, and never ends in a line at the far edge
            let side = (x / w).min(1. - x / w);
            let m = (side / 0.28).clamp(0., 1.) * (y / (h * 0.3)).clamp(0., 1.);
            let a = (c[3] * m).min(1.);
            for v in &c[..3] {
                out.push(((v * m).min(a) * 255.).round() as u8);
            }
            out.push((a * 255.).round() as u8);
        }
    }
    (cols, rows, out)
}

/// The ring around the pill: the four colours turning, `turn` from 0 to 1. Painted under it with round corners, it shows as a line.
pub fn ring(hues: &Hues, w: f32, h: f32, turn: f32, alpha: f32) -> Option<gpui::RenderImage> {
    const COLS: u32 = 96;
    let rows = ((h / w * COLS as f32).ceil() as u32).clamp(12, 200);
    let mut out = Vec::with_capacity((COLS * rows * 4) as usize);
    let order = [0usize, 1, 3, 2];
    for row in 0..rows {
        for col in 0..COLS {
            let x = (col as f32 + 0.5) / COLS as f32 * w - w / 2.;
            let y = (row as f32 + 0.5) / rows as f32 * h - h / 2.;
            let a = (x.atan2(-y) / (2. * PI) - turn).rem_euclid(1.) * 4.;
            let (i, f) = (a as usize % 4, a.fract());
            let (from, to) = (hues.0[order[i]], hues.0[order[(i + 1) % 4]]);
            for c in 0..3 {
                out.push(((from[c] as f32 + (to[c] as f32 - from[c] as f32) * f) * alpha).round() as u8);
            }
            out.push((alpha * 255.).round() as u8);
        }
    }
    picture(COLS, rows, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moss() -> Hues {
        Hues::of(Rgba { r: 169. / 255., g: 192. / 255., b: 106. / 255., a: 1. }.into())
    }

    fn after(pose: Pose, prop: Option<Prop>, secs: f32) -> Rig {
        let mut r = Rig::new(7);
        for _ in 0..60 {
            r.step(1. / 60., 0.);
        }
        r.to(pose, true);
        r.take(prop);
        for _ in 0..(secs * 60.) as usize {
            r.step(1. / 60., 0.5);
        }
        r
    }

    fn touches_the_edge(p: &tiny_skia::Pixmap) -> bool {
        let (w, h) = (p.width(), p.height());
        p.pixels().iter().enumerate().any(|(i, c)| {
            let (x, y) = (i as u32 % w, i as u32 / w);
            c.alpha() > 8 && (x == 0 || y == 0 || x == w - 1 || y == h - 1)
        })
    }

    #[test]
    fn every_gesture_and_everything_he_takes_out_is_drawn_whole() {
        for pose in Pose::ALL {
            for secs in [0.1, 0.4, 2.3] {
                let p = pixmap(&after(pose, None, secs).svg(&moss()), 160).expect("drawn");
                assert!(!touches_the_edge(&p), "{pose:?} at {secs}");
            }
        }
        for prop in Prop::ALL {
            for secs in [0.2, 0.6, 1.4, 3.1] {
                let r = after(Pose::Idle, Some(prop), secs);
                assert_eq!(r.has(), Some(prop));
                let p = pixmap(&r.svg(&moss()), 160).expect("drawn");
                // the light of the torch goes on beyond, and it is almost nothing by then
                assert!(prop == Prop::Torch || !touches_the_edge(&p), "{prop:?} at {secs}");
            }
        }
    }

    /// The sides of his box that something touches: it would be cut there.
    fn cut(p: &tiny_skia::Pixmap) -> String {
        let (w, h) = (p.width(), p.height());
        let any = |f: &dyn Fn(u32, u32) -> bool| p.pixels().iter().enumerate().any(|(i, c)| c.alpha() > 24 && f(i as u32 % w, i as u32 / w));
        let sides: [(&str, bool); 4] = [("left", any(&|x, _| x == 0)), ("top", any(&|_, y| y == 0)), ("right", any(&|x, _| x == w - 1)), ("bottom", any(&|_, y| y == h - 1))];
        sides.iter().filter(|(_, c)| *c).map(|(n, _)| *n).collect::<Vec<_>>().join(" ")
    }

    /// Everything he does, with everything he takes out, one after another as in the pill: nothing is ever cut.
    #[test]
    fn all_of_him_is_always_inside_his_box() {
        let mut wrong = Vec::new();
        let mut see = |r: &mut Rig, what: String, secs: f32, loud: f32| {
            let mut sides = std::collections::BTreeSet::new();
            for i in 0..(secs * 60.) as usize {
                r.step(1. / 60., loud);
                if i % 4 == 0 {
                    let c = cut(&pixmap_in(&r.boxed(&moss()), 1.5).expect("drawn"));
                    if !c.is_empty() {
                        sides.insert(format!("{c} at {:.2}", i as f32 / 60.));
                    }
                }
            }
            if !sides.is_empty() {
                wrong.push(format!("{what}: {sides:?}"));
            }
        };
        let mut r = after(Pose::Idle, None, 1.);
        for pose in Pose::ALL {
            r.to(pose, true);
            see(&mut r, format!("{pose:?}"), 7., 1.);
        }
        for pose in [Pose::Done, Pose::Ask, Pose::Write] {
            for prop in Prop::ALL {
                r.to(pose, true);
                r.take(Some(prop));
                see(&mut r, format!("{pose:?} with {prop:?}"), 4., 1.);
            }
            r.take(None);
            see(&mut r, format!("{pose:?}, putting it away"), 1., 0.);
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    /// To look at: `FOLIO_RIG_SHEET=<file.png> cargo test -p folio-ui rig_sheet -- --ignored`.
    #[test]
    #[ignore = "a picture, for the eyes"]
    fn rig_sheet() {
        let Some(file) = std::env::var_os("FOLIO_RIG_SHEET") else { return };
        let k = 3.;
        let all: Vec<(Pose, Option<Prop>)> = Pose::ALL.iter().map(|p| (*p, None)).chain(Prop::ALL.iter().map(|p| (Pose::Done, Some(*p)))).collect();
        let (w, h) = (BOX.0 * k, BOX.1 * k);
        let gap = 8.;
        let rows = all.len().div_ceil(6) as f32;
        let mut sheet = tiny_skia::Pixmap::new((6. * (w + gap)) as u32, (rows * (h + gap)) as u32).expect("a sheet");
        sheet.fill(tiny_skia::Color::from_rgba8(200, 60, 60, 255));
        let mut card = tiny_skia::Pixmap::new(w as u32, h as u32).expect("a box");
        card.fill(tiny_skia::Color::from_rgba8(30, 30, 29, 255));
        for (i, (pose, prop)) in all.into_iter().enumerate() {
            let (x, y) = ((i % 6) as i32 * (w + gap) as i32, (i / 6) as i32 * (h + gap) as i32);
            let p = pixmap_in(&after(pose, prop, if prop.is_some() { 1.6 } else { 0.5 }).boxed(&moss()), k).expect("drawn");
            for p in [&card, &p] {
                sheet.draw_pixmap(x, y, p.as_ref(), &Default::default(), Default::default(), None);
            }
        }
        sheet.save_png(file).expect("saved");
    }

    #[test]
    fn he_puts_one_thing_away_before_taking_the_next() {
        let mut r = after(Pose::Idle, Some(Prop::Timer), 1.5);
        assert!(r.v[PROP] > 0.9);
        r.take(Some(Prop::Plane));
        r.step(1. / 60., 0.);
        assert_eq!(r.has(), Some(Prop::Timer));
        for _ in 0..90 {
            r.step(1. / 60., 0.);
        }
        assert_eq!(r.has(), Some(Prop::Plane));
        assert!(r.v[PROP] > 0.9);
        r.take(None);
        for _ in 0..90 {
            r.step(1. / 60., 0.);
        }
        assert_eq!(r.has(), None);
    }

    #[test]
    fn a_poke_ends_and_he_goes_back_to_what_he_did() {
        let mut r = after(Pose::Think, None, 0.5);
        r.poke();
        r.to(Pose::Speak, false);
        assert_eq!(r.pose(), Pose::Poke);
        for _ in 0..80 {
            r.step(1. / 60., 0.);
        }
        assert_eq!(r.pose(), Pose::Speak);
    }

    #[test]
    fn without_movement_he_is_there_at_once_and_stays() {
        let mut r = Rig::new(3);
        r.to(Pose::Done, true);
        r.take(Some(Prop::Check));
        r.settle();
        let a = r.svg(&moss());
        r.settle();
        assert_eq!(a, r.svg(&moss()));
        assert_eq!(r.has(), Some(Prop::Check));
    }

    #[test]
    fn the_light_fades_at_the_sides_and_far_from_the_pill() {
        let (w, h, px) = light_rgba(&moss(), 660., 300., 1., 0.8, false, false);
        let a = |x: u32, y: u32| px[((y * w + x) * 4 + 3) as usize];
        assert!(a(w / 2, h - 2) > 90);
        assert!(a(0, h - 2) < 8 && a(w - 1, h - 2) < 8 && a(w / 2, 0) < 8);
        let (_, _, turned) = light_rgba(&moss(), 660., 300., 1., 0.8, false, true);
        assert!(turned[((2 * w + w / 2) * 4 + 3) as usize] > 90);
        assert!(px.chunks(4).all(|c| c[0] <= c[3] && c[1] <= c[3] && c[2] <= c[3]), "premultiplied");
    }

    /// A sheet with all of it for a look (`FOLIO_MASCOT_PNG_DIR=<carpeta>`; nothing otherwise).
    #[test]
    fn a_sheet_when_asked() {
        let Some(dir) = std::env::var_os("FOLIO_MASCOT_PNG_DIR") else { return };
        let side = 200;
        let rigs: Vec<Rig> = Pose::ALL.into_iter().map(|p| after(p, None, 0.45)).chain(Prop::ALL.into_iter().map(|p| after(Pose::Idle, Some(p), 1.7))).collect();
        let mut sheet = tiny_skia::Pixmap::new(side * 6, side * 5).unwrap();
        sheet.fill(tiny_skia::Color::from_rgba8(30, 31, 28, 255));
        for (i, r) in rigs.iter().enumerate() {
            let p = pixmap(&r.svg(&moss()), side).unwrap();
            sheet.draw_pixmap((i as u32 % 6 * side) as i32, (i as u32 / 6 * side) as i32, p.as_ref(), &Default::default(), tiny_skia::Transform::identity(), None);
        }
        sheet.save_png(std::path::Path::new(&dir).join("asistente.png")).unwrap();
    }
}
