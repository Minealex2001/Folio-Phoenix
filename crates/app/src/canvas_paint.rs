//! Drawing a canvas with GPUI: the grid, frames, strokes, connectors, nodes (rotated outlines,
//! wrapped text, pictures) and the selection. Shared by the block's preview and the full-screen
//! editor. Only what is inside the view is drawn (culling), so hundreds of nodes and strokes stay
//! smooth; text too small to read is not shaped.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

use folio_core::canvas::{self as cv, Camera, CanvasData, EdgePath, Node, NodeType, Rect, ShapeType, StrokeKind};
use folio_ui::Tokens;
use gpui::{
    App, BorderStyle, Bounds, Corners, FontWeight, Hsla, LineCap, LineJoin, PathBuilder, PathStyle, Pixels, Point, StrokeOptions, TextAlign, TextRun,
    Window, point, px, size,
};

/// Node text size and line height, canvas units (the SVG export uses the same).
pub const FONT: f32 = 14.;
pub const LINE: f32 = 19.;
pub const PAD: f32 = 10.;

/// Colours of the canvas, from the theme.
#[derive(Clone)]
pub struct Pal {
    pub bg: Hsla,
    pub grid: Hsla,
    pub node_fill: Hsla,
    pub node_border: Hsla,
    pub text: Hsla,
    pub muted: Hsla,
    pub faint: Hsla,
    pub accent: Hsla,
    pub edge: Hsla,
    pub frame: Hsla,
    pub highlight: Hsla,
    pub danger: Hsla,
    /// Marks drawn on the accent (the tick of a done to-do block).
    pub on_accent: Hsla,
    pub dark: bool,
    pub font: gpui::SharedString,
}

impl Pal {
    pub fn of(t: &Tokens) -> Self {
        let dark = matches!(t.appearance, folio_ui::Appearance::Dark);
        Self {
            bg: t.bg_content,
            grid: alpha(t.text_faint, if dark { 0.16 } else { 0.22 }),
            node_fill: t.surface_raised,
            node_border: t.border_strong,
            text: t.text,
            muted: t.text_muted,
            faint: t.text_faint,
            accent: t.accent,
            edge: t.text_muted,
            frame: t.border_strong,
            highlight: t.warning,
            danger: t.danger,
            on_accent: t.on_accent,
            dark,
            font: t.sans.clone(),
        }
    }
}

pub fn alpha(c: Hsla, a: f32) -> Hsla {
    Hsla { a: c.a * a, ..c }
}

/// A stored colour (`#RRGGBB`/`#AARRGGBB`) as GPUI's.
pub fn hex(c: &str) -> Option<Hsla> {
    let (r, g, b, a) = cv::parse_hex(c)?;
    Some(gpui::Rgba { r, g, b, a }.into())
}

/// `#RRGGBB` of a theme colour (what a swatch stores).
pub fn to_hex(c: Hsla) -> String {
    let r: gpui::Rgba = c.into();
    cv::to_hex(r.r, r.g, r.b)
}

/// An ink as it is shown: black ink turns into the text colour on a dark canvas and white ink on
/// a light one, so the old app's black strokes stay visible in both themes.
pub fn ink(c: &str, pal: &Pal) -> Hsla {
    let Some((r, g, b, a)) = cv::parse_hex(c) else { return pal.text };
    let l = cv::luminance(r, g, b);
    if (pal.dark && l < 0.03) || (!pal.dark && l > 0.92) {
        return alpha(pal.text, a);
    }
    gpui::Rgba { r, g, b, a }.into()
}

/// Fill and text colour of a node.
pub fn node_colors(n: &Node, pal: &Pal) -> (Hsla, Hsla) {
    match n.color.as_deref().and_then(cv::parse_hex) {
        Some((r, g, b, a)) => {
            let fill: Hsla = gpui::Rgba { r, g, b, a }.into();
            let text = if a < 0.12 {
                pal.text
            } else if cv::dark_text_on(r, g, b, a) {
                gpui::rgb(0x1F2420).into()
            } else {
                gpui::white()
            };
            (fill, text)
        }
        None => (pal.node_fill, pal.text),
    }
}

/// What to draw.
pub struct Scene<'a> {
    pub data: &'a CanvasData,
    pub cam: Camera,
    pub sel: &'a [String],
    pub sel_edge: Option<&'a str>,
    /// Search matches (outlined).
    pub hits: &'a [String],
    /// The match the search is on.
    pub hit: Option<&'a str>,
    /// Strokes the eraser is passing over (drawn faded).
    pub fading: &'a HashSet<String>,
    /// The node whose text is being edited (its text is drawn by the editor).
    pub editing: Option<&'a str>,
    pub images: &'a HashMap<String, Arc<gpui::Image>>,
    pub stroke_bounds: &'a [Option<Rect>],
    pub grid: bool,
    /// Nodes that just appeared, and when (they grow in).
    pub born: &'a HashMap<String, Instant>,
    /// 0..1 progress of the selection's appearance.
    pub sel_t: f32,
    pub reduce_motion: bool,
    /// Draw the handles (full-screen editor only).
    pub handles: bool,
    /// Selected strokes (outlined).
    pub sel_strokes: &'a [String],
    /// Pictures of turned nodes (`None`: their text is drawn level).
    pub raster: Option<&'a std::cell::RefCell<crate::canvas_raster::RasterCache>>,
    /// Pictures that are not loaded stay a still placeholder (the history's preview loads none).
    pub still_images: bool,
}

