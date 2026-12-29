//! The chart view: paints the scene `folio_core::database::chart` lays out, tells what is under the pointer, and the
//! column with its options (drawn by the page, at its right edge: see `host.rs`).

use std::cell::RefCell;
use std::rc::Rc;

use folio_core::database::chart::{self, Agg, At, Chart, ChartKind, Figures, Ink, Paint, Scene, Shape, Side, Theme, What};
use folio_core::database::{ViewType, value, view_rows};
use folio_i18n::tr;
use folio_ui::motion::{anim, glided_bool, replay_id};
use folio_ui::prelude::{IconButton, Switch};
use folio_ui::{Appearance, Icon, IconName, Tokens, tokens};
use gpui::{
    AnimationExt, AnyElement, App, AvailableSpace, Bounds, Context, CursorStyle, DispatchPhase, Element, ElementId, Entity, FontWeight, GlobalElementId, Hitbox, HitboxBehavior, Hsla, InspectorElementId,
    LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, PathBuilder, Pixels, Point, SharedString, Style, TextAlign, TextRun, WeakEntity, Window, div, point, prelude::*, px, relative, size,
};

use super::ui;
use super::view::{DatabaseView, DbEvent, Pop};
use crate::field::FieldEvent;
use crate::textarea::TextArea;

/// What is only of the screen.
#[derive(Default)]
pub struct ChartUi {
    hover: Option<At>,
    /// The last one under the pointer: it keeps the light while the others come back.
    lit: Option<At>,
    tip: Point<Pixels>,
    /// Replays the entrance when what is drawn is another thing.
    epoch: usize,
    seen: Option<(ChartKind, Option<String>, Option<String>, Option<String>, Agg)>,
    pub open: bool,
    fields: Vec<(String, Entity<TextArea>, gpui::Subscription)>,
}

pub fn paint_of(t: &Tokens) -> Paint {
    let c = gpui::Rgba::from(t.accent);
    Paint { accent: [c.r, c.g, c.b].map(|v| (v * 255.).round() as u8), dark: t.appearance == Appearance::Dark }
}

pub fn color(c: chart::Rgb) -> Hsla {
    gpui::rgb(u32::from_be_bytes([0, c[0], c[1], c[2]])).into()
}

struct Plot {
    figures: Rc<Figures>,
    chart: Chart,
    paint: Paint,
    /// How much of it is in (0 to 1).
    k: f32,
    dim: f32,
    lit: Option<At>,
    t: Tokens,
    view: WeakEntity<DatabaseView>,
}

impl Plot {
    /// A pixel of the scene in those of the screen: the text of the interface can be larger.
    fn zoom(t: &Tokens) -> f32 {
        f32::from(t.text_meta) / 12.5
    }
}

