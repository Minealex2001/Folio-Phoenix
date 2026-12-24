//! The drawing surface shared by the notebook graph and the local graph in the side panel.
//!
//! Everything is painted on one GPUI canvas (batched paths for the edges, one quad per node, a few
//! shaped labels): there is no element per node, so thousands of nodes stay cheap. Positions come
//! from the layout thread (`graph_layout::Runner`); this entity owns the view (pan, zoom), the
//! hover / selection / search state, the little animations (fades, hover growth, pulse) and the
//! mouse handling. Whoever hosts the canvas listens to [`CanvasEvent`]s.

use std::collections::HashMap;
use web_time::{Duration, Instant};

use folio_ui::{Appearance, Tokens, tokens};
use gpui::prelude::*;
use gpui::{
    Bounds, BorderStyle, Context, CursorStyle, EventEmitter, FocusHandle, Focusable, Hitbox, HitboxBehavior, Hsla, KeyDownEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PathBuilder, Pixels, Point, Render, ScrollEvent, SharedString,
    Window, canvas, div, point, px, size,
};

use crate::graph_layout::{Cmd, Edge, Input, Params, Runner, View, MAX_ZOOM};

/// Which of the two screens the canvas serves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Full,
    Local,
}

/// What the canvas needs to know about one node.
#[derive(Clone, Debug)]
pub struct SceneNode {
    pub title: SharedString,
    /// Disc radius in world units.
    pub radius: f32,
    /// Palette slot (0..=6, see `graph_model`).
    pub colour: usize,
    /// Drawn with a bolder label (top-level pages; the centre of the local graph).
    pub emphasis: bool,
}

/// A link or a folder edge between two scene nodes.
#[derive(Clone, Copy, Debug)]
pub struct SceneEdge {
    pub a: u32,
    pub b: u32,
    pub hier: bool,
}

/// A whole graph ready to be laid out and drawn.
#[derive(Clone)]
pub struct Scene {
    pub nodes: Vec<SceneNode>,
    pub edges: Vec<SceneEdge>,
    pub init: Vec<[f32; 2]>,
    pub anchors: Vec<Option<[f32; 2]>>,
    pub fixed: Vec<bool>,
    pub on: Vec<bool>,
    pub hier_on: bool,
    pub params: Params,
    /// The page the local graph is about.
    pub centre: Option<usize>,
}

/// What the canvas tells its host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CanvasEvent {
    /// The node under the pointer changed.
    Hover(Option<usize>),
    /// A node was clicked.
    Click(usize),
    /// A node was double-clicked.
    DoubleClick(usize),
    /// The empty background was clicked (no drag).
    Background,
    Escape,
    Enter,
}

/// Timings worth reporting.
#[derive(Clone, Copy, Debug, Default)]
pub struct Stats {
    pub nodes: usize,
    pub edges: usize,
    /// Layout steps taken and the CPU time they used.
    pub steps: u32,
    pub compute: Duration,
    /// From starting the layout to the first frame it published.
    pub first_frame: Option<Duration>,
    /// From starting the layout to the settled layout.
    pub settled_after: Option<Duration>,
    /// Average and worst paint time over the last frames, in milliseconds.
    pub paint_avg_ms: f32,
    pub paint_max_ms: f32,
}

struct Drag {
    node: usize,
    start: [f32; 2],
    moved: bool,
    clicks: usize,
}

struct Pan {
    start: [f32; 2],
    view: View,
    moved: bool,
}

/// Colours used while painting, copied out of the theme.
#[derive(Clone, Copy)]
struct Pal {
    bg: Hsla,
    faint: Hsla,
    muted: Hsla,
    strong: Hsla,
    soft: Hsla,
    accent: Hsla,
    sections: [Hsla; 7],
    appearance: Appearance,
}

/// The colour of a legend slot (the same for the legend, the card and the canvas).
pub fn section_colour(t: &Tokens, slot: usize) -> Hsla {
    // The mockup's lima, azul, violeta, ámbar, coral and teal; teal is the lima turned towards green-blue.
    let teal = {
        let mut c = t.success;
        c.h = 0.46;
        c
    };
    match slot {
        0 => t.success,
        1 => t.info,
        2 => t.violet,
        3 => t.warning,
        4 => t.danger,
        5 => teal,
        _ => t.text_muted,
    }
}

impl Pal {
    fn of(t: &Tokens) -> Self {
        let mut sections = [t.text_muted; 7];
        for (i, s) in sections.iter_mut().enumerate() {
            *s = section_colour(t, i);
        }
        Self {
            bg: t.bg_content,
            faint: t.text_faint,
            muted: t.text_muted,
            strong: t.text_strong,
            soft: t.text_secondary,
            accent: t.accent,
            sections,
            appearance: t.appearance,
        }
    }
}

fn alpha(c: Hsla, a: f32) -> Hsla {
    Hsla { a: c.a * a, ..c }
}

/// How the labels are chosen.
const LABEL_MAX: usize = 70;