/// Length of the small appearance animations, ms.
pub const APPEAR_MS: f32 = 180.;

fn sp(cam: &Camera, origin: Point<Pixels>, p: (f64, f64)) -> Point<Pixels> {
    let (x, y) = cam.to_screen(p);
    point(origin.x + px(x as f32), origin.y + px(y as f32))
}

fn fill_poly(window: &mut Window, pts: &[Point<Pixels>], c: Hsla) {
    if pts.len() < 3 || c.a <= 0. {
        return;
    }
    let mut pb = PathBuilder::fill();
    pb.add_polygon(pts, true);
    if let Ok(p) = pb.build() {
        window.paint_path(p, c);
    }
}

fn stroke_poly(window: &mut Window, pts: &[Point<Pixels>], closed: bool, w: f32, c: Hsla) {
    if pts.len() < 2 || c.a <= 0. {
        return;
    }
    let mut pb = PathBuilder::stroke(px(w)).with_style(PathStyle::Stroke(StrokeOptions { line_width: w, line_cap: LineCap::Round, line_join: LineJoin::Round, miter_limit: 4. }));
    pb.add_polygon(pts, closed);
    if let Ok(p) = pb.build() {
        window.paint_path(p, c);
    }
}

fn dashed_rect(window: &mut Window, b: Bounds<Pixels>, c: Hsla, w: f32) {
    let pts = [b.origin, b.top_right(), b.bottom_right(), b.bottom_left()];
    let mut pb = PathBuilder::stroke(px(w)).dash_array(&[px(6.), px(4.)]);
    pb.add_polygon(&pts, true);
    if let Ok(p) = pb.build() {
        window.paint_path(p, c);
    }
}

