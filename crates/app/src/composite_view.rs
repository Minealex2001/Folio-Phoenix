//! The blocks that hold blocks: columns (`column_list`) and the template button
//! (`template_button`). One [`CompositeView`] per block, kept in step with the page like the
//! Kanban board (`kanban_view.rs`): the page owns the block's text (the JSON of
//! `folio_interop::composite`), the view edits a copy and hands every change back as new text,
//! which the page writes as an ordinary edit of the block (so undo, saving, history and search
//! work as for any block).
//!
//! The inner blocks are edited with the page's own machinery: each column (and the template's
//! block list) is a [`Doc`], so Enter, Backspace, Delete, Markdown shortcuts and to-dos behave as
//! in the page; the text is edited with the page's [`TextEditor`] (live Markdown preview,
//! formatting keys, selection, IME), one editor per view, re-pointed at the inner block being
//! edited. Read-only inner blocks are drawn with the page's inline renderer (`blocks::rich_text`).

use folio_i18n::tr;
use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use web_time::Instant;

use folio_core::Block;
use folio_interop::composite::{self, Columns, Template};
use folio_ui::motion::{Edge, Presence, anim, replay_id, slide_in};
use folio_ui::overlays::{MenuItem, MenuLabel, MenuSeparator, floating_presence};
use folio_ui::prelude::Menu;
use folio_ui::primitives::{Checkbox, IconButton};
use folio_ui::{Icon, IconName, tokens};
use gpui::{
    AnimationExt, AnyElement, App, AppContext, Bounds, Context, Entity, EventEmitter, FontWeight, IntoElement, MouseButton, ParentElement, Pixels,
    Point, Render, SharedString, Styled, StyledText, Subscription, TextLayout, WeakEntity, Window, canvas, div, prelude::*, px,
};
use serde_json::{Map, Value};

use crate::doc::Doc;
use crate::editor::{EditorEvent, Nav, TextEditor};
use crate::textarea::{FieldEvent, TextArea};
use crate::history::{Caret, Class};
use crate::model::{DocBlock, Kind, prepare_blocks};
use crate::page::PageView;
use crate::theme::Theme;

#[path = "composite_slash.rs"]
mod slash_menu;
use slash_menu::{InnerItem, InnerSlash};

/// Is `kind` one of the two blocks drawn here?
pub fn is_composite(kind: &Kind) -> bool {
    matches!(kind, Kind::Other(n) if composite::is_composite(n))
}

