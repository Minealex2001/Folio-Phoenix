//! The main pane: page title + blocks in a virtualized variable-height list,
//! and the glue between the text editor, the document model and the list.
//!
//! One `TextEditor` entity serves the whole page. `Doc` (no GPUI) owns the
//! blocks, undo history and dirty tracking; every structural change goes
//! through `structural`, which mirrors the change into the `ListState` with
//! `splice` (never a reset) so the scroll position survives.

use folio_i18n::tr;
use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use web_time::{Duration, Instant};

#[cfg(test)]
use folio_core::Block;
use gpui::{
    AnyElement, App, Context, DispatchPhase, Entity, EventEmitter, FocusHandle, Focusable, FontWeight, IntoElement,
    KeyBinding, ListAlignment, ListOffset, ListState, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Render, SharedString, Subscription, WeakEntity, Window, actions, canvas,
    div, fill, list, point, prelude::*, px, size, Bounds,
};

use folio_ui::surfaces::EmptyState;
use folio_ui::{IconName, Tokens};

use crate::blocks::{RowCtx, render_block};
use crate::doc::{Doc, Edited};
use crate::editor::{EditorEvent, Nav, TextEditor};
use crate::page_ext::{ImgState, MenuKind};
use crate::heights::{FOOTER_UID, HEADER_UID, HeightModel, RowInfo, Shape, thumb};
use crate::history::{Applied, Caret, Class};
use crate::markup;
use crate::model::{DocBlock, Kind};
use crate::perf::Perf;
use crate::writer::WriterHandle;
use crate::shortcuts;
use crate::text;
use crate::theme::Theme;
use gpui::AnimationExt as _;

/// How long a block reached through a citation or a search result stays marked.
const LANDED_FOR: Duration = Duration::from_millis(2200);

/// The mark of a block reached through a citation: the accent glow fades out; with «Reducir movimiento» it
/// stays still and goes away at once when [`LANDED_FOR`] ends.
fn landed_glow(el: AnyElement, uid: u64, epoch: usize, tk: &folio_ui::Tokens) -> AnyElement {
    let glow = tk.accent_soft;
    let base = div().rounded(tk.radius_md).bg(glow).child(el);
    if tk.reduce_motion {
        return base.into_any_element();
    }
    let clear = gpui::Hsla { a: 0., ..glow };
    base.with_animation(
        folio_ui::motion::replay_id(format!("landed{uid}"), epoch),
        gpui::Animation::new(LANDED_FOR).with_easing(gpui::ease_in_out),
        move |d, v| d.bg(folio_ui::motion::blend(glow, clear, (v - 0.35).max(0.) / 0.65)),
    )
    .into_any_element()
}

/// The line of «Guardar como página» while the web downloads: a turning circle and the text breathing; with
/// «Reducir movimiento», both still.
fn web_saving(el: AnyElement, uid: u64, tk: &folio_ui::Tokens) -> AnyElement {
    let spinner = folio_ui::Icon::new(folio_ui::IconName::LoaderCircle).size(tk.icon_sm).color(tk.accent).spin(true);
    let text = div().flex_1().min_w_0().child(el);
    let text = if tk.reduce_motion {
        text.opacity(0.7).into_any_element()
    } else {
        text.with_animation(
            gpui::ElementId::Name(format!("websaving{uid}").into()),
            gpui::Animation::new(Duration::from_millis(1400)).repeat().with_easing(gpui::ease_in_out),
            |d, v| d.opacity(0.55 + 0.45 * (1. - (v * 2. - 1.).abs())),
        )
        .into_any_element()
    };
    div().flex().items_center().gap(px(6.)).child(div().flex_none().pl(px(2.)).child(spinner)).child(text).into_any_element()
}

actions!(folio_page, [Undo, Redo]);

const CONTEXT: &str = "FolioPage";

thread_local! {
    /// (rows built, time spent building them) since the last `FOLIO_TRACE` report.
    static ROW_STATS: std::cell::Cell<(u32, Duration)> = const { std::cell::Cell::new((0, Duration::ZERO)) };
}

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new(crate::keys::cmd!("z"), Undo, Some(CONTEXT)),
        KeyBinding::new(crate::keys::cmd!("y"), Redo, Some(CONTEXT)),
        KeyBinding::new(crate::keys::cmd!("shift-z"), Redo, Some(CONTEXT)),
        // A task's description, also where there is no page around it (the Tasks screen).
        KeyBinding::new(crate::keys::cmd!("z"), Undo, Some(crate::composite_view::DOCUMENT_CONTEXT)),
        KeyBinding::new(crate::keys::cmd!("y"), Redo, Some(crate::composite_view::DOCUMENT_CONTEXT)),
        KeyBinding::new(crate::keys::cmd!("shift-z"), Redo, Some(crate::composite_view::DOCUMENT_CONTEXT)),
    ]);
    crate::selection::bind_keys(cx);
}

pub enum PageState {
    Empty(SharedString),
    Loading,
    Ready,
    Error(SharedString),
}

pub struct Timings {
    pub load: Duration,
    pub first_frame: Option<Duration>,
}

pub enum PageEvent {
    /// The content changed (the save state in the status line may need a refresh).
    Changed,
    /// The title was edited in the page header.
    TitleChanged { page_id: String, title: String },
    /// `--bench-open`: the first frame of a page was painted and reported.
    BenchFrame,
    /// A breadcrumb ancestor was clicked.
    OpenPage { page_id: String },
    /// A mention was opened with Ctrl+click or middle click.
    OpenPageInNewTab { page_id: String },
    /// A link to one block of a page (`folio://open/<id>#<block>`): open the page there.
    OpenBlock { page_id: String, block: String, new_tab: bool },
    /// A page was created from the `@` menu: the tree has to be read again.
    PageCreated,
    /// A page was created under this one from the `/` menu: read the tree again and open it to be named.
    ChildCreated { page_id: String },
    /// The page's icon or one of its header fields (description, cover, properties, tags) was
    /// stored: tree rows and tabs show the new icon.
    MetaChanged { page_id: String },
    /// A background job of the page ended: a toast (`open`: a page it offers to open).
    Notice { message: String, error: bool, open: Option<String> },
    /// The cursor moved, came or went (who shares the notebook sees where it is).
    Caret,
    /// «Traer tareas de…» of a board.
    LinkBoard { block: String },
    /// «Mover a otra página» of a task block.
    MoveTask { block: String, title: String },
    /// «Comentar» of the words selected: their block, and what they say.
    Comment { block: String, quote: String },
    /// The mark of a published page was clicked.
    Published,
    /// Something that would change a locked page was tried: the window offers to unlock it.
    Locked,
}

/// Inline formatting the toolbar can apply.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Bold,
    Italic,
    Code,
    /// `==text==` and its colours; `None` is the button (the last colour, or off).
    Highlight(Option<crate::markup::HighlightOp>),
    Ink(crate::markup::InkOp),
    Link,
    /// Inline formula `\( … \)`.
    Math,
}

/// Block types offered by the toolbar's select.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockChoice {
    Text,
    H1,
    H2,
    H3,
    Bullet,
    Numbered,
    Todo,
    Quote,
    Callout,
    Toggle,
    Code,
    Table,
    Equation,
    Mermaid,
}

impl BlockChoice {
    /// The choices of the "Convertir en" menu, in order: the text kinds, then the kinds whose
    /// content is also plain source text (see `Kind::is_convertible`).
    pub const ALL: [BlockChoice; 14] = [
        BlockChoice::Text,
        BlockChoice::H1,
        BlockChoice::H2,
        BlockChoice::H3,
        BlockChoice::Bullet,
        BlockChoice::Numbered,
        BlockChoice::Todo,
        BlockChoice::Quote,
        BlockChoice::Callout,
        BlockChoice::Toggle,
        BlockChoice::Code,
        BlockChoice::Table,
        BlockChoice::Equation,
        BlockChoice::Mermaid,
    ];

    /// Icon of the choice, the same as its slash command's.
    pub fn icon(self) -> IconName {
        crate::slash::icon(match self {
            BlockChoice::Text => "folio.command.paragraph",
            BlockChoice::H1 => "folio.command.h1",
            BlockChoice::H2 => "folio.command.h2",
            BlockChoice::H3 => "folio.command.h3",
            BlockChoice::Bullet => "folio.command.bullet",
            BlockChoice::Numbered => "folio.command.numbered",
            BlockChoice::Todo => "folio.command.todo",
            BlockChoice::Quote => "folio.command.quote",
            BlockChoice::Callout => "folio.command.callout",
            BlockChoice::Toggle => "folio.command.toggle",
            BlockChoice::Code => "folio.command.code",
            BlockChoice::Table => "folio.command.table",
            BlockChoice::Equation => "folio.command.equation",
            BlockChoice::Mermaid => "folio.command.mermaid",
        })
    }

    /// Menu label of the choice.
    pub fn menu_label(self) -> &'static str {
        Self::label_of(&self.kind())
    }

    pub fn kind(self) -> Kind {
        match self {
            BlockChoice::Text => Kind::Paragraph,
            BlockChoice::H1 => Kind::H1,
            BlockChoice::H2 => Kind::H2,
            BlockChoice::H3 => Kind::H3,
            BlockChoice::Bullet => Kind::Bullet,
            BlockChoice::Numbered => Kind::Numbered(1),
            BlockChoice::Todo => Kind::Todo,
            BlockChoice::Quote => Kind::Quote,
            BlockChoice::Callout => Kind::Callout { icon: None },
            BlockChoice::Toggle => Kind::Toggle,
            BlockChoice::Code => Kind::Code { language: None },
            BlockChoice::Table => Kind::Table,
            BlockChoice::Equation => Kind::Other("equation".into()),
            BlockChoice::Mermaid => Kind::Other("mermaid".into()),
        }
    }

    /// The label the select shows for a block kind.
    pub fn label_of(kind: &Kind) -> &'static str {
        match kind {
            Kind::H1 => folio_i18n::tr_static!("editor-blocks-label-h1"),
            Kind::H2 => folio_i18n::tr_static!("editor-blocks-label-h2"),
            Kind::H3 => folio_i18n::tr_static!("editor-blocks-label-h3"),
            Kind::Bullet => folio_i18n::tr_static!("editor-blocks-label-bullet"),
            Kind::Numbered(_) => folio_i18n::tr_static!("editor-blocks-label-numbered"),
            Kind::Todo => folio_i18n::tr_static!("editor-blocks-label-todo"),
            Kind::Quote => folio_i18n::tr_static!("editor-blocks-label-quote"),
            Kind::Callout { .. } => folio_i18n::tr_static!("editor-blocks-label-callout"),
            Kind::Toggle => folio_i18n::tr_static!("editor-blocks-label-toggle"),
            Kind::Code { .. } => folio_i18n::tr_static!("editor-blocks-label-code"),
            Kind::Table => folio_i18n::tr_static!("editor-blocks-label-table"),
            Kind::Other(n) if &**n == "equation" => folio_i18n::tr_static!("editor-blocks-label-equation"),
            Kind::Other(n) if &**n == "mermaid" => folio_i18n::tr_static!("editor-formula-mermaid-label"),
            _ => folio_i18n::tr_static!("editor-blocks-comp-ph-text"),
        }
    }
}

/// One heading of the page, for the outline panel.
#[derive(Clone, Debug, PartialEq)]
pub struct OutlineEntry {
    pub block_ix: usize,
    pub block_id: String,
    /// 1..=3
    pub level: u8,
    pub title: String,
}

/// The headings of a page, in order.
pub fn outline_of(blocks: &[DocBlock]) -> Vec<OutlineEntry> {
    blocks
        .iter()
        .enumerate()
        .filter_map(|(block_ix, b)| {
            let level = match b.kind {
                Kind::H1 => 1,
                Kind::H2 => 2,
                Kind::H3 => 3,
                _ => return None,
            };
            Some(OutlineEntry { block_ix, block_id: b.id.clone(), level, title: b.display().trim().to_string() })
        })
        .collect()
}

/// Words in the page's text blocks (code, dividers and unknown blocks do not count).
pub fn word_count(blocks: &[DocBlock]) -> usize {
    blocks.iter().filter(|b| b.kind.is_text()).map(|b| b.source.split_whitespace().count()).sum::<usize>()
        + blocks.iter().map(|b| match &b.kind {
            Kind::Other(n) => folio_interop::composite::word_count(n, &b.source),
            _ => 0,
        }).sum::<usize>()
}

/// What the list row that holds the editor is (see `PageView::mark_focus_row`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum RowTarget {
    Title,
    Block(u64),
}

impl EventEmitter<PageEvent> for PageView {}