impl Element for Plot {
    type RequestLayoutState = ();
    type PrepaintState = (Rc<Scene>, Hitbox);

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, _: &mut App) -> (LayoutId, ()) {
        let (f, c, p, z) = (self.figures.clone(), self.chart.clone(), self.paint, Self::zoom(&self.t));
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        let id = window.request_measured_layout(style, move |known, available, _, _| {
            let w = known.width.or(match available.width {
                AvailableSpace::Definite(w) => Some(w),
                _ => None,
            });
            let w = w.unwrap_or(px(320.));
            size(w, px((chart::scene(&f, &c, f32::from(w) / z, p).height * z).ceil()))
        });
        (id, ())
    }

    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), window: &mut Window, _: &mut App) -> Self::PrepaintState {
        let z = Self::zoom(&self.t);
        let scene = chart::scene(&self.figures, &self.chart, f32::from(bounds.size.width) / z, self.paint);
        (Rc::new(scene), window.insert_hitbox(bounds, HitboxBehavior::Normal))
    }

    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), state: &mut Self::PrepaintState, window: &mut Window, cx: &mut App) {
        let (scene, hitbox) = state;
        let z = Self::zoom(&self.t);
        let o = bounds.origin;
        let (lit, dim, k, t) = (self.lit, self.dim, self.k, &self.t);
        // Next to the one under the pointer, the others step back.
        let faint = |at: Option<At>| match (lit, at) {
            (Some(l), Some(a)) if a.group != l.group || (l.serie.is_some() && a.serie.is_some() && a.serie != l.serie) => 1. - 0.66 * dim,
            _ => 1.,
        };
        let ink = |i: Ink| match i {
            Ink::Strong => t.text_strong,
            Ink::Soft => t.text_secondary,
            Ink::Grid => t.border_subtle,
            Ink::Is(c) => color(c),
        };
        let q = |x: f32, y: f32| point(o.x + px(x * z), o.y + px(y * z));
        for s in &scene.grown(k).shapes {
            match s {
                Shape::Slice { x, y, outer, inner, from, to, rgb, at } => {
                    if to - from < 0.0004 {
                        continue;
                    }
                    let pts: Vec<Point<Pixels>> = Scene::outline(*outer, *inner, *from, *to, 2.5).into_iter().map(|p| q(x + p.0, y + p.1)).collect();
                    let mut b = PathBuilder::fill();
                    b.add_polygon(&pts, true);
                    if let Ok(p) = b.build() {
                        window.paint_path(p, color(*rgb).opacity(faint(Some(*at))));
                    }
                }
                Shape::Block { x, y, w, h, round, rgb, at, .. } => {
                    let c = color(*rgb).opacity(faint(*at));
                    let corners = gpui::Corners { top_left: px(round[0] * z), top_right: px(round[1] * z), bottom_right: px(round[2] * z), bottom_left: px(round[3] * z) };
                    window.paint_quad(gpui::fill(Bounds::new(q(*x, *y), size(px(w * z), px(h * z))), c).corner_radii(corners));
                }
                Shape::Line { points, width, ink: i, dashed, .. } => {
                    if let [a, b] = points.as_slice()
                        && a.1 == b.1
                        && *width == 1.
                    {
                        window.paint_quad(gpui::fill(Bounds::new(q(a.0, a.1), size(px((b.0 - a.0) * z), px(1.))), ink(*i)));
                        continue;
                    }
                    if points.len() < 2 {
                        continue;
                    }
                    let w = width * z;
                    let pts: Vec<Point<Pixels>> = points.iter().map(|p| q(p.0, p.1)).collect();
                    let mut b = if *dashed {
                        PathBuilder::stroke(px(w)).dash_array(&[px(6. * z), px(4. * z)])
                    } else {
                        PathBuilder::stroke(px(w)).with_style(gpui::PathStyle::Stroke(gpui::StrokeOptions { line_width: w, line_cap: gpui::LineCap::Round, line_join: gpui::LineJoin::Round, miter_limit: 4. }))
                    };
                    b.add_polygon(&pts, false);
                    if let Ok(p) = b.build() {
                        window.paint_path(p, ink(*i));
                    }
                }
                Shape::Area { points, base, rgb } => {
                    let mut pts: Vec<Point<Pixels>> = points.iter().map(|p| q(p.0, p.1)).collect();
                    if let (Some(a), Some(b)) = (points.first(), points.last()) {
                        pts.push(q(b.0, *base));
                        pts.push(q(a.0, *base));
                    }
                    let mut b = PathBuilder::fill();
                    b.add_polygon(&pts, true);
                    if let Ok(p) = b.build() {
                        window.paint_path(p, color(*rgb).opacity(0.1));
                    }
                }
                Shape::Dot { x, y, r, rgb, at, .. } => {
                    let r = if lit.is_some_and(|l| l.group == at.group) { r + 1.5 * dim } else { *r };
                    for (r, c) in [(r + 2., t.bg_content), (r, color(*rgb))] {
                        window.paint_quad(gpui::fill(Bounds::new(q(x - r, y - r), size(px(2. * r * z), px(2. * r * z))), c).corner_radii(px(r * z)));
                    }
                }
                Shape::Text { x, y, text, size: s, serif, ink: i, side, at } => {
                    if text.is_empty() {
                        continue;
                    }
                    let mut font = window.text_style().font();
                    font.family = if *serif { t.title_family() } else { t.sans.clone() };
                    font.weight = FontWeight::NORMAL;
                    // (the figures come in with what they are about)
                    let c = ink(*i).opacity(faint(*at) * if at.is_some() { k } else { 1. });
                    let run = TextRun { len: text.len(), font, color: c, background_color: None, underline: None, strikethrough: None };
                    let line = window.text_system().shape_line(SharedString::from(text.clone()), px(s * z), &[run], None);
                    let (w, h) = (line.width(), px(s * z * 1.4));
                    let left = q(*x, *y).x - match side {
                        Side::Left => px(0.),
                        Side::Middle => w / 2.,
                        Side::Right => w,
                    };
                    line.paint(point(left, q(*x, *y).y - h / 2.), h, TextAlign::Left, None, window, cx).ok();
                }
            }
        }
        let find = {
            let scene = scene.clone();
            move |p: Point<Pixels>| scene.hit(f32::from(p.x - o.x) / z, f32::from(p.y - o.y) / z)
        };
        if hitbox.is_hovered(window) && find(window.mouse_position()).is_some() {
            window.set_cursor_style(CursorStyle::PointingHand, hitbox);
        }
        let (view, hb, at) = (self.view.clone(), hitbox.clone(), find.clone());
        window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble {
                return;
            }
            let now = if hb.is_hovered(window) { at(ev.position) } else { None };
            view.update(cx, |v, cx| v.chart_over(now, ev.position, cx)).ok();
        });
        let (view, hb) = (self.view.clone(), hitbox.clone());
        window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble && ev.button == MouseButton::Left && hb.is_hovered(window)
                && let Some(at) = find(ev.position)
            {
                cx.stop_propagation();
                view.update(cx, |v, cx| v.chart_pressed(at, ev.position, window, cx)).ok();
            }
        });
    }
}

