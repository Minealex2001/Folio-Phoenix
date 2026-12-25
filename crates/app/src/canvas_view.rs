//! The infinite canvas of a `canvas` block: one entity per block. In the page it shows a preview
//! fitted to the content with a button to open it; full screen (like the Kanban board) it is the
//! editor: pan and zoom, tools, selection with handles, text edited in place, pen, highlighter and
//! eraser, connectors, frames, pictures, templates, undo, search and export.
//!
//! The data model and every operation are `folio_core::canvas` (pure, tested). This view owns
//! only what is the view's: camera, tool, selection, the gesture in progress. Every committed
//! change goes out as [`CanvasEvent::Changed`] with the block's new text (the page writes it,
//! and the writer coalesces text changes for a few hundred ms before they reach the disk).

use folio_i18n::tr;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::cell::Cell;
use std::sync::Arc;
use web_time::{Duration, Instant};

use folio_core::canvas::{self as cv, Camera, CanvasData, CanvasDoc, EdgeStyle, Handle, Node, NodeType, Pt, Rect, ShapeType, Side, StrokeKind, Template};
use gpui::{
    App, AppContext, Bounds, Context, CursorStyle, DispatchPhase, Entity, EventEmitter, FocusHandle, Focusable, Hitbox, HitboxBehavior, KeyBinding, KeyDownEvent,
    KeyUpEvent, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollDelta, ScrollEvent, Subscription, Window,
    actions, point, px,
};

use crate::canvas_paint::{self as paint, Pal, Scene};
use crate::editor::{EditorEvent, TextEditor};
use folio_ui::touch;

actions!(folio_canvas, [CanvasUndo, CanvasRedo, CanvasCopy, CanvasCut, CanvasPaste]);
pub(crate) const CONTEXT: &str = "FolioCanvas";

/// Undo and redo inside the canvas (the page's own Ctrl+Z is bound in an outer context).
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new(crate::keys::cmd!("z"), CanvasUndo, Some(CONTEXT)),
        KeyBinding::new(crate::keys::cmd!("y"), CanvasRedo, Some(CONTEXT)),
        KeyBinding::new(crate::keys::cmd!("shift-z"), CanvasRedo, Some(CONTEXT)),
        KeyBinding::new(crate::keys::cmd!("c"), CanvasCopy, Some(CONTEXT)),
        KeyBinding::new(crate::keys::cmd!("x"), CanvasCut, Some(CONTEXT)),
        KeyBinding::new(crate::keys::cmd!("v"), CanvasPaste, Some(CONTEXT)),
    ]);
}

/// Height of the block in a page (header and preview).
pub const BLOCK_H: f32 = 400.;
pub const HEADER_H: f32 = 44.;
/// Pixels the pointer moves before a press becomes a drag.
const SLOP: f64 = 3.;
/// Pen and highlighter widths (canvas units; the old app's pen was 2.5).
pub const PEN_WIDTHS: [f64; 3] = [1.5, 2.5, 5.];
pub const MARKER_WIDTH: f64 = 16.;
/// New notes are yellow sticky notes, like the old app's.
pub(crate) const NOTE_COLOR: &str = "#FFF9C4";
/// Eraser radius, screen pixels.
const ERASER_R: f64 = 12.;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tool {
    Select,
    Hand,
    Text,
    Shape,
    Connector,
    Pen,
    Marker,
    Eraser,
    /// «Archivo»: PDF, picture, audio or video (pictures become image nodes).
    File,
    Frame,
    /// «Página de la libreta».
    Page,
    /// «Enlace web».
    Link,
}

impl Tool {
    pub fn label(self) -> &'static str {
        match self {
            Tool::Select => folio_i18n::tr_static!("views-canvas-tool-select"),
            Tool::Hand => folio_i18n::tr_static!("views-canvas-tool-hand"),
            Tool::Text => folio_i18n::tr_static!("views-canvas-tool-text"),
            Tool::Shape => folio_i18n::tr_static!("views-canvas-tool-shape"),
            Tool::Connector => folio_i18n::tr_static!("views-canvas-tool-connector"),
            Tool::Pen => folio_i18n::tr_static!("views-canvas-tool-pen"),
            Tool::Marker => folio_i18n::tr_static!("views-canvas-tool-marker"),
            Tool::Eraser => folio_i18n::tr_static!("views-canvas-tool-eraser"),
            Tool::File => folio_i18n::tr_static!("views-canvas-tool-file"),
            Tool::Frame => folio_i18n::tr_static!("views-canvas-tool-frame"),
            Tool::Page => folio_i18n::tr_static!("views-canvas-tool-page"),
            Tool::Link => folio_i18n::tr_static!("views-canvas-tool-link"),
        }
    }
}

/// What the canvas asks its host for.
#[derive(Clone, Debug)]
pub enum CanvasEvent {
    /// The block's new text.
    Changed(String),
    Fullscreen(bool),
    /// Choose a file for a new card at this canvas point (a picture becomes an image node).
    PickFile((f64, f64)),
    /// Open this page (double click on a page card's title, «Abrir»).
    OpenPage(String),
    /// Open the attachment of a file card with the system's app.
    OpenFile { url: String, name: String },
    /// The user asked for this web address (a link card's picture): it may load.
    AllowRemote(String),
    /// A picture from the clipboard: store it and put an image node at this canvas point.
    PasteImage { bytes: Vec<u8>, at: (f64, f64) },
    /// Image nodes pasted in: the block now uses these pictures too.
    UsesImages(Vec<String>),
    /// A `[[link]]` to a page that did not exist: this page was made for it (open it).
    PageCreated(String),
}

pub(crate) enum Gesture {
    Pan { last: (f64, f64) },
    /// A finger that has just touched something not selected: a tap on it, or the canvas is moved.
    Finger { down: MouseDownEvent, last: (f64, f64) },
    Move { ids: Vec<String>, strokes: Vec<String>, start: (f64, f64), last: (f64, f64), moved: bool, clicked: Option<String> },
    Resize { orig: Node, handle: Handle, start: (f64, f64) },
    Rotate { id: String, center: (f64, f64), start_angle: f64, orig: f64 },
    Marquee { start: (f64, f64), now: (f64, f64), base: Vec<String>, base_strokes: Vec<String> },
    Draw { points: Vec<Pt>, last_screen: (f64, f64) },
    Erase { path: Vec<(f64, f64)> },
    Connect { from: String, now: (f64, f64) },
    /// Pulling a connector out of a card's side handle; `target` is the card and side under the
    /// pointer it would attach to.
    Link { from: String, side: Side, now: (f64, f64), target: Option<(String, Side)> },
    Control { edge: String, second: bool },
    Create { tool: Tool, start: (f64, f64), now: (f64, f64) },
}

/// The popover open over the editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Popup {
    Fill,
    Shapes,
    Templates,
    Export,
    EdgeStyle,
    /// The right-click menu (where it was opened is `CanvasView::menu_at`).
    Menu,
    /// Choose the page of a new page card.
    PagePick,
    /// Type the address of a new link card.
    LinkUrl,
}

/// A page card edited in place: the page's live view laid over the card.
pub(crate) struct PageEdit {
    /// The card.
    pub id: String,
    pub view: Entity<crate::page_embed::PageEmbedView>,
    _sub: Subscription,
}

pub(crate) struct TextEdit {
    pub id: String,
    /// The label of a connector instead of a node.
    pub edge: bool,
    pub editor: Entity<TextEditor>,
    /// A node made just now for typing: it goes again if nothing is typed.
    pub fresh: bool,
    _sub: Subscription,
}

pub(crate) struct SearchState {
    pub editor: Entity<TextEditor>,
    pub hits: Vec<String>,
    pub ix: usize,
    _sub: Subscription,
}

pub struct CanvasView {
    pub(crate) doc: CanvasDoc,
    /// The block text could not be read: shown, never overwritten.
    pub(crate) error: Option<String>,
    /// The page is locked: the canvas can be looked at, panned and zoomed, nothing changes.
    pub(crate) locked: bool,
    /// The block text the view's data matches.
    synced: String,
    pub(crate) full: bool,
    pub(crate) focus: FocusHandle,
    pub(crate) cam: Camera,
    cam_ready: bool,
    /// The camera is the automatic one for this view size (nobody moved it): it follows resizes.
    cam_auto: Option<(f64, f64)>,
    cam_anim: Option<(Camera, Camera, Instant, Duration)>,
    pub(crate) tool: Tool,
    pub(crate) tool_epoch: usize,
    pub(crate) shape: ShapeType,
    pub(crate) edge_style: EdgeStyle,
    pub(crate) pen_color: String,
    pub(crate) pen_width: f64,
    pub(crate) marker_color: String,
    pub(crate) sel: Vec<String>,
    pub(crate) sel_edge: Option<String>,
    /// Selected pen and highlighter strokes.
    pub(crate) sel_strokes: Vec<String>,
    /// How many times the last clip was pasted without a place (each lands a step further).
    pub(crate) paste_count: usize,
    /// Where the right-click menu was opened (view coordinates).
    pub(crate) menu_at: Option<(f64, f64)>,
    sel_at: Instant,
    pub(crate) gesture: Option<Gesture>,
    space: bool,
    pub(crate) editing: Option<TextEdit>,
    pub(crate) page_edit: Option<PageEdit>,
    /// The page the canvas is on (a page card of it is a loop).
    pub(crate) host_page: Option<String>,
    /// Links drawn in cards (window coordinates, address), from the last paint.
    pub(crate) link_hits: Vec<(Bounds<Pixels>, String)>,
    /// `link_hits` predate a text edit (the note being edited is not drawn, so its links are missing):
    /// a press is checked again after the next paint.
    links_stale: bool,
    /// A press made while `links_stale` (window point, view point): follows a link drawn there by the
    /// next paint.
    pending_link: Option<(Point<Pixels>, (f64, f64))>,
    /// A `[[link]]` to no page was clicked: its title and where (view coordinates), to offer creating it.
    pub(crate) missing_link: Option<(String, (f64, f64))>,
    pub(crate) search: Option<SearchState>,
    pub(crate) popup: Option<Popup>,
    pub(crate) popup_epoch: usize,
    pub(crate) images: HashMap<String, Arc<gpui::Image>>,
    pub(crate) status: Option<(String, Instant)>,
    pub(crate) status_n: usize,
    pub(crate) born: HashMap<String, Instant>,
    fading: HashSet<String>,
    stroke_bounds: (u64, Vec<Option<Rect>>),
    /// The view on screen (window coordinates), captured at paint.
    pub(crate) bounds: Rc<Cell<Bounds<Pixels>>>,
    /// The part of `bounds` on screen: a page can be wider than its column (the right panel covers the rest).
    pub(crate) visible: Rc<Cell<Bounds<Pixels>>>,
    /// The block's frame in the page (for the full-screen opening animation).
    pub(crate) root: Rc<Cell<Bounds<Pixels>>>,
    hover: Option<String>,
    pub(crate) pointer: Option<(f64, f64)>,
    /// Rotated nodes drawn as pictures (gpui cannot turn text or images).
    pub(crate) raster: std::cell::RefCell<crate::canvas_raster::RasterCache>,
    /// Saved camera of the data (written with the next change).
    pub(crate) grid: bool,
    /// The notebook's store (page cards read their pages) and pages (titles, the picker).
    pub(crate) writer: Option<crate::writer::WriterHandle>,
    pub(crate) dir: Option<Arc<crate::mention::Directory>>,
    /// What each page card's page holds, by page id.
    pub(crate) pages: HashMap<String, crate::canvas_cards::PageCard>,
    pub(crate) polling: bool,
    pub(crate) page_load_busy: bool,
    /// Asked to read the pages again while a read was running (see `poll_pages`).
    pub(crate) page_reload: bool,
    pub(crate) painted_at: Instant,
    /// Link cards whose preview is on its way.
    pub(crate) link_loading: HashSet<String>,
    /// The page picker or the address field.
    pub(crate) asking: Option<crate::canvas_cards::Ask>,
    /// When the pointer came onto the card under it (its side handles grow in).
    pub(crate) hover_at: Instant,
    /// A page dragged from the sidebar is over the canvas (`true`) or just left it, and since when:
    /// the drop highlight fades in and out.
    pub(crate) drop_glow: Option<(bool, Instant)>,
}