/// The drawing surface.
pub struct GraphCanvas {
    mode: Mode,
    focus: FocusHandle,
    scene: Scene,
    runner: Option<Runner>,
    seen: u64,
    pos: Vec<[f32; 2]>,
    ready: bool,
    settled: bool,
    started: Instant,
    stats: Stats,
    on: Vec<bool>,
    hier_on: bool,
    /// Per node: current fade, the fade it moves towards, hover growth, click pulse.
    fade: Vec<f32>,
    target: Vec<f32>,
    grow: Vec<f32>,
    pulse: Vec<f32>,
    pinned: Vec<bool>,
    adj_link: Vec<Vec<u32>>,
    adj_hier: Vec<Vec<u32>>,
    view: View,
    goal: View,
    size: [f32; 2],
    /// Space kept free when fitting (top, right, bottom, left), in pixels.
    inset: [f32; 4],
    /// Keep fitting while the layout spreads, until the user moves the view.
    auto_fit: bool,
    hover: Option<usize>,
    selected: Option<usize>,
    matches: Option<Vec<bool>>,
    hover_set: Option<Vec<bool>>,
    drag: Option<Drag>,
    pan: Option<Pan>,
    last_paint: Option<Instant>,
    paint_ms: Vec<f32>,
    labels: HashMap<(usize, bool), gpui::ShapedLine>,
    label_theme: Option<Appearance>,
    dots: bool,
    frames: u64,
}

impl EventEmitter<CanvasEvent> for GraphCanvas {}

impl Focusable for GraphCanvas {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl GraphCanvas {
    pub fn new(mode: Mode, cx: &mut Context<Self>) -> Self {
        let empty = Scene {
            nodes: vec![],
            edges: vec![],
            init: vec![],
            anchors: vec![],
            fixed: vec![],
            on: vec![],
            hier_on: true,
            params: Params::full(0),
            centre: None,
        };
        Self {
            mode,
            focus: cx.focus_handle(),
            scene: empty,
            runner: None,
            seen: 0,
            pos: vec![],
            ready: false,
            settled: true,
            started: Instant::now(),
            stats: Stats::default(),
            on: vec![],
            hier_on: true,
            fade: vec![],
            target: vec![],
            grow: vec![],
            pulse: vec![],
            pinned: vec![],
            adj_link: vec![],
            adj_hier: vec![],
            view: View { x: 0., y: 0., k: 1. },
            goal: View { x: 0., y: 0., k: 1. },
            size: [0.; 2],
            inset: [0.; 4],
            auto_fit: true,
            hover: None,
            selected: None,
            matches: None,
            hover_set: None,
            drag: None,
            pan: None,
            last_paint: None,
            paint_ms: Vec::new(),
            labels: HashMap::new(),
            label_theme: None,
            dots: true,
            frames: 0,
        }
    }

    /// Space to keep free around the drawing when fitting (top, right, bottom, left).
    pub fn set_inset(&mut self, inset: [f32; 4]) {
        self.inset = inset;
    }

    /// Whether the background dots are drawn.
    pub fn set_dots(&mut self, on: bool) {
        self.dots = on;
    }

    pub fn ready(&self) -> bool {
        self.ready
    }
    pub fn settled(&self) -> bool {
        self.settled
    }
    pub fn node_count(&self) -> usize {
        self.scene.nodes.len()
    }
    pub fn stats(&self) -> Stats {
        let mut s = self.stats;
        s.nodes = self.scene.nodes.len();
        s.edges = self.scene.edges.len();
        if !self.paint_ms.is_empty() {
            s.paint_avg_ms = self.paint_ms.iter().sum::<f32>() / self.paint_ms.len() as f32;
            s.paint_max_ms = self.paint_ms.iter().cloned().fold(0., f32::max);
        }
        s
    }
    pub fn hovered(&self) -> Option<usize> {
        self.hover
    }
    pub fn selected(&self) -> Option<usize> {
        self.selected
    }
    pub fn is_pinned(&self, i: usize) -> bool {
        self.pinned.get(i).copied().unwrap_or(false)
    }
    /// Screen position of node `i` relative to the canvas (None before the first layout frame).
    pub fn node_screen_pos(&self, i: usize) -> Option<[f32; 2]> {
        self.ready.then(|| self.pos.get(i).map(|p| self.view.to_screen(*p))).flatten()
    }
    /// Current node positions (world units).
    pub fn positions(&self) -> &[[f32; 2]] {
        &self.pos
    }
    /// Height over width of the drawing area (1 until it has been painted).
    pub fn aspect(&self) -> f32 {
        if self.size[0] > 1. { self.size[1] / self.size[0] } else { 1. }
    }
    pub fn view_zoom(&self) -> f32 {
        self.goal.k
    }