/// Spanish label and icon of an inner kind (the old app's labels).
pub fn kind_choice(name: &str) -> (&'static str, IconName) {
    match composite::canonical(name) {
        "paragraph" => (folio_i18n::tr_static!("editor-blocks-kind-paragraph"), IconName::Type),
        "h1" => (folio_i18n::tr_static!("editor-blocks-kind-h1"), IconName::Heading1),
        "h2" => (folio_i18n::tr_static!("editor-blocks-kind-h2"), IconName::Heading2),
        "h3" => (folio_i18n::tr_static!("editor-blocks-kind-h3"), IconName::Heading3),
        "bullet" => (folio_i18n::tr_static!("editor-blocks-kind-bullet"), IconName::List),
        "numbered" => (folio_i18n::tr_static!("editor-blocks-kind-numbered"), IconName::ListOrdered),
        "todo" => (folio_i18n::tr_static!("editor-blocks-kind-todo"), IconName::SquareCheck),
        "quote" => (folio_i18n::tr_static!("editor-blocks-kind-quote"), IconName::Quote),
        "callout" => (folio_i18n::tr_static!("editor-blocks-kind-callout"), IconName::Info),
        "code" => (folio_i18n::tr_static!("editor-blocks-kind-code"), IconName::Code),
        "equation" => (folio_i18n::tr_static!("editor-blocks-kind-equation"), IconName::Hash),
        "divider" => (folio_i18n::tr_static!("editor-blocks-kind-divider"), IconName::Minus),
        _ => (folio_i18n::tr_static!("editor-blocks-kind-other"), IconName::Puzzle),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Columns,
    Template,
    /// One list of blocks with nothing around it: the description of a task (`kanban_sheet.rs`). The text is
    /// [`document_source`].
    Document,
}

/// Key context of a [`Mode::Document`] view.
pub const DOCUMENT_CONTEXT: &str = "FolioDocument";

/// Blocks as the text a [`Mode::Document`] view takes and hands back.
pub fn document_source(blocks: Vec<Block>) -> String {
    Template { label: String::new(), blocks, extra: Map::new() }.encode()
}

/// The blocks of a [`document_source`] text.
pub fn document_blocks(source: &str) -> Vec<Block> {
    Template::load(source).blocks
}

/// What a view asks its page to do.
pub enum CompositeEvent {
    /// The block's text is now `json`. `typing`: part of a run of typing (one undo step for the run).
    Write { json: String, typing: bool },
    /// End the current run of typing (the caret moved): the next edit is its own undo step.
    Seal,
    /// Template button pressed: insert copies of these blocks after it.
    Insert(Vec<Block>),
    /// The view's height may have changed.
    Resized,
    /// Something that would change the text was tried while the page is locked.
    ReadOnly,
    /// An inner block started being edited.
    Focused,
    /// A link of the text was followed (`new_tab`: with Ctrl).
    Follow { url: String, new_tab: bool },
    /// The block's text is now this, with whole blocks in it that go in the page.
    Scatter(String),
    /// Escape: back to the page.
    Done,
    /// The caret goes to the block of the page the column points at with `id`.
    Enter { id: String, nav: Nav },
    /// The command `command` of the `/` menu makes a block of the page at that place of the column. `json`: what the
    /// columns say meanwhile.
    Make { json: String, col: usize, at: usize, command: &'static str },
    /// The caret left the first (`up`) or last inner block: go to the page block before / after.
    Leave { up: bool, x: Option<Pixels> },
}

/// The menu of one inner block (type and delete).
struct InnerMenu {
    list: usize,
    uid: u64,
    at: Point<Pixels>,
}

/// Inner-kind conversion and the text it starts with.
fn kind_of(name: &str) -> Kind {
    let b = Block { id: String::new(), kind: name.into(), text: String::new(), depth: 0, checked: None, extra: Map::new() };
    prepare_blocks(vec![b]).remove(0).kind
}

fn type_name(b: &DocBlock) -> &str {
    composite::canonical(&b.type_name)
}

/// Inner blocks typed into with the editor: text kinds, code and equations.
fn editable(b: &DocBlock) -> bool {
    b.kind.is_editable() || type_name(b) == "equation"
}

/// Code-like inner blocks (monospace, Enter makes a new line).
fn code_like(b: &DocBlock) -> bool {
    matches!(b.kind, Kind::Code { .. }) || type_name(b) == "equation"
}

/// The block of the page an entry of a column points at.
fn pointed(b: &DocBlock) -> Option<&str> {
    folio_core::columns::of_ref(&b.type_name, &b.extra)
}

/// Where a block let go over a column would be.
#[derive(Clone, Copy, Debug)]
pub struct ColumnDrop {
    pub col: usize,
    pub at: usize,
    pub x: f32,
    pub y: f32,
    pub width: f32,
}

/// Where the columns and their entries were drawn last.
#[derive(Default)]
struct Places {
    cols: Vec<Bounds<Pixels>>,
    rows: std::collections::HashMap<(usize, usize), Bounds<Pixels>>,
}

/// The edge between two columns, being dragged.
struct EdgeDrag {
    ix: usize,
    from: f32,
    width: f32,
    start: Vec<f32>,
    now: Vec<f32>,
}

/// The space between two columns, where they are stretched.
const GUTTER: f32 = 16.;
/// Columns with less room than this go one below another.
const NARROW: f32 = 560.;

/// Blocks pasted into a description or a page inside another: the kinds it can write (toggles become paragraphs; others are left out).
pub fn column_paste(items: &[Block]) -> Vec<Block> {
    items
        .iter()
        .filter_map(|b| {
            let mut b = b.clone();
            b.depth = 0;
            if b.kind == "toggle" {
                b.kind = "paragraph".into();
            }
            composite::column_kind_ok(&b.kind).then_some(b)
        })
        .collect()
}

pub struct CompositeView {
    mode: Mode,
    /// The block text as last written or received.
    source: String,
    /// Columns: keys of the top-level object and of each column that are not ours.
    extra: Map<String, Value>,
    col_extra: Vec<Map<String, Value>>,
    /// Template: label.
    label: String,
    lists: Vec<Doc>,
    editor: Entity<TextEditor>,
    /// Inner block being edited: (list, uid).
    editing: Option<(usize, u64)>,
    /// Where the caret was when editing stopped (list, inner id, selection), to come back after undo.
    remembered: Option<(usize, String, Range<usize>)>,
    menu: Option<InnerMenu>,
    menu_presence: Presence,
    /// The `/` menu of the edited inner block (see `composite_slash.rs`).
    slash: Option<InnerSlash>,
    slash_presence: Presence,
    /// Uses of each command this session, by command id.
    slash_recent: std::collections::HashMap<String, u32>,
    /// What the menu showed last (drawn while it fades out) and where.
    slash_last: Vec<InnerItem>,
    slash_last_sel: usize,
    slash_anchor: Point<Pixels>,
    /// Template: the editing card is open.
    tpl_open: bool,
    label_field: Entity<TextArea>,
    /// Replays the press animation of the template button.
    press_epoch: usize,
    /// The inner block or column that just appeared (entrance animation), with its replay epoch.
    appeared: Option<(usize, Option<u64>, usize)>,
    epoch: usize,
    clock: Instant,
    /// Views drawn in place of inner blocks this view cannot draw, by inner block id (the live
    /// pages inside a «Página incrustada», see `page_embed.rs`).
    inner_views: std::collections::HashMap<String, gpui::AnyView>,
    pub(crate) pictures: crate::composite_pictures::Pictures,
    /// Said next to an inner block this view cannot draw.
    other_note: &'static str,
    /// Height of the clickable strip under a document (a new line goes there).
    below_h: f32,
    /// The page these columns are in, and their block: it draws those of its blocks that go in a column.
    host: Option<(WeakEntity<PageView>, u64)>,
    places: Rc<RefCell<Places>>,
    edge: Option<EdgeDrag>,
    _subs: Vec<Subscription>,
}

impl EventEmitter<CompositeEvent> for CompositeView {}

impl CompositeView {
    pub fn new(mode: Mode, source: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let editor = cx.new(|cx| TextEditor::new(window, cx));
        let label_field = cx.new(|cx| TextArea::new("tpl-label", &tr!("editor-blocks-button-label"), cx).max_chars(80));
        let subs = vec![
            cx.subscribe_in(&editor, window, |this, _, ev: &EditorEvent, window, cx| this.on_editor(ev, window, cx)),
            cx.subscribe_in(&label_field, window, |this, f, ev: &FieldEvent, window, cx| match ev {
                FieldEvent::Changed => {
                    let v = f.read(cx).value().to_string();
                    if v != this.label {
                        this.label = v;
                        this.commit(true, cx);
                    }
                }
                FieldEvent::Submit | FieldEvent::Escape => {
                    cx.emit(CompositeEvent::Seal);
                    this.focus_first(window, cx);
                }
            }),
        ];
        let mut v = CompositeView {
            mode,
            source: String::new(),
            extra: Map::new(),
            col_extra: Vec::new(),
            label: String::new(),
            lists: Vec::new(),
            editor,
            editing: None,
            remembered: None,
            menu: None,
            menu_presence: Presence::new(false),
            slash: None,
            slash_presence: Presence::new(false),
            slash_recent: Default::default(),
            slash_last: Vec::new(),
            slash_last_sel: 0,
            slash_anchor: gpui::point(px(0.), px(0.)),
            tpl_open: false,
            label_field,
            press_epoch: 0,
            appeared: None,
            epoch: 0,
            clock: Instant::now(),
            inner_views: Default::default(),
            pictures: Default::default(),
            other_note: folio_i18n::tr_static!("editor-blocks-inserted-as-is"),
            below_h: 40.,
            host: None,
            places: Default::default(),
            edge: None,
            _subs: subs,
        };
        v.load(&source, cx);
        v
    }

    fn now(&self) -> u64 {
        self.clock.elapsed().as_millis() as u64
    }

    fn prefix(&self) -> &'static str {
        match self.mode {
            Mode::Columns => "col",
            Mode::Template => "tpl",
            Mode::Document => "desc",
        }
    }

    fn list_doc(blocks: Vec<Block>, prefix: &str) -> Doc {
        Doc::new(prepare_blocks(blocks), Some(prefix))
    }

    /// Rebuild everything from `source`.
    fn load(&mut self, source: &str, cx: &mut Context<Self>) {
        self.source = source.to_string();
        let prefix = self.prefix();
        let mut fresh = || composite::new_inner_id(prefix);
        match self.mode {
            Mode::Columns => {
                let c = Columns::load(source, &mut fresh);
                self.extra = c.extra;
                self.col_extra = c.columns.iter().map(|c| c.extra.clone()).collect();
                self.lists = c.columns.into_iter().map(|c| Self::list_doc(c.blocks, prefix)).collect();
            }
            Mode::Template | Mode::Document => {
                let t = Template::load(source);
                self.extra = t.extra;
                self.label = t.label;
                self.lists = vec![Self::list_doc(t.blocks, prefix)];
                if self.label_field.read(cx).value() != self.label {
                    let l = self.label.clone();
                    self.label_field.update(cx, |f, cx| f.set_value(&l, cx));
                }
            }
        }
    }

    /// The JSON of the current state.
    fn encode(&self) -> String {
        match self.mode {
            Mode::Columns => Columns {
                columns: self
                    .lists
                    .iter()
                    .enumerate()
                    .map(|(i, d)| composite::Column { blocks: d.blocks_snapshot(), extra: self.col_extra.get(i).cloned().unwrap_or_default() })
                    .collect(),
                extra: self.extra.clone(),
            }
            .encode(),
            Mode::Template | Mode::Document => Template { label: self.label.clone(), blocks: self.lists[0].blocks_snapshot(), extra: self.extra.clone() }.encode(),
        }
    }

    /// Hand the new text to the page.
    fn commit(&mut self, typing: bool, cx: &mut Context<Self>) {
        let json = self.encode();
        if json != self.source {
            self.source = json.clone();
            cx.emit(CompositeEvent::Write { json, typing });
        }
        cx.notify();
    }

    /// Views to draw instead of the placeholder of some inner blocks (by inner block id).
    pub fn set_inner_views(&mut self, views: std::collections::HashMap<String, gpui::AnyView>, cx: &mut Context<Self>) {
        self.inner_views = views;
        cx.notify();
    }

    /// What is said next to an inner block this view cannot draw (default «se inserta tal cual»).
    pub fn set_other_note(&mut self, note: &'static str) {
        self.other_note = note;
    }

    /// A document shown inside something else (a «Página incrustada») keeps only a thin strip below it.
    pub fn set_below_height(&mut self, h: f32) {
        self.below_h = h;
    }

    pub(crate) fn inner_blocks(&self) -> impl Iterator<Item = &DocBlock> {
        self.lists.iter().flat_map(|l| l.blocks.iter())
    }

    /// The text as last written or received.
    pub fn source(&self) -> &str {
        &self.source
    }

    /// The page's text for the block (after undo, redo or any change from outside). Keeps the
    /// edited inner block (by id) when it is still there.
    /// A locked page: the inner text can be selected and copied, not changed.
    pub fn set_locked(&mut self, on: bool, cx: &mut Context<Self>) {
        self.editor.update(cx, |e, _| e.set_read_only(on));
    }

    pub fn set_source(&mut self, source: &str, window: &mut Window, cx: &mut Context<Self>) {
        if source == self.source {
            return;
        }
        let keep = self.editing.and_then(|(l, uid)| {
            let d = self.lists.get(l)?;
            let b = &d.blocks[d.index_of(uid)?];
            Some((b.id.clone(), self.editor.read(cx).selection()))
        });
        self.load(source, cx);
        self.menu = None;
        self.editing = None;
        if let Some((id, sel)) = keep {
            if let Some((l, uid)) = self.find(&id) {
                self.start_inner(l, uid, sel, false, window, cx);
            }
        }
        cx.notify();
    }

    fn find(&self, id: &str) -> Option<(usize, u64)> {
        self.lists.iter().enumerate().find_map(|(l, d)| d.blocks.iter().find(|b| b.id == id).map(|b| (l, b.uid)))
    }

    /// Put the caret back where it was (after undo / redo). False when there is nowhere to go.
    pub fn restore_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let target = self.remembered.clone().or_else(|| {
            let (l, uid) = self.editing?;
            let d = self.lists.get(l)?;
            Some((l, d.blocks[d.index_of(uid)?].id.clone(), self.editor.read(cx).selection()))
        });
        let Some((_, id, sel)) = target else { return false };
        let Some((l, uid)) = self.find(&id) else { return false };
        self.start_inner(l, uid, sel, false, window, cx);
        true
    }

    /// Edit the first editable inner block (Enter from the label field, a new column...).
    pub(crate) fn focus_first(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let first = self.lists.iter().enumerate().find_map(|(l, d)| d.blocks.iter().find(|b| editable(b)).map(|b| (l, b.uid, b.source.len())));
        if let Some((l, uid, len)) = first {
            self.start_inner(l, uid, len..len, false, window, cx);
        }
    }

    /// Edit inner block `uid` of list `l` with `sel` selected.
    fn start_inner(&mut self, l: usize, uid: u64, sel: Range<usize>, drag: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.lists.get(l) else { return };
        let Some(ix) = d.index_of(uid) else { return };
        let b = &d.blocks[ix];
        if !editable(b) {
            return;
        }
        if self.editing != Some((l, uid)) {
            cx.emit(CompositeEvent::Seal);
        }
        let code = code_like(b).then(|| {
            let lang = if matches!(b.kind, Kind::Code { .. }) { b.code_language().to_string() } else { "plaintext".to_string() };
            (lang, true, None)
        });
        let text = b.source.clone();
        if self.slash.is_some() {
            self.close_slash(cx);
        }
        if self.tpl_open {
            // The label field keeps drawing its selection once left: collapse it.
            let label = self.label.clone();
            self.label_field.update(cx, |f, cx| f.set_value(&label, cx));
        }
        self.editor.update(cx, |e, cx| {
            e.set_code(code);
            e.set_smart_paste(true);
            e.load(text, sel, window, cx);
            if drag {
                e.begin_drag();
            }
            e.focus(window, cx);
        });
        self.editing = Some((l, uid));
        self.remembered = None;
        cx.emit(CompositeEvent::Focused);
        cx.emit(CompositeEvent::Resized);
        cx.notify();
    }

    /// The editor lost focus without telling us (focus taken by the page, whose
    /// blur listener does not always fire for a nested view): stop editing.
    pub fn sync_focus(&mut self, window: &Window, cx: &mut Context<Self>) {
        if !gpui::Focusable::focus_handle(self.editor.read(cx), cx).is_focused(window) {
            self.stop_editing(cx);
        }
    }

    pub fn is_editing(&self) -> bool {
        self.editing.is_some()
    }

    fn stop_editing(&mut self, cx: &mut Context<Self>) {
        self.close_slash(cx);
        if let Some((l, uid)) = self.editing.take() {
            if let Some(d) = self.lists.get_mut(l)
                && let Some(ix) = d.index_of(uid)
            {
                d.blocks[ix].refresh();
                self.remembered = Some((l, d.blocks[ix].id.clone(), self.editor.read(cx).selection()));
            }
            cx.emit(CompositeEvent::Seal);
            cx.emit(CompositeEvent::Resized);
            cx.notify();
        }
    }

    fn editing_ix(&self) -> Option<(usize, usize)> {
        let (l, uid) = self.editing?;
        Some((l, self.lists.get(l)?.index_of(uid)?))
    }

    /// After a structural edit of list `l`: edit the block at `caret`.
    fn after_edit(&mut self, l: usize, caret: Caret, window: &mut Window, cx: &mut Context<Self>) {
        self.commit(false, cx);
        self.start_inner(l, caret.uid, caret.sel, false, window, cx);
    }

    fn mark_appeared(&mut self, l: usize, uid: Option<u64>) {
        self.epoch += 1;
        self.appeared = Some((l, uid, self.epoch));
    }

    // -- editor events --------------------------------------------------------------------

    fn on_editor(&mut self, ev: &EditorEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some((l, ix)) = self.editing_ix() else {
            if matches!(ev, EditorEvent::Blurred) {
                self.stop_editing(cx);
            }
            return;
        };
        let now = self.now();
        match ev {
            EditorEvent::Edited { before, typed_space, command } => {
                let (text, sel) = {
                    let e = self.editor.read(cx);
                    (e.text().to_string(), e.selection())
                };
                let d = &mut self.lists[l];
                if d.edit_text(ix, &text, before.clone(), sel.clone(), !command, now) {
                    d.blocks[ix].refresh();
                }
                if *typed_space && sel.is_empty() && self.try_shortcut(l, ix, &text, sel.end, window, cx) {
                    self.close_slash(cx);
                    return;
                }
                self.commit(!command, cx);
                self.refresh_slash(cx);
            }
            EditorEvent::Enter => {
                let sel = self.editor.read(cx).selection();
                let d = &mut self.lists[l];
                if let Some(e) = d.enter(ix, sel, now) {
                    let uid = e.caret.uid;
                    if d.blocks.get(ix).map(|b| b.uid) != Some(uid) {
                        self.mark_appeared(l, Some(uid));
                    }
                    self.after_edit(l, e.caret, window, cx);
                }
            }
            EditorEvent::BackspaceAtStart => self.backspace_at_start(l, ix, window, cx),
            EditorEvent::DeleteAtEnd => {
                let d = &mut self.lists[l];
                let next = (ix + 1 < d.blocks.len()).then_some(ix + 1);
                if let Some(e) = d.delete_at_end(ix, next, now) {
                    self.after_edit(l, e.caret, window, cx);
                }
            }
            EditorEvent::Nav(nav) => self.navigate(l, ix, *nav, window, cx),
            EditorEvent::Moved => {
                cx.emit(CompositeEvent::Seal);
                self.refresh_slash(cx);
            }
            EditorEvent::MenuKey(key) => self.on_slash_key(*key, window, cx),
            EditorEvent::Escape => {
                self.stop_editing(cx);
                cx.emit(CompositeEvent::Done);
            }
            EditorEvent::Blurred => self.stop_editing(cx),
            EditorEvent::PasteBlocks => {
                if let Some(items) = crate::selection::clip_blocks(cx) {
                    self.paste_blocks(l, ix, items, window, cx);
                }
            }
            EditorEvent::PasteMarkdown { text } => {
                let items = folio_interop::markdown_to_blocks(text);
                self.paste_blocks(l, ix, items, window, cx);
            }
            EditorEvent::PasteUrl { url } => {
                let url = url.clone();
                self.editor.update(cx, |e, cx| e.insert_text(&url, window, cx));
            }
            EditorEvent::DuplicateBlock => {
                let d = &mut self.lists[l];
                if let Some(e) = d.duplicate_to(ix, ix + 1, false, now) {
                    self.mark_appeared(l, Some(e.caret.uid));
                    self.after_edit(l, e.caret, window, cx);
                }
            }
            EditorEvent::OpenLink { url } => cx.emit(CompositeEvent::Follow { url: url.clone(), new_tab: true }),
            // (Quill's Space hook is the page's own: never asked for inside columns)
            EditorEvent::QuillSpace | EditorEvent::PasteCells { .. } => {}
            EditorEvent::SelectAllBlocks => {
                let len = self.editor.read(cx).text().len();
                let uid = self.lists[l].blocks[ix].uid;
                self.start_inner(l, uid, 0..len, false, window, cx);
            }
            // No nesting, pictures, menus or block selection inside these blocks.
            EditorEvent::Indent { .. }
            | EditorEvent::PasteImage { .. }
            | EditorEvent::PasteFiles { .. }
            | EditorEvent::SelectBlocks { .. }
            | EditorEvent::DragOutOfText(_) => {}
            EditorEvent::ReadOnly => cx.emit(CompositeEvent::ReadOnly),
        }
    }

    /// A space was typed: `# `, `- `, `1. `, `[] `, `> ` at the start convert the block.
    fn try_shortcut(&mut self, l: usize, ix: usize, text: &str, cursor: usize, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let cursor = crate::text::clamp_char(text, cursor);
        let Some(prefix) = text[..cursor].strip_suffix(' ') else { return false };
        let Some(sc) = crate::shortcuts::detect(prefix) else { return false };
        let now = self.now();
        let d = &mut self.lists[l];
        if !crate::shortcuts::applies(&d.blocks[ix].kind, sc) {
            return false;
        }
        cx.emit(CompositeEvent::Seal);
        match d.apply_shortcut(ix, sc, cursor, now) {
            Some(e) => {
                self.after_edit(l, e.caret, window, cx);
                true
            }
            None => false,
        }
    }

    fn backspace_at_start(&mut self, l: usize, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.now();
        let d = &mut self.lists[l];
        let b = &d.blocks[ix];
        // An empty equation turns back into a paragraph, like an empty code block.
        if type_name(b) == "equation" && b.source.is_empty() {
            let caret = Caret { uid: b.uid, sel: 0..0 };
            if let Some(e) = d.convert(ix, Kind::Paragraph, false, None, caret.clone(), caret, now) {
                self.after_edit(l, e.caret, window, cx);
            }
            return;
        }
        let prev = ix.checked_sub(1);
        if let Some(e) = d.backspace_at_start(ix, prev, now) {
            self.after_edit(l, e.caret, window, cx);
            return;
        }
        // The first block of a column, empty, with blocks after it: it goes, the caret goes down.
        if ix == 0 && d.blocks.len() > 1 && crate::text::is_blank(&d.blocks[0].source) && matches!(d.blocks[0].kind, Kind::Paragraph) {
            let next = d.blocks[1].uid;
            let caret = Caret { uid: next, sel: 0..0 };
            let before = Caret { uid: d.blocks[0].uid, sel: 0..0 };
            d.splice(0, 1, Vec::new(), before, caret.clone(), Class::Discrete, now);
            self.after_edit(l, caret, window, cx);
        }
    }

    fn navigate(&mut self, l: usize, ix: usize, nav: Nav, window: &mut Window, cx: &mut Context<Self>) {
        let d = &self.lists[l];
        let up = matches!(nav, Nav::Up(_) | Nav::Left);
        let ok = |i: &usize| editable(&d.blocks[*i]) || pointed(&d.blocks[*i]).is_some();
        let target = if up { (0..ix).rev().find(ok) } else { (ix + 1..d.blocks.len()).find(ok) };
        let Some(t) = target else {
            let x = match nav {
                Nav::Up(x) | Nav::Down(x) => Some(x),
                _ => None,
            };
            if self.mode == Mode::Document {
                return; // nothing around it to go to: the caret stays
            }
            self.stop_editing(cx);
            cx.emit(CompositeEvent::Leave { up, x });
            return;
        };
        if let Some(id) = pointed(&d.blocks[t]).map(str::to_string) {
            self.stop_editing(cx);
            cx.emit(CompositeEvent::Enter { id, nav });
            return;
        }
        let (uid, len) = (d.blocks[t].uid, d.blocks[t].source.len());
        let sel = if matches!(nav, Nav::Left) { len..len } else { 0..0 };
        self.start_inner(l, uid, sel, false, window, cx);
        let place = match nav {
            Nav::Up(x) => Some((x, true)),
            Nav::Down(x) => Some((x, false)),
            _ => None,
        };
        if let Some((x, bottom)) = place {
            self.editor.update(cx, |e, cx| e.place_cursor_at(x, bottom, cx));
        }
    }

    /// Column and entry of the block of the page `id`.
    pub(crate) fn place_of(&self, id: &str) -> Option<(usize, usize)> {
        self.lists.iter().enumerate().find_map(|(l, d)| Some((l, d.blocks.iter().position(|b| pointed(b) == Some(id))?)))
    }

    pub(crate) fn navigate_from(&mut self, id: &str, nav: Nav, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((l, ix)) = self.place_of(id) {
            self.navigate(l, ix, nav, window, cx);
        }
    }

    /// The caret to what is where something just went: above it, or else there.
    pub(crate) fn focus_near(&mut self, (l, ix): (usize, usize), window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.lists.get(l) else { return };
        let ok = |i: &usize| editable(&d.blocks[*i]) || pointed(&d.blocks[*i]).is_some();
        let n = d.blocks.len();
        let Some(i) = (0..ix.min(n)).rev().find(ok).or_else(|| (ix.min(n)..n).find(ok)) else { return };
        let b = &d.blocks[i];
        match pointed(b).map(str::to_string) {
            Some(id) => cx.emit(CompositeEvent::Enter { id, nav: Nav::Left }),
            None => {
                let (uid, len) = (b.uid, b.source.len());
                self.start_inner(l, uid, len..len, false, window, cx);
            }
        }
    }

    pub(crate) fn set_host(&mut self, page: WeakEntity<PageView>, uid: u64) {
        self.host = Some((page, uid));
    }

    /// Where a block let go at `pos` would be, if that is over a column. (Close to the top and the bottom it goes above or
    /// below the columns.)
    pub(crate) fn drop_at(&self, pos: Point<Pixels>) -> Option<ColumnDrop> {
        let places = self.places.borrow();
        let (col, b) = places.cols.iter().enumerate().find(|(_, b)| b.contains(&pos))?;
        let edge = px(6.).min(b.size.height * 0.2);
        if pos.y < b.top() + edge || pos.y > b.bottom() - edge {
            return None;
        }
        let n = self.lists.get(col)?.blocks.len();
        let rows: Vec<Bounds<Pixels>> = (0..n).map_while(|i| places.rows.get(&(col, i)).copied()).collect();
        let at = rows.iter().position(|r| pos.y < r.center().y).unwrap_or(rows.len());
        let y = rows.get(at).map(|r| r.top()).or_else(|| rows.last().map(|r| r.bottom())).unwrap_or(b.top());
        Some(ColumnDrop { col, at, x: f32::from(b.left()) + 20., y: f32::from(y), width: f32::from(b.size.width) - 26. })
    }

    /// The width a block of the page has in its column.
    pub(crate) fn width_at(&self, id: &str) -> Option<f32> {
        let (l, _) = self.place_of(id)?;
        Some(f32::from(self.places.borrow().cols.get(l)?.size.width) - 28.)
    }

    /// The columns in a page too narrow for them.
    fn stacked(&self, cx: &App) -> bool {
        let width = self.host.as_ref().and_then(|(p, _)| p.upgrade()).map(|p| p.read(cx).hdr.list_w.get()).filter(|w| *w > 0.);
        tokens(cx).phone.is_some() || width.is_some_and(|w| w < NARROW)
    }

    fn shares(&self) -> Vec<f32> {
        if let Some(e) = &self.edge {
            return e.now.clone();
        }
        composite::shares((0..self.lists.len()).map(|l| self.col_extra.get(l)?.get("width")?.as_f64()))
    }

    fn edge_down(&mut self, ix: usize, x: Pixels, cx: &mut Context<Self>) {
        if self.editor.read(cx).is_read_only() {
            return cx.emit(CompositeEvent::ReadOnly);
        }
        let width: f32 = self.places.borrow().cols.iter().map(|b| f32::from(b.size.width)).sum();
        let start = self.shares();
        self.edge = Some(EdgeDrag { ix, from: f32::from(x), width: width.max(1.), now: start.clone(), start });
        cx.notify();
    }

    fn edge_move(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let Some(e) = &mut self.edge else { return };
        e.now = composite::drag_edge(&e.start, e.ix, (f32::from(x) - e.from) / e.width);
        // Two that are almost the same are the same.
        let (a, b) = (e.now[e.ix], e.now[e.ix + 1]);
        if (a - b).abs() < 0.015 {
            (e.now[e.ix], e.now[e.ix + 1]) = ((a + b) / 2., (a + b) / 2.);
        }
        cx.emit(CompositeEvent::Resized);
        cx.notify();
    }

    fn edge_up(&mut self, cx: &mut Context<Self>) {
        let Some(e) = self.edge.take() else { return };
        if e.now != e.start {
            self.set_shares(Some(&e.now), cx);
        }
        cx.notify();
    }

    /// The width of each column; `None`: all the same.
    fn set_shares(&mut self, shares: Option<&[f32]>, cx: &mut Context<Self>) {
        self.col_extra.resize(self.lists.len(), Map::new());
        for (l, extra) in self.col_extra.iter_mut().enumerate() {
            match shares {
                Some(s) => drop(extra.insert("width".into(), Value::from((s[l] as f64 * 1000.).round() / 1000.))),
                None => drop(extra.remove("width")),
            }
        }
        cx.emit(CompositeEvent::Seal);
        self.commit(false, cx);
        cx.emit(CompositeEvent::Resized);
    }

    /// Ctrl+V with blocks copied inside Folio: they go after the block being edited (an empty
    /// paragraph is replaced). In columns, those that are not written in them become blocks of the page.
    fn paste_blocks(&mut self, l: usize, ix: usize, items: Vec<folio_core::Block>, window: &mut Window, cx: &mut Context<Self>) {
        let items = match self.mode {
            Mode::Columns if !items.iter().all(|b| composite::column_kind_ok(&b.kind)) => return self.paste_whole(l, ix, items, cx),
            Mode::Columns | Mode::Document => column_paste(&items),
            Mode::Template => items.into_iter().map(|mut b| {
                b.extra.remove("syncGroupId");
                b
            }).collect(),
        };
        if items.is_empty() {
            return;
        }
        let now = self.now();
        let d = &mut self.lists[l];
        let b = &d.blocks[ix];
        let replace = usize::from(matches!(b.kind, Kind::Paragraph) && crate::text::is_blank(&b.source));
        let at = if replace == 1 { ix } else { ix + 1 };
        if let Some((_, range)) = d.insert_copies(at, replace, &items, 0, now) {
            let last = range.clone().rev().find(|&i| editable(&d.blocks[i]));
            let first = d.blocks[range.start].uid;
            self.mark_appeared(l, Some(first));
            self.commit(false, cx);
            if let Some(i) = last {
                let (uid, len) = (self.lists[l].blocks[i].uid, self.lists[l].blocks[i].source.len());
                self.start_inner(l, uid, len..len, false, window, cx);
            }
        }
    }

    /// Pasted blocks a column does not write: the page takes them out of the text it is given.
    fn paste_whole(&mut self, l: usize, ix: usize, items: Vec<Block>, cx: &mut Context<Self>) {
        let b = &self.lists[l].blocks[ix];
        let blank = matches!(b.kind, Kind::Paragraph) && crate::text::is_blank(&b.source);
        let mut c = Columns::load(&self.encode(), &mut String::new);
        let base = items.iter().map(|b| b.depth).min().unwrap_or(0);
        let items = folio_core::columns::gather(items).into_iter().map(|mut b| {
            b.depth -= base;
            if composite::column_kind_ok(&b.kind) {
                b.id = composite::new_inner_id("col");
            }
            b
        });
        let at = if blank { ix } else { ix + 1 };
        c.columns[l].blocks.splice(at..at + usize::from(blank), items);
        self.stop_editing(cx);
        cx.emit(CompositeEvent::Scatter(c.encode()));
    }

    // -- actions from the controls --------------------------------------------------------------

    fn toggle_todo(&mut self, l: usize, uid: u64, cx: &mut Context<Self>) {
        let now = self.now();
        let Some(d) = self.lists.get_mut(l) else { return };
        let Some(ix) = d.index_of(uid) else { return };
        if d.toggle_todo(ix, now).is_some() {
            cx.emit(CompositeEvent::Seal);
            self.commit(false, cx);
        }
    }

    /// Change inner block `uid` to kind `name`.
    fn set_kind(&mut self, l: usize, uid: u64, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.now();
        let Some(d) = self.lists.get_mut(l) else { return };
        let Some(ix) = d.index_of(uid) else { return };
        if type_name(&d.blocks[ix]) == name {
            return;
        }
        let mut nb = d.blocks[ix].clone();
        nb.set_kind(kind_of(name));
        nb.checked = false;
        if name == "divider" {
            nb.source.clear();
        }
        if !matches!(name, "code" | "equation") {
            nb.extra.remove("codeLanguage");
            nb.extra.remove("codeWrap");
        }
        let caret = Caret { uid, sel: nb.source.len()..nb.source.len() };
        cx.emit(CompositeEvent::Seal);
        d.splice(ix, 1, vec![nb], caret.clone(), caret.clone(), Class::Discrete, now);
        self.commit(false, cx);
        if name == "divider" {
            self.editing = None;
        } else {
            self.start_inner(l, uid, caret.sel, false, window, cx);
        }
    }

    /// Delete inner block `uid`; the last block of a list becomes an empty paragraph (old app).
    fn delete_inner(&mut self, l: usize, uid: u64, cx: &mut Context<Self>) {
        let now = self.now();
        let Some(d) = self.lists.get_mut(l) else { return };
        let Some(ix) = d.index_of(uid) else { return };
        let caret = Caret { uid, sel: 0..0 };
        let new = if d.blocks.len() == 1 { vec![d.new_block(Kind::Paragraph, 0, String::new())] } else { Vec::new() };
        cx.emit(CompositeEvent::Seal);
        d.splice(ix, 1, new, caret.clone(), caret, Class::Discrete, now);
        if self.editing == Some((l, uid)) {
            self.editing = None;
        }
        self.commit(false, cx);
    }

    /// A new paragraph at the end of list `l`, edited straight away.
    fn add_block(&mut self, l: usize, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.now();
        let Some(d) = self.lists.get_mut(l) else { return };
        let nb = d.new_block(Kind::Paragraph, 0, String::new());
        let last = d.blocks.len().checked_sub(1);
        if let Some(e) = d.insert_after(last, nb, now) {
            cx.emit(CompositeEvent::Seal);
            self.mark_appeared(l, Some(e.caret.uid));
            self.after_edit(l, e.caret, window, cx);
        }
    }

    /// A press below the last block of a column: edit the last block at its end, or (after a
    /// divider, code...) add a paragraph.
    fn click_below(&mut self, l: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.lists.get(l) else { return };
        match d.blocks.last() {
            Some(b) if b.kind.is_text() => {
                let (uid, len) = (b.uid, b.source.len());
                self.start_inner(l, uid, len..len, false, window, cx);
            }
            _ => self.add_block(l, window, cx),
        }
    }

    fn add_column(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode != Mode::Columns || self.lists.len() >= composite::MAX_COLUMNS {
            return;
        }
        let prefix = self.prefix();
        let mut d = Self::list_doc(vec![composite::inner_block(composite::new_inner_id(prefix), "paragraph", "")], prefix);
        let uid = d.blocks[0].uid;
        d.history.seal();
        // The new one has the room of the others, shared.
        let n = self.lists.len() as f32;
        let shares: Vec<f32> = self.shares().iter().map(|s| s * n / (n + 1.)).chain([1. / (n + 1.)]).collect();
        self.lists.push(d);
        self.col_extra.resize(self.lists.len(), Map::new());
        if self.col_extra.iter().any(|e| e.contains_key("width")) {
            for (e, s) in self.col_extra.iter_mut().zip(shares) {
                e.insert("width".into(), Value::from((s as f64 * 1000.).round() / 1000.));
            }
        }
        let l = self.lists.len() - 1;
        self.mark_appeared(l, None);
        cx.emit(CompositeEvent::Seal);
        self.commit(false, cx);
        self.start_inner(l, uid, 0..0, false, window, cx);
    }

    fn remove_column(&mut self, l: usize, cx: &mut Context<Self>) {
        if self.mode != Mode::Columns || self.lists.len() <= composite::MIN_COLUMNS || l >= self.lists.len() {
            return;
        }
        self.lists.remove(l);
        if l < self.col_extra.len() {
            self.col_extra.remove(l);
        }
        self.editing = None;
        self.remembered = None;
        cx.emit(CompositeEvent::Seal);
        self.commit(false, cx);
        cx.emit(CompositeEvent::Resized);
    }

    fn press_template(&mut self, cx: &mut Context<Self>) {
        self.press_epoch += 1;
        let blocks = self.lists.first().map(|d| d.blocks_snapshot()).unwrap_or_default();
        cx.emit(CompositeEvent::Insert(blocks));
        cx.notify();
    }

    fn set_tpl_open(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.tpl_open = open;
        self.epoch += 1;
        if open {
            let l = self.label.clone();
            self.label_field.update(cx, |f, cx| {
                f.set_value(&l, cx);
                f.select_all(cx);
                f.focus(window, cx);
            });
        } else {
            self.stop_editing(cx);
            cx.emit(CompositeEvent::Done);
        }
        cx.emit(CompositeEvent::Seal);
        cx.emit(CompositeEvent::Resized);
        cx.notify();
    }

    fn open_menu(&mut self, l: usize, uid: u64, at: Point<Pixels>, cx: &mut Context<Self>) {
        self.menu = Some(InnerMenu { list: l, uid, at });
        let hold = tokens(cx).motion_base;
        self.menu_presence.set(true, hold, cx);
        cx.notify();
    }

    fn close_menu(&mut self, cx: &mut Context<Self>) {
        let hold = tokens(cx).motion_base;
        self.menu_presence.set(false, hold, cx);
        cx.notify();
    }

    // -- test hooks ----------------------------------------------------------------------------

    /// Lists and their blocks' (type, text), for tests.
    #[cfg(test)]
    pub fn snapshot(&self) -> Vec<Vec<(String, String)>> {
        self.lists.iter().map(|d| d.blocks.iter().map(|b| (type_name(b).to_string(), b.source.clone())).collect()).collect()
    }
}