pub struct PageView {
    pub title: SharedString,
    pub emoji: Option<SharedString>,
    pub state: PageState,
    pub(crate) doc: Doc,
    pub(crate) page_id: Option<String>,
    /// Modo zen (the window's, `app.rs`): the text column is 740 px and «Ancho completo» waits.
    pub(crate) zen: bool,
    /// Indices into `doc.blocks` currently shown (children of collapsed
    /// toggles hidden); ascending.
    pub(crate) visible: Vec<usize>,
    /// The blocks drawn, in their order: `visible` and those inside columns.
    pub(crate) shown: Vec<usize>,
    /// Where each block is (`columns.rs`).
    pub(crate) slots: Vec<Option<folio_core::columns::Slot>>,
    /// The callouts whose box goes behind each block.
    pub(crate) shells: std::collections::HashMap<usize, Vec<crate::callout::Shell>>,
    pub list_state: ListState,
    pub timings: Option<Timings>,
    pub(crate) pending_first_frame: Option<Instant>,
    /// `uid` of the block being edited.
    pub(crate) editing: Option<u64>,
    /// Other people's cursors, by block.
    pub(crate) peers: std::collections::HashMap<String, Vec<crate::peers::Peer>>,
    /// The words with a comment, by block; and whether there is somebody to comment for.
    pub(crate) remarks: std::collections::HashMap<String, Vec<crate::remarks::Remark>>,
    pub(crate) commentable: bool,
    pub(crate) editor: Option<(Entity<TextEditor>, Subscription)>,
    pub(crate) focus_handle: FocusHandle,
    /// Row heights (estimated / measured) behind the scrollbar thumb.
    pub(crate) heights: Rc<RefCell<HeightModel>>,
    pub(crate) sb: Rc<Sb>,
    /// The row list of `heights` is out of date (rebuilt at the next render).
    pub(crate) rows_dirty: bool,
    pub(crate) clock: Instant,
    /// Where edits are sent (None: in-memory page, e.g. `--stress`).
    pub(crate) writer: Option<WriterHandle>,
    /// The editor is pointed at the page title instead of a block.
    pub(crate) editing_title: bool,
    /// The list row that carries the editor's focus handle, so GPUI keeps
    /// rendering it (and therefore keeps routing keys and text input to the
    /// editor) even when it is scrolled out of view.
    pub(crate) focus_row: Option<RowTarget>,
    /// A splice may have dropped the handle of `focus_row`; set it again.
    pub(crate) focus_row_stale: bool,
    /// Block to scroll to once the page has loaded (search results).
    pub(crate) scroll_to_block: Option<String>,
    /// The block a jump landed on (Quill citation, search result) glows for a moment: (uid, epoch).
    pub(crate) landed: Option<(u64, usize)>,
    landed_epoch: usize,
    pub(crate) pending_title_edit: bool,
    /// While the scrollbar thumb is dragged: grab offset inside the thumb.
    pub(crate) scroll_drag: Option<Pixels>,
    /// The glyph warm-up has been painted (see `glyph_warmup`).
    pub(crate) warmed: bool,
    /// Word count and outline: computed lazily once the content has been still (never per frame).
    pub(crate) words: usize,
    pub(crate) outline: Vec<OutlineEntry>,
    pub(crate) stats_ready: bool,
    pub(crate) stats_dirty: bool,
    pub(crate) last_change: Instant,
    /// When the person last changed the content (typing, structure…; never a load, nor another device).
    pub(crate) last_edit: Option<Instant>,
    /// Ancestors of the page for the breadcrumb, root first.
    pub(crate) crumbs: Vec<(String, SharedString)>,
    /// Scroll position to restore once the blocks are in (tab switch).
    pub(crate) restore_scroll: Option<(usize, f32)>,
    /// Tables, pictures, slash menu, block drag (see `page_ext.rs`).
    pub(crate) ext: crate::page_ext::PageExt,
    /// Selected blocks (see `selection.rs`).
    pub(crate) sel: crate::selection::SelState,
    /// Quill inside the editor: menu, prompt bar, proposal (see `page_quill.rs`).
    pub(crate) quill: crate::page_quill::InlineState,
    /// Header fields and popovers (see `page_header.rs`).
    pub(crate) hdr: crate::page_header::HeaderUi,
    /// Other devices' changes brought into the open page (see `page_live.rs`).
    pub(crate) live: crate::page_live::Live,
    /// Bumped whenever the blocks are read from scratch: rows asked for before are of no use after.
    pub(crate) doc_epoch: u64,
}

/// Rows before/after the blocks: the title header and a bottom spacer.
/// The text column in modo zen (as in the previous Folio).
const ZEN_WIDTH: f32 = 740.;
const HEADER_ROWS: usize = 1;
const FOOTER_ROWS: usize = 1;
/// Height of the strip under a table that holds the add row / column buttons.
pub(crate) const TABLE_STRIP: f32 = 22.;
/// Height hint for the list's unmeasured rows before the model knows better.
const ROW_HEIGHT_HINT: f32 = 34.;

/// Why the list's scroll offset may legitimately change (see `scrollbar_probe`).
pub(crate) const CAUSE_WHEEL: u8 = 1;
pub(crate) const CAUSE_DRAG: u8 = 2;
/// Typing / caret moves ask the editor to keep the caret in view.
pub(crate) const CAUSE_REVEAL: u8 = 4;
/// The page itself scrolled the list (`scroll_to`, ...).
pub(crate) const CAUSE_OURS: u8 = 8;
/// Rows were spliced into / out of the list.
pub(crate) const CAUSE_STRUCT: u8 = 16;

/// Thumb geometry of the last frame, in window pixels / track pixels.
#[derive(Clone, Copy, Debug)]
struct Geo {
    vp_top: f32,
    vp: f32,
    thumb_h: f32,
    thumb_top: f32,
}

/// Scrollbar state shared with the canvases that paint it.
#[derive(Default)]
pub(crate) struct Sb {
    pub(crate) geo: std::cell::Cell<Option<Geo>>,
    /// While dragging: where the thumb is drawn (follows the mouse exactly).
    pub(crate) drag_top: std::cell::Cell<Option<f32>>,
    /// List width the unmeasured rows were last given a height hint for.
    pub(crate) hinted: std::cell::Cell<f32>,
    pub(crate) last_top: std::cell::Cell<Option<(usize, f32)>>,
    pub(crate) last_width: std::cell::Cell<f32>,
    /// `CAUSE_*` bits since the last frame.
    pub(crate) cause: std::cell::Cell<u8>,
}

/// Runs right after the list has been laid out in a frame: feeds the heights
/// the list measured into the model, re-hints unmeasured rows after a width
/// change, logs scroll-offset changes (`FOLIO_TRACE`), and returns the thumb.
fn scrollbar_probe(
    list: &ListState,
    heights: &Rc<RefCell<HeightModel>>,
    sb: &Sb,
    _track: Bounds<Pixels>,
) -> Option<Geo> {
    let vpb = list.viewport_bounds();
    let width = f32::from(vpb.size.width);
    let mut m = heights.borrow_mut();
    let top = list.logical_scroll_top();
    let n = m.row_count().min(list.item_count());
    for row in top.item_ix..n.min(top.item_ix + 300) {
        match list.bounds_for_item(row) {
            Some(b) => m.record(row, f32::from(b.size.height)),
            None => break,
        }
    }
    if width > 0. && (sb.hinted.get() - width).abs() > 0.5 {
        sb.hinted.set(width);
        // Unmeasured rows (all of them after a width change) count as the
        // mean estimate instead of 0, which keeps wheel clamping sane.
        let _ = list.clone().with_uniform_item_height(px(m.average()));
    }

    let cur = (top.item_ix, f32::from(top.offset_in_item));
    if let Some(prev) = sb.last_top.get()
        && (prev.0 != cur.0 || (prev.1 - cur.1).abs() > 0.5)
        && crate::trace::enabled()
    {
        let cause = sb.cause.get();
        let kind = if cause & (CAUSE_WHEEL | CAUSE_DRAG) != 0 {
            "user"
        } else if (sb.last_width.get() - width).abs() > 0.5 {
            "resize"
        } else if cause & CAUSE_REVEAL != 0 {
            "reveal"
        } else if cause & CAUSE_OURS != 0 {
            "page"
        } else if cause & CAUSE_STRUCT != 0 {
            "splice"
        } else {
            "UNEXPLAINED"
        };
        crate::trace!(
            "scroll top {:?} -> {:?} [{kind}] causes={cause:#b} row heights around top: {:?}",
            prev,
            cur,
            (top.item_ix.saturating_sub(1)..(top.item_ix + 2).min(m.row_count()))
                .map(|r| (r, m.height(r)))
                .collect::<Vec<_>>()
        );
    }
    sb.last_top.set(Some(cur));
    sb.last_width.set(width);
    sb.cause.set(0);

    let vp = f32::from(vpb.size.height);
    let pos = m.offset_of(top.item_ix) + f32::from(top.offset_in_item);
    let Some((thumb_h, thumb_top)) = thumb(vp, m.total(), pos) else {
        sb.geo.set(None);
        return None;
    };
    let geo = Geo { vp_top: f32::from(vpb.top()), vp, thumb_h, thumb_top };
    sb.geo.set(Some(geo));
    Some(geo)
}

impl PageView {
    pub fn new(perf: Rc<RefCell<Perf>>, cx: &mut Context<Self>) -> Self {
        let list_state = ListState::new(0, ListAlignment::Top, px(800.));
        let sb = Rc::new(Sb::default());
        let heights = Rc::new(RefCell::new(HeightModel::new(cx.global::<Theme>().metrics())));
        // A new look (title font, appearance): row heights must be re-guessed and re-measured.
        cx.observe_global::<Tokens>(|this, cx| {
            this.rows_dirty = true;
            this.list_state.remeasure();
            cx.notify();
        })
        .detach();
        let sb_scroll = sb.clone();
        list_state.set_scroll_handler(move |_, _, _| {
            sb_scroll.cause.set(sb_scroll.cause.get() | CAUSE_WHEEL);
            perf.borrow_mut().note_scroll()
        });
        Self {
            title: SharedString::default(),
            emoji: None,
            state: PageState::Empty("Select a page".into()),
            doc: Doc::new(Vec::new(), None),
            page_id: None,
            zen: false,
            visible: Vec::new(),
            shown: Vec::new(),
            slots: Vec::new(),
            shells: Default::default(),
            list_state,
            timings: None,
            pending_first_frame: None,
            editing: None,
            peers: Default::default(),
            remarks: Default::default(),
            commentable: false,
            editor: None,
            focus_handle: cx.focus_handle(),
            heights,
            sb,
            rows_dirty: true,
            clock: Instant::now(),
            writer: None,
            editing_title: false,
            focus_row: None,
            focus_row_stale: false,
            scroll_to_block: None,
            landed: None,
            landed_epoch: 0,
            pending_title_edit: false,
            scroll_drag: None,
            warmed: false,
            words: 0,
            outline: Vec::new(),
            stats_ready: false,
            stats_dirty: false,
            last_change: Instant::now(),
            last_edit: None,
            crumbs: Vec::new(),
            restore_scroll: None,
            ext: crate::page_ext::PageExt::new(),
            sel: Default::default(),
            quill: Default::default(),
            hdr: crate::page_header::HeaderUi::new(),
            live: Default::default(),
            doc_epoch: 0,
        }
    }

    // -- model access --------------------------------------------------------

    pub fn block_count(&self) -> usize {
        self.doc.blocks.len()
    }

    pub fn visible_count(&self) -> usize {
        self.visible.len()
    }

