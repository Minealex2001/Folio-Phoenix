//! The landscape of Home: a sky, four layers of land or water and the sun (or the moon) where the hour
//! puts it. One canvas draws everything, so the rounded corners are cut once and the layers can rise
//! behind them. The same drawing, cropped by a seed, is the small cover of a note that has none.
//!
//! - **Scene** ([`Scene`]): hills, mountains, sea or dunes, each four pure functions of `x` (and time).
//! - **Colour** ([`Tint`]): the accent, the hour or a named pair of hues. Everything is mixed from the
//!   tokens ([`LandscapeColors`]), so it follows the theme; the contrast of the text over it is tested
//!   for every combination and hour.
//! - **Motion** ([`Ambient`]): plain numbers. Nothing here has a clock: the owner decides when to redraw.
//!
//! [`Picture`] is the same frame with a picture of the user's, under a veil that keeps the text readable.

use std::f32::consts::{PI, TAU};
use std::sync::Arc;

use gpui::{
    Animation, AnimationExt, AnyElement, App, Background, Bounds, BoxShadow, ContentMask, Corners, ElementId, Hsla, IntoElement, PathBuilder, Pixels,
    Point, RenderImage, RenderOnce, Rgba, Window, canvas, div, fill, linear_color_stop, linear_gradient, point, prelude::*, px, size,
};

use crate::motion::stagger_progress;
use crate::{Appearance, Tokens, mix, tokens};

/// Width and height of the drawing, in its own units (the mockup's `viewBox`).
const VIEW: (f32, f32) = (1000., 220.);
/// How far below its place a layer starts, and the sun, in drawing units.
const LAND_RISE: f32 = 70.;
const SUN_RISE: f32 = 80.;
/// Samples of a ridge are this far apart (px).
const STEP: f32 = 3.;
/// Land kept outside both edges, so that a layer can move sideways without showing its end.
const MARGIN: f32 = 60.;
/// How far each layer wanders, how long it takes (s) and how much it follows the pointer, farthest first.
const DRIFT: [(f32, f32, f32); 4] = [(14., 95., 5.), (22., 75., 9.), (30., 60., 14.), (36., 48., 20.)];

// ------------------------------------------------------------------------------------------ the choices

/// What the landscape shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scene {
    /// Rolling hills.
    #[default]
    Hills,
    /// Peaks with snow.
    Mountains,
    /// A coast and waves.
    Sea,
    /// Sand with sharp crests.
    Dunes,
}

impl Scene {
    /// Every scene, in the order they are offered.
    pub const ALL: [Scene; 4] = [Scene::Hills, Scene::Mountains, Scene::Sea, Scene::Dunes];
    /// Name shown to the user.
    pub fn label(self) -> &'static str {
        match self {
            Scene::Hills => folio_i18n::tr_static!("ui-scene-hills"),
            Scene::Mountains => folio_i18n::tr_static!("ui-scene-mountains"),
            Scene::Sea => folio_i18n::tr_static!("ui-scene-sea"),
            Scene::Dunes => folio_i18n::tr_static!("ui-scene-dunes"),
        }
    }
    /// Name in the settings file.
    pub fn key(self) -> &'static str {
        match self {
            Scene::Hills => "hills",
            Scene::Mountains => "mountains",
            Scene::Sea => "sea",
            Scene::Dunes => "dunes",
        }
    }
    /// The scene of a stored name.
    pub fn from_key(k: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.key() == k)
    }
}

/// Where the colours of the landscape come from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tint {
    /// The user's accent.
    #[default]
    Accent,
    /// Blue and green by day, violet and red at dusk.
    Hour,
    /// Greens.
    Forest,
    /// Blue over green.
    Coast,
    /// Red over amber.
    Ember,
    /// Violet over blue.
    Lavender,
}

impl Tint {
    /// Every tint, in the order they are offered.
    pub const ALL: [Tint; 6] = [Tint::Accent, Tint::Hour, Tint::Forest, Tint::Coast, Tint::Ember, Tint::Lavender];
    /// Name shown to the user.
    pub fn label(self) -> &'static str {
        match self {
            Tint::Accent => folio_i18n::tr_static!("ui-tint-accent"),
            Tint::Hour => folio_i18n::tr_static!("ui-tint-hour"),
            Tint::Forest => folio_i18n::tr_static!("ui-tint-forest"),
            Tint::Coast => folio_i18n::tr_static!("ui-tint-coast"),
            Tint::Ember => folio_i18n::tr_static!("ui-tint-ember"),
            Tint::Lavender => folio_i18n::tr_static!("ui-tint-lavender"),
        }
    }
    /// Name in the settings file.
    pub fn key(self) -> &'static str {
        match self {
            Tint::Accent => "accent",
            Tint::Hour => "hour",
            Tint::Forest => "forest",
            Tint::Coast => "coast",
            Tint::Ember => "ember",
            Tint::Lavender => "lavender",
        }
    }
    /// The tint of a stored name.
    pub fn from_key(k: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.key() == k)
    }
}

/// A landscape: what, in which colours, at what local hour (0..24, with its fraction).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Look {
    /// What it shows.
    pub scene: Scene,
    /// Its colours.
    pub tint: Tint,
    /// The hour that places the sun and lights the sky.
    pub hour: f32,
}

/// The state of the ambient motion. The default is the still picture.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ambient {
    /// Seconds of motion so far.
    pub time: f32,
    /// Where the pointer is over the landscape, from the centre: -1..=1 both ways.
    pub pointer: (f32, f32),
}

// ------------------------------------------------------------------------------------------- the shapes

/// A cubic segment: from a point through two controls to the end.
type Cubic = [(f32, f32); 4];

/// The hills (the paths of the mockup).
const HILLS: [&[Cubic]; 4] = [
    &[
        [(0., 150.), (120., 96.), (230., 140.), (360., 112.)],
        [(360., 112.), (490., 84.), (620., 60.), (760., 104.)],
        [(760., 104.), (900., 148.), (930., 120.), (1000., 92.)],
    ],
    &[
        [(0., 176.), (150., 130.), (290., 182.), (440., 148.)],
        [(440., 148.), (590., 114.), (720., 110.), (1000., 152.)],
    ],
    &[
        [(0., 190.), (180., 168.), (320., 204.), (520., 178.)],
        [(520., 178.), (720., 152.), (800., 156.), (1000., 186.)],
    ],
    &[
        [(0., 208.), (200., 190.), (420., 220.), (620., 202.)],
        [(620., 202.), (820., 184.), (880., 192.), (1000., 208.)],
    ],
];

