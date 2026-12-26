//! The notebook graph screen: a force-directed drawing of every page and link, with search,
//! filters, a section legend, an info card and a read-only preview of the clicked page.
//!
//! The data is read and laid out off the UI thread (`load`, `graph_layout::Runner`);
//! the drawing itself lives in `graph_canvas`.

use folio_i18n::tr;
use std::path::PathBuf;
use std::rc::Rc;
use web_time::{Duration, Instant};

use folio_ui::motion::{Edge, Presence, pop_in, present, pulse, replay_id};
use folio_ui::prelude::*;
use folio_ui::surfaces::EmptyState;
use folio_ui::tokens;
use gpui::{
    AnyElement, ClickEvent, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight, IntoElement, ParentElement, Render,
    SharedString, Styled, Subscription, Task, Window, div, prelude::*, px,
};

use crate::field::{FieldEvent, TextField};
use crate::graph_canvas::{CanvasEvent, GraphCanvas, Scene, SceneEdge, SceneNode, section_colour};
use crate::graph_layout::{Params, scatter, section_anchors};
use crate::graph_model::{self, GraphModel, fold};
use crate::graph_preview::{PagePreview, PreviewEvent, preview_width};

/// What the screen asks its owner for.
pub enum GraphEvent {
    /// Open this page in the editor.
    Open { page_id: String },
    Close,
}

enum Load {
    Loading,
    Failed(String),
    Ready,
}

pub struct GraphScreen {
    db: PathBuf,
    load: Load,
    model: Option<Rc<GraphModel>>,
    canvas: Entity<GraphCanvas>,
    search: Entity<TextField>,
    hier_on: bool,
    orphans_on: bool,
    section_off: Vec<bool>,
    hovered: Option<usize>,
    selected: Option<usize>,
    matches: Option<Vec<bool>>,
    match_count: usize,
    preview: Option<Entity<PagePreview>>,
    preview_presence: Presence,
    preview_sub: Option<Subscription>,
    started: Instant,
    /// Give the canvas the keyboard on the next frame.
    want_focus: bool,
    task: Option<Task<()>>,
    retried: bool,
    _subs: Vec<Subscription>,
}

impl EventEmitter<GraphEvent> for GraphScreen {}

impl Focusable for GraphScreen {
    fn focus_handle(&self, cx: &gpui::App) -> FocusHandle {
        self.canvas.read(cx).focus_handle(cx)
    }
}

/// Read the whole link graph (every live page, orphans included). Runs on a background thread.
pub fn load(db: &PathBuf) -> Result<GraphModel, String> {
    let work = || -> anyhow::Result<GraphModel> { Ok(GraphModel::build(crate::opener::open_reader(db)?.graph(true)?)) };
    work().map_err(|e| format!("{e:#}"))
}

/// The scene of the whole notebook.
pub fn full_scene(m: &GraphModel, hier_on: bool, on: Vec<bool>) -> Scene {
    let n = m.nodes.len();
    let scale = (n as f32 / 119.).sqrt().max(1.);
    let anchors = section_anchors(m.sections.len(), 185. * scale);
    let at = |i: usize| anchors[m.nodes[i].section];
    let init = scatter(n, 7, 90. * scale, |i| {
        let a = at(i);
        [a[0] * 0.55, a[1] * 0.55]
    });
    let nodes = m
        .nodes
        .iter()
        .map(|x| {
            let top = x.depth == 0 && x.children > 0;
            let mut r = 4. + (x.degree() as f32).sqrt() * 2.7;
            if top {
                r = r.max(8.);
            }
            SceneNode { title: x.display_title().to_string().into(), radius: r, colour: m.sections[x.section].colour, emphasis: x.depth == 0 }
        })
        .collect();
    Scene {
        nodes,
        edges: m.edges.iter().map(|e| SceneEdge { a: e.from, b: e.to, hier: e.hier }).collect(),
        init,
        anchors: (0..n).map(|i| Some(at(i))).collect(),
        fixed: vec![false; n],
        on,
        hier_on,
        params: Params::full(n),
        centre: None,
    }
}


/// The legend, against the width of the side bar.
const LEGEND_W: f32 = 0.8125;