// ------------------------------------------------------------------ rendering

/// Plain (code, equation) text as a wrapping element with its layout.
fn plain_el(text: &str) -> (AnyElement, Option<TextLayout>) {
    if text.is_empty() {
        return (div().child(SharedString::from(" ")).into_any_element(), None);
    }
    let t = StyledText::new(SharedString::from(text.to_string()));
    let layout = t.layout().clone();
    (t.into_any_element(), Some(layout))
}

impl CompositeView {
    /// The read-only (or edited) text part of inner block `b`, clickable to edit.
    fn text_part(&self, l: usize, b: &DocBlock, theme: &Theme, struck: bool, cx: &mut Context<Self>) -> AnyElement {
        if self.editing == Some((l, b.uid)) {
            let hint = self.mode == Mode::Document && b.source.is_empty() && self.lists.get(l).is_some_and(|d| d.blocks.len() == 1);
            return div()
                .flex_1()
                .min_w_0()
                .relative()
                .child(self.editor.clone())
                .when(hint, |d| d.child(div().absolute().top_0().left_0().text_color(theme.text_faint).child(tr!("editor-blocks-comp-slash-hint"))))
                .into_any_element();
        }
        let code = code_like(b);
        let (el, layout) = if code { plain_el(&b.source) } else { crate::blocks::rich_text(b, theme, struck) };
        let empty = b.source.is_empty();
        let (uid, src) = (b.uid, b.source.clone());
        let placeholder = match type_name(b) {
            "equation" => tr!("editor-blocks-comp-ph-equation"),
            "code" => tr!("editor-blocks-comp-ph-code"),
            _ if self.mode == Mode::Document => {
                if self.lists.get(l).is_some_and(|d| d.blocks.len() == 1) { tr!("editor-blocks-comp-ph-description") } else { String::new() }
            }
            // An empty column always says so, or it looks missing while another is edited.
            _ if self.editing.is_none() || self.lists.get(l).is_some_and(|d| d.blocks.len() == 1) => tr!("editor-blocks-comp-ph-write"),
            _ => String::new(),
        };
        div()
            .id(("inner-text", uid as usize))
            .flex_1()
            .min_w_0()
            .cursor_text()
            .relative()
            .child(el)
            .when(empty && !placeholder.is_empty(), |d| {
                d.child(div().absolute().top_0().left_0().text_color(theme.text_faint).child(placeholder))
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &gpui::MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    if !code
                        && let Some(url) = crate::follow::under(&layout, &[], &src, ev.position)
                        && crate::follow::follows(&url, &ev.modifiers, !this.editor.read(cx).is_read_only())
                    {
                        cx.emit(CompositeEvent::Follow { url, new_tab: crate::follow::held(&ev.modifiers) });
                        return;
                    }
                    let hit = crate::blocks::hit_display_index(&layout, ev.position);
                    let off = match hit {
                        Some(d) if code => crate::text::snap_nearest(&src, d.min(src.len())),
                        Some(d) => {
                            let parsed = crate::markup::parse(&src);
                            crate::text::snap_nearest(&src, crate::markup::display_to_source(&parsed, &src, d))
                        }
                        None => src.len(),
                    };
                    this.start_inner(l, uid, off..off, true, window, cx);
                }),
            )
            .into_any_element()
    }

    /// An inner equation: drawn like the page's (same cache and theme) at rest, a click edits the
    /// source with the drawing as live preview under the editor.
    fn equation_part(&self, l: usize, b: &DocBlock, theme: &Theme, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let uid = b.uid;
        let (still, motion) = (t.reduce_motion, t.motion_base);
        let draw = crate::formula_view::inline_draw(uid, &b.source, theme);
        if self.editing == Some((l, uid)) {
            let preview = crate::formula_view::inline_preview(uid, &b.source, &draw, theme, still, motion)
                .into_any_element();
            // Pressing the preview keeps the editor focused.
            let preview = div()
                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                })
                .child(preview);
            let ms = if still { web_time::Duration::from_millis(90) } else { motion };
            return div()
                .id(("inner-eq-edit", uid as usize))
                .w_full()
                .rounded(theme.radius)
                .bg(theme.code_bg)
                .border_1()
                .border_color(theme.accent)
                .overflow_hidden()
                .flex()
                .flex_col()
                .child(div().px(px(10.)).pt(px(4.)).text_size(theme.small_size).text_color(theme.text_faint).child(tr!("editor-blocks-comp-eq-hint")))
                .child(
                    div()
                        .flex()
                        .px(px(10.))
                        .py(px(4.))
                        .font_family(theme.mono.clone())
                        .text_size(theme.code_size)
                        .line_height(theme.code_size * 1.5)
                        .text_color(theme.text)
                        .child(self.text_part(l, b, theme, false, cx)),
                )
                .child(preview)
                .with_animation(("inner-eq-edit-in", uid as usize), gpui::Animation::new(ms).with_easing(gpui::ease_out_quint()), |e, p| e.opacity(0.5 + 0.5 * p))
                .into_any_element();
        }
        let src = b.source.clone();
        div()
            .id(("inner-eq", uid as usize))
            .w_full()
            .py(px(6.))
            .px(px(8.))
            .flex()
            .flex_col()
            .rounded(theme.radius)
            .cursor_pointer()
            .hover(|s| s.bg(theme.surface))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _: &gpui::MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    let end = src.len();
                    this.start_inner(l, uid, end..end, false, window, cx);
                }),
            )
            .child(crate::formula_view::inline_view(uid, &b.source, &draw, theme, still, motion))
            .into_any_element()
    }

    /// One inner block as a row of its column.
    fn inner_row(&self, l: usize, b: &DocBlock, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        if let Some(id) = pointed(b) {
            return self.page_blocks(id, theme, cx);
        }
        let t = tokens(cx).clone();
        let line_h = theme.body_line_height();
        let uid = b.uid;
        let name = type_name(b).to_string();
        // The colours of the block, as on the page.
        let ap = crate::appearance::of(b);
        let ink = ap.text.as_deref().and_then(|r| crate::appearance::text_color(theme, r));
        let bg = ap.bg.as_deref().and_then(|r| crate::appearance::bg_colors(theme, r));
        let body: AnyElement = match name.as_str() {
            "h1" | "h2" | "h3" => {
                let (size, top) = match name.as_str() {
                    "h1" => (theme.h1_size, theme.heading_top[0]),
                    "h2" => (theme.h2_size, theme.heading_top[1]),
                    _ => (theme.h3_size, theme.heading_top[2]),
                };
                div()
                    .pt(top * 0.5)
                    .flex()
                    .font_family(theme.heading.clone())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_strong)
                    .text_size(size)
                    .line_height(size * theme.heading_line_height)
                    .child(self.text_part(l, b, theme, false, cx))
                    .into_any_element()
            }
            "bullet" | "numbered" => {
                let marker = match &b.kind {
                    Kind::Numbered(n) => format!("{n}."),
                    _ => "•".to_string(),
                };
                div()
                    .flex()
                    .gap(px(6.))
                    .child(div().w(px(18.)).flex_shrink_0().flex().justify_end().pr(px(2.)).text_color(theme.text_muted).child(marker))
                    .child(self.text_part(l, b, theme, false, cx))
                    .into_any_element()
            }
            "todo" => {
                let checked = b.checked;
                let me = cx.entity().downgrade();
                let checkbox = Checkbox::new(("inner-todo", uid as usize), checked).on_change(move |_, _, cx| {
                    me.update(cx, |v, cx| v.toggle_todo(l, uid, cx)).ok();
                });
                div()
                    .flex()
                    .gap(theme.todo_gap)
                    .child(div().mt((line_h - theme.checkbox_size) / 2.).flex_shrink_0().child(checkbox))
                    .child(self.text_part(l, b, theme, checked, cx))
                    .into_any_element()
            }
            "quote" => div()
                .flex()
                .border_l_2()
                .border_color(theme.accent)
                .pl(px(12.))
                .text_color(theme.text_muted)
                .child(self.text_part(l, b, theme, false, cx))
                .into_any_element(),
            "callout" => {
                let icon = match &b.kind {
                    Kind::Callout { icon: Some(e) } => folio_ui::Glyph::new(e.clone()).size(theme.icon_size).into_any_element(),
                    _ => div().h(line_h).flex().items_center().child(Icon::new(IconName::Info).size(theme.icon_size).color(theme.accent)).into_any_element(),
                };
                div()
                    .flex()
                    .gap(px(10.))
                    .px(px(12.))
                    .py(px(8.))
                    .rounded(theme.radius)
                    .bg(bg.map_or(theme.callout_bg, |c| c.0))
                    .border_1()
                    .border_color(bg.map_or(theme.callout_border, |c| c.1))
                    .child(div().flex_shrink_0().child(icon))
                    .child(self.text_part(l, b, theme, false, cx))
                    .into_any_element()
            }
            "divider" => div().w_full().py(px(10.)).child(div().h(px(1.)).w_full().bg(theme.divider)).into_any_element(),
            "image" => self.picture_part(b, theme, cx),
            "equation" => self.equation_part(l, b, theme, &t, cx),
            "code" => div()
                .w_full()
                .rounded(theme.radius)
                .bg(theme.code_bg)
                .border_1()
                .border_color(theme.border)
                .px(px(10.))
                .py(px(6.))
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(div().text_size(theme.small_size).text_color(theme.text_faint).child(tr!("editor-blocks-comp-ph-code")))
                .child(
                    div()
                        .flex()
                        .font_family(theme.mono.clone())
                        .text_size(theme.code_size)
                        .line_height(theme.code_size * 1.5)
                        .text_color(theme.text)
                        .child(self.text_part(l, b, theme, false, cx)),
                )
                .into_any_element(),
            "paragraph" => div().flex().child(self.text_part(l, b, theme, false, cx)).into_any_element(),
            _ if self.inner_views.contains_key(&b.id) => div().w_full().child(self.inner_views[&b.id].clone()).into_any_element(),
            other => div()
                .px(px(10.))
                .py(px(6.))
                .rounded(theme.radius)
                .border_1()
                .border_dashed()
                .border_color(theme.border)
                .text_size(theme.small_size)
                .text_color(theme.text_muted)
                .child(SharedString::from(format!(
                    "{} · {}",
                    crate::block_cards::kind_label(other),
                    self.other_note
                )))
                .into_any_element(),
        };
        let bg = bg.filter(|_| name != "callout");
        let body = if ink.is_some() || bg.is_some() {
            div()
                .when_some(ink, |d, c| d.text_color(c))
                .when_some(bg, |d, (fill, border)| d.bg(fill).border_1().border_color(border).rounded(theme.radius).px(px(crate::appearance::BG_PAD_X)).py(px(crate::appearance::BG_PAD_Y)))
                .child(body)
                .into_any_element()
        } else {
            body
        };
        let group = SharedString::from(format!("inner{l}-{uid}"));
        let handle = div()
            .id(("inner-handle", uid as usize))
            .w(px(18.))
            .h(px(20.))
            .mt(px(2.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(theme.radius_small)
            .cursor_pointer()
            .map(folio_ui::touch::hidden)
            .group_hover(group.clone(), |s| s.visible())
            .hover(|s| s.bg(theme.divider))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| this.open_menu(l, uid, ev.position(), cx)))
            .child(Icon::new(IconName::GripVertical).size(theme.icon_size * 0.85).color(theme.text_faint));
        let row = div()
            .group(group)
            .w_full()
            .flex()
            .gap(px(2.))
            .py(px(2.))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.open_menu(l, uid, ev.position, cx);
                }),
            )
            .child(handle)
            .child(div().flex_1().min_w_0().child(body));
        match self.appeared {
            Some((al, Some(au), e)) if al == l && au == uid => slide_in(row, replay_id("inner-in", e), &t, Edge::Top, px(4.), t.motion_base).into_any_element(),
            _ => row.into_any_element(),
        }
    }

    /// The blocks of the page that go here, as the page draws them. (Nothing until they arrive, if they are on their way
    /// from another computer.)
    fn page_blocks(&self, id: &str, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx).clone();
        let mut out = div().w_full().flex().flex_col();
        let Some((page, list)) = self.host.as_ref().and_then(|(p, uid)| Some((p.upgrade()?, *uid))) else { return out.into_any_element() };
        // The grips hang where those of the column do.
        let mut theme = theme.clone();
        theme.content_pad_x = px(20.);
        let weak = page.downgrade();
        let app: &App = cx;
        let p = page.read(app);
        let all = p.in_column(list, id);
        let base = all.first().map_or(0, |&i| p.doc.blocks[i].depth);
        for i in all {
            out = out.child(p.render_block_at(i, base, &weak, &theme, &t, app));
        }
        // (the page has its margin on both sides; a column has one)
        div().w_full().overflow_x_hidden().child(div().mr(px(-20.)).child(out)).into_any_element()
    }

    fn list_el(&self, l: usize, theme: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let blocks: Vec<DocBlock> = self.lists[l].blocks.clone();
        let track = self.mode == Mode::Columns;
        blocks
            .iter()
            .enumerate()
            .map(|(i, b)| {
                let row = self.inner_row(l, b, theme, cx);
                if !track {
                    return row;
                }
                let places = self.places.clone();
                div().relative().w_full().child(row).child(canvas(move |b, _, _| {
                    places.borrow_mut().rows.insert((l, i), b);
                }, |_, _, _, _| {}).absolute().size_full().top_0().left_0()).into_any_element()
            })
            .collect()
    }

    /// "+ Añadir bloque" under a list (shown while the list is hovered).
    fn add_row(&self, l: usize, group: SharedString, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id(("inner-add", l))
            .ml(px(20.))
            .mt(px(2.))
            .h(px(24.))
            .px(px(6.))
            .flex()
            .items_center()
            .gap(px(6.))
            .rounded(theme.radius_small)
            .cursor_pointer()
            .text_size(theme.small_size)
            .text_color(theme.text_faint)
            .map(folio_ui::touch::hidden)
            .group_hover(group, |s| s.visible())
            .hover(|s| s.bg(theme.divider).text_color(theme.text))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, window, cx| this.add_block(l, window, cx)))
            .child(Icon::new(IconName::Plus).size(theme.icon_size * 0.8).color(theme.text_faint))
            .child(tr!("editor-blocks-comp-add-block"))
            .into_any_element()
    }

    fn small_button(id: (&'static str, usize), label: &'static str, icon: IconName, theme: &Theme) -> gpui::Stateful<gpui::Div> {
        div()
            .id(id)
            .h(px(24.))
            .px(px(8.))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(5.))
            .rounded(theme.radius_small)
            .cursor_pointer()
            .text_size(theme.small_size)
            .text_color(theme.text_muted)
            .whitespace_nowrap()
            .hover(|s| s.bg(theme.divider).text_color(theme.text))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(Icon::new(icon).size(theme.icon_size * 0.8).color(theme.text_faint))
            .child(label)
    }

    /// The space between columns `l` and `l + 1`: dragging it stretches one and narrows the other; two clicks and all are
    /// the same.
    fn gutter(&self, l: usize, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let on = self.edge.as_ref().is_some_and(|e| e.ix == l);
        let group = SharedString::from(format!("col-edge{l}"));
        div()
            .id(("col-edge", l))
            .group(group.clone())
            .w(px(GUTTER))
            .flex_none()
            .flex()
            .justify_center()
            .cursor(gpui::CursorStyle::ResizeColumn)
            .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &gpui::MouseDownEvent, window, cx| {
                cx.stop_propagation();
                window.prevent_default();
                if ev.click_count == 2 {
                    this.edge = None;
                    this.set_shares(None, cx);
                } else {
                    this.edge_down(l, ev.position.x, cx);
                }
            }))
            .child(div().w(px(2.)).h_full().rounded_full().bg(theme.accent).map(|d| if on { d } else { d.opacity(0.).group_hover(group, |s| s.opacity(0.5)) }))
            .into_any_element()
    }

    fn edge_layer(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.edge.as_ref()?;
        let me = cx.entity().downgrade();
        Some(
            canvas(
                |_, _, _| (),
                move |_, _, window, _| {
                    let w = me.clone();
                    window.on_mouse_event(move |ev: &gpui::MouseMoveEvent, phase, _, cx| {
                        if phase == gpui::DispatchPhase::Bubble {
                            w.update(cx, |v, cx| if ev.pressed_button == Some(MouseButton::Left) { v.edge_move(ev.position.x, cx) } else { v.edge_up(cx) }).ok();
                        }
                    });
                    let w = me.clone();
                    window.on_mouse_event(move |_: &gpui::MouseUpEvent, phase, _, cx| {
                        if phase == gpui::DispatchPhase::Bubble {
                            w.update(cx, |v, cx| v.edge_up(cx)).ok();
                        }
                    });
                },
            )
            .absolute()
            .size_0()
            .into_any_element(),
        )
    }

    fn render_columns(&mut self, theme: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx).clone();
        let n = self.lists.len();
        let stacked = self.stacked(cx);
        {
            let mut p = self.places.borrow_mut();
            p.rows.clear();
            p.cols.resize(n, Bounds::default());
        }
        let shares = self.shares();
        let mut row = div().w_full().flex().when(stacked, |d| d.flex_col().gap(px(4.)));
        for l in 0..n {
            // (the one being dragged is where the hand is; anything else glides)
            let share = if self.edge.is_some() { shares[l] } else { folio_ui::motion::glided(("col-share", l), &t, shares[l], t.motion_base, 0., window, cx) };
            let places = self.places.clone();
            if l > 0 && !stacked {
                row = row.child(self.gutter(l - 1, theme, cx));
            }
            let group = SharedString::from(format!("col{l}"));
            let editing_here = self.editing.is_some_and(|(el, _)| el == l);
            // Remove (only with three columns): a small button in the column's corner, on hover.
            let remove = (n > composite::MIN_COLUMNS).then(|| {
                div()
                    .absolute()
                    .top(px(2.))
                    .right(px(2.))
                    .map(folio_ui::touch::hidden)
                    .group_hover(group.clone(), |s| s.visible())
                    .id(("col-remove-wrap", l))
                    .rounded(theme.radius_small)
                    .bg(theme.surface)
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        IconButton::new(("col-remove", l), IconName::X)
                            .sm()
                            .tooltip(tr!("editor-blocks-comp-remove-column"))
                            .on_click(cx.listener(move |this, _, _, cx| this.remove_column(l, cx))),
                    )
            });
            let below = div()
                .id(("col-below", l))
                .flex_1()
                .min_h(px(12.))
                .cursor_text()
                .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.click_below(l, window, cx);
                }));
            let col = div()
                .id(("col", l))
                .group(group.clone())
                .map(|d| if stacked { d.w_full() } else { d.flex_grow(share).flex_shrink(1.).flex_basis(px(0.)) })
                .min_w_0()
                .child(canvas(move |b, _, _| if let Some(c) = places.borrow_mut().cols.get_mut(l) { *c = b }, |_, _, _, _| {}).absolute().size_full().top_0().left_0())
                .flex()
                .flex_col()
                .pr(px(6.))
                .pb(px(4.))
                .rounded(theme.radius)
                .border_1()
                .relative()
                .pt(px(4.))
                .border_color(if editing_here { theme.border } else { gpui::transparent_black() })
                .hover(|s| s.border_color(theme.divider))
                .children(self.list_el(l, theme, cx))
                // Only while editing: at rest the columns take no room for it (clicking
                // below the last block adds one too).
                .when(self.editing.is_some(), |c| c.child(self.add_row(l, group, theme, cx)))
                .child(below)
                .children(remove);
            let col = match self.appeared {
                Some((al, None, e)) if al == l => slide_in(col, replay_id("col-in", e), &t, Edge::Right, px(8.), t.motion_slow).into_any_element(),
                _ => col.into_any_element(),
            };
            row = row.child(col);
        }
        // Add a column: a round button in the margin right of the columns, on hover.
        let add = (n < composite::MAX_COLUMNS).then(|| {
            div()
                .absolute()
                .top(px(4.))
                .right(px(-30.))
                .map(folio_ui::touch::hidden)
                .group_hover("composite", |s| s.visible())
                .child(
                    div()
                        .id("col-add")
                        .size(px(24.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(theme.radius_small)
                        .cursor_pointer()
                        .hover(|s| s.bg(theme.divider))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(|this, _, window, cx| this.add_column(window, cx)))
                        .child(Icon::new(IconName::Plus).size(theme.icon_size).color(theme.text_faint)),
                )
        });
        // The grips hang in the margin: the first column starts where the text of the page does, and the last one ends there.
        div().relative().w_full().child(div().flex().flex_col().ml(px(-21.)).mr(px(-7.)).child(row)).children(add).children(self.edge_layer(cx)).into_any_element()
    }

    /// The blocks, and the space under them (a press there goes on writing).
    fn render_document(&mut self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let below = div()
            .id("doc-below")
            .w_full()
            .h(px(self.below_h))
            .cursor_text()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    cx.stop_propagation();
                    this.click_below(0, window, cx);
                }),
            );
        // The grips hang in the margin, so the text lines up with the title above.
        div().w_full().flex().flex_col().child(div().ml(px(-20.)).flex().flex_col().children(self.list_el(0, theme, cx))).child(below).into_any_element()
    }

    /// Ctrl+Z / Ctrl+Y while the document is being written: its own history.
    fn step_history(&mut self, redo: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.lists.first_mut() else { return };
        let Some(a) = (if redo { d.redo() } else { d.undo() }) else { return };
        self.editing = None;
        self.after_edit(0, a.caret, window, cx);
    }

    fn render_template(&mut self, theme: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx).clone();
        let label = SharedString::from(Template { label: self.label.clone(), blocks: Vec::new(), extra: Map::new() }.shown_label().to_string());
        let count = self.lists.first().map(|d| d.blocks.len()).unwrap_or(0);
        let press = self.press_epoch;
        let still = t.reduce_motion;
        let button = div()
            .id("tpl-button")
            .h(px(32.))
            .px(px(12.))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .rounded(theme.radius)
            .bg(theme.accent_soft)
            .border_1()
            .border_color(theme.border)
            .cursor_pointer()
            .text_size(theme.body_size)
            .text_color(theme.text_strong)
            .hover(|s| s.bg(theme.divider))
            .active(|s| s.opacity(0.8))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|this, _, _, cx| this.press_template(cx)))
            .child(Icon::new(IconName::Layers).size(theme.icon_size).color(theme.link))
            .child(label)
            .with_animation(replay_id("tpl-press", press), anim(&t, t.motion_slow, t.ease_out), move |e, v| {
                // A short dip on press (none on first show or with reduced motion).
                if press == 0 || still { e } else { e.opacity(0.55 + 0.45 * v) }
            });
        let hint = div()
            .text_size(theme.small_size)
            .text_color(theme.text_faint)
            .child(SharedString::from(tr!("editor-blocks-comp-inserts", count = count as i64)));
        let edit_btn = Self::small_button(("tpl-edit", 0), if self.tpl_open { folio_i18n::tr_static!("editor-blocks-comp-done") } else { folio_i18n::tr_static!("editor-blocks-comp-edit") }, if self.tpl_open { IconName::Check } else { IconName::Pencil }, theme)
            .on_click(cx.listener(|this, _, window, cx| {
                let open = !this.tpl_open;
                this.set_tpl_open(open, window, cx);
            }));
        let top = div()
            .w_full()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(button)
            .child(hint)
            .child(div().flex_1())
            .child(if self.tpl_open { edit_btn.into_any_element() } else { div().map(folio_ui::touch::hidden).group_hover("composite", |s| s.visible()).child(edit_btn).into_any_element() });
        let mut root = div().w_full().flex().flex_col().gap(px(8.)).child(top);
        if self.tpl_open {
            let _ = window;
            let group = SharedString::from("tpl-list");
            let card = div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(8.))
                .p(px(12.))
                .rounded(theme.radius)
                .bg(theme.surface)
                .border_1()
                .border_color(theme.border)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(div().w(px(70.)).flex_none().text_size(theme.small_size).text_color(theme.text_muted).child(tr!("editor-blocks-comp-tpl-label")))
                        .child(div().flex_1().child(self.label_field.clone())),
                )
                .child(div().text_size(theme.small_size).text_color(theme.text_muted).child(tr!("editor-blocks-comp-tpl-inserts-these")))
                .child(div().group(group.clone()).w_full().flex().flex_col().children(self.list_el(0, theme, cx)).child(self.add_row(0, group, theme, cx)))
                .child(
                    div()
                        .text_size(theme.small_size)
                        .text_color(theme.text_faint)
                        .child(SharedString::from(tr!("editor-blocks-comp-tpl-copy-hint", copy = crate::wording::shortcut("Mod+C"), paste = crate::wording::shortcut("Mod+V")))),
                );
            root = root.child(slide_in(card, replay_id("tpl-card", self.epoch), &t, Edge::Top, px(6.), t.motion_base));
        }
        root.into_any_element()
    }

    fn render_menu(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let m = self.menu.as_ref()?;
        let (l, uid, at) = (m.list, m.uid, m.at);
        if !self.menu_presence.mounted() {
            self.menu = None;
            return None;
        }
        let d = self.lists.get(l)?;
        let b = &d.blocks[d.index_of(uid)?];
        let current = type_name(b).to_string();
        // (a picture is not made into anything else)
        let picture = current == "image";
        let mut menu = Menu::new();
        if !picture {
            menu = menu.entry(MenuLabel::new(tr!("editor-blocks-convert-to")));
        }
        for name in composite::COLUMN_KINDS.into_iter().filter(|_| !picture) {
            let (label, icon) = kind_choice(name);
            menu = menu.entry(
                MenuItem::new(label).icon(icon).checked(current == name).on_click({
                    let me = cx.entity().downgrade();
                    move |_, window, cx| {
                        me.update(cx, |v, cx| {
                            v.close_menu(cx);
                            v.set_kind(l, uid, name, window, cx);
                        })
                        .ok();
                    }
                }),
            );
        }
        if !picture {
            menu = menu.entry(MenuSeparator);
        }
        let me = cx.entity().downgrade();
        menu = menu.entry(MenuItem::new(tr!("editor-blocks-comp-delete-block")).icon(IconName::Trash2).danger(true).on_click(move |_, _, cx| {
            me.update(cx, |v, cx| {
                v.close_menu(cx);
                v.delete_inner(l, uid, cx);
            })
            .ok();
        }));
        let me = cx.entity().downgrade();
        floating_presence(at, menu, &self.menu_presence, move |_, cx| {
            me.update(cx, |v, cx| v.close_menu(cx)).ok();
        }, cx)
    }
}

