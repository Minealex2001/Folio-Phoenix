//! Pure force-directed layout and view maths for the graph screens. No GPUI here.
//!
//! The layout is a classic spring embedder: every pair of nodes repels (a Barnes-Hut quadtree keeps
//! that near `n log n`), links pull their ends to a rest length, folders hold their pages close,
//! sections are pulled towards anchors, and the whole thing cools down. Given the same input the
//! result is bit-for-bit the same (seeded scatter, no clocks, no thread-dependent order).
//!
//! `Runner` drives a `Sim` on its own thread and publishes the latest positions, so the window never
//! waits for the layout and the graph can be seen settling.

use web_time::{Duration, Instant};

/// The layout is done when its temperature falls below this.
pub const MIN_ALPHA: f32 = 0.012;
/// Bodies per quadtree leaf (more are split further).
const LEAF: usize = 8;
const MAX_DEPTH: u32 = 24;
const NONE: u32 = u32::MAX;
/// Most the springs of one node may add up to (see `Sim::step`).
const K_CAP: f32 = 0.8;
/// Longest move of a node in one tick.
const MAX_STEP: f32 = 60.;

// ===================================================================== parameters

/// One spring between two nodes (indices into the node list).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Edge {
    pub a: u32,
    pub b: u32,
    /// A folder-to-page edge: shorter and stiffer than a link, and only active with the hierarchy on.
    pub hier: bool,
}

/// Strengths of the forces.
#[derive(Clone, Debug)]
pub struct Params {
    pub repulsion: f32,
    /// Pairs further apart than this do not repel.
    pub cutoff: f32,
    /// Barnes-Hut opening angle: a cell narrower than `theta * distance` is treated as one body.
    pub theta: f32,
    pub link_len: f32,
    pub link_k: f32,
    pub hier_len: f32,
    pub hier_k: f32,
    /// Pull towards a node's anchor.
    pub anchor_k: f32,
    /// Pull towards the origin, per axis (the side panel is tall, so it squeezes x harder).
    pub centre_k: [f32; 2],
    pub damping: f32,
    /// Temperature multiplier per step.
    pub decay: f32,
    /// Extra clear space kept between two node discs.
    pub gap: f32,
}

impl Params {
    /// The notebook graph with `n` nodes (bigger graphs cool more slowly so they have time to spread).
    pub fn full(n: usize) -> Self {
        let grow = ((n as f32 - 300.) / 1700.).clamp(0., 1.);
        Self {
            repulsion: 52.,
            cutoff: 300.,
            theta: 0.9,
            link_len: 44.,
            link_k: 0.04,
            hier_len: 30.,
            hier_k: 0.12,
            anchor_k: 0.016,
            centre_k: [0.004, 0.004],
            damping: 0.6,
            decay: 0.972 + 0.02 * grow,
            gap: 5.,
        }
    }

    /// The small graph around one page; `aspect` is height / width of the drawing area.
    pub fn local(aspect: f32) -> Self {
        let tall = aspect > 1.;
        Self {
            repulsion: 110.,
            cutoff: 380.,
            theta: 0.9,
            link_len: 66.,
            link_k: 0.06,
            hier_len: 50.,
            hier_k: 0.07,
            anchor_k: 0.,
            centre_k: if tall { [0.09, 0.006] } else { [0.012, 0.012] },
            damping: 0.6,
            decay: 0.972,
            gap: 9.,
        }
    }
}

// ===================================================================== input

/// Everything a layout needs to know about the graph.
#[derive(Clone, Debug)]
pub struct Input {
    /// Disc radius of every node.
    pub radius: Vec<f32>,
    pub edges: Vec<Edge>,
    /// Where to start (the caller scatters or reuses old positions).
    pub init: Vec<[f32; 2]>,
    /// Per node: a point it is pulled to (the section anchor).
    pub anchor: Vec<Option<[f32; 2]>>,
    /// Per node: held at its initial position (the centre of a local graph).
    pub fixed: Vec<bool>,
    /// Nodes taking part (the rest are filtered out).
    pub on: Vec<bool>,
    pub hier_on: bool,
}

impl Input {
    pub fn len(&self) -> usize {
        self.radius.len()
    }
}

/// SplitMix64: tiny, seedable and identical everywhere.
#[derive(Clone)]
pub struct Rng(pub u64);