impl GraphScreen {
    pub fn new(db: PathBuf, cx: &mut Context<Self>) -> Self {
        let canvas = cx.new(|cx| {
            let mut c = GraphCanvas::new(cx);
            // The search bar and the corner panels sit over the top and left of the drawing.
            c.set_inset([64., 40., 40., 250.]);
            c
        });
        let search = cx.new(|cx| TextField::plain("graph-search", &folio_i18n::tr!("views-graph-search-ph"), cx).icon(IconName::Search));
        let subs = vec![
            cx.subscribe(&canvas, |this, _, ev: &CanvasEvent, cx| this.on_canvas(ev, cx)),
            cx.subscribe(&search, |this, _, ev: &FieldEvent, cx| match ev {
                FieldEvent::Changed => this.search_changed(cx),
                FieldEvent::Submit => this.search_submit(cx),
                FieldEvent::Escape => {
                    this.search.update(cx, |s, cx| s.clear(cx));
                    this.want_focus = true;
                    cx.notify();
                }
            }),
        ];
        let mut this = Self {
            db,
            load: Load::Loading,
            model: None,
            canvas,
            search,
            hier_on: true,
            orphans_on: true,
            section_off: Vec::new(),
            hovered: None,
            selected: None,
            matches: None,
            match_count: 0,
            preview: None,
            preview_presence: Presence::new(false),
            preview_sub: None,
            started: Instant::now(),
            want_focus: true,
            task: None,
            retried: false,
            _subs: subs,
        };
        this.reload(cx);
        this
    }