/// The mountains: corners. The high peaks stay on the right, away from the text.
const PEAKS: [&[(f32, f32)]; 3] = [
    &[
        (0., 150.), (70., 128.), (130., 146.), (220., 114.), (290., 138.), (380., 108.), (450., 126.), (560., 89.), (620., 96.), (700., 46.),
        (790., 102.), (850., 76.), (930., 118.), (1000., 98.),
    ],
    &[
        (0., 170.), (110., 142.), (200., 166.), (330., 138.), (450., 168.), (590., 118.), (690., 150.), (800., 112.), (900., 150.), (1000., 130.),
    ],
    &[(0., 192.), (160., 166.), (300., 190.), (470., 164.), (640., 186.), (820., 158.), (1000., 184.)],
];

/// The dunes: troughs and crests in turn (`true`: a crest).
const SAND: [&[(f32, f32, bool)]; 3] = [
    &[(0., 142., false), (210., 114., true), (430., 140., false), (710., 80., true), (1000., 134., false)],
    &[(0., 152., true), (230., 178., false), (490., 132., true), (710., 168., false), (900., 126., true), (1000., 146., false)],
    &[(0., 190., false), (260., 158., true), (560., 196., false), (810., 164., true), (1000., 190., false)],
];

fn hill(layer: usize, x: f32) -> f32 {
    let segs = HILLS[layer];
    let s = segs.iter().find(|s| x <= s[3].0).unwrap_or(&segs[segs.len() - 1]);
    let at = |t: f32, pick: fn(&(f32, f32)) -> f32| {
        let u = 1. - t;
        u * u * u * pick(&s[0]) + 3. * u * u * t * pick(&s[1]) + 3. * u * t * t * pick(&s[2]) + t * t * t * pick(&s[3])
    };
    // x grows with t in every segment, so a bisection finds the t of this x.
    let (mut lo, mut hi) = (0f32, 1f32);
    for _ in 0..16 {
        let mid = (lo + hi) / 2.;
        if at(mid, |p| p.0) < x { lo = mid } else { hi = mid }
    }
    at((lo + hi) / 2., |p| p.1)
}

/// Height (drawing units, downwards) of `layer` at `x`. `time` only moves water.
fn ridge(scene: Scene, layer: usize, x: f32, time: f32) -> f32 {
    let x = if scene == Scene::Sea { x } else { x.clamp(0., VIEW.0) };
    match (scene, layer) {
        (Scene::Hills, _) | (Scene::Mountains | Scene::Dunes, 3) => hill(layer, x),
        (Scene::Mountains, _) => {
            let p = PEAKS[layer];
            let i = p.iter().skip(1).position(|q| x <= q.0).unwrap_or(p.len() - 2);
            let ((x0, y0), (x1, y1)) = (p[i], p[i + 1]);
            y0 + (y1 - y0) * (x - x0) / (x1 - x0)
        }
        (Scene::Dunes, _) => {
            let p = SAND[layer];
            let i = p.iter().skip(1).position(|q| x <= q.0).unwrap_or(p.len() - 2);
            let ((x0, y0, _), (x1, y1, up)) = (p[i], p[i + 1]);
            let u = (x - x0) / (x1 - x0);
            // Flat at the trough, sharp at the crest; the side away from the wind is steeper.
            y0 + (y1 - y0) * if up { u.powf(1.6) } else { 1. - (1. - u).powf(2.1) }
        }
        (Scene::Sea, 0) => {
            let bump = |c: f32, w: f32| (-((x - c) / w).powi(2)).exp();
            SEA_LEVEL - 36. * bump(820., 105.) - 13. * bump(640., 70.)
        }
        (Scene::Sea, 1) => SEA_LEVEL,
        (Scene::Sea, 2) => 160. + 3. * (x / 60. + time * 0.5).sin() + 1.5 * (x / 23. - time * 0.4).sin(),
        (Scene::Sea, _) => 188. + 4.5 * (x / 85. - time * 0.35).sin() + 2. * (x / 34. + time * 0.55).sin(),
    }
}

const SEA_LEVEL: f32 = 134.;

/// [`ridge`] on the way from the scene of `morph` to `scene`.
fn blended_ridge(scene: Scene, morph: Option<(Scene, f32)>, layer: usize, x: f32, time: f32) -> f32 {
    let to = ridge(scene, layer, x, time);
    match morph {
        Some((from, mix)) if mix < 1. => ridge(from, layer, x, time) * (1. - mix) + to * mix,
        _ => to,
    }
}

/// The corners of `layer`, so that they are drawn exactly wherever the layer is.
fn corners(scene: Scene, layer: usize) -> Vec<f32> {
    match (scene, layer) {
        (Scene::Mountains, 0..=2) => PEAKS[layer].iter().map(|p| p.0).collect(),
        (Scene::Dunes, 0..=2) => SAND[layer].iter().filter(|p| p.2).map(|p| p.0).collect(),
        _ => Vec::new(),
    }
}

/// How far `layer` is from its place.
fn shift(scene: Scene, layer: usize, a: Ambient) -> f32 {
    let (far, period, follow) = DRIFT[layer];
    let wander = if scene == Scene::Sea { 0. } else { far * (a.time * TAU / period).sin() };
    wander + follow * a.pointer.0.clamp(-1., 1.)
}

/// Where the sun or the moon is, in drawing units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Celestial {
    /// Centre.
    pub x: f32,
    /// Centre, downwards from the top.
    pub y: f32,
    /// Radius.
    pub radius: f32,
    /// The moon (from eight in the evening to seven in the morning).
    pub moon: bool,
}

/// The sun or moon at local `hour` (0..24, with its fraction): it comes out from behind the land, is
/// highest halfway and goes down towards the right.
pub fn celestial(hour: f32) -> Celestial {
    let h = hour.rem_euclid(24.);
    let moon = !(7. ..20.).contains(&h);
    let k = if moon { (h - 20.).rem_euclid(24.) / 11. } else { (h - 7.) / 13. };
    let arc = (k * PI).sin();
    let (low, rise, radius) = if moon { (84., 34., 17.) } else { (118., 70., 24.) };
    Celestial { x: 520. + k * 240., y: low - arc * rise, radius, moon }
}

/// [`celestial`] over a whole window: it rises from lower and climbs more, for there is more sky.
fn celestial_window(hour: f32) -> Celestial {
    let c = celestial(hour);
    let arc = ((c.x - 520.) / 240. * PI).sin();
    let (low, rise) = if c.moon { (122., 88.) } else { (128., 84.) };
    Celestial { y: low - arc * rise, ..c }
}

/// Height (px from the top of a `w` x `h` window) of the nearest land under `x` px: what stands on a
/// [`Landscape::window`] goes there.
pub fn ground(scene: Scene, w: f32, h: f32, x: f32) -> f32 {
    ground_of(scene, 3, false, w, h, x)
}