impl Rng {
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// A float in `0..1`.
    pub fn unit(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// `n` start positions scattered around `centre(i)` within `spread` (deterministic for a `seed`).
pub fn scatter(n: usize, seed: u64, spread: f32, centre: impl Fn(usize) -> [f32; 2]) -> Vec<[f32; 2]> {
    let mut rng = Rng(seed);
    (0..n)
        .map(|i| {
            let c = centre(i);
            [c[0] + (rng.unit() - 0.5) * spread, c[1] + (rng.unit() - 0.5) * spread]
        })
        .collect()
}

/// Anchors for `count` sections on an ellipse (the first at the top), radius `r`.
pub fn section_anchors(count: usize, r: f32) -> Vec<[f32; 2]> {
    (0..count)
        .map(|i| {
            let a = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::TAU / count.max(1) as f32;
            [a.cos() * r * 1.25, a.sin() * r]
        })
        .collect()
}

// ===================================================================== quadtree

#[derive(Clone, Copy)]
struct TNode {
    /// Centre of mass.
    cx: f32,
    cy: f32,
    mass: f32,
    /// Half the side of the square cell.
    half: f32,
    kids: [u32; 4],
    lo: u32,
    hi: u32,
}

#[derive(Default)]
struct Tree {
    nodes: Vec<TNode>,
    order: Vec<u32>,
    stack: Vec<u32>,
}

fn partition(order: &mut [u32], mut pred: impl FnMut(u32) -> bool) -> usize {
    let mut i = 0;
    for j in 0..order.len() {
        if pred(order[j]) {
            order.swap(i, j);
            i += 1;
        }
    }
    i
}

impl Tree {
    fn build(&mut self, pos: &[[f32; 2]], active: &[u32]) {
        self.nodes.clear();
        self.order.clear();
        self.order.extend_from_slice(active);
        if active.is_empty() {
            return;
        }
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for &i in active {
            let p = pos[i as usize];
            x0 = x0.min(p[0]);
            x1 = x1.max(p[0]);
            y0 = y0.min(p[1]);
            y1 = y1.max(p[1]);
        }
        let half = ((x1 - x0).max(y1 - y0) / 2.).max(1e-3) * 1.0001;
        let n = active.len();
        self.rec(pos, 0, n, (x0 + x1) / 2., (y0 + y1) / 2., half, 0);
    }

    #[allow(clippy::too_many_arguments)]
    fn rec(&mut self, pos: &[[f32; 2]], lo: usize, hi: usize, gx: f32, gy: f32, half: f32, depth: u32) -> u32 {
        let id = self.nodes.len() as u32;
        let (mut sx, mut sy) = (0f32, 0f32);
        for k in lo..hi {
            let p = pos[self.order[k] as usize];
            sx += p[0];
            sy += p[1];
        }
        let mass = (hi - lo) as f32;
        self.nodes.push(TNode { cx: sx / mass, cy: sy / mass, mass, half, kids: [NONE; 4], lo: lo as u32, hi: hi as u32 });
        if hi - lo <= LEAF || depth >= MAX_DEPTH {
            return id;
        }
        let mid_y = lo + partition(&mut self.order[lo..hi], |i| pos[i as usize][1] < gy);
        let m0 = lo + partition(&mut self.order[lo..mid_y], |i| pos[i as usize][0] < gx).min(mid_y - lo);
        let m1 = mid_y + partition(&mut self.order[mid_y..hi], |i| pos[i as usize][0] < gx).min(hi - mid_y);
        let h = half / 2.;
        let ranges = [(lo, m0, gx - h, gy - h), (m0, mid_y, gx + h, gy - h), (mid_y, m1, gx - h, gy + h), (m1, hi, gx + h, gy + h)];
        let mut kids = [NONE; 4];
        for (q, (a, b, cx, cy)) in ranges.into_iter().enumerate() {
            if b > a {
                kids[q] = self.rec(pos, a, b, cx, cy, h, depth + 1);
            }
        }
        self.nodes[id as usize].kids = kids;
        id
    }
}

// ===================================================================== the simulation

/// The state of one layout.
pub struct Sim {
    p: Params,
    pos: Vec<[f32; 2]>,
    vel: Vec<[f32; 2]>,
    radius: Vec<f32>,
    edges: Vec<Edge>,
    anchor: Vec<Option<[f32; 2]>>,
    fixed: Vec<bool>,
    pinned: Vec<bool>,
    on: Vec<bool>,
    hier_on: bool,
    alpha: f32,
    tree: Tree,
    active: Vec<u32>,
    ksum: Vec<f32>,
}

impl Sim {
    pub fn new(input: &Input, p: Params) -> Self {
        let n = input.len();
        assert!(input.init.len() == n && input.on.len() == n && input.anchor.len() == n && input.fixed.len() == n);
        Self {
            p,
            pos: input.init.clone(),
            vel: vec![[0.; 2]; n],
            radius: input.radius.clone(),
            edges: input.edges.clone(),
            anchor: input.anchor.clone(),
            fixed: input.fixed.clone(),
            pinned: vec![false; n],
            on: input.on.clone(),
            hier_on: input.hier_on,
            alpha: 1.,
            tree: Tree::default(),
            active: Vec::with_capacity(n),
            ksum: Vec::new(),
        }
    }

    pub fn positions(&self) -> &[[f32; 2]] {
        &self.pos
    }
    pub fn alpha(&self) -> f32 {
        self.alpha
    }
    pub fn settled(&self) -> bool {
        self.alpha <= 0.
    }

    /// Warm the layout up again (a filter changed, a node was dragged).
    pub fn reheat(&mut self, alpha: f32) {
        self.alpha = self.alpha.max(alpha).min(1.);
    }

    /// Hold node `i` at `at` until [`Sim::unpin`].
    pub fn pin(&mut self, i: usize, at: [f32; 2]) {
        if i < self.pos.len() {
            self.pos[i] = at;
            self.vel[i] = [0.; 2];
            self.pinned[i] = true;
            self.reheat(0.3);
        }
    }

    pub fn unpin(&mut self, i: usize) {
        if i < self.pos.len() {
            self.pinned[i] = false;
            self.reheat(0.3);
        }
    }

    /// Which nodes take part and whether the folder edges pull.
    pub fn set_active(&mut self, on: Vec<bool>, hier_on: bool) {
        if on.len() == self.on.len() {
            self.on = on;
        }
        self.hier_on = hier_on;
        self.reheat(0.25);
    }

    /// Run until cooled (or `max_steps`); returns the steps taken.
    pub fn settle(&mut self, max_steps: usize) -> usize {
        let mut k = 0;
        while !self.settled() && k < max_steps {
            self.step();
            k += 1;
        }
        k
    }

    /// One tick of the simulation.
    pub fn step(&mut self) {
        if self.settled() {
            return;
        }
        let a = self.alpha;
        let n = self.pos.len();
        self.active.clear();
        for i in 0..n {
            if self.on[i] {
                self.active.push(i as u32);
            }
        }
        let mut tree = std::mem::take(&mut self.tree);
        let active = std::mem::take(&mut self.active);
        tree.build(&self.pos, &active);
        if !tree.nodes.is_empty() {
            for &i in &active {
                self.repel(&mut tree, i as usize, a);
            }
        }
        self.tree = tree;
        // A hub with many springs would be pulled harder than one step can take (the integration
        // overshoots and blows up), so a spring is weakened until the springs of both its ends add
        // up to at most `K_CAP`.
        let mut ksum = std::mem::take(&mut self.ksum);
        ksum.clear();
        ksum.resize(n, 0.);
        for e in &self.edges {
            let (s, t) = (e.a as usize, e.b as usize);
            if !self.on[s] || !self.on[t] || (e.hier && !self.hier_on) {
                continue;
            }
            let k = if e.hier { self.p.hier_k } else { self.p.link_k };
            ksum[s] += k;
            ksum[t] += k;
        }
        for e in &self.edges {
            let (s, t) = (e.a as usize, e.b as usize);
            if !self.on[s] || !self.on[t] || (e.hier && !self.hier_on) {
                continue;
            }
            let dx = self.pos[t][0] - self.pos[s][0];
            let dy = self.pos[t][1] - self.pos[s][1];
            let d = (dx * dx + dy * dy).sqrt().max(1e-3);
            let (len, k) = if e.hier { (self.p.hier_len, self.p.hier_k) } else { (self.p.link_len, self.p.link_k) };
            let k = k * (K_CAP / ksum[s]).min(K_CAP / ksum[t]).min(1.);
            let f = (d - len) * k * a;
            let (fx, fy) = (dx / d * f, dy / d * f);
            self.vel[s][0] += fx;
            self.vel[s][1] += fy;
            self.vel[t][0] -= fx;
            self.vel[t][1] -= fy;
        }
        for &iu in &active {
            let i = iu as usize;
            if let Some(an) = self.anchor[i] {
                self.vel[i][0] += (an[0] - self.pos[i][0]) * self.p.anchor_k * a;
                self.vel[i][1] += (an[1] - self.pos[i][1]) * self.p.anchor_k * a;
            }
            self.vel[i][0] -= self.pos[i][0] * self.p.centre_k[0] * a;
            self.vel[i][1] -= self.pos[i][1] * self.p.centre_k[1] * a;
            if self.fixed[i] || self.pinned[i] {
                self.vel[i] = [0.; 2];
                continue;
            }
            self.vel[i][0] *= self.p.damping;
            self.vel[i][1] *= self.p.damping;
            // Never more than `MAX_STEP` units in one tick, whatever the forces say.
            let sp = (self.vel[i][0] * self.vel[i][0] + self.vel[i][1] * self.vel[i][1]).sqrt();
            if sp > MAX_STEP {
                let q = MAX_STEP / sp;
                self.vel[i][0] *= q;
                self.vel[i][1] *= q;
            }
            self.pos[i][0] += self.vel[i][0];
            self.pos[i][1] += self.vel[i][1];
        }
        self.ksum = ksum;
        self.active = active;
        self.alpha *= self.p.decay;
        if self.alpha < MIN_ALPHA {
            self.alpha = 0.;
        }
    }

    /// Repulsion (Barnes-Hut) and collision of body `i`, added to its velocity.
    fn repel(&mut self, tree: &mut Tree, i: usize, alpha: f32) {
        let (xi, yi, ri) = (self.pos[i][0], self.pos[i][1], self.radius[i]);
        let (mut vx, mut vy) = (0f32, 0f32);
        let cut2 = self.p.cutoff * self.p.cutoff;
        let rep = self.p.repulsion * alpha;
        tree.stack.clear();
        tree.stack.push(0);
        while let Some(ni) = tree.stack.pop() {
            let node = tree.nodes[ni as usize];
            let leaf = node.kids == [NONE; 4];
            if leaf {
                for k in node.lo..node.hi {
                    let j = tree.order[k as usize] as usize;
                    if j == i {
                        continue;
                    }
                    let mut dx = self.pos[j][0] - xi;
                    let mut dy = self.pos[j][1] - yi;
                    let mut d2 = dx * dx + dy * dy;
                    if d2 > cut2 {
                        continue;
                    }
                    if d2 < 1. {
                        // (Almost) on top of each other: a fixed, index-based direction (no randomness)
                        // and a gentle push, as if one unit apart.
                        let ang = ((i * 31 + j * 17) % 360) as f32 * 0.017453;
                        dx = ang.cos();
                        dy = ang.sin();
                        d2 = 1.;
                    }
                    let d = d2.sqrt();
                    let f = rep / d;
                    vx -= dx / d * f;
                    vy -= dy / d * f;
                    let m = ri + self.radius[j] + self.p.gap;
                    if d < m {
                        let q = (m - d) * 0.5 / d;
                        vx -= dx * q;
                        vy -= dy * q;
                    }
                }
                continue;
            }
            let dx = node.cx - xi;
            let dy = node.cy - yi;
            let d2 = dx * dx + dy * dy;
            let reach = self.p.cutoff + node.half * 1.5;
            if d2 > reach * reach {
                continue;
            }
            let d = d2.sqrt().max(1e-3);
            // A cell closer than one unit is opened up: its bodies are handled one by one (the leaf
            // pushes coincident bodies apart), which a lumped cell could not do.
            if node.half * 2. < self.p.theta * d && d >= 1. {
                let f = rep * node.mass / d;
                vx -= dx / d * f;
                vy -= dy / d * f;
            } else {
                for &k in &node.kids {
                    if k != NONE {
                        tree.stack.push(k);
                    }
                }
            }
        }
        self.vel[i][0] += vx;
        self.vel[i][1] += vy;
    }
}

// ===================================================================== the view

/// A pan and zoom: `screen = world * k + (x, y)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub x: f32,
    pub y: f32,
    pub k: f32,
}

pub const MIN_ZOOM: f32 = 0.05;
pub const MAX_ZOOM: f32 = 4.5;

impl View {
    pub fn to_screen(&self, p: [f32; 2]) -> [f32; 2] {
        [p[0] * self.k + self.x, p[1] * self.k + self.y]
    }
    pub fn to_world(&self, p: [f32; 2]) -> [f32; 2] {
        [(p[0] - self.x) / self.k, (p[1] - self.y) / self.k]
    }
    /// The view after zooming by `factor` keeping the screen point `at` fixed.
    pub fn zoomed(&self, factor: f32, at: [f32; 2]) -> View {
        let k = (self.k * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        let r = k / self.k;
        View { x: at[0] - (at[0] - self.x) * r, y: at[1] - (at[1] - self.y) * r, k }
    }
    /// The view that shows `bounds` (x0, y0, x1, y1 in world units) inside a `w` x `h` area with the
    /// given insets (top, right, bottom, left) and `margin` around it; zoom limited to `max_k`.
    pub fn fit(bounds: [f32; 4], w: f32, h: f32, inset: [f32; 4], margin: f32, max_k: f32) -> View {
        let [x0, y0, x1, y1] = bounds;
        let aw = (w - inset[1] - inset[3]).max(1.);
        let ah = (h - inset[0] - inset[2]).max(1.);
        let k = (aw / (x1 - x0 + margin * 2.)).min(ah / (y1 - y0 + margin * 2.)).clamp(MIN_ZOOM, max_k);
        View { x: inset[3] + aw / 2. - (x0 + x1) / 2. * k, y: inset[0] + ah / 2. - (y0 + y1) / 2. * k, k }
    }
    /// The view centred on world point `p` at zoom `k` in the area with the given insets.
    pub fn centred(p: [f32; 2], k: f32, w: f32, h: f32, inset: [f32; 4]) -> View {
        let aw = w - inset[1] - inset[3];
        let ah = h - inset[0] - inset[2];
        View { x: inset[3] + aw / 2. - p[0] * k, y: inset[0] + ah / 2. - p[1] * k, k }
    }
}

// ===================================================================== the runner (own thread)

/// A command for the layout thread.
#[derive(Clone, Debug)]
pub enum Cmd {
    Pin(usize, [f32; 2]),
    Unpin(usize),
    Reheat(f32),
    Active { on: Vec<bool>, hier: bool },
}

/// What the layout thread last published.
#[derive(Clone, Debug, Default)]
pub struct Frame {
    /// Grows with every publication.
    pub version: u64,
    pub pos: Vec<[f32; 2]>,
    pub settled: bool,
    /// Steps taken so far and the CPU time they needed.
    pub steps: u32,
    pub compute: Duration,
}

/// Runs a [`Sim`] in a browser, where there is no other thread: a few steps each time a frame asks for it.
#[cfg(target_arch = "wasm32")]
pub struct Runner(std::cell::RefCell<(Sim, Frame, bool)>);

#[cfg(target_arch = "wasm32")]
impl Runner {
    pub fn spawn(input: Input, params: Params, paced: bool) -> Self {
        let mut me = (Sim::new(&input, params), Frame::default(), paced);
        // So that the first frame already has a shape. Without motion only the end is shown, up to what a page can wait.
        Self::steps(&mut me, Duration::from_millis(if paced { 30 } else { 1500 }));
        Self(std::cell::RefCell::new(me))
    }