impl EventEmitter<CanvasEvent> for CanvasView {}

impl Focusable for CanvasView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl CanvasView {
    pub fn new(text: &str, cx: &mut Context<Self>) -> Self {
        let mut v = Self {
            doc: CanvasDoc::default(),
            error: None,
            locked: false,
            synced: String::from("\u{0}"),
            full: false,
            focus: cx.focus_handle(),
            cam: Camera::default(),
            cam_ready: false,
            cam_auto: None,
            cam_anim: None,
            tool: Tool::Select,
            tool_epoch: 0,
            shape: ShapeType::Rectangle,
            edge_style: EdgeStyle::Arrow,
            pen_color: "#000000".into(),
            pen_width: PEN_WIDTHS[1],
            marker_color: "#FFEB3B".into(),
            sel: Vec::new(),
            sel_edge: None,
            sel_strokes: Vec::new(),
            paste_count: 0,
            menu_at: None,
            sel_at: Instant::now(),
            gesture: None,
            space: false,
            editing: None,
            page_edit: None,
            host_page: None,
            link_hits: Vec::new(),
            links_stale: false,
            pending_link: None,
            drop_glow: None,
            missing_link: None,
            search: None,
            popup: None,
            popup_epoch: 0,
            images: HashMap::new(),
            status: None,
            status_n: 0,
            born: HashMap::new(),
            fading: HashSet::new(),
            stroke_bounds: (u64::MAX, Vec::new()),
            bounds: Rc::new(Cell::new(Bounds::default())),
            visible: Rc::new(Cell::new(Bounds::default())),
            root: Rc::new(Cell::new(Bounds::default())),
            hover: None,
            pointer: None,
            raster: Default::default(),
            grid: true,
            writer: None,
            dir: None,
            pages: HashMap::new(),
            polling: false,
            page_load_busy: false,
            page_reload: false,
            painted_at: Instant::now(),
            link_loading: HashSet::new(),
            asking: None,
            hover_at: Instant::now(),
        };
        v.set_source(text, cx);
        crate::canvas_raster::warm_up();
        v
    }

    /// The block's text from the page. Nothing happens when it is what the view already shows;
    /// anything else (page undo, another window) replaces the data.
    pub fn set_source(&mut self, text: &str, cx: &mut Context<Self>) {
        if text == self.synced {
            return;
        }
        self.synced = text.to_string();
        match CanvasData::parse(text) {
            Ok(d) => {
                self.error = None;
                self.doc.replace(d);
            }
            Err(e) => {
                self.error = Some(e.0);
                self.doc.replace(CanvasData::default());
            }
        }
        self.gesture = None;
        self.editing = None;
        let d = &self.doc.data;
        self.sel.retain(|id| d.node(id).is_some());
        self.sel_strokes.retain(|id| d.strokes.iter().any(|s| &s.id == id));
        if self.sel_edge.as_ref().is_some_and(|e| !d.edges.iter().any(|x| &x.id == e)) {
            self.sel_edge = None;
        }
        if !self.full {
            self.cam_ready = false;
        }
        self.refresh_search(cx);
        self.poll_pages(true, cx);
        cx.notify();
    }

    pub fn set_images(&mut self, images: HashMap<String, Arc<gpui::Image>>, cx: &mut Context<Self>) {
        if images.len() != self.images.len() || images.iter().any(|(k, v)| self.images.get(k).is_none_or(|o| !Arc::ptr_eq(o, v))) {
            self.images = images;
            cx.notify();
        }
    }

    /// Pictures the canvas draws: image nodes and the pictures of link cards.
    pub fn image_urls(&self) -> Vec<String> {
        self.doc
            .data
            .nodes
            .iter()
            .filter_map(|n| match n.ty {
                NodeType::Image => n.image_url.clone(),
                NodeType::Link => n.ex("linkImage").map(str::to_string),
                _ => None,
            })
            .filter(|u| !u.is_empty())
            .collect()
    }

    pub fn set_full(&mut self, full: bool, cx: &mut Context<Self>) {
        if self.full != full {
            self.full = full;
            if !full {
                self.commit_edit(cx);
                self.end_page_edit(cx);
                self.gesture = None;
                self.popup = None;
                self.search = None;
                self.space = false;
            }
            self.cam_ready = false;
            self.cam_anim = None;
            cx.notify();
        }
    }

    /// Commit what is in progress (text being typed) and return the block's new text if it
    /// changed since the page last heard of it (the page is about to drop this view).
    pub fn flush(&mut self, cx: &mut Context<Self>) -> Option<String> {
        let before = self.synced.clone();
        self.commit_edit(cx);
        (self.synced != before).then(|| self.synced.clone())
    }

    pub(crate) fn read_only(&self) -> bool {
        self.error.is_some() || self.locked
    }

    // ------------------------------------------------------------------ saving

    /// The data changed for good: hand the page its new text.
    pub(crate) fn changed(&mut self, cx: &mut Context<Self>) {
        if self.read_only() {
            return;
        }
        if self.cam_ready {
            self.doc.data.viewport_x = self.cam.x;
            self.doc.data.viewport_y = self.cam.y;
            self.doc.data.viewport_scale = self.cam.scale;
        }
        let text = self.doc.data.encode();
        if text != self.synced {
            self.synced = text.clone();
            cx.emit(CanvasEvent::Changed(text));
        }
        self.refresh_search(cx);
        cx.notify();
    }

    // ------------------------------------------------------------------ camera

    fn view_size(&self) -> (f64, f64) {
        let b = self.bounds.get();
        (f32::from(b.size.width) as f64, f32::from(b.size.height) as f64)
    }

    /// First paint of the editor: the saved camera if it shows something, else fit the content.
    fn ensure_camera(&mut self) {
        let (w, h) = self.view_size();
        if self.cam_ready && self.cam_auto.is_none_or(|s| s == (w, h)) {
            return;
        }
        if w < 2. || h < 2. {
            return;
        }
        self.cam_ready = true;
        self.cam_auto = Some((w, h));
        let d = &self.doc.data;
        let saved = Camera { x: d.viewport_x, y: d.viewport_y, scale: d.viewport_scale.clamp(cv::MIN_SCALE, cv::MAX_SCALE) };
        // The page shows the whole drawing; the editor opens where it was left, unless that view
        // was never saved (the old app's default) or shows nothing of the drawing.
        let never_saved = d.viewport_x == 0. && d.viewport_y == 0. && d.viewport_scale == 1.;
        self.cam = match d.content_bounds() {
            Some(b) if !self.full => Camera::fit(&b, w, h, 24., 1.),
            Some(b) if never_saved || !saved.visible(w, h).intersects(&b) => Camera::fit(&b, w, h, 72., 1.),
            Some(_) => saved,
            None => Camera { x: w / 2. / saved.scale, y: h / 2. / saved.scale, scale: saved.scale },
        };
    }

    /// Move the camera to `to`, animated unless motion is reduced.
    pub(crate) fn animate_to(&mut self, to: Camera, cx: &mut Context<Self>) {
        if self.full {
            self.cam_auto = None;
        }
        let reduce = folio_ui::tokens(cx).reduce_motion;
        if reduce {
            self.cam = to;
        } else {
            self.cam_anim = Some((self.cam, to, Instant::now(), Duration::from_millis(260)));
        }
        cx.notify();
    }

    fn step_camera(&mut self) -> bool {
        let Some((from, to, t0, dur)) = self.cam_anim else { return false };
        let t = (t0.elapsed().as_secs_f32() / dur.as_secs_f32()).min(1.);
        let e = paint::ease_out(t) as f64;
        let (w, h) = self.view_size();
        // Interpolate the centre and the zoom (geometrically) so it feels even.
        let c0 = from.to_canvas((w / 2., h / 2.));
        let c1 = to.to_canvas((w / 2., h / 2.));
        let scale = (from.scale.ln() + (to.scale.ln() - from.scale.ln()) * e).exp();
        let c = (c0.0 + (c1.0 - c0.0) * e, c0.1 + (c1.1 - c0.1) * e);
        self.cam = Camera { x: w / 2. / scale - c.0, y: h / 2. / scale - c.1, scale };
        if t >= 1. {
            self.cam = to;
            self.cam_anim = None;
            return false;
        }
        true
    }

    pub(crate) fn zoom_by(&mut self, f: f64, cx: &mut Context<Self>) {
        let (w, h) = self.view_size();
        let mut to = self.cam_anim.map(|a| a.1).unwrap_or(self.cam);
        to.zoom_at(f, (w / 2., h / 2.));
        self.animate_to(to, cx);
    }

    pub(crate) fn zoom_reset(&mut self, cx: &mut Context<Self>) {
        let (w, h) = self.view_size();
        let mut to = self.cam;
        to.zoom_at(1. / to.scale, (w / 2., h / 2.));
        self.animate_to(to, cx);
    }

