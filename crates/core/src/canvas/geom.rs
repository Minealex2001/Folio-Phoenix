//! Geometry of the canvas: rectangles, the camera, node outlines (rotated), connector paths and
//! the distances the hit tests use.

use super::{CanvasData, Edge, EdgeStyle, Node, NodeType, ShapeType, Side, Stroke};

/// Zoom limits (the old app's `InteractiveViewer`: 0.1 to 5).
pub const MIN_SCALE: f64 = 0.1;
pub const MAX_SCALE: f64 = 5.0;

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        Self { x, y, w, h }
    }
    /// The rectangle between two corners, in any order.
    pub fn from_points(a: (f64, f64), b: (f64, f64)) -> Self {
        Self::new(a.0.min(b.0), a.1.min(b.1), (a.0 - b.0).abs(), (a.1 - b.1).abs())
    }
    pub fn around(mut pts: impl Iterator<Item = (f64, f64)>) -> Option<Self> {
        let (x0, y0) = pts.next()?;
        let (mut a, mut b, mut c, mut d) = (x0, y0, x0, y0);
        for (x, y) in pts {
            a = a.min(x);
            b = b.min(y);
            c = c.max(x);
            d = d.max(y);
        }
        Some(Self::new(a, b, c - a, d - b))
    }
    pub fn right(&self) -> f64 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f64 {
        self.y + self.h
    }
    pub fn center(&self) -> (f64, f64) {
        (self.x + self.w / 2., self.y + self.h / 2.)
    }
    pub fn union(&self, o: &Rect) -> Rect {
        let (x, y) = (self.x.min(o.x), self.y.min(o.y));
        Rect::new(x, y, self.right().max(o.right()) - x, self.bottom().max(o.bottom()) - y)
    }
    pub fn inflate(&self, d: f64) -> Rect {
        Rect::new(self.x - d, self.y - d, self.w + 2. * d, self.h + 2. * d)
    }
    pub fn intersects(&self, o: &Rect) -> bool {
        self.x <= o.right() && o.x <= self.right() && self.y <= o.bottom() && o.y <= self.bottom()
    }
    pub fn contains(&self, p: (f64, f64)) -> bool {
        p.0 >= self.x && p.0 <= self.right() && p.1 >= self.y && p.1 <= self.bottom()
    }
    pub fn contains_rect(&self, o: &Rect) -> bool {
        o.x >= self.x && o.y >= self.y && o.right() <= self.right() && o.bottom() <= self.bottom()
    }
}

/// Where the canvas is looked at from: screen = (canvas + offset) * scale (the old app's
/// `viewportX`, `viewportY`, `viewportScale`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub x: f64,
    pub y: f64,
    pub scale: f64,
}

impl Default for Camera {
    fn default() -> Self {
        Self { x: 0., y: 0., scale: 1. }
    }
}

impl Camera {
    pub fn to_screen(&self, p: (f64, f64)) -> (f64, f64) {
        ((p.0 + self.x) * self.scale, (p.1 + self.y) * self.scale)
    }
    pub fn to_canvas(&self, s: (f64, f64)) -> (f64, f64) {
        (s.0 / self.scale - self.x, s.1 / self.scale - self.y)
    }
    /// The canvas area seen in a view of `w` × `h` screen pixels.
    pub fn visible(&self, w: f64, h: f64) -> Rect {
        let (x, y) = self.to_canvas((0., 0.));
        Rect::new(x, y, w / self.scale, h / self.scale)
    }
    /// Zoom by `factor` keeping the canvas point under screen point `at` where it is.
    pub fn zoom_at(&mut self, factor: f64, at: (f64, f64)) {
        let before = self.to_canvas(at);
        self.scale = (self.scale * factor).clamp(MIN_SCALE, MAX_SCALE);
        let after = self.to_canvas(at);
        self.x += after.0 - before.0;
        self.y += after.1 - before.1;
    }
    /// Move by a screen distance.
    pub fn pan(&mut self, dx: f64, dy: f64) {
        self.x += dx / self.scale;
        self.y += dy / self.scale;
    }
    /// The camera that shows `r` whole in a `w` × `h` view with `pad` screen pixels around it,
    /// never zooming in past `max_scale`.
    pub fn fit(r: &Rect, w: f64, h: f64, pad: f64, max_scale: f64) -> Camera {
        let sw = (w - 2. * pad).max(1.) / r.w.max(1.);
        let sh = (h - 2. * pad).max(1.) / r.h.max(1.);
        let scale = sw.min(sh).clamp(0.02, max_scale);
        let (cx, cy) = r.center();
        Camera { x: w / 2. / scale - cx, y: h / 2. / scale - cy, scale }
    }
}