/// [`ground`] on any layer (0 the farthest, 3 the nearest), of a [`Landscape::window`] or, with `mirrored`,
/// of a [`Landscape::window_mirrored`].
pub fn ground_of(scene: Scene, layer: usize, mirrored: bool, w: f32, h: f32, x: f32) -> f32 {
    let f = Crop::Window { mirror: mirrored }.frame(w, h);
    h - (f.bottom - ridge(scene, layer.min(3), to_land(f.view_x(x)), 0.)) * f.tall
}

// ------------------------------------------------------------------------------------------ the colours

/// How much of night, dawn, day and dusk there is at `hour`; they add up to 1.
fn phases(hour: f32) -> [f32; 4] {
    // Hour and phase (0 night, 1 dawn, 2 day, 3 dusk).
    const KEYS: [(f32, usize); 8] = [(0., 0), (5.5, 0), (7.5, 1), (9.5, 2), (17., 2), (19.3, 3), (21.5, 0), (24., 0)];
    let h = hour.rem_euclid(24.);
    let i = KEYS.iter().skip(1).position(|k| h <= k.0).unwrap_or(KEYS.len() - 2);
    let ((h0, a), (h1, b)) = (KEYS[i], KEYS[i + 1]);
    let u = (h - h0) / (h1 - h0);
    let mut w = [0.; 4];
    w[a] += 1. - u;
    w[b] += u;
    w
}

fn weigh(colors: [Hsla; 4], w: [f32; 4]) -> Hsla {
    let mut sum = Rgba { r: 0., g: 0., b: 0., a: 1. };
    for (c, w) in colors.into_iter().zip(w) {
        let c: Rgba = c.into();
        sum.r += c.r * w;
        sum.g += c.g * w;
        sum.b += c.b * w;
    }
    sum.into()
}

/// The tokens the landscape is mixed from.
#[derive(Clone, Copy)]
struct Inks {
    dark: bool,
    accent: Hsla,
    base: Hsla,
    outer: Hsla,
    surface: Hsla,
    strong: Hsla,
    blue: Hsla,
    amber: Hsla,
    red: Hsla,
    green: Hsla,
    violet: Hsla,
}

impl Inks {
    fn of(t: &Tokens) -> Self {
        Self {
            dark: t.appearance == Appearance::Dark,
            accent: t.accent,
            base: t.bg_content,
            outer: t.bg_window,
            surface: t.surface,
            strong: t.text_strong,
            blue: t.info,
            amber: t.warning,
            red: t.danger,
            green: t.success,
            violet: t.violet,
        }
    }
}

/// The colours of a landscape at an hour, mixed from the tokens.
#[derive(Clone, Copy, Debug)]
pub struct LandscapeColors {
    /// Sky, top and bottom.
    pub sky: (Hsla, Hsla),
    /// Layers of land or water, farthest first.
    pub land: [Hsla; 4],
    /// Sun.
    pub sun: Hsla,
    /// Moon.
    pub moon: Hsla,
    /// Snow of the highest peaks.
    pub snow: Hsla,
    /// Clouds, with how much of them shows.
    pub cloud: Hsla,
    /// Stars at their brightest; transparent by day.
    pub star: Hsla,
}

impl LandscapeColors {
    /// The colours of `look` in the current theme.
    pub fn new(t: &Tokens, look: Look) -> Self {
        Self::derive(Inks::of(t), look.tint, look.hour)
    }

    fn derive(i: Inks, tint: Tint, hour: f32) -> Self {
        let w = phases(hour);
        let half = |a, b| mix(a, b, 0.5);
        // The hue of what is far and of what is near.
        let (far, near) = match tint {
            Tint::Accent => (i.accent, i.accent),
            Tint::Hour => (
                weigh([half(i.blue, i.violet), half(i.amber, i.red), i.blue, half(i.red, i.violet)], w),
                weigh([i.blue, half(i.green, i.amber), i.green, i.violet], w),
            ),
            Tint::Forest => (mix(i.green, i.blue, 0.65), i.green),
            Tint::Coast => (i.blue, mix(i.green, i.blue, 0.65)),
            Tint::Ember => (i.red, i.amber),
            Tint::Lavender => (i.violet, mix(i.blue, i.violet, 0.65)),
        };
        let over = |c, k| mix(c, i.base, k);
        let [night, _, day, _] = w;
        // The hour colours the sky a little with any tint, and a good deal more when it is asked to.
        let heat = if tint == Tint::Hour { 1.5 } else { 1. };
        let (top, bottom, amount) = if i.dark {
            let low = over(far, 0.22);
            (
                [mix(half(i.blue, far), i.outer, 0.09), over(half(i.violet, far), 0.12), over(far, 0.06), over(half(i.violet, far), 0.15)],
                [over(half(i.blue, far), 0.17), mix(half(i.amber, i.red), low, 0.16 * heat), over(far, 0.24), mix(i.red, low, 0.18 * heat)],
                [0.32, 0.19, 0.11, 0.055].map(|k: f32| k * (1. - 0.2 * night)),
            )
        } else {
            let low = over(far, 0.2);
            (
                [over(half(i.blue, far), 0.36), over(half(i.violet, far), 0.16), over(far, 0.09), over(half(i.violet, far), 0.24)],
                [over(half(i.blue, far), 0.24), mix(half(i.amber, i.red), low, 0.16 * heat), over(far, 0.22), mix(i.red, low, 0.18 * heat)],
                [0.36, 0.52, 0.71, 0.90],
            )
        };
        let land = [0, 1, 2, 3].map(|n| over(mix(near, far, n as f32 / 3.), amount[n]));
        let (sun, moon) = if i.dark { (mix(half(i.accent, i.amber), i.strong, 0.5), mix(i.accent, i.strong, 0.10)) } else { (mix(i.amber, i.surface, 0.07), i.surface) };
        Self {
            sky: (weigh(top, w), weigh(bottom, w)),
            land,
            sun: mix(half(i.amber, i.red), sun, 0.35 * (1. - day - night).clamp(0., 1.)),
            moon,
            snow: if i.dark { mix(i.strong, land[0], 0.42) } else { mix(i.surface, land[0], 0.8) },
            cloud: if i.dark { i.strong.opacity(0.02 + 0.05 * (1. - night)) } else { i.surface.opacity(0.15 + 0.35 * (1. - night)) },
            star: if i.dark { i.strong.opacity(0.85 * night) } else { i.surface.opacity(night) },
        }
    }
}

// ------------------------------------------------------------------------------------------- the frame