impl Render for CompositeView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        crate::formula_view::note_scale(window.scale_factor());
        self.want_pictures(cx);
        let body = match self.mode {
            Mode::Columns => self.render_columns(&theme, window, cx),
            Mode::Template => self.render_template(&theme, window, cx),
            Mode::Document => self.render_document(&theme, cx),
        };
        let menu = self.render_menu(cx);
        let slash = self.render_slash(cx);
        // Equations inside asked for drawings: start them; the height changes when one arrives.
        if crate::formula_view::has_inline_work() {
            let me = cx.entity().downgrade();
            crate::formula_view::start_inline_jobs(window, cx, move |cx| {
                let _ = me.update(cx, |_, cx| {
                    cx.emit(CompositeEvent::Resized);
                    cx.notify();
                });
            });
        }
        div()
            .id("composite")
            .group("composite")
            .w_full()
            .my(px(4.))
            // (columns are part of the page: their letters are as big as its own)
            .when(self.mode != Mode::Columns, |d| d.text_size(theme.body_size))
            .line_height(theme.body_line_height())
            .text_color(theme.text)
            // Presses inside the block are the block's: the page must not start a selection or take focus.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .when(self.mode == Mode::Document, |d| {
                d.key_context(DOCUMENT_CONTEXT)
                    .on_action(cx.listener(|this, _: &crate::page::Undo, window, cx| this.step_history(false, window, cx)))
                    .on_action(cx.listener(|this, _: &crate::page::Redo, window, cx| this.step_history(true, window, cx)))
            })
            .child(body)
            .children(menu)
            .children(slash)
    }
}