/// Paint `s` into `bounds`. Returns whether another frame is wanted (an animation runs).
pub fn paint_scene(s: &Scene, bounds: Bounds<Pixels>, pal: &Pal, window: &mut Window, cx: &mut App) -> bool {
    let origin = bounds.origin;
    let (w, h) = (f32::from(bounds.size.width) as f64, f32::from(bounds.size.height) as f64);
    let k = s.cam.scale as f32;
    let view = s.cam.visible(w, h).inflate(40. / s.cam.scale);
    let mut busy = false;
    let now = Instant::now();

    window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
        if s.grid {
            paint_grid(s, bounds, pal, window);
        }
        let d = s.data;
        let visible = |n: &Node| n.visible && view.intersects(&cv_aabb(n));
        // Frames, behind everything.
        for n in d.nodes.iter().filter(|n| n.ty == NodeType::Frame && visible(n)) {
            paint_frame(s, n, origin, pal, window, cx);
        }
        // Strokes.
        for (i, st) in d.strokes.iter().enumerate() {
            if st.points.is_empty() || s.stroke_bounds.get(i).copied().flatten().is_some_and(|b| !view.intersects(&b)) {
                continue;
            }
            let mut c = ink(&st.color, pal);
            if st.kind == StrokeKind::Highlighter {
                c = alpha(c, 0.35);
            }
            if s.fading.contains(&st.id) {
                c = alpha(c, 0.25);
            }
            // Points closer than about a pixel on screen add nothing (zoomed out, most of them).
            let mut pts: Vec<Point<Pixels>> = Vec::with_capacity(st.points.len());
            for (j, p) in st.points.iter().enumerate() {
                let q = sp(&s.cam, origin, (p.x, p.y));
                let last = j + 1 == st.points.len();
                if pts.last().is_none_or(|l: &Point<Pixels>| last || f32::from((q.x - l.x).abs() + (q.y - l.y).abs()) >= 1.5) {
                    pts.push(q);
                }
            }
            let wpx = (st.stroke_width as f32 * k).max(0.6);
            if pts.len() == 1 {
                let r = wpx / 2.;
                window.paint_quad(gpui::quad(Bounds::new(pts[0] - point(px(r), px(r)), size(px(wpx), px(wpx))), px(r), c, px(0.), gpui::transparent_black(), BorderStyle::Solid));
            } else {
                stroke_poly(window, &pts, false, wpx, c);
            }
        }
        // Connectors.
        for (i, path) in cv::geom::edge_paths(d) {
            let e = &d.edges[i];
            let b = cv::Rect::around(path.sample(8).into_iter()).unwrap_or_default();
            if !view.intersects(&b.inflate(20.)) {
                continue;
            }
            let selected = s.sel_edge == Some(e.id.as_str());
            let c = e.color.as_deref().map(|c| ink(c, pal)).unwrap_or(pal.edge);
            let c = if selected { pal.accent } else { c };
            paint_edge(s, &path, e.style.has_arrow(), &e.label, if selected { 2.6 } else { 1.8 }, c, origin, pal, window, cx);
            if selected && s.handles && matches!(path, EdgePath::Cubic { .. }) {
                if let EdgePath::Cubic { a, c1, c2, b } = path {
                    for (from, cp) in [(a, c1), (b, c2)] {
                        stroke_poly(window, &[sp(&s.cam, origin, from), sp(&s.cam, origin, cp)], false, 1., alpha(pal.accent, 0.6));
                        let q = sp(&s.cam, origin, cp);
                        window.paint_quad(gpui::quad(Bounds::new(q - point(px(5.), px(5.)), size(px(10.), px(10.))), px(5.), pal.bg, px(2.), pal.accent, BorderStyle::Solid));
                    }
                }
            }
        }
        // Nodes, in order.
        for n in d.nodes.iter().filter(|n| n.ty != NodeType::Frame && visible(n)) {
            let grow = s.born.get(&n.id).map(|t| (now.duration_since(*t).as_secs_f32() * 1000. / APPEAR_MS).min(1.)).unwrap_or(1.);
            let grow = if s.reduce_motion { 1. } else { grow };
            if grow < 1. {
                busy = true;
            }
            paint_node(s, n, origin, pal, grow, &view, window, cx);
        }
        // Search matches.
        for id in s.hits {
            if let Some(n) = d.node(id).filter(|n| visible(n)) {
                let strong = s.hit == Some(id.as_str());
                let b = screen_rect(&s.cam, origin, &cv_aabb(n).inflate(4. / s.cam.scale));
                window.paint_quad(gpui::quad(b, px(6.), gpui::transparent_black(), px(if strong { 2.5 } else { 1.5 }), alpha(pal.highlight, if strong { 1. } else { 0.7 }), BorderStyle::Solid));
            }
        }
        // Selected strokes: a dashed box around each.
        if !s.sel_strokes.is_empty() {
            let t = if s.reduce_motion { 1. } else { s.sel_t };
            for st in d.strokes.iter().filter(|st| s.sel_strokes.contains(&st.id)) {
                if let Some(b) = st.bounds() {
                    dashed_rect(window, screen_rect(&s.cam, origin, &b.inflate(3. / s.cam.scale)), alpha(pal.accent, 0.85 * t.max(0.2)), 1.2);
                }
            }
        }
        // Selection.
        if !s.sel.is_empty() {
            let t = if s.reduce_motion { 1. } else { s.sel_t };
            if t < 1. {
                busy = true;
            }
            for id in s.sel {
                if let Some(n) = d.node(id) {
                    let mut corners: Vec<Point<Pixels>> = cv::geom::node_corners(n).iter().map(|p| sp(&s.cam, origin, *p)).collect();
                    // Appear: the outline settles from slightly outside.
                    let grow = (1. - t) * 6.;
                    if grow > 0. {
                        let c = sp(&s.cam, origin, n.rect().center());
                        for q in &mut corners {
                            let (dx, dy) = (f32::from(q.x - c.x), f32::from(q.y - c.y));
                            let l = (dx * dx + dy * dy).sqrt().max(1.);
                            *q = point(q.x + px(dx / l * grow), q.y + px(dy / l * grow));
                        }
                    }
                    stroke_poly(window, &corners, true, 1.6, alpha(if n.locked { pal.muted } else { pal.accent }, t.max(0.2)));
                }
            }
            if s.handles && s.sel.len() == 1
                && let Some(n) = d.node(&s.sel[0]).filter(|n| !n.locked)
            {
                for hp in handle_points(n, &s.cam) {
                    let q = point(origin.x + px(hp.1 .0 as f32), origin.y + px(hp.1 .1 as f32));
                    let r = 4.5;
                    window.paint_quad(gpui::quad(Bounds::new(q - point(px(r), px(r)), size(px(2. * r), px(2. * r))), px(2.), pal.bg, px(1.5), alpha(pal.accent, t), BorderStyle::Solid));
                }
                let (top, rot) = rotate_handle(n, &s.cam);
                let (a, b) = (point(origin.x + px(top.0 as f32), origin.y + px(top.1 as f32)), point(origin.x + px(rot.0 as f32), origin.y + px(rot.1 as f32)));
                stroke_poly(window, &[a, b], false, 1.2, alpha(pal.accent, 0.7 * t));
                window.paint_quad(gpui::quad(Bounds::new(b - point(px(6.), px(6.)), size(px(12.), px(12.))), px(6.), pal.bg, px(1.8), alpha(pal.accent, t), BorderStyle::Solid));
            } else if s.handles && (s.sel.len() > 1 || !s.sel_strokes.is_empty()) {
                let mut r: Option<Rect> = None;
                for n in d.nodes.iter().filter(|n| s.sel.contains(&n.id)) {
                    let b = cv_aabb(n);
                    r = Some(r.map_or(b, |r| r.union(&b)));
                }
                for b in d.strokes.iter().filter(|st| s.sel_strokes.contains(&st.id)).filter_map(|st| st.bounds()) {
                    r = Some(r.map_or(b, |r| r.union(&b)));
                }
                if let Some(r) = r {
                    dashed_rect(window, screen_rect(&s.cam, origin, &r.inflate(6. / s.cam.scale)), alpha(pal.accent, 0.8 * t), 1.);
                }
            }
        }
    });
    busy
}