    pub fn set_writer(&mut self, writer: Option<WriterHandle>) {
        self.writer = writer;
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus_handle, cx);
    }

    pub fn page_id(&self) -> Option<&str> {
        self.page_id.as_deref()
    }

    /// The page's current blocks (tests compare them with the store).
    #[cfg(test)]
    pub fn blocks_snapshot(&self) -> Vec<Block> {
        self.doc.blocks_snapshot()
    }

    /// Hand the store changes of the last edit to the writer. Runs after
    /// every change of the page content: typing, structure changes, todo
    /// toggles, undo/redo.
    pub(crate) fn send_changes(&mut self) {
        let ops = self.doc.take_ops();
        if let (Some(w), Some(page)) = (&self.writer, &self.page_id) {
            w.send_ops(page, ops);
        }
    }

    pub(crate) fn content_changed(&mut self, cx: &mut Context<Self>) {
        self.stats_dirty = true;
        self.ext.k.boards_dirty = true;
        self.ext.db.dirty = true;
        self.last_change = Instant::now();
        self.last_edit = Some(self.last_change);
        self.touch_edited();
        self.send_changes();
        // Embeds of this page elsewhere (a page card on a canvas…) read it again.
        if let Some(id) = self.page_id.clone() {
            crate::page_embed::page_changed(&id, None, cx);
        }
        self.quill_check(cx);
        cx.emit(PageEvent::Changed);
        cx.notify();
    }

    pub(crate) fn now_ms(&self) -> u64 {
        self.clock.elapsed().as_millis() as u64
    }

    /// The page was renamed from elsewhere (a meeting's title): show it, unless the title is being typed.
    pub fn retitle(&mut self, page_id: &str, title: &str, cx: &mut Context<Self>) {
        if self.page_id.as_deref() == Some(page_id) && !self.editing_title {
            self.title = title.to_string().into();
            self.list_state.remeasure_items(0..1);
            cx.notify();
        }
    }

    /// The app changed a card block of this page behind the editor (a meeting's title, bookmarks…): take its
    /// fields, without reloading the page or touching what is being typed.
    pub fn refresh_block(&mut self, page_id: &str, block: &folio_core::Block, cx: &mut Context<Self>) {
        if self.page_id.as_deref() != Some(page_id) {
            return;
        }
        if let Some(ix) = self.doc.blocks.iter().position(|b| b.id == block.id) {
            if self.doc.blocks[ix].extra != block.extra {
                self.doc.blocks[ix].extra = block.extra.clone();
                self.remeasure_block(ix);
                cx.notify();
            }
        }
    }

    // -- loading ---------------------------------------------------------------

    pub fn set_loading(
        &mut self,
        title: SharedString,
        emoji: Option<SharedString>,
        page_id: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.flush_canvases(cx);
        self.drop_media();
        self.quill_reset(cx);
        self.title = title;
        self.emoji = emoji;
        self.page_id = page_id;
        self.state = PageState::Loading;
        // Nothing of the previous page may stay editable (undo, typing, ...).
        self.doc_epoch += 1;
        self.doc = Doc::new(Vec::new(), None);
        self.visible.clear();
        self.shown.clear();
        self.slots.clear();
        self.shells.clear();
        self.heights.borrow_mut().clear();
        self.rows_dirty = true;
        self.list_state.reset(0);
        self.editing = None;
        self.editing_title = false;
        self.focus_row = None;
        self.words = 0;
        self.outline.clear();
        self.stats_ready = false;
        self.stats_dirty = false;
        self.crumbs.clear();
        // Embeds belong to the page they sit in (their loops are counted from it).
        self.ext.k.embeds.views.clear();
        self.reset_ext(cx);
        self.reset_header(cx);
        cx.emit(PageEvent::Changed);
        cx.notify();
    }

    /// Forget transient block UI (menus, drags, the cell being edited) of the previous page.
    pub(crate) fn reset_ext(&mut self, cx: &mut Context<Self>) {
        self.sel_forget();
        self.ext.editing_cell = None;
        self.ext.drag = None;
        self.ext.resize = None;
        self.ext.menu = None;
        self.ext.table_scroll.borrow_mut().clear();
        self.close_slash(cx);
    }

    pub fn set_error(&mut self, message: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.state = PageState::Error(message.into());
        self.doc_epoch += 1;
        self.doc = Doc::new(Vec::new(), None);
        self.visible.clear();
        self.shown.clear();
        self.slots.clear();
        self.shells.clear();
        self.heights.borrow_mut().clear();
        self.rows_dirty = true;
        self.editing = None;
        self.editing_title = false;
        self.focus_row = None;
        self.list_state.reset(0);
        self.reset_ext(cx);
        cx.notify();
    }

    pub fn set_empty(&mut self, message: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.state = PageState::Empty(message.into());
        cx.notify();
    }

    pub(crate) fn first_frame_painted(&mut self, t0: Instant, cx: &mut Context<Self>) {
        let elapsed = t0.elapsed();
        let (rows, row_time) = ROW_STATS.with(|s| s.replace((0, Duration::ZERO)));
        crate::trace!(
            "first frame: {rows} rows built in {:.1} ms (element construction only), total {:.1} ms",
            row_time.as_secs_f64() * 1e3,
            elapsed.as_secs_f64() * 1e3
        );
        if let Some(t) = self.timings.as_mut() {
            t.first_frame = Some(elapsed);
            let (load, first) = (t.load.as_secs_f64() * 1000., elapsed.as_secs_f64() * 1000.);
            crate::diag::debug("page: shown", &[("blocks", self.doc.blocks.len().into()), ("load_ms", load.into()), ("first_frame_ms", first.into())]);
            if crate::perf::bench_open() {
                eprintln!("[folio] bench-open: blocks={} load_ms={load:.1} first_frame_ms={first:.1}", self.doc.blocks.len());
                cx.emit(PageEvent::BenchFrame);
            }
        }
        cx.emit(PageEvent::Changed);
    }

    pub fn set_blocks(&mut self, blocks: Vec<DocBlock>, load: Duration, cx: &mut Context<Self>) {
        let t0 = Instant::now();
        self.doc_epoch += 1;
        self.doc = Doc::new(blocks, self.page_id.as_deref());
        self.doc.locked = self.hdr.locked;
        self.reset_ext(cx);
        self.editing = None;
        self.editing_title = false;
        self.focus_row = None;
        let t1 = t0.elapsed();
        self.recompute_visible();
        let t2 = t0.elapsed();
        self.list_state.reset_with_uniform_height(
            self.visible.len() + HEADER_ROWS + FOOTER_ROWS,
            px(ROW_HEIGHT_HINT),
        );
        crate::trace!(
            "set_blocks: Doc::new {:.2} ms, recompute_visible {:.2} ms, list reset {:.2} ms",
            t1.as_secs_f64() * 1e3,
            (t2 - t1).as_secs_f64() * 1e3,
            (t0.elapsed() - t2).as_secs_f64() * 1e3
        );
        self.heights.borrow_mut().clear();
        self.rows_dirty = true;
        self.state = PageState::Ready;
        self.ext.full_page_pending = true;
        self.timings = Some(Timings {
            load,
            first_frame: None,
        });
        self.pending_first_frame = Some(Instant::now());
        self.stats_dirty = true;
        self.stats_ready = false;
        self.last_change = Instant::now();
        if let Some(id) = self.scroll_to_block.take() {
            self.restore_scroll = None;
            if self.doc.blocks.iter().any(|b| b.id == id) {
                self.scroll_to_block_id(&id);
                self.mark_landed(&id, cx);
            } else {
                // A link to a block that was deleted or moved to another page: the page opens at its top.
                cx.emit(PageEvent::Notice { message: tr!("editor-blocks-gone"), error: false, open: None });
            }
        } else if let Some((item_ix, off)) = self.restore_scroll.take() {
            let n = self.visible.len() + HEADER_ROWS + FOOTER_ROWS;
            self.list_state.scroll_to(ListOffset { item_ix: item_ix.min(n.saturating_sub(1)), offset_in_item: px(off) });
        }
        cx.emit(PageEvent::Changed);
        cx.notify();
    }

    // -- chrome support: toolbar, outline, status, tabs ------------------------------------

    /// Ancestors of the page for the breadcrumb (root first).
    pub fn set_crumbs(&mut self, crumbs: Vec<(String, SharedString)>, cx: &mut Context<Self>) {
        if self.crumbs != crumbs {
            self.crumbs = crumbs;
            cx.notify();
        }
    }

    /// Where the page is scrolled to (row and offset inside it), for the tab to remember.
    pub fn scroll_state(&self) -> Option<(usize, f32)> {
        if !matches!(self.state, PageState::Ready) {
            return None;
        }
        let top = self.list_state.logical_scroll_top();
        Some((top.item_ix, f32::from(top.offset_in_item)))
    }

    /// Scroll to this position once the next blocks are in.
    pub fn set_scroll_restore(&mut self, pos: Option<(usize, f32)>) {
        self.restore_scroll = pos;
    }

    pub fn can_undo(&self) -> bool {
        self.can_edit_blocks() && self.doc.history.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.can_edit_blocks() && self.doc.history.can_redo()
    }

    pub fn run_undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.undo(&Undo, window, cx);
    }

    pub fn run_redo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.redo(&Redo, window, cx);
    }

    /// The block being edited (a block, not the title): its uid and kind.
    pub fn editing_block(&self) -> Option<(u64, Kind)> {
        if self.editing_title {
            return None;
        }
        let ix = self.editing_ix()?;
        Some((self.doc.blocks[ix].uid, self.doc.blocks[ix].kind.clone()))
    }

    /// Apply inline formatting to the edited block's selection.
    pub fn format(&mut self, what: Format, window: &mut Window, cx: &mut Context<Self>) {
        if self.hdr.locked {
            self.locked_notice(cx);
            return;
        }
        if !self.editing_block().is_some_and(|(_, k)| k.is_text()) {
            return;
        }
        let Some(editor) = self.editor.as_ref().map(|(e, _)| e.clone()) else { return };
        editor.update(cx, |e, cx| match what {
            Format::Bold => e.toggle("**", window, cx),
            Format::Italic => e.toggle("*", window, cx),
            Format::Code => e.toggle("`", window, cx),
            Format::Highlight(op) => e.highlight(op.unwrap_or(crate::markup::HighlightOp::Toggle(crate::editor::last_highlight())), window, cx),
            Format::Ink(op) => e.ink(op, window, cx),
            Format::Link => e.insert_link(window, cx),
            Format::Math => e.toggle_math(window, cx),
        });
    }

    /// Change the type of block `uid` (the toolbar's select and list buttons).
    pub fn set_block_kind(&mut self, uid: u64, choice: BlockChoice, window: &mut Window, cx: &mut Context<Self>) {
        if self.hdr.locked {
            self.locked_notice(cx);
            return;
        }
        let Some(ix) = self.doc.index_of(uid) else { return };
        let kind = choice.kind();
        let b = &self.doc.blocks[ix];
        if !b.kind.is_convertible() || b.kind.same_choice(&kind) {
            return;
        }
        let text = crate::model::convert_source(&b.kind, &kind, &b.source);
        let table = matches!(b.kind, Kind::Table) || matches!(kind, Kind::Table);
        let sel = match self.editor_state(cx) {
            Some((_, sel)) if self.editing == Some(uid) && !table => sel,
            _ => b.source.len()..b.source.len(),
        };
        let before = Caret { uid, sel: if matches!(b.kind, Kind::Table) { 0..0 } else { sel.clone() } };
        let after = Caret { uid, sel: if matches!(kind, Kind::Table) { 0..0 } else if table { text.len()..text.len() } else { sel } };
        self.structural(window, cx, |doc, now| doc.convert(ix, kind, false, Some(text), before, after, now));
    }

    pub fn words(&self) -> Option<usize> {
        self.stats_ready.then_some(self.words)
    }

    pub fn outline(&self) -> &[OutlineEntry] {
        &self.outline
    }

    /// Recompute the word count and outline once the content has been still for a moment.
    /// Returns whether anything shown by the chrome changed.
    pub fn refresh_stats(&mut self) -> bool {
        if !self.stats_dirty
            || !matches!(self.state, PageState::Ready)
            || self.last_change.elapsed() < Duration::from_millis(250)
        {
            return false;
        }
        self.stats_dirty = false;
        let words = word_count(&self.doc.blocks);
        let outline = outline_of(&self.doc.blocks);
        let changed = !self.stats_ready || words != self.words || outline != self.outline;
        self.words = words;
        self.outline = outline;
        self.stats_ready = true;
        changed
    }

    /// Index in `outline()` of the heading the top of the page is under.
    pub fn current_heading(&self) -> Option<usize> {
        if !matches!(self.state, PageState::Ready) {
            return None;
        }
        let top = self.list_state.logical_scroll_top().item_ix;
        let mut current = None;
        for (i, h) in self.outline.iter().enumerate() {
            match self.row_for_block(h.block_ix) {
                Some(row) if row <= top + 1 => current = Some(i),
                Some(_) => break,
                None => {}
            }
        }
        current
    }

    /// Ask for `block_id` to be scrolled to once the page is loaded.
    pub fn set_scroll_target(&mut self, block_id: Option<String>) {
        self.scroll_to_block = block_id;
    }

    /// Make block `id` glow for [`LANDED_FOR`] (where a citation or a search result led).
    pub(crate) fn mark_landed(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(uid) = self.doc.blocks.iter().find(|b| b.id == id).map(|b| b.uid) else { return };
        self.landed_epoch += 1;
        let epoch = self.landed_epoch;
        self.landed = Some((uid, epoch));
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LANDED_FOR).await;
            let _ = this.update(cx, |p, cx| {
                if p.landed.is_some_and(|(_, e)| e == epoch) {
                    p.landed = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Put the row of block `id` at the top of the viewport (a block that
    /// a toggle hides is expanded first).
    pub fn scroll_to_block_id(&mut self, id: &str) {
        let Some(ix) = self.doc.blocks.iter().position(|b| b.id == id) else { return };
        self.expand_to(ix);
        if let Some(row) = self.row_for_block(ix) {
            self.sb.cause.set(self.sb.cause.get() | CAUSE_OURS);
            self.list_state.scroll_to(ListOffset { item_ix: row.saturating_sub(1), offset_in_item: px(0.) });
        }
    }

    // -- visibility / list sync -------------------------------------------------

    pub(crate) fn recompute_visible(&mut self) {
        self.visible.clear();
        self.shown.clear();
        self.slots = crate::columns::slots(&self.doc.blocks);
        self.shells.clear();
        let mut hide_deeper_than: Option<u32> = None;
        // On a page with a board the tasks live inside it: they are its cards, edited there,
        // and are not drawn a second time as blocks. Without a board they show as blocks again.
        let has_board = self.doc.blocks.iter().any(crate::kanban_view::is_board);
        for (i, b) in self.doc.blocks.iter().enumerate() {
            if let Some(d) = hide_deeper_than {
                if b.depth > d {
                    continue;
                }
                hide_deeper_than = None;
            }
            if has_board && matches!(&b.kind, Kind::Other(n) if &**n == "task") {
                continue;
            }
            self.shown.push(i);
            if self.slots[i].is_none() {
                self.visible.push(i);
            }
            if matches!(b.kind, Kind::Toggle) && b.collapsed {
                hide_deeper_than = Some(b.depth);
            }
        }
        self.shells = crate::callout::shells(&self.doc.blocks, &self.shown, &self.slots);
    }

    pub(crate) fn visible_uids(&self) -> Vec<u64> {
        self.visible.iter().map(|&i| self.doc.blocks[i].uid).collect()
    }

    /// Recompute the visible rows after the document changed and mirror the
    /// difference to the list with one `splice`, so scrolling is undisturbed.
    pub(crate) fn sync_rows(&mut self, old: &[u64]) {
        self.recompute_visible();
        self.rows_dirty = true;
        let new = self.visible_uids();
        let prefix = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
        let max_suffix = old.len().min(new.len()) - prefix;
        let suffix = old
            .iter()
            .rev()
            .zip(new.iter().rev())
            .take(max_suffix)
            .take_while(|(a, b)| a == b)
            .count();
        let removed = old.len() - prefix - suffix;
        let added = new.len() - prefix - suffix;
        if removed > 0 || added > 0 {
            let start = HEADER_ROWS + prefix;
            self.list_state.splice(start..start + removed, added);
            self.focus_row_stale = true;
            self.sb.cause.set(self.sb.cause.get() | CAUSE_STRUCT);
        }
        // What the columns hold is not in the list: their rows are measured again.
        for &i in &self.visible {
            if crate::columns::holds(&self.doc.blocks[i]) {
                self.remeasure_block(i);
            }
        }
    }

    /// Row descriptions for the height model: header, visible blocks, footer.
    pub(crate) fn rebuild_rows(&mut self, m: crate::heights::Metrics) {
        let body = m.body_size;
        let lh = m.body_line_height;
        let gap2 = m.block_gap * 2.;
        let text = |lead: f32, chrome: f32, font: f32, line: f32| Shape::Text { lead, chrome: chrome + gap2, font, line };
        {
            let mut h = self.heights.borrow_mut();
            if h.metrics() != &m {
                h.set_metrics(m.clone());
            }
        }
        let mut rows = Vec::with_capacity(self.visible.len() + 2);
        rows.push(RowInfo {
            uid: HEADER_UID,
            shape: Shape::Header { emoji: self.emoji.is_some(), extra: self.header_extra_height(&m) },
            depth: 0,
            chars: self.title.len().max(8) as u32,
            newlines: 0,
        });
        for &i in &self.visible {
            let b = &self.doc.blocks[i];
            let h = |ix: usize, top: f32| {
                let size = m.heading_sizes[ix];
                text(0., top, size, size * m.heading_line_height)
            };
            let shape = match &b.kind {
                Kind::Paragraph => text(0., 0., body, lh),
                Kind::H1 => h(0, m.heading_top[0]),
                Kind::H2 => h(1, m.heading_top[1]),
                Kind::H3 => h(2, m.heading_top[2]),
                Kind::Bullet | Kind::Numbered(_) => text(28., 0., body, lh),
                Kind::Todo => text(m.todo_lead, 0., body, lh),
                Kind::Quote => text(18., 0., body, lh),
                Kind::Callout { .. } => text(66., 8. + 24. + 2., body, lh),
                Kind::Toggle => text(24., 0., body, lh),
                Kind::Divider => Shape::Fixed(24. + 1. + gap2),
                Kind::Code { .. } => {
                    // Frame (margin, border), header strip, padding: see `blocks::code_body`.
                    let chrome = gap2 + 8. + 2. + crate::code::HEADER_H + 4. + 12.;
                    if b.code_wrap() {
                        Shape::Text { lead: 28., chrome, font: m.code_size, line: m.code_size * 1.5 }
                    } else {
                        Shape::Code { chrome, line: m.code_size * 1.5 }
                    }
                }
                Kind::Table => {
                    let c = crate::table::CellMetrics::for_body(m.body_size, lh);
                    Shape::Table { chrome: gap2 + 4. + TABLE_STRIP + 1., row_h: c.line_h + c.pad_y * 2. + 1. }
                }
                Kind::Image => {
                    let r = crate::image::resolve(&b.source, &b.extra);
                    let natural = crate::page_ext::image_key(&r.source).and_then(|k| match self.ext.images.borrow().get(&k) {
                        Some(ImgState::Ready { size, .. }) => *size,
                        _ => None,
                    });
                    let off = match &r.source {
                        crate::image::Source::Remote(u) => {
                            !self.remote_ok(u) && !matches!(self.ext.images.borrow().get(u), Some(ImgState::Ready { .. }))
                        }
                        _ => false,
                    };
                    let broken = matches!(r.source, crate::image::Source::Empty) || off;
                    if broken {
                        Shape::Fixed(gap2 + 8. + 56.)
                    } else {
                        let cap = if crate::image::caption(&r, &b.extra).is_empty() { 0. } else { lh + 4. };
                        Shape::Image { chrome: gap2 + 8. + cap, natural, factor: self.image_factor(b) }
                    }
                }
                Kind::Other(n) => {
                    // An embed whose site may be asked (setting on, or this card allowed) starts loading.
                    if matches!(&**n, "embed" | "spotify") {
                        let u = crate::embed_preview::block_url(b);
                        if crate::attach::is_http_url(&u) && self.remote_ok(&u) {
                            crate::embed_preview::request(&u);
                        }
                    }
                    crate::block_cards::shape(b, &m, gap2)
                }
            };
            // What is in the box of a callout is narrower, and the last of it has the end of the box under it.
            let shells = self.shells.get(&i).map(Vec::as_slice).unwrap_or_default();
            let inside = shells.iter().filter(|s| !s.first).count() as f32;
            let ends = shells.iter().filter(|s| s.last).count() as f32 * (crate::callout::PAD_Y + crate::callout::MARGIN + 1.);
            let shape = match shape {
                Shape::Text { lead, chrome, font, line } => Shape::Text { lead: lead + inside * (crate::callout::PAD_X * 2. + 14.), chrome: chrome + ends, font, line },
                Shape::Code { chrome, line } => Shape::Code { chrome: chrome + ends, line },
                Shape::Fixed(h) => Shape::Fixed(h + ends),
                other => other,
            };
            // A block with an appearance: bigger text and a background take more room.
            let shape = crate::appearance::adjust_shape(shape, &crate::appearance::around(b));
            rows.push(RowInfo {
                uid: b.uid,
                shape,
                depth: b.depth,
                chars: if matches!(b.kind, Kind::Table) {
                    crate::table::quick_row_count(&b.source) as u32
                } else {
                    b.source.len() as u32
                },
                newlines: if matches!(b.kind, Kind::Table) { 0 } else { b.source.bytes().filter(|&c| c == b'\n').count() as u32 },
            });
        }
        rows.push(RowInfo { uid: FOOTER_UID, shape: Shape::Footer, depth: 0, chars: 0, newlines: 0 });
        self.heights.borrow_mut().set_rows(rows);
        self.rows_dirty = false;
    }

    /// Tell the height model a block's text changed (typing).
    pub(crate) fn note_text_changed(&self, block_ix: usize) {
        if let Some(row) = self.row_for_block(block_ix).filter(|_| self.slot(block_ix).is_none()) {
            let b = &self.doc.blocks[block_ix];
            let nl = b.source.bytes().filter(|&c| c == b'\n').count() as u32;
            self.heights.borrow_mut().update_text(row, b.source.len() as u32, nl);
        }
    }

    pub(crate) fn slot(&self, ix: usize) -> Option<folio_core::columns::Slot> {
        self.slots.get(ix).copied().flatten()
    }

    /// The blocks drawn where the columns `list` point at the block `id`.
    pub(crate) fn in_column(&self, list: u64, id: &str) -> Vec<usize> {
        let Some(l) = self.doc.index_of(list) else { return Vec::new() };
        let end = self.doc.subtree_end(l);
        let lo = self.shown.partition_point(|&i| i <= l);
        self.shown[lo..].iter().copied().take_while(|&i| i < end).filter(|&i| self.slot(i).is_some_and(|s| s.list == l && self.doc.blocks[s.lead].id == id)).collect()
    }

    /// The row a block is in: its own, or the one of the columns it is inside of.
    pub(crate) fn row_for_block(&self, mut block_ix: usize) -> Option<usize> {
        if self.shown.binary_search(&block_ix).is_err() {
            return None;
        }
        while let Some(s) = self.slot(block_ix) {
            block_ix = s.list;
        }
        self.visible
            .binary_search(&block_ix)
            .ok()
            .map(|r| r + HEADER_ROWS)
    }

    pub(crate) fn remeasure_block(&self, block_ix: usize) {
        if let Some(row) = self.row_for_block(block_ix) {
            self.list_state.remeasure_items(row..row + 1);
        }
    }

    pub(crate) fn remeasure_uid(&self, uid: u64) {
        if let Some(ix) = self.doc.index_of(uid) {
            self.remeasure_block(ix);
        }
    }

    /// The collapsed toggle hiding block `ix`, if any.
    pub(crate) fn hidden_by(&self, ix: usize) -> Option<usize> {
        let blocks = &self.doc.blocks;
        let mut min_depth = blocks.get(ix)?.depth;
        for j in (0..ix).rev() {
            if min_depth == 0 {
                return None;
            }
            let b = &blocks[j];
            if matches!(b.kind, Kind::Toggle) && b.collapsed && min_depth > b.depth {
                return Some(j);
            }
            min_depth = min_depth.min(b.depth);
        }
        None
    }

    /// Make sure block `ix` is shown (expands toggles hiding it).
    pub(crate) fn expand_to(&mut self, ix: usize) {
        let old = self.visible_uids();
        let mut changed = false;
        while let Some(j) = self.hidden_by(ix) {
            self.doc.blocks[j].collapsed = false;
            changed = true;
        }
        if changed {
            self.sync_rows(&old);
        }
    }

    pub fn toggle_todo(&mut self, uid: u64, cx: &mut Context<Self>) {
        if self.hdr.locked {
            self.locked_notice(cx);
            return;
        }
        let Some(ix) = self.doc.index_of(uid) else {
            return;
        };
        let now = self.now_ms();
        if self.doc.toggle_todo(ix, now).is_some() {
            self.content_changed(cx);
        }
    }

    pub fn toggle_collapsed(&mut self, block_ix: usize, cx: &mut Context<Self>) {
        if block_ix >= self.doc.blocks.len() {
            return;
        }
        let old = self.visible_uids();
        let b = &mut self.doc.blocks[block_ix];
        b.collapsed = !b.collapsed;
        self.sync_rows(&old);
        self.remeasure_block(block_ix);
        cx.notify();
    }

    // -- editing ----------------------------------------------------------------

    /// Where the cursor of this person is: the block, and the bytes where the selection starts and the cursor is.
    pub(crate) fn caret(&self, cx: &App) -> Option<(String, usize, usize)> {
        let b = self.doc.blocks.iter().find(|b| Some(b.uid) == self.editing)?;
        let (a, h) = self.editor.as_ref()?.0.read(cx).anchor_head();
        Some((b.id.to_string(), a, h))
    }

    pub(crate) fn set_peers(&mut self, peers: std::collections::HashMap<String, Vec<crate::peers::Peer>>, cx: &mut Context<Self>) {
        if self.peers != peers {
            self.peers = peers;
            cx.notify();
        }
    }

    pub(crate) fn set_remarks(&mut self, remarks: std::collections::HashMap<String, Vec<crate::remarks::Remark>>, cx: &mut Context<Self>) {
        if self.remarks != remarks {
            self.remarks = remarks;
            cx.notify();
        }
    }

    pub(crate) fn set_commentable(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.commentable != on {
            self.commentable = on;
            cx.notify();
        }
    }

    /// The comment on the words where the cursor is.
    pub(crate) fn remark_here(&self, cx: &App) -> Option<String> {
        let (block, _, head) = self.caret(cx)?;
        let (text, _) = self.editor_state(cx)?;
        crate::remarks::at(&text, self.remarks.get(&block)?, head).map(|r| r.thread.clone())
    }

    /// Some of that block is on screen.
    pub(crate) fn shows_block(&self, id: &str) -> bool {
        let row = self.doc.blocks.iter().position(|b| b.id == id).and_then(|ix| self.row_for_block(ix));
        let view = self.list_state.viewport_bounds();
        row.and_then(|r| self.list_state.bounds_for_item(r)).is_some_and(|b| b.bottom() > view.top() && b.top() < view.bottom())
    }

    pub(crate) fn ensure_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<TextEditor> {
        if let Some((editor, _)) = &self.editor {
            return editor.clone();
        }
        let editor = cx.new(|cx| TextEditor::new(window, cx));
        let sub = cx.subscribe_in(&editor, window, |this, _, ev: &EditorEvent, window, cx| {
            this.on_editor_event(ev, window, cx);
        });
        let locked = self.hdr.locked;
        editor.update(cx, |e, _| e.set_read_only(locked));
        self.editor = Some((editor.clone(), sub));
        editor
    }

    pub(crate) fn editing_ix(&self) -> Option<usize> {
        self.editing.and_then(|uid| self.doc.index_of(uid))
    }

    pub(crate) fn editor_state(&self, cx: &App) -> Option<(String, Range<usize>)> {
        let (editor, _) = self.editor.as_ref()?;
        let e = editor.read(cx);
        Some((e.text().to_string(), e.selection()))
    }

    /// A click on read-only text: `display_ix` is the character index in the
    /// displayed (marker-free) text.
    pub fn start_editing_from_click(
        &mut self,
        uid: u64,
        display_ix: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ix) = self.doc.index_of(uid) else {
            return;
        };
        // Shift+click on another block selects the blocks in between (see `selection.rs`).
        if window.modifiers().shift && self.editing != Some(uid) && self.shift_click(uid, window, cx) {
            return;
        }
        let b = &self.doc.blocks[ix];
        let off = match display_ix {
            // Code is shown exactly as stored: the character index is the offset.
            Some(d) if matches!(b.kind, Kind::Code { .. }) => text::snap_nearest(&b.source, d.min(b.source.len())),
            Some(d) => {
                let parsed = markup::parse(&b.source);
                text::snap_nearest(&b.source, markup::display_to_source(&parsed, &b.source, d))
            }
            None => b.source.len(),
        };
        self.start_editing(uid, off..off, true, false, window, cx);
    }

    /// Edit block `uid` with `sel` selected. `drag`: a mouse press is in
    /// progress (keep extending the selection). `reveal`: scroll it into view.
    pub fn start_editing(
        &mut self,
        uid: u64,
        sel: Range<usize>,
        drag: bool,
        reveal: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Typing again ends a block selection.
        self.sel_forget();
        let Some(mut ix) = self.doc.index_of(uid) else {
            self.end_editing(Some(window), cx);
            return;
        };
        if matches!(self.doc.blocks[ix].kind, Kind::Table) {
            // A table is edited cell by cell: keep the current cell if it is this table.
            let (r, c) = self.ext.editing_cell.filter(|_| self.editing == Some(uid)).unwrap_or((0, 0));
            self.start_cell_editing(uid, r, c, None, drag, window, cx);
            return;
        }
        if crate::task_view::is_task(&self.doc.blocks[ix].kind) {
            // A task is edited through its title (see `task_view.rs`).
            let _ = sel;
            self.start_task_editing(uid, None, window, cx);
            return;
        }
        if crate::composite_view::is_composite(&self.doc.blocks[ix].kind) && self.focus_composite(uid, window, cx) {
            return;
        }
        if !self.doc.blocks[ix].kind.is_editable() {
            self.end_editing(Some(window), cx);
            return;
        }
        self.ext.editing_cell = None;
        self.editing_title = false;
        self.expand_to(ix);
        if self.editing != Some(uid) {
            if let Some(prev) = self.editing {
                self.finish_block(prev);
            }
            // Moving between blocks ends the current typing run.
            self.doc.history.seal();
            ix = self.doc.index_of(uid).unwrap_or(ix);
        }
        let editor = self.ensure_editor(window, cx);
        let source = self.doc.blocks[ix].source.clone();
        let code = self.code_mode_of(ix);
        // «Enter crea un bloque nuevo» off: only where text has lines (a list goes on with its next item).
        let breaks = matches!(self.doc.blocks[ix].kind, Kind::Paragraph | Kind::Quote | Kind::Callout { .. })
            && !cx.try_global::<crate::prefs::PrefsGlobal>().is_none_or(|g| g.0.enter_new_block);
        editor.update(cx, |e, cx| {
            e.set_code(code);
            e.set_smart_paste(true);
            e.set_enter_breaks(breaks);
            e.load(source, sel, window, cx);
            if drag {
                e.begin_drag();
            }
            e.focus(window, cx);
            if reveal {
                e.request_reveal();
            }
        });
        self.editing = Some(uid);
        self.quill_hint_for(ix, cx);
        crate::trace!(
            "start_editing block {ix} row {:?} reveal {reveal}; list top {:?}; row bounds {:?}",
            self.row_for_block(ix),
            self.list_state.logical_scroll_top(),
            self.row_for_block(ix).and_then(|r| self.list_state.bounds_for_item(r))
        );
        let handle = editor.focus_handle(cx);
        self.mark_focus_row(RowTarget::Block(uid), handle);
        self.remeasure_block(ix);
        // A row that is not on screen (nor measured) is brought near first; the
        // editor then scrolls its caret line into view once it is laid out
        // (`TextEditor::request_reveal`), which is exact where this is not.
        if reveal
            && let Some(row) = self.row_for_block(ix)
            && self.list_state.bounds_for_item(row).is_none()
        {
            self.sb.cause.set(self.sb.cause.get() | CAUSE_OURS);
            self.list_state.scroll_to_reveal_item(row);
        }
        if reveal {
            self.sb.cause.set(self.sb.cause.get() | CAUSE_REVEAL);
        }
        // The toolbar shows the type of the edited block.
        cx.emit(PageEvent::Changed);
        cx.notify();
    }

    pub(crate) fn row_of(&self, target: RowTarget) -> Option<usize> {
        match target {
            RowTarget::Title => Some(0),
            RowTarget::Block(uid) => self.doc.index_of(uid).and_then(|ix| self.row_for_block(ix)),
        }
    }

    /// Replace one list row (same content) so that it carries `handle`
    /// (`None`: no handle), keeping the scroll position even if the row is the
    /// one at the top of the viewport.
    pub(crate) fn set_row_handle(&mut self, row: usize, handle: Option<FocusHandle>) {
        let top = self.list_state.logical_scroll_top();
        self.list_state.splice_focusable(row..row + 1, [handle]);
        if top.item_ix == row {
            self.sb.cause.set(self.sb.cause.get() | CAUSE_OURS);
            self.list_state.scroll_to(top);
        }
    }

    /// Make `target`'s row the only one that holds the editor's focus handle.
    pub(crate) fn mark_focus_row(&mut self, target: RowTarget, handle: FocusHandle) {
        if self.focus_row == Some(target) && !self.focus_row_stale {
            return;
        }
        if let Some(prev) = self.focus_row.take()
            && prev != target
            && let Some(row) = self.row_of(prev)
        {
            self.set_row_handle(row, None);
        }
        if let Some(row) = self.row_of(target) {
            self.set_row_handle(row, Some(handle));
        }
        self.focus_row = Some(target);
        self.focus_row_stale = false;
    }

    pub(crate) fn clear_focus_row(&mut self) {
        if let Some(prev) = self.focus_row.take()
            && let Some(row) = self.row_of(prev)
        {
            self.set_row_handle(row, None);
        }
        self.focus_row_stale = false;
    }

    // -- the title ----------------------------------------------------------------

    /// Ask for the title to be edited as soon as the page is ready.
    pub fn request_title_edit(&mut self) {
        self.pending_title_edit = true;
    }

    pub fn start_editing_title(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.state, PageState::Ready) {
            return;
        }
        if self.hdr.locked {
            self.locked_notice(cx);
            return;
        }
        if let Some(prev) = self.editing.take() {
            self.finish_block(prev);
        }
        self.sel_forget();
        self.doc.history.seal();
        self.ext.editing_cell = None;
        self.close_slash(cx);
        if self.hdr.target == crate::page_header::HeaderText::Description {
            self.commit_description(cx);
        }
        self.editing_title = true;
        self.hdr.target = crate::page_header::HeaderText::Title;
        let editor = self.ensure_editor(window, cx);
        let text = self.title.to_string();
        let end = text.len();
        editor.update(cx, |e, cx| {
            e.set_code(None);
            e.set_smart_paste(false);
            e.load(text, end..end, window, cx);
            e.focus(window, cx);
        });
        let handle = editor.focus_handle(cx);
        self.mark_focus_row(RowTarget::Title, handle);
        self.list_state.remeasure_items(0..1);
        cx.notify();
    }

    pub(crate) fn end_title_editing(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        if !self.editing_title {
            return;
        }
        self.editing_title = false;
        self.clear_focus_row();
        self.list_state.remeasure_items(0..1);
        if let Some(window) = window {
            window.focus(&self.focus_handle, cx);
        }
        cx.notify();
    }

    pub(crate) fn on_title_event(&mut self, ev: &EditorEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.hdr.target == crate::page_header::HeaderText::Description {
            self.on_description_event(ev, window, cx);
            return;
        }
        match ev {
            EditorEvent::Edited { .. } => {
                let Some((text, _)) = self.editor_state(cx) else { return };
                let clean = text.replace(['\n', '\r'], " ");
                self.title = clean.clone().into();
                self.list_state.remeasure_items(0..1);
                self.heights.borrow_mut().update_text(0, clean.len().max(8) as u32, 0);
                self.sb.cause.set(self.sb.cause.get() | CAUSE_REVEAL);
                if let Some(id) = self.page_id.clone() {
                    if let Some(w) = &self.writer {
                        w.rename(&id, &clean);
                    }
                    cx.emit(PageEvent::TitleChanged { page_id: id, title: clean });
                }
                cx.emit(PageEvent::Changed);
                cx.notify();
            }
            EditorEvent::Enter | EditorEvent::Nav(Nav::Down(_) | Nav::Right) => {
                self.end_title_editing(Some(window), cx);
                let first = self
                    .visible
                    .iter()
                    .map(|&i| &self.doc.blocks[i])
                    .find(|b| b.kind.is_editable())
                    .map(|b| b.uid);
                match first {
                    Some(uid) => self.start_editing(uid, 0..0, false, true, window, cx),
                    None => self.create_first_block(window, cx),
                }
            }
            EditorEvent::Escape => self.end_title_editing(Some(window), cx),
            EditorEvent::Blurred => self.end_title_editing(None, cx),
            _ => {}
        }
    }

    /// Bring a block's read-only rendering up to date after editing it.
    pub(crate) fn finish_block(&mut self, uid: u64) {
        if let Some(ix) = self.doc.index_of(uid) {
            self.doc.blocks[ix].refresh();
            self.remeasure_block(ix);
        }
    }

    pub fn end_editing(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        self.ext.editing_cell = None;
        self.close_slash(cx);
        if let Some(uid) = self.editing.take() {
            self.finish_block(uid);
        }
        self.clear_focus_row();
        self.doc.history.seal();
        if let Some(window) = window {
            window.focus(&self.focus_handle, cx);
        }
        cx.emit(PageEvent::Changed);
        cx.notify();
    }

    pub(crate) fn on_editor_event(&mut self, ev: &EditorEvent, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(ev, EditorEvent::ReadOnly) {
            self.locked_notice(cx);
            return;
        }
        // Late news: the editor went out of sight with the page before and is in use again in this one (a new page
        // made while writing, whose title is edited at once). Ending that would leave the keys with nobody.
        if matches!(ev, EditorEvent::Blurred)
            && window.is_window_active()
            && self.editor.as_ref().is_some_and(|(e, _)| gpui::Focusable::focus_handle(e.read(cx), cx).is_focused(window))
        {
            return;
        }
        if matches!(ev, EditorEvent::Moved | EditorEvent::Edited { .. } | EditorEvent::Nav(_) | EditorEvent::Enter | EditorEvent::Escape | EditorEvent::Blurred) {
            // Once what it does is done.
            let me = cx.entity().downgrade();
            cx.defer(move |cx| {
                me.update(cx, |_, cx| cx.emit(PageEvent::Caret)).ok();
            });
        }
        if self.editing_title {
            self.on_title_event(ev, window, cx);
            return;
        }
        if self.ext.editing_cell.is_some() {
            self.on_cell_event(ev, window, cx);
            return;
        }
        match ev {
            EditorEvent::Edited {
                before,
                typed_space,
                command,
            } => {
                self.on_edited(before.clone(), *typed_space, *command, window, cx);
                self.refresh_slash(cx);
                #[cfg(debug_assertions)]
                self.debug_paste_hook(cx);
                // Debug builds: typing `<<pastemd>>` runs a real Ctrl+V (the test clipboard,
                // `FOLIO_TEST_CLIPBOARD=memory` + `FOLIO_TEST_PASTE_TEXT`), which cannot be typed by the UI tests.
                #[cfg(debug_assertions)]
                if self.editor_state(cx).is_some_and(|(t, _)| t.ends_with("<<pastemd>>")) {
                    window.dispatch_action(Box::new(crate::editor::Paste), cx);
                }
            }
            EditorEvent::MenuKey(key) => self.on_menu_key(*key, window, cx),
            EditorEvent::PasteImage { bytes } => {
                self.insert_image(crate::attach::Incoming::Bytes { bytes: bytes.clone(), name: None }, window, cx)
            }
            EditorEvent::PasteFiles { paths } => self.add_files(paths.clone(), None, window, cx),
            EditorEvent::DuplicateBlock => self.duplicate_current_block(window, cx),
            EditorEvent::PasteUrl { url } => self.offer_url(url.clone(), cx),
            EditorEvent::SelectAllBlocks => self.select_all_blocks(window, cx),
            EditorEvent::SelectBlocks { up } => self.select_from_edge(*up, window, cx),
            EditorEvent::DragOutOfText(pos) => self.drag_out_of_text(*pos, window, cx),
            EditorEvent::PasteBlocks => {
                self.paste_blocks(window, cx);
            }
            EditorEvent::PasteMarkdown { text } => {
                self.insert_blocks(folio_interop::markdown_to_blocks(text), window, cx);
            }
            EditorEvent::OpenLink { url } => self.open_edited_link(url, cx),
            // (only the cells of a table ask for it: `on_cell_event`)
            EditorEvent::PasteCells { .. } => {}
            EditorEvent::QuillSpace => {
                if let Some(uid) = self.editing {
                    self.quill_open_bar(uid, window, cx);
                }
            }
            EditorEvent::Enter | EditorEvent::Escape if self.quill_editor_key(ev, window, cx) => {}
            EditorEvent::Enter => self.on_enter(window, cx),
            EditorEvent::BackspaceAtStart => self.on_backspace_at_start(window, cx),
            EditorEvent::DeleteAtEnd => self.on_delete_at_end(window, cx),
            EditorEvent::Nav(nav) => self.navigate(*nav, window, cx),
            EditorEvent::Indent { outdent } => self.on_indent(*outdent, window, cx),
            EditorEvent::Moved => {
                self.doc.history.seal();
                self.refresh_slash(cx);
            }
            // The highlight colours leave the focus in the editor: Escape closes them first.
            EditorEvent::Escape if self.ext.menu.as_ref().is_some_and(|m| m.kind == crate::page_ext::MenuKind::Highlight) => self.close_block_menu(cx),
            EditorEvent::Escape => self.end_editing(Some(window), cx),
            EditorEvent::ReadOnly => {}
            EditorEvent::Blurred => {
                // (the Quill menu's field took the focus: the selection it is about stays loaded)
                if self.editing.is_some() && !self.quill_holds_editor() {
                    self.end_editing(None, cx);
                }
            }
        }
    }

    pub(crate) fn on_edited(
        &mut self,
        before: Range<usize>,
        typed_space: bool,
        command: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(ix), Some((text, sel))) = (self.editing_ix(), self.editor_state(cx)) else {
            return;
        };
        let now = self.now_ms();
        crate::trace!("edited block {ix}: len {} sel {:?}; list top {:?}", text.len(), sel, self.list_state.logical_scroll_top());
        if self.doc.edit_text(ix, &text, before, sel.clone(), !command, now) {
            // Typing in a block only re-measures that block's row.
            self.remeasure_block(ix);
            self.note_text_changed(ix);
            self.sb.cause.set(self.sb.cause.get() | CAUSE_REVEAL);
            self.content_changed(cx);
        }
        if typed_space && sel.is_empty() {
            self.try_shortcut(ix, &text, sel.end, window, cx);
        }
        self.formula_autoconvert(ix, typed_space, window, cx);
    }

    /// A space was just typed at `cursor`: `# `, `- `, `1. `, `[] `, `> `.
    pub(crate) fn try_shortcut(
        &mut self,
        ix: usize,
        text: &str,
        cursor: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let cursor = text::clamp_char(text, cursor);
        let Some(prefix) = text[..cursor].strip_suffix(' ') else {
            return;
        };
        if matches!(self.doc.blocks[ix].kind, Kind::Paragraph) {
            if prefix.len() + 1 == text.len()
                && let Some(lang) = shortcuts::fence(prefix)
            {
                self.structural(window, cx, |doc, now| doc.fence_to_code(ix, lang, now));
                return;
            }
            if let Some((line, sc)) = shortcuts::detect_line(prefix) {
                self.structural(window, cx, |doc, now| doc.apply_line_shortcut(ix, line, sc, cursor, now));
                return;
            }
        }
        let Some(shortcut) = shortcuts::detect(prefix) else {
            return;
        };
        if !shortcuts::applies(&self.doc.blocks[ix].kind, shortcut) {
            return;
        }
        self.structural(window, cx, |doc, now| {
            doc.apply_shortcut(ix, shortcut, cursor, now)
        });
    }

    /// Run a structural document edit, mirror it into the list and put the
    /// caret where the edit says.
    pub(crate) fn structural(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut Doc, u64) -> Option<Edited>,
    ) -> bool {
        if self.hdr.locked {
            self.locked_notice(cx);
            return false;
        }
        let old = self.visible_uids();
        let now = self.now_ms();
        let was_editing = self.editing;
        let Some(edited) = edit(&mut self.doc, now) else {
            return false;
        };
        self.sync_rows(&old);
        if let Some(uid) = was_editing {
            self.remeasure_uid(uid);
        }
        crate::trace!("structural edit; caret uid {} sel {:?}", edited.caret.uid, edited.caret.sel);
        self.focus_caret(edited.caret, window, cx);
        self.content_changed(cx);
        true
    }

    pub(crate) fn focus_caret(&mut self, caret: Caret, window: &mut Window, cx: &mut Context<Self>) {
        self.start_editing(caret.uid, caret.sel, false, true, window, cx);
    }

    pub(crate) fn on_enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(ix), Some((text, sel))) = (self.editing_ix(), self.editor_state(cx)) else {
            return;
        };
        // ```` ```rust ```` and Enter: a block of code.
        if sel.is_empty()
            && sel.end == text.len()
            && matches!(self.doc.blocks[ix].kind, Kind::Paragraph)
            && let Some(lang) = shortcuts::fence(&text)
        {
            self.structural(window, cx, |doc, now| doc.fence_to_code(ix, lang, now));
            return;
        }
        // The address of a picture alone in its paragraph: the picture.
        if sel.is_empty() && sel.end == text.len() && matches!(self.doc.blocks[ix].kind, Kind::Paragraph) && crate::attach::is_http_url(text.trim()) && crate::paste::looks_like_image(text.trim()) {
            let url = text.trim().to_string();
            self.structural(window, cx, move |doc, now| {
                doc.history.seal();
                doc.convert_to(ix, Kind::Image, url, now)?;
                Some(crate::kinds::trailing_paragraph(doc, ix, now))
            });
            return;
        }
        self.structural(window, cx, |doc, now| doc.enter(ix, sel, now));
    }

    /// The blocks drawn one after another where `ix` is: the page, or its place in a column.
    pub(crate) fn neighbours(&self, ix: usize) -> Vec<usize> {
        match self.slot(ix) {
            None => self.visible.clone(),
            here => self.shown.iter().copied().filter(|&i| self.slot(i) == here).collect(),
        }
    }

    fn beside(&self, ix: usize, down: bool) -> Option<usize> {
        let all = self.neighbours(ix);
        let p = all.binary_search(&ix).ok()?;
        if down { all.get(p + 1).copied() } else { p.checked_sub(1).map(|p| all[p]) }
    }

    pub(crate) fn on_backspace_at_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.editing_ix() else { return };
        let prev = self.beside(ix, false);
        // The first of its place in a column, empty: it goes, and the caret to what is above it there.
        if let (None, Some(s)) = (prev, self.slot(ix)) {
            let b = &self.doc.blocks[ix];
            if matches!(b.kind, Kind::Paragraph) && crate::text::is_blank(&b.source) {
                let (list, id) = (self.doc.blocks[s.list].uid, b.id.clone());
                self.leave_column(list, &id, window, cx);
                return;
            }
        }
        self.structural(window, cx, |doc, now| doc.backspace_at_start(ix, prev, now));
    }

    pub(crate) fn on_delete_at_end(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.editing_ix() else { return };
        let next = self.beside(ix, true);
        self.structural(window, cx, |doc, now| doc.delete_at_end(ix, next, now));
    }

    pub(crate) fn on_indent(&mut self, outdent: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(ix), Some((_, sel))) = (self.editing_ix(), self.editor_state(cx)) else {
            return;
        };
        let delta = if outdent { -1 } else { 1 };
        self.structural(window, cx, |doc, now| doc.indent(ix, delta, sel, now));
    }

    /// Move the caret to the previous/next editable block.
    pub(crate) fn navigate(&mut self, nav: Nav, window: &mut Window, cx: &mut Context<Self>) {
        let Some(from) = self.editing_ix() else { return };
        let all = self.neighbours(from);
        let Ok(pos) = all.binary_search(&from) else { return };
        let editable = |p: &usize| {
            let k = &self.doc.blocks[all[*p]].kind;
            k.is_editable() || matches!(k, Kind::Table) || crate::task_view::is_task(k)
        };
        let target = match nav {
            Nav::Up(_) | Nav::Left => (0..pos).rev().find(editable),
            Nav::Down(_) | Nav::Right => (pos + 1..all.len()).find(editable),
        };
        let Some(target) = target else {
            if let Some(s) = self.slot(from) {
                let (list, lead) = (self.doc.blocks[s.list].uid, self.doc.blocks[s.lead].id.clone());
                self.navigate_column(list, &lead, nav, window, cx);
            }
            return;
        };
        let block = &self.doc.blocks[all[target]];
        let (uid, len) = (block.uid, block.source.len());
        let sel = match nav {
            Nav::Left => len..len,
            _ => 0..0,
        };
        self.start_editing(uid, sel, false, true, window, cx);
        let placement = match nav {
            Nav::Up(x) => Some((x, true)),
            Nav::Down(x) => Some((x, false)),
            _ => None,
        };
        if let (Some((x, bottom)), Some((editor, _))) = (placement, self.editor.as_ref()) {
            editor.update(cx, |e, cx| e.place_cursor_at(x, bottom, cx));
        }
    }

    // -- undo / redo ----------------------------------------------------------------

    pub(crate) fn undo(&mut self, _: &Undo, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_edit_blocks() {
            return;
        }
        let old = self.visible_uids();
        if let Some(applied) = self.doc.undo() {
            self.after_history(old, applied, window, cx);
        }
    }

    pub(crate) fn redo(&mut self, _: &Redo, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_edit_blocks() {
            return;
        }
        let old = self.visible_uids();
        if let Some(applied) = self.doc.redo() {
            self.after_history(old, applied, window, cx);
        }
    }

    pub(crate) fn can_edit_blocks(&self) -> bool {
        matches!(self.state, PageState::Ready) && !self.editing_title && !self.hdr.locked
    }

    pub(crate) fn after_history(
        &mut self,
        old: Vec<u64>,
        applied: Applied<DocBlock>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sync_rows(&old);
        let end = (applied.at + applied.inserted_len).min(self.doc.blocks.len());
        for ix in applied.at..end {
            self.remeasure_block(ix);
        }
        self.focus_caret(applied.caret, window, cx);
        self.content_changed(cx);
    }

    // -- mouse -------------------------------------------------------------------------

    /// A press on the page that no block handled: the empty area.
    pub(crate) fn on_background_click(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing_title {
            self.end_title_editing(Some(window), cx);
        } else if self.editing.is_some() {
            self.end_editing(Some(window), cx);
        } else {
            window.focus(&self.focus_handle, cx);
        }
        if matches!(self.state, PageState::Ready) && self.doc.blocks.is_empty() {
            // Nothing to click on: the first click creates the first paragraph.
            self.create_first_block(window, cx);
        }
    }

    /// A page with no blocks gets its first (empty paragraph) block.
    pub(crate) fn create_first_block(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.hdr.locked {
            return;
        }
        if !self.doc.blocks.is_empty() {
            return;
        }
        self.structural(window, cx, |doc, now| {
            let b = doc.new_block(Kind::Paragraph, 0, String::new());
            let caret = Caret { uid: b.uid, sel: 0..0 };
            doc.splice(0, 0, vec![b], caret.clone(), caret.clone(), Class::Discrete, now);
            Some(Edited { caret })
        });
    }

    pub(crate) fn end_text_drag(&mut self, cx: &mut Context<Self>) {
        if let Some((editor, _)) = &self.editor {
            editor.update(cx, |e, _| e.end_drag());
        }
    }

    // -- scrollbar -------------------------------------------------------------------------
    //
    // The thumb is computed from `HeightModel` (estimates refined by measured
    // rows), not from the list's own totals, which count unmeasured rows as 0
    // after every width change. `sb.geo` is refreshed each frame by
    // `scrollbar_probe`, right after the list has been laid out.

    pub(crate) fn begin_scroll_drag(&mut self, y: Pixels, cx: &mut Context<Self>) {
        let Some(geo) = self.sb.geo.get() else { return };
        let rel = f32::from(y) - geo.vp_top;
        // On the thumb: keep the grab point; on the track: centre the thumb there.
        let grab = if rel >= geo.thumb_top && rel <= geo.thumb_top + geo.thumb_h {
            rel - geo.thumb_top
        } else {
            geo.thumb_h / 2.
        };
        self.scroll_drag = Some(px(grab));
        self.drag_scrollbar(y, cx);
    }

    pub(crate) fn drag_scrollbar(&mut self, y: Pixels, cx: &mut Context<Self>) {
        let Some(grab) = self.scroll_drag else { return };
        let Some(geo) = self.sb.geo.get() else { return };
        let track = geo.vp - geo.thumb_h;
        if track <= 0. {
            return;
        }
        let new_top = (f32::from(y) - geo.vp_top - f32::from(grab)).clamp(0., track);
        self.sb.drag_top.set(Some(new_top));
        let frac = new_top / track;
        let (total, row, off) = {
            let m = self.heights.borrow();
            let target = frac * (m.total() - geo.vp).max(0.);
            let (row, off) = m.row_at(target);
            (m.total(), row, off)
        };
        crate::trace!("scrollbar drag: frac {frac:.3} -> row {row} +{off:.0}px (model total {total:.0})");
        self.sb.cause.set(self.sb.cause.get() | CAUSE_DRAG);
        self.list_state.scroll_to(ListOffset { item_ix: row, offset_in_item: px(off) });
        cx.notify();
    }

    pub(crate) fn end_scroll_drag(&mut self, cx: &mut Context<Self>) {
        if self.scroll_drag.take().is_some() {
            self.sb.drag_top.set(None);
            cx.notify();
        }
    }

    pub(crate) fn render_scrollbar(&self, theme: &Theme, cx: &Context<Self>) -> AnyElement {
        let dragging = self.scroll_drag.is_some();
        let weak = cx.entity().downgrade();
        let sb = self.sb.clone();
        let heights = self.heights.clone();
        let list_state = self.list_state.clone();
        let (thumb_w, color) =
            (theme.scrollbar_thumb_width, if dragging { theme.scrollbar_thumb_active } else { theme.scrollbar_thumb });
        div()
            .absolute()
            .top_0()
            .right_0()
            .w(theme.scrollbar_width)
            .h_full()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.begin_scroll_drag(ev.position.y, cx);
                }),
            )
            // Prepaints after the list (a later sibling): its layout is final.
            .child(
                canvas(
                    {
                        let sb = sb.clone();
                        move |bounds, _, _| scrollbar_probe(&list_state, &heights, &sb, bounds)
                    },
                    move |bounds, geo, window, _| {
                        let Some(geo) = geo else { return };
                        let top = sb.drag_top.get().unwrap_or(geo.thumb_top);
                        let thumb = Bounds::new(
                            point(bounds.right() - thumb_w - px(2.), bounds.top() + px(top)),
                            size(thumb_w, px(geo.thumb_h)),
                        );
                        window.paint_quad(fill(thumb, color).corner_radii(thumb_w / 2.));
                    },
                )
                .absolute()
                .size_full(),
            )
            // While dragging, follow the mouse everywhere in the window.
            .when(dragging, |d| {
                d.child(
                    canvas(
                        |_, _, _| (),
                        move |_, _, window, _| {
                            let w = weak.clone();
                            window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
                                if phase != DispatchPhase::Bubble {
                                    return;
                                }
                                w.update(cx, |p, cx| {
                                    if ev.pressed_button != Some(MouseButton::Left) {
                                        p.end_scroll_drag(cx);
                                    } else {
                                        p.drag_scrollbar(ev.position.y, cx);
                                    }
                                })
                                .ok();
                            });
                            let w = weak.clone();
                            window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                                if phase == DispatchPhase::Bubble {
                                    w.update(cx, |p, cx| p.end_scroll_drag(cx)).ok();
                                }
                            });
                        },
                    )
                    .absolute()
                    .size_0(),
                )
            })
            .into_any_element()
    }

    // -- rendering -------------------------------------------------------------------------

    /// Share of the content width a picture takes (live while its handle is dragged).
    pub(crate) fn image_factor(&self, b: &crate::model::DocBlock) -> f32 {
        match &self.ext.resize {
            Some(r) if r.uid == b.uid => r.current,
            _ => crate::image::width_factor(&b.extra),
        }
    }

    fn image_sized(&self, b: &crate::model::DocBlock) -> bool {
        b.extra.contains_key("imageWidth") || self.ext.resize.as_ref().is_some_and(|r| r.uid == b.uid)
    }

    /// One block with everything around it (grip, selection, comments…). `base`: the depth that counts as none, for the
    /// blocks inside a column.
    pub(crate) fn render_block_at(&self, block_ix: usize, base: u32, weak: &WeakEntity<Self>, theme: &Theme, tk: &folio_ui::Tokens, cx: &App) -> AnyElement {
        let block = &self.doc.blocks[block_ix];
        let peers = self.peers.get(&*block.id).cloned().unwrap_or_default();
        let remarks = self.remarks.get(&*block.id).filter(|_| !matches!(block.kind, Kind::Code { .. } | Kind::Table)).cloned().unwrap_or_default();
        let editor = self
            .editing
            .filter(|&uid| uid == block.uid)
            .and_then(|_| self.editor.as_ref())
            .map(|(e, _)| {
                let el = e.clone().into_any_element();
                let el = if remarks.is_empty() {
                    el
                } else {
                    let w = e.clone();
                    crate::remarks::over(el, e.read(cx).text(), &remarks, move |head, cx| w.read(cx).bounds_at(head).map(|b| (b.origin, b.size.height)))
                };
                if peers.is_empty() || matches!(block.kind, Kind::Code { .. } | Kind::Table) {
                    return el;
                }
                let e = e.clone();
                crate::peers::over(el, peers.clone(), move |head, cx| e.read(cx).bounds_at(head).map(|b| (b.origin, b.size.height)))
            });
        let (cell, scroll) = if matches!(block.kind, Kind::Table) {
            (self.ext.editing_cell.filter(|_| self.editing == Some(block.uid)), Some(self.table_scroll_handle(block.uid)))
        } else if matches!(block.kind, Kind::Code { .. }) {
            (None, Some(self.table_scroll_handle(block.uid)))
        } else {
            (None, None)
        };
        let image = if matches!(block.kind, Kind::Image) {
            let r = crate::image::resolve(&block.source, &block.extra);
            let state = match crate::page_ext::image_key(&r.source) {
                Some(k) => {
                    let mut map = self.ext.images.borrow_mut();
                    let wait = matches!(&r.source, crate::image::Source::Remote(u) if !self.remote_ok(u));
                    let st = map.entry(k.clone()).or_insert_with(|| {
                        if wait {
                            return ImgState::RemoteOff;
                        }
                        self.ext.pending_images.borrow_mut().push((k.clone(), r.source.clone()));
                        ImgState::Loading
                    });
                    st.clone()
                }
                _ => ImgState::Loading,
            };
            let caption = crate::image::caption(&r, &block.extra);
            Some(crate::blocks::ImageUi {
                source: r.source,
                state,
                factor: self.image_factor(block),
                caption: caption.into(),
            })
        } else {
            None
        };
        let el = render_block(
            block,
            RowCtx {
                theme,
                page: weak,
                block_ix,
                collapsed: block.collapsed,
                editor,
                cell,
                scroll,
                image,
                copied: self.ext.copied == Some(block.uid),
                dir: self.ext.dir.clone(),
                kinds: crate::kinds::row_ui(self, block),
                still: tk.reduce_motion,
                peers,
                remarks,
                factor: self.image_factor(block),
                sized: self.image_sized(block),
                base,
                shells: self
                    .shells
                    .get(&block_ix)
                    .into_iter()
                    .flatten()
                    .filter(|s| s.depth >= base)
                    .map(|s| {
                        let own = crate::appearance::of(&self.doc.blocks[s.of]).bg.as_deref().and_then(|r| crate::appearance::bg_colors(theme, r));
                        (*s, own.unwrap_or((theme.callout_bg, theme.callout_border)))
                    })
                    .collect(),
            },
        );
        let el = self.decorate_row(block.uid, block_ix, el, weak, theme, tk);
        let el = self.quill_row(block, el, weak, cx);
        let el = if crate::page_ext::is_web_saving(&block.source) { web_saving(el, block.uid, tk) } else { el };
        let el = match self.landed {
            Some((uid, epoch)) if uid == block.uid => landed_glow(el, uid, epoch, tk),
            _ => el,
        };
        self.conflict_row(&block.id, el, theme.content_pad_x, tk, cx)
    }

    pub(crate) fn render_row(&self, row: usize, weak: &WeakEntity<Self>, theme: &Theme, tk: &folio_ui::Tokens, cx: &App) -> AnyElement {
        let inner: AnyElement = if row < HEADER_ROWS {
            self.conflict_header(self.render_header(theme, weak, cx), tk, cx)
        } else if let Some(&block_ix) = self.visible.get(row - HEADER_ROWS) {
            self.render_block_at(block_ix, 0, weak, theme, tk, cx)
        } else {
            let mut footer = div().h(px(160.));
            if self.doc.blocks.is_empty() {
                footer = footer
                    .pt(px(8.))
                    .text_color(theme.text_faint)
                    .child(tr!("editor-blocks-click-to-write"));
            }
            footer.into_any_element()
        };
        // Centered content column.
        let wide = row >= HEADER_ROWS && self.visible.get(row - HEADER_ROWS).is_some_and(|&i| crate::kanban_view::is_board(&self.doc.blocks[i]) || crate::database::is_database(&self.doc.blocks[i]));
        // A board is wider than the text column; «Ancho completo» takes the whole list (animated: each
        // row's spring glides between the two widths, keyed by the page's width epoch so a page that
        // opens wide is wide at once).
        let pad2 = f32::from(theme.content_pad_x) * 2.;
        let normal = if self.zen { ZEN_WIDTH } else { f32::from(theme.content_max_width) } + pad2;
        let wide_block = wide.then_some(1180. + pad2);
        let list_w = self.hdr.list_w.get();
        let column = div()
            .w_full()
            .when(row < HEADER_ROWS || self.visible.get(row - HEADER_ROWS).is_none(), |d| d.px(theme.content_pad_x))
            .child(inner);
        let key = self.doc.blocks.get(self.visible.get(row.wrapping_sub(HEADER_ROWS)).copied().unwrap_or(usize::MAX)).map(|b| b.uid as usize).unwrap_or(usize::MAX - row);
        let column = folio_ui::motion::tween_bool(
            column,
            ("page-width", key.wrapping_add(self.hdr.width_epoch.wrapping_mul(1_000_003))),
            tk,
            self.hdr.full_width && !self.zen,
            tk.motion_slow,
            0.,
            move |d, v| d.max_w(px(crate::page_header::row_max_width(normal, wide_block, list_w, v))),
        );
        div().w_full().flex().justify_center().child(column).into_any_element()
    }

    /// The grip, the dimming of a dragged block and the settle animation.
    fn decorate_row(&self, uid: u64, block_ix: usize, el: AnyElement, weak: &WeakEntity<Self>, theme: &Theme, tk: &folio_ui::Tokens) -> AnyElement {
        let group = SharedString::from(format!("row{uid}"));
        let w = weak.clone();
        let grip = div()
            .id(("grip", uid as usize))
            .absolute()
            .left((theme.content_pad_x - px(26.)).max(px(0.)))
            .top(px(4.))
            .w(px(20.))
            .h(px(22.))
            .rounded(theme.radius_small)
            .flex()
            .items_center()
            .justify_center()
            .cursor(gpui::CursorStyle::OpenHand)
            .invisible()
            .group_hover(group.clone(), |s| s.visible())
            .hover(|s| s.bg(theme.divider))
            .on_mouse_down(MouseButton::Left, move |ev, window, cx| {
                cx.stop_propagation();
                let (ctrl, shift) = (ev.modifiers.control || ev.modifiers.platform, ev.modifiers.shift);
                w.update(cx, |p, cx| p.grip_down(uid, ctrl, shift, window, cx)).ok();
            })
            .on_mouse_down(MouseButton::Right, {
                let w = weak.clone();
                move |ev, _, cx| {
                    cx.stop_propagation();
                    let at = ev.position;
                    w.update(cx, |p, cx| p.open_block_menu(uid, MenuKind::Block, at, cx)).ok();
                }
            })
            .child(folio_ui::Icon::new(IconName::GripVertical).size(theme.icon_size).color(theme.text_faint));
        let dragging = self.ext.drag.as_ref().is_some_and(|d| d.uid == uid || (!d.roots.is_empty() && self.is_selected(block_ix)));
        // Selected blocks: a fill behind the row, rounded where a run of selected rows starts or
        // ends and continuous in between, easing in (see `selection.rs`).
        let fill = self.sel_fill(block_ix).map(|(first, last)| {
            let r = theme.radius_small * 2.;
            let bar = div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(theme.content_pad_x - px(8.))
                .right(theme.content_pad_x - px(8.))
                .bg(theme.selection)
                .when(first, |d| d.rounded_t(r))
                .when(last, |d| d.rounded_b(r));
            folio_ui::motion::fade_in(bar, ("selfill", uid as usize), tk)
        });
        let (w, menu) = (weak.clone(), weak.clone());
        let lifts = self.doc.blocks.get(block_ix).is_some_and(|b| b.kind.is_text() || matches!(b.kind, Kind::Divider | Kind::Code { .. } | Kind::Image)) && self.editing != Some(uid);
        let base = div()
            .relative()
            .w_full()
            .px(theme.content_pad_x)
            .group(group.clone())
            // A finger held on a block that is not being edited moves it: it has no grip to take it by.
            .when(lifts, |d| {
                d.capture_any_mouse_down(move |ev, window, cx| {
                    if folio_ui::touch::lifted() && ev.button == MouseButton::Left {
                        cx.stop_propagation();
                        w.update(cx, |p, cx| p.grip_down(uid, false, false, window, cx)).ok();
                    }
                })
            })
            .on_mouse_down(MouseButton::Right, move |ev, _, cx| {
                cx.stop_propagation();
                let at = ev.position;
                menu.update(cx, |p, cx| p.open_block_menu(uid, MenuKind::Block, at, cx)).ok();
            })
            .children(fill)
            .child(grip)
            .child(div().w_full().child(el))
            .map(|d| match self.doc.blocks.get(block_ix) {
                Some(b) => self.synced_marks(d, b, &group, weak, theme.content_pad_x, tk),
                None => d,
            })
            .when(dragging, |d| d.opacity(0.4));
        match self.ext.settled {
            // The block that was just dropped eases into place from a little above.
            Some((u, epoch)) if u == uid => folio_ui::motion::slide_in(
                base,
                folio_ui::motion::replay_id("settle", epoch),
                tk,
                folio_ui::motion::Edge::Top,
                px(10.),
                tk.motion_slow,
            )
            .into_any_element(),
            _ => base.into_any_element(),
        }
    }

    /// Invisible text in every font the first screen of a page uses. Painted
    /// once while the notebook opens, it puts the glyphs in the GPU atlas, so
    /// the page's first frame does not pay for rasterizing them.
    pub(crate) fn glyph_warmup(theme: &Theme) -> AnyElement {
        let sample: String = (0x20u8..0x7f).map(char::from).chain("\u{2022}\u{25e6}\u{25aa}\u{2713}".chars()).collect();
        let line = |family: &SharedString, weight, italic: bool, size: Pixels| {
            div()
                .font_family(family.clone())
                .font_weight(weight)
                .when(italic, |d| d.italic())
                .text_size(size)
                .line_height(size * 1.2)
                .whitespace_nowrap()
                .child(SharedString::from(sample.clone()))
        };
        div()
            .absolute()
            .top_0()
            .left_0()
            .opacity(0.)
            .flex()
            .flex_col()
            .child(line(&theme.sans, FontWeight::NORMAL, false, theme.body_size))
            .child(line(&theme.sans, FontWeight::BOLD, false, theme.body_size))
            .child(line(&theme.sans, FontWeight::NORMAL, true, theme.body_size))
            .child(line(&theme.heading, FontWeight::SEMIBOLD, false, theme.title_size))
            .child(line(&theme.heading, FontWeight::SEMIBOLD, false, theme.h1_size))
            .child(line(&theme.heading, FontWeight::SEMIBOLD, false, theme.h2_size))
            .child(line(&theme.heading, FontWeight::SEMIBOLD, false, theme.h3_size))
            .child(line(&theme.mono, FontWeight::NORMAL, false, theme.code_size))
            .into_any_element()
    }
}