    /// Show everything (or the selection).
    pub(crate) fn fit(&mut self, cx: &mut Context<Self>) {
        let (w, h) = self.view_size();
        let target = if self.sel.is_empty() { self.doc.data.content_bounds() } else { self.doc.bounds_of(&self.sel) };
        if let Some(b) = target {
            self.animate_to(Camera::fit(&b, w, h, 80., 2.), cx);
        }
    }

    fn center_on(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(n) = self.doc.data.node(id) else { return };
        let (w, h) = self.view_size();
        let (cx0, cy0) = n.rect().center();
        let scale = self.cam.scale.max(0.6);
        self.animate_to(Camera { x: w / 2. / scale - cx0, y: h / 2. / scale - cy0, scale }, cx);
    }

    // ------------------------------------------------------------------ selection and tools

    pub(crate) fn select(&mut self, ids: Vec<String>, cx: &mut Context<Self>) {
        if ids != self.sel || !self.sel_strokes.is_empty() {
            self.sel = ids;
            self.sel_strokes.clear();
            self.sel_at = Instant::now();
        }
        if !self.sel.is_empty() {
            self.sel_edge = None;
        }
        cx.notify();
    }

    pub(crate) fn set_tool(&mut self, tool: Tool, cx: &mut Context<Self>) {
        self.commit_edit(cx);
        if tool == Tool::File {
            self.pick_image_at_center(cx);
            return;
        }
        if self.tool != tool {
            self.tool = tool;
            self.tool_epoch += 1;
        }
        self.popup = None;
        if !matches!(tool, Tool::Select) {
            self.sel_edge = None;
        }
        cx.notify();
    }

    fn pick_image_at_center(&mut self, cx: &mut Context<Self>) {
        let (w, h) = self.view_size();
        let c = self.cam.to_canvas((w / 2., h / 2.));
        cx.emit(CanvasEvent::PickFile(c));
    }

    /// A picture chosen for the image tool: a node at `at` sized to its proportions.
    pub fn add_image(&mut self, url: String, size: Option<(u32, u32)>, at: (f64, f64), cx: &mut Context<Self>) {
        if self.read_only() {
            return;
        }
        let (w, h) = match size {
            Some((w, h)) if w > 0 && h > 0 => {
                let k = (320. / w as f64).min(240. / h as f64).min(1.);
                ((w as f64 * k).max(cv::edit::MIN_SIDE), (h as f64 * k).max(cv::edit::MIN_SIDE))
            }
            _ => (240., 180.),
        };
        let mut n = Node::new(cv::new_id(), NodeType::Image);
        n.image_url = Some(url);
        n.x = at.0 - w / 2.;
        n.y = at.1 - h / 2.;
        n.width = w;
        n.height = h;
        let id = self.doc.add_node(n);
        self.born.insert(id.clone(), Instant::now());
        self.tool = Tool::Select;
        self.select(vec![id], cx);
        self.changed(cx);
    }