impl DatabaseView {
    fn figures(&self) -> Figures {
        let db = self.db();
        let v = db.active_view();
        chart::read(db, v, &view_rows(db, v, self.ctx, &self.search_text), self.ctx)
    }

    fn chart_over(&mut self, at: Option<At>, pos: Point<Pixels>, cx: &mut Context<Self>) {
        let moved = at.is_some() && self.chart.tip != pos;
        if self.chart.hover == at && !moved {
            return;
        }
        self.chart.hover = at;
        if at.is_some() {
            (self.chart.lit, self.chart.tip) = (at, pos);
        }
        cx.notify();
    }

    /// The rows behind a slice or a column.
    fn chart_pressed(&mut self, at: At, pos: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let f = self.figures();
        let Some(g) = f.groups.get(at.group) else { return };
        let rows: Vec<String> = g.rows.iter().map(|&i| self.db().rows[i].id.clone()).collect();
        if !rows.is_empty() {
            self.open_pop(Pop::ChartRows(g.name.clone(), rows), pos + point(px(0.), px(10.)), window, cx);
        }
    }

    pub(super) fn pop_chart_rows(&self, t: &Tokens, name: &str, rows: &[String], cx: &Context<Self>) -> Vec<AnyElement> {
        let db = self.db();
        let measured = db.active_view().chart.y.as_deref().and_then(|y| db.property(y));
        let mut out = vec![ui::label(t, name)];
        for r in rows.iter().take(200).filter_map(|r| db.row(r)) {
            let title = db.row_title(r);
            let title = folio_core::parse_inline(&title).into_iter().map(|s| s.text).collect::<String>();
            let id = r.id.clone();
            out.push(
                ui::row(t, None, if title.trim().is_empty() { tr!("editor-db-ui-untitled") } else { title }.as_str(), false, false)
                    .id(SharedString::from(format!("db-cr-{}", r.id)))
                    .children(measured.map(|p| div().flex_none().text_size(t.text_xs).text_color(t.text_muted).child(SharedString::from(folio_core::database::cell_text(db, r, p, self.ctx)))))
                    .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.open_sheet(&id, cx);
                    }))
                    .into_any_element(),
            );
        }
        out
    }

    pub(super) fn render_chart(&mut self, t: &Tokens, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let figures = Rc::new(self.figures());
        let c = self.active().chart.clone();
        let now = (c.kind, c.x.clone(), c.y.clone(), c.by.clone(), c.agg);
        if self.chart.seen.as_ref() != Some(&now) {
            self.chart.seen = Some(now);
            self.chart.epoch += 1;
            (self.chart.hover, self.chart.lit) = (None, None);
        }
        if figures.is_empty() && c.kind != ChartKind::Number {
            // (what there is to fill is in its table)
            let table = self.db().tabs().into_iter().filter(|_| self.within.is_none()).find(|v| v.ty == ViewType::Table).map(|v| v.id.clone());
            let to_table = table.map(|id| {
                ui::tool(t, "db-chart-table", IconName::Table, Some(tr!("editor-db-ui-chart-to-table")), false).on_click(cx.listener(move |this, _, _, cx| this.set_active(&id, cx)))
            });
            return div().w_full().py(t.space_8).flex().flex_col().items_center().gap(t.space_2).text_size(t.text_sm).text_color(t.text_faint).child(tr!("editor-db-ui-chart-nothing-yet")).children(to_table).into_any_element();
        }
        let dim = glided_bool(SharedString::from(format!("db-chart-dim-{}", cx.entity_id())), t, self.chart.hover.is_some(), t.motion_fast, 0., window, cx).clamp(0., 1.);
        let base = Rc::new(RefCell::new(Some(Plot { figures: figures.clone(), chart: c.clone(), paint: paint_of(t), k: 1., dim, lit: self.chart.lit.filter(|_| dim > 0.), t: t.clone(), view: cx.entity().downgrade() })));
        let still = t.reduce_motion;
        let plot = div().w_full().with_animation(replay_id("db-chart-in", self.chart.epoch), anim(t, t.motion_slow * 2, t.ease_out), move |e, v| match base.borrow_mut().take() {
            Some(mut p) => {
                p.k = if still { 1. } else { v };
                e.child(p)
            }
            None => e,
        });
        let tip = self.chart.hover.filter(|_| self.pop.is_none()).map(|at| {
            let text = figures.tip(&c, at);
            let root = self.geo.borrow().root;
            let x = self.chart.tip.x - root.origin.x + px(14.);
            let x = x.min(root.size.width - px(text.chars().count() as f32 * 7.4 + 30.)).max(px(0.));
            div()
                .absolute()
                .left(x)
                .top(self.chart.tip.y - self.chart_top.get() - px(38.))
                .px(t.space_2)
                .py(t.space_1)
                .rounded(t.radius_sm)
                .bg(t.text_strong)
                .text_color(t.bg_content)
                .text_size(t.text_xs)
                .whitespace_nowrap()
                .child(SharedString::from(text))
        });
        let top = self.chart_top.clone();
        let full = self.full;
        div()
            .id("db-chart")
            .relative()
            .w_full()
            .when(full, |d| d.h_full().overflow_y_scroll().p(t.space_6))
            .when(!full, |d| d.py(t.space_3))
            .child(gpui::canvas(move |b, _, _| top.set(b.origin.y), |_, _, _, _| {}).absolute().size_full())
            .child(plot)
            .children(tip)
            .into_any_element()
    }

    // ------------------------------------------------------------------------------- the options

    pub(super) fn set_chart(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Chart)) {
        self.change(cx, |db| {
            let id = db.active_view().id.clone();
            f(&mut db.view_mut(&id).unwrap().chart);
            true
        });
    }

    pub fn toggle_chart_panel(&mut self, on: bool, cx: &mut Context<Self>) {
        if !on && !self.chart.open
            && let Some(e) = self.tile_of_options()
        {
            return e.update(cx, |v, cx| v.toggle_chart_panel(false, cx));
        }
        if self.chart.open == on {
            return;
        }
        self.close_pop(cx);
        self.chart.open = on;
        self.chart.fields.clear();
        self.flush(cx);
        cx.emit(DbEvent::Options(on));
        cx.notify();
    }

    fn chart_field(&mut self, key: &str, initial: &str, placeholder: &str, window: &mut Window, cx: &mut Context<Self>) -> Entity<TextArea> {
        if let Some((_, f, _)) = self.chart.fields.iter().find(|f| f.0 == key) {
            return f.clone();
        }
        let id = format!("db-chart-{key}-{}", self.next_id());
        let f = cx.new(|cx| {
            let mut f = TextArea::new(&id, placeholder, cx).max_chars(120).max_lines(1);
            f.set_value(initial, cx);
            f
        });
        let k = key.to_string();
        let sub = cx.subscribe_in(&f, window, move |this: &mut Self, f, ev: &FieldEvent, window, cx| {
            let text = f.read(cx).value().to_string();
            match ev {
                FieldEvent::Changed => {
                    let id = this.active().id.clone();
                    let k = k.clone();
                    this.preview(cx, |db| {
                        let c = &mut db.view_mut(&id).unwrap().chart;
                        let i: usize = k[1..].parse().unwrap_or(0);
                        match (&k[..1], c.marks.get_mut(i)) {
                            ("c", _) => c.caption = text.trim().to_string(),
                            // (what is not a number yet waits)
                            ("v", Some(m)) => m.value = value::parse_num(&text.replace(',', ".")).unwrap_or(m.value),
                            ("l", Some(m)) => m.label = text.trim().to_string(),
                            _ => {}
                        }
                    });
                }
                FieldEvent::Submit => {
                    this.flush(cx);
                    window.focus(&this.focus, cx);
                }
                FieldEvent::Escape => this.toggle_chart_panel(false, cx),
            }
        });
        self.chart.fields.push((key.to_string(), f.clone(), sub));
        f
    }

    /// The column with the options of the chart. The page places it.
    pub fn render_chart_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = &tokens(cx).clone();
        if let Some(e) = self.tile_of_options().filter(|_| !self.chart.open) {
            return e.update(cx, |v, cx| v.render_chart_panel(window, cx));
        }
        let Some(db) = self.db.clone() else { return div().into_any_element() };
        let c = db.active_view().chart.clone();
        let row = |label: String, control: AnyElement| {
            div().flex_none().flex().items_center().gap(t.space_3).min_h(t.control_md + t.space_2).py(t.space_1).border_t_1().border_color(t.border_subtle).child(div().flex_1().min_w_0().truncate().text_size(t.text_sm).text_color(t.text).child(SharedString::from(label))).child(control)
        };
        let pick = |text: String, what: What, cx: &Context<Self>| {
            folio_ui::tap(SharedString::from(format!("dbc-{}", what.stored())))
                .flex_none()
                .max_w(t.space_8 * 6.)
                .h(t.control_sm)
                .px(t.space_2_5)
                .flex()
                .items_center()
                .gap(t.space_1)
                .rounded(t.radius_sm)
                .border_1()
                .border_color(t.border)
                .bg(t.surface_sunken)
                .text_size(t.text_meta)
                .text_color(t.text)
                .cursor_pointer()
                .hover(|s| s.bg(t.surface_hover))
                .child(div().min_w_0().truncate().child(SharedString::from(text)))
                .child(Icon::new(IconName::ChevronDown).size(t.icon_xs).color(t.text_faint))
                .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.open_pop(Pop::Chart(what), ev.position + point(px(-120.), px(16.)), window, cx);
                }))
                .into_any_element()
        };
        let mut kinds = div().flex_none().flex().gap(t.space_1).pb(t.space_3);
        for &k in [ChartKind::Column, ChartKind::Bar, ChartKind::Line, ChartKind::Donut, ChartKind::Number].iter() {
            let on = c.kind == k;
            kinds = kinds.child(
                folio_ui::tap(k.stored())
                    .flex_1()
                    .min_w_0()
                    .py(t.space_2)
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(t.space_1)
                    .rounded(t.radius_md)
                    .border_1()
                    .border_color(if on { t.accent_border } else { t.border_subtle })
                    .bg(if on { t.accent_faint } else { t.surface_raised })
                    .text_size(t.text_xs * 0.92)
                    .text_color(if on { t.accent_text } else { t.text_secondary })
                    .cursor_pointer()
                    .child(Icon::new(kind_icon(k)).size(t.icon_md).color(if on { t.accent } else { t.text_faint }))
                    .child(div().max_w_full().truncate().child(k.label()))
                    .on_click(cx.listener(move |this, _, _, cx| this.choose_chart(What::Kind, k.stored(), cx))),
            );
        }
        let axes = c.kind.axes();
        let mut body = div().flex().flex_col().child(kinds);
        for o in c.options(&db) {
            let what = o.what;
            body = match what {
                What::Kind => continue,
                What::Theme => body.child(self.chart_colors(t, &o, cx)),
                _ if o.choices.is_empty() => {
                    let weak = cx.entity().downgrade();
                    let turn = Switch::new(SharedString::from(format!("dbc-s-{}", what.stored())), o.on()).on_change(move |v, _, cx| {
                        weak.update(cx, |this, cx| this.choose_chart(what, if v { "1" } else { "" }, cx)).ok();
                    });
                    body.child(row(o.label, turn.into_any_element()))
                }
                _ => {
                    let says = o.says();
                    body.child(row(o.label, pick(says, what, cx)))
                }
            };
        }
        if axes {
            let mut marks = div().flex_none().border_t_1().border_color(t.border_subtle).py(t.space_2).flex().flex_col().gap(t.space_1_5).text_size(t.text_sm).text_color(t.text).child(tr!("editor-db-ui-chart-marks"));
            for (i, m) in c.marks.iter().enumerate() {
                let v = self.chart_field(&format!("v{i}"), &value::fmt_num(m.value).replace('.', folio_i18n::pick(",", ".")), &tr!("editor-db-ui-chart-mark-value"), window, cx);
                let l = self.chart_field(&format!("l{i}"), &m.label, &tr!("editor-db-ui-chart-mark-label"), window, cx);
                marks = marks.child(
                    div().flex().items_center().gap(t.space_1_5).child(div().w(t.space_8 * 2.5).flex_none().child(v)).child(div().flex_1().min_w_0().child(l)).child(
                        IconButton::new(SharedString::from(format!("dbc-md-{i}")), IconName::X).tooltip(tr!("editor-db-ui-chart-mark-drop")).on_click(cx.listener(move |this, _, _, cx| {
                            this.chart.fields.clear();
                            this.set_chart(cx, |c| {
                                if i < c.marks.len() {
                                    c.marks.remove(i);
                                }
                            });
                        })),
                    ),
                );
            }
            let top = self.figures().groups.iter().map(|g| g.value).fold(0., f64::max);
            marks = marks.child(div().flex().child(ui::tool(t, "dbc-mark", IconName::Plus, Some(tr!("editor-db-ui-chart-mark-add")), false).on_click(cx.listener(move |this, _, _, cx| {
                this.set_chart(cx, |c| c.marks.push(chart::Mark { value: (top * 0.75).round(), label: String::new() }));
            }))));
            body = body.child(marks);
        }
        let caption = self.chart_field("c0", &c.caption, &tr!("editor-db-ui-chart-caption"), window, cx);
        body = body.child(div().flex_none().border_t_1().border_color(t.border_subtle).pt(t.space_2_5).pb(if t.phone.is_some() { t.space_2 } else { t.space_8 * 2. }).text_size(t.text_sm).child(caption)); // (Quill's button is there)
        div()
            .id("db-chart-panel")
            .size_full()
            .flex()
            .flex_col()
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .px(t.space_4)
                    .pt(t.space_3)
                    .pb(t.space_2)
                    .child(div().flex_1().font_family(t.title_family()).text_size(t.text_xl).text_color(t.text_strong).child(tr!("editor-db-view-chart")))
                    .child(IconButton::new("dbc-close", IconName::X).tooltip(tr!("common-close")).on_click(cx.listener(|this, _, _, cx| this.toggle_chart_panel(false, cx)))),
            )
            .child(div().id("db-chart-panel-in").flex_1().min_h_0().flex().flex_col().overflow_y_scroll().px(t.space_4).pb(t.space_4).child(body.flex_none()))
            .into_any_element()
    }

    /// The colours, one next to the other.
    fn chart_colors(&self, t: &Tokens, o: &chart::Opt, cx: &Context<Self>) -> gpui::Div {
        let p = paint_of(t);
        let mut dots = div().flex().flex_wrap().gap(t.space_2).pt(t.space_1).pb(t.space_2_5);
        for c in &o.choices {
            let Some(th) = Theme::from_stored(&c.id) else { continue };
            let on = o.now == c.id;
            let mixed = th == Theme::Colorful;
            let r = t.icon_md / 2.;
            let part = |c: Theme| div().size(r).bg(color(chart::base(c, p)));
            dots = dots.child(
                folio_ui::tap(SharedString::from(format!("dbc-t-{}", th.stored())))
                    .size(t.control_sm)
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .border_2()
                    .border_color(if on { t.text_strong } else { gpui::transparent_black() })
                    .cursor_pointer()
                    .tooltip(folio_ui::prelude::Tooltip::text(th.label()))
                    .child(div().size(t.icon_md).rounded_full().flex().flex_wrap().when(!mixed, |d| d.bg(color(chart::base(th, p)))).when(mixed, |d| {
                        d.child(part(Theme::Green).rounded_tl(r)).child(part(Theme::Blue).rounded_tr(r)).child(part(Theme::Yellow).rounded_bl(r)).child(part(Theme::Purple).rounded_br(r))
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| this.choose_chart(What::Theme, th.stored(), cx))),
            );
        }
        div().flex_none().border_t_1().border_color(t.border_subtle).pt(t.space_2).text_size(t.text_sm).text_color(t.text).child(SharedString::from(o.label.clone())).child(dots)
    }

    fn choose_chart(&mut self, what: What, to: &str, cx: &mut Context<Self>) {
        self.change(cx, |db| {
            let id = db.active_view().id.clone();
            db.set_chart_option(&id, what, to)
        });
    }

    pub(super) fn pop_chart(&self, t: &Tokens, what: What, cx: &Context<Self>) -> Vec<AnyElement> {
        let db = self.db();
        let Some(o) = db.active_view().chart.options(db).into_iter().find(|o| o.what == what) else { return Vec::new() };
        let mut out = Vec::new();
        for c in &o.choices {
            let id = c.id.clone();
            out.push(self.item(t, format!("dbc-{}-{id}", what.stored()), c.ty.map(ui::prop_icon), &c.label, o.now == c.id, false, Box::new(move |this, _, window, cx| {
                this.close_pop(cx);
                this.choose_chart(what, &id, cx);
                window.focus(&this.focus, cx);
            }), cx));
        }
        out
    }
}

pub fn kind_icon(k: ChartKind) -> IconName {
    match k {
        ChartKind::Column => IconName::ChartColumn,
        ChartKind::Bar => IconName::ChartBar,
        ChartKind::Line => IconName::ChartLine,
        ChartKind::Donut => IconName::Donut,
        ChartKind::Number => IconName::Hash,
    }
}