/// Which part of the drawing is shown.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Crop {
    /// All of it, as much as covers the box.
    Full,
    /// The part with the sun and the highest land, for a thumbnail.
    Thumb,
    /// A piece chosen by a number: where it starts, and whether it is mirrored.
    Seeded(u64),
    /// A whole window: the land as wide as it, a little taller than drawn, and the sky up to the top;
    /// mirrored, the sun and the moon cross the left half (what stands at the right leaves them in view).
    Window { mirror: bool },
}

/// How much taller than wide the land of a whole window is drawn, and how far it is lifted (units).
const WINDOW_TALL: f32 = 1.35;
const WINDOW_LIFT: f32 = 26.;

/// A crop for a given box: scale, the drawing's x at the left edge and y at the bottom edge.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Frame {
    scale: f32,
    /// The scale of heights (the same one, except over a whole window).
    tall: f32,
    x: f32,
    bottom: f32,
    mirror: bool,
}

impl Crop {
    /// The frame that covers a box of `w` x `h` px, anchored at the bottom.
    fn frame(self, w: f32, h: f32) -> Frame {
        match self {
            Crop::Full => {
                let scale = (w / VIEW.0).max(h / VIEW.1);
                Frame { scale, tall: scale, x: (VIEW.0 - w / scale) / 2., bottom: VIEW.1, mirror: false }
            }
            Crop::Thumb => {
                let scale = (w / 420.).max(h / VIEW.1);
                Frame { scale, tall: scale, x: 640. - w / scale / 2., bottom: VIEW.1, mirror: false }
            }
            Crop::Seeded(seed) => {
                let scale = (w / VIEW.0).max(h / 175.);
                let free = VIEW.0 - w / scale;
                Frame { scale, tall: scale, x: free * (seed % 7) as f32 / 6., bottom: 214., mirror: seed / 7 % 2 == 1 }
            }
            Crop::Window { mirror } => {
                let scale = w / VIEW.0;
                Frame { scale, tall: scale * WINDOW_TALL, x: 0., bottom: 212. + WINDOW_LIFT, mirror }
            }
        }
    }
}

impl Frame {
    /// The drawing's x under `px` pixels from the left of the box.
    fn view_x(&self, px: f32) -> f32 {
        let x = self.x + px / self.scale;
        if self.mirror { VIEW.0 - x } else { x }
    }
    /// Pixels from the left of the box for the drawing's `x`.
    fn px_x(&self, x: f32) -> f32 {
        (if self.mirror { VIEW.0 - x } else { x } - self.x) * self.scale
    }
}

/// The land has a margin at each side: drawing x to the x of a layer, and back.
fn to_land(x: f32) -> f32 {
    MARGIN + x * (VIEW.0 - 2. * MARGIN) / VIEW.0
}
fn from_land(x: f32) -> f32 {
    (x - MARGIN) * VIEW.0 / (VIEW.0 - 2. * MARGIN)
}

/// Top and bottom of a `w` x `h` box with corners of radius `r`, at `x`.
fn rounded_span(x: f32, w: f32, h: f32, r: f32) -> (f32, f32) {
    let d = x.min(w - x).clamp(0., r);
    let cut = r - (r * r - (r - d) * (r - d)).max(0.).sqrt();
    (cut, h - cut)
}

/// How far each thing is from its place: progress 0..=1 of the four layers and of the sun.
#[derive(Clone, Copy)]
struct Progress {
    land: [f32; 4],
    sun: f32,
}

impl Progress {
    const DONE: Progress = Progress { land: [1.; 4], sun: 1. };
}

/// A number in 0..1 that depends only on `n`.
fn noise(n: u32) -> f32 {
    let mut h = n.wrapping_mul(0x9e37_79b1) ^ 0x5bd1_e995;
    h = (h ^ (h >> 15)).wrapping_mul(0x85eb_ca6b);
    h = (h ^ (h >> 13)).wrapping_mul(0xc2b2_ae35);
    (h ^ (h >> 16)) as f32 / u32::MAX as f32
}

/// Everything the painting needs.
#[derive(Clone, Copy)]
struct Shot {
    look: Look,
    /// The scene it comes from, and how far it is (0..=1).
    morph: Option<(Scene, f32)>,
    colors: LandscapeColors,
    crop: Crop,
    /// The sun, stars and clouds (a note's cover has none).
    sky: bool,
    radius: Pixels,
    ambient: Ambient,
    /// Where the sun and the moon go across (px from the left of the box), if not where the scene puts them.
    lane: Option<(f32, f32)>,
}

/// The space the date, greeting and sentence take at the top left (px): stars keep out of it.
const TEXT_BOX: (f32, f32) = (430., 130.);

/// How far from the left edge the text over the landscape may reach.
pub fn text_reach() -> Pixels {
    px(TEXT_BOX.0)
}