    /// Replace the graph (a new layout starts; the old thread is stopped).
    pub fn set_scene(&mut self, scene: Scene, paced: bool, keep_view: bool, cx: &mut Context<Self>) {
        let n = scene.nodes.len();
        self.runner = None;
        self.seen = 0;
        self.pos = scene.init.clone();
        self.on = scene.on.clone();
        self.hier_on = scene.hier_on;
        self.fade = vec![0.; n];
        self.target = vec![0.; n];
        self.grow = vec![1.; n];
        self.pulse = vec![0.; n];
        self.pinned = vec![false; n];
        self.adj_link = vec![Vec::new(); n];
        self.adj_hier = vec![Vec::new(); n];
        for e in &scene.edges {
            let adj = if e.hier { &mut self.adj_hier } else { &mut self.adj_link };
            adj[e.a as usize].push(e.b);
            adj[e.b as usize].push(e.a);
        }
        self.hover = None;
        self.hover_set = None;
        self.matches = None;
        self.drag = None;
        self.pan = None;
        self.labels.clear();
        self.ready = false;
        self.settled = false;
        self.started = Instant::now();
        self.stats = Stats::default();
        self.paint_ms.clear();
        if !keep_view {
            self.auto_fit = true;
        }
        let input = Input {
            radius: scene.nodes.iter().map(|x| x.radius).collect(),
            edges: scene.edges.iter().map(|e| Edge { a: e.a, b: e.b, hier: e.hier }).collect(),
            init: scene.init.clone(),
            anchor: scene.anchors.clone(),
            fixed: scene.fixed.clone(),
            on: scene.on.clone(),
            hier_on: scene.hier_on,
        };
        let params = scene.params.clone();
        self.scene = scene;
        if n > 0 {
            self.runner = Some(Runner::spawn(input, params, paced));
        } else {
            self.ready = true;
            self.settled = true;
        }
        self.retarget(tokens(cx).reduce_motion);
        cx.notify();
    }

    /// Which nodes are shown (`on`) and whether the folder edges are; the layout reheats.
    pub fn set_filter(&mut self, on: Vec<bool>, hier_on: bool, cx: &mut Context<Self>) {
        if on.len() != self.on.len() {
            return;
        }
        self.on = on.clone();
        self.hier_on = hier_on;
        if let Some(r) = &self.runner {
            r.send(Cmd::Active { on, hier: hier_on });
        }
        if self.hover.is_some_and(|h| !self.on[h]) {
            self.hover = None;
        }
        self.settled = false;
        self.rebuild_hover_set();
        self.retarget(tokens(cx).reduce_motion);
        cx.notify();
    }

    /// Search matches to highlight (`None` clears the search).
    pub fn set_matches(&mut self, m: Option<Vec<bool>>, cx: &mut Context<Self>) {
        self.matches = m;
        self.retarget(tokens(cx).reduce_motion);
        cx.notify();
    }

    pub fn set_selected(&mut self, s: Option<usize>, cx: &mut Context<Self>) {
        if self.selected != s {
            self.selected = s;
            cx.notify();
        }
    }

    /// Hover a node from outside (the list next to the local graph).
    pub fn set_hover(&mut self, h: Option<usize>, cx: &mut Context<Self>) {
        if self.hover == h {
            return;
        }
        self.hover = h;
        self.rebuild_hover_set();
        self.retarget(tokens(cx).reduce_motion);
        cx.notify();
    }

    pub fn zoom_by(&mut self, factor: f32, cx: &mut Context<Self>) {
        let at = [self.size[0] / 2., self.size[1] / 2.];
        self.zoom_at(factor, at, cx);
    }

    fn zoom_at(&mut self, factor: f32, at: [f32; 2], cx: &mut Context<Self>) {
        self.auto_fit = false;
        self.goal = self.goal.zoomed(factor, at);
        if tokens(cx).reduce_motion {
            self.view = self.goal;
        }
        cx.notify();
    }

    /// Show every visible node.
    pub fn fit(&mut self, cx: &mut Context<Self>) {
        self.auto_fit = true;
        self.refit();
        if tokens(cx).reduce_motion {
            self.view = self.goal;
        }
        cx.notify();
    }

    /// Centre on node `i` (zoomed in at least to `min_zoom`).
    pub fn focus_node(&mut self, i: usize, min_zoom: f32, cx: &mut Context<Self>) {
        if i >= self.pos.len() {
            return;
        }
        self.auto_fit = false;
        let k = self.goal.k.max(min_zoom).min(MAX_ZOOM);
        self.goal = View::centred(self.pos[i], k, self.size[0], self.size[1], self.inset);
        if tokens(cx).reduce_motion {
            self.view = self.goal;
        }
        cx.notify();
    }

    /// Centre on several nodes at once (search results).
    pub fn focus_nodes(&mut self, ids: &[usize], cx: &mut Context<Self>) {
        let pts: Vec<usize> = ids.iter().copied().filter(|&i| i < self.pos.len()).collect();
        if pts.is_empty() {
            return;
        }
        if pts.len() == 1 {
            self.focus_node(pts[0], 1.4, cx);
            return;
        }
        self.auto_fit = false;
        self.goal = self.fit_view(pts.into_iter());
        if tokens(cx).reduce_motion {
            self.view = self.goal;
        }
        cx.notify();
    }