    pub(crate) fn flash(&mut self, msg: impl Into<String>, cx: &mut Context<Self>) {
        self.status = Some((msg.into(), Instant::now()));
        self.status_n += 1;
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(2600)).await;
            this.update(cx, |v, cx| {
                if v.status.as_ref().is_some_and(|s| s.1.elapsed() >= Duration::from_millis(2500)) {
                    v.status = None;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    // ------------------------------------------------------------------ operations from the bars

    pub(crate) fn undo(&mut self, cx: &mut Context<Self>) {
        if self.typing() || self.read_only() {
            return;
        }
        self.gesture = None;
        if self.doc.undo() {
            self.prune_selection();
            self.changed(cx);
        }
    }

    pub(crate) fn redo(&mut self, cx: &mut Context<Self>) {
        if self.typing() || self.read_only() {
            return;
        }
        self.gesture = None;
        if self.doc.redo() {
            self.prune_selection();
            self.changed(cx);
        }
    }

    pub(crate) fn prune_selection(&mut self) {
        let d = &self.doc.data;
        self.sel.retain(|id| d.node(id).is_some());
        self.sel_strokes.retain(|id| d.strokes.iter().any(|s| &s.id == id));
        if self.sel_edge.as_ref().is_some_and(|e| !d.edges.iter().any(|x| &x.id == e)) {
            self.sel_edge = None;
        }
    }

    pub(crate) fn delete_selection(&mut self, cx: &mut Context<Self>) {
        let edges: Vec<String> = self.sel_edge.iter().cloned().collect();
        if self.doc.delete_all(&self.sel, &edges, &self.sel_strokes) {
            self.sel_edge = None;
            self.prune_selection();
            self.changed(cx);
        }
    }

    /// A copy of the selection a step away (nodes, what frames hold, connectors, strokes).
    pub(crate) fn duplicate_selection(&mut self, cx: &mut Context<Self>) {
        let Some(c) = self.doc.copy(&self.sel, &self.sel_strokes) else { return };
        let (ids, strokes) = self.doc.paste(&c, (24., 24.));
        if !ids.is_empty() || !strokes.is_empty() {
            let now = Instant::now();
            for id in &ids {
                self.born.insert(id.clone(), now);
            }
            self.select(ids, cx);
            self.sel_strokes = strokes;
            self.changed(cx);
        }
    }

    pub(crate) fn reorder_selection(&mut self, front: bool, cx: &mut Context<Self>) {
        if self.doc.reorder(&self.sel, front) {
            self.changed(cx);
            self.flash(if front { folio_i18n::tr_static!("views-canvas-flash-front") } else { folio_i18n::tr_static!("views-canvas-flash-back") }, cx);
        }
    }

    pub(crate) fn selection_locked(&self) -> bool {
        !self.sel.is_empty() && self.sel.iter().all(|id| self.doc.data.node(id).is_some_and(|n| n.locked))
    }

    pub(crate) fn toggle_lock(&mut self, cx: &mut Context<Self>) {
        let lock = !self.selection_locked();
        if self.doc.set_locked(&self.sel, lock) {
            self.changed(cx);
            self.flash(if lock { folio_i18n::tr_static!("views-canvas-flash-locked") } else { folio_i18n::tr_static!("views-canvas-flash-unlocked") }, cx);
        }
    }

    pub(crate) fn selection_grouped(&self) -> bool {
        self.sel.iter().any(|id| self.doc.data.node(id).is_some_and(|n| n.group_id.is_some()))
    }

    pub(crate) fn toggle_group(&mut self, cx: &mut Context<Self>) {
        if self.selection_grouped() {
            if self.doc.ungroup(&self.sel) {
                self.changed(cx);
                self.flash(folio_i18n::tr_static!("views-canvas-flash-ungrouped"), cx);
            }
        } else if self.doc.group(&self.sel).is_some() {
            self.changed(cx);
            self.flash(folio_i18n::tr_static!("views-canvas-flash-grouped"), cx);
        }
    }

    pub(crate) fn rotate_selection(&mut self, cx: &mut Context<Self>) {
        if self.doc.rotate_by(&self.sel, std::f64::consts::PI / 12.) {
            self.changed(cx);
        }
    }

    /// «Otro color…»: a colour of its own (no preset).
    pub(crate) fn set_fill(&mut self, color: Option<String>, cx: &mut Context<Self>) {
        self.set_color_choice(color.map_or(cv::ColorChoice::None, cv::ColorChoice::Custom), cx);
    }

    /// The colour of the selected connector or nodes: none, a JSON Canvas preset or one of its
    /// own (one undo step).
    pub(crate) fn set_color_choice(&mut self, c: cv::ColorChoice, cx: &mut Context<Self>) {
        let done = match self.sel_edge.clone() {
            Some(e) => self.doc.edit_edges(&[e], |x| x.set_color_choice(&c)),
            None => self.doc.edit_nodes(&self.sel.clone(), |n| {
                let keep = n.color.clone();
                n.set_color_choice(&c);
                // A group without colour stays see-through (the old app's transparent fill).
                if n.ty == NodeType::Frame && n.color.is_none() && keep.is_some() {
                    n.color = Some("#00000000".into());
                }
            }),
        };
        if done {
            self.changed(cx);
        }
        self.popup = None;
        cx.notify();
    }

    /// Arrowheads of the selected connector: (start, end) (one undo step).
    pub(crate) fn set_ends(&mut self, ends: (bool, bool), cx: &mut Context<Self>) {
        if let Some(e) = self.sel_edge.clone()
            && self.doc.edit_edges(&[e], |x| x.set_arrows(ends.0, ends.1))
        {
            self.changed(cx);
        }
    }

    pub(crate) fn set_shape_kind(&mut self, s: ShapeType, cx: &mut Context<Self>) {
        self.shape = s.clone();
        if !self.sel.is_empty() && self.doc.set_shape(&self.sel, s) {
            self.changed(cx);
        } else if self.sel.is_empty() {
            self.set_tool(Tool::Shape, cx);
        }
        self.popup = None;
        cx.notify();
    }

    pub(crate) fn set_edge_kind(&mut self, s: EdgeStyle, cx: &mut Context<Self>) {
        self.edge_style = s.clone();
        if let Some(e) = self.sel_edge.clone()
            && self.doc.edit_edges(&[e], |x| x.style = s.clone())
        {
            self.changed(cx);
        }
        self.popup = None;
        cx.notify();
    }

    pub(crate) fn insert_template(&mut self, t: Template, cx: &mut Context<Self>) {
        if self.read_only() {
            return;
        }
        let (w, h) = self.view_size();
        let at = self.cam.to_canvas((w / 2., h / 2.));
        let ids = self.doc.insert(cv::template(t), at);
        let now = Instant::now();
        for id in &ids {
            self.born.insert(id.clone(), now);
        }
        self.popup = None;
        self.tool = Tool::Select;
        self.select(ids, cx);
        self.changed(cx);
        // Make sure it is all in view.
        if let Some(b) = self.doc.bounds_of(&self.sel)
            && !self.cam.visible(w, h).contains_rect(&b)
        {
            self.animate_to(Camera::fit(&b, w, h, 80., self.cam.scale.max(0.5)), cx);
        }
    }

    pub(crate) fn toggle_popup(&mut self, p: Popup, cx: &mut Context<Self>) {
        self.popup = if self.popup == Some(p) { None } else { Some(p) };
        self.popup_epoch += 1;
        cx.notify();
    }

    // ------------------------------------------------------------------ text in place

    pub(crate) fn start_edit(&mut self, id: &str, edge: bool, fresh: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only() {
            return;
        }
        self.commit_edit(cx);
        let text = if edge {
            match self.doc.data.edges.iter().find(|e| e.id == id) {
                Some(e) => e.label.clone(),
                None => return,
            }
        } else {
            match self.doc.data.node(id) {
                Some(n) if !n.locked && !matches!(n.ty, NodeType::Image | NodeType::Page | NodeType::Link | NodeType::File) => n.shown_text().to_string(),
                _ => return,
            }
        };
        let editor = cx.new(|cx| TextEditor::new(window, cx));
        let end = text.len();
        // A Markdown note opens with the caret at the end (typing must not wipe a whole card);
        // short texts (shapes, labels) open selected, ready to be replaced.
        let md = !edge && text.contains('\n') && self.doc.data.node(id).is_some_and(|n| n.ty == NodeType::Text);
        let start = if md { end } else { 0 };
        editor.update(cx, |e, cx| {
            e.set_smart_paste(false);
            e.load(text, start..end, window, cx);
            e.focus(window, cx);
        });
        let sub = cx.subscribe_in(&editor, window, |this, _, ev: &EditorEvent, window, cx| match ev {
            EditorEvent::Enter | EditorEvent::Escape => {
                this.commit_edit(cx);
                window.focus(&this.focus, cx);
            }
            EditorEvent::Blurred => this.commit_edit(cx),
            _ => cx.notify(),
        });
        self.editing = Some(TextEdit { id: id.to_string(), edge, editor, fresh, _sub: sub });
        self.links_stale = true;
        cx.notify();
    }

    pub(crate) fn commit_edit(&mut self, cx: &mut Context<Self>) {
        let Some(e) = self.editing.take() else { return };
        // Until the next paint the hits lack the links of the text just written.
        self.links_stale = true;
        let text = e.editor.read(cx).text().trim_end().to_string();
        if e.edge {
            if self.doc.edit_edges(std::slice::from_ref(&e.id), |x| x.label = text.trim().to_string()) {
                self.changed(cx);
            }
        } else if e.fresh && text.trim().is_empty() {
            // A note made for typing and left empty goes again (no trace in the history).
            if self.doc.undo_discard() {
                self.prune_selection();
                self.changed(cx);
            }
        } else if self.doc.data.node(&e.id).is_some_and(|n| n.shown_text() != text) {
            self.doc.set_text(&e.id, &text);
            self.changed(cx);
        }
        cx.notify();
    }

    // ------------------------------------------------------------------ search

    pub(crate) fn open_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(s) = &self.search {
            let e = s.editor.clone();
            e.update(cx, |e, cx| e.focus(window, cx));
            return;
        }
        let editor = cx.new(|cx| TextEditor::new(window, cx));
        editor.update(cx, |e, cx| {
            e.set_smart_paste(false);
            e.load(String::new(), 0..0, window, cx);
            e.focus(window, cx);
        });
        let sub = cx.subscribe_in(&editor, window, |this, _, ev: &EditorEvent, window, cx| match ev {
            EditorEvent::Enter => this.next_hit(cx),
            EditorEvent::Escape => {
                this.search = None;
                window.focus(&this.focus, cx);
                cx.notify();
            }
            EditorEvent::Edited { .. } => {
                this.refresh_search(cx);
                if let Some(id) = this.search.as_ref().and_then(|s| s.hits.first().cloned()) {
                    this.center_on(&id, cx);
                }
            }
            _ => {}
        });
        self.search = Some(SearchState { editor, hits: Vec::new(), ix: 0, _sub: sub });
        self.popup = None;
        cx.notify();
    }

    pub(crate) fn refresh_search(&mut self, cx: &mut Context<Self>) {
        let Some(s) = &self.search else { return };
        let q = s.editor.read(cx).text().to_string();
        let mut hits = self.doc.data.search(&q);
        for id in self.page_hits(&q) {
            if !hits.contains(&id) {
                hits.push(id);
            }
        }
        if let Some(s) = &mut self.search {
            s.ix = s.ix.min(hits.len().saturating_sub(1));
            s.hits = hits;
        }
        cx.notify();
    }

    pub(crate) fn next_hit(&mut self, cx: &mut Context<Self>) {
        let Some(s) = &mut self.search else { return };
        if s.hits.is_empty() {
            return;
        }
        s.ix = (s.ix + 1) % s.hits.len();
        let id = s.hits[s.ix].clone();
        self.center_on(&id, cx);
    }

    pub(crate) fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    // ------------------------------------------------------------------ pointer

    fn rel(&self, p: Point<Pixels>) -> (f64, f64) {
        let o = self.bounds.get().origin;
        (f32::from(p.x - o.x) as f64, f32::from(p.y - o.y) as f64)
    }

    fn mouse_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.full {
            self.cam_auto = None;
        }
        if !self.full {
            if ev.button == MouseButton::Left {
                cx.emit(CanvasEvent::Fullscreen(true));
            }
            return;
        }
        window.focus(&self.focus, cx);
        if self.editing.is_some() {
            self.commit_edit(cx);
        }
        self.end_page_edit(cx);
        if self.missing_link.take().is_some() {
            cx.notify();
        }
        if self.popup.take().is_some() {
            cx.notify();
        }
        let s = self.rel(ev.position);
        let p = self.cam.to_canvas(s);
        let shift = ev.modifiers.shift;
        if ev.button == MouseButton::Middle || (ev.button == MouseButton::Left && (self.space || self.tool == Tool::Hand)) {
            self.gesture = Some(Gesture::Pan { last: s });
            cx.notify();
            return;
        }
        if ev.button == MouseButton::Right {
            self.open_menu(s, p, cx);
            return;
        }
        if ev.button != MouseButton::Left {
            return;
        }
        if self.read_only() {
            self.gesture = Some(Gesture::Pan { last: s });
            return;
        }
        let slop = 5. / self.cam.scale;
        // A finger moves the canvas (with two, or with a pen at hand, whatever the tool); what is already selected
        // is dragged by it, and so is what it holds for a moment.
        if touch::finger() && !touch::lifted() {
            let draws = matches!(self.tool, Tool::Pen | Tool::Marker | Tool::Eraser);
            if draws && touch::pen_seen() {
                self.gesture = Some(Gesture::Pan { last: s });
                return;
            }
            if self.tool == Tool::Select && !self.finger_holds(s, p, slop) {
                self.gesture = Some(Gesture::Finger { down: ev.clone(), last: s });
                return;
            }
        }
        match self.tool {
            Tool::Select => self.press_select(ev, s, p, shift, window, cx),
            Tool::Text => {
                let mut n = Node::new(cv::new_id(), NodeType::Text);
                n.width = 200.;
                n.height = 120.;
                n.x = p.0;
                n.y = p.1 - 20.;
                let id = self.doc.add_node(n);
                self.born.insert(id.clone(), Instant::now());
                self.tool = Tool::Select;
                self.tool_epoch += 1;
                self.select(vec![id.clone()], cx);
                self.changed(cx);
                self.start_edit(&id, false, true, window, cx);
            }
            Tool::Shape | Tool::Frame => self.gesture = Some(Gesture::Create { tool: self.tool, start: p, now: p }),
            Tool::Connector => {
                if let Some(id) = self.doc.node_at(p, slop) {
                    self.gesture = Some(Gesture::Connect { from: id, now: p });
                } else {
                    self.flash(folio_i18n::tr_static!("views-canvas-flash-connect-hint"), cx);
                }
            }
            Tool::Pen | Tool::Marker => self.gesture = Some(Gesture::Draw { points: vec![Pt { x: p.0, y: p.1 }], last_screen: s }),
            Tool::Eraser => {
                self.fading = self.doc.strokes_near(p, ERASER_R / self.cam.scale).into_iter().collect();
                self.gesture = Some(Gesture::Erase { path: vec![p] });
            }
            Tool::File => cx.emit(CanvasEvent::PickFile(p)),
            Tool::Hand | Tool::Page | Tool::Link => {}
        }
        cx.notify();
    }

    /// Something selected, or one of its handles, is under the finger.
    fn finger_holds(&self, s: (f64, f64), p: (f64, f64), slop: f64) -> bool {
        let near = |q: (f64, f64)| ((q.0 - s.0).powi(2) + (q.1 - s.1).powi(2)).sqrt() <= 14.;
        if let [one] = &self.sel[..]
            && let Some(n) = self.doc.data.node(one).filter(|n| !n.locked)
            && (near(paint::rotate_handle(n, &self.cam).1) || paint::handle_points(n, &self.cam).into_iter().any(|(_, q)| near(q)))
        {
            return true;
        }
        self.side_handle_at(s).is_some()
            || self.sel_edge.is_some()
            || self.doc.node_at(p, slop).is_some_and(|id| self.sel.contains(&id))
            || self.doc.stroke_at(p, slop).is_some_and(|id| self.sel_strokes.contains(&id))
    }

    /// The right-click menu at view point `s` (canvas point `p`): a click on something not
    /// selected selects it first.
    fn open_menu(&mut self, s: (f64, f64), p: (f64, f64), cx: &mut Context<Self>) {
        self.gesture = None;
        let slop = 5. / self.cam.scale;
        if let Some(id) = self.doc.node_at(p, slop) {
            if !self.sel.contains(&id) {
                self.select(self.doc.select_set(&id), cx);
            }
        } else if let Some(sid) = self.doc.stroke_at(p, slop) {
            if !self.sel_strokes.contains(&sid) {
                self.select(Vec::new(), cx);
                self.sel_strokes = vec![sid];
            }
        } else if self.doc.edge_at(p, 6. / self.cam.scale).is_none() {
            self.select(Vec::new(), cx);
            self.sel_edge = None;
        }
        if self.tool != Tool::Select {
            self.tool = Tool::Select;
            self.tool_epoch += 1;
        }
        self.menu_at = Some(s);
        self.popup = Some(Popup::Menu);
        self.popup_epoch += 1;
        cx.notify();
    }

    /// The card whose side handles are shown: the one under the pointer, else the one selected.
    fn handle_card(&self) -> Option<&Node> {
        if self.read_only() || !self.full || !matches!(self.tool, Tool::Select | Tool::Connector) {
            return None;
        }
        let id = self.hover.as_ref().or(if self.sel.len() == 1 { self.sel.first() } else { None })?;
        self.doc.data.node(id).filter(|n| n.visible && n.width * self.cam.scale >= 36. && n.height * self.cam.scale >= 24.)
    }

    /// The rotation knob sits above the one selected node, where its top side handle would be:
    /// that handle gives way to it.
    pub(crate) fn knob_shown(&self, id: &str) -> bool {
        self.sel.len() == 1 && self.sel[0] == id
    }

    /// Screen positions (view coordinates) of a card's four side handles.
    pub(crate) fn side_handles(&self, n: &Node) -> [(Side, (f64, f64)); 4] {
        Side::ALL.map(|side| {
            let (px_, py) = cv::geom::side_point(n, side);
            let (nx, ny) = cv::geom::side_normal(n, side);
            let out = paint::HANDLE_OUT as f64 / self.cam.scale;
            (side, self.cam.to_screen((px_ + nx * out, py + ny * out)))
        })
    }

    /// The side handle at view point `s`, if any.
    fn side_handle_at(&self, s: (f64, f64)) -> Option<(String, Side)> {
        let n = self.handle_card()?;
        let top_free = !self.knob_shown(&n.id);
        self.side_handles(n).into_iter().filter(|(side, _)| top_free || *side != Side::Top).find(|(_, q)| ((q.0 - s.0).powi(2) + (q.1 - s.1).powi(2)).sqrt() <= 9.).map(|(side, _)| (n.id.clone(), side))
    }

    /// Text is being typed somewhere in the canvas (a node, a label or a page card).
    pub(crate) fn typing(&self) -> bool {
        self.editing.is_some() || self.page_edit.is_some()
    }

    /// Double click inside a page card's content: the page's live view goes over the card and the
    /// caret into it. Escape or a click outside ends it.
    pub(crate) fn edit_page_inside(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        use crate::page_embed::{EmbedEvent, EmbedOptions, PageEmbedView};
        let Some(page_id) = self.doc.data.node(id).and_then(|n| n.page_id()).map(str::to_string) else { return };
        if self.writer.is_none() || !matches!(self.pages.get(&page_id), Some(crate::canvas_cards::PageCard::Ready(_))) {
            self.flash(folio_i18n::tr_static!("views-canvas-flash-page-readonly"), cx);
            return;
        }
        self.end_page_edit(cx);
        let spec = crate::page_embed_data::EmbedSpec::for_page(&page_id, &crate::page_embed_data::Part::Whole).encode();
        let ancestors = self.host_page.iter().cloned().collect();
        let (writer, dir, locked) = (self.writer.clone(), self.dir.clone(), self.locked);
        let view = cx.new(|cx| {
            let mut v = PageEmbedView::new(&spec, EmbedOptions { block_menu: false, clip: false }, ancestors, writer, window, cx);
            v.set_dir(dir, window, cx);
            v.set_host_locked(locked, cx);
            v.focus_start(window, cx);
            v
        });
        let sub = cx.subscribe(&view, |v, _, ev: &EmbedEvent, cx| match ev {
            EmbedEvent::Done => v.end_page_edit(cx),
            EmbedEvent::Open { page_id, .. } => {
                let id = page_id.clone();
                v.end_page_edit(cx);
                cx.emit(CanvasEvent::OpenPage(id));
            }
            EmbedEvent::Notice(m) => v.flash(m.clone(), cx),
            _ => cx.notify(),
        });
        self.page_edit = Some(PageEdit { id: id.to_string(), view, _sub: sub });
        crate::diag::debug("canvas: page card edited in place", &[]);
        cx.notify();
    }

    /// Stop editing a page card; the card shows the page as it is now.
    pub(crate) fn end_page_edit(&mut self, cx: &mut Context<Self>) {
        if self.page_edit.take().is_some() {
            crate::diag::debug("canvas: page card editing ended", &[]);
            self.poll_pages(true, cx);
            cx.notify();
        }
    }

    /// The check box of a to-do block was clicked: tick or untick it (one undo step).
    pub(crate) fn toggle_todo(&mut self, id: &str, cx: &mut Context<Self>) {
        let done = self.doc.data.node(id).and_then(|n| n.folio_block_checked) == Some(true);
        if self.doc.edit_nodes(&[id.to_string()], |n| n.folio_block_checked = Some(!done)) {
            self.changed(cx);
        }
    }

    fn press_select(&mut self, ev: &MouseDownEvent, s: (f64, f64), p: (f64, f64), shift: bool, window: &mut Window, cx: &mut Context<Self>) {
        let slop = 5. / self.cam.scale;
        // A link in a card's Markdown (`[[page]]`, a page mention, a web address): a click follows it.
        // Right after a text edit the hits miss that note's links: the press is checked again once the
        // note is drawn (see `paint`), and goes on as a plain press meanwhile.
        if !shift && ev.click_count == 1 {
            if self.links_stale {
                self.pending_link = Some((ev.position, s));
            } else if let Some(url) = self.link_at(ev.position) {
                self.follow_link(&url, s, cx);
                return;
            }
        }
        // The check box of a to-do block: a click ticks it, without selecting or moving the node.
        if !shift
            && let Some(id) = self.doc.node_at(p, slop)
            && let Some(n) = self.doc.data.node(&id)
            && cv::geom::hit_todo_box(n, p, 3. / self.cam.scale)
        {
            self.toggle_todo(&id, cx);
            return;
        }
        // A side handle of the card under the pointer (or the selected one): pull a connector out.
        if let Some((id, side)) = self.side_handle_at(s) {
            self.gesture = Some(Gesture::Link { from: id, side, now: p, target: None });
            cx.notify();
            return;
        }
        // Handles of the one selected node.
        if self.sel.len() == 1
            && let Some(n) = self.doc.data.node(&self.sel[0]).filter(|n| !n.locked).cloned()
        {
            let near = |q: (f64, f64)| ((q.0 - s.0).powi(2) + (q.1 - s.1).powi(2)).sqrt() <= 8.;
            let (_, knob) = paint::rotate_handle(&n, &self.cam);
            if near(knob) {
                let c = n.rect().center();
                self.doc.checkpoint();
                self.gesture = Some(Gesture::Rotate { id: n.id.clone(), center: c, start_angle: (p.1 - c.1).atan2(p.0 - c.0), orig: n.rotation });
                return;
            }
            if let Some((h, _)) = paint::handle_points(&n, &self.cam).into_iter().find(|(_, q)| near(*q)) {
                self.doc.checkpoint();
                self.gesture = Some(Gesture::Resize { orig: n, handle: h, start: p });
                return;
            }
        }
        // Handles of a selected bezier connector.
        if let Some(eid) = self.sel_edge.clone()
            && let Some((_, cv::EdgePath::Cubic { c1, c2, .. })) = cv::geom::edge_paths(&self.doc.data).into_iter().find(|(i, _)| self.doc.data.edges[*i].id == eid)
        {
            for (second, cp) in [(false, c1), (true, c2)] {
                let q = self.cam.to_screen(cp);
                if ((q.0 - s.0).powi(2) + (q.1 - s.1).powi(2)).sqrt() <= 8. {
                    self.doc.checkpoint();
                    self.gesture = Some(Gesture::Control { edge: eid, second });
                    return;
                }
            }
        }
        if let Some(id) = self.doc.node_at(p, slop) {
            if ev.click_count >= 2 {
                self.select(self.doc.select_set(&id), cx);
                let page_body = self.doc.data.node(&id).is_some_and(|n| n.ty == NodeType::Page && cv::geom::local_point(n, p).1 > n.y + paint::CARD_HEADER as f64);
                if page_body {
                    self.edit_page_inside(&id, window, cx);
                } else if !self.open_card(&id, cx) {
                    self.start_edit(&id, false, false, window, cx);
                }
                return;
            }
            let set = self.doc.select_set(&id);
            let mut clicked = None;
            if shift {
                let mut sel = self.sel.clone();
                if set.iter().all(|i| sel.contains(i)) {
                    sel.retain(|i| !set.contains(i));
                } else {
                    sel.extend(set.into_iter().filter(|i| !self.sel.contains(i)));
                }
                let strokes = std::mem::take(&mut self.sel_strokes);
                self.select(sel, cx);
                self.sel_strokes = strokes;
            } else if !self.sel.contains(&id) {
                self.select(set, cx);
            } else {
                clicked = Some(id.clone());
            }
            if self.sel.contains(&id) {
                let ids = self.doc.move_set(&self.sel);
                let strokes = self.sel_strokes.clone();
                self.gesture = Some(Gesture::Move { ids, strokes, start: p, last: p, moved: false, clicked });
            }
            return;
        }
        if let Some(eid) = self.doc.edge_at(p, 6. / self.cam.scale) {
            self.select(Vec::new(), cx);
            self.sel_edge = Some(eid.clone());
            if ev.click_count >= 2 {
                self.start_edit(&eid, true, false, window, cx);
            }
            return;
        }
        // A pen or highlighter stroke: select it (Shift adds or takes it away) and drag it.
        if let Some(sid) = self.doc.stroke_at(p, slop) {
            self.sel_edge = None;
            if shift {
                if let Some(i) = self.sel_strokes.iter().position(|x| x == &sid) {
                    self.sel_strokes.remove(i);
                } else {
                    self.sel_strokes.push(sid.clone());
                }
                self.sel_at = Instant::now();
            } else if !self.sel_strokes.contains(&sid) {
                self.select(Vec::new(), cx);
                self.sel_strokes = vec![sid.clone()];
                self.sel_at = Instant::now();
            }
            if self.sel_strokes.contains(&sid) {
                let ids = self.doc.move_set(&self.sel);
                self.gesture = Some(Gesture::Move { ids, strokes: self.sel_strokes.clone(), start: p, last: p, moved: false, clicked: None });
            }
            cx.notify();
            return;
        }
        // A group's empty background, as in Obsidian: the press picks the group and a drag moves it
        // with what it holds. Shift starts a selection rectangle there instead; a double click still
        // writes a note.
        if !shift
            && ev.click_count == 1
            && let Some(id) = self.doc.frame_at(p)
        {
            let clicked = if self.sel.contains(&id) {
                Some(id.clone())
            } else {
                self.select(self.doc.select_set(&id), cx);
                None
            };
            let ids = self.doc.move_set(&self.sel);
            self.gesture = Some(Gesture::Move { ids, strokes: self.sel_strokes.clone(), start: p, last: p, moved: false, clicked });
            cx.notify();
            return;
        }
        // Empty canvas: double click writes a note there; a drag selects with a rectangle.
        if ev.click_count >= 2 {
            let mut n = Node::new(cv::new_id(), NodeType::Text);
            n.width = 200.;
            n.height = 120.;
            n.x = p.0 - 100.;
            n.y = p.1 - 60.;
            let id = self.doc.add_node(n);
            self.born.insert(id.clone(), Instant::now());
            self.select(vec![id.clone()], cx);
            self.changed(cx);
            self.start_edit(&id, false, true, window, cx);
            return;
        }
        self.sel_edge = None;
        let base = if shift { self.sel.clone() } else { Vec::new() };
        let base_strokes = if shift { self.sel_strokes.clone() } else { Vec::new() };
        if !shift {
            self.select(Vec::new(), cx);
        }
        self.gesture = Some(Gesture::Marquee { start: p, now: p, base, base_strokes });
    }

    fn mouse_move(&mut self, ev: &MouseMoveEvent, over: bool, cx: &mut Context<Self>) {
        if !self.full {
            return;
        }
        let s = self.rel(ev.position);
        let p = self.cam.to_canvas(s);
        self.pointer = over.then_some(s);
        let Some(g) = self.gesture.as_mut() else {
            if over && matches!(self.tool, Tool::Select | Tool::Connector) {
                let mut h = self.doc.node_at(p, 5. / self.cam.scale);
                // Just outside a card, on its side handles, the card stays the hovered one.
                if h.is_none() && self.side_handle_at(s).is_some() {
                    h = self.hover.clone();
                }
                if h != self.hover {
                    if h.is_some() {
                        self.hover_at = Instant::now();
                    }
                    self.hover = h;
                    cx.notify();
                }
            }
            if over && matches!(self.tool, Tool::Eraser | Tool::Pen | Tool::Marker) {
                cx.notify();
            }
            return;
        };
        match g {
            Gesture::Pan { last } => {
                self.cam.pan(s.0 - last.0, s.1 - last.1);
                *last = s;
                self.cam_anim = None;
            }
            Gesture::Finger { down, last } => {
                let o = self.bounds.get().origin;
                let from = (f32::from(down.position.x - o.x) as f64, f32::from(down.position.y - o.y) as f64);
                if ((s.0 - from.0).powi(2) + (s.1 - from.1).powi(2)).sqrt() < 2. * SLOP {
                    return;
                }
                self.cam.pan(s.0 - last.0, s.1 - last.1);
                self.cam_anim = None;
                self.gesture = Some(Gesture::Pan { last: s });
            }
            Gesture::Move { ids, strokes, start, last, moved, .. } => {
                let dist = ((p.0 - start.0).powi(2) + (p.1 - start.1).powi(2)).sqrt() * self.cam.scale;
                if !*moved && dist < SLOP {
                    return;
                }
                if !*moved {
                    *moved = true;
                    self.doc.checkpoint();
                }
                let (dx, dy) = (p.0 - last.0, p.1 - last.1);
                *last = p;
                let (ids, strokes) = (ids.clone(), strokes.clone());
                self.doc.move_by(&ids, dx, dy);
                self.doc.move_strokes(&strokes, dx, dy);
            }
            Gesture::Resize { orig, handle, start } => {
                let (o, h, st) = (orig.clone(), *handle, *start);
                self.doc.resize(&o, h, (p.0 - st.0, p.1 - st.1), ev.modifiers.shift);
            }
            Gesture::Rotate { id, center, start_angle, orig } => {
                let mut a = *orig + (p.1 - center.1).atan2(p.0 - center.0) - *start_angle;
                let step = std::f64::consts::PI / 12.;
                if ev.modifiers.shift {
                    a = (a / step).round() * step;
                } else if (a / step).round() * step - a < 0.04 && a - (a / step).round() * step < 0.04 {
                    a = (a / step).round() * step;
                }
                let id = id.clone();
                self.doc.set_rotation(&id, a);
            }
            Gesture::Marquee { start, now, base, base_strokes } => {
                *now = p;
                let r = Rect::from_points(*start, *now);
                let mut strokes = base_strokes.clone();
                for id in self.doc.strokes_in(&r) {
                    if !strokes.contains(&id) {
                        strokes.push(id);
                    }
                }
                self.sel_strokes = strokes;
                let mut ids = base.clone();
                for id in self.doc.nodes_in(&r) {
                    for k in self.doc.select_set(&id) {
                        if !ids.contains(&k) {
                            ids.push(k);
                        }
                    }
                }
                self.sel = ids;
                self.sel_at = crate::clock::ago(Duration::from_secs(1));
            }
            Gesture::Draw { points, last_screen } => {
                if ((s.0 - last_screen.0).powi(2) + (s.1 - last_screen.1).powi(2)).sqrt() >= 1.5 {
                    points.push(Pt { x: p.0, y: p.1 });
                    *last_screen = s;
                }
            }
            Gesture::Erase { path } => {
                path.push(p);
                let r = ERASER_R / self.cam.scale;
                for id in self.doc.strokes_near(p, r) {
                    self.fading.insert(id);
                }
            }
            Gesture::Connect { now, .. } => {
                *now = p;
                self.hover = self.doc.node_at(p, 5. / self.cam.scale);
            }
            Gesture::Link { from, now, target, .. } => {
                *now = p;
                let over = self.doc.node_at(p, 8. / self.cam.scale).filter(|id| id != from);
                *target = over.and_then(|id| self.doc.data.node(&id).map(|n| (id.clone(), cv::geom::nearest_side(n, p))));
            }
            Gesture::Control { edge, second } => {
                let (e, sc) = (edge.clone(), *second);
                self.doc.set_control(&e, sc, p);
            }
            Gesture::Create { now, .. } => *now = p,
        }
        cx.notify();
    }

    fn mouse_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(g) = self.gesture.take() else { return };
        if touch::cancelled() {
            self.doc.cancel();
            self.fading.clear();
            cx.notify();
            return;
        }
        match g {
            Gesture::Finger { down, .. } => {
                // Its tap: what a click there does.
                let s = self.rel(down.position);
                let p = self.cam.to_canvas(s);
                self.press_select(&down, s, p, false, window, cx);
                self.mouse_up(window, cx);
                return;
            }
            Gesture::Pan { .. } => {}
            Gesture::Move { ids, moved, clicked, .. } => {
                if moved {
                    self.doc.refit_frames(&ids);
                    if self.doc.commit() {
                        self.changed(cx);
                    }
                } else if let Some(id) = clicked {
                    // A click (no drag) on a node of a bigger selection selects just it (its group).
                    let set = self.doc.select_set(&id);
                    self.select(set, cx);
                }
            }
            Gesture::Resize { .. } | Gesture::Rotate { .. } | Gesture::Control { .. } => {
                if self.doc.commit() {
                    self.changed(cx);
                }
            }
            Gesture::Marquee { .. } => {
                self.sel_at = Instant::now();
            }
            Gesture::Draw { points, .. } => {
                let (color, width, kind) = if self.tool == Tool::Marker {
                    (self.marker_color.clone(), MARKER_WIDTH, StrokeKind::Highlighter)
                } else {
                    (self.pen_color.clone(), self.pen_width, StrokeKind::Ink)
                };
                if self.doc.add_stroke(points, &color, width, kind).is_some() {
                    self.changed(cx);
                }
            }
            Gesture::Erase { path } => {
                self.fading.clear();
                let n = self.doc.erase_along(&path, ERASER_R / self.cam.scale);
                if n > 0 {
                    self.changed(cx);
                }
            }
            Gesture::Connect { from, now } => {
                self.hover = None;
                match self.doc.node_at(now, 5. / self.cam.scale) {
                    Some(to) if to != from => {
                        if let Some(e) = self.doc.add_edge(&from, &to, self.edge_style.clone()) {
                            self.changed(cx);
                            self.select(Vec::new(), cx);
                            self.sel_edge = Some(e);
                        } else {
                            self.flash(folio_i18n::tr_static!("views-canvas-flash-already-items"), cx);
                        }
                    }
                    _ => {}
                }
            }
            Gesture::Link { from, side, target, .. } => match target {
                Some((to, ts)) => {
                    if let Some(e) = self.doc.add_edge_sides(&from, side, &to, ts, EdgeStyle::Arrow) {
                        self.changed(cx);
                        self.select(Vec::new(), cx);
                        self.sel_edge = Some(e);
                        self.sel_at = Instant::now();
                    } else {
                        self.flash(folio_i18n::tr_static!("views-canvas-flash-already-sides"), cx);
                    }
                }
                None => self.flash(folio_i18n::tr_static!("views-canvas-flash-drop-hint"), cx),
            },
            Gesture::Create { tool, start, now } => {
                let r = Rect::from_points(start, now);
                let small = r.w * self.cam.scale < 8. && r.h * self.cam.scale < 8.;
                let (ty, dw, dh) = if tool == Tool::Frame { (NodeType::Frame, 420., 300.) } else { (NodeType::Shape, 160., 100.) };
                let mut n = Node::new(cv::new_id(), ty.clone());
                if small {
                    n.x = start.0 - dw / 2.;
                    n.y = start.1 - dh / 2.;
                    n.width = dw;
                    n.height = dh;
                } else {
                    n.x = r.x;
                    n.y = r.y;
                    n.width = r.w.max(cv::edit::MIN_SIDE);
                    n.height = r.h.max(cv::edit::MIN_SIDE);
                }
                if ty == NodeType::Shape {
                    n.shape = self.shape.clone();
                } else {
                    n.text = folio_i18n::tr!("views-canvas-kind-group").into();
                    // The old app stored frames with a transparent fill.
                    n.color = Some("#00000000".into());
                }
                let id = n.id.clone();
                if ty == NodeType::Frame {
                    // A frame drawn around nodes takes them in.
                    let inside: Vec<String> = self.doc.nodes_in(&n.rect()).into_iter().filter(|i| self.doc.data.node(i).is_some_and(|m| m.ty != NodeType::Frame && n.rect().contains(m.rect().center()))).collect();
                    n.frame_child_ids = inside;
                    self.doc.change(|d| {
                        // Behind what it holds.
                        d.nodes.insert(0, n);
                        true
                    });
                } else {
                    self.doc.add_node(n);
                }
                self.born.insert(id.clone(), Instant::now());
                self.tool = Tool::Select;
                self.tool_epoch += 1;
                self.select(vec![id.clone()], cx);
                self.changed(cx);
                if ty == NodeType::Shape {
                    let _ = window;
                }
            }
        }
        cx.notify();
    }

