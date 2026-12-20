//! Quill's motion, ported from the approved mockup (`crates/ui/mockup/quill/mascota.html`, «Quill's
//! animation engine»): every piece follows a spring towards the pose of the current mode, one-shot gestures
//! play on top, the leaf is a damped pendulum pushed by the body's acceleration, the eyes blink (sometimes
//! twice), glance around and follow the pointer, and the accessories (magnifier, quill pen, headphones) pop in
//! and out with a little overshoot. Same numbers as the mockup: the owner validated how it moves.
//!
//! Pure and deterministic (time and randomness come in from outside), so it is tested without a window.
//! With «Reducir movimiento» every spring snaps to the pose of the mode and only the blink is left.

use std::f32::consts::PI;

const TAU: f32 = PI * 2.;

/// What Quill is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Idle,
    /// Searching the notebook: the magnifier.
    Thinking,
    /// The answer is coming out: the quill pen and its line of ink.
    Writing,
    /// Dictation: headphones, and lines that follow the voice.
    Listening,
    /// A while without use: eyes closed and «zZ».
    Sleeping,
    /// A password is being written: eyes shut and the head turned away.
    Shy,
}

/// A one-shot gesture on top of the mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gesture {
    /// Hovered: a hop and a little wave of lines.
    Hello,
    /// A change done, a memory learnt.
    Happy,
    /// An error.
    Oops,
}

impl Gesture {
    /// How long it lasts (s).
    pub fn duration(self) -> f32 {
        match self {
            Gesture::Hello => 1.1,
            Gesture::Happy => 1.75,
            Gesture::Oops => 1.4,
        }
    }
}

/// A critically (or less) damped spring, stepped with semi-implicit Euler like the mockup.
#[derive(Clone, Copy, Debug)]
pub struct Spring {
    pub x: f32,
    pub v: f32,
    k: f32,
    c: f32,
}

impl Spring {
    pub fn new(x: f32, k: f32, z: f32) -> Self {
        let mut s = Self { x, v: 0., k: 0., c: 0. };
        s.tune(k, z);
        s
    }
    pub fn tune(&mut self, k: f32, z: f32) {
        self.k = k;
        self.c = 2. * k.sqrt() * z;
    }
    pub fn step(&mut self, target: f32, dt: f32) -> f32 {
        let a = -self.k * (self.x - target) - self.c * self.v;
        self.v += a * dt;
        self.x += self.v * dt;
        self.x
    }
    pub fn snap(&mut self, target: f32) -> f32 {
        self.x = target;
        self.v = 0.;
        target
    }
}

fn clamp(v: f32, a: f32, b: f32) -> f32 {
    v.max(a).min(b)
}

fn ease(x: f32) -> f32 {
    if x < 0.5 { 4. * x * x * x } else { 1. - (-2. * x + 2.).powi(3) / 2. }
}

/// Keyframes `(time, value)` eased in and out between them.
fn kf(t: f32, k: &[(f32, f32)]) -> f32 {
    if t <= k[0].0 {
        return k[0].1;
    }
    for w in k.windows(2) {
        let ((a, va), (b, vb)) = (w[0], w[1]);
        if t <= b {
            return va + (vb - va) * ease((t - a) / (b - a));
        }
    }
    k[k.len() - 1].1
}

fn bell(p: f32, w: f32) -> f32 {
    if p < 0. || p > w { 0. } else { (PI * p / w).sin().powi(2) }
}

fn blink_curve(t: f32) -> f32 {
    if !(0. ..=0.17).contains(&t) {
        1.
    } else if t < 0.06 {
        1. - 0.92 * t / 0.06
    } else if t < 0.085 {
        0.08
    } else {
        0.08 + 0.92 * (t - 0.085) / 0.085
    }
}

/// Directions of the three little lines (outwards from the head).
fn dirs() -> [(f32, f32); 3] {
    [(47., 31.), (31., 45.5), (22.5, 65.5)].map(|(x, y): (f32, f32)| {
        let (dx, dy) = (x - 100., y - 112.);
        let d = (dx * dx + dy * dy).sqrt();
        (dx / d, dy / d)
    })
}