fn cv_aabb(n: &Node) -> Rect {
    cv::geom::node_aabb(n)
}

/// A canvas rectangle on the screen.
pub fn screen_rect(cam: &Camera, origin: Point<Pixels>, r: &Rect) -> Bounds<Pixels> {
    let a = sp(cam, origin, (r.x, r.y));
    Bounds::new(a, size(px((r.w * cam.scale) as f32), px((r.h * cam.scale) as f32)))
}

/// The eight resize handles of a node: (handle, position relative to the view origin).
pub fn handle_points(n: &Node, cam: &Camera) -> Vec<(cv::Handle, (f64, f64))> {
    let r = n.rect();
    let c = r.center();
    let (s, co) = n.rotation.sin_cos();
    cv::Handle::ALL
        .iter()
        .map(|h| {
            let (ux, uy) = h.unit();
            let (lx, ly) = (r.x + r.w * ux - c.0, r.y + r.h * uy - c.1);
            let p = (c.0 + lx * co - ly * s, c.1 + lx * s + ly * co);
            (*h, cam.to_screen(p))
        })
        .collect()
}

/// The rotation knob: (top middle of the box, knob), screen positions relative to the view origin.
pub fn rotate_handle(n: &Node, cam: &Camera) -> ((f64, f64), (f64, f64)) {
    let r = n.rect();
    let c = r.center();
    let (s, co) = n.rotation.sin_cos();
    let at = |ly: f64| (c.0 - ly * s, c.1 + ly * co);
    let top = cam.to_screen(at(-r.h / 2.));
    // 24 screen pixels above the box, whatever the zoom.
    let knob = cam.to_screen(at(-r.h / 2. - 24. / cam.scale));
    (top, knob)
}