    /// Two fingers: closer or farther, around the point between them.
    fn pinch(&mut self, ev: &gpui::PinchEvent, cx: &mut Context<Self>) {
        (self.cam_auto, self.cam_anim) = (None, None);
        self.cam.zoom_at(1. + ev.delta as f64, self.rel(ev.position));
        cx.notify();
    }

    fn wheel(&mut self, ev: &ScrollEvent, cx: &mut Context<Self>) {
        if self.full {
            self.cam_auto = None;
        }
        if !self.full {
            return;
        }
        let s = self.rel(ev.position);
        let m = ev.modifiers;
        self.cam_anim = None;
        let zoom = m.control || m.platform || matches!(ev.delta, ScrollDelta::Lines(_)) && !m.shift;
        let d = ev.delta.pixel_delta(px(40.));
        let (dx, dy) = (f32::from(d.x) as f64, f32::from(d.y) as f64);
        if zoom {
            let f = (dy * 0.0025).exp();
            self.cam.zoom_at(f, s);
        } else if m.shift && dx == 0. {
            self.cam.pan(dy, 0.);
        } else {
            self.cam.pan(dx, dy);
        }
        cx.notify();
    }

    // ------------------------------------------------------------------ keyboard

    fn key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.full {
            self.cam_auto = None;
        }
        if !self.full || self.typing() {
            return;
        }
        if self.search.as_ref().is_some_and(|s| s.editor.focus_handle(cx).is_focused(window)) {
            return;
        }
        let k = ev.keystroke.key.as_str();
        let m: Modifiers = ev.keystroke.modifiers;
        let cmd = m.control || m.platform;
        if k == "escape" {
            if self.gesture.is_some() {
                self.doc.cancel();
                self.gesture = None;
                self.fading.clear();
            } else if self.popup.take().is_some() {
            } else if self.search.is_some() {
                self.search = None;
            } else if !self.sel.is_empty() || self.sel_edge.is_some() || !self.sel_strokes.is_empty() {
                self.select(Vec::new(), cx);
                self.sel_edge = None;
            } else if self.tool != Tool::Select {
                self.set_tool(Tool::Select, cx);
            } else {
                cx.emit(CanvasEvent::Fullscreen(false));
            }
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if k == "space" && !cmd {
            if !self.space {
                self.space = true;
                cx.notify();
            }
            cx.stop_propagation();
            return;
        }
        let ro = self.read_only();
        let handled = match (k, cmd, m.shift) {
            ("delete" | "backspace", false, _) if !ro => {
                self.delete_selection(cx);
                true
            }
            ("d", true, _) if !ro => {
                self.duplicate_selection(cx);
                true
            }
            ("g", true, false) if !ro && self.sel.len() > 1 => {
                if !self.selection_grouped() {
                    self.toggle_group(cx);
                }
                true
            }
            ("g", true, true) if !ro => {
                if self.selection_grouped() {
                    self.toggle_group(cx);
                }
                true
            }
            ("l", true, true) if !ro && !self.sel.is_empty() => {
                self.toggle_lock(cx);
                true
            }
            ("]", true, _) if !ro => {
                self.reorder_selection(true, cx);
                true
            }
            ("[", true, _) if !ro => {
                self.reorder_selection(false, cx);
                true
            }
            ("a", true, _) => {
                let all = self.doc.data.nodes.iter().filter(|n| n.visible).map(|n| n.id.clone()).collect();
                self.select(all, cx);
                self.sel_strokes = self.doc.data.strokes.iter().map(|s| s.id.clone()).collect();
                true
            }
            ("f", true, _) => {
                self.open_search(window, cx);
                true
            }
            ("0", true, _) | ("1", false, true) => {
                self.fit(cx);
                true
            }
            ("=" | "+", true, _) => {
                self.zoom_by(1.25, cx);
                true
            }
            ("-", true, _) => {
                self.zoom_by(0.8, cx);
                true
            }
            ("enter" | "f2", false, _) if !ro && self.sel.len() == 1 => {
                let id = self.sel[0].clone();
                self.start_edit(&id, false, false, window, cx);
                true
            }
            ("enter" | "f2", false, _) if !ro && self.sel_edge.is_some() => {
                let id = self.sel_edge.clone().unwrap_or_default();
                self.start_edit(&id, true, false, window, cx);
                true
            }
            ("up" | "down" | "left" | "right", false, _) if !ro && (!self.sel.is_empty() || !self.sel_strokes.is_empty()) => {
                let step = if m.shift { 10. } else { 1. };
                let (dx, dy) = match k {
                    "up" => (0., -step),
                    "down" => (0., step),
                    "left" => (-step, 0.),
                    _ => (step, 0.),
                };
                let ids = self.doc.move_set(&self.sel);
                self.doc.checkpoint();
                self.doc.move_by(&ids, dx, dy);
                let strokes = self.sel_strokes.clone();
                self.doc.move_strokes(&strokes, dx, dy);
                self.doc.refit_frames(&ids);
                if self.doc.commit() {
                    self.changed(cx);
                }
                true
            }
            (_, false, false) if !ro => match k {
                "v" => {
                    self.set_tool(Tool::Select, cx);
                    true
                }
                "h" => {
                    self.set_tool(Tool::Hand, cx);
                    true
                }
                "t" => {
                    self.set_tool(Tool::Text, cx);
                    true
                }
                "r" => {
                    self.shape = ShapeType::Rectangle;
                    self.set_tool(Tool::Shape, cx);
                    true
                }
                "o" => {
                    self.shape = ShapeType::Ellipse;
                    self.set_tool(Tool::Shape, cx);
                    true
                }
                "c" => {
                    self.set_tool(Tool::Connector, cx);
                    true
                }
                "p" => {
                    self.ask(Popup::PagePick, window, cx);
                    true
                }
                "l" => {
                    self.ask(Popup::LinkUrl, window, cx);
                    true
                }
                "b" => {
                    self.set_tool(Tool::Pen, cx);
                    true
                }
                "m" => {
                    self.set_tool(Tool::Marker, cx);
                    true
                }
                "e" => {
                    self.set_tool(Tool::Eraser, cx);
                    true
                }
                "f" | "g" => {
                    self.set_tool(Tool::Frame, cx);
                    true
                }
                "a" | "i" => {
                    self.set_tool(Tool::File, cx);
                    true
                }
                _ => false,
            },
            _ => false,
        };
        if handled {
            cx.stop_propagation();
            cx.notify();
        }
    }