/// The pose a mode (and gesture) asks for at one instant.
#[derive(Clone, Debug)]
struct Pose {
    y: f32,
    sx: f32,
    sy: f32,
    tilt: f32,
    shake: f32,
    gx: f32,
    gy: f32,
    brow_y: f32,
    brow_r: f32,
    hap: f32,
    clo: f32,
    leaf0: f32,
    wind: f32,
    lines: [f32; 3],
    off: [f32; 3],
    zz: f32,
    look: bool,
    soft: bool,
    blink: Option<(f32, f32)>,
    pen: f32,
    lupa: f32,
    phones: f32,
    pen_p: Option<[f32; 4]>,
    lupa_p: Option<[f32; 3]>,
}

impl Default for Pose {
    fn default() -> Self {
        Self {
            y: 0.,
            sx: 1.,
            sy: 1.,
            tilt: 0.,
            shake: 0.,
            gx: 0.,
            gy: 0.,
            brow_y: 0.,
            brow_r: 0.,
            hap: 0.,
            clo: 0.,
            leaf0: -2.,
            wind: 1.,
            lines: [0.; 3],
            off: [0.; 3],
            zz: 0.,
            look: true,
            soft: false,
            blink: Some((2.4, 6.)),
            pen: 0.,
            lupa: 0.,
            phones: 0.,
            pen_p: None,
            lupa_p: None,
        }
    }
}

/// Everything the drawing needs for one frame (in the mockup's 200×200 units and degrees).
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    /// Body: vertical offset, rotation (around the feet), scale.
    pub y: f32,
    pub rot: f32,
    pub sx: f32,
    pub sy: f32,
    /// Leaf angle (around its stem).
    pub leaf: f32,
    pub brow_y: f32,
    pub brow_r: f32,
    /// Gaze offset of the eyes.
    pub gx: f32,
    pub gy: f32,
    /// Eye openness (1 open, 0.08 shut).
    pub blink: f32,
    /// Opacity of the open eyes, the happy arcs and the closed (sleeping) ones.
    pub eyes: f32,
    pub happy: f32,
    pub closed: f32,
    /// The three little lines: opacity and offset along their direction.
    pub lines: [(f32, f32, f32); 3],
    /// «z», «z»: opacity and offset.
    pub zz: [(f32, f32, f32); 2],
    /// Accessories: how far popped in (springy, may overshoot), anchor and pose.
    pub phones: f32,
    pub pen: f32,
    /// x, y, rotation, ink drawn (0..1).
    pub pen_p: [f32; 4],
    /// The line of ink is shown (writing).
    pub ink: bool,
    pub lupa: f32,
    /// x, y, rotation.
    pub lupa_p: [f32; 3],
}

/// Quill's state of motion. `now` is seconds on any monotonic clock.
pub struct Engine {
    pub reduce: bool,
    mode: Mode,
    t0: f64,
    shot: Option<(Gesture, f64)>,
    y: Spring,
    sx: Spring,
    sy: Spring,
    tilt: Spring,
    gx: Spring,
    gy: Spring,
    brow_y: Spring,
    brow_r: Spring,
    hap: Spring,
    clo: Spring,
    pen: Spring,
    lupa: Spring,
    phones: Spring,
    leaf: f32,
    leaf_v: f32,
    /// The rest angle the leaf is pulled to (tests).
    pub leaf_rest: f32,
    pyv: f32,
    ptv: f32,
    seed: f32,
    blink_at: f64,
    blink_start: f64,
    dbl: bool,
    sacc_at: f64,
    sacc: (f32, f32),
    lv: f32,
    /// The dictation level (0..1) the listening pose follows.
    level: f32,
    pen_p: Option<[f32; 4]>,
    lupa_p: Option<[f32; 3]>,
    rng: u64,
}