impl Render for PageView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::trace!("page render (state ready: {})", matches!(self.state, PageState::Ready));
        self.keep_over_keyboard(window, cx);
        // "First frame": from the page arriving to the end of the paint of the
        // frame that shows it (CPU only: render + layout + prepaint + paint).
        // A canvas painted last reports it.
        let probe = self.pending_first_frame.take();
        if let Some(t0) = probe {
            // Also report when the next frame starts (includes frame pacing).
            cx.on_next_frame(window, move |this, _, _| {
                crate::trace!(
                    "first frame: next frame started {:.1} ms after the page arrived",
                    t0.elapsed().as_secs_f64() * 1000.
                );
                let _ = this;
            });
        }

        if self.ext.arrivals.news() {
            self.forget_missing(None);
        }
        if (self.rows_dirty || self.ext.k.boards_dirty) && matches!(self.state, PageState::Ready) {
            self.refresh_boards(window, cx);
            self.refresh_drives(window, cx);
            self.refresh_composites(window, cx);
            self.refresh_canvases(window, cx);
            self.refresh_media(window, cx);
            self.refresh_embeds(window, cx);
        }
        if (self.rows_dirty || self.ext.db.dirty) && matches!(self.state, PageState::Ready) {
            self.refresh_databases(window, cx);
        }
        self.apply_full_page(window, cx);
        self.sync_composite_focus(window, cx);
        if !self.ext.k.embeds.views.is_empty() {
            self.sync_embed_focus(window, cx);
            self.embeds_dir_changed(window, cx);
        }
        if self.rows_dirty {
            let m = self.page_metrics(cx);
            self.rebuild_rows(m);
        }

        #[cfg(debug_assertions)]
        self.maybe_run_test_actions(window, cx);

        self.header_frame(window, cx);
        if self.pending_title_edit && matches!(self.state, PageState::Ready) {
            self.pending_title_edit = false;
            cx.defer_in(window, |this, window, cx| this.start_editing_title(window, cx));
        }
        let (tree_zone, tree_line) = (self.tree_drop_zone(cx), self.render_tree_drop_line(window, cx));
        let theme = cx.global::<Theme>();
        let center_msg = |msg: SharedString, color| {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(color)
                .child(msg)
                .into_any_element()
        };
        let empty_state = |msg: SharedString| {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(EmptyState::new(IconName::FileText, msg))
                .into_any_element()
        };
        let body: AnyElement = match &self.state {
            PageState::Empty(msg) if !self.warmed => {
                self.warmed = true;
                div()
                    .size_full()
                    .child(empty_state(msg.clone()))
                    .child(Self::glyph_warmup(theme))
                    .into_any_element()
            }
            PageState::Empty(msg) => empty_state(msg.clone()),
            PageState::Loading => center_msg(tr!("common-loading").into(), theme.text_faint),
            PageState::Error(msg) => center_msg(msg.clone(), theme.error),
            PageState::Ready => {
                let weak = cx.entity().downgrade();
                let rows = list(self.list_state.clone(), move |row, window, cx| {
                    let Some(view) = weak.upgrade() else {
                        return div().into_any_element();
                    };
                    crate::formula_view::note_scale(window.scale_factor());
                    let theme = cx.global::<Theme>();
                    let tk = folio_ui::tokens(cx);
                    let t = Instant::now();
                    let el = view.read(cx).render_row(row, &weak, theme, tk, cx);
                    if crate::formula_view::has_work() {
                        crate::formula_view::frame(&weak, window, cx);
                    }
                    if !view.read(cx).ext.pending_images.borrow().is_empty() {
                        let w = weak.clone();
                        cx.defer(move |cx| {
                            w.update(cx, |p, cx| {
                                let reqs = std::mem::take(&mut *p.ext.pending_images.borrow_mut());
                                p.start_image_loads(reqs, cx);
                            })
                            .ok();
                        });
                    }
                    if view.read(cx).ext.synced.wanted() {
                        let w = weak.clone();
                        cx.defer(move |cx| {
                            w.update(cx, |p, cx| p.synced_count(cx)).ok();
                        });
                    }
                    if crate::embed_preview::has_pending() {
                        let w = weak.clone();
                        cx.defer(move |cx| {
                            w.update(cx, |p, cx| p.start_embed_loads(cx)).ok();
                        });
                    }
                    if !view.read(cx).ext.k.pending.borrow().is_empty() {
                        let w = weak.clone();
                        cx.defer(move |cx| {
                            w.update(cx, |p, cx| {
                                let reqs = std::mem::take(&mut *p.ext.k.pending.borrow_mut());
                                p.start_kind_loads(reqs, cx);
                            })
                            .ok();
                        });
                    }
                    ROW_STATS.with(|s| {
                        let (n, d) = s.get();
                        s.set((n + 1, d + t.elapsed()));
                    });
                    el
                })
                .size_full();
                let room = self.db_options_room(cx);
                let rows = div().size_full().pr(room).child(rows);
                let weak = cx.entity().downgrade();
                div()
                    .relative()
                    .size_full()
                    .when_some(probe.filter(|_| crate::trace::enabled()), |d, t0| {
                        d.child(
                            canvas(
                                move |_, _, _| {
                                    crate::trace!(
                                        "first frame: list prepaint starts {:.1} ms after the page arrived",
                                        t0.elapsed().as_secs_f64() * 1000.
                                    );
                                },
                                |_, _, _, _| {},
                            )
                            .absolute()
                            .size_0(),
                        )
                    })
                    // Prepaints before the list (earlier sibling, same bounds): sees the
                    // new width first. GPUI drops every measured height on a width
                    // change and keeps only the pixel offset inside the top row, so
                    // ask it to keep the *fraction* of the top row instead (the
                    // top block stays put instead of jumping).
                    .child(
                        canvas(
                            {
                                let list_state = self.list_state.clone();
                                let heights = self.heights.clone();
                                let list_w = self.hdr.list_w.clone();
                                move |bounds, _, _| {
                                    let w = f32::from(bounds.size.width);
                                    list_w.set(w);
                                    let last = f32::from(list_state.viewport_bounds().size.width);
                                    if last > 0. && (last - w).abs() > 0.5 {
                                        crate::trace!("list width {last} -> {w}: anchoring on the top row");
                                        list_state.remeasure();
                                    }
                                    heights.borrow_mut().set_width(w);
                                }
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .inset_0()
                        .right(room),
                    )
                    .child(rows)
                    .child(tree_zone)
                    .child(self.render_scrollbar(theme, cx))
                    .children(self.render_drag_layer(cx))
                    .children(tree_line)
                    .children(self.render_sel_layer(cx))
                    .children(self.render_overlays(cx))
                    .children(self.render_header_pop(cx))
                    .children(self.render_quill_menu(cx))
                    .children(self.render_format_float(cx))
                    .children(self.render_board_full(cx))
                    .children(self.render_drive_full(cx))
                    .children(self.render_db_full(cx))
                    .children(self.render_db_options(window, cx))
                    .children(self.render_canvas_full(cx))
                    .children(self.render_media_full(cx))
                    .children(self.render_formula_full(cx))
                    .on_drag_move(cx.listener(|this, e: &gpui::DragMoveEvent<gpui::ExternalPaths>, _, cx| {
                        let at = e.bounds.contains(&e.event.position).then_some(e.event.position);
                        if at.is_some() || this.ext.tree_drop.is_some() {
                            this.set_tree_drop(at, "", cx);
                        }
                    }))
                    .on_file_drop_exit(cx.listener(|this, _, _, cx| this.set_tree_drop(None, "", cx)))
                    .on_drop(cx.listener(|this, paths: &gpui::ExternalPaths, window, cx| this.drop_files(paths, window, cx)))
                    .when_some(probe, |d, t0| {
                        d.child(
                            canvas(
                                |_, _, _| (),
                                move |_, _, _, cx| {
                                    weak.update(cx, |p, cx| p.first_frame_painted(t0, cx)).ok();
                                },
                            )
                            .absolute()
                            .size_0(),
                        )
                    })
                    .into_any_element()
            }
        };
        let mut key_context = gpui::KeyContext::default();
        key_context.add(CONTEXT);
        if self.selecting() {
            key_context.add("selecting");
        }
        div()
            .key_context(key_context)
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(Self::on_sel_clear))
            .on_action(cx.listener(Self::on_sel_all))
            .on_action(cx.listener(Self::on_sel_edit))
            .on_action(cx.listener(Self::on_sel_delete))
            .on_action(cx.listener(Self::on_sel_duplicate))
            .on_action(cx.listener(Self::on_sel_indent))
            .on_action(cx.listener(Self::on_sel_outdent))
            .on_action(cx.listener(Self::on_sel_copy))
            .on_action(cx.listener(Self::on_sel_cut))
            .on_action(cx.listener(Self::on_sel_paste))
            .on_action(cx.listener(Self::on_sel_extend_up))
            .on_action(cx.listener(Self::on_sel_extend_down))
            .on_action(cx.listener(Self::on_sel_step_up))
            .on_action(cx.listener(Self::on_sel_step_down))
            .on_action(cx.listener(Self::on_move_up))
            .on_action(cx.listener(Self::on_move_down))
            .on_action(cx.listener(Self::on_quill_inline))
            .on_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, window, cx| this.quill_key_down(ev, window, cx)))
            .on_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, window, cx| this.on_sel_key(ev, window, cx)))
            // Blocks stop propagation of their own presses, so what reaches
            // here is the empty area of the page.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, window, cx| this.on_background_press(ev, window, cx)),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.end_text_drag(cx);
                    this.background_let_go(window, cx);
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.end_text_drag(cx)),
            )
            .flex_1()
            .min_h_0()
            .w_full()
            .child(body)
    }
}