    fn key_up(&mut self, ev: &KeyUpEvent, cx: &mut Context<Self>) {
        if ev.keystroke.key == "space" && self.space {
            self.space = false;
            cx.notify();
        }
    }

    // ------------------------------------------------------------------ paint

    fn stroke_bounds(&mut self) {
        if self.stroke_bounds.0 != self.doc.revision {
            self.stroke_bounds = (self.doc.revision, self.doc.data.strokes.iter().map(|s| s.bounds()).collect());
        }
    }

    /// The camera the canvas is drawn with: the user's in full screen, else the whole content fitted.
    pub(crate) fn view_camera(&self) -> Camera {
        if self.full {
            return self.cam;
        }
        let (w, h) = self.view_size();
        match self.doc.data.content_bounds() {
            Some(b) => Camera::fit(&b, w, h, 24., 1.),
            None => Camera { x: w / 2., y: h / 2., scale: 1. },
        }
    }

    /// Paint the canvas (preview or editor). Called from the canvas element's paint.
    fn paint(&mut self, bounds: Bounds<Pixels>, hitbox: &Hitbox, window: &mut Window, cx: &mut Context<Self>) {
        self.bounds.set(bounds);
        self.visible.set(bounds.intersect(&window.content_mask().bounds));
        self.painted_at = Instant::now();
        let t = folio_ui::tokens(cx).clone();
        let pal = Pal::of(&t);
        let mut busy = false;
        if self.full {
            self.ensure_camera();
            busy |= self.step_camera();
        }
        let cam = self.view_camera();
        self.stroke_bounds();
        let now = Instant::now();
        self.born.retain(|_, t0| now.duration_since(*t0) < Duration::from_millis(600));
        let sel_t = (self.sel_at.elapsed().as_secs_f32() * 1000. / paint::APPEAR_MS).min(1.);
        let hits: &[String] = self.search.as_ref().map(|s| s.hits.as_slice()).unwrap_or(&[]);
        let hit = self.search.as_ref().and_then(|s| s.hits.get(s.ix)).map(String::as_str);
        let editing = self.editing.as_ref().filter(|e| !e.edge).map(|e| e.id.as_str());
        let titles = |n: &Node| self.page_title(n);
        let handle_card = if self.gesture.is_none() { self.handle_card().map(|n| n.id.clone()) } else { None };
        let link_target = match &self.gesture {
            Some(Gesture::Link { target: Some((id, side)), .. }) => Some((id.as_str(), *side)),
            _ => None,
        };
        let scene = Scene {
            data: &self.doc.data,
            cam,
            sel: if self.full { &self.sel } else { &[] },
            sel_edge: if self.full { self.sel_edge.as_deref() } else { None },
            hits,
            hit,
            fading: &self.fading,
            editing,
            images: &self.images,
            stroke_bounds: &self.stroke_bounds.1,
            grid: self.full && self.grid,
            born: &self.born,
            sel_t,
            reduce_motion: t.reduce_motion,
            handles: self.full && self.gesture.as_ref().is_none_or(|g| !matches!(g, Gesture::Move { moved: true, .. } | Gesture::Resize { .. } | Gesture::Rotate { .. })),
            sel_strokes: if self.full { &self.sel_strokes } else { &[] },
            raster: Some(&self.raster),
            still_images: false,
            cards: Some(paint::Cards { pages: &self.pages, titles: &titles, loading_links: &self.link_loading }),
            side_handles: handle_card.as_deref().map(|id| (id, (self.hover_at.elapsed().as_secs_f32() * 1000. / paint::APPEAR_MS).min(1.), self.knob_shown(id))),
            link_target,
        };
        self.raster.borrow_mut().begin_frame();
        let t_paint = Instant::now();
        busy |= paint::paint_scene(&scene, bounds, &pal, window, cx);
        self.link_hits = paint::take_links();
        if self.editing.is_none() {
            self.links_stale = false;
            if let Some((at, s)) = self.pending_link.take()
                && let Some(url) = self.link_at(at)
            {
                self.gesture = None;
                let me = cx.entity();
                cx.defer(move |cx| me.update(cx, |v, cx| v.follow_link(&url, s, cx)));
            }
        }
        self.raster.borrow_mut().drop_unused(window);
        busy |= self.paint_drop_zone(&pal, t.reduce_motion, window, cx);
        if self.full {
            self.paint_live(bounds, &pal, window);
            crate::trace!("canvas paint {:.2} ms ({} nodes, {} strokes, zoom {:.2})", t_paint.elapsed().as_secs_f64() * 1000., self.doc.data.nodes.len(), self.doc.data.strokes.len(), self.cam.scale);
        }
        let cursor = if !self.full {
            CursorStyle::PointingHand
        } else if matches!(self.gesture, Some(Gesture::Pan { .. })) {
            CursorStyle::ClosedHand
        } else if self.space || self.tool == Tool::Hand {
            CursorStyle::OpenHand
        } else {
            match self.tool {
                Tool::Text => CursorStyle::IBeam,
                Tool::Pen | Tool::Marker | Tool::Shape | Tool::Frame | Tool::Connector | Tool::Eraser => CursorStyle::Crosshair,
                _ if matches!(self.gesture, Some(Gesture::Link { .. })) => CursorStyle::Crosshair,
                _ if matches!(self.gesture, Some(Gesture::Move { moved: true, .. })) => CursorStyle::ClosedHand,
                _ if self.hover.is_some() || self.link_under_pointer().is_some() => CursorStyle::PointingHand,
                _ => CursorStyle::Arrow,
            }
        };
        window.set_cursor_style(cursor, hitbox);
        if busy {
            window.request_animation_frame();
        }
    }