impl Engine {
    pub fn new(now: f64, seed: u64) -> Self {
        let mut e = Self {
            reduce: false,
            mode: Mode::Idle,
            t0: now,
            shot: None,
            y: Spring::new(0., 320., 0.9),
            sx: Spring::new(1., 320., 0.9),
            sy: Spring::new(1., 320., 0.9),
            tilt: Spring::new(0., 90., 0.8),
            gx: Spring::new(0., 260., 1.),
            gy: Spring::new(0., 260., 1.),
            brow_y: Spring::new(0., 120., 0.9),
            brow_r: Spring::new(0., 120., 0.9),
            hap: Spring::new(0., 160., 1.),
            clo: Spring::new(0., 30., 1.),
            pen: Spring::new(0., 220., 0.55),
            lupa: Spring::new(0., 220., 0.55),
            phones: Spring::new(0., 220., 0.55),
            leaf: -2.,
            leaf_v: 0.,
            leaf_rest: -2.,
            pyv: 0.,
            ptv: 0.,
            seed: 0.,
            blink_at: 0.,
            blink_start: -9.,
            dbl: false,
            sacc_at: now + 1.,
            sacc: (0., 0.),
            lv: 0.,
            level: 0.,
            pen_p: None,
            lupa_p: None,
            rng: seed | 1,
        };
        e.seed = e.rand() * 10.;
        e.blink_at = now + 0.8 + e.rand() as f64 * 3.;
        e
    }

    /// 0..1, xorshift (no crate: a mascot does not need a good one).
    fn rand(&mut self) -> f32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng = x;
        (x >> 40) as f32 / (1u64 << 24) as f32
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// Change the mode (a gesture in progress stops, as in the mockup).
    pub fn set_mode(&mut self, mode: Mode, now: f64) {
        if mode != self.mode {
            self.mode = mode;
            self.t0 = now;
            self.shot = None;
        }
    }

    pub fn play(&mut self, g: Gesture, now: f64) {
        self.shot = Some((g, now));
    }

    #[cfg(test)]
    pub fn gesture(&self) -> Option<Gesture> {
        self.shot.map(|s| s.0)
    }

    pub fn set_level(&mut self, level: f32) {
        self.level = level.clamp(0., 1.);
    }

    /// When the picture will next change with «Reducir movimiento» (a blink), if not right now.
    /// `None`: it is changing now (a blink is under way, a gesture plays or springs still move).
    pub fn still_until(&self, now: f64) -> Option<f64> {
        if !self.reduce {
            return None;
        }
        let since = now - self.blink_start;
        if since < 0.45 || self.shot.is_some() {
            return None;
        }
        Some(if self.pose_blinks() { self.blink_at } else { now + 3600. })
    }

    fn pose_blinks(&self) -> bool {
        !matches!(self.mode, Mode::Sleeping | Mode::Shy)
    }