    /// Read the link graph again (off the UI thread) and lay it out.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let db = self.db.clone();
        self.load = Load::Loading;
        self.started = Instant::now();
        self.task = Some(cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { load(&db) }).await;
            this.update(cx, |this, cx| {
                match r {
                    Ok(m) => {
                        // Links are indexed in the background after an import: a graph with pages but
                        // no links is read once more shortly after, in case the index was not ready.
                        let again = !this.retried && m.link_edges == 0 && m.nodes.len() > 1;
                        this.set_model(m, cx);
                        if again {
                            this.retried = true;
                            cx.spawn(async move |this, cx| {
                                cx.background_executor().timer(Duration::from_millis(2500)).await;
                                this.update(cx, |this, cx| this.reload(cx)).ok();
                            })
                            .detach();
                        }
                    }
                    Err(e) => this.load = Load::Failed(e),
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn node_on(&self, m: &GraphModel, i: usize) -> bool {
        let n = &m.nodes[i];
        (self.orphans_on || !n.orphan()) && !self.section_off.get(n.section).copied().unwrap_or(false)
    }

    fn on_vec(&self, m: &GraphModel) -> Vec<bool> {
        (0..m.nodes.len()).map(|i| self.node_on(m, i)).collect()
    }

    fn set_model(&mut self, m: GraphModel, cx: &mut Context<Self>) {
        crate::trace!(
            "graph: {} pages, {} links read in {:.0} ms",
            m.nodes.len(),
            m.link_edges,
            self.started.elapsed().as_secs_f64() * 1e3
        );
        self.section_off = vec![false; m.sections.len()];
        let m = Rc::new(m);
        let on = self.on_vec(&m);
        let scene = full_scene(&m, self.hier_on, on);
        let paced = !tokens(cx).reduce_motion;
        self.canvas.update(cx, |c, cx| c.set_scene(scene, paced, false, cx));
        self.model = Some(m);
        self.load = Load::Ready;
        self.hovered = None;
        self.selected = None;
        self.matches = None;
    }

    fn visible_counts(&self) -> (usize, usize) {
        let Some(m) = &self.model else { return (0, 0) };
        let on = self.on_vec(m);
        let pages = on.iter().filter(|x| **x).count();
        let links = m.edges[..m.link_edges].iter().filter(|e| on[e.from as usize] && on[e.to as usize]).count();
        (pages, links)
    }

    // -- what the canvas reports ------------------------------------------------------------

    fn on_canvas(&mut self, ev: &CanvasEvent, cx: &mut Context<Self>) {
        match *ev {
            CanvasEvent::Hover(h) => {
                self.hovered = h;
                cx.notify();
            }
            CanvasEvent::Click(i) => self.select(i, cx),
            CanvasEvent::DoubleClick(i) => self.open_node(i, cx),
            CanvasEvent::Background => self.close_preview(cx),
            CanvasEvent::Escape => self.close_preview(cx),
            CanvasEvent::Enter => {
                if let Some(i) = self.selected.or(self.hovered) {
                    self.open_node(i, cx);
                }
            }
        }
    }

    fn open_node(&mut self, i: usize, cx: &mut Context<Self>) {
        if let Some(n) = self.model.as_ref().and_then(|m| m.nodes.get(i)) {
            cx.emit(GraphEvent::Open { page_id: n.id.clone() });
        }
    }

    /// A node was clicked: show its page beside the graph.
    fn select(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(m) = self.model.clone() else { return };
        let Some(n) = m.nodes.get(i) else { return };
        self.selected = Some(i);
        let w = preview_width(tokens(cx));
        self.canvas.update(cx, |c, cx| {
            c.set_selected(Some(i), cx);
            c.reveal(i, f32::from(w), cx);
        });
        if self.preview.as_ref().is_some_and(|p| p.read(cx).page_id() == n.id) && self.preview_presence.is_open() {
            cx.notify();
            return;
        }
        let (db, id, title, emoji, trail) = (self.db.clone(), n.id.clone(), n.title.clone(), n.emoji.clone(), m.trail(i));
        let view = cx.new(|cx| PagePreview::new(db, id, title, emoji, trail, cx));
        self.preview_sub = Some(cx.subscribe(&view, |this, _, ev: &PreviewEvent, cx| match ev {
            PreviewEvent::Close => this.close_preview(cx),
            PreviewEvent::Open => {
                if let Some(i) = this.selected {
                    this.open_node(i, cx);
                }
            }
        }));
        self.preview = Some(view);
        let hold = tokens(cx).motion_base;
        self.preview_presence.set(true, hold, cx);
        cx.notify();
    }

    fn close_preview(&mut self, cx: &mut Context<Self>) {
        let was = self.selected.take().is_some();
        self.canvas.update(cx, |c, cx| c.set_selected(None, cx));
        if self.preview_presence.is_open() {
            let hold = tokens(cx).motion_base;
            self.preview_presence.set(false, hold, cx);
        }
        if was {
            cx.notify();
        }
    }

    // -- filters and search -----------------------------------------------------------------

    fn apply_filter(&mut self, cx: &mut Context<Self>) {
        let Some(m) = self.model.clone() else { return };
        let on = self.on_vec(&m);
        let hier = self.hier_on;
        self.canvas.update(cx, |c, cx| c.set_filter(on, hier, cx));
        self.search_changed(cx);
        if self.selected.is_some_and(|i| !self.node_on(&m, i)) {
            self.close_preview(cx);
        }
        cx.notify();
    }

    fn search_changed(&mut self, cx: &mut Context<Self>) {
        let q = fold(self.search.read(cx).value().trim());
        let Some(m) = self.model.clone() else { return };
        if q.is_empty() {
            self.matches = None;
            self.match_count = 0;
        } else {
            let v: Vec<bool> = (0..m.nodes.len()).map(|i| self.node_on(&m, i) && fold(&m.nodes[i].title).contains(&q)).collect();
            self.match_count = v.iter().filter(|x| **x).count();
            self.matches = Some(v);
        }
        let ms = self.matches.clone();
        self.canvas.update(cx, |c, cx| c.set_matches(ms, cx));
        cx.notify();
    }

    fn search_submit(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<usize> = self.matches.as_ref().map(|m| m.iter().enumerate().filter(|(_, x)| **x).map(|(i, _)| i).collect()).unwrap_or_default();
        self.canvas.update(cx, |c, cx| c.focus_nodes(&ids, cx));
    }

    // -- pieces -----------------------------------------------------------------------------

    fn chip(&self, id: &'static str, label: &'static str, on: bool, t: &folio_ui::Tokens, cx: &mut Context<Self>, f: impl Fn(&mut Self, &mut Context<Self>) + 'static) -> AnyElement {
        div()
            .id(id)
            .occlude()
            .flex()
            .flex_none()
            .items_center()
            .gap(t.space_2_5)
            .h(t.control_field)
            .px(t.space_3)
            .rounded(t.radius_full)
            .bg(t.surface_raised)
            .border_1()
            .border_color(t.border)
            .shadow_sm()
            .text_size(t.text_meta)
            .text_color(t.text_secondary)
            .cursor_pointer()
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| f(this, cx)))
            .child(label)
            .child(Switch::new((id, 1usize), on))
            .into_any_element()
    }

    fn legend(&self, m: &GraphModel, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        if t.phone.is_some() {
            return self.legend_strip(m, t, cx);
        }
        let mut col = div()
            .occlude()
            .absolute()
            .left(t.space_4)
            .bottom(t.space_4)
            .w(t.sidebar_width * LEGEND_W)
            .flex()
            .flex_col()
            .gap(t.space_0_5)
            .p(t.space_2)
            .rounded(t.radius_lg)
            .bg(t.surface_raised)
            .border_1()
            .border_color(t.border)
            .shadow_sm()
            .child(
                div()
                    .px(t.space_2)
                    .pt(t.space_0_5)
                    .pb(t.space_1)
                    .text_size(t.text_caption)
                    .text_color(t.text_faint)
                    .child(folio_i18n::tr_static!("views-graph-legend-sections")),
            );
        for (si, s) in m.sections.iter().enumerate() {
            let off = self.section_off.get(si).copied().unwrap_or(false);
            let colour = section_colour(t, s.colour);
            let hv = t.surface_hover;
            let dot = {
                let d = div().flex_none().size(t.space_2_5).rounded(t.radius_full);
                if off { d.border_1().border_color(colour).m(px(1.)).size(t.space_2) } else { d.bg(colour) }
            };
            col = col.child(
                folio_ui::tap(("gl-sec", si))
                    .flex()
                    .items_center()
                    .gap(t.space_2_5)
                    .h(t.control_sm)
                    .px(t.space_2)
                    .rounded(t.radius_sm)
                    .cursor_pointer()
                    .hover(move |s| s.bg(hv))
                    .when(off, |d| d.opacity(0.5))
                    .text_size(t.text_meta)
                    .text_color(t.text_secondary)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(v) = this.section_off.get_mut(si) {
                            *v = !*v;
                        }
                        this.apply_filter(cx);
                    }))
                    .child(dot)
                    .child(div().flex_1().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().child(SharedString::from(s.name.clone())))
                    .child(div().text_size(t.text_caption).text_color(t.text_faint).child(s.count.to_string())),
            );
        }
        col = col.child(
            div()
                .flex()
                .items_center()
                .gap(t.space_2_5)
                .mt(t.space_1)
                .px(t.space_2)
                .pt(t.space_1_5)
                .pb(t.space_0_5)
                .border_t_1()
                .border_color(t.border_subtle)
                .text_size(t.text_xs)
                .text_color(t.text_faint)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.space_1_5)
                        .child(div().w(t.space_4).h(px(1.)).bg(t.text_faint))
                        .child(folio_i18n::tr_static!("views-graph-legend-link")),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.space_1_5)
                        .child(div().w(t.space_4).h(px(2.5)).rounded(px(1.)).bg(t.text_muted))
                        .child(folio_i18n::tr_static!("views-graph-legend-folder")),
                ),
        );
        col.into_any_element()
    }

    /// The sections on a phone: a line at the bottom that slides, as the card covered half of the graph.
    fn legend_strip(&self, m: &GraphModel, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let mut row = div().id("gl-strip").occlude().absolute().left_0().right_0().bottom_0().flex().items_center().gap(t.space_1_5).px(t.space_4).py(t.space_2).map(folio_ui::touch::sideways);
        for (si, s) in m.sections.iter().enumerate() {
            let off = self.section_off.get(si).copied().unwrap_or(false);
            row = row.child(
                folio_ui::tap(("gl-sec", si))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(t.space_1_5)
                    .h(t.control_md)
                    .px(t.space_3)
                    .rounded(t.radius_full)
                    .bg(t.surface_raised)
                    .border_1()
                    .border_color(t.border)
                    .when(off, |d| d.opacity(0.5))
                    .text_size(t.text_meta)
                    .text_color(t.text_secondary)
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(v) = this.section_off.get_mut(si) {
                            *v = !*v;
                        }
                        this.apply_filter(cx);
                    }))
                    .child(div().flex_none().size(t.space_2).rounded(t.radius_full).bg(section_colour(t, s.colour)))
                    .child(div().max_w(px(180.)).truncate().child(SharedString::from(s.name.clone())))
                    .child(div().text_size(t.text_caption).text_color(t.text_faint).child(s.count.to_string())),
            );
        }
        row.into_any_element()
    }

    fn zoom_buttons(&self, t: &folio_ui::Tokens, right: gpui::Pixels) -> AnyElement {
        let c1 = self.canvas.clone();
        let c2 = self.canvas.clone();
        let c3 = self.canvas.clone();
        div()
            .occlude()
            .absolute()
            .right(right)
            .bottom(if t.phone.is_some() { px(60.) } else { t.space_4 })
            .flex()
            .flex_col()
            .rounded(t.radius_lg)
            .bg(t.surface_raised)
            .border_1()
            .border_color(t.border)
            .shadow_sm()
            .overflow_hidden()
            .child(IconButton::new("gz-in", IconName::Plus).tooltip(folio_i18n::tr_static!("views-canvas-zoom-in")).on_click(move |_, _, cx| c1.update(cx, |c, cx| c.zoom_by(1.4, cx))))
            .child(div().h(px(1.)).bg(t.border_subtle))
            .child(IconButton::new("gz-out", IconName::Minus).tooltip(folio_i18n::tr_static!("views-canvas-zoom-out")).on_click(move |_, _, cx| c2.update(cx, |c, cx| c.zoom_by(1. / 1.4, cx))))
            .child(div().h(px(1.)).bg(t.border_subtle))
            .child(IconButton::new("gz-fit", IconName::Maximize2).tooltip(folio_i18n::tr_static!("views-graph-fit-view")).on_click(move |_, _, cx| c3.update(cx, |c, cx| c.fit(cx))))
            .into_any_element()
    }

    fn card(&self, m: &GraphModel, i: usize, t: &folio_ui::Tokens, pinned: bool) -> AnyElement {
        let n = &m.nodes[i];
        let colour = section_colour(t, m.sections[n.section].colour);
        let stat = |v: u32, label: &str| {
            div()
                .flex()
                .items_baseline()
                .gap(t.space_1)
                .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(v.to_string()))
                .child(SharedString::from(label.to_string()))
        };
        let hint = if n.orphan() {
            folio_i18n::tr!("views-graph-hint-orphan").to_string()
        } else {
            folio_i18n::tr!("views-graph-hint-node").to_string()
        };
        let card = div()
            .absolute()
            .right(t.space_4)
            .top(t.space_8 * 1.9)
            .w(t.sidebar_width + t.space_0_5 * 3.)
            .flex()
            .flex_col()
            .gap(t.space_2)
            .px(t.space_3_5)
            .py(t.space_3)
            .rounded(t.radius_lg)
            .bg(t.surface_raised)
            .border_1()
            .border_color(t.border_strong)
            .shadow(t.shadow_raised())
            .child(
                div()
                    .font_family(t.title_family())
                    .text_size(t.text_xl)
                    .line_height(gpui::relative(1.25))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.text_strong)
                    .child(SharedString::from(folio_core::icon::named(n.emoji.as_deref(), n.display_title()))),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_1_5)
                    .text_size(t.text_xs)
                    .text_color(t.text_muted)
                    .child(div().flex_none().size(t.space_2).rounded(t.radius_full).bg(colour))
                    .child(div().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().child(SharedString::from(m.trail(i)))),
            )
            .child(
                div()
                    .flex()
                    .gap(t.space_3_5)
                    .text_size(t.text_xs)
                    .text_color(t.text_faint)
                    .child(stat(n.degree(), if n.degree() == 1 { folio_i18n::tr_static!("views-graph-stat-link") } else { folio_i18n::tr_static!("views-graph-stat-links") }))
                    .child(stat(n.in_links, folio_i18n::tr_static!("views-graph-stat-in")))
                    .child(stat(n.out_links, folio_i18n::tr_static!("views-graph-stat-out"))),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_1_5)
                    .text_size(t.text_caption)
                    .text_color(t.text_faint)
                    .child(Icon::new(IconName::CornerDownLeft).size(t.icon_xs).color(t.text_faint))
                    .child(SharedString::from(hint)),
            )
            .when(pinned, |d| {
                d.child(div().text_size(t.text_caption).text_color(t.text_faint).child(folio_i18n::tr_static!("views-graph-pinned")))
            });
        pop_in(card, replay_id("graph-card", i), t).into_any_element()
    }

    fn skeleton(&self, t: &folio_ui::Tokens, message: &str) -> AnyElement {
        // A ring of faint discs breathing while the layout is computed.
        let mut ring = div().relative().w(px(260.)).h(px(180.));
        let spots = [(0.50, 0.5, 18.), (0.18, 0.28, 10.), (0.80, 0.22, 12.), (0.30, 0.78, 9.), (0.72, 0.74, 14.), (0.08, 0.62, 7.), (0.92, 0.55, 8.), (0.5, 0.1, 8.)];
        for (k, (x, y, r)) in spots.iter().enumerate() {
            let dot = div().absolute().left(px(260. * x - r)).top(px(180. * y - r)).size(px(r * 2.)).rounded(t.radius_full).bg(t.border);
            ring = ring.child(pulse(dot, ("graph-skel", k), t, 0.35));
        }
        div()
            .absolute()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(t.space_4)
            .child(ring)
            .child(div().w(px(200.)).child(ProgressBar::new(0.4).animated("graph-load")))
            .child(div().text_size(t.text_sm).text_color(t.text_faint).child(SharedString::from(message.to_string())))
            .into_any_element()
    }
}