fn paint(b: Bounds<Pixels>, s: Shot, p: Progress, window: &mut Window) {
    let (w, h, r) = (f32::from(b.size.width), f32::from(b.size.height), f32::from(s.radius));
    if w < 1. || h < 1. {
        return;
    }
    let (c, scene, a) = (s.colors, s.look.scene, s.ambient);
    let frame = s.crop.frame(w, h);
    let (k, v) = (frame.scale, frame.tall);
    let whole = matches!(s.crop, Crop::Window { .. });
    let to_y = |y: f32| h - (frame.bottom - y) * v;
    // Over a whole window the sky is stretched from near its top down to the land.
    let sky_y = |y: f32| if whole { h * 0.07 + y / 118. * (to_y(112.) - h * 0.07) } else { y * v };
    let at = |x: f32, y: f32| b.origin + point(px(x), px(y));
    let disc = |x: f32, y: f32, rad: f32| Bounds::new(at(x - rad, y - rad), size(px(rad * 2.), px(rad * 2.)));
    let gradient = linear_gradient(180., linear_color_stop(c.sky.0, 0.), linear_color_stop(c.sky.1, 1.));
    window.paint_quad(fill(b, gradient).corner_radii(Corners::all(px(r))));

    let body = if whole { celestial_window(s.look.hour) } else { celestial(s.look.hour) };
    let body_x = match s.lane {
        // Along its arc from where it rises to where it sets, in the lane given (seen in the mirror, right to left).
        Some((left, right)) => {
            let k = ((body.x - 520.) / 240.).clamp(0., 1.);
            let k = if frame.mirror { 1. - k } else { k };
            left + k * (right - left).max(0.) - 3. * a.pointer.0 * frame.scale
        }
        None => frame.px_x(body.x - 3. * a.pointer.0),
    };
    if s.sky {
        window.with_content_mask(Some(ContentMask { bounds: b }), |window| {
            if c.star.a > 0.02 {
                // (as many as there is room for: a thumbnail has a few)
                for n in 0..if whole { 90 } else { (w / 18.).clamp(7., 54.) as u32 } {
                    let (x, y) = (noise(n * 5) * w, if whole { noise(n * 5 + 1) * h * 0.62 } else { (6. + noise(n * 5 + 1) * 104.) * k });
                    if s.crop == Crop::Full && x < TEXT_BOX.0 && y < TEXT_BOX.1 {
                        continue;
                    }
                    let beat = 0.5 + 0.5 * (a.time * (0.5 + noise(n * 5 + 2) * 1.1) + noise(n * 5 + 3) * TAU).sin();
                    let star = fill(disc(x - 2. * a.pointer.0, y, 0.6 + noise(n * 5 + 4) * if whole { 0.8 } else { 0.6 }), c.star.opacity((0.2 + 0.8 * beat) * p.sun));
                    window.paint_quad(star.corner_radii(Corners::all(px(if whole { 1.4 } else { 1.2 }))));
                }
            }
            let rad = body.radius * if whole { v.min(1.5) } else { k };
            let color = if body.moon { c.moon } else { c.sun };
            let y = if whole { sky_y(body.y) } else { to_y(body.y + SUN_RISE * (1. - p.sun)) };
            if whole {
                // The light around it: soft discs, one inside another.
                for (wide, soft, share) in [(1.4, 1.8, 0.35), (3., 1.8, 0.4), (4.8, 1.6, 0.35)] {
                    let light = BoxShadow {
                        color: color.opacity(share * if body.moon { 0.12 } else { 0.24 }),
                        offset: point(px(0.), px(0.)),
                        blur_radius: px(rad * soft),
                        spread_radius: px(0.),
                        inset: false,
                    };
                    window.paint_drop_shadows(disc(body_x, y, rad * wide), Corners::all(px(rad * wide)), &[light]);
                }
            }
            window.paint_quad(fill(disc(body_x, y, rad), color.opacity(0.85 * p.sun)).corner_radii(Corners::all(px(rad))));
            if c.cloud.a > 0.02 {
                // Where each starts, its height, size and speed.
                for (x0, y, scale, speed) in [(330., 34., 0.8, 2.6), (640., 58., 1.15, 3.6), (930., 26., 0.7, 2.0)] {
                    let x = (x0 + a.time * speed + 120f32).rem_euclid(VIEW.0 + 240.) - 120.;
                    cloud(frame.px_x(x - 4. * a.pointer.0), sky_y(y), scale * if whole { v * 1.3 } else { k }, c.cloud.opacity(p.sun), b, window);
                }
            }
        });
    }

    let n = (w / if whole { STEP * 1.5 } else { STEP }).ceil().max(2.) as usize;
    for (layer, color) in c.land.into_iter().enumerate() {
        let moved = shift(scene, layer, a);
        let drop = LAND_RISE * (1. - p.land[layer]) + a.pointer.1.clamp(-1., 1.) * (layer as f32 + 1.) * 0.7;
        let mut xs: Vec<f32> = (0..=n).map(|i| w * i as f32 / n as f32).collect();
        let mut marks = corners(scene, layer);
        marks.extend(s.morph.filter(|m| m.1 < 1.).map(|m| corners(m.0, layer)).unwrap_or_default());
        let sharp: Vec<f32> = marks.into_iter().map(|x| frame.px_x(from_land(x - moved))).filter(|x| *x > 0. && *x < w).collect();
        if !sharp.is_empty() {
            xs.extend(sharp);
            xs.sort_by(f32::total_cmp);
        }
        let top_of = |x: f32| to_y(blended_ridge(scene, s.morph, layer, to_land(frame.view_x(x)) + moved, a.time) + drop);
        let shape = |upper: &dyn Fn(f32) -> f32, lower: &dyn Fn(f32) -> f32| {
            let mut path = PathBuilder::fill();
            for (i, x) in xs.iter().enumerate() {
                let (top, bottom) = rounded_span(*x, w, h, r);
                let q = at(*x, upper(*x).clamp(top, bottom));
                if i == 0 { path.move_to(q) } else { path.line_to(q) }
            }
            for x in xs.iter().rev() {
                let (top, bottom) = rounded_span(*x, w, h, r);
                path.line_to(at(*x, lower(*x).clamp(top, bottom)));
            }
            path.close();
            path.build().ok()
        };
        if let Some(path) = shape(&top_of, &|_| h) {
            window.paint_path(path, color);
        }
        // (the snow settles in the second half of the way to the mountains)
        let settled = s.morph.map_or(1., |m| (m.1 - 0.5).max(0.) * 2.);
        if scene == Scene::Mountains && layer == 0 && settled > 0. {
            // Snow over an uneven line; where the ridge is below it the shape has no height.
            let line = |x: f32| {
                let u = (to_land(frame.view_x(x)) + moved) / 15.;
                to_y(80. + 7. * (2. * (u - u.floor()) - 1.).abs() + drop)
            };
            if let Some(path) = shape(&|x| top_of(x).min(line(x)), &line) {
                window.paint_path(path, c.snow.opacity(settled));
            }
        }
        if scene == Scene::Sea && layer == 1 && s.sky && settled > 0. {
            // The light of the sun or the moon on the water.
            let color = if body.moon { c.moon } else { c.sun };
            for i in 0..7u32 {
                let y = to_y(SEA_LEVEL + 3. + i as f32 * 4.2);
                let wide = (9. + i as f32 * 4.) * (0.75 + 0.25 * (a.time * (0.9 + 0.13 * i as f32) + i as f32 * 1.7).sin()) * k;
                let line = Bounds::new(at(body_x - wide + 3. * (a.time * 0.5 + i as f32).sin() * k, y), size(px(wide * 2.), px(1.4 * k)));
                window.paint_quad(fill(line, color.opacity((0.34 - 0.035 * i as f32) * p.sun * settled)).corner_radii(Corners::all(px(0.7 * k))));
            }
        }
    }
}