    /// Make sure node `i` is inside the free area (used when a panel opens over the graph).
    pub fn reveal(&mut self, i: usize, right_inset: f32, cx: &mut Context<Self>) {
        let Some(p) = self.pos.get(i) else { return };
        let s = self.goal.to_screen(*p);
        let limit = self.size[0] - right_inset - 40.;
        if s[0] > limit {
            self.auto_fit = false;
            self.goal.x -= s[0] - limit;
            if tokens(cx).reduce_motion {
                self.view = self.goal;
            }
            cx.notify();
        }
    }

    /// A pulse ring on node `i`.
    pub fn pulse_node(&mut self, i: usize, cx: &mut Context<Self>) {
        if let Some(p) = self.pulse.get_mut(i) {
            *p = 1.;
            cx.notify();
        }
    }

    fn fit_view(&self, ids: impl Iterator<Item = usize>) -> View {
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        let mut any = false;
        for i in ids {
            let (p, r) = (self.pos[i], self.scene.nodes[i].radius);
            x0 = x0.min(p[0] - r);
            x1 = x1.max(p[0] + r);
            y0 = y0.min(p[1] - r);
            y1 = y1.max(p[1] + r);
            any = true;
        }
        if !any || self.size[0] < 2. {
            return self.goal;
        }
        let (margin, max_k) = if self.mode == Mode::Full { (50., 1.6) } else { (34., 1.5) };
        View::fit([x0, y0, x1, y1], self.size[0], self.size[1], self.inset, margin, max_k)
    }

    fn refit(&mut self) {
        let ids: Vec<usize> = (0..self.pos.len()).filter(|&i| self.on[i]).collect();
        self.goal = self.fit_view(ids.into_iter());
    }

    // ------------------------------------------------------------------ hover and fades

    fn rebuild_hover_set(&mut self) {
        self.hover_set = self.hover.map(|h| {
            let mut s = vec![false; self.scene.nodes.len()];
            s[h] = true;
            for &j in &self.adj_link[h] {
                s[j as usize] = true;
            }
            if self.hier_on {
                for &j in &self.adj_hier[h] {
                    s[j as usize] = true;
                }
            }
            s
        });
    }

    /// Where every node's fade should go: hidden, dimmed, or full.
    fn retarget(&mut self, snap: bool) {
        for i in 0..self.scene.nodes.len() {
            self.target[i] = if !self.on[i] {
                0.
            } else if let Some(hs) = &self.hover_set {
                if hs[i] { 1. } else { 0.13 }
            } else if let Some(ms) = &self.matches {
                if ms[i] { 1. } else { 0.12 }
            } else {
                1.
            };
            if snap {
                self.fade[i] = self.target[i];
            }
        }
    }

    fn change_hover(&mut self, h: Option<usize>, cx: &mut Context<Self>) {
        if self.hover == h {
            return;
        }
        self.hover = h;
        self.rebuild_hover_set();
        self.retarget(tokens(cx).reduce_motion);
        cx.emit(CanvasEvent::Hover(h));
        cx.notify();
    }

    fn hit(&self, p: [f32; 2]) -> Option<usize> {
        if !self.ready {
            return None;
        }
        for i in (0..self.pos.len()).rev() {
            if !self.on[i] || self.fade[i] < 0.3 {
                continue;
            }
            let s = self.view.to_screen(self.pos[i]);
            let r = self.scene.nodes[i].radius * self.view.k + 4.;
            let (dx, dy) = (s[0] - p[0], s[1] - p[1]);
            if dx * dx + dy * dy <= r * r {
                return Some(i);
            }
        }
        None
    }

    // ------------------------------------------------------------------ input

    fn rel(&self, origin: Point<Pixels>, p: Point<Pixels>) -> [f32; 2] {
        [f32::from(p.x - origin.x), f32::from(p.y - origin.y)]
    }

    fn mouse_down(&mut self, ev: &MouseDownEvent, origin: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let p = self.rel(origin, ev.position);
        match ev.button {
            MouseButton::Left => {
                window.focus(&self.focus, cx);
                match self.hit(p) {
                    Some(n) => self.drag = Some(Drag { node: n, start: p, moved: false, clicks: ev.click_count }),
                    None => self.pan = Some(Pan { start: p, view: self.view, moved: false }),
                }
            }
            MouseButton::Right => {
                if let Some(n) = self.hit(p)
                    && self.pinned[n]
                {
                    self.pinned[n] = false;
                    if let Some(r) = &self.runner {
                        r.send(Cmd::Unpin(n));
                    }
                    self.settled = false;
                    cx.notify();
                }
            }
            _ => {}
        }
    }