impl Render for GraphScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        if self.want_focus {
            self.want_focus = false;
            window.focus(&self.canvas.read(cx).focus_handle(cx), cx);
        }
        if !self.preview_presence.mounted() && self.preview.is_some() {
            self.preview = None;
            self.preview_sub = None;
        }
        let phone = t.phone.is_some();
        // What covers the graph: the search on top and the sections, beside it or under it.
        self.canvas.update(cx, |c, _| c.set_inset(if phone { [150., 24., 60., 24.] } else { [64., 40., 40., 250.] }));
        let (pages, links) = self.visible_counts();
        let (ready, settled, hovered_pinned) = {
            let canvas = self.canvas.read(cx);
            (canvas.ready(), canvas.settled(), self.hovered.or(self.selected).is_some_and(|i| canvas.is_pinned(i)))
        };
        let preview_open = self.preview_presence.mounted();
        let pw = preview_width(&t);
        let right = if preview_open { pw + t.space_4 } else { t.space_4 };

        let mut counts = div().flex().items_center().gap(t.space_1_5).text_size(t.text_meta).text_color(t.text_faint).child(SharedString::from(
            format!("{} · {}", tr!("views-graph-n-pages", count = pages), tr!("views-graph-n-links", count = links)),
        ));
        if matches!(self.load, Load::Ready) && ready && !settled {
            counts = counts.child(Icon::new(IconName::LoaderCircle).size(t.icon_xs).color(t.text_faint).spin(true)).child(folio_i18n::tr_static!("views-graph-laying-out"));
        }
        let header = div()
            .flex_none()
            .w_full()
            .h(t.toolbar_height)
            .flex()
            .items_center()
            .gap(t.space_3_5)
            .px(t.space_4)
            .border_b_1()
            .border_color(t.border_subtle)
            // (a phone already has the title and the way back over it)
            .children((!phone).then(|| {
                div()
                    .font_family(t.title_family())
                    .text_size(t.text_xl + px(1.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.text_strong)
                    .child(folio_i18n::tr_static!("views-graph-title"))
            }))
            .when(matches!(self.load, Load::Ready), |d| d.child(counts))
            .child(div().flex_1())
            .children((!phone).then(|| {
                Button::new("graph-close", folio_i18n::tr_static!("views-graph-close"))
                    .ghost()
                    .sm()
                    .icon(IconName::X)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(GraphEvent::Close)))
            }));

        let mut stage = div().flex_1().min_h_0().w_full().relative().bg(t.bg_content).overflow_hidden();
        stage = stage.child(div().absolute().size_full().child(self.canvas.clone()));

        match &self.load {
            Load::Loading => stage = stage.child(self.skeleton(&t, folio_i18n::tr_static!("views-graph-reading-links"))),
            Load::Failed(e) => {
                stage = stage.child(
                    div().absolute().size_full().flex().items_center().justify_center().child(
                        EmptyState::new(IconName::CircleAlert, folio_i18n::tr_static!("views-graph-err-title"))
                            .description(SharedString::from(e.clone()))
                            .action(
                                Button::new("graph-retry", folio_i18n::tr_static!("common-retry"))
                                    .outline()
                                    .sm()
                                    .on_click(cx.listener(|this, _, _, cx| this.reload(cx))),
                            ),
                    ),
                );
            }
            Load::Ready => {
                let m = self.model.clone().expect("model");
                if m.nodes.is_empty() {
                    stage = stage.child(
                        div().absolute().size_full().flex().items_center().justify_center().child(
                            EmptyState::new(IconName::GitBranch, folio_i18n::tr_static!("views-graph-empty-title"))
                                .description(folio_i18n::tr_static!("views-graph-empty-desc")),
                        ),
                    );
                } else {
                    if !ready {
                        stage = stage.child(self.skeleton(&t, folio_i18n::tr_static!("views-graph-laying-out")));
                    } else if pages == 0 {
                        stage = stage.child(
                            div().absolute().size_full().flex().items_center().justify_center().child(
                                div().occlude().child(
                                    EmptyState::new(IconName::Link, folio_i18n::tr_static!("views-graph-no-links-title"))
                                        .description(folio_i18n::tr_static!("views-graph-no-links-desc"))
                                        .action(
                                            Button::new("graph-orph-on", folio_i18n::tr_static!("views-graph-include-orphans"))
                                                .outline()
                                                .sm()
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.orphans_on = true;
                                                    this.apply_filter(cx);
                                                })),
                                        ),
                                ),
                            ),
                        );
                    }
                    let q_active = !self.search.read(cx).is_empty();
                    let count_label = if q_active {
                        Some(tr!("views-graph-matches", count = self.match_count))
                    } else {
                        None
                    };
                    let field = div()
                        .occlude()
                        .relative()
                        .map(|d| if phone { d.w_full() } else { d.w(t.sidebar_width + t.space_1 * 1.) })
                        .child(self.search.clone())
                        .children(count_label.map(|c| {
                            div()
                                .absolute()
                                .right(t.space_3)
                                .top_0()
                                .h_full()
                                .flex()
                                .items_center()
                                .text_size(t.text_caption)
                                .text_color(t.text_faint)
                                .child(SharedString::from(c))
                        }));
                    let bar = div()
                        .absolute()
                        .top(t.space_3_5)
                        .left(t.space_4)
                        .right(right)
                        .flex()
                        .when(t.phone.is_some(), |d| d.flex_wrap())
                        .items_center()
                        .gap(t.space_2)
                        .child(field)
                        .when(t.phone.is_none(), |d| d.child(div().flex_1()))
                        .child(self.chip("gc-orph", folio_i18n::tr_static!("views-graph-include-orphans"), self.orphans_on, &t, cx, |this, cx| {
                            this.orphans_on = !this.orphans_on;
                            this.apply_filter(cx);
                        }))
                        .child(self.chip("gc-hier", folio_i18n::tr_static!("views-graph-folder-hier"), self.hier_on, &t, cx, |this, cx| {
                            this.hier_on = !this.hier_on;
                            this.apply_filter(cx);
                        }));
                    // (Quill's button floats in that corner)
                    let quill = if preview_open || phone { 0. } else { crate::quill::inline_view::hub(cx).map_or(0., |h| h.read(cx).look.button_width()) };
                    let quill = px(quill);
                    stage = stage.child(bar).child(self.legend(&m, &t, cx)).child(self.zoom_buttons(&t, right + quill));
                    if !preview_open && let Some(i) = self.hovered.or(self.selected) {
                        stage = stage.child(self.card(&m, i, &t, hovered_pinned));
                    }
                    if !preview_open && window.viewport_size().width > px(1180.) {
                        stage = stage.child(
                            div().absolute().left(t.space_4 + LEGEND_W * t.sidebar_width + t.space_3).right(right + quill + t.space_10 + t.space_3).bottom(t.space_4 + px(2.)).flex().justify_center().child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .px(t.space_3)
                                    .py(t.space_1)
                                    .rounded(t.radius_full)
                                    .bg(t.surface_raised)
                                    .border_1()
                                    .border_color(t.border)
                                    .text_size(t.text_xs)
                                    .text_color(t.text_faint)
                                    .whitespace_nowrap()
                                    .child(folio_i18n::tr_static!("views-graph-help")),
                            ),
                        );
                    }
                }
            }
        }
        if let Some(p) = &self.preview
            && let Some(el) = present(
                &self.preview_presence,
                div().absolute().top_0().bottom_0().right_0().map(|d| if phone { d.left_0() } else { d.w(pw) }).child(p.clone()),
                "graph-preview-slide",
                &t,
                Edge::Left,
                t.space_6,
                cx,
            )
        {
            stage = stage.child(el);
        }
        div().size_full().flex().flex_col().bg(t.bg_content).child(header).child(stage)
    }
}