fn paint_grid(s: &Scene, bounds: Bounds<Pixels>, pal: &Pal, window: &mut Window) {
    let k = s.cam.scale;
    // A step that stays between 16 and 64 screen pixels.
    let mut step = 40.;
    while step * k < 16. {
        step *= 2.;
    }
    while step * k > 64. {
        step /= 2.;
    }
    let (w, h) = (f32::from(bounds.size.width) as f64, f32::from(bounds.size.height) as f64);
    let v = s.cam.visible(w, h);
    let x0 = (v.x / step).floor() as i64;
    let y0 = (v.y / step).floor() as i64;
    let nx = (v.w / step).ceil() as i64 + 1;
    let ny = (v.h / step).ceil() as i64 + 1;
    if nx * ny > 12_000 {
        return;
    }
    let dot = 1.6_f32;
    for i in 0..nx {
        for j in 0..ny {
            let p = sp(&s.cam, bounds.origin, ((x0 + i) as f64 * step, (y0 + j) as f64 * step));
            window.paint_quad(gpui::quad(Bounds::new(p - point(px(dot / 2.), px(dot / 2.)), size(px(dot), px(dot))), px(dot), pal.grid, px(0.), gpui::transparent_black(), BorderStyle::Solid));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_edge(s: &Scene, path: &EdgePath, arrow: bool, label: &str, w: f32, c: Hsla, origin: Point<Pixels>, pal: &Pal, window: &mut Window, cx: &mut App) {
    let k = s.cam.scale as f32;
    let q = |p: (f64, f64)| sp(&s.cam, origin, p);
    let mut pb = PathBuilder::stroke(px(w)).with_style(PathStyle::Stroke(StrokeOptions { line_width: w, line_cap: LineCap::Round, line_join: LineJoin::Round, miter_limit: 4. }));
    match *path {
        EdgePath::Line { a, b } => {
            pb.move_to(q(a));
            pb.line_to(q(b));
        }
        EdgePath::Quad { a, c, b } => {
            pb.move_to(q(a));
            pb.curve_to(q(b), q(c));
        }
        EdgePath::Cubic { a, c1, c2, b } => {
            pb.move_to(q(a));
            pb.cubic_bezier_to(q(b), q(c1), q(c2));
        }
    }
    if let Ok(p) = pb.build() {
        window.paint_path(p, c);
    }
    if arrow && k > 0.12 {
        let tri: Vec<Point<Pixels>> = path.arrowhead((10. * k.max(0.6)) as f64 / s.cam.scale).iter().map(|p| q(*p)).collect();
        fill_poly(window, &tri, c);
    }
    let label = label.trim();
    if !label.is_empty() && k > 0.35 {
        let fs = 12. * k;
        let run = TextRun { len: label.len(), font: gpui::font(pal.font.clone()), color: pal.text, background_color: None, underline: None, strikethrough: None };
        let line = window.text_system().shape_line(label.to_string().into(), px(fs), &[run], None);
        let m = q(path.midpoint());
        let lw = f32::from(line.width);
        let pill = Bounds::new(point(m.x - px(lw / 2. + 5.), m.y - px(fs * 0.75 + 2.)), size(px(lw + 10.), px(fs * 1.5 + 4.)));
        window.paint_quad(gpui::quad(pill, px(5. * k.min(1.)), alpha(pal.bg, 0.92), px(1.), alpha(pal.node_border, 0.6), BorderStyle::Solid));
        let _ = line.paint(point(pill.origin.x + px(5.), pill.origin.y + px(2.)), px(fs * 1.5), TextAlign::Left, None, window, cx);
    }
}

/// The text of a node, wrapped into `b` (screen), clipped to it.
#[allow(clippy::too_many_arguments)]
fn paint_text(text: &str, b: Bounds<Pixels>, k: f32, color: Hsla, center: bool, inset_x: f32, pal: &Pal, window: &mut Window, cx: &mut App) {
    let text = text.trim_end();
    let fs = FONT * k;
    if text.is_empty() || fs < 4. {
        if !text.is_empty() {
            // Too small to read: a soft bar where the text is.
            let bar = Bounds::new(point(b.origin.x + px(PAD * k), b.origin.y + px(PAD * k)), size((b.size.width - px(2. * PAD * k)).max(px(1.)) * 0.7, px((LINE * k * 0.5).max(1.))));
            window.paint_quad(gpui::quad(bar, px(1.), alpha(color, 0.35), px(0.), gpui::transparent_black(), BorderStyle::Solid));
        }
        return;
    }
    let lh = px(LINE * k);
    let pad = PAD * k;
    let inner_w = (b.size.width - px(2. * (pad + inset_x))).max(px(4.));
    let run = TextRun { len: text.len(), font: gpui::font(pal.font.clone()), color, background_color: None, underline: None, strikethrough: None };
    let Ok(lines) = window.text_system().shape_text(text.to_string().into(), px(fs), &[run], Some(inner_w), None) else { return };
    let total: Pixels = lines.iter().map(|l| l.size(lh).height).fold(px(0.), |a, b| a + b);
    let mut y = if center { b.origin.y + ((b.size.height - total) / 2.).max(px(pad * 0.4)) } else { b.origin.y + px(pad) };
    let x = b.origin.x + px(pad + inset_x);
    let clip = Bounds::new(point(b.origin.x + px(2.), b.origin.y + px(2.)), size((b.size.width - px(4.)).max(px(0.)), (b.size.height - px(4.)).max(px(0.))));
    window.with_content_mask(Some(gpui::ContentMask { bounds: clip }), |window| {
        for l in &lines {
            let hgt = l.size(lh).height;
            let _ = l.paint(point(x, y), lh, if center { TextAlign::Center } else { TextAlign::Left }, Some(Bounds::new(point(x, y), size(inner_w, hgt))), window, cx);
            y += hgt;
            if y > b.bottom() {
                break;
            }
        }
    });
}

fn paint_frame(s: &Scene, n: &Node, origin: Point<Pixels>, pal: &Pal, window: &mut Window, cx: &mut App) {
    let k = s.cam.scale as f32;
    let pts: Vec<Point<Pixels>> = cv::geom::node_corners(n).iter().map(|p| sp(&s.cam, origin, *p)).collect();
    if let Some(c) = n.color.as_deref().and_then(hex) {
        fill_poly(window, &pts, c);
    } else {
        fill_poly(window, &pts, alpha(pal.text, 0.025));
    }
    let mut pb = PathBuilder::stroke(px(1.2)).dash_array(&[px(6.), px(4.)]);
    pb.add_polygon(&pts, true);
    if let Ok(p) = pb.build() {
        window.paint_path(p, pal.frame);
    }
    let title = n.text.trim();
    if !title.is_empty() && k > 0.25 {
        let fs = 12.5 * k.clamp(0.6, 1.4);
        let mut font = gpui::font(pal.font.clone());
        font.weight = FontWeight::SEMIBOLD;
        let run = TextRun { len: title.len(), font, color: pal.muted, background_color: None, underline: None, strikethrough: None };
        let line = window.text_system().shape_line(title.to_string().into(), px(fs), &[run], None);
        let _ = line.paint(point(pts[0].x + px(2.), pts[0].y - px(fs * 1.6)), px(fs * 1.4), TextAlign::Left, None, window, cx);
    }
}

/// The lines GPUI breaks `text` into at the canvas font size within `width` canvas units (the same
/// lines an unturned node shows), for drawing it turned.
pub fn text_lines(text: &str, width: f64, pal: &Pal, window: &mut Window) -> Vec<String> {
    let text = text.trim_end();
    if text.is_empty() {
        return Vec::new();
    }
    let run = TextRun { len: text.len(), font: gpui::font(pal.font.clone()), color: pal.text, background_color: None, underline: None, strikethrough: None };
    let Ok(lines) = window.text_system().shape_text(text.to_string().into(), px(FONT), &[run], Some(px(width.max(4.) as f32)), None) else {
        return text.lines().map(str::to_string).collect();
    };
    let mut out = Vec::new();
    for l in &lines {
        let src: &str = &l.text;
        let mut start = 0;
        for b in &l.wrap_boundaries {
            let at = l.unwrapped_layout.runs.get(b.run_ix).and_then(|r| r.glyphs.get(b.glyph_ix)).map(|g| g.index).unwrap_or(src.len());
            let at = at.clamp(start, src.len());
            out.push(src[start..at].to_string());
            start = at;
        }
        out.push(src[start..].to_string());
    }
    out
}

/// The to-do mark and the text beside it, in the node's frame: box rect and text inset.
fn todo_parts(n: &Node) -> Option<(Rect, f64)> {
    cv::geom::todo_box(n).map(|b| (Rect::new(b.x - n.x, b.y - n.y, b.w, b.h), b.w + 6.))
}

/// Paint the turned content of `m` (whose fill and outline are already painted) as a picture.
/// `false` when there is no picture to paint (no cache, or nothing came out).
fn paint_turned(s: &Scene, m: &Node, content: crate::canvas_raster::Content, origin: Point<Pixels>, view: &Rect, window: &mut Window) -> bool {
    let Some(cache) = s.raster else { return false };
    let c = m.rect().center();
    let local_view = Rect::new(view.x - c.0, view.y - c.1, view.w, view.h);
    let dpr = window.scale_factor() as f64;
    let Some((img, covers)) = cache.borrow_mut().get(&content, s.cam.scale, dpr, &local_view) else { return false };
    let k = s.cam.scale;
    let cs = sp(&s.cam, origin, c);
    let b = Bounds::new(point(cs.x + px((covers.x * k) as f32), cs.y + px((covers.y * k) as f32)), size(px((covers.w * k) as f32), px((covers.h * k) as f32)));
    let _ = window.paint_image(b, b, Corners::default(), img, 0, false);
    true
}

/// The box of a to-do block, unturned: a rounded square, filled with a tick when done.
fn paint_check(b: Bounds<Pixels>, checked: bool, text_c: Hsla, pal: &Pal, window: &mut Window) {
    let side = f32::from(b.size.width);
    let r = px((side * 0.22).max(2.));
    if checked {
        window.paint_quad(gpui::quad(b, r, pal.accent, px(0.), gpui::transparent_black(), BorderStyle::Solid));
        let p = |x: f32, y: f32| point(b.origin.x + px(side * x), b.origin.y + px(side * y));
        stroke_poly(window, &[p(0.24, 0.52), p(0.43, 0.72), p(0.77, 0.3)], false, (side * 0.12).max(1.), pal.on_accent);
    } else {
        window.paint_quad(gpui::quad(b, r, gpui::transparent_black(), px(1.5), alpha(text_c, 0.6), BorderStyle::Solid));
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_node(s: &Scene, n: &Node, origin: Point<Pixels>, pal: &Pal, grow: f32, view: &Rect, window: &mut Window, cx: &mut App) {
    use crate::canvas_raster::{CheckBox, Content, Rgba, TextBlock};
    let k = s.cam.scale as f32;
    let (fill, text_c) = node_colors(n, pal);
    let fade = if grow < 1. { (grow * 1.4).min(1.) } else { 1. };
    let fill = alpha(fill, fade);
    // Growing in: from 92 % around the centre.
    let mut m = n.clone();
    if grow < 1. {
        let f = 0.92 + 0.08 * ease_out(grow);
        let (cx0, cy0) = n.rect().center();
        m.width *= f as f64;
        m.height *= f as f64;
        m.x = cx0 - m.width / 2.;
        m.y = cy0 - m.height / 2.;
    }
    let screen = screen_rect(&s.cam, origin, &m.rect());
    let rotated = m.rotation != 0.;
    let editing = s.editing == Some(n.id.as_str());
    let content = |text: Option<TextBlock>, check: Option<CheckBox>, image: Option<Arc<gpui::RenderImage>>, corner: f64| Content { w: m.width, h: m.height, rotation: m.rotation, text, check, image, corner };
    match &m.ty {
        NodeType::Shape => {
            let outline: Vec<Point<Pixels>> = cv::geom::node_outline(&m).iter().map(|p| sp(&s.cam, origin, *p)).collect();
            fill_poly(window, &outline, fill);
            let border = if n.color.is_some() { alpha(gpui::black(), 0.28) } else { pal.node_border };
            stroke_poly(window, &outline, true, 1.5, alpha(border, fade));
            if !editing {
                let inset_u = match m.shape {
                    ShapeType::Diamond | ShapeType::Triangle => m.width * 0.12,
                    ShapeType::Ellipse => m.width * 0.06,
                    _ => 0.,
                };
                let mut turned = false;
                if rotated && !n.shown_text().trim().is_empty() && FONT * k >= 4. {
                    // The text box in the node's frame (a triangle keeps its text in the lower part).
                    let (by, bh) = if m.shape == ShapeType::Triangle { (m.height * 0.3, m.height * 0.7) } else { (0., m.height) };
                    let pad = PAD as f64;
                    let width = (m.width - 2. * (pad + inset_u)).max(4.);
                    let lines = text_lines(n.shown_text(), width, pal, window);
                    let total = lines.len() as f64 * LINE as f64;
                    let top = by + ((bh - total) / 2.).max(pad * 0.4);
                    let t = TextBlock { lines, x: pad + inset_u, width, top, bottom: m.height - 2., font: FONT as f64, line: LINE as f64, center: true, color: Rgba::of(alpha(text_c, fade)), struck: false };
                    turned = paint_turned(s, &m, content(Some(t), None, None, 0.), origin, view, window);
                }
                if !turned {
                    let screen = text_box(screen, m.rotation);
                    let b = if m.shape == ShapeType::Triangle && !rotated { Bounds::new(point(screen.origin.x, screen.origin.y + screen.size.height * 0.3), size(screen.size.width, screen.size.height * 0.7)) } else { screen };
                    paint_text(n.shown_text(), b, k, alpha(text_c, fade), true, inset_u as f32 * k, pal, window, cx);
                }
            }
        }
        NodeType::Image => {
            let img = n.image_url.as_ref().and_then(|u| s.images.get(u)).cloned();
            match img.and_then(|i| i.use_render_image(window, cx)) {
                Some(data) if !rotated => {
                    let sz = data.size(0);
                    let (iw, ih) = (sz.width.0 as f32, sz.height.0 as f32);
                    let (bw, bh) = (f32::from(screen.size.width), f32::from(screen.size.height));
                    // Cover the box, keeping the picture's proportions.
                    let sc = (bw / iw.max(1.)).max(bh / ih.max(1.));
                    let (dw, dh) = (iw * sc, ih * sc);
                    let ib = Bounds::new(point(screen.origin.x + px((bw - dw) / 2.), screen.origin.y + px((bh - dh) / 2.)), size(px(dw), px(dh)));
                    let r = px(6. * k.min(1.5));
                    let _ = window.paint_image(screen, ib, Corners::all(r), data, 0, false);
                }
                Some(data) if paint_turned(s, &m, content(None, None, Some(data.clone()), 6.), origin, view, window) => {}
                other => {
                    let pts: Vec<Point<Pixels>> = cv::geom::node_corners(&m).iter().map(|p| sp(&s.cam, origin, *p)).collect();
                    fill_poly(window, &pts, alpha(pal.node_fill, fade));
                    stroke_poly(window, &pts, true, 1., pal.node_border);
                    let url = n.image_url.as_deref().unwrap_or("");
                    let label = if url.is_empty() {
                        "Sin imagen"
                    } else if s.still_images || other.is_some() {
                        "Imagen"
                    } else {
                        "Cargando imagen…"
                    };
                    paint_text(label, text_box(screen, m.rotation), k, pal.faint, true, 0., pal, window, cx);
                    if other.is_none() && !url.is_empty() && !s.still_images {
                        window.request_animation_frame();
                    }
                }
            }
        }
        _ => {
            // Text notes, embedded blocks and unknown kinds: a card.
            let border = if n.color.is_some() { alpha(gpui::black(), 0.18) } else { pal.node_border };
            if rotated {
                let pts: Vec<Point<Pixels>> = cv::geom::node_corners(&m).iter().map(|p| sp(&s.cam, origin, *p)).collect();
                fill_poly(window, &pts, fill);
                stroke_poly(window, &pts, true, 1., alpha(border, fade));
            } else {
                window.paint_quad(gpui::quad(screen, px(8. * k.min(1.5)), fill, px(1.), alpha(border, fade), BorderStyle::Solid));
            }
            let todo = todo_parts(&m);
            let checked = n.folio_block_checked == Some(true);
            if !editing || todo.is_some() {
                let mut text = if editing { String::new() } else { n.shown_text().to_string() };
                if m.ty == NodeType::FolioBlock && !editing {
                    if n.folio_block_type.as_deref() == Some("bullet") {
                        text = format!("• {text}");
                    }
                    if text.trim().is_empty() {
                        text = "Bloque vacío".into();
                    }
                }
                let placeholder = !editing && text.trim().is_empty() && n.ty == NodeType::Text;
                if placeholder && !s.handles {
                    text.clear();
                }
                let (shown, color) = if placeholder { ("Doble clic para escribir".to_string(), alpha(text_c, 0.4 * fade)) } else if todo.is_some() && checked { (text, alpha(text_c, 0.55 * fade)) } else { (text, alpha(text_c, fade)) };
                let inset = todo.map(|t| t.1).unwrap_or(0.);
                let mut turned = false;
                if rotated && FONT * k >= 4. && (!shown.trim().is_empty() || todo.is_some()) {
                    let pad = PAD as f64;
                    let width = (m.width - 2. * pad - inset).max(4.);
                    let lines = text_lines(&shown, width, pal, window);
                    let t = TextBlock { lines, x: pad + inset, width, top: pad, bottom: m.height - 2., font: FONT as f64, line: LINE as f64, center: false, color: Rgba::of(color), struck: todo.is_some() && checked };
                    let check = todo.map(|(b, _)| CheckBox { rect: b, checked, border: Rgba::of(alpha(text_c, 0.6)), fill: Rgba::of(pal.accent), mark: Rgba::of(pal.on_accent) });
                    turned = paint_turned(s, &m, content(Some(t), check, None, 0.), origin, view, window);
                }
                if !turned {
                    let tb = text_box(screen, m.rotation);
                    if let Some((b, _)) = todo.filter(|_| !rotated) {
                        let cb = Bounds::new(point(screen.origin.x + px(b.x as f32 * k), screen.origin.y + px(b.y as f32 * k)), size(px(b.w as f32 * k), px(b.h as f32 * k)));
                        if f32::from(cb.size.width) >= 3. {
                            paint_check(cb, checked, text_c, pal, window);
                        }
                    }
                    let tb = if todo.is_some() && !rotated { Bounds::new(point(tb.origin.x + px(inset as f32 * k), tb.origin.y), size((tb.size.width - px(inset as f32 * k)).max(px(1.)), tb.size.height)) } else { tb };
                    if todo.is_some() && checked && !rotated {
                        paint_text_struck(&shown, tb, k, color, pal, window, cx);
                    } else {
                        paint_text(&shown, tb, k, color, rotated, 0., pal, window, cx);
                    }
                }
            }
        }
    }
    if n.locked && s.handles && k > 0.4 {
        // A small lock mark in the corner.
        let b = Bounds::new(point(screen.right() - px(16.), screen.origin.y + px(4.)), size(px(12.), px(12.)));
        window.paint_quad(gpui::quad(b, px(3.), alpha(pal.muted, 0.5), px(0.), gpui::transparent_black(), BorderStyle::Solid));
    }
}

/// [`paint_text`] crossed out (a done to-do block).
fn paint_text_struck(text: &str, b: Bounds<Pixels>, k: f32, color: Hsla, pal: &Pal, window: &mut Window, cx: &mut App) {
    let fs = FONT * k;
    let text = text.trim_end();
    if text.is_empty() || fs < 4. {
        paint_text(text, b, k, color, false, 0., pal, window, cx);
        return;
    }
    let lh = px(LINE * k);
    let pad = PAD * k;
    let inner_w = (b.size.width - px(2. * pad)).max(px(4.));
    let strike = Some(gpui::StrikethroughStyle { thickness: px((k * 1.2).max(1.)), color: Some(color) });
    let run = TextRun { len: text.len(), font: gpui::font(pal.font.clone()), color, background_color: None, underline: None, strikethrough: strike };
    let Ok(lines) = window.text_system().shape_text(text.to_string().into(), px(fs), &[run], Some(inner_w), None) else { return };
    let mut y = b.origin.y + px(pad);
    let x = b.origin.x + px(pad);
    let clip = Bounds::new(point(b.origin.x + px(2.), b.origin.y + px(2.)), size((b.size.width - px(4.)).max(px(0.)), (b.size.height - px(4.)).max(px(0.))));
    window.with_content_mask(Some(gpui::ContentMask { bounds: clip }), |window| {
        for l in &lines {
            let hgt = l.size(lh).height;
            let _ = l.paint(point(x, y), lh, TextAlign::Left, Some(Bounds::new(point(x, y), size(inner_w, hgt))), window, cx);
            y += hgt;
            if y > b.bottom() {
                break;
            }
        }
    });
}

/// Where a node's text goes: gpui cannot turn text, so a turned node keeps it level, in the
/// box around its centre that matches the turned shape best (sideways: width and height swap).
fn text_box(screen: Bounds<Pixels>, rotation: f64) -> Bounds<Pixels> {
    if rotation.sin().abs() <= std::f64::consts::FRAC_1_SQRT_2 {
        return screen;
    }
    let c = screen.center();
    let (w, h) = (screen.size.height, screen.size.width);
    Bounds::new(point(c.x - w / 2., c.y - h / 2.), size(w, h))
}

pub fn ease_out(t: f32) -> f32 {
    1. - (1. - t).powi(3)
}