    fn steps((sim, frame, _): &mut (Sim, Frame, bool), most: Duration) {
        let t = Instant::now();
        while !sim.settled() && t.elapsed() < most {
            sim.step();
            frame.steps += 1;
        }
        frame.compute += t.elapsed();
        frame.version += 1;
        frame.settled = sim.settled();
        frame.pos.clone_from(&sim.pos);
    }

    pub fn send(&self, cmd: Cmd) {
        let sim = &mut self.0.borrow_mut().0;
        match cmd {
            Cmd::Pin(i, at) => sim.pin(i, at),
            Cmd::Unpin(i) => sim.unpin(i),
            Cmd::Reheat(a) => sim.reheat(a),
            Cmd::Active { on, hier } => sim.set_active(on, hier),
        }
    }

    pub fn take(&self, seen: &mut u64, out: &mut Vec<[f32; 2]>) -> Option<(bool, u32, Duration)> {
        let mut me = self.0.borrow_mut();
        if !me.0.settled() {
            let most = Duration::from_millis(if me.2 { 6 } else { 200 });
            Self::steps(&mut me, most);
        }
        let f = &me.1;
        if f.version == *seen {
            return None;
        }
        *seen = f.version;
        out.clone_from(&f.pos);
        Some((f.settled, f.steps, f.compute))
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub use thread::Runner;

#[cfg(not(target_arch = "wasm32"))]
mod thread {
use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;

use super::*;

struct Slot {
    cmds: VecDeque<Cmd>,
    frame: Frame,
    stop: bool,
}


struct Shared {
    m: Mutex<Slot>,
    cv: Condvar,
}

/// Runs a [`Sim`] on a thread. Dropping the runner stops the thread.
pub struct Runner {
    shared: Arc<Shared>,
    handle: Option<JoinHandle<()>>,
}

/// Pace of the visible settling: a step every this long.
const STEP_EVERY: Duration = Duration::from_millis(8);
/// Steps run at full speed before the first frame is published (so it already has a shape).
const WARM_STEPS: usize = 40;

impl Runner {
    /// Start laying out. `paced` publishes the settling step by step; otherwise only the finished
    /// layout is published (reduced motion).
    pub fn spawn(input: Input, params: Params, paced: bool) -> Self {
        let shared = Arc::new(Shared {
            m: Mutex::new(Slot { cmds: VecDeque::new(), frame: Frame::default(), stop: false }),
            cv: Condvar::new(),
        });
        let sh = shared.clone();
        let handle = std::thread::Builder::new()
            .name("folio-graph-layout".into())
            .spawn(move || run(sh, input, params, paced))
            .ok();
        Self { shared, handle }
    }

    pub fn send(&self, cmd: Cmd) {
        if let Ok(mut g) = self.shared.m.lock() {
            g.cmds.push_back(cmd);
        }
        self.shared.cv.notify_all();
    }

    /// The latest frame if it is newer than `seen` (copied into `out`).
    pub fn take(&self, seen: &mut u64, out: &mut Vec<[f32; 2]>) -> Option<(bool, u32, Duration)> {
        let g = self.shared.m.lock().ok()?;
        if g.frame.version == *seen || g.frame.version == 0 {
            return None;
        }
        *seen = g.frame.version;
        out.clone_from(&g.frame.pos);
        Some((g.frame.settled, g.frame.steps, g.frame.compute))
    }
}

impl Drop for Runner {
    fn drop(&mut self) {
        if let Ok(mut g) = self.shared.m.lock() {
            g.stop = true;
        }
        self.shared.cv.notify_all();
        // The thread notices within one step; do not wait for it.
        self.handle.take();
    }
}

fn run(sh: Arc<Shared>, input: Input, params: Params, paced: bool) {
    let mut sim = Sim::new(&input, params);
    drop(input);
    let mut steps = 0u32;
    let mut compute = Duration::ZERO;
    let mut version = 0u64;
    let publish = |sim: &Sim, steps: u32, compute: Duration, version: &mut u64| {
        if let Ok(mut g) = sh.m.lock() {
            *version += 1;
            g.frame.version = *version;
            g.frame.pos.clone_from(&sim.pos);
            g.frame.settled = sim.settled();
            g.frame.steps = steps;
            g.frame.compute = compute;
        }
    };
    let t0 = Instant::now();
    let warm = if paced { WARM_STEPS } else { usize::MAX };
    for _ in 0..warm {
        if sim.settled() {
            break;
        }
        sim.step();
        steps += 1;
    }
    compute += t0.elapsed();
    publish(&sim, steps, compute, &mut version);
    loop {
        // Apply what the window asked for, or sleep until it asks.
        {
            let mut g = match sh.m.lock() {
                Ok(g) => g,
                Err(_) => return,
            };
            loop {
                if g.stop {
                    return;
                }
                while let Some(c) = g.cmds.pop_front() {
                    match c {
                        Cmd::Pin(i, at) => sim.pin(i, at),
                        Cmd::Unpin(i) => sim.unpin(i),
                        Cmd::Reheat(a) => sim.reheat(a),
                        Cmd::Active { on, hier } => sim.set_active(on, hier),
                    }
                }
                if !sim.settled() {
                    break;
                }
                g = match sh.cv.wait(g) {
                    Ok(g) => g,
                    Err(_) => return,
                };
            }
        }
        let t = Instant::now();
        let burst = if paced { 1 } else { usize::MAX };
        let mut k = 0;
        while !sim.settled() && k < burst {
            sim.step();
            steps += 1;
            k += 1;
        }
        compute += t.elapsed();
        publish(&sim, steps, compute, &mut version);
        if paced && !sim.settled() {
            let spent = t.elapsed();
            if spent < STEP_EVERY {
                // Sleep, but wake at once for a command or a stop.
                if let Ok(g) = sh.m.lock() {
                    let _ = sh.cv.wait_timeout(g, STEP_EVERY - spent);
                }
            }
        }
    }
}
}

// ===================================================================== tests

#[cfg(test)]
mod tests {
    use super::*;

    /// A ring of `n` nodes plus a few chords, starting scattered.
    fn ring(n: usize, seed: u64) -> Input {
        let mut edges = Vec::new();
        for i in 0..n {
            edges.push(Edge { a: i as u32, b: ((i + 1) % n) as u32, hier: false });
            if i % 5 == 0 {
                edges.push(Edge { a: i as u32, b: ((i + n / 2) % n) as u32, hier: false });
            }
        }
        Input {
            radius: vec![5.; n],
            edges,
            init: scatter(n, seed, 200., |_| [0., 0.]),
            anchor: vec![None; n],
            fixed: vec![false; n],
            on: vec![true; n],
            hier_on: true,
        }
    }

    fn max_move(a: &[[f32; 2]], b: &[[f32; 2]]) -> f32 {
        a.iter().zip(b).map(|(p, q)| ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2)).sqrt()).fold(0., f32::max)
    }