    /// What a gesture shows while it runs: marquee, the stroke being drawn, the connector being
    /// pulled, the box of a new shape, the eraser.
    fn paint_live(&self, bounds: Bounds<Pixels>, pal: &Pal, window: &mut Window) {
        use gpui::{BorderStyle, PathBuilder, size};
        let o = bounds.origin;
        let q = |p: (f64, f64)| {
            let s = self.cam.to_screen(p);
            point(o.x + px(s.0 as f32), o.y + px(s.1 as f32))
        };
        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| match &self.gesture {
            Some(Gesture::Marquee { start, now, .. }) => {
                let r = Rect::from_points(*start, *now);
                let b = paint::screen_rect(&self.cam, o, &r);
                window.paint_quad(gpui::quad(b, px(3.), paint::alpha(pal.accent, 0.08), px(1.), paint::alpha(pal.accent, 0.7), BorderStyle::Solid));
            }
            Some(Gesture::Draw { points, .. }) if points.len() > 1 => {
                let (c, w) = if self.tool == Tool::Marker {
                    (paint::alpha(paint::ink(&self.marker_color, pal), 0.35), MARKER_WIDTH)
                } else {
                    (paint::ink(&self.pen_color, pal), self.pen_width)
                };
                let w = (w * self.cam.scale) as f32;
                let pts: Vec<Point<Pixels>> = points.iter().map(|p| q((p.x, p.y))).collect();
                let mut pb = PathBuilder::stroke(px(w)).with_style(gpui::PathStyle::Stroke(gpui::StrokeOptions { line_width: w, line_cap: gpui::LineCap::Round, line_join: gpui::LineJoin::Round, miter_limit: 4. }));
                pb.add_polygon(&pts, false);
                if let Ok(p) = pb.build() {
                    window.paint_path(p, c);
                }
            }
            Some(Gesture::Connect { from, now }) => {
                if let Some(n) = self.doc.data.node(from) {
                    let a = cv::geom::edge_anchor(n, *now);
                    let mut pb = PathBuilder::stroke(px(1.8)).dash_array(&[px(5.), px(4.)]);
                    pb.move_to(q(a));
                    pb.line_to(q(*now));
                    if let Ok(p) = pb.build() {
                        window.paint_path(p, pal.accent);
                    }
                    for id in [Some(from), self.hover.as_ref()].into_iter().flatten() {
                        if let Some(m) = self.doc.data.node(id) {
                            let b = paint::screen_rect(&self.cam, o, &cv::geom::node_aabb(m).inflate(4. / self.cam.scale));
                            window.paint_quad(gpui::quad(b, px(6.), gpui::transparent_black(), px(2.), paint::alpha(pal.accent, 0.8), BorderStyle::Solid));
                        }
                    }
                }
            }
            Some(Gesture::Link { from, side, now, target }) => {
                if let Some(n) = self.doc.data.node(from) {
                    let a = cv::geom::side_point(n, *side);
                    let na = cv::geom::side_normal(n, *side);
                    let (b, nb) = match target.as_ref().and_then(|(id, s)| Some((self.doc.data.node(id)?, *s))) {
                        Some((m, s)) => (cv::geom::side_point(m, s), Some(cv::geom::side_normal(m, s))),
                        None => (*now, None),
                    };
                    if let cv::EdgePath::Cubic { a, c1, c2, b } = cv::EdgePath::pulled(a, na, b, nb) {
                        let mut pb = PathBuilder::stroke(px(2.)).dash_array(&[px(5.), px(4.)]);
                        pb.move_to(q(a));
                        pb.cubic_bezier_to(q(b), q(c1), q(c2));
                        if let Ok(p) = pb.build() {
                            window.paint_path(p, pal.accent);
                        }
                        let path = cv::EdgePath::Cubic { a, c1, c2, b };
                        let tri: Vec<Point<Pixels>> = path.arrowhead(10. / self.cam.scale.max(0.6)).iter().map(|p| q(*p)).collect();
                        let mut pb = PathBuilder::fill();
                        pb.add_polygon(&tri, true);
                        if let Ok(p) = pb.build() {
                            window.paint_path(p, pal.accent);
                        }
                    }
                }
            }
            Some(Gesture::Create { start, now, tool }) => {
                let r = Rect::from_points(*start, *now);
                let b = paint::screen_rect(&self.cam, o, &r);
                if *tool == Tool::Frame || self.shape == ShapeType::Rectangle {
                    window.paint_quad(gpui::quad(b, px(4.), paint::alpha(pal.accent, 0.06), px(1.5), paint::alpha(pal.accent, 0.8), if *tool == Tool::Frame { BorderStyle::Dashed } else { BorderStyle::Solid }));
                } else {
                    let mut n = Node::new("", NodeType::Shape);
                    n.shape = self.shape.clone();
                    n.x = r.x;
                    n.y = r.y;
                    n.width = r.w.max(1.);
                    n.height = r.h.max(1.);
                    let pts: Vec<Point<Pixels>> = cv::geom::node_outline(&n).iter().map(|p| q(*p)).collect();
                    let mut pb = PathBuilder::stroke(px(1.5));
                    pb.add_polygon(&pts, true);
                    if let Ok(p) = pb.build() {
                        window.paint_path(p, paint::alpha(pal.accent, 0.8));
                    }
                }
            }
            _ => {
                if self.tool == Tool::Eraser
                    && let Some(s) = self.pointer
                {
                    let r = ERASER_R as f32;
                    let c = point(o.x + px(s.0 as f32), o.y + px(s.1 as f32));
                    window.paint_quad(gpui::quad(gpui::Bounds::new(c - point(px(r), px(r)), size(px(2. * r), px(2. * r))), px(r), paint::alpha(pal.text, 0.06), px(1.), paint::alpha(pal.text, 0.5), BorderStyle::Solid));
                }
            }
        });
        if let Some(Gesture::Erase { path }) = &self.gesture
            && let Some(last) = path.last()
        {
            let r = ERASER_R as f32;
            let c = q(*last);
            window.paint_quad(gpui::quad(gpui::Bounds::new(c - point(px(r), px(r)), gpui::size(px(2. * r), px(2. * r))), px(r), paint::alpha(pal.danger, 0.1), px(1.), paint::alpha(pal.danger, 0.7), gpui::BorderStyle::Solid));
        }
    }

    /// The canvas element: paints the scene and listens to the pointer over it.
    pub(crate) fn surface(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        use gpui::{IntoElement, Styled, canvas};
        let me = cx.entity();
        canvas(
            move |bounds, window, _| (bounds, window.insert_hitbox(bounds, HitboxBehavior::Normal)),
            move |_, (bounds, hitbox), window, cx| {
                let (m, hb) = (me.clone(), hitbox.clone());
                m.update(cx, |this, cx| this.paint(bounds, &hb, window, cx));
                let (m, hb) = (me.clone(), hitbox.clone());
                window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble && hb.is_hovered(window) {
                        m.update(cx, |this, cx| this.mouse_down(ev, window, cx));
                        cx.stop_propagation();
                    }
                });
                let (m, hb) = (me.clone(), hitbox.clone());
                window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble {
                        let over = hb.is_hovered(window);
                        m.update(cx, |this, cx| {
                            if this.full && (this.gesture.is_some() || over) {
                                this.mouse_move(ev, over, cx);
                            } else if !over && this.pointer.is_some() {
                                this.pointer = None;
                                if this.tool == Tool::Eraser {
                                    cx.notify();
                                }
                            }
                        });
                    }
                });
                let m = me.clone();
                window.on_mouse_event(move |_: &MouseUpEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble {
                        m.update(cx, |this, cx| this.mouse_up(window, cx));
                    }
                });
                let (m, hb) = (me.clone(), hitbox.clone());
                window.on_mouse_event(move |ev: &gpui::PinchEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble && hb.is_hovered(window) && m.read(cx).full {
                        m.update(cx, |this, cx| this.pinch(ev, cx));
                        cx.stop_propagation();
                    }
                });
                let (m, hb) = (me.clone(), hitbox.clone());
                window.on_mouse_event(move |ev: &ScrollEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble && hb.is_hovered(window) {
                        let full = m.read(cx).full;
                        if full {
                            m.update(cx, |this, cx| this.wheel(ev, cx));
                            cx.stop_propagation();
                        }
                    }
                });
            },
        )
        .size_full()
        .into_any_element()
    }

    pub(crate) fn on_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.key_down(ev, window, cx);
    }

    pub(crate) fn on_key_up(&mut self, ev: &KeyUpEvent, cx: &mut Context<Self>) {
        self.key_up(ev, cx);
    }

    /// The node being edited, on the screen (relative to the view), and its colours.
    pub(crate) fn editing_box(&self) -> Option<(Bounds<Pixels>, Option<(gpui::Hsla, gpui::Hsla)>, bool)> {
        let e = self.editing.as_ref()?;
        if e.edge {
            let d = &self.doc.data;
            let (i, path) = cv::geom::edge_paths(d).into_iter().find(|(i, _)| d.edges[*i].id == e.id)?;
            let _ = i;
            let m = self.cam.to_screen(path.midpoint());
            return Some((Bounds::new(point(px(m.0 as f32 - 90.), px(m.1 as f32 - 16.)), gpui::size(px(180.), px(32.))), None, true));
        }
        let n = self.doc.data.node(&e.id)?;
        let r = cv::geom::node_aabb(n);
        let b = paint::screen_rect(&self.cam, point(px(0.), px(0.)), &r);
        Some((b, None, n.ty == NodeType::Shape))
    }
}