// ------------------------------------------------------------------ the page side

impl PageView {
    /// Create, update and drop the views of the columns and template buttons of the page.
    pub(crate) fn refresh_composites(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let live: Vec<(u64, Mode, String)> = self
            .doc
            .blocks
            .iter()
            .filter_map(|b| match &b.kind {
                Kind::Other(n) if &**n == composite::COLUMNS => Some((b.uid, Mode::Columns, b.source.clone())),
                Kind::Other(n) if &**n == composite::TEMPLATE => Some((b.uid, Mode::Template, b.source.clone())),
                _ => None,
            })
            .collect();
        let locked = self.hdr.locked;
        let (writer, cache, auto) = (self.writer.clone(), self.ext.cache_dir.clone(), self.ext.remote_auto);
        self.ext.composites.retain(|u, (_, mode, _)| live.iter().any(|(lu, lm, _)| lu == u && lm == mode));
        for (uid, mode, src) in live {
            match self.ext.composites.get(&uid) {
                Some((v, _, _)) => {
                    let v = v.clone();
                    v.update(cx, |v, cx| {
                        v.set_source(&src, window, cx);
                        v.set_locked(locked, cx);
                        v.set_pictures(writer.clone(), cache.clone(), auto, cx);
                    });
                }
                None => {
                    let page = cx.entity().downgrade();
                    let v = cx.new(|cx| {
                        let mut v = CompositeView::new(mode, src, window, cx);
                        v.set_host(page, uid);
                        v.set_locked(locked, cx);
                        v.set_pictures(writer.clone(), cache.clone(), auto, cx);
                        v
                    });
                    let sub = cx.subscribe_in(&v, window, move |this, _, ev: &CompositeEvent, window, cx| this.on_composite_event(uid, ev, window, cx));
                    self.ext.composites.insert(uid, (v, mode, sub));
                }
            }
        }
    }

