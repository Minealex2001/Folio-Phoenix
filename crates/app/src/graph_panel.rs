//! The "Grafo" tab of the right panel: the neighbourhood of the page that is open, as a small
//! graph (depth 1 to 3 hops, optional folder edges, at most 40 pages) and a list of the connected
//! pages that follows the pointer.
//!
//! A click on a node moves the graph to that page (the arrow button goes back); a double click, or
//! the arrow in the list, opens the page. A page preview does not fit a 340 px panel and would hide
//! the page being edited, so the preview of the notebook graph is not repeated here.
//!
//! The link graph is read once per visit of the tab (off the UI thread), refreshed after saves, and
//! every neighbourhood is computed from it in memory.

use folio_i18n::tr;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use folio_ui::forms::Slider;
use folio_ui::motion::{fade_in, replay_id};
use folio_ui::prelude::*;
use folio_ui::surfaces::EmptyState;
use folio_ui::tokens;
use gpui::{
    AnyElement, ClickEvent, Context, Entity, EventEmitter, FontWeight, IntoElement, ParentElement, Render, SharedString, Styled, Task,
    Window, div, prelude::*, px,
};

use crate::app::{Dest, FolioApp};
use crate::graph_canvas::{CanvasEvent, GraphCanvas, Mode, Scene, SceneEdge, SceneNode, section_colour};
use crate::graph_layout::{Params, Rng};
use crate::graph_model::{self, GraphModel, Local, neighbourhood};

/// The right panel's fourth tab (see `side_screens` and `links_view` for the first three).
pub const TAB_GRAPH: usize = 3;

/// Pages drawn at most.
const MAX_NODES: usize = 40;
const REFRESH_DEBOUNCE: Duration = Duration::from_millis(900);

pub enum GraphPanelEvent {
    Open { page_id: String, new_tab: bool },
}

pub struct GraphPanel {
    db: Option<PathBuf>,
    model: Option<Rc<GraphModel>>,
    error: Option<String>,
    loading: bool,
    /// The page open in the editor.
    page_id: Option<String>,
    /// The page the graph is centred on (it can wander from `page_id`).
    centre: Option<String>,
    back: Vec<String>,
    depth: u8,
    hier: bool,
    /// What is drawn: model indices of the canvas nodes, hops, and the total before the cap.
    local: Option<Local>,
    canvas: Entity<GraphCanvas>,
    list_hover: Option<usize>,
    open: bool,
    visible: bool,
    dirty_at: Option<Instant>,
    generation: u64,
    epoch: usize,
    task: Option<Task<()>>,
    _sub: gpui::Subscription,
}

impl EventEmitter<GraphPanelEvent> for GraphPanel {}