    #[test]
    fn converges_and_stays_finite() {
        let inp = ring(120, 7);
        let mut sim = Sim::new(&inp, Params::full(120));
        let steps = sim.settle(2000);
        assert!(sim.settled(), "did not cool in {steps} steps");
        assert!(steps > 50 && steps < 400, "{steps}");
        assert!(sim.positions().iter().all(|p| p[0].is_finite() && p[1].is_finite()));
        // Cooled means still: another step changes nothing.
        let before = sim.positions().to_vec();
        sim.step();
        assert_eq!(max_move(&before, sim.positions()), 0.);
    }

    #[test]
    fn movement_dies_down() {
        let inp = ring(80, 3);
        let mut sim = Sim::new(&inp, Params::full(80));
        let mut last = Vec::new();
        let mut moves = Vec::new();
        for _ in 0..150 {
            sim.step();
            if !last.is_empty() {
                moves.push(max_move(&last, sim.positions()));
            }
            last = sim.positions().to_vec();
        }
        let early: f32 = moves[..10].iter().sum::<f32>() / 10.;
        let late: f32 = moves[moves.len() - 10..].iter().sum::<f32>() / 10.;
        assert!(late < early * 0.2, "early {early} late {late}");
    }

    #[test]
    fn same_input_same_layout() {
        let inp = ring(200, 42);
        let mut a = Sim::new(&inp, Params::full(200));
        let mut b = Sim::new(&inp, Params::full(200));
        a.settle(2000);
        b.settle(2000);
        assert_eq!(a.positions(), b.positions());
        // A different seed gives a different (but equally valid) drawing.
        let mut c = Sim::new(&ring(200, 43), Params::full(200));
        c.settle(2000);
        assert_ne!(a.positions(), c.positions());
    }