    fn pose(&mut self, now: f64) -> Pose {
        let mut p = Pose::default();
        let t = (now - self.t0) as f32;
        // `T` of the mockup: only its phase matters; f64 keeps it precise after hours
        let tt = |per: f64| (now % per) as f32;
        let r = self.reduce;
        let breath = |p: &mut Pose, per: f32, amp: f32| {
            if r {
                return;
            }
            let b = (TAU * tt(per as f64) / per).sin();
            p.sy = 1. + amp * b;
            p.sx = 1. - amp * 0.6 * b;
        };
        match self.mode {
            Mode::Idle => breath(&mut p, 4.2, 0.013),
            Mode::Thinking => {
                // searching the notebook with the magnifier: it sweeps slowly, the eyes follow it
                breath(&mut p, 5., 0.01);
                p.look = false;
                p.soft = true;
                p.lupa = 1.;
                p.brow_y = -2.5;
                p.brow_r = -5.;
                p.leaf0 = -4.;
                p.wind = 0.7;
                p.blink = Some((3.5, 7.));
                let a = if r { 0. } else { TAU * (t % 3.6) / 3.6 };
                let (lx, ly) = (172. + 12. * a.sin(), 150. + 6. * (2. * a).sin());
                p.lupa_p = Some([lx, ly, if r { 0. } else { 6. * (a + 0.6).sin() }]);
                p.gx = clamp((lx - 100.) * 0.05, -1., 3.4);
                p.gy = clamp((ly - 115.) * 0.12, -2., 3.);
                p.tilt = if r { 2. } else { 2. + 1.2 * a.sin() };
            }
            Mode::Writing => {
                // writes with its quill on a line of ink, looks at it, a slight nod per stroke
                breath(&mut p, 4.2, 0.008);
                p.look = false;
                p.pen = 1.;
                p.leaf0 = -1.;
                p.blink = Some((3., 6.));
                let cyc = 2.3;
                let c = if r { 0.6 } else { (t % cyc) / cyc };
                let prog = clamp(c / 0.78, 0., 1.);
                let back = if c > 0.78 { ease((c - 0.78) / 0.22) } else { 0. };
                let px = 140. + 40. * prog - 40. * back;
                let py = 194. - 3. * (prog * 4. * PI).sin() - if back > 0. { 6. * (PI * back).sin() } else { 0. };
                let rot = if r {
                    0.
                } else if back > 0. {
                    -8. * (PI * back).sin()
                } else {
                    3. * (tt(TAU as f64 / 15.) * 15.).sin()
                };
                p.pen_p = Some([px, py, rot, if c > 0.78 { 1. - back } else { prog }]);
                p.gx = clamp(1.2 + prog * 2.2 - back * 2.2, -1., 3.6);
                p.gy = 3.4;
                p.tilt = 3.;
                if !r {
                    p.y = 0.8 * (1. - (TAU * prog * 4.).cos()) / 2.;
                }
            }
            Mode::Listening => {
                // headphones on; the lines and the body follow the voice
                let raw = self.level;
                self.lv += if raw > self.lv { 0.35 } else { 0.06 } * (raw - self.lv);
                let lv = if r { 0.5 } else { self.lv };
                p.phones = 1.;
                p.brow_y = -2.;
                p.gy = -0.5;
                p.leaf0 = -3.;
                if !r {
                    p.sy = 1. + lv * 0.035;
                    p.sx = 1. - lv * 0.02;
                }
                for i in 0..3 {
                    p.lines[i] = if r { 0.6 } else { clamp(lv * 1.5 - i as f32 * 0.25, 0., 1.) * 0.95 };
                    p.off[i] = if r { 0. } else { lv * 3. };
                }
            }
            Mode::Sleeping => {
                breath(&mut p, 6., 0.024);
                p.clo = 1.;
                p.tilt = 3.5;
                p.leaf0 = 17.;
                p.wind = 0.35;
                p.look = false;
                p.blink = None;
                p.zz = 1.;
            }
            Mode::Shy => {
                breath(&mut p, 4.2, 0.013);
                p.clo = 1.;
                p.look = false;
                p.gx = -3.;
                p.tilt = -7.;
                p.leaf0 = 8.;
                p.blink = None;
            }
        }
        // one-shot gestures on top of the current mode
        if let Some((g, t0)) = self.shot {
            let s = (now - t0) as f32;
            if s > g.duration() {
                self.shot = None;
            } else {
                match g {
                    Gesture::Hello => {
                        p.look = false;
                        p.gx = 0.;
                        p.gy = -1.;
                        p.brow_y = -3.;
                        if !r {
                            p.y = kf(s, &[(0., 0.), (0.1, 1.5), (0.34, -11.), (0.56, 0.)]);
                            p.sy *= kf(s, &[(0., 1.), (0.1, 0.9), (0.3, 1.07), (0.56, 0.92), (0.72, 1.02), (0.9, 1.)]);
                            p.sx *= kf(s, &[(0., 1.), (0.1, 1.08), (0.3, 0.95), (0.56, 1.07), (0.72, 0.99), (0.9, 1.)]);
                            for i in 0..3 {
                                let j = (2 - i) as f32;
                                let ph = s - 0.3 - j * 0.06;
                                p.lines[i] = bell(ph, 0.55);
                                p.off[i] = -4. + 11. * clamp(ph / 0.55, 0., 1.);
                            }
                        }
                    }
                    Gesture::Happy => {
                        p.hap = if s < 1.45 { 1. } else { 0. };
                        p.brow_y = -3.;
                        p.look = false;
                        if !r {
                            p.y = kf(s, &[(0., 0.), (0.08, 1.2), (0.26, -9.), (0.44, 0.), (0.52, 1.), (0.7, -5.), (0.88, 0.)]);
                            p.sy *= kf(s, &[(0., 1.), (0.08, 0.92), (0.24, 1.06), (0.44, 0.93), (0.52, 1.), (0.68, 1.04), (0.88, 0.96), (1.05, 1.)]);
                            p.sx *= 2. - p.sy;
                            for i in 0..3 {
                                let j = (2 - i) as f32;
                                let ph = s - 0.22 - j * 0.06;
                                p.lines[i] = bell(ph, 0.6);
                                p.off[i] = -4. + 11. * clamp(ph / 0.6, 0., 1.);
                            }
                        }
                    }
                    Gesture::Oops => {
                        p.look = false;
                        p.gx = 0.;
                        p.gy = 2.6;
                        p.brow_r = 9.;
                        p.brow_y = 1.5;
                        p.leaf0 = if s < 1. { 14. } else { -2. };
                        if !r {
                            p.y = kf(s, &[(0., 0.), (0.07, 2.5), (0.3, 0.)]);
                            p.sy *= kf(s, &[(0., 1.), (0.07, 0.94), (0.3, 1.)]);
                            p.sx *= kf(s, &[(0., 1.), (0.07, 1.05), (0.3, 1.)]);
                            p.shake = kf(s, &[(0., 0.), (0.08, -6.), (0.24, 4.5), (0.42, -2.5), (0.6, 1.), (0.8, 0.)]);
                        }
                    }
                }
            }
        }
        p
    }