fn rotate(p: (f64, f64), c: (f64, f64), a: f64) -> (f64, f64) {
    if a == 0. {
        return p;
    }
    let (s, co) = a.sin_cos();
    let (dx, dy) = (p.0 - c.0, p.1 - c.1);
    (c.0 + dx * co - dy * s, c.1 + dx * s + dy * co)
}

/// The outline of a node in canvas units, rotated: a polygon (ellipses are sampled).
pub fn node_outline(n: &Node) -> Vec<(f64, f64)> {
    let r = n.rect();
    let c = r.center();
    let pts: Vec<(f64, f64)> = match (&n.ty, &n.shape) {
        (NodeType::Shape, ShapeType::Ellipse) => (0..48)
            .map(|i| {
                let t = i as f64 / 48. * std::f64::consts::TAU;
                (c.0 + r.w / 2. * t.cos(), c.1 + r.h / 2. * t.sin())
            })
            .collect(),
        (NodeType::Shape, ShapeType::Diamond) => vec![(c.0, r.y), (r.right(), c.1), (c.0, r.bottom()), (r.x, c.1)],
        (NodeType::Shape, ShapeType::Triangle) => vec![(c.0, r.y), (r.right(), r.bottom()), (r.x, r.bottom())],
        _ => vec![(r.x, r.y), (r.right(), r.y), (r.right(), r.bottom()), (r.x, r.bottom())],
    };
    pts.into_iter().map(|p| rotate(p, c, n.rotation)).collect()
}

/// The four corners of a node's box, rotated (top-left, top-right, bottom-right, bottom-left).
pub fn node_corners(n: &Node) -> [(f64, f64); 4] {
    let r = n.rect();
    let c = r.center();
    [(r.x, r.y), (r.right(), r.y), (r.right(), r.bottom()), (r.x, r.bottom())].map(|p| rotate(p, c, n.rotation))
}

/// Axis-aligned box around a node (rotation included).
pub fn node_aabb(n: &Node) -> Rect {
    if n.rotation == 0. {
        return n.rect();
    }
    Rect::around(node_corners(n).into_iter()).unwrap_or_else(|| n.rect())
}