    fn mouse_move(&mut self, ev: &MouseMoveEvent, origin: Point<Pixels>, over: bool, cx: &mut Context<Self>) {
        let p = self.rel(origin, ev.position);
        if self.drag.is_some() || self.pan.is_some() {
            if ev.pressed_button != Some(MouseButton::Left) {
                self.finish_press(cx);
                return;
            }
            if let Some(d) = &mut self.drag {
                if !d.moved && ((p[0] - d.start[0]).powi(2) + (p[1] - d.start[1]).powi(2)).sqrt() < 4. {
                    return;
                }
                d.moved = true;
                let n = d.node;
                let w = self.view.to_world(p);
                self.pos[n] = w;
                self.pinned[n] = true;
                self.settled = false;
                if let Some(r) = &self.runner {
                    r.send(Cmd::Pin(n, w));
                }
                if self.hover != Some(n) {
                    self.change_hover(Some(n), cx);
                }
                cx.notify();
            } else if let Some(pan) = &mut self.pan {
                pan.moved = true;
                self.auto_fit = false;
                self.view.x = pan.view.x + p[0] - pan.start[0];
                self.view.y = pan.view.y + p[1] - pan.start[1];
                self.goal = self.view;
                cx.notify();
            }
            return;
        }
        let h = if over { self.hit(p) } else { None };
        self.change_hover(h, cx);
    }

    /// The button went up (or was lost): a press without a drag is a click.
    fn finish_press(&mut self, cx: &mut Context<Self>) {
        if let Some(d) = self.drag.take() {
            if !d.moved && !folio_ui::touch::cancelled() {
                self.pulse[d.node] = 1.;
                if d.clicks >= 2 {
                    cx.emit(CanvasEvent::DoubleClick(d.node));
                } else {
                    cx.emit(CanvasEvent::Click(d.node));
                }
            }
            cx.notify();
        }
        if let Some(p) = self.pan.take()
            && !p.moved
            && !folio_ui::touch::cancelled()
        {
            cx.emit(CanvasEvent::Background);
        }
    }

    fn wheel(&mut self, ev: &ScrollEvent, origin: Point<Pixels>, cx: &mut Context<Self>) {
        let dy = f32::from(ev.delta.pixel_delta(px(120.)).y);
        if dy == 0. {
            return;
        }
        let at = self.rel(origin, ev.position);
        let f = (dy * 0.0016).exp();
        self.zoom_at(f, at, cx);
    }

    fn key_down(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        match ev.keystroke.key.as_str() {
            "escape" => cx.emit(CanvasEvent::Escape),
            "enter" => cx.emit(CanvasEvent::Enter),
            "+" | "=" => self.zoom_by(1.4, cx),
            "-" => self.zoom_by(1. / 1.4, cx),
            "0" => self.fit(cx),
            _ => {}
        }
    }

    // ------------------------------------------------------------------ one frame

    /// Pull the newest layout, step the little animations, and report whether another frame is needed.
    fn advance(&mut self, now: Instant, reduce: bool, cx: &mut Context<Self>) -> bool {
        let dt = self.last_paint.map_or(16., |t| now.duration_since(t).as_secs_f32() * 1000.).clamp(0., 64.);
        self.last_paint = Some(now);
        let mut busy = false;
        if let Some(r) = &self.runner
            && let Some((settled, steps, compute)) = r.take(&mut self.seen, &mut self.pos)
        {
            self.stats.steps = steps;
            self.stats.compute = compute;
            if !self.ready {
                self.ready = true;
                self.stats.first_frame = Some(self.started.elapsed());
                self.refit();
                self.view = self.goal;
                crate::trace!(
                    "graph: first layout frame after {:.0} ms ({} nodes)",
                    self.started.elapsed().as_secs_f64() * 1e3,
                    self.scene.nodes.len()
                );
                cx.emit(CanvasEvent::Hover(self.hover));
            }
            if settled && !self.settled {
                self.stats.settled_after = Some(self.started.elapsed());
                crate::trace!(
                    "graph: settled after {:.0} ms wall, {} steps, {:.0} ms of layout CPU",
                    self.started.elapsed().as_secs_f64() * 1e3,
                    steps,
                    compute.as_secs_f64() * 1e3
                );
            }
            self.settled = settled;
            if self.auto_fit {
                self.refit();
            }
        }
        if !self.settled {
            busy = true;
        }
        if reduce {
            self.view = self.goal;
            self.fade.clone_from(&self.target);
            for g in &mut self.grow {
                *g = 1.;
            }
            for p in &mut self.pulse {
                *p = 0.;
            }
            return busy && !self.settled;
        }
        let fv = 1. - (-dt / 80.).exp();
        let fa = 1. - (-dt / 85.).exp();
        for (v, g) in [(&mut self.view.x, self.goal.x), (&mut self.view.y, self.goal.y), (&mut self.view.k, self.goal.k)] {
            let d = g - *v;
            if d.abs() > 0.05 {
                *v += d * fv;
                busy = true;
            } else {
                *v = g;
            }
        }
        for i in 0..self.fade.len() {
            let d = self.target[i] - self.fade[i];
            if d.abs() > 0.01 {
                self.fade[i] += d * fa;
                busy = true;
            } else {
                self.fade[i] = self.target[i];
            }
            let th = if self.hover == Some(i) { 1.18 } else { 1. };
            let dh = th - self.grow[i];
            if dh.abs() > 0.004 {
                self.grow[i] += dh * fa * 1.4;
                busy = true;
            } else {
                self.grow[i] = th;
            }
            if self.pulse[i] > 0. {
                self.pulse[i] = (self.pulse[i] - dt / 420.).max(0.);
                busy = true;
            }
        }
        busy
    }