    /// Advance to `now` (`dt`: seconds since the last step) and give the frame. `pointer`: where the pointer
    /// is relative to Quill's eyes (px), when it moved in the last 2.5 s.
    pub fn step(&mut self, now: f64, dt: f32, pointer: Option<(f32, f32)>) -> Frame {
        let dt = clamp(dt, 0.001, 0.033);
        let mut p = self.pose(now);
        let r = self.reduce;
        // gaze: the pointer if it moved recently, otherwise little glances around
        if p.look {
            if let Some((dx, dy)) = pointer {
                let d = (dx * dx + dy * dy).sqrt().max(1e-3);
                let k = (d / 260.).min(1.);
                p.gx += dx / d * k * 3.6;
                p.gy += dy / d * k * 3.2;
            } else if !r {
                if now >= self.sacc_at {
                    let center = self.rand() < 0.35;
                    let a = self.rand() * TAU;
                    let rr = 1.4 + self.rand() * 1.8;
                    self.sacc = if center { (0., 0.) } else { (a.cos() * rr, a.sin() * rr * 0.7) };
                    self.sacc_at = now + 1.4 + self.rand() as f64 * 2.4;
                }
                p.gx += self.sacc.0;
                p.gy += self.sacc.1;
            }
        }
        let k = if p.soft { 60. } else { 260. };
        self.gx.tune(k, 1.);
        self.gy.tune(k, 1.);
        // It dozes off slowly; from a password it looks away at once.
        self.clo.tune(if self.mode == Mode::Shy { 160. } else { 30. }, 1.);
        let st = |s: &mut Spring, v: f32| if r { s.snap(v) } else { s.step(v, dt) };
        let y = st(&mut self.y, p.y);
        let sx = st(&mut self.sx, p.sx);
        let sy = st(&mut self.sy, p.sy);
        let tilt = st(&mut self.tilt, p.tilt);
        let gx = st(&mut self.gx, p.gx);
        let gy = st(&mut self.gy, p.gy);
        let b_y = st(&mut self.brow_y, p.brow_y);
        let b_r = st(&mut self.brow_r, p.brow_r);
        let hap = st(&mut self.hap, p.hap);
        let clo = st(&mut self.clo, p.clo);
        let pen = st(&mut self.pen, p.pen);
        let lupa = st(&mut self.lupa, p.lupa);
        let phones = st(&mut self.phones, p.phones);
        // leaf: pendulum pushed by the body's acceleration (it lags, then wobbles back)
        let ay = (self.y.v - self.pyv) / dt;
        let ta = (self.tilt.v - self.ptv) / dt;
        self.pyv = self.y.v;
        self.ptv = self.tilt.v;
        let wind_t = |per: f64, ph: f32| ((now % per) as f32 * TAU / per as f32 + ph).sin();
        let rest = p.leaf0 + if r { 0. } else { p.wind * (2.2 * wind_t(TAU as f64 / 1.25, self.seed) + 1.1 * wind_t(TAU as f64 / 2.7, 1.3 * self.seed)) };
        self.leaf_rest = rest;
        if r {
            self.leaf = rest;
            self.leaf_v = 0.;
        } else {
            let f = clamp(-ay * 0.5 - ta * 0.6, -2500., 2500.);
            let h = dt / 4.;
            for _ in 0..4 {
                let a = -70. * (self.leaf - rest) - 5. * self.leaf_v + f;
                self.leaf_v += a * h;
                self.leaf += self.leaf_v * h;
            }
            self.leaf = clamp(self.leaf, -28., 32.);
        }
        // blink, sometimes twice
        if let Some((lo, hi)) = p.blink {
            if now >= self.blink_at {
                self.blink_start = now;
                self.dbl = self.rand() < 0.22;
                self.blink_at = now + (lo + self.rand() * (hi - lo)) as f64;
            }
        }
        let since = (now - self.blink_start) as f32;
        let b = blink_curve(since).min(if self.dbl { blink_curve(since - 0.24) } else { 1. });
        // pieces
        let eo = 1. - hap.max(clo);
        let d = dirs();
        let lines = [0, 1, 2].map(|i| (p.lines[i], d[i].0 * p.off[i], d[i].1 * p.off[i]));
        let zz = [0usize, 1].map(|k| {
            if r {
                (p.zz * 0.8, if k == 1 { 12. } else { 0. }, if k == 1 { -18. } else { 0. })
            } else {
                let ph = ((now + k as f64 * 1.6) % 3.2) as f32 / 3.2;
                let op = if ph < 0.2 { ph / 0.2 } else { 1. - (ph - 0.2) / 0.8 };
                (p.zz * op, 16. * ph, -26. * ph)
            }
        });
        if let Some(pp) = p.pen_p {
            self.pen_p = Some(pp);
        }
        if let Some(lp) = p.lupa_p {
            self.lupa_p = Some(lp);
        }
        Frame {
            y,
            rot: tilt + p.shake,
            sx,
            sy,
            leaf: self.leaf,
            brow_y: b_y,
            brow_r: b_r,
            gx,
            gy,
            blink: b,
            eyes: clamp(eo, 0., 1.),
            happy: clamp(hap, 0., 1.),
            // (happy while shut: one line for each eye, not two)
            closed: clamp(clo * (1. - hap), 0., 1.),
            lines,
            zz,
            phones,
            pen,
            pen_p: self.pen_p.unwrap_or([150., 194., 0., 0.]),
            ink: p.pen > 0.,
            lupa,
            lupa_p: self.lupa_p.unwrap_or([158., 132., 0.]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Run `secs` at 60 frames a second from `from`; the last frame.
    fn run(e: &mut Engine, from: f64, secs: f64) -> (f64, Frame) {
        let mut t = from;
        let mut f = e.step(t, 1. / 60., None);
        while t < from + secs {
            t += 1. / 60.;
            f = e.step(t, 1. / 60., None);
        }
        (t, f)
    }

    #[test]
    fn gestures_end() {
        for g in [Gesture::Hello, Gesture::Happy, Gesture::Oops] {
            let mut e = Engine::new(0., 7);
            e.play(g, 1.);
            let (_, _) = run(&mut e, 1., 0.3);
            assert_eq!(e.gesture(), Some(g), "{g:?} still playing");
            let (_, f) = run(&mut e, 1.3, g.duration() as f64);
            assert_eq!(e.gesture(), None, "{g:?} ended");
            assert!(f.happy < 0.05, "the happy eyes went away");
            // back to the idle pose: on the ground
            let (_, f) = run(&mut e, 4., 2.);
            assert!(f.y.abs() < 0.3, "{g:?}: y {}", f.y);
        }
    }

    #[test]
    fn reduced_motion_keeps_a_fixed_pose_but_blinks() {
        for mode in [Mode::Idle, Mode::Thinking, Mode::Writing, Mode::Listening, Mode::Sleeping, Mode::Shy] {
            let mut e = Engine::new(0., 3);
            e.reduce = true;
            e.set_mode(mode, 0.);
            e.set_level(0.8);
            // far from any blink: two instants give the same picture
            e.blink_at = 1e9;
            let a = e.step(10., 1. / 60., None);
            let b = e.step(13.7, 1. / 60., None);
            assert_eq!(a, b, "{mode:?} moves with reduced motion");
            // a gesture does not move it either
            e.play(Gesture::Happy, 14.);
            let c = e.step(14.3, 1. / 60., None);
            assert_eq!(c.y, 0., "no hop");
        }
        // and it still blinks
        let mut e = Engine::new(0., 3);
        e.reduce = true;
        e.blink_at = 5.;
        let open = e.step(4.9, 1. / 60., None);
        e.step(5.0, 1. / 60., None);
        let shut = e.step(5.07, 1. / 60., None);
        assert_eq!(open.blink, 1.);
        assert!(shut.blink < 0.2);
        assert!(e.still_until(5.07).is_none(), "frames while blinking");
        assert!(e.still_until(6.).is_some(), "nothing to draw between blinks");
    }

    #[test]
    fn the_leaf_settles_back_to_rest() {
        let mut e = Engine::new(0., 11);
        e.set_mode(Mode::Sleeping, 0.); // little wind: the rest barely moves
        let (mut t, _) = run(&mut e, 0., 3.);
        e.play(Gesture::Happy, t);
        // the hops push the leaf away from its rest
        let mut most = 0f32;
        for _ in 0..60 {
            t += 1. / 60.;
            let f = e.step(t, 1. / 60., None);
            most = most.max((f.leaf - e.leaf_rest).abs());
        }
        assert!(most > 2., "the hop moved the leaf ({most})");
        let (_, f) = run(&mut e, t, 4.);
        assert!((f.leaf - e.leaf_rest).abs() < 1.5, "leaf {} rest {}", f.leaf, e.leaf_rest);
    }

    #[test]
    fn accessories_only_in_their_mode() {
        let cases = [
            (Mode::Idle, [false, false, false]),
            (Mode::Thinking, [false, false, true]),
            (Mode::Writing, [false, true, false]),
            (Mode::Listening, [true, false, false]),
            (Mode::Sleeping, [false, false, false]),
        ];
        for (mode, want) in cases {
            let mut e = Engine::new(0., 5);
            // from another mode, so the old accessory has to leave
            e.set_mode(Mode::Writing, 0.);
            run(&mut e, 0., 1.);
            e.set_mode(mode, 1.);
            let (_, f) = run(&mut e, 1., 1.5);
            let got = [f.phones > 0.5, f.pen > 0.5, f.lupa > 0.5];
            assert_eq!(got, want, "{mode:?}: phones {} pen {} lupa {}", f.phones, f.pen, f.lupa);
            for v in [f.phones, f.pen, f.lupa] {
                assert!(v < 0.05 || v > 0.95, "{mode:?}: settled ({v})");
            }
            assert_eq!(f.ink, mode == Mode::Writing);
            assert_eq!(f.zz[0].0 > 0. || f.zz[1].0 > 0., mode == Mode::Sleeping);
        }
    }

    #[test]
    fn the_eyes_follow_the_pointer() {
        let mut e = Engine::new(0., 9);
        let mut f = e.step(0., 1. / 60., None);
        for i in 0..60 {
            f = e.step(i as f64 / 60., 1. / 60., Some((400., 0.)));
        }
        assert!(f.gx > 3., "looks right: {}", f.gx);
        for i in 60..120 {
            f = e.step(i as f64 / 60., 1. / 60., Some((0., -400.)));
        }
        assert!(f.gy < -2.5, "looks up: {}", f.gy);
    }

    #[test]
    fn shy_shuts_the_eyes_and_looks_away() {
        let mut e = Engine::new(0., 6);
        e.set_mode(Mode::Shy, 0.);
        let (t, f) = run(&mut e, 0., 2.);
        assert!(f.closed > 0.95 && f.eyes < 0.05 && f.rot < -6., "{f:?}");
        assert_eq!(f.zz[0].0 + f.zz[1].0, 0., "awake");
        e.set_mode(Mode::Idle, t);
        let (_, f) = run(&mut e, t, 2.);
        assert!(f.closed < 0.05 && f.eyes > 0.95, "opens them again");
    }

    #[test]
    fn listening_follows_the_level() {
        let mut e = Engine::new(0., 2);
        e.set_mode(Mode::Listening, 0.);
        e.set_level(0.);
        let (t, quiet) = run(&mut e, 0., 1.);
        e.set_level(0.9);
        let (_, loud) = run(&mut e, t, 0.5);
        assert!(quiet.lines[0].0 < 0.05);
        assert!(loud.lines[0].0 > 0.8 && loud.lines[2].0 > 0.5);
    }
}