fn point_in_polygon(p: (f64, f64), poly: &[(f64, f64)]) -> bool {
    let mut inside = false;
    let mut j = poly.len().wrapping_sub(1);
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[j]);
        if (a.1 > p.1) != (b.1 > p.1) && p.0 < (b.0 - a.0) * (p.1 - a.1) / (b.1 - a.1) + a.0 {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// Is canvas point `p` on node `n`? (`slop`: extra canvas units around it.)
pub fn hit_node(n: &Node, p: (f64, f64), slop: f64) -> bool {
    if !n.visible {
        return false;
    }
    let c = n.rect().center();
    // Undo the rotation, then test against the unrotated box (grown by the slop).
    let q = rotate(p, c, -n.rotation);
    let r = n.rect().inflate(slop);
    if !r.contains(q) {
        return false;
    }
    match (&n.ty, &n.shape) {
        (NodeType::Shape, ShapeType::Rectangle) | (NodeType::Shape, ShapeType::Other(_)) => true,
        (NodeType::Shape, _) => {
            let mut m = n.clone();
            m.rotation = 0.;
            m.x -= slop;
            m.y -= slop;
            m.width += 2. * slop;
            m.height += 2. * slop;
            point_in_polygon(q, &node_outline(&m))
        }
        _ => true,
    }
}

/// Is canvas point `p` on the frame's border or its title strip (frames are picked by their edge
/// so what is inside them stays clickable)?
pub fn hit_frame_edge(n: &Node, p: (f64, f64), slop: f64) -> bool {
    let c = n.rect().center();
    let q = rotate(p, c, -n.rotation);
    let r = n.rect();
    let outer = r.inflate(slop);
    let inner = Rect::new(r.x + slop, r.y + slop, (r.w - 2. * slop).max(0.), (r.h - 2. * slop).max(0.));
    let title = Rect::new(r.x, r.y - 30., r.w.min(240.), 30.);
    (outer.contains(q) && !inner.contains(q)) || title.contains(q)
}

/// Distance from `p` to segment `a`-`b`.
pub fn dist_to_segment(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let (abx, aby) = (b.0 - a.0, b.1 - a.1);
    let l2 = abx * abx + aby * aby;
    let t = if l2 < 1e-12 { 0. } else { (((p.0 - a.0) * abx + (p.1 - a.1) * aby) / l2).clamp(0., 1.) };
    let (x, y) = (a.0 + abx * t, a.1 + aby * t);
    ((p.0 - x).powi(2) + (p.1 - y).powi(2)).sqrt()
}

/// Distance from `p` to a polyline.
pub fn dist_to_polyline(p: (f64, f64), pts: &[(f64, f64)]) -> f64 {
    match pts.len() {
        0 => f64::INFINITY,
        1 => ((p.0 - pts[0].0).powi(2) + (p.1 - pts[0].1).powi(2)).sqrt(),
        _ => pts.windows(2).map(|w| dist_to_segment(p, w[0], w[1])).fold(f64::INFINITY, f64::min),
    }
}

/// Does a stroke pass within `r` of point `p`? (the old app's eraser test).
pub fn stroke_near(s: &Stroke, p: (f64, f64), r: f64) -> bool {
    if let Some(b) = s.bounds()
        && !b.inflate(r).contains(p)
    {
        return false;
    }
    let pts: Vec<(f64, f64)> = s.points.iter().map(|q| (q.x, q.y)).collect();
    dist_to_polyline(p, &pts) < r
}

/// The point where the line from the centre of `n` towards `target` leaves its outline. The old
/// app stopped at the box; following the outline keeps arrows on diamonds, ellipses, triangles and
/// rotated nodes touching the shape (for an unrotated box it is the same point).
pub fn edge_anchor(n: &Node, target: (f64, f64)) -> (f64, f64) {
    let r = n.rect();
    let (cx, cy) = r.center();
    let (dx, dy) = (target.0 - cx, target.1 - cy);
    if dx == 0. && dy == 0. {
        return (cx, cy);
    }
    let poly = node_outline(n);
    let mut best: Option<f64> = None;
    for i in 0..poly.len() {
        let (p, q) = (poly[i], poly[(i + 1) % poly.len()]);
        let (ex, ey) = (q.0 - p.0, q.1 - p.1);
        let den = dx * ey - dy * ex;
        if den.abs() < 1e-12 {
            continue;
        }
        let (wx, wy) = (p.0 - cx, p.1 - cy);
        let t = (wx * ey - wy * ex) / den;
        let u = (wx * dy - wy * dx) / den;
        if t > 0. && (-1e-9..=1. + 1e-9).contains(&u) {
            best = Some(best.map_or(t, |b: f64| b.min(t)));
        }
    }
    let k = best.unwrap_or_else(|| {
        let sx = (r.w / 2.) / dx.abs().max(1e-9);
        let sy = (r.h / 2.) / dy.abs().max(1e-9);
        sx.min(sy)
    });
    (cx + dx * k, cy + dy * k)
}

/// The middle of a side of a node (rotation included): where a connector attached to that side
/// starts or ends.
pub fn side_point(n: &Node, side: Side) -> (f64, f64) {
    let r = n.rect();
    let c = r.center();
    let (nx, ny) = side.normal();
    rotate((c.0 + nx * r.w / 2., c.1 + ny * r.h / 2.), c, n.rotation)
}

/// The side's outward direction, rotation included.
pub fn side_normal(n: &Node, side: Side) -> (f64, f64) {
    let (nx, ny) = side.normal();
    rotate((nx, ny), (0., 0.), n.rotation)
}

/// The side of `n` whose middle is nearest to `p` (a connector dropped on a card attaches there).
pub fn nearest_side(n: &Node, p: (f64, f64)) -> Side {
    let d = |s: Side| {
        let q = side_point(n, s);
        (q.0 - p.0).powi(2) + (q.1 - p.1).powi(2)
    };
    Side::ALL.into_iter().min_by(|a, b| d(*a).total_cmp(&d(*b))).unwrap_or(Side::Right)
}

/// The side of `n` that faces `p` best (a connector with only one side given: the other end picks
/// the side looking at the first, as Obsidian does).
pub fn facing_side(n: &Node, p: (f64, f64)) -> Side {
    let c = n.rect().center();
    let (dx, dy) = (p.0 - c.0, p.1 - c.1);
    let local = rotate((dx, dy), (0., 0.), -n.rotation);
    let (w, h) = (n.width.max(1.), n.height.max(1.));
    if (local.0 / w).abs() >= (local.1 / h).abs() {
        if local.0 >= 0. { Side::Right } else { Side::Left }
    } else if local.1 >= 0. {
        Side::Bottom
    } else {
        Side::Top
    }
}

/// A connector's path in canvas units.
#[derive(Clone, Debug, PartialEq)]
pub enum EdgePath {
    Line { a: (f64, f64), b: (f64, f64) },
    Quad { a: (f64, f64), c: (f64, f64), b: (f64, f64) },
    Cubic { a: (f64, f64), c1: (f64, f64), c2: (f64, f64), b: (f64, f64) },
}

impl EdgePath {
    /// The path between two nodes, as the old app drew it; a connector attached to sides
    /// (`fromSide`/`toSide`) leaves and arrives square to them, curving like Obsidian's.
    pub fn between(e: &Edge, from: &Node, to: &Node) -> EdgePath {
        let (fs, ts) = (e.from_side(), e.to_side());
        if fs.is_some() || ts.is_some() {
            let fs = fs.unwrap_or_else(|| facing_side(from, to.rect().center()));
            let ts = ts.unwrap_or_else(|| facing_side(to, from.rect().center()));
            return Self::sides(e, side_point(from, fs), side_normal(from, fs), side_point(to, ts), side_normal(to, ts));
        }
        let a = edge_anchor(from, to.rect().center());
        let b = edge_anchor(to, from.rect().center());
        let mid = ((a.0 + b.0) / 2., (a.1 + b.1) / 2.);
        match e.style {
            EdgeStyle::Curve => EdgePath::Quad { a, c: (mid.0, mid.1 - 60.), b },
            EdgeStyle::Bezier => {
                let c1 = match (e.cp1x, e.cp1y) {
                    (Some(x), Some(y)) => (x, y),
                    _ => (mid.0 - 80., mid.1 - 40.),
                };
                let c2 = match (e.cp2x, e.cp2y) {
                    (Some(x), Some(y)) => (x, y),
                    _ => (mid.0 + 80., mid.1 + 40.),
                };
                EdgePath::Cubic { a, c1, c2, b }
            }
            _ => EdgePath::Line { a, b },
        }
    }
    /// A connector from point `a` leaving along `na` to point `b` arriving along `nb` (normals out
    /// of the cards; `nb` = `None` while it is being pulled).
    pub fn sides(e: &Edge, a: (f64, f64), na: (f64, f64), b: (f64, f64), nb: (f64, f64)) -> EdgePath {
        match e.style {
            EdgeStyle::Straight => EdgePath::Line { a, b },
            EdgeStyle::Bezier if e.cp1x.is_some() && e.cp2x.is_some() => EdgePath::Cubic {
                a,
                c1: (e.cp1x.unwrap_or(a.0), e.cp1y.unwrap_or(a.1)),
                c2: (e.cp2x.unwrap_or(b.0), e.cp2y.unwrap_or(b.1)),
                b,
            },
            _ => Self::pulled(a, na, b, Some(nb)),
        }
    }

    /// The curve of a side connector (the mockup's: control points a fraction of the distance out
    /// along each side's normal).
    pub fn pulled(a: (f64, f64), na: (f64, f64), b: (f64, f64), nb: Option<(f64, f64)>) -> EdgePath {
        let d = (((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt() * 0.4).max(40.);
        let c1 = (a.0 + na.0 * d, a.1 + na.1 * d);
        let c2 = nb.map_or(b, |n| (b.0 + n.0 * d, b.1 + n.1 * d));
        EdgePath::Cubic { a, c1, c2, b }
    }

    /// The same path run backwards (the arrowhead at the start).
    pub fn reversed(&self) -> EdgePath {
        match *self {
            EdgePath::Line { a, b } => EdgePath::Line { a: b, b: a },
            EdgePath::Quad { a, c, b } => EdgePath::Quad { a: b, c, b: a },
            EdgePath::Cubic { a, c1, c2, b } => EdgePath::Cubic { a: b, c1: c2, c2: c1, b: a },
        }
    }

    pub fn start(&self) -> (f64, f64) {
        match self {
            EdgePath::Line { a, .. } | EdgePath::Quad { a, .. } | EdgePath::Cubic { a, .. } => *a,
        }
    }
    pub fn end(&self) -> (f64, f64) {
        match self {
            EdgePath::Line { b, .. } | EdgePath::Quad { b, .. } | EdgePath::Cubic { b, .. } => *b,
        }
    }
    /// Point at `t` in 0..=1.
    pub fn at(&self, t: f64) -> (f64, f64) {
        let u = 1. - t;
        match *self {
            EdgePath::Line { a, b } => (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t),
            EdgePath::Quad { a, c, b } => (u * u * a.0 + 2. * u * t * c.0 + t * t * b.0, u * u * a.1 + 2. * u * t * c.1 + t * t * b.1),
            EdgePath::Cubic { a, c1, c2, b } => (
                u * u * u * a.0 + 3. * u * u * t * c1.0 + 3. * u * t * t * c2.0 + t * t * t * b.0,
                u * u * u * a.1 + 3. * u * u * t * c1.1 + 3. * u * t * t * c2.1 + t * t * t * b.1,
            ),
        }
    }
    /// The path as a polyline (`n` segments for curves).
    pub fn sample(&self, n: usize) -> Vec<(f64, f64)> {
        match self {
            EdgePath::Line { a, b } => vec![*a, *b],
            _ => (0..=n).map(|i| self.at(i as f64 / n as f64)).collect(),
        }
    }
    /// Direction the path arrives at its end with (for the arrowhead), normalised.
    pub fn tip_dir(&self) -> (f64, f64) {
        let b = self.end();
        let from = match *self {
            EdgePath::Line { a, .. } => a,
            EdgePath::Quad { c, .. } => c,
            EdgePath::Cubic { c2, .. } => c2,
        };
        let (dx, dy) = (b.0 - from.0, b.1 - from.1);
        let l = (dx * dx + dy * dy).sqrt();
        if l < 1e-6 { (1., 0.) } else { (dx / l, dy / l) }
    }
    /// The middle of the path by length (where the label goes).
    pub fn midpoint(&self) -> (f64, f64) {
        let pts = self.sample(32);
        let lens: Vec<f64> = pts.windows(2).map(|w| ((w[1].0 - w[0].0).powi(2) + (w[1].1 - w[0].1).powi(2)).sqrt()).collect();
        let total: f64 = lens.iter().sum();
        let mut left = total / 2.;
        for (i, l) in lens.iter().enumerate() {
            if left <= *l && *l > 0. {
                let k = left / l;
                return (pts[i].0 + (pts[i + 1].0 - pts[i].0) * k, pts[i].1 + (pts[i + 1].1 - pts[i].1) * k);
            }
            left -= l;
        }
        self.at(0.5)
    }
    /// The arrowhead triangle (tip, two back corners), `size` long (old app: 10, ±0.4 rad).
    pub fn arrowhead(&self, size: f64) -> [(f64, f64); 3] {
        let b = self.end();
        let (dx, dy) = self.tip_dir();
        let ang = dy.atan2(dx);
        let p = |da: f64| (b.0 - size * (ang + da).cos(), b.1 - size * (ang + da).sin());
        [b, p(-0.4), p(0.4)]
    }
}

/// Every connector whose two ends exist and are visible, with its path.
pub fn edge_paths(d: &CanvasData) -> Vec<(usize, EdgePath)> {
    let by: std::collections::HashMap<&str, &Node> = d.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
    d.edges
        .iter()
        .enumerate()
        .filter_map(|(i, e)| {
            let (a, b) = (by.get(e.from_node_id.as_str())?, by.get(e.to_node_id.as_str())?);
            (a.visible && b.visible).then(|| (i, EdgePath::between(e, a, b)))
        })
        .collect()
}

/// Canvas point `p` in the node's own, unrotated frame (what a hit test inside the node needs).
pub fn local_point(n: &Node, p: (f64, f64)) -> (f64, f64) {
    rotate(p, n.rect().center(), -n.rotation)
}

/// Side of the check box of an embedded to-do block, canvas units.
pub const TODO_BOX: f64 = 16.;

/// Is `n` an embedded to-do block (it shows a check box)? The old app's type is `todo`; `task`
/// is the new app's.
pub fn is_todo(n: &Node) -> bool {
    n.ty == NodeType::FolioBlock && matches!(n.folio_block_type.as_deref(), Some("todo" | "task"))
}

/// The check box of an embedded to-do block, in the node's unrotated frame (top left, inside the
/// padding, like the old app's).
pub fn todo_box(n: &Node) -> Option<Rect> {
    is_todo(n).then(|| Rect::new(n.x + super::svg::PAD, n.y + super::svg::PAD, TODO_BOX, TODO_BOX))
}

/// Does a click at canvas point `p` land on the node's check box? (`slop`: extra room around it.)
pub fn hit_todo_box(n: &Node, p: (f64, f64), slop: f64) -> bool {
    n.visible && todo_box(n).is_some_and(|b| b.inflate(slop).contains(local_point(n, p)))
}