    /// Each frame: a composite still editing although its editor lost focus stops.
    pub(crate) fn sync_composite_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let stale: Vec<_> = self.ext.composites.values().filter(|(v, _, _)| v.read(cx).is_editing()).map(|(v, _, _)| v.clone()).collect();
        for v in stale {
            v.update(cx, |v, cx| v.sync_focus(window, cx));
        }
    }

    /// The view of block `uid`, for the row (see `kinds::row_ui`).
    pub(crate) fn composite_view(&self, uid: u64) -> Option<gpui::AnyView> {
        self.ext.composites.get(&uid).map(|(v, _, _)| v.clone().into())
    }

    /// The page was asked to edit composite block `uid` (undo / redo put the caret there): the view
    /// takes the caret back to its inner block. False when it has nowhere to put it.
    pub(crate) fn focus_composite(&mut self, uid: u64, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.refresh_composites(window, cx);
        let Some((v, _, _)) = self.ext.composites.get(&uid) else { return false };
        let v = v.clone();
        v.update(cx, |v, cx| v.restore_focus(window, cx))
    }

    /// A new columns block: the caret goes into its first column.
    pub(crate) fn composite_focus_first(&mut self, uid: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh_composites(window, cx);
        if let Some((v, _, _)) = self.ext.composites.get(&uid) {
            let v = v.clone();
            v.update(cx, |v, cx| v.focus_first(window, cx));
        }
    }

    fn on_composite_event(&mut self, uid: u64, ev: &CompositeEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            CompositeEvent::Write { json, typing } => {
                if self.hdr.locked {
                    // a locked page keeps what is stored: the view is put back as the document has it
                    self.locked_notice(cx);
                    cx.notify();
                    return;
                }
                let Some(ix) = self.doc.index_of(uid) else { return };
                let now = self.now_ms();
                if !typing {
                    self.doc.history.seal();
                }
                // A column that goes takes with it the blocks of the page it had.
                if self.doc.blocks[ix].source.contains("\"ref\"") {
                    let left = folio_core::columns::refs(json);
                    if folio_core::columns::refs(&self.doc.blocks[ix].source).iter().any(|r| !left.contains(r)) {
                        let json = json.clone();
                        self.structural_quiet(cx, |doc, now| doc.write_columns(ix, &json, now));
                        self.doc.history.seal();
                        return;
                    }
                }
                if self.doc.edit_text(ix, json, 0..0, 0..0, *typing, now) {
                    self.doc.blocks[ix].refresh();
                    self.remeasure_block(ix);
                    self.content_changed(cx);
                }
                if !typing {
                    self.doc.history.seal();
                }
            }
            CompositeEvent::Seal => self.doc.history.seal(),
            CompositeEvent::ReadOnly => self.locked_notice(cx),
            CompositeEvent::Follow { url, new_tab } => match crate::mention::target_of(url) {
                Some((id, block)) => self.open_link_target(id, block, *new_tab, cx),
                None => {
                    crate::follow::open_outside(url, cx);
                }
            },
            CompositeEvent::Resized => self.remeasure_uid(uid),
            CompositeEvent::Focused => {
                // Another block may have been edited, or blocks selected: that ends.
                if self.editing.is_some() || self.editing_title {
                    self.end_editing(None, cx);
                }
                self.sel_forget();
                cx.notify();
            }
            CompositeEvent::Done => {
                window.focus(&self.focus_handle, cx);
                cx.notify();
            }
            CompositeEvent::Insert(blocks) => {
                if blocks.is_empty() {
                    return;
                }
                let Some(ix) = self.doc.index_of(uid) else { return };
                let at = self.doc.subtree_end(ix);
                let depth = self.doc.blocks[ix].depth;
                let blocks = blocks.clone();
                self.structural(window, cx, move |doc, now| doc.insert_copies(at, 0, &blocks, depth, now).map(|(e, _)| e));
            }
            CompositeEvent::Enter { id, nav } => self.enter_column(uid, id, *nav, window, cx),
            CompositeEvent::Make { json, col, at, command } => self.make_in_column(crate::columns::Into { list: uid, col: *col, at: *at }, json, command, window, cx),
            CompositeEvent::Scatter(json) => {
                let Some(ix) = self.doc.index_of(uid) else { return };
                let json = json.clone();
                self.structural_quiet(cx, |doc, now| doc.scatter_columns(ix, json, now));
                self.refresh_composites(window, cx);
            }
            CompositeEvent::Leave { up, x } => {
                let Some(ix) = self.doc.index_of(uid) else { return };
                let all = self.neighbours(ix);
                let Ok(pos) = all.binary_search(&ix) else { return };
                let ok = |p: &usize| {
                    let k = &self.doc.blocks[all[*p]].kind;
                    k.is_editable() || matches!(k, Kind::Table) || crate::task_view::is_task(k)
                };
                let target = if *up { (0..pos).rev().find(ok) } else { (pos + 1..all.len()).find(ok) };
                let Some(t) = target else {
                    window.focus(&self.focus_handle, cx);
                    return;
                };
                let b = &self.doc.blocks[all[t]];
                let (tuid, len) = (b.uid, b.source.len());
                let sel = if *up && x.is_none() { len..len } else { 0..0 };
                self.start_editing(tuid, sel, false, true, window, cx);
                if let (Some(x), Some((editor, _))) = (x, self.editor.as_ref()) {
                    let x = *x;
                    let bottom = *up;
                    editor.update(cx, |e, cx| e.place_cursor_at(x, bottom, cx));
                }
            }
        }
    }
}