/// A flat-bottomed cloud whose base is centred at `x`, `y` px from the corner of `b`.
fn cloud(x: f32, y: f32, scale: f32, color: Hsla, b: Bounds<Pixels>, window: &mut Window) {
    // Centre and radius of its puffs.
    const PUFFS: [(f32, f32); 4] = [(-38., 13.), (-12., 22.), (16., 17.), (40., 10.)];
    let height = |u: f32| PUFFS.iter().map(|(c, r)| (r * r - (u - c) * (u - c)).max(0.).sqrt()).fold(0., f32::max);
    let mut path = PathBuilder::fill();
    let at = |u: f32, v: f32| b.origin + point(px(x + u * scale), px(y - v * scale));
    path.move_to(at(-51., 0.));
    for i in 0..=50 {
        let u = -51. + 101. * i as f32 / 50.;
        path.line_to(at(u, height(u)));
    }
    path.line_to(at(50., 0.));
    path.close();
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

// ---------------------------------------------------------------------------------------- the elements

/// A landscape; it fills its parent. Decorative: no text, no input.
#[derive(IntoElement)]
pub struct Landscape {
    id: ElementId,
    look: Look,
    morph: Option<(Scene, f32)>,
    crop: Crop,
    sky: bool,
    enter: bool,
    radius: Option<Pixels>,
    ambient: Ambient,
    lane: Option<(f32, f32)>,
}

impl Landscape {
    /// The whole scene. `id` must change for the entrance to play again (see [`crate::motion::replay_id`]).
    pub fn new(id: impl Into<ElementId>, look: Look) -> Self {
        Self { id: id.into(), look, morph: None, crop: Crop::Full, sky: true, enter: false, radius: None, ambient: Ambient::default(), lane: None }
    }
    /// A still piece of the scene without sun or clouds, always the same for a `seed`: the cover of a note.
    pub fn cover(id: impl Into<ElementId>, look: Look, seed: u64) -> Self {
        Self { crop: Crop::Seeded(seed), sky: false, ..Self::new(id, look) }
    }
    /// A still thumbnail of the scene, for a picker.
    pub fn thumb(id: impl Into<ElementId>, look: Look) -> Self {
        Self { crop: Crop::Thumb, ..Self::new(id, look) }
    }
    /// The whole scene behind a whole window (no rounded corners; see [`ground`] to stand on it).
    pub fn window(id: impl Into<ElementId>, look: Look) -> Self {
        Self { crop: Crop::Window { mirror: false }, radius: Some(px(0.)), ..Self::new(id, look) }
    }
    /// [`Landscape::window`] seen in a mirror: the sun and the moon go over the left half (see [`ground_of`]).
    pub fn window_mirrored(id: impl Into<ElementId>, look: Look) -> Self {
        Self { crop: Crop::Window { mirror: true }, radius: Some(px(0.)), ..Self::new(id, look) }
    }
    /// It is turning into its scene from another one: `mix` 0 is that one, 1 this one.
    pub fn morphing(mut self, from: Scene, mix: f32) -> Self {
        self.morph = (mix < 1. && from != self.look.scene).then_some((from, mix));
        self
    }
    /// The layers rise one after another and the sun comes out, once, when it is mounted.
    pub fn animated(mut self) -> Self {
        self.enter = true;
        self
    }
    /// The ambient motion at this moment.
    pub fn ambient(mut self, a: Ambient) -> Self {
        self.ambient = a;
        self
    }
    /// Corner radius (`radius_lg` by default).
    pub fn radius(mut self, r: Pixels) -> Self {
        self.radius = Some(r);
        self
    }
}

impl Landscape {
    /// The sun and the moon cross only between `left` and `right` px from the left of the box (where nothing
    /// stands in front of them: the guide keeps them between Quill's line and the card).
    pub fn sky_lane(mut self, left: f32, right: f32) -> Self {
        self.lane = Some((left, right.max(left)));
        self
    }
}

impl RenderOnce for Landscape {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let shot = Shot {
            look: self.look,
            morph: self.morph,
            colors: LandscapeColors::new(t, self.look),
            crop: self.crop,
            sky: self.sky,
            radius: self.radius.unwrap_or(t.radius_lg),
            ambient: if t.reduce_motion { Ambient::default() } else { self.ambient },
            lane: self.lane,
        };
        let scene = move |p: Progress| canvas(|_, _, _| {}, move |b, _, window, _| paint(b, shot, p, window)).absolute().top_0().left_0().size_full();
        let root = div().absolute().top_0().left_0().size_full();
        if !self.enter || t.reduce_motion {
            return root.child(scene(Progress::DONE)).into_any_element();
        }
        // The sun takes the whole entrance; the land is in place well before, 60 ms apart.
        let total = t.motion_slower * 3 + t.motion_slow;
        let (step, dur) = (t.motion_slow / 4, t.motion_slower * 2 + t.motion_fast);
        let ease = t.ease_out.func();
        root.with_animation(self.id, Animation::new(total), move |d, v| {
            let layer = |i: usize| {
                let group = (dur + step * i as u32).as_secs_f32();
                ease(stagger_progress(v * total.as_secs_f32() / group, i, step, dur))
            };
            d.child(scene(Progress { land: [layer(0), layer(1), layer(2), layer(3)], sun: ease(v) }))
        })
        .into_any_element()
    }
}

/// How much of the content background covers a picture: at the text, and at the far end.
fn veil_amounts(dark: bool) -> (f32, f32) {
    if dark { (0.68, 0.12) } else { (0.66, 0.06) }
}

/// The veil over a picture `w` px wide: even under the text, then it clears.
fn veil(dark: bool, base: Hsla, w: f32) -> Background {
    let (text, far) = veil_amounts(dark);
    let stop = (TEXT_BOX.0 / w.max(1.)).clamp(0.3, 0.9);
    linear_gradient(90., linear_color_stop(base.opacity(text), stop), linear_color_stop(base.opacity(far), 1.))
}

/// Where a picture of `iw` x `ih` goes in a `w` x `h` box: it covers it, and what is left over in height
/// is shared by `framing` (0 shows its top, 1 its bottom). `zoom` (1 or more) leaves room to pan by
/// `pan` (-1..=1 both ways). Returns x, y, width and height.
fn cover_rect((iw, ih): (f32, f32), (w, h): (f32, f32), framing: f32, zoom: f32, pan: (f32, f32)) -> (f32, f32, f32, f32) {
    let k = (w / iw.max(1.)).max(h / ih.max(1.)) * zoom.max(1.);
    let (pw, ph) = (iw * k, ih * k);
    let x = (w - pw) / 2. * (1. + pan.0.clamp(-1., 1.));
    let spare = h - ph;
    let nudge = (zoom.max(1.) - 1.) * h / 2. * pan.1.clamp(-1., 1.);
    ((x), (spare * framing.clamp(0., 1.) + nudge).clamp(spare.min(0.), 0.), pw, ph)
}

/// A picture of the user's in place of the landscape, under its veil; it fills its parent.
#[derive(IntoElement)]
pub struct Picture {
    image: Arc<RenderImage>,
    framing: f32,
    pointer: (f32, f32),
}