    fn paint_all(&mut self, bounds: Bounds<Pixels>, hitbox: &Hitbox, window: &mut Window, cx: &mut Context<Self>) {
        let t0 = Instant::now();
        let (pal, reduce) = {
            let t = tokens(cx);
            (Pal::of(t), t.reduce_motion)
        };
        let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        if (w - self.size[0]).abs() > 0.5 || (h - self.size[1]).abs() > 0.5 {
            let first = self.size[0] < 2.;
            self.size = [w, h];
            if self.ready && (first || self.auto_fit) {
                self.refit();
                if first {
                    self.view = self.goal;
                }
            }
        }
        if self.label_theme != Some(pal.appearance) || self.labels.len() > 3000 {
            self.labels.clear();
            self.label_theme = Some(pal.appearance);
        }
        let busy = self.advance(t0, reduce, cx);
        let origin = bounds.origin;
        if self.dots {
            self.paint_dots(bounds, &pal, window);
        }
        if self.ready {
            self.paint_edges(origin, &pal, window);
            self.paint_nodes(origin, &pal, window);
            self.paint_labels(origin, &pal, window, cx);
        }
        window.set_cursor_style(
            if self.drag.as_ref().is_some_and(|d| d.moved) || self.pan.as_ref().is_some_and(|p| p.moved) {
                CursorStyle::ClosedHand
            } else if self.hover.is_some() {
                CursorStyle::PointingHand
            } else {
                CursorStyle::OpenHand
            },
            hitbox,
        );
        if busy || self.drag.is_some() {
            window.request_animation_frame();
        }
        let ms = t0.elapsed().as_secs_f32() * 1000.;
        self.frames += 1;
        if crate::trace::enabled() && (self.frames % 30 == 1) {
            crate::trace!(
                "graph paint #{}: {:.2} ms, size {:?}, view {:?}, ready {}, settled {}, fade0 {:?}, pos0 {:?}, busy {}",
                self.frames, ms, self.size, self.view, self.ready, self.settled, self.fade.first(), self.pos.first(), busy
            );
        }
        if self.paint_ms.len() >= 120 {
            self.paint_ms.remove(0);
        }
        self.paint_ms.push(ms);
    }

    fn paint_dots(&self, bounds: Bounds<Pixels>, pal: &Pal, window: &mut Window) {
        let step = if self.mode == Mode::Full { 26. } else { 22. };
        let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        let c = alpha(pal.faint, 0.26);
        let mut y = 0.;
        while y < h {
            let mut x = 0.;
            while x < w {
                let b = Bounds { origin: bounds.origin + point(px(x), px(y)), size: size(px(2.), px(2.)) };
                window.paint_quad(gpui::quad(b, px(1.), c, 0., gpui::transparent_black(), BorderStyle::Solid));
                x += step;
            }
            y += step;
        }
    }

    fn visible(&self, s: [f32; 2], margin: f32) -> bool {
        s[0] > -margin && s[0] < self.size[0] + margin && s[1] > -margin && s[1] < self.size[1] + margin
    }

    fn paint_edges(&mut self, origin: Point<Pixels>, pal: &Pal, window: &mut Window) {
        let k = self.view.k;
        let at = |p: [f32; 2]| -> [f32; 2] { self.view.to_screen(p) };
        // (kind, colour slot, alpha bucket) -> path. Kind 0: link, 1: folder, 2: highlighted.
        let mut batches: Vec<((u8, u8, u8), PathBuilder)> = Vec::new();
        let kw = k.powf(0.75).max(0.01);
        let hov = self.hover;
        for e in &self.scene.edges {
            let (a, b) = (e.a as usize, e.b as usize);
            if !self.on[a] || !self.on[b] || (e.hier && !self.hier_on) {
                continue;
            }
            let fade = self.fade[a].min(self.fade[b]);
            if fade < 0.03 {
                continue;
            }
            let (sa, sb) = (at(self.pos[a]), at(self.pos[b]));
            if (sa[0] < 0. && sb[0] < 0.)
                || (sa[1] < 0. && sb[1] < 0.)
                || (sa[0] > self.size[0] && sb[0] > self.size[0])
                || (sa[1] > self.size[1] && sb[1] > self.size[1])
            {
                continue;
            }
            let lit = hov.is_some_and(|h| h == a || h == b);
            let kind = if lit { 2 } else if e.hier { 1 } else { 0 };
            let slot = if e.hier { self.scene.nodes[a].colour as u8 } else { 0 };
            let mut al = fade;
            if !lit && self.hover_set.is_some() {
                al *= 0.5;
            }
            let bucket = ((al * 4.).round() as u8).clamp(1, 4);
            let key = (kind, slot, bucket);
            let ix = match batches.iter().position(|(k2, _)| *k2 == key) {
                Some(i) => i,
                None => {
                    let width = match kind {
                        2 => (if e.hier { 2.4 } else { 1.7 }) / kw,
                        1 => 2.2 / kw,
                        _ => 1. / kw,
                    };
                    let width = if kind == 1 { width.clamp(1.1, 3.4) } else { width.clamp(0.7, 2.4) };
                    batches.push((key, PathBuilder::stroke(px(width))));
                    batches.len() - 1
                }
            };
            let pb = &mut batches[ix].1;
            pb.move_to(point(origin.x + px(sa[0]), origin.y + px(sa[1])));
            pb.line_to(point(origin.x + px(sb[0]), origin.y + px(sb[1])));
        }
        // Folder edges and links first, the highlighted ones on top.
        batches.sort_by_key(|(k, _)| *k);
        for ((kind, slot, bucket), pb) in batches {
            let a = bucket as f32 / 4.;
            let colour = match kind {
                2 => alpha(pal.accent, 0.95 * a),
                1 => alpha(pal.sections[slot as usize], 0.5 * a),
                _ => alpha(pal.faint, 0.34 * a),
            };
            if let Ok(path) = pb.build() {
                window.paint_path(path, colour);
            }
        }
    }