/// State of the composite blocks of a page (one field of `PageExt`).
pub type Composites = std::collections::HashMap<u64, (Entity<CompositeView>, Mode, Subscription)>;

// ------------------------------------------------------------------ helpers for the page

/// Text of a new columns block: two columns with an empty paragraph each.
pub fn new_columns_text() -> String {
    Columns::empty(&mut || composite::new_inner_id("col")).encode()
}

/// Height guess of the row (the list measures the real one once it is laid out).
pub fn shape(b: &DocBlock, m: &crate::heights::Metrics, gap2: f32) -> crate::heights::Shape {
    let line = m.body_line_height + 4.;
    let h = match &b.kind {
        Kind::Other(n) if &**n == composite::COLUMNS => {
            let c = Columns::load(&b.source, &mut String::new);
            let rows = c.columns.iter().map(|c| c.blocks.len()).max().unwrap_or(1) as f32;
            4. + rows * line + 12. + 8.
        }
        _ => 34.,
    };
    crate::heights::Shape::Fixed(gap2 + 8. + h)
}

pub(crate) use folio_interop::composite::inner_lines;

/// What copying the block puts on the clipboard as text: the inner blocks as Markdown, column
/// after column; a template's label and the blocks it inserts. `pad` indents every line.
pub fn copy_text(kind: &str, source: &str, pad: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    if kind == composite::COLUMNS {
        let c = Columns::load(source, &mut String::new);
        for col in &c.columns {
            out.push(inner_lines(&col.blocks).join("\n\n"));
        }
    } else {
        let t = Template::load(source);
        out.push(format!("[{}]", t.shown_label()));
        out.push(inner_lines(&t.blocks).join("\n\n"));
    }
    out.join("\n\n").split('\n').map(|l| if l.is_empty() { String::new() } else { format!("{pad}{l}") }).collect::<Vec<_>>().join("\n")
}