    #[test]
    fn linked_nodes_end_up_closer_than_strangers() {
        let n = 150;
        let inp = ring(n, 5);
        let mut sim = Sim::new(&inp, Params::full(n));
        sim.settle(2000);
        let d = |a: usize, b: usize| {
            let (p, q) = (sim.positions()[a], sim.positions()[b]);
            ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2)).sqrt()
        };
        let linked: f32 = (0..n).map(|i| d(i, (i + 1) % n)).sum::<f32>() / n as f32;
        let apart: f32 = (0..n).map(|i| d(i, (i + n / 3) % n)).sum::<f32>() / n as f32;
        assert!(linked < apart, "linked {linked} apart {apart}");
    }

    #[test]
    fn discs_do_not_pile_up() {
        let n = 200;
        let mut inp = ring(n, 9);
        inp.edges.clear();
        let mut sim = Sim::new(&inp, Params::full(n));
        sim.settle(2000);
        let mut worst = f32::MAX;
        for i in 0..n {
            for j in i + 1..n {
                let (p, q) = (sim.positions()[i], sim.positions()[j]);
                worst = worst.min(((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2)).sqrt());
            }
        }
        assert!(worst > 6., "closest pair {worst}");
    }

    #[test]
    fn pinned_and_fixed_nodes_stay() {
        let mut inp = ring(60, 1);
        inp.fixed[0] = true;
        inp.init[0] = [0., 0.];
        let mut sim = Sim::new(&inp, Params::full(60));
        sim.step();
        sim.pin(5, [123., -45.]);
        sim.settle(2000);
        assert_eq!(sim.positions()[0], [0., 0.]);
        assert_eq!(sim.positions()[5], [123., -45.]);
        sim.unpin(5);
        sim.settle(2000);
        assert_ne!(sim.positions()[5], [123., -45.]);
    }