#[cfg(test)]
mod outline_tests {
    use super::*;
    use crate::model::prepare_blocks;
    use folio_core::Block;

    fn blk(id: &str, kind: &str, text: &str) -> Block {
        Block { id: id.into(), kind: kind.into(), text: text.into(), depth: 0, checked: None, extra: Default::default() }
    }

    fn blocks() -> Vec<DocBlock> {
        prepare_blocks(vec![
            blk("a", "h1", "Intro"),
            blk("b", "paragraph", "uno dos  tres"),
            blk("c", "h2", "  **Detalle** "),
            blk("d", "code", "let x = 1;"),
            blk("e", "h3", ""),
            blk("f", "todo", "hacer algo"),
        ])
    }

    #[test]
    fn outline_lists_headings_in_order_with_plain_titles() {
        let o = outline_of(&blocks());
        let got: Vec<_> = o.iter().map(|e| (e.block_ix, e.block_id.as_str(), e.level, e.title.as_str())).collect();
        assert_eq!(got, [(0, "a", 1, "Intro"), (2, "c", 2, "Detalle"), (4, "e", 3, "")]);
        assert!(outline_of(&[]).is_empty());
    }

    #[test]
    fn word_count_counts_text_blocks_only() {
        // "Intro" 1 + "uno dos  tres" 3 + "**Detalle**" 1 + "hacer algo" 2; code does not count
        assert_eq!(word_count(&blocks()), 7);
        assert_eq!(word_count(&[]), 0);
    }

    #[test]
    fn block_choices_map_to_kinds_and_labels() {
        for c in [BlockChoice::Text, BlockChoice::H1, BlockChoice::Bullet, BlockChoice::Todo, BlockChoice::Quote] {
            assert_eq!(BlockChoice::label_of(&c.kind()).is_empty(), false);
        }
        assert_eq!(BlockChoice::label_of(&Kind::H2), "Título 2");
        assert_eq!(BlockChoice::label_of(&Kind::Paragraph), "Texto");
        assert_eq!(BlockChoice::label_of(&Kind::Numbered(3)), "Lista numerada");
    }
}