/// The block drawn without editing (the page history's preview).
pub fn read_only(kind: &str, source: &str, theme: &Theme) -> AnyElement {
    let col_el = |blocks: &[Block]| {
        let mut d = div().flex_1().min_w_0().flex().flex_col().gap(px(2.));
        for line in inner_lines(blocks) {
            let (el, _) = crate::blocks::inline_text(&line, theme);
            d = d.child(el);
        }
        d
    };
    if kind == composite::COLUMNS {
        let c = Columns::load(source, &mut String::new);
        let mut row = div().w_full().flex().gap(px(16.));
        for col in &c.columns {
            row = row.child(col_el(&col.blocks).pl(px(8.)).border_l_1().border_color(theme.divider));
        }
        return row.into_any_element();
    }
    let t = Template::load(source);
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .h(px(28.))
                        .px(px(10.))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .rounded(theme.radius)
                        .bg(theme.accent_soft)
                        .text_color(theme.text_strong)
                        .child(Icon::new(IconName::Layers).size(theme.icon_size).color(theme.link))
                        .child(SharedString::from(t.shown_label().to_string())),
                )
                .child(div().text_size(theme.small_size).text_color(theme.text_faint).child(tr!("editor-blocks-comp-tpl-button"))),
        )
        .child(col_el(&t.blocks).pl(px(12.)).border_l_1().border_color(theme.divider))
        .into_any_element()
}

/// A search snippet cut from a composite block's JSON (`…"type":"bullet","text":"Rápido y ligero"},{…`)
/// reduced to its texts, highlight marks kept. `None` when it does not look like one.
pub fn tidy_snippet(snippet: &str) -> Option<String> {
    let json_like = ["\"type\":\"", "\"id\":\"", "\"label\":\""].iter().any(|k| snippet.contains(k));
    if !json_like {
        return None;
    }
    let mut parts: Vec<String> = Vec::new();
    for key in ["\"label\":\"", "\"text\":\""] {
        let mut rest = snippet;
        while let Some(at) = rest.find(key) {
            rest = &rest[at + key.len()..];
            let (mut out, mut esc, mut end) = (String::new(), false, rest.len());
            for (i, c) in rest.char_indices() {
                match (esc, c) {
                    (true, 'n') => out.push(' '),
                    (true, c) => out.push(c),
                    (false, '\\') => {
                        esc = true;
                        continue;
                    }
                    (false, '"') => {
                        end = i;
                        break;
                    }
                    (false, c) => out.push(c),
                }
                esc = false;
            }
            rest = &rest[end..];
            let out = out.trim().trim_end_matches('…').trim().to_string();
            if !out.is_empty() {
                parts.push(out);
            }
        }
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snippets_lose_the_json() {
        let s = "…type\":\"bullet\",\"text\":\"Rápido y \u{E000}ligero\u{E001}**\"},{\"id\":\"col_c\",\"type\":\"bulle…";
        assert_eq!(tidy_snippet(s).as_deref(), Some("Rápido y \u{E000}ligero\u{E001}**"));
        assert_eq!(tidy_snippet("un párrafo normal"), None);
    }

    #[test]
    fn copy_as_text_reads_like_the_page() {
        let cols = r#"{"v":2,"columns":[{"blocks":[{"id":"a","type":"h2","text":"Pros"},{"id":"b","type":"bullet","text":"uno"}]},{"blocks":[{"id":"c","type":"todo","text":"hecho","checked":true}]}]}"#;
        let t = copy_text(composite::COLUMNS, cols, "");
        assert!(t.contains("Pros") && t.contains("uno") && t.contains("hecho") && !t.contains("\"v\""), "{t}");
        let tpl = r#"{"v":1,"label":"Acta","blocks":[{"id":"t","type":"paragraph","text":"Orden"}]}"#;
        let t = copy_text(composite::TEMPLATE, tpl, "  ");
        assert!(t.starts_with("  [Acta]") && t.contains("  Orden"), "{t}");
    }

    #[test]
    fn the_word_count_reads_inside_columns_and_templates() {
        let blk = |kind: &str, text: &str| Block { id: String::new(), kind: kind.into(), text: text.into(), depth: 0, checked: None, extra: Default::default() };
        let cols = r#"{"v":2,"columns":[{"blocks":[{"id":"a","type":"h2","text":"Pros y contras"}]},{"blocks":[{"id":"b","type":"bullet","text":"uno dos"},{"id":"c","type":"code","text":"no cuenta"}]}]}"#;
        let tpl = r#"{"v":1,"label":"Acta","blocks":[{"id":"t","type":"paragraph","text":"Orden del día"}]}"#;
        let blocks = prepare_blocks(vec![blk("paragraph", "Hola mundo"), blk("column_list", cols), blk("template_button", tpl)]);
        assert_eq!(crate::page::word_count(&blocks), 2 + 5 + 3);
    }

    #[test]
    fn pasted_blocks_fit_a_column() {
        let b = |k: &str| Block { id: "x".into(), kind: k.into(), text: "t".into(), depth: 2, checked: None, extra: Default::default() };
        let got = column_paste(&[b("paragraph"), b("toggle"), b("image"), b("kanban")]);
        assert_eq!(got.iter().map(|b| (b.kind.as_str(), b.depth)).collect::<Vec<_>>(), [("paragraph", 0), ("paragraph", 0), ("image", 0)]);
    }
}