    #[test]
    fn filtered_nodes_do_not_move_or_push() {
        let mut inp = ring(40, 2);
        inp.on[7] = false;
        let start = inp.init[7];
        let mut sim = Sim::new(&inp, Params::full(40));
        sim.settle(2000);
        assert_eq!(sim.positions()[7], start);
        let mut on = vec![true; 40];
        on[3] = false;
        sim.set_active(on, false);
        assert!(!sim.settled(), "a filter change reheats the layout");
    }

    #[test]
    fn coincident_nodes_separate() {
        let n = 30;
        let mut inp = ring(n, 4);
        inp.init = vec![[10., 10.]; n];
        let mut sim = Sim::new(&inp, Params::full(n));
        sim.settle(2000);
        assert!(sim.positions().iter().all(|p| p[0].is_finite() && p[0].abs() < 5000. && p[1].abs() < 5000.));
        assert!(sim.positions()[0] != sim.positions()[1]);
    }

    #[test]
    fn empty_and_single_graphs_are_fine() {
        let inp = ring(0, 1);
        let mut sim = Sim::new(&inp, Params::full(0));
        sim.settle(10);
        let one = Input { radius: vec![5.], edges: vec![], init: vec![[3., 4.]], anchor: vec![None], fixed: vec![false], on: vec![true], hier_on: true };
        let mut sim = Sim::new(&one, Params::full(1));
        sim.settle(500);
        assert!(sim.positions()[0][0].is_finite());
    }