    fn paint_nodes(&mut self, origin: Point<Pixels>, pal: &Pal, window: &mut Window) {
        let k = self.view.k;
        let quad = |window: &mut Window, c: [f32; 2], r: f32, fill: Option<Hsla>, ring: Option<(Hsla, f32)>| {
            let b = Bounds { origin: origin + point(px(c[0] - r), px(c[1] - r)), size: size(px(r * 2.), px(r * 2.)) };
            let (bw, bc) = ring.map_or((0., gpui::transparent_black()), |(c, w)| (w, c));
            window.paint_quad(gpui::quad(b, px(r), fill.unwrap_or_else(gpui::transparent_black), bw, bc, BorderStyle::Solid));
        };
        // Dimmed nodes first so the lit ones sit on top.
        for pass in 0..2 {
            for i in 0..self.pos.len() {
                if !self.on[i] && self.fade[i] < 0.02 {
                    continue;
                }
                let f = self.fade[i];
                if f < 0.02 || (pass == 0) != (f < 0.97) {
                    continue;
                }
                let s = self.view.to_screen(self.pos[i]);
                let node = &self.scene.nodes[i];
                let r = (node.radius * k * self.grow[i]).max(1.4);
                if !self.visible(s, r + 30.) {
                    continue;
                }
                let colour = alpha(pal.sections[node.colour.min(6)], f);
                if r < 2.6 {
                    quad(window, s, r, Some(colour), None);
                } else {
                    quad(window, s, r + 0.8, Some(colour), Some((alpha(pal.bg, f), 1.6)));
                }
                let is_centre = self.scene.centre == Some(i);
                if is_centre {
                    quad(window, s, r + 5., None, Some((alpha(pal.accent, f), 1.6)));
                }
                if self.matches.as_ref().is_some_and(|m| m[i]) {
                    quad(window, s, r + 4., None, Some((alpha(pal.accent, f), 2.)));
                }
                if self.selected == Some(i) {
                    quad(window, s, r + 4., None, Some((alpha(pal.accent, f), 2.)));
                }
                if self.hover == Some(i) {
                    quad(window, s, r + 3.4, None, Some((alpha(pal.strong, f), 2.)));
                }
                if self.pinned[i] && !is_centre && r >= 4. {
                    quad(window, s, (r * 0.28).max(1.4), Some(pal.bg), None);
                }
                if self.pulse[i] > 0. {
                    let q = 1. - self.pulse[i];
                    quad(window, s, r + q * 26., None, Some((alpha(pal.accent, self.pulse[i] * 0.8), 2.)));
                }
            }
        }
    }

    fn wants_label(&self, i: usize) -> bool {
        if self.fade[i] < 0.35 || !self.on[i] {
            return false;
        }
        if self.hover_set.as_ref().is_some_and(|s| s[i]) || self.matches.as_ref().is_some_and(|m| m[i]) {
            return true;
        }
        if self.selected == Some(i) {
            return true;
        }
        if self.mode == Mode::Local {
            return true;
        }
        if self.hover_set.is_some() || self.matches.is_some() {
            return false;
        }
        let k = self.view.k;
        let rr = self.scene.nodes[i].radius * k;
        rr >= 8.2 || (k > 1.7 && rr >= 5.2) || k > 2.6
    }