impl GraphPanel {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let canvas = cx.new(|cx| {
            let mut c = GraphCanvas::new(Mode::Local, cx);
            c.set_inset([34., 30., 30., 30.]);
            c
        });
        let sub = cx.subscribe(&canvas, |this, _, ev: &CanvasEvent, cx| this.on_canvas(ev, cx));
        Self {
            db: None,
            model: None,
            error: None,
            loading: false,
            page_id: None,
            centre: None,
            back: Vec::new(),
            depth: 2,
            hier: false,
            local: None,
            canvas,
            list_hover: None,
            open: false,
            visible: false,
            dirty_at: None,
            generation: 0,
            epoch: 0,
            task: None,
            _sub: sub,
        }
    }

    /// A notebook was opened (or closed: `None`).
    pub fn set_db(&mut self, db: Option<PathBuf>, cx: &mut Context<Self>) {
        self.reset(cx);
        self.db = db;
    }

    /// Forget everything read from the notebook (another notebook opens, or the app locks).
    pub fn reset(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        self.task = None;
        self.model = None;
        self.local = None;
        self.error = None;
        self.loading = false;
        self.db = None;
        self.page_id = None;
        self.centre = None;
        self.back.clear();
        self.dirty_at = None;
        self.canvas.update(cx, |c, cx| c.set_scene(empty_scene(), true, false, cx));
        cx.notify();
    }

    /// The page shown in the editor changed.
    pub fn show_page(&mut self, page: Option<String>, cx: &mut Context<Self>) {
        if self.page_id == page {
            return;
        }
        self.page_id = page.clone();
        self.centre = page;
        self.back.clear();
        self.epoch += 1;
        if self.visible {
            self.rebuild(false, cx);
        }
        cx.notify();
    }

    /// Whether the side panel is open and showing this tab.
    pub fn set_state(&mut self, open: bool, visible: bool, cx: &mut Context<Self>) {
        let visible = visible && open;
        if self.open == open && self.visible == visible {
            return;
        }
        self.open = open;
        let became_visible = visible && !self.visible;
        self.visible = visible;
        if became_visible {
            self.epoch += 1;
            self.centre = self.page_id.clone();
            self.back.clear();
            self.refresh(cx);
        } else if !visible {
            // Out of sight: the layout thread has nothing to do and the data can go.
            self.canvas.update(cx, |c, cx| c.set_scene(empty_scene(), true, false, cx));
            self.local = None;
        }
        cx.notify();
    }

    /// Something was saved.
    pub fn mark_dirty(&mut self) {
        if self.visible {
            self.dirty_at = Some(Instant::now());
        }
    }

    /// Runs every 120 ms.
    pub fn tick(&mut self, cx: &mut Context<Self>) {
        if let Some(t) = self.dirty_at
            && t.elapsed() >= REFRESH_DEBOUNCE
        {
            self.dirty_at = None;
            self.refresh(cx);
        }
    }

    /// Read the link graph again (the drawing stays up until the new one arrives).
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(db) = self.db.clone() else { return };
        self.generation += 1;
        let generation = self.generation;
        self.loading = self.model.is_none();
        self.task = Some(cx.spawn(async move |this, cx| {
            let t0 = Instant::now();
            let r = cx.background_spawn(async move { graph_model::load(&db) }).await;
            this.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                this.loading = false;
                match r {
                    Ok(m) => {
                        crate::trace!("graph panel: link graph read in {:.0} ms", t0.elapsed().as_secs_f64() * 1e3);
                        this.error = None;
                        let first = this.local.is_none();
                        this.model = Some(Rc::new(m));
                        this.rebuild(!first, cx);
                    }
                    Err(e) => this.error = Some(e),
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    /// Lay out the neighbourhood of the current centre; pages that stay keep their place.
    fn rebuild(&mut self, _keep_view: bool, cx: &mut Context<Self>) {
        let (Some(m), Some(centre_id)) = (self.model.clone(), self.centre.clone()) else { return };
        let Some(ci) = m.index_of(&centre_id) else {
            self.local = None;
            self.canvas.update(cx, |c, cx| c.set_scene(empty_scene(), true, false, cx));
            return;
        };
        let local = neighbourhood(&m, ci as usize, self.depth, self.hier, MAX_NODES);
        // Old positions (by model index), shifted so the new centre sits at the origin.
        let old: HashMap<u32, [f32; 2]> = match &self.local {
            Some(l) => {
                let pos = self.canvas.read(cx).positions();
                l.nodes.iter().zip(pos).map(|(i, p)| (*i, *p)).collect()
            }
            None => HashMap::new(),
        };
        let shift = old.get(&ci).copied().unwrap_or([0., 0.]);
        let mut rng = Rng(3 + self.depth as u64);
        let n = local.nodes.len();
        let mut init = Vec::with_capacity(n);
        for (k, &mi) in local.nodes.iter().enumerate() {
            if k == 0 {
                init.push([0., 0.]);
                continue;
            }
            let p = match old.get(&mi) {
                Some(p) => [p[0] - shift[0], p[1] - shift[1]],
                None => {
                    // Start next to a neighbour that is already placed.
                    let mut base = [0., 0.];
                    for &j in m.link_neighbours(mi as usize).iter().chain(m.hier_neighbours(mi as usize)) {
                        if let Some(q) = old.get(&j) {
                            base = [q[0] - shift[0], q[1] - shift[1]];
                        }
                    }
                    [base[0] + (rng.unit() - 0.5) * 40. + 1., base[1] + (rng.unit() - 0.5) * 40.]
                }
            };
            init.push(p);
        }
        let nodes: Vec<SceneNode> = local
            .nodes
            .iter()
            .enumerate()
            .map(|(k, &mi)| {
                let x = &m.nodes[mi as usize];
                let r = if k == 0 { 11. } else { 4.5 + (x.degree() as f32).sqrt() * 1.9 };
                SceneNode { title: x.display_title().to_string().into(), radius: r, colour: m.sections[x.section].colour, emphasis: k == 0 }
            })
            .collect();
        let mut fixed = vec![false; n];
        fixed[0] = true;
        let aspect = self.canvas.read(cx).aspect();
        let scene = Scene {
            nodes,
            edges: local.edges.iter().map(|&(a, b, h)| SceneEdge { a, b, hier: h }).collect(),
            init,
            anchors: vec![None; n],
            fixed,
            on: vec![true; n],
            hier_on: self.hier,
            params: Params::local(aspect),
            centre: Some(0),
        };
        let paced = !tokens(cx).reduce_motion;
        self.list_hover = None;
        self.canvas.update(cx, |c, cx| c.set_scene(scene, paced, false, cx));
        self.local = Some(local);
    }

    // -- input ----------------------------------------------------------------------------------

    fn on_canvas(&mut self, ev: &CanvasEvent, cx: &mut Context<Self>) {
        match *ev {
            CanvasEvent::Hover(h) => {
                if self.list_hover != h {
                    self.list_hover = h;
                    cx.notify();
                }
            }
            CanvasEvent::Click(k) => self.recentre(k, cx),
            CanvasEvent::DoubleClick(k) => self.open_node(k, false, cx),
            CanvasEvent::Enter => {
                if let Some(k) = self.list_hover {
                    self.open_node(k, false, cx);
                }
            }
            CanvasEvent::Background | CanvasEvent::Escape => {}
        }
    }

    fn page_id_of(&self, k: usize) -> Option<String> {
        let (m, l) = (self.model.as_ref()?, self.local.as_ref()?);
        l.nodes.get(k).map(|&mi| m.nodes[mi as usize].id.clone())
    }

    fn open_node(&mut self, k: usize, new_tab: bool, cx: &mut Context<Self>) {
        if let Some(id) = self.page_id_of(k) {
            cx.emit(GraphPanelEvent::Open { page_id: id, new_tab });
        }
    }

    /// Move the graph to the page of node `k`.
    fn recentre(&mut self, k: usize, cx: &mut Context<Self>) {
        if k == 0 {
            return;
        }
        let Some(id) = self.page_id_of(k) else { return };
        if let Some(cur) = self.centre.take() {
            self.back.push(cur);
        }
        self.centre = Some(id);
        self.epoch += 1;
        self.rebuild(true, cx);
        cx.notify();
    }

    fn go_back(&mut self, cx: &mut Context<Self>) {
        if let Some(prev) = self.back.pop() {
            self.centre = Some(prev);
            self.epoch += 1;
            self.rebuild(true, cx);
            cx.notify();
        }
    }

    fn set_depth(&mut self, d: u8, cx: &mut Context<Self>) {
        if d != self.depth {
            self.depth = d;
            self.rebuild(true, cx);
            cx.notify();
        }
    }

    fn set_hier(&mut self, on: bool, cx: &mut Context<Self>) {
        if on != self.hier {
            self.hier = on;
            self.rebuild(true, cx);
            cx.notify();
        }
    }

    // -- drawing ----------------------------------------------------------------------------------

    fn list_row(&self, k: usize, m: &GraphModel, l: &Local, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let n = &m.nodes[l.nodes[k] as usize];
        let hop = l.hop[k];
        let dist = tr!("views-graph-dist", hop = hop);
        let colour = section_colour(t, m.sections[n.section].colour);
        let on = self.list_hover == Some(k);
        let (hv, canvas) = (t.surface_hover, self.canvas.clone());
        let group: SharedString = format!("gl-row-{k}").into();
        div()
            .id(("gl-row", k))
            .group(group.clone())
            .flex()
            .items_center()
            .gap(t.space_2)
            .h(t.tree_row)
            .px(t.space_2)
            .rounded(t.radius_sm)
            .cursor_pointer()
            .text_size(t.text_sm)
            .text_color(if on { t.text_strong } else { t.text_secondary })
            .when(on, |d| d.bg(hv))
            .hover(move |s| s.bg(hv))
            .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                let h = over.then_some(k);
                if this.list_hover != h {
                    this.list_hover = h;
                    canvas.update(cx, |c, cx| c.set_hover(h, cx));
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                if ev.modifiers().control || ev.modifiers().platform {
                    this.open_node(k, true, cx);
                } else {
                    this.recentre(k, cx);
                }
            }))
            .child(div().flex_none().size(t.space_2).rounded(t.radius_full).bg(colour))
            .child(div().flex_1().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().child(SharedString::from(n.display_title().to_string())))
            .child(
                div()
                    .flex_none()
                    .text_size(t.text_caption)
                    .text_color(t.text_faint)
                    .group_hover(group, |s| s.opacity(0.))
                    .child(SharedString::from(dist)),
            )
            .into_any_element()
    }

    fn open_button(&self, k: usize, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let _ = t;
        IconButton::new(("gl-open", k), IconName::ArrowUpRight)
            .sm()
            .tooltip(folio_i18n::tr_static!("views-graph-open-page"))
            .on_click(cx.listener(move |this, _, _, cx| this.open_node(k, false, cx)))
            .into_any_element()
    }
}

fn empty_scene() -> Scene {
    Scene {
        nodes: vec![],
        edges: vec![],
        init: vec![],
        anchors: vec![],
        fixed: vec![],
        on: vec![],
        hier_on: false,
        params: Params::local(1.),
        centre: None,
    }
}

impl Render for GraphPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        let col = div().w_full().flex().flex_col().gap(t.space_3);
        if self.page_id.is_none() {
            return col
                .child(div().text_size(t.text_sm).text_color(t.text_faint).child(folio_i18n::tr_static!("views-graph-open-hint")))
                .into_any_element();
        }
        if let Some(e) = &self.error {
            return col
                .child(div().text_size(t.text_sm).text_color(t.danger_text).child(tr!("views-graph-err-read", error = e.to_string())))
                .child(Button::new("gl-retry", folio_i18n::tr_static!("common-retry")).outline().sm().on_click(cx.listener(|this, _, _, cx| this.refresh(cx))))
                .into_any_element();
        }
        let Some(m) = self.model.clone() else {
            return col
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.space_2)
                        .text_size(t.text_sm)
                        .text_color(t.text_faint)
                        .child(Icon::new(IconName::LoaderCircle).size(t.icon_sm).color(t.text_faint).spin(true))
                        .child(folio_i18n::tr_static!("views-graph-reading")),
                )
                .into_any_element();
        };
        let centre_title: SharedString = self
            .centre
            .as_ref()
            .and_then(|id| m.index_of(id))
            .map(|i| SharedString::from(m.nodes[i as usize].display_title().to_string()))
            .unwrap_or_else(|| folio_i18n::tr!("views-graph-this-page").into());
        let me = cx.entity();
        let me2 = cx.entity();
        let header = div()
            .flex()
            .flex_col()
            .gap(t.space_2_5)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .child(div().flex_none().text_size(t.text_xs).text_color(t.text_faint).child(folio_i18n::tr_static!("views-graph-around")))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .font_family(t.title_family())
                            .text_size(t.text_lg)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text_strong)
                            .child(centre_title),
                    )
                    .when(!self.back.is_empty(), |d| {
                        d.child(
                            IconButton::new("gl-back", IconName::ArrowLeft)
                                .sm()
                                .tooltip(folio_i18n::tr_static!("views-graph-back-prev"))
                                .on_click(cx.listener(|this, _, _, cx| this.go_back(cx))),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_3)
                    .child(div().flex_none().text_size(t.text_xs).text_color(t.text_faint).child(folio_i18n::tr_static!("views-graph-depth")))
                    .child(
                        div().flex_1().child(Slider::new("gl-depth", 1, 3, self.depth as u32).on_change(move |v, _, cx| {
                            me.update(cx, |this, cx| this.set_depth(v as u8, cx));
                        })),
                    )
                    .child(
                        div()
                            .flex_none()
                            .w(t.space_10)
                            .flex()
                            .justify_end()
                            .text_size(t.text_xs)
                            .text_color(t.text_secondary)
                            .child(tr!("views-graph-hops", count = self.depth)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(t.text_xs)
                    .text_color(t.text_secondary)
                    .child(folio_i18n::tr_static!("views-graph-show-hier"))
                    .child(Switch::new("gl-hier", self.hier).on_change(move |on, _, cx| {
                        me2.update(cx, |this, cx| this.set_hier(on, cx));
                    })),
            );

        let shown = self.local.as_ref().map_or(0, |l| l.nodes.len());
        let total = self.local.as_ref().map_or(0, |l| l.total);
        let note = if total > shown { tr!("views-graph-showing", shown = shown, total = total) } else { tr!("views-graph-n-pages", count = shown) };
        let (c1, c2, c3) = (self.canvas.clone(), self.canvas.clone(), self.canvas.clone());
        let wrap = div()
            .relative()
            .w_full()
            .h(t.side_panel_width * 0.9)
            .flex_none()
            .rounded(t.radius_lg)
            .overflow_hidden()
            .bg(t.bg_content)
            .border_1()
            .border_color(t.border)
            .child(div().absolute().size_full().child(self.canvas.clone()))
            .child(
                div()
                    .absolute()
                    .left(t.space_2_5)
                    .top(t.space_2_5)
                    .px(t.space_2_5)
                    .py(t.space_0_5 + px(1.))
                    .rounded(t.radius_full)
                    .bg(t.surface_raised)
                    .border_1()
                    .border_color(t.border)
                    .text_size(t.text_caption)
                    .text_color(t.text_faint)
                    .child(SharedString::from(note)),
            )
            .child(
                div()
                    .occlude()
                    .absolute()
                    .right(t.space_2_5)
                    .bottom(t.space_2_5)
                    .flex()
                    .flex_col()
                    .rounded(t.radius_md)
                    .bg(t.surface_raised)
                    .border_1()
                    .border_color(t.border)
                    .overflow_hidden()
                    .child(IconButton::new("gl-zin", IconName::Plus).sm().tooltip(folio_i18n::tr_static!("views-canvas-zoom-in")).on_click(move |_, _, cx| c1.update(cx, |c, cx| c.zoom_by(1.4, cx))))
                    .child(IconButton::new("gl-zout", IconName::Minus).sm().tooltip(folio_i18n::tr_static!("views-canvas-zoom-out")).on_click(move |_, _, cx| c2.update(cx, |c, cx| c.zoom_by(1. / 1.4, cx))))
                    .child(IconButton::new("gl-zfit", IconName::Maximize2).sm().tooltip(folio_i18n::tr_static!("views-graph-fit")).on_click(move |_, _, cx| c3.update(cx, |c, cx| c.fit(cx)))),
            );

        let mut out = col.child(header).child(wrap);
        match &self.local {
            Some(l) if l.nodes.len() > 1 => {
                let mut list = div().w_full().flex().flex_col().gap(px(1.));
                for k in 1..l.nodes.len() {
                    list = list.child(
                        div()
                            .flex()
                            .items_center()
                            .child(div().flex_1().min_w_0().child(self.list_row(k, &m, l, &t, cx)))
                            .child(div().flex_none().child(self.open_button(k, &t, cx))),
                    );
                }
                out = out
                    .child(
                        div()
                            .px(t.space_2)
                            .text_size(t.text_caption)
                            .text_color(t.text_faint)
                            .child(SharedString::from(tr!("views-graph-connected", count = l.nodes.len() - 1))),
                    )
                    .child(list);
            }
            Some(_) => {
                out = out.child(
                    EmptyState::new(IconName::Link, folio_i18n::tr_static!("views-graph-no-connections"))
                        .description(folio_i18n::tr_static!("views-graph-no-connections-desc")),
                );
            }
            None if self.loading => {}
            None => {
                out = out.child(
                    div().text_size(t.text_sm).text_color(t.text_faint).child(folio_i18n::tr_static!("views-graph-not-in-graph")),
                );
            }
        }
        fade_in(out, replay_id("gl-body", self.epoch), &t).into_any_element()
    }
}

// ------------------------------------------------------------------------- app glue

impl FolioApp {
    /// Runs from the 120 ms tick: tells the Grafo tab whether it is showing and refreshes it after saves.
    pub(crate) fn graph_panel_tick(&mut self, cx: &mut Context<Self>) {
        let open = self.panel.is_open();
        let visible = self.panel_tab == TAB_GRAPH;
        self.screens.graph_panel.update(cx, |g, cx| {
            g.set_state(open, visible, cx);
            g.tick(cx);
        });
    }

    pub(crate) fn on_graph_panel_event(&mut self, ev: &GraphPanelEvent, cx: &mut Context<Self>) {
        match ev {
            GraphPanelEvent::Open { page_id, new_tab } => {
                self.go_to(page_id, if *new_tab { Dest::NewTab } else { Dest::Current }, None, false, cx)
            }
        }
    }
}