impl Picture {
    /// `framing`: which part is seen when it is taller than the box, 0 (its top) to 1 (its bottom).
    pub fn new(image: Arc<RenderImage>, framing: f32) -> Self {
        Self { image, framing, pointer: (0., 0.) }
    }
    /// Where the pointer is, from the centre (-1..=1 both ways): the picture moves a few pixels with it.
    pub fn pointer(mut self, p: (f32, f32)) -> Self {
        self.pointer = p;
        self
    }
    /// How many pixels of height are out of sight in a box of `w` x `h` (what dragging can move).
    pub fn spare(image: &RenderImage, w: Pixels, h: Pixels) -> Pixels {
        let s = image.size(0);
        let (_, _, _, ph) = cover_rect((s.width.0 as f32, s.height.0 as f32), (f32::from(w), f32::from(h)), 0., 1.02, (0., 0.));
        (px(ph) - h).max(px(0.))
    }
}

impl RenderOnce for Picture {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let (dark, base, r) = (t.appearance == Appearance::Dark, t.bg_content, t.radius_lg);
        let pointer = if t.reduce_motion { (0., 0.) } else { self.pointer };
        canvas(
            |_, _, _| {},
            move |b, _, window, _| {
                let s = self.image.size(0);
                let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
                let (x, y, pw, ph) = cover_rect((s.width.0 as f32, s.height.0 as f32), (w, h), self.framing, 1.02, pointer);
                let whole: Bounds<Pixels> = Bounds::new(b.origin + Point::new(px(x), px(y)), size(px(pw), px(ph)));
                let _ = window.paint_image(b, whole, Corners::all(r), self.image.clone(), 0, false);
                window.paint_quad(fill(b, veil(dark, base, w)).corner_radii(Corners::all(r)));
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }
}

/// Every variant, for the gallery.
pub fn gallery(_window: &mut Window, cx: &mut App) -> AnyElement {
    let t = tokens(cx).clone();
    let labelled = |label: String, el: AnyElement| {
        div().flex().flex_col().gap(t.space_1).child(div().text_size(t.text_xs).text_color(t.text_faint).child(label)).child(el)
    };
    let (w, h) = (t.menu_width * 1.6, t.cover_height * 0.8);
    let mut col = div().flex().flex_col().gap(t.space_5);
    for (si, scene) in Scene::ALL.into_iter().enumerate() {
        let mut row = div().flex().flex_wrap().gap(t.space_3_5);
        for (hi, (hour, name)) in [(7.6, "amanecer"), (13.5, "mediodía"), (19., "atardecer"), (1.5, "noche")].into_iter().enumerate() {
            let look = Look { scene, tint: Tint::Accent, hour };
            let el = div().relative().w(w).h(h).child(Landscape::new(("g-scene", si * 10 + hi), look).animated());
            row = row.child(labelled(format!("{}, {name}", scene.label()), el.into_any_element()));
        }
        col = col.child(row);
    }
    let mut row = div().flex().flex_wrap().gap(t.space_3_5);
    for (ti, tint) in Tint::ALL.into_iter().enumerate() {
        for (hi, hour) in [13.5, 19., 1.5].into_iter().enumerate() {
            let look = Look { scene: Scene::ALL[ti % 4], tint, hour };
            let el = div().relative().w(w).h(h).child(Landscape::new(("g-tint", ti * 10 + hi), look));
            row = row.child(labelled(format!("{}, {hour} h", tint.label()), el.into_any_element()));
        }
    }
    let covers = div().flex().gap(t.space_3_5).children((0..4u64).map(|i| {
        let look = Look { scene: Scene::ALL[i as usize], tint: Tint::Accent, hour: 12. };
        div().relative().w(t.menu_width).h(t.cover_height * 0.65).child(Landscape::cover(("g-cover", i as usize), look, i * 3 + i / 2))
    }));
    col.child(row).child(labelled("Portadas de notas".into(), covers.into_any_element())).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::rgb;

    #[test]
    fn the_sun_rises_peaks_and_sets_and_the_moon_takes_the_night() {
        let (dawn, noon, dusk) = (celestial(7.), celestial(13.5), celestial(19.9));
        assert!(!dawn.moon && !noon.moon && !dusk.moon);
        assert!(noon.y < dawn.y && noon.y < dusk.y, "highest halfway");
        assert!(dawn.x < noon.x && noon.x < dusk.x, "moves to the right");
        // At dawn it is still behind the farthest hill.
        assert!(dawn.y - dawn.radius > ridge(Scene::Hills, 0, to_land(dawn.x), 0.));
        for h in [20., 23.5, 0., 3., 6.99] {
            let m = celestial(h);
            assert!(m.moon, "{h}");
            assert!((0. ..VIEW.1).contains(&m.y) && (520. ..=760.).contains(&m.x), "{h}: {m:?}");
        }
        assert!(celestial(22.).x < celestial(4.).x, "the night goes on past midnight");
        assert_eq!(celestial(24.), celestial(0.));
    }

    #[test]
    fn the_day_goes_through_its_phases_without_jumps() {
        assert_eq!(phases(2.), [1., 0., 0., 0.]);
        assert_eq!(phases(7.5), [0., 1., 0., 0.]);
        assert_eq!(phases(13.), [0., 0., 1., 0.]);
        assert_eq!(phases(23.), [1., 0., 0., 0.]);
        for i in 0..24 * 60 {
            let (a, b) = (phases(i as f32 / 60.), phases((i + 1) as f32 / 60.));
            assert!((a.iter().sum::<f32>() - 1.).abs() < 1e-4);
            assert!(a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.02), "{i}");
        }
    }

    #[test]
    fn ridges_stay_in_the_drawing_and_do_not_jump() {
        for scene in Scene::ALL {
            for layer in 0..4 {
                for time in [0., 33.3, 4000.] {
                    for x in 0..1000 {
                        let (a, b) = (ridge(scene, layer, x as f32, time), ridge(scene, layer, x as f32 + 1., time));
                        assert!((30. ..VIEW.1).contains(&a), "{scene:?} {layer} at {x}: {a}");
                        assert!((a - b).abs() < 3., "{scene:?} {layer} at {x}: {a} {b}");
                    }
                }
            }
        }
        assert!((ridge(Scene::Mountains, 0, 700., 0.) - 46.).abs() < 0.1);
        assert!((ridge(Scene::Dunes, 0, 710., 0.) - 80.).abs() < 0.1);
    }

    #[test]
    fn motion_never_shows_the_end_of_the_land_and_rests_at_zero() {
        for layer in 0..4 {
            assert_eq!(shift(Scene::Hills, layer, Ambient::default()), 0.);
            for i in 0..2000 {
                for p in [-1., 1.] {
                    let s = shift(Scene::Hills, layer, Ambient { time: i as f32 * 0.7, pointer: (p, 0.) });
                    assert!(s.abs() <= MARGIN, "{layer}: {s}");
                }
            }
        }
        assert!((from_land(to_land(321.)) - 321.).abs() < 0.01);
    }