    #[test]
    fn runner_publishes_the_same_layout_as_a_direct_run() {
        let inp = ring(100, 11);
        let mut direct = Sim::new(&inp, Params::full(100));
        direct.settle(5000);
        let r = Runner::spawn(inp, Params::full(100), false);
        let (mut seen, mut buf) = (0u64, Vec::new());
        let t = Instant::now();
        let settled = loop {
            if let Some((s, _, _)) = r.take(&mut seen, &mut buf)
                && s
            {
                break true;
            }
            if t.elapsed() > Duration::from_secs(20) {
                break false;
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        assert!(settled);
        assert_eq!(buf, direct.positions());
    }

    #[test]
    fn paced_runner_shows_intermediate_frames_and_obeys_pins() {
        let inp = ring(100, 12);
        let r = Runner::spawn(inp, Params::full(100), true);
        let (mut seen, mut buf) = (0u64, Vec::new());
        let mut frames = 0;
        let t = Instant::now();
        loop {
            if let Some((settled, _, _)) = r.take(&mut seen, &mut buf) {
                frames += 1;
                if frames == 3 {
                    r.send(Cmd::Pin(2, [500., 500.]));
                }
                if settled && frames > 3 {
                    break;
                }
            }
            assert!(t.elapsed() < Duration::from_secs(30), "runner stuck");
            std::thread::sleep(Duration::from_millis(4));
        }
        assert!(frames > 3);
        assert_eq!(buf[2], [500., 500.]);
    }

    /// A folder with 150 pages, a second one with 80, links across, sections pulling: the kind of
    /// notebook that made a naive spring integrator diverge.
    #[test]
    fn hubs_with_many_springs_stay_bounded() {
        let (n, a, b) = (2 + 150 + 80, 150usize, 80usize);
        let mut edges = Vec::new();
        for i in 0..a {
            edges.push(Edge { a: 0, b: (2 + i) as u32, hier: true });
        }
        for i in 0..b {
            edges.push(Edge { a: 1, b: (2 + a + i) as u32, hier: true });
        }
        let mut rng = Rng(5);
        for _ in 0..300 {
            let (x, y) = (2 + (rng.next_u64() % (a + b) as u64) as u32, 2 + (rng.next_u64() % (a + b) as u64) as u32);
            if x != y {
                edges.push(Edge { a: x, b: y, hier: false });
            }
        }
        let anchors = section_anchors(2, 185.);
        let inp = Input {
            radius: vec![6.; n],
            edges,
            init: scatter(n, 7, 90., |i| {
                let an = anchors[if i == 1 || i >= 2 + a { 1 } else { 0 }];
                [an[0] * 0.55, an[1] * 0.55]
            }),
            anchor: (0..n).map(|i| Some(anchors[if i == 1 || i >= 2 + a { 1 } else { 0 }])).collect(),
            fixed: vec![false; n],
            on: vec![true; n],
            hier_on: true,
        };
        let mut sim = Sim::new(&inp, Params::full(n));
        let steps = sim.settle(3000);
        assert!(sim.settled(), "{steps} steps");
        let worst = sim.positions().iter().map(|p| p[0].abs().max(p[1].abs())).fold(0., f32::max);
        assert!(worst < 2500., "layout spread to {worst}");
        // The big folder sits among its pages, not out at the rim.
        let hub = sim.positions()[0];
        let mean = sim.positions()[2..2 + a].iter().fold([0f32; 2], |s, p| [s[0] + p[0] / a as f32, s[1] + p[1] / a as f32]);
        assert!(((hub[0] - mean[0]).powi(2) + (hub[1] - mean[1]).powi(2)).sqrt() < 120., "hub {hub:?} mean {mean:?}");
    }

    #[test]
    fn view_zoom_keeps_the_pointer_fixed() {
        let v = View { x: 30., y: -10., k: 1.5 };
        let at = [400., 250.];
        let w = v.to_world(at);
        let z = v.zoomed(1.7, at);
        let back = z.to_screen(w);
        assert!((back[0] - at[0]).abs() < 1e-3 && (back[1] - at[1]).abs() < 1e-3);
        assert!(z.k > v.k);
        assert_eq!(v.zoomed(1000., at).k, MAX_ZOOM);
        assert_eq!(v.zoomed(0.0001, at).k, MIN_ZOOM);
    }

    #[test]
    fn view_fit_centres_and_limits_the_zoom() {
        let v = View::fit([-100., -50., 100., 50.], 800., 600., [60., 20., 20., 250.], 50., 1.6);
        // The box centre lands in the middle of the free area.
        let c = v.to_screen([0., 0.]);
        assert!((c[0] - (250. + (800. - 270.) / 2.)).abs() < 1e-2);
        assert!((c[1] - (60. + (600. - 80.) / 2.)).abs() < 1e-2);
        // A tiny graph is not blown up past the limit.
        let tiny = View::fit([0., 0., 2., 2.], 800., 600., [0.; 4], 10., 1.6);
        assert_eq!(tiny.k, 1.6);
        // A huge one is shrunk, never below the minimum.
        let huge = View::fit([0., 0., 1e7, 1e7], 800., 600., [0.; 4], 10., 1.6);
        assert_eq!(huge.k, MIN_ZOOM);
    }
}