    fn paint_labels(&mut self, origin: Point<Pixels>, pal: &Pal, window: &mut Window, cx: &mut Context<Self>) {
        let k = self.view.k;
        let mut cand: Vec<(f32, usize)> = Vec::new();
        for i in 0..self.pos.len() {
            if !self.wants_label(i) {
                continue;
            }
            let s = self.view.to_screen(self.pos[i]);
            if !self.visible(s, 40.) {
                continue;
            }
            let hov = self.hover == Some(i);
            let pri = (if hov { 1e4 } else { 0. })
                + if self.hover_set.as_ref().is_some_and(|x| x[i]) { 500. } else { 0. }
                + if self.matches.as_ref().is_some_and(|x| x[i]) { 400. } else { 0. }
                + if self.scene.centre == Some(i) { 300. } else { 0. }
                + self.scene.nodes[i].radius
                + if self.scene.nodes[i].emphasis { 5. } else { 0. };
            cand.push((pri, i));
        }
        cand.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        let mut placed: Vec<[f32; 4]> = Vec::new();
        let mut base = window.text_style().font();
        base.family = tokens(cx).sans.clone();
        for (_, i) in cand.into_iter().take(LABEL_MAX * 3) {
            if placed.len() >= LABEL_MAX {
                break;
            }
            let node = &self.scene.nodes[i];
            let strong = self.hover == Some(i) || self.scene.centre == Some(i) || node.emphasis;
            let line = match self.labels.get(&(i, strong)) {
                Some(l) => l.clone(),
                None => {
                    let mut txt: String = node.title.chars().take(26).collect();
                    if node.title.chars().count() > 26 {
                        txt.pop();
                        txt.push('…');
                    }
                    let mut font = base.clone();
                    font.weight = if strong { gpui::FontWeight::SEMIBOLD } else { gpui::FontWeight::MEDIUM };
                    let run = gpui::TextRun {
                        len: txt.len(),
                        font,
                        color: if strong { pal.strong } else { pal.soft },
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    };
                    let l = window.text_system().shape_line(txt.into(), px(if strong { 12.5 } else { 11.5 }), &[run], None);
                    self.labels.insert((i, strong), l.clone());
                    l
                }
            };
            let s = self.view.to_screen(self.pos[i]);
            let lw = f32::from(line.width);
            let r = node.radius * k * self.grow[i];
            let (x, y) = (s[0] - lw / 2., s[1] + r + 3.);
            let bx = [x - 3., y - 1., x + lw + 3., y + 16.];
            let force = self.hover == Some(i)
                || self.hover_set.as_ref().is_some_and(|x| x[i])
                || self.matches.as_ref().is_some_and(|x| x[i])
                || self.scene.centre == Some(i)
                || self.selected == Some(i);
            if !force && placed.iter().any(|b| !(bx[2] < b[0] || bx[0] > b[2] || bx[3] < b[1] || bx[1] > b[3])) {
                continue;
            }
            placed.push(bx);
            let a = (self.fade[i] * 1.1).min(1.);
            let pill = Bounds { origin: origin + point(px(bx[0]), px(bx[1])), size: size(px(bx[2] - bx[0]), px(bx[3] - bx[1])) };
            window.paint_quad(gpui::quad(pill, px(5.), alpha(pal.bg, 0.78 * a), 0., gpui::transparent_black(), BorderStyle::Solid));
            let _ = line.paint(origin + point(px(x), px(y)), px(15.), gpui::TextAlign::Left, None, window, cx);
        }
    }
}

impl Render for GraphCanvas {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let me = cx.entity();
        let surface = canvas(
            move |bounds, window, _| (bounds, window.insert_hitbox(bounds, HitboxBehavior::Normal)),
            move |_, (bounds, hitbox), window, cx| {
                let origin = bounds.origin;
                let m = me.clone();
                let hb = hitbox.clone();
                m.update(cx, |this, cx| this.paint_all(bounds, &hb, window, cx));
                let (m, hb) = (me.clone(), hitbox.clone());
                window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, cx| {
                    if phase == gpui::DispatchPhase::Bubble && hb.is_hovered(window) {
                        m.update(cx, |this, cx| this.mouse_down(ev, origin, window, cx));
                    }
                });
                let (m, hb) = (me.clone(), hitbox.clone());
                window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
                    if phase == gpui::DispatchPhase::Bubble {
                        let over = hb.is_hovered(window);
                        m.update(cx, |this, cx| this.mouse_move(ev, origin, over, cx));
                    }
                });
                let m = me.clone();
                window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                    if phase == gpui::DispatchPhase::Bubble {
                        m.update(cx, |this, cx| this.finish_press(cx));
                    }
                });
                let (m, hb) = (me.clone(), hitbox.clone());
                window.on_mouse_event(move |ev: &gpui::PinchEvent, phase, window, cx| {
                    if phase == gpui::DispatchPhase::Bubble && hb.is_hovered(window) {
                        m.update(cx, |this, cx| {
                            let at = this.rel(origin, ev.position);
                            this.zoom_at(1. + ev.delta, at, cx);
                        });
                        cx.stop_propagation();
                    }
                });
                let (m, hb) = (me.clone(), hitbox.clone());
                window.on_mouse_event(move |ev: &ScrollEvent, phase, window, cx| {
                    if phase == gpui::DispatchPhase::Bubble && hb.is_hovered(window) {
                        m.update(cx, |this, cx| this.wheel(ev, origin, cx));
                        cx.stop_propagation();
                    }
                });
            },
        )
        .absolute()
        .size_full();
        div()
            .size_full()
            .relative()
            .overflow_hidden()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| this.key_down(ev, cx)))
            .child(surface)
            .child(folio_ui::touch::direct())
    }
}