    #[test]
    fn rounded_corners_cut_only_the_corners() {
        assert_eq!(rounded_span(0., 100., 50., 12.), (12., 38.));
        assert_eq!(rounded_span(50., 100., 50., 12.), (0., 50.));
        assert_eq!(rounded_span(100., 100., 50., 12.), (12., 38.));
    }

    #[test]
    fn crops_cover_the_box_and_stay_inside_the_drawing() {
        for crop in (0..40).map(Crop::Seeded).chain([Crop::Full, Crop::Thumb]) {
            for (w, h) in [(220., 84.), (640., 84.), (330., 85.), (1016., 210.), (640., 210.)] {
                let f = crop.frame(w, h);
                for x in [0., w] {
                    assert!((-0.5..=VIEW.0 + 0.5).contains(&f.view_x(x)), "{crop:?} {w}x{h}: {}", f.view_x(x));
                    assert!((f.px_x(f.view_x(x)) - x).abs() < 0.1);
                }
            }
        }
    }

    #[test]
    fn a_window_is_covered_and_something_can_stand_on_its_ground() {
        for (w, h) in [(960., 600.), (1280., 800.), (2560., 1340.)] {
            let f = Crop::Window { mirror: false }.frame(w, h);
            assert_eq!((f.view_x(0.), f.view_x(w)), (0., VIEW.0));
            for scene in Scene::ALL {
                for x in [0.2, 0.5, 0.8] {
                    let y = ground(scene, w, h, w * x);
                    assert!(y > h * 0.5 && y < h, "{scene:?} {w}x{h}: {y}");
                }
            }
        }
    }

    #[test]
    fn a_morph_goes_from_one_ridge_to_the_other() {
        let (a, b) = (ridge(Scene::Hills, 1, 300., 2.), ridge(Scene::Dunes, 1, 300., 2.));
        let at = |mix| blended_ridge(Scene::Dunes, Some((Scene::Hills, mix)), 1, 300., 2.);
        assert!((at(0.) - a).abs() < 0.01 && (at(1.) - b).abs() < 0.01 && (at(0.5) - (a + b) / 2.).abs() < 0.01);
    }

    #[test]
    fn a_picture_covers_the_box_whatever_its_shape_and_framing() {
        for image in [(400., 3000.), (4000., 300.), (1000., 210.), (20., 20.)] {
            for framing in [0., 0.5, 1.] {
                for pan in [(0., 0.), (1., 1.), (-1., -1.)] {
                    let (x, y, w, h) = cover_rect(image, (1000., 210.), framing, 1.02, pan);
                    assert!(x <= 0.01 && y <= 0.01 && x + w >= 999.9 && y + h >= 209.9, "{image:?} {framing} {pan:?}: {x} {y} {w} {h}");
                }
            }
        }
        // The top is shown at 0 and the bottom at 1.
        assert!(cover_rect((1000., 2000.), (1000., 200.), 0., 1., (0., 0.)).1.abs() < 0.01);
        assert!((cover_rect((1000., 2000.), (1000., 200.), 1., 1., (0., 0.)).1 + 1800.).abs() < 0.01);
    }

    #[test]
    fn stored_names_come_back() {
        for s in Scene::ALL {
            assert_eq!(Scene::from_key(s.key()), Some(s));
        }
        for s in Tint::ALL {
            assert_eq!(Tint::from_key(s.key()), Some(s));
        }
        assert_eq!((Scene::from_key("luna"), Tint::from_key("")), (None, None));
    }

    fn luminance(c: Hsla) -> f32 {
        let c: Rgba = c.into();
        let f = |v: f32| if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
        0.2126 * f(c.r) + 0.7152 * f(c.g) + 0.0722 * f(c.b)
    }

    fn contrast(a: Hsla, b: Hsla) -> f32 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// Values of tokens.rs for a theme, with its body text.
    fn inks(dark: bool) -> (Inks, Hsla) {
        let h = |d: u32, l: u32| -> Hsla { rgb(if dark { d } else { l }).into() };
        let i = Inks {
            dark,
            accent: h(0xa9c06a, 0x5f7a2e),
            base: h(0x181917, 0xfbfaf6),
            outer: h(0x111210, 0xe9e8e1),
            surface: h(0x1e1f1c, 0xffffff),
            strong: h(0xf4f3ed, 0x191a16),
            blue: h(0x8fb6d9, 0x2f6f9f),
            amber: h(0xd9a066, 0xa86a1c),
            red: h(0xe5735f, 0xc2412d),
            green: h(0xa9c06a, 0x5f7a2e),
            violet: h(0xb9a5e6, 0x6b53b5),
        };
        (i, h(0xecebe5, 0x23241f))
    }

    /// The date, greeting and sentence lie on the sky, its clouds and the two farthest layers (the same
    /// four colours in every scene; the snow is kept to the right).
    #[test]
    fn text_reads_over_every_tint_theme_accent_and_hour() {
        for dark in [true, false] {
            let (i, text) = inks(dark);
            for accent in [i.green, i.amber, i.blue, i.violet] {
                for tint in Tint::ALL {
                    for half in 0..48 {
                        let hour = half as f32 / 2.;
                        let c = LandscapeColors::derive(Inks { accent, ..i }, tint, hour);
                        let cloudy = |sky: Hsla| mix(c.cloud.alpha(1.), sky, c.cloud.a);
                        for (what, bg) in [("top", c.sky.0), ("bottom", c.sky.1), ("cloud", cloudy(c.sky.0)), ("cloud low", cloudy(c.sky.1)), ("far", c.land[0]), ("near", c.land[1])] {
                            let k = contrast(text, bg);
                            assert!(k >= 4.5, "{tint:?}, dark {dark}, {hour} h, {what}: {k}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn snow_keeps_away_from_the_text() {
        // The text ends 430 px from the left; the narrowest header (640 px) starts at the drawing's 168.
        let f = Crop::Full.frame(640., 210.);
        for x in 0..430 {
            assert!(ridge(Scene::Mountains, 0, to_land(f.view_x(x as f32)) + DRIFT[0].0 + DRIFT[0].2, 0.) > 87., "{x}");
        }
    }

    #[test]
    fn text_reads_over_any_picture() {
        for dark in [true, false] {
            let (i, text) = inks(dark);
            let a = veil_amounts(dark).0;
            for worst in [gpui::black(), gpui::white()] {
                let k = contrast(text, mix(i.base, worst, a));
                assert!(k >= 4.5, "dark {dark}: {k}");
            }
        }
    }
}
