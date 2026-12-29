//! Multi-line, wrapping text field for editing one block in place, with a
//! Markdown "live preview": inline formatting is rendered while the markers
//! stay visible (dimmed), so every cursor offset maps 1:1 to the stored string.
//!
//! Adapted from GPUI's `examples/input.rs` (IME-capable) with soft wrapping via
//! `TextSystem::shape_text`. One editor entity serves the whole page and is
//! re-pointed at whichever block is being edited (`load`), so focus never
//! moves when the caret travels between blocks.
//!
//! The editor owns only text and selection. Anything that changes the block
//! structure (Enter, Backspace at the start, Tab, ...) is reported as an
//! [`EditorEvent`] and carried out by the page.

use std::cell::{Cell, RefCell};
use std::ops::Range;
use web_time::{Duration, Instant};

use gpui::{
    AnyElement, App, AvailableSpace, Bounds, ClipboardItem, Context, CursorStyle, ElementId,
    ElementInputHandler, Entity, EntityInputHandler, EventEmitter, FocusHandle, Focusable,
    FontStyle, FontWeight, GlobalElementId, Hsla, KeyBinding, LayoutId, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point, ScrollHandle, SharedString, Size,
    StrikethroughStyle, Style, TextRun, UTF16Selection, UnderlineStyle, Window, WrappedLine,
    actions, div, fill, point, prelude::*, px, relative, size,
};

use crate::code::{self, Tok, Token};
use crate::fold::Fold;
use crate::inline_math::{self, Look};
use crate::markup::{self, LinkSpan, Math, Parsed, Seg};
use crate::text;
use crate::theme::Theme;

actions!(
    folio_editor,
    [
        Backspace,
        Delete,
        Left,
        Right,
        Up,
        Down,
        SelectLeft,
        SelectHome,
        SelectEnd,
        SelectRight,
        SelectUp,
        SelectDown,
        WordLeft,
        WordRight,
        SelectWordLeft,
        SelectWordRight,
        DeleteWordLeft,
        DeleteWordRight,
        DeleteToHome,
        SelectAll,
        Home,
        End,
        Enter,
        Newline,
        Escape,
        Indent,
        Outdent,
        ToggleBold,
        ToggleItalic,
        ToggleCode,
        ToggleStrike,
        ToggleHighlight,
        ToggleInk,
        Copy,
        Cut,
        Paste,
        DuplicateBlock,
    ]
);

pub const CONTEXT: &str = "FolioEditor";

/// The colour the «Resaltar» button and Ctrl+Shift+H use: the last one picked (yellow at first).
static LAST_HIGHLIGHT: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

pub fn last_highlight() -> folio_core::Highlight {
    let i = LAST_HIGHLIGHT.load(std::sync::atomic::Ordering::Relaxed) as usize;
    folio_core::Highlight::ALL.get(i).copied().unwrap_or_default()
}

fn set_last_highlight(h: folio_core::Highlight) {
    let i = folio_core::Highlight::ALL.iter().position(|x| *x == h).unwrap_or(0);
    LAST_HIGHLIGHT.store(i as u8, std::sync::atomic::Ordering::Relaxed);
}

/// The colour the shortcut of the letters uses: the last one picked (red at first).
static LAST_INK: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(8);

pub fn last_ink() -> folio_core::Ink {
    let i = LAST_INK.load(std::sync::atomic::Ordering::Relaxed) as usize;
    folio_core::Ink::ALL.get(i).copied().unwrap_or(folio_core::Ink::Red)
}

fn set_last_ink(i: folio_core::Ink) {
    let at = folio_core::Ink::ALL.iter().position(|x| *x == i).unwrap_or(0);
    LAST_INK.store(at as u8, std::sync::atomic::Ordering::Relaxed);
}

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, Some(CONTEXT)),
        KeyBinding::new("delete", Delete, Some(CONTEXT)),
        KeyBinding::new("left", Left, Some(CONTEXT)),
        KeyBinding::new("right", Right, Some(CONTEXT)),
        KeyBinding::new("up", Up, Some(CONTEXT)),
        KeyBinding::new("down", Down, Some(CONTEXT)),
        KeyBinding::new("shift-left", SelectLeft, Some(CONTEXT)),
        KeyBinding::new("shift-right", SelectRight, Some(CONTEXT)),
        KeyBinding::new("shift-up", SelectUp, Some(CONTEXT)),
        KeyBinding::new("shift-down", SelectDown, Some(CONTEXT)),
        KeyBinding::new(if crate::keys::mac() { "alt-left" } else { "ctrl-left" }, WordLeft, Some(CONTEXT)),
        KeyBinding::new(if crate::keys::mac() { "alt-right" } else { "ctrl-right" }, WordRight, Some(CONTEXT)),
        KeyBinding::new(if crate::keys::mac() { "alt-shift-left" } else { "ctrl-shift-left" }, SelectWordLeft, Some(CONTEXT)),
        KeyBinding::new(if crate::keys::mac() { "alt-shift-right" } else { "ctrl-shift-right" }, SelectWordRight, Some(CONTEXT)),
        KeyBinding::new(if crate::keys::mac() { "alt-backspace" } else { "ctrl-backspace" }, DeleteWordLeft, Some(CONTEXT)),
        KeyBinding::new(if crate::keys::mac() { "alt-delete" } else { "ctrl-delete" }, DeleteWordRight, Some(CONTEXT)),
        KeyBinding::new(crate::keys::cmd!("a"), SelectAll, Some(CONTEXT)),
        KeyBinding::new("home", Home, Some(CONTEXT)),
        KeyBinding::new("end", End, Some(CONTEXT)),
        KeyBinding::new("shift-home", SelectHome, Some(CONTEXT)),
        KeyBinding::new("shift-end", SelectEnd, Some(CONTEXT)),
        KeyBinding::new("enter", Enter, Some(CONTEXT)),
        KeyBinding::new("shift-enter", Newline, Some(CONTEXT)),
        KeyBinding::new("escape", Escape, Some(CONTEXT)),
        KeyBinding::new("tab", Indent, Some(CONTEXT)),
        KeyBinding::new("shift-tab", Outdent, Some(CONTEXT)),
        KeyBinding::new(crate::keys::cmd!("c"), Copy, Some(CONTEXT)),
        KeyBinding::new(crate::keys::cmd!("x"), Cut, Some(CONTEXT)),
        KeyBinding::new(crate::keys::cmd!("v"), Paste, Some(CONTEXT)),
    ]);
    if crate::keys::mac() {
        cx.bind_keys([
            KeyBinding::new("cmd-left", Home, Some(CONTEXT)),
            KeyBinding::new("cmd-right", End, Some(CONTEXT)),
            KeyBinding::new("cmd-shift-left", SelectHome, Some(CONTEXT)),
            KeyBinding::new("cmd-shift-right", SelectEnd, Some(CONTEXT)),
            KeyBinding::new("cmd-backspace", DeleteToHome, Some(CONTEXT)),
        ]);
    }
}

/// Where the caret should go in a neighbouring block.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Nav {
    /// Up from the first visual line, at window x.
    Up(Pixels),
    /// Down from the last visual line, at window x.
    Down(Pixels),
    /// Left from offset 0.
    Left,
    /// Right from the end.
    Right,
}

pub enum EditorEvent {
    /// The text changed. `before` is the selection before the edit; `command`
    /// is true for edits that should be their own undo step (formatting
    /// toggles, paste, cut).
    Edited {
        before: Range<usize>,
        typed_space: bool,
        command: bool,
    },
    Enter,
    BackspaceAtStart,
    DeleteAtEnd,
    Nav(Nav),
    Indent {
        outdent: bool,
    },
    /// The user moved the caret (ends undo coalescing).
    Moved,
    Escape,
    Blurred,
    /// A key the page asked for with `set_menu_open` (slash menu navigation).
    MenuKey(MenuKey),
    /// Ctrl+V with a picture (and no text) on the clipboard.
    PasteImage { bytes: Vec<u8> },
    /// Ctrl+V with files copied from a folder.
    PasteFiles { paths: Vec<std::path::PathBuf> },
    /// Ctrl+D: duplicate the block being edited.
    DuplicateBlock,
    /// Ctrl+V of a bare URL in an empty block: the page offers what to make of it.
    PasteUrl { url: String },
    /// Ctrl+V of multi-line Markdown: the page inserts it as blocks.
    PasteMarkdown { text: String },
    /// Ctrl+V of several cells while in one of a table.
    PasteCells { grid: Vec<Vec<String>> },
    /// Ctrl+A with the whole text of the block already selected: select every block.
    SelectAllBlocks,
    /// Shift+Up / Shift+Down at the first / last line with the text selected up to the edge:
    /// leave the text and select blocks.
    SelectBlocks { up: bool },
    /// A drag that began in this text left it above or below (window position): the page
    /// carries on selecting whole blocks, as a drag from the margin does.
    DragOutOfText(Point<Pixels>),
    /// Ctrl+V with the blocks copied inside Folio on the clipboard.
    PasteBlocks,
    /// Ctrl+click on a folded link or page mention: its address, as written (cleaned).
    OpenLink { url: String },
    /// Space typed in an empty block whose host asked for it (`set_hint`): Quill's prompt bar instead of a space.
    QuillSpace,
    /// The editor is read-only (`set_read_only`) and something that would change the text was tried.
    ReadOnly,
}

/// Keys the editor hands to the page while a menu is open instead of acting on them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuKey {
    Up,
    Down,
    /// Enter or Tab.
    Accept,
    Close,
}

/// The editor is showing a code block: monospace, no Markdown, Enter keeps the
/// indentation, Tab indents, optional soft wrap, highlighted runs.
struct CodeMode {
    language: String,
    wrap: bool,
    tokens: Vec<Token>,
    /// Horizontal scroll of the container the editor sits in (no wrap only).
    scroll: Option<ScrollHandle>,
}

/// Cursor placement deferred until the new block has been laid out.
#[derive(Clone, Copy)]
struct PendingCursor {
    x: Pixels,
    bottom: bool,
}

/// Shaped text of the last paint, used for hit-testing and IME bounds. What is shaped is the
/// *display* text (the source without the folded parts of links, see `fold`): `lines`, `starts`
/// and the offsets inside them are display offsets; every method taking or returning a byte
/// offset speaks source offsets and maps through `fold`.
struct TextLayout {
    lines: Vec<WrappedLine>,
    /// Display offset where each hard line starts.
    starts: Vec<usize>,
    /// Y offset of each hard line relative to the element's top.
    tops: Vec<Pixels>,
    line_height: Pixels,
    bounds: Bounds<Pixels>,
    /// Length of the source text.
    text_len: usize,
    fold: Fold,
}

impl TextLayout {
    fn empty(line_height: Pixels, bounds: Bounds<Pixels>) -> Self {
        TextLayout {
            lines: Vec::new(),
            starts: Vec::new(),
            tops: Vec::new(),
            line_height,
            bounds,
            text_len: 0,
            fold: Fold::default(),
        }
    }

    fn hard_line_for_index(&self, index: usize) -> usize {
        match self.starts.binary_search(&index) {
            Ok(k) => k,
            Err(k) => k.saturating_sub(1),
        }
    }

    fn total_height(&self) -> Pixels {
        match (self.tops.last(), self.lines.last()) {
            (Some(top), Some(line)) => *top + line.size(self.line_height).height,
            _ => self.line_height,
        }
    }

    /// Position of the source offset `index`, relative to the element origin.
    fn position_for_index(&self, index: usize) -> Point<Pixels> {
        if self.lines.is_empty() {
            return point(Pixels::ZERO, Pixels::ZERO);
        }
        let index = self.fold.src_to_disp(index);
        let k = self.hard_line_for_index(index);
        let local = index.saturating_sub(self.starts[k]);
        let p = self.lines[k]
            .position_for_index(local, self.line_height)
            .unwrap_or_else(|| point(self.lines[k].width(), Pixels::ZERO));
        point(p.x, p.y + self.tops[k])
    }

    /// Closest source byte index for a point relative to the element origin. Next to a folded
    /// link this is one of its outer edges; inside its label, the spot in the label.
    fn index_for_point(&self, p: Point<Pixels>) -> usize {
        self.fold.disp_to_src(self.disp_index_for_point(p))
    }

    /// The hard line under `p` and `p.y` relative to its top.
    fn line_at(&self, p: Point<Pixels>) -> (usize, Pixels) {
        let mut k = 0;
        for (i, top) in self.tops.iter().enumerate() {
            if p.y >= *top {
                k = i;
            }
        }
        let line_h = self.lines[k].size(self.line_height).height;
        (k, (p.y - self.tops[k]).min(line_h - px(1.)))
    }

    fn disp_index_for_point(&self, p: Point<Pixels>) -> usize {
        let disp_len = self.fold.display_len(self.text_len);
        if p.y < Pixels::ZERO || self.lines.is_empty() {
            return 0;
        }
        let (k, local_y) = self.line_at(p);
        let line_h = self.lines[k].size(self.line_height).height;
        if p.y >= self.tops[k] + line_h && k + 1 == self.lines.len() {
            return disp_len;
        }
        let local = match self.lines[k].closest_index_for_position(point(p.x, local_y), self.line_height) {
            Ok(i) | Err(i) => i,
        };
        (self.starts[k] + local).min(disp_len)
    }

    /// The folded link or mention whose label is exactly under `p` (relative to the origin).
    fn link_at(&self, p: Point<Pixels>) -> Option<&LinkSpan> {
        if self.fold.is_empty() || p.y < Pixels::ZERO || self.lines.is_empty() {
            return None;
        }
        let (k, local_y) = self.line_at(p);
        match self.lines[k].index_for_position(point(p.x, local_y), self.line_height) {
            Ok(i) => self.fold.label_at(self.starts[k] + i),
            Err(_) => None,
        }
    }

    /// The source offset exactly under `p`: past the end of a line there is none.
    fn source_at(&self, p: Point<Pixels>) -> Option<usize> {
        if p.y < Pixels::ZERO || self.lines.is_empty() {
            return None;
        }
        let (k, local_y) = self.line_at(p);
        let i = self.lines[k].index_for_position(point(p.x, local_y), self.line_height).ok()?;
        Some(self.fold.disp_to_src(self.starts[k] + i))
    }

    /// The folded (drawn) formula exactly under `p` (relative to the origin), as a source range.
    fn math_at(&self, p: Point<Pixels>) -> Option<Range<usize>> {
        if self.fold.maths().next().is_none() || p.y < Pixels::ZERO || self.lines.is_empty() {
            return None;
        }
        let (k, local_y) = self.line_at(p);
        let i = self.lines[k].index_for_position(point(p.x, local_y), self.line_height).ok()?;
        let ix = self.fold.disp_to_src(self.starts[k] + i);
        self.fold.maths().find(|m| m.start <= ix && ix < m.end).cloned()
    }
}

pub struct TextEditor {
    focus_handle: FocusHandle,
    content: String,
    /// Segments of `content` for live preview; refreshed on every change.
    parsed: Parsed,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    layout: Option<TextLayout>,
    is_selecting: bool,
    pending: Option<PendingCursor>,
    /// Scroll the caret line into view at the next paint (keyboard moves, typing).
    reveal: bool,
    /// A menu is open: Up/Down/Enter/Tab/Escape go to the page as `EditorEvent::MenuKey`.
    menu_open: bool,
    /// Code block mode (see `set_code`); `None` for ordinary text.
    code: Option<CodeMode>,
    /// Ctrl+V rewrites URLs (links, the paste menu): off for the page title.
    smart_paste: bool,
    /// Enter breaks the line and Shift+Enter is what makes a block (Ajustes › Editor).
    enter_breaks: bool,
    /// It is the cell of a table: several cells pasted go each to its own.
    in_cell: bool,
    /// Faint text shown while the editor is empty (fields such as quick capture or a filter).
    placeholder: Option<SharedString>,
    /// The page's hint for the empty block being edited («…o espacio para Quill»); reset by `load`.
    hint: Option<SharedString>,
    /// Space in an empty text emits `QuillSpace` instead of typing (reset by `load`).
    quill_space: bool,
    /// A locked page: the text can be selected and copied, nothing changes it.
    read_only: bool,
    /// The text changed without a window at hand ([`TextEditor::set_remote`]): the system's text input is
    /// told at the next frame.
    input_stale: bool,
    /// Formulas whose source the caret opened or left lately (they fade), see [`MathAnim`].
    math_anim: RefCell<MathAnim>,
    /// How long those fades last (zero with «Reducir movimiento»), from the tokens of the last layout.
    motion: Cell<Duration>,
    /// Widths of the placeholders' glyphs in the editor's font, from the last layout.
    glyphs: Cell<inline_math::Widths>,
    _subs: Vec<gpui::Subscription>,
}

/// Which formulas show their source (the caret is in them) and which changed lately: a formula the
/// caret enters fades its source in; one it leaves fades its drawing in.
#[derive(Default)]
struct MathAnim {
    /// Start offsets of the formulas showing their source.
    open: Vec<usize>,
    /// (start offset, now folded, since when).
    changes: Vec<(usize, bool, Instant)>,
    /// A block was just loaded: what shows now shows without a fade.
    fresh: bool,
}

impl MathAnim {
    fn update(&mut self, open: Vec<usize>, folded: &[usize], dur: Duration) {
        let now = Instant::now();
        self.changes.retain(|c| now.duration_since(c.2) < dur);
        if !self.fresh && !dur.is_zero() {
            for &s in open.iter().filter(|s| !self.open.contains(s)) {
                self.changes.retain(|c| c.0 != s);
                self.changes.push((s, false, now));
            }
            for &s in self.open.iter().filter(|s| !open.contains(s) && folded.contains(s)) {
                self.changes.retain(|c| c.0 != s);
                self.changes.push((s, true, now));
            }
        }
        self.fresh = false;
        self.open = open;
    }

    /// How far the fade of the formula at `start` is (1: done).
    fn progress(&self, start: usize, folded: bool, dur: Duration) -> f32 {
        match self.changes.iter().find(|c| c.0 == start && c.1 == folded) {
            Some(c) if !dur.is_zero() => (c.2.elapsed().as_secs_f32() / dur.as_secs_f32()).clamp(0., 1.),
            _ => 1.,
        }
    }
}

impl EventEmitter<EditorEvent> for TextEditor {}

impl TextEditor {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle();
        let blur = cx.on_blur(&focus_handle, window, |_, _, cx| {
            cx.emit(EditorEvent::Blurred)
        });
        Self {
            focus_handle,
            content: String::new(),
            parsed: Parsed::default(),
            selected_range: 0..0,
            selection_reversed: false,
            marked_range: None,
            layout: None,
            is_selecting: false,
            pending: None,
            reveal: false,
            menu_open: false,
            code: None,
            smart_paste: true,
            enter_breaks: false,
            in_cell: false,
            placeholder: None,
            hint: None,
            quill_space: false,
            read_only: false,
            input_stale: false,
            math_anim: RefCell::new(MathAnim { fresh: true, ..Default::default() }),
            motion: Cell::new(Duration::ZERO),
            glyphs: Cell::new(inline_math::last_widths()),
            _subs: vec![blur],
        }
    }

    pub fn text(&self) -> &str {
        &self.content
    }

    /// Switch between ordinary text (`None`) and a code block of `language` (a picker id),
    /// wrapping long lines or not. `scroll` is the horizontal scroll state of the
    /// container (used to keep the caret in view when lines do not wrap).
    /// Call before `load` (which highlights); for a change while editing call `restyle` after it.
    /// Faint text shown while the editor is empty.
    pub fn set_placeholder(&mut self, text: impl Into<SharedString>) {
        self.placeholder = Some(text.into());
    }

    /// The hint of the block just loaded (shown while it is empty) and whether Space there opens Quill. Call
    /// after `load`, which clears both.
    pub fn set_hint(&mut self, hint: Option<SharedString>, quill_space: bool) {
        self.hint = hint;
        self.quill_space = quill_space;
    }

    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    pub fn set_read_only(&mut self, on: bool) {
        self.read_only = on;
    }

    pub fn set_in_cell(&mut self) {
        self.in_cell = true;
    }

    pub fn set_enter_breaks(&mut self, on: bool) {
        self.enter_breaks = on;
    }

    pub fn set_smart_paste(&mut self, on: bool) {
        self.smart_paste = on;
        self.enter_breaks = false;
        self.in_cell = false;
    }

    pub fn set_code(&mut self, mode: Option<(String, bool, Option<ScrollHandle>)>) {
        self.code = mode.map(|(language, wrap, scroll)| CodeMode { language, wrap, tokens: Vec::new(), scroll });
    }

    /// Re-highlight and repaint after `set_code` changed the language or the wrapping of the block being edited.
    pub fn restyle(&mut self, cx: &mut Context<Self>) {
        self.reparse();
        cx.notify();
    }

    /// Whether a code block is being edited.
    pub fn is_code(&self) -> bool {
        self.code.is_some()
    }

    /// Refresh what depends on the text: Markdown segments, or the highlighted runs of code.
    fn reparse(&mut self) {
        match self.code.as_mut() {
            Some(c) => {
                self.parsed = Parsed::default();
                c.tokens = code::highlight(&c.language, &self.content);
            }
            None => self.parsed = markup::parse(&self.content),
        }
    }

    /// While open, navigation keys are reported as `MenuKey` events.
    pub fn set_menu_open(&mut self, open: bool) {
        self.menu_open = open;
    }

    /// Where the selection starts and where the caret is.
    pub(crate) fn anchor_head(&self) -> (usize, usize) {
        if self.selection_reversed { (self.selected_range.end, self.selected_range.start) } else { (self.selected_range.start, self.selected_range.end) }
    }

    /// Like [`Self::caret_bounds`], for any place of the text.
    pub(crate) fn bounds_at(&self, at: usize) -> Option<Bounds<Pixels>> {
        let layout = self.valid_layout()?;
        let at = layout.position_for_index(text::clamp_char(&self.content, at.min(self.content.len())));
        Some(Bounds::new(layout.bounds.origin + at, size(px(1.5), layout.line_height)))
    }

    /// Window bounds of the caret line as of the last paint (menus anchor here).
    pub fn caret_bounds(&self) -> Option<Bounds<Pixels>> {
        let layout = self.layout.as_ref()?;
        let at = layout.position_for_index(self.cursor_offset());
        Some(Bounds::new(layout.bounds.origin + at, size(px(1.), layout.line_height)))
    }

    /// Window bounds of the selected text's first line (from the selection start to its end on that
    /// line, or to the line's right edge when it goes on), as of the last paint. None without a
    /// selection or while the mouse is still dragging it (the floating format bar waits for the release).
    pub fn selection_bounds(&self) -> Option<Bounds<Pixels>> {
        if self.selected_range.is_empty() || self.is_selecting {
            return None;
        }
        let layout = self.layout.as_ref()?;
        let s = layout.position_for_index(self.selected_range.start);
        let e = layout.position_for_index(self.selected_range.end);
        let o = layout.bounds.origin;
        let right = if e.y == s.y { e.x } else { layout.bounds.size.width };
        Some(Bounds::from_corners(o + s, o + point(right.max(s.x + px(1.)), s.y + layout.line_height)))
    }

    /// Which links are folded for the current selection: all but those with the caret, a selection
    /// end or the composition strictly inside. Block text only (not titles, not code).
    fn fold(&self) -> Fold {
        if !self.folds() || (self.parsed.links.is_empty() && self.parsed.maths.is_empty()) {
            return Fold::default();
        }
        let mut anchors = vec![self.selected_range.start, self.selected_range.end];
        if let Some(m) = &self.marked_range {
            anchors.extend([m.start, m.end]);
        }
        Fold::new(&self.parsed.links, &anchors).with_maths(&self.parsed.maths, &anchors)
    }

    /// Links and formulas fold in block text only (not titles, not code).
    fn folds(&self) -> bool {
        self.smart_paste && self.code.is_none()
    }

    fn display(&self) -> Display {
        let fold = self.fold();
        let mut text = fold.display_text(&self.content).into_owned();
        let mut segs = fold.display_segs(&self.parsed.segs);
        let mut maths = Vec::new();
        let mut animating = false;
        if self.folds() && !self.parsed.maths.is_empty() {
            let folded: Vec<usize> = fold.maths().map(|m| m.start).collect();
            let open: Vec<usize> = self.parsed.maths.iter().map(|m| m.start).filter(|s| !folded.contains(s)).collect();
            let dur = self.motion.get();
            let mut anim = self.math_anim.borrow_mut();
            anim.update(open, &folded, dur);
            for m in &self.parsed.maths {
                let d = fold.map_range(m);
                let src = &self.content[m.clone()];
                let look = if !folded.contains(&m.start) {
                    let p = anim.progress(m.start, false, dur);
                    animating |= p < 1.;
                    Math::Code((p * 255.).round() as u8)
                } else {
                    match inline_math::look(src) {
                        Look::Ready(w) => match inline_math::placeholder(src.len(), w, &self.glyphs.get()) {
                            Some(ph) if text.get(d.clone()).is_some() => {
                                text.replace_range(d.clone(), &ph);
                                let p = anim.progress(m.start, true, dur);
                                animating |= p < 1.;
                                maths.push((m.clone(), MathMark::Draw(src.to_string(), p)));
                                Math::Drawn
                            }
                            _ => Math::Code(255),
                        },
                        Look::Pending => {
                            maths.push((m.clone(), MathMark::Ask(src.to_string())));
                            Math::Pending
                        }
                        Look::Failed(msg) => {
                            maths.push((m.clone(), MathMark::Tip(msg)));
                            Math::Error
                        }
                    }
                };
                if let Some(s) = segs.iter_mut().find(|s| s.range == d) {
                    s.math = look;
                }
            }
        }
        Display {
            text,
            segs,
            marked: self.marked_range.as_ref().map(|r| fold.map_range(r)),
            fold,
            maths,
            animating,
        }
    }

    /// Wrap the selection in `\( … \)`, insert an empty formula or unwrap one (the ∑ button, `/`).
    pub fn toggle_math(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            cx.emit(EditorEvent::ReadOnly);
            return;
        }
        if self.code.is_some() {
            return;
        }
        let before = self.selected_range.clone();
        let (new_text, sel) = markup::toggle_math(&self.content, before.clone());
        self.content = new_text;
        self.selected_range = sel;
        self.selection_reversed = false;
        self.marked_range = None;
        self.changed(before, false, true, window, cx);
    }

    pub fn selection(&self) -> Range<usize> {
        self.selected_range.clone()
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.focus_handle, cx);
    }

    /// Point the editor at a different block's text.
    pub fn load(
        &mut self,
        text: String,
        sel: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.content = text;
        self.hint = None;
        self.quill_space = false;
        self.math_anim.borrow_mut().fresh = true;
        self.reparse();
        let a = text::snap_down(&self.content, sel.start.min(sel.end));
        let b = text::snap_down(&self.content, sel.start.max(sel.end));
        self.selected_range = a..b;
        self.selection_reversed = false;
        self.marked_range = None;
        self.layout = None;
        self.pending = None;
        self.is_selecting = false;
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    /// The text changed on another device: show it, with the caret, the selection and what is being
    /// composed where they were in it.
    pub fn set_remote(&mut self, new: &str, cx: &mut Context<Self>) {
        let edits = folio_store::merge::text_edits(&self.content, new);
        if edits.is_empty() {
            return;
        }
        let map = |r: &Range<usize>| {
            let a = folio_store::merge::map_offset(&edits, r.start, !r.is_empty());
            a..folio_store::merge::map_offset(&edits, r.end, false).max(a)
        };
        self.selected_range = map(&self.selected_range);
        self.marked_range = self.marked_range.as_ref().map(map).filter(|r| !r.is_empty());
        self.content = new.to_string();
        self.reparse();
        self.input_stale = true;
        cx.notify();
    }

    /// Scroll the caret line into view once the editor has been laid out.
    /// Done from inside the paint pass (`Window::request_autoscroll`), so it
    /// works for rows that were not measured yet and never moves a caret that
    /// is already visible.
    pub fn request_reveal(&mut self) {
        self.reveal = true;
    }

    /// Put the caret on the first/last visual line at window-x `x` once laid out.
    pub fn place_cursor_at(&mut self, x: Pixels, bottom: bool, cx: &mut Context<Self>) {
        self.pending = Some(PendingCursor { x, bottom });
        cx.notify();
    }

    /// A mouse press already happened on the read-only text: keep extending
    /// the selection while the button stays down.
    pub fn begin_drag(&mut self) {
        self.is_selecting = true;
    }

    pub fn end_drag(&mut self) {
        self.is_selecting = false;
    }

    fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
    }

    fn move_to(&mut self, offset: usize, window: &mut Window, cx: &mut Context<Self>) {
        let offset = text::clamp_char(&self.content, offset);
        self.selected_range = offset..offset;
        self.selection_reversed = false;
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn select_to(&mut self, offset: usize, window: &mut Window, cx: &mut Context<Self>) {
        let offset = text::clamp_char(&self.content, offset);
        if self.selection_reversed {
            self.selected_range.start = offset;
        } else {
            self.selected_range.end = offset;
        }
        if self.selected_range.end < self.selected_range.start {
            self.selection_reversed = !self.selection_reversed;
            self.selected_range = self.selected_range.end..self.selected_range.start;
        }
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn moved(&mut self, cx: &mut Context<Self>) {
        self.reveal = true;
        cx.emit(EditorEvent::Moved);
    }

    fn valid_layout(&self) -> Option<&TextLayout> {
        self.layout
            .as_ref()
            .filter(|l| l.text_len == self.content.len())
    }

    /// Index one visual row above (`dir = -1`) or below (`dir = 1`) the cursor.
    fn vertical_index(&self, dir: f32) -> usize {
        let cursor = self.cursor_offset();
        let Some(layout) = self.valid_layout() else {
            return cursor;
        };
        let p = layout.position_for_index(cursor);
        let y = p.y + layout.line_height * (0.5 + dir);
        if y < Pixels::ZERO {
            return 0;
        }
        text::snap_nearest(&self.content, layout.index_for_point(point(p.x, y)))
    }

    /// Whether moving vertically from the caret would leave the block, and the
    /// window x the caret is at.
    fn at_vertical_edge(&self, up: bool) -> (bool, Pixels) {
        let cursor = self.cursor_offset();
        let Some(layout) = self.valid_layout() else {
            // Not laid out yet: treat the text ends as the edges.
            let edge = if up { cursor == 0 } else { cursor == self.content.len() };
            return (edge, Pixels::ZERO);
        };
        let p = layout.position_for_index(cursor);
        let x = layout.bounds.origin.x + p.x;
        let edge = if up {
            p.y < layout.line_height
        } else {
            p.y + layout.line_height >= layout.total_height() - px(1.)
        };
        (edge, x)
    }

    fn left(&mut self, _: &Left, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let c = self.cursor_offset();
            if c == 0 {
                cx.emit(EditorEvent::Nav(Nav::Left));
                return;
            }
            // Just after a folded link: enter it at the end of its label (it unfolds).
            let to = match self.fold().ending_at(c) {
                Some(l) => l.close.start,
                None => text::prev_grapheme(&self.content, c),
            };
            self.move_to(to, window, cx);
        } else {
            self.move_to(self.selected_range.start, window, cx);
        }
        self.moved(cx);
    }

    fn right(&mut self, _: &Right, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let c = self.selected_range.end;
            if c >= self.content.len() {
                cx.emit(EditorEvent::Nav(Nav::Right));
                return;
            }
            // Just before a folded link: enter it at the start of its label (it unfolds).
            let to = match self.fold().starting_at(c) {
                Some(l) => l.open.end,
                None => text::next_grapheme(&self.content, c),
            };
            self.move_to(to, window, cx);
        } else {
            self.move_to(self.selected_range.end, window, cx);
        }
        self.moved(cx);
    }

    fn up(&mut self, _: &Up, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu_open {
            cx.emit(EditorEvent::MenuKey(MenuKey::Up));
            return;
        }
        let (edge, x) = self.at_vertical_edge(true);
        if edge {
            cx.emit(EditorEvent::Nav(Nav::Up(x)));
            return;
        }
        self.move_to(self.vertical_index(-1.), window, cx);
        self.moved(cx);
    }

    fn down(&mut self, _: &Down, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu_open {
            cx.emit(EditorEvent::MenuKey(MenuKey::Down));
            return;
        }
        let (edge, x) = self.at_vertical_edge(false);
        if edge {
            cx.emit(EditorEvent::Nav(Nav::Down(x)));
            return;
        }
        self.move_to(self.vertical_index(1.), window, cx);
        self.moved(cx);
    }

    fn select_left(&mut self, _: &SelectLeft, window: &mut Window, cx: &mut Context<Self>) {
        // A folded link is one unit: its whole source is selected, it stays folded.
        let head = self.cursor_offset();
        let to = match self.fold().ending_at(head) {
            Some(l) => l.full.start,
            None => text::prev_grapheme(&self.content, head),
        };
        self.select_to(to, window, cx);
        self.moved(cx);
    }

    fn select_right(&mut self, _: &SelectRight, window: &mut Window, cx: &mut Context<Self>) {
        let head = self.cursor_offset();
        let to = match self.fold().starting_at(head) {
            Some(l) => l.full.end,
            None => text::next_grapheme(&self.content, head),
        };
        self.select_to(to, window, cx);
        self.moved(cx);
    }

    fn select_up(&mut self, _: &SelectUp, window: &mut Window, cx: &mut Context<Self>) {
        let (edge, _) = self.at_vertical_edge(true);
        if edge && self.cursor_offset() == 0 && !self.menu_open && self.marked_range.is_none() {
            cx.emit(EditorEvent::SelectBlocks { up: true });
            return;
        }
        let to = if edge { 0 } else { self.vertical_index(-1.) };
        self.select_to(to, window, cx);
        self.moved(cx);
    }

    fn select_down(&mut self, _: &SelectDown, window: &mut Window, cx: &mut Context<Self>) {
        let (edge, _) = self.at_vertical_edge(false);
        if edge && self.cursor_offset() == self.content.len() && !self.menu_open && self.marked_range.is_none() {
            cx.emit(EditorEvent::SelectBlocks { up: false });
            return;
        }
        let to = if edge { self.content.len() } else { self.vertical_index(1.) };
        self.select_to(to, window, cx);
        self.moved(cx);
    }

    /// Where Ctrl+Left / Ctrl+Right go: a folded link counts as one word, so the caret never
    /// stops inside its hidden source.
    fn word_target(&self, left: bool) -> usize {
        let c = self.cursor_offset();
        let to = if left { text::word_left(&self.content, c) } else { text::word_right(&self.content, c) };
        self.fold().snap_out(to, if left { -1 } else { 1 })
    }

    fn word_left(&mut self, _: &WordLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.word_target(true), window, cx);
        self.moved(cx);
    }

    fn word_right(&mut self, _: &WordRight, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.word_target(false), window, cx);
        self.moved(cx);
    }

    fn select_word_left(&mut self, _: &SelectWordLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.word_target(true), window, cx);
        self.moved(cx);
    }

    fn select_word_right(
        &mut self,
        _: &SelectWordRight,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_to(self.word_target(false), window, cx);
        self.moved(cx);
    }

    /// Delete from the caret to `to`. With a selection, at an edge of the block or next to a folded link, what the plain
    /// key does.
    fn delete_until(&mut self, to: usize, left: bool, window: &mut Window, cx: &mut Context<Self>) {
        let c = self.cursor_offset();
        let link = if left { self.fold().ending_at(c).is_some() } else { self.fold().starting_at(c).is_some() };
        if self.selected_range.is_empty() && !self.read_only && to != c && !link {
            self.select_to(to, window, cx);
        }
        if left { self.backspace(&Backspace, window, cx) } else { self.delete(&Delete, window, cx) }
    }

    fn delete_word_left(&mut self, _: &DeleteWordLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.delete_until(self.word_target(true), true, window, cx);
    }

    fn delete_word_right(&mut self, _: &DeleteWordRight, window: &mut Window, cx: &mut Context<Self>) {
        self.delete_until(self.word_target(false), false, window, cx);
    }

    fn delete_to_home(&mut self, _: &DeleteToHome, window: &mut Window, cx: &mut Context<Self>) {
        let to = self.fold().snap_out(text::line_start(&self.content, self.cursor_offset()), -1);
        self.delete_until(to, true, window, cx);
    }

    fn select_all(&mut self, _: &SelectAll, window: &mut Window, cx: &mut Context<Self>) {
        // Ctrl+A twice: the first selects the text of the block, the second every block.
        if self.selected_range == (0..self.content.len()) && !self.menu_open && self.marked_range.is_none() {
            cx.emit(EditorEvent::SelectAllBlocks);
            return;
        }
        self.move_to(0, window, cx);
        self.select_to(self.content.len(), window, cx);
        self.moved(cx);
    }

    fn home(&mut self, _: &Home, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(text::line_start(&self.content, self.cursor_offset()), window, cx);
        self.moved(cx);
    }

    fn end(&mut self, _: &End, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(text::line_end(&self.content, self.cursor_offset()), window, cx);
        self.moved(cx);
    }

    fn select_home(&mut self, _: &SelectHome, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(text::line_start(&self.content, self.cursor_offset()), window, cx);
        self.moved(cx);
    }

    fn select_end(&mut self, _: &SelectEnd, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(text::line_end(&self.content, self.cursor_offset()), window, cx);
        self.moved(cx);
    }

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            cx.emit(EditorEvent::ReadOnly);
            return;
        }
        if self.selected_range.is_empty() {
            let c = self.cursor_offset();
            if c == 0 {
                cx.emit(EditorEvent::BackspaceAtStart);
                return;
            }
            // Just after a folded link: the first Backspace selects the whole link (still folded,
            // highlighted); the next one deletes it. Nothing hidden is deleted by surprise.
            if let Some(l) = self.fold().ending_at(c) {
                self.select_range(l.full.clone(), window, cx);
                self.moved(cx);
                return;
            }
            self.select_to(text::prev_grapheme(&self.content, c), window, cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn select_range(&mut self, r: Range<usize>, window: &mut Window, cx: &mut Context<Self>) {
        self.selected_range = r;
        self.selection_reversed = false;
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            cx.emit(EditorEvent::ReadOnly);
            return;
        }
        if self.selected_range.is_empty() {
            let c = self.cursor_offset();
            if c >= self.content.len() {
                cx.emit(EditorEvent::DeleteAtEnd);
                return;
            }
            if let Some(l) = self.fold().starting_at(c) {
                self.select_range(l.full.clone(), window, cx);
                self.moved(cx);
                return;
            }
            self.select_to(text::next_grapheme(&self.content, c), window, cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn enter(&mut self, _: &Enter, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            cx.emit(EditorEvent::ReadOnly);
            return;
        }
        if self.marked_range.is_some() {
            return;
        }
        if self.code.is_some() {
            self.code_newline(window, cx);
            return;
        }
        if self.menu_open {
            cx.emit(EditorEvent::MenuKey(MenuKey::Accept));
            return;
        }
        if self.enter_breaks {
            self.replace_text_in_range(None, "\n", window, cx);
            return;
        }
        cx.emit(EditorEvent::Enter);
    }

    fn newline(&mut self, _: &Newline, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            cx.emit(EditorEvent::ReadOnly);
            return;
        }
        if self.code.is_some() {
            self.code_newline(window, cx);
            return;
        }
        if self.enter_breaks {
            cx.emit(EditorEvent::Enter);
            return;
        }
        self.replace_text_in_range(None, "\n", window, cx);
    }

    /// Enter in a code block: a new line that keeps the indentation of this one.
    fn code_newline(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let at = self.selected_range.start;
        let ins = code::newline_with_indent(&self.content, at);
        self.replace(None, &ins, true, false, window, cx);
    }

    /// Tab / Shift+Tab in a code block.
    fn code_indent(&mut self, outdent: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            cx.emit(EditorEvent::ReadOnly);
            return;
        }
        let before = self.selected_range.clone();
        let Some((new_text, sel)) = code::indent_selection(&self.content, before.clone(), outdent) else { return };
        self.content = new_text;
        self.selected_range = sel;
        self.selection_reversed = false;
        self.marked_range = None;
        self.changed(before, false, true, window, cx);
    }

    fn escape(&mut self, _: &Escape, _: &mut Window, cx: &mut Context<Self>) {
        if self.menu_open {
            cx.emit(EditorEvent::MenuKey(MenuKey::Close));
            return;
        }
        cx.emit(EditorEvent::Escape);
    }

    fn indent(&mut self, _: &Indent, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            cx.emit(EditorEvent::ReadOnly);
            return;
        }
        if self.code.is_some() {
            self.code_indent(false, window, cx);
            return;
        }
        if self.menu_open {
            cx.emit(EditorEvent::MenuKey(MenuKey::Accept));
            return;
        }
        cx.emit(EditorEvent::Indent { outdent: false });
    }

    fn outdent(&mut self, _: &Outdent, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            cx.emit(EditorEvent::ReadOnly);
            return;
        }
        if self.code.is_some() {
            self.code_indent(true, window, cx);
            return;
        }
        cx.emit(EditorEvent::Indent { outdent: true });
    }

    /// Toggle an inline marker (**, *, `  `, ~~, ==) around the selection (the toolbar and the shortcuts).
    pub fn toggle(&mut self, marker: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            cx.emit(EditorEvent::ReadOnly);
            return;
        }
        if self.code.is_some() {
            return;
        }
        let before = self.selected_range.clone();
        let (new_text, sel) = markup::toggle_marker(&self.content, before.clone(), marker);
        self.content = new_text;
        self.selected_range = sel;
        self.selection_reversed = false;
        self.marked_range = None;
        self.changed(before, false, true, window, cx);
    }

    /// Turn the selection into a Markdown link [text](https://) and select the address
    /// (an empty selection inserts a placeholder text).
    pub fn insert_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            cx.emit(EditorEvent::ReadOnly);
            return;
        }
        if self.code.is_some() {
            return;
        }
        let before = self.selected_range.clone();
        let label = if before.is_empty() { "texto".to_string() } else { self.content[before.clone()].to_string() };
        let url = "https://";
        let head = format!("[{label}](");
        let url_start = before.start + head.len();
        let new_text = format!("{}{head}{url}){}", &self.content[..before.start], &self.content[before.end..]);
        self.content = new_text;
        self.selected_range = url_start..url_start + url.len();
        self.selection_reversed = false;
        self.marked_range = None;
        self.changed(before, false, true, window, cx);
    }

    fn toggle_bold(&mut self, _: &ToggleBold, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle("**", window, cx);
    }

    fn toggle_italic(&mut self, _: &ToggleItalic, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle("*", window, cx);
    }

    fn toggle_code(&mut self, _: &ToggleCode, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle("`", window, cx);
    }

    fn toggle_strike(&mut self, _: &ToggleStrike, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle("~~", window, cx);
    }

    fn toggle_highlight(&mut self, _: &ToggleHighlight, window: &mut Window, cx: &mut Context<Self>) {
        self.highlight(markup::HighlightOp::Toggle(last_highlight()), window, cx);
    }

    fn toggle_ink(&mut self, _: &ToggleInk, window: &mut Window, cx: &mut Context<Self>) {
        self.ink(markup::InkOp::Toggle(last_ink()), window, cx);
    }

    /// Highlight, recolour or un-highlight the selection (the «Resaltar» button, its colours and the
    /// shortcut). A colour used becomes the button's colour.
    pub fn highlight(&mut self, op: markup::HighlightOp, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            cx.emit(EditorEvent::ReadOnly);
            return;
        }
        if self.code.is_some() {
            return;
        }
        if let markup::HighlightOp::Set(h) | markup::HighlightOp::Toggle(h) = op {
            set_last_highlight(h);
        }
        let done = folio_core::paint(&self.content, self.selected_range.clone(), op);
        self.painted(done, window, cx);
    }

    /// The same for the colour of the letters.
    pub fn ink(&mut self, op: markup::InkOp, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            cx.emit(EditorEvent::ReadOnly);
            return;
        }
        if self.code.is_some() {
            return;
        }
        if let markup::InkOp::Set(i) | markup::InkOp::Toggle(i) = op {
            set_last_ink(i);
        }
        let done = folio_core::paint(&self.content, self.selected_range.clone(), op);
        self.painted(done, window, cx);
    }

    fn painted(&mut self, (new_text, sel): (String, Range<usize>), window: &mut Window, cx: &mut Context<Self>) {
        let before = self.selected_range.clone();
        if new_text == self.content {
            return;
        }
        self.content = new_text;
        self.selected_range = sel;
        self.selection_reversed = false;
        self.marked_range = None;
        self.changed(before, false, true, window, cx);
    }

    /// The colour of the highlight the selection is in.
    pub fn highlight_here(&self) -> Option<folio_core::Highlight> {
        folio_core::paint_at(&self.content, self.selected_range.clone())
    }

    /// The colour of the letters the selection is in.
    pub fn ink_here(&self) -> Option<folio_core::Ink> {
        folio_core::paint_at(&self.content, self.selected_range.clone())
    }

    fn duplicate_block(&mut self, _: &DuplicateBlock, _: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            cx.emit(EditorEvent::ReadOnly);
            return;
        }
        cx.emit(EditorEvent::DuplicateBlock);
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            let item = ClipboardItem::new_string(self.content[self.selected_range.clone()].to_string());
            crate::selection::port(cx).write(item, cx);
        }
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            cx.emit(EditorEvent::ReadOnly);
            return;
        }
        if !self.selected_range.is_empty() {
            let item = ClipboardItem::new_string(self.content[self.selected_range.clone()].to_string());
            crate::selection::port(cx).write(item, cx);
            self.replace(None, "", false, true, window, cx);
        }
    }

    /// Insert `text` at the caret (replacing the selection) as if it had been typed.
    pub fn insert_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.replace(None, text, true, false, window, cx);
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            cx.emit(EditorEvent::ReadOnly);
            return;
        }
        let Some(item) = crate::selection::port(cx).read(cx) else { return };
        if self.smart_paste && self.code.is_none() {
            let paths: Vec<_> = item.entries().iter().filter_map(|e| if let gpui::ClipboardEntry::ExternalPaths(p) = e { Some(p.paths().to_vec()) } else { None }).flatten().collect();
            if !paths.is_empty() {
                cx.emit(EditorEvent::PasteFiles { paths });
                return;
            }
        }
        if let Some(text) = item.text() {
            let text = text.replace("\r\n", "\n");
            if self.in_cell && let Some(grid) = folio_core::table::grid_of(&text) {
                cx.emit(EditorEvent::PasteCells { grid });
                return;
            }
            // Blocks copied inside Folio come back as blocks, not as their Markdown text.
            if self.smart_paste && self.code.is_none() && crate::selection::is_block_clip(cx, &text) {
                cx.emit(EditorEvent::PasteBlocks);
                return;
            }
            if self.smart_paste && self.code.is_none() {
                let last = cx.try_global::<crate::page_ext::LastBlockLink>().map(|l| (l.uri.clone(), l.label.clone()));
                if let Some(md) = crate::paste::block_link_markdown(&text, last.as_ref().map(|(u, l)| (u.as_str(), l.as_str()))) {
                    self.replace(None, &md, false, true, window, cx);
                    return;
                }
            }
            if self.smart_paste && self.code.is_none() && crate::paste::looks_like_markdown(&text) {
                cx.emit(EditorEvent::PasteMarkdown { text });
                return;
            }
            match crate::paste::plan(&text, &self.content, self.selected_range.clone(), self.code.is_some() || !self.smart_paste) {
                crate::paste::Plan::WrapSelection(md) => self.replace(None, &md, false, true, window, cx),
                crate::paste::Plan::Offer(url) => cx.emit(EditorEvent::PasteUrl { url }),
                crate::paste::Plan::Plain => self.replace(None, &text, false, true, window, cx),
            }
            return;
        }
        for entry in item.entries() {
            if let gpui::ClipboardEntry::Image(img) = entry {
                cx.emit(EditorEvent::PasteImage { bytes: img.bytes().to_vec() });
                return;
            }
        }
    }

    fn index_for_mouse(&self, position: Point<Pixels>) -> usize {
        match self.valid_layout() {
            Some(l) => text::snap_nearest(&self.content, l.index_for_point(position - l.bounds.origin)),
            None => self.content.len(),
        }
    }

    /// The address under the pointer: of a folded link, of one open to be edited (the caret is in it) or of one written as it is.
    fn link_under(&self, at: Point<Pixels>) -> Option<String> {
        if self.code.is_some() {
            return None;
        }
        let l = self.valid_layout()?;
        let at = at - l.bounds.origin;
        let raw = match l.link_at(at) {
            Some(s) => s.url.clone(),
            None => {
                let ix = l.source_at(at)?;
                match self.parsed.links.iter().find(|s| s.full.contains(&ix)) {
                    Some(s) => s.url.clone(),
                    None => return crate::follow::bare(&self.content, ix),
                }
            }
        };
        self.content.get(raw).map(markup::link_target)
    }

    fn on_mouse_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        crate::fingers::keyboard(window);
        cx.stop_propagation();
        // GPUI focuses a `track_focus` element from a bubble listener registered before this one,
        // and bubble listeners run last-registered first: stopping propagation here skips it.
        // Hosts that swap an editor in (the page) focus it themselves; plain fields rely on this.
        if !self.focus_handle.is_focused(window) {
            window.focus(&self.focus_handle, cx);
        }
        // Ctrl+click on a folded link or mention opens it instead of placing the caret.
        if ev.click_count <= 1
            && (ev.modifiers.control || ev.modifiers.platform)
            && let Some(url) = self.link_under(ev.position)
        {
            cx.emit(EditorEvent::OpenLink { url });
            return;
        }
        let mut ix = self.index_for_mouse(ev.position);
        // A click on a drawn formula opens it for editing (the caret goes in after `\(`).
        if ev.click_count <= 1
            && !ev.modifiers.shift
            && let Some(m) = self.valid_layout().and_then(|l| l.math_at(ev.position - l.bounds.origin))
        {
            ix = m.start + 2;
        }
        match ev.click_count {
            // A finger that was held and moves: the word it was on, and from there.
            0 | 1 if folio_ui::touch::lifted() => {
                self.is_selecting = true;
                self.select_range(text::word_range(&self.content, ix), window, cx);
            }
            0 | 1 => {
                self.is_selecting = true;
                if ev.modifiers.shift {
                    self.select_to(ix, window, cx);
                } else {
                    self.move_to(ix, window, cx);
                }
            }
            2 => {
                self.is_selecting = false;
                let r = text::word_range(&self.content, ix);
                self.selected_range = r;
                self.selection_reversed = false;
                window.notify_text_selection_changed(&self.focus_handle);
                cx.notify();
            }
            _ => {
                self.is_selecting = false;
                self.selected_range = 0..self.content.len();
                self.selection_reversed = false;
                window.notify_text_selection_changed(&self.focus_handle);
                cx.notify();
            }
        }
        self.moved(cx);
        // A click puts the caret where the pointer is: never scroll for it.
        self.reveal = false;
    }

    fn on_mouse_up(&mut self, ev: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.is_selecting) && folio_ui::touch::lifted() && !self.selected_range.is_empty() {
            self.open_menu(ev.position, cx);
        }
    }

    /// The right button, or a finger held: the menu, over the word there if nothing was selected.
    fn on_right_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        window.focus(&self.focus_handle, cx);
        let ix = self.index_for_mouse(ev.position);
        if self.selected_range.is_empty() || !(self.selected_range.start..=self.selected_range.end).contains(&ix) {
            self.select_range(text::word_range(&self.content, ix), window, cx);
        }
        self.open_menu(ev.position, cx);
    }

    fn open_menu(&self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let can = crate::text_menu::Can { selected: !self.selected_range.is_empty(), write: !self.read_only, all: !self.content.is_empty() };
        crate::text_menu::open(at, can, cx);
    }

    /// Text changed: refresh the preview and tell the page.
    fn changed(
        &mut self,
        before: Range<usize>,
        typed_space: bool,
        command: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.reparse();
        self.reveal = true;
        window.notify_text_input_changed(&self.focus_handle);
        cx.emit(EditorEvent::Edited {
            before,
            typed_space,
            command,
        });
        cx.notify();
    }

    /// Replace `range` (default: marked text, else the selection) by `new_text`.
    fn replace(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        typed: bool,
        command: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            cx.emit(EditorEvent::ReadOnly);
            return;
        }
        let before = self.selected_range.clone();
        let explicit = range_utf16.is_some();
        let was_composing = self.marked_range.is_some();
        let range = range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());
        let range = text::clamp_char(&self.content, range.start)
            ..text::clamp_char(&self.content, range.end.max(range.start));
        if typed && new_text == " " && !explicit && !was_composing && self.quill_space && self.content.is_empty() && self.code.is_none() {
            cx.emit(EditorEvent::QuillSpace);
            return;
        }
        self.content.replace_range(range.clone(), new_text);
        let c = range.start + new_text.len();
        self.selected_range = c..c;
        self.selection_reversed = false;
        self.marked_range = None;
        let typed_space = typed && new_text == " " && !explicit && !was_composing;
        self.changed(before, typed_space, command, window, cx);
    }

    fn range_to_utf16(&self, r: &Range<usize>) -> Range<usize> {
        text::offset_to_utf16(&self.content, r.start)..text::offset_to_utf16(&self.content, r.end)
    }

    fn range_from_utf16(&self, r: &Range<usize>) -> Range<usize> {
        text::offset_from_utf16(&self.content, r.start)..text::offset_from_utf16(&self.content, r.end)
    }
}

impl EntityInputHandler for TextEditor {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        actual_range.replace(self.range_to_utf16(&range));
        self.content.get(range).map(str::to_string)
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selected_range),
            reversed: self.selection_reversed,
        })
    }

    fn set_selected_text_range(
        &mut self,
        range_utf16: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let r = self.range_from_utf16(&range_utf16);
        self.selected_range = text::clamp_char(&self.content, r.start)
            ..text::clamp_char(&self.content, r.end.max(r.start));
        self.selection_reversed = false;
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.content.encode_utf16().count())
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked_range.as_ref().map(|r| self.range_to_utf16(r))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.marked_range = None;
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.replace(range_utf16, new_text, true, false, window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            cx.emit(EditorEvent::ReadOnly);
            return;
        }
        let before = self.selected_range.clone();
        let range = range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());
        let range = text::clamp_char(&self.content, range.start)
            ..text::clamp_char(&self.content, range.end.max(range.start));
        self.content.replace_range(range.clone(), new_text);
        self.marked_range =
            (!new_text.is_empty()).then(|| range.start..range.start + new_text.len());
        // The preview parse must see the new text before offsets are mapped.
        let start16 = text::offset_to_utf16(&self.content, range.start);
        let len16 = new_text.encode_utf16().count();
        self.selected_range = new_selected_range_utf16
            .map(|sel| {
                let r = self.range_from_utf16(
                    &(start16 + sel.start.min(len16)..start16 + sel.end.min(len16)),
                );
                r.start..r.end.max(r.start)
            })
            .unwrap_or_else(|| {
                let c = range.start + new_text.len();
                c..c
            });
        self.selection_reversed = false;
        self.changed(before, false, false, window, cx);
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        _bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let layout = self.valid_layout()?;
        let range = self.range_from_utf16(&range_utf16);
        let start = layout.position_for_index(range.start);
        let end = layout.position_for_index(range.end);
        let origin = layout.bounds.origin;
        let end_x = if end.y == start.y { end.x } else { start.x + px(1.) };
        Some(Bounds::from_corners(
            origin + start,
            origin + point(end_x.max(start.x + px(1.)), start.y + layout.line_height),
        ))
    }

    fn character_index_for_point(
        &mut self,
        p: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let layout = self.valid_layout()?;
        let ix = text::snap_nearest(&self.content, layout.index_for_point(p - layout.bounds.origin));
        Some(text::offset_to_utf16(&self.content, ix))
    }
}

impl Focusable for TextEditor {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for TextEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.input_stale) {
            window.notify_text_input_changed(&self.focus_handle);
        }
        let theme = cx.global::<Theme>();
        div()
            .key_context(CONTEXT)
            .track_focus(&self.focus_handle)
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_up))
            .on_action(cx.listener(Self::select_down))
            .on_action(cx.listener(Self::word_left))
            .on_action(cx.listener(Self::word_right))
            .on_action(cx.listener(Self::select_word_left))
            .on_action(cx.listener(Self::select_word_right))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::delete_word_left))
            .on_action(cx.listener(Self::delete_word_right))
            .on_action(cx.listener(Self::delete_to_home))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::select_home))
            .on_action(cx.listener(Self::select_end))
            .on_action(cx.listener(Self::enter))
            .on_action(cx.listener(Self::newline))
            .on_action(cx.listener(Self::escape))
            .on_action(cx.listener(Self::indent))
            .on_action(cx.listener(Self::outdent))
            .on_action(cx.listener(Self::toggle_bold))
            .on_action(cx.listener(Self::toggle_italic))
            .on_action(cx.listener(Self::toggle_code))
            .on_action(cx.listener(Self::toggle_strike))
            .on_action(cx.listener(Self::toggle_highlight))
            .on_action(cx.listener(Self::toggle_ink))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::duplicate_block))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::on_right_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .map(|d| match &self.code {
                // Code: the block draws the frame; the text is monospace and may be wider than the block.
                Some(c) => d
                    .font_family(theme.mono.clone())
                    .text_size(theme.code_size)
                    .line_height(theme.code_size * 1.5)
                    .when(!c.wrap, |d| d.flex().flex_none().min_w_full())
                    .when(c.wrap, |d| d.w_full()),
                // 8px wider than its container on each side, with 8px padding, so the
                // text wraps exactly like the read-only text it replaces.
                None => d.mx(px(-8.)).px(px(8.)).rounded(theme.radius_small).bg(theme.editor_bg),
            })
            // Under the text layer, so the caret is painted over it.
            .when_some(self.placeholder.clone().or_else(|| self.hint.clone()).filter(|_| self.content.is_empty() && self.marked_range.is_none()), |d, p| {
                let inset = if self.code.is_some() { px(0.) } else { px(8.) };
                d.relative().child(
                    div()
                        .absolute()
                        .top_0()
                        .left(inset)
                        .right(inset)
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .text_color(theme.text_faint)
                        .child(p),
                )
            })
            .child(EditorElement {
                editor: cx.entity(),
            })
    }
}

/// What is shaped for the editor's current state: the display text (links folded), its
/// segments and composition range in display offsets, and the fold that produced them.
struct Display {
    fold: Fold,
    text: String,
    segs: Vec<Seg>,
    marked: Option<Range<usize>>,
    /// Folded formulas (source ranges) and what goes over them.
    maths: Vec<(Range<usize>, MathMark)>,
    /// A formula is fading: draw again next frame.
    animating: bool,
}

/// What goes over a folded formula of the block being edited.
enum MathMark {
    /// Its drawing (source), with this opacity.
    Draw(String, f32),
    /// Its source shows: ask for its drawing (source).
    Ask(String),
    /// It does not draw: the message.
    Tip(SharedString),
}

/// Everything needed to turn the preview segments into `TextRun`s.
#[derive(Clone)]
struct RunStyle {
    font: gpui::Font,
    color: Hsla,
    marker: Hsla,
    link: Hsla,
    code_bg: Hsla,
    /// Highlight colours, in `Highlight::ALL` order.
    marks: [Hsla; 9],
    /// Letter colours, in `Ink::ALL` order.
    inks: [Hsla; 9],
    /// The wavy line under a formula that does not draw.
    error: Hsla,
    mono: SharedString,
    /// Colour of each highlighted code run, indexed by `Tok as usize`.
    tok_colors: [Hsla; 7],
}

impl RunStyle {
    fn new(window: &Window, theme: &Theme) -> Self {
        let style = window.text_style();
        Self {
            font: style.font(),
            color: style.color,
            marker: theme.marker,
            link: theme.link,
            code_bg: theme.inline_code_bg,
            marks: theme.marks,
            inks: theme.inks,
            error: theme.error,
            mono: theme.mono.clone(),
            tok_colors: [
                Tok::Keyword,
                Tok::String,
                Tok::Number,
                Tok::Comment,
                Tok::Literal,
                Tok::Type,
                Tok::Removed,
            ]
            .map(|t| theme.syntax_color(t)),
        }
    }

    /// A run of code text: the base font, coloured by its token.
    fn code_run(&self, len: usize, tok: Option<Tok>, composing: bool) -> TextRun {
        let mut run = self.run(len, None, composing);
        if let Some(t) = tok {
            run.color = self.tok_colors[t as usize];
        }
        run
    }

    fn run(&self, len: usize, seg: Option<&Seg>, composing: bool) -> TextRun {
        let mut font = self.font.clone();
        let mut color = self.color;
        let mut background_color = None;
        let mut underline = None;
        let mut strikethrough = None;
        if let Some(seg) = seg {
            if seg.marker {
                color = self.marker;
            } else {
                let m = seg.marks;
                if m.bold {
                    font.weight = FontWeight::BOLD;
                }
                if m.italic {
                    font.style = FontStyle::Italic;
                }
                if let Some(h) = m.highlight {
                    background_color = Some(crate::theme::mark(&self.marks, h));
                }
                if m.code {
                    font.family = self.mono.clone();
                    background_color = Some(self.code_bg);
                }
                if seg.chip {
                    // A folded page mention: a tinted chip, no underline.
                    color = self.link;
                    background_color = Some(self.code_bg);
                } else if seg.link {
                    color = self.link;
                    underline = Some(UnderlineStyle {
                        thickness: px(1.),
                        color: Some(self.link),
                        wavy: false,
                    });
                }
                if let Some(i) = m.ink.filter(|_| !seg.chip) {
                    color = crate::theme::ink(&self.inks, i);
                }
                if m.underline {
                    underline = Some(UnderlineStyle {
                        thickness: px(1.),
                        color: Some(color),
                        wavy: false,
                    });
                }
                if m.strike {
                    strikethrough = Some(StrikethroughStyle {
                        thickness: px(1.),
                        color: None,
                    });
                }
            }
            match seg.math {
                Math::No => {}
                Math::Code(a) => color.a *= a as f32 / 255.,
                Math::Pending => color = self.marker,
                Math::Error => {
                    underline = Some(UnderlineStyle { thickness: px(1.), color: Some(self.error), wavy: true });
                }
                // Invisible placeholder: the drawing is painted over it.
                Math::Drawn => {
                    color = gpui::transparent_black();
                    background_color = None;
                    underline = None;
                    strikethrough = None;
                }
            }
        }
        if composing {
            underline = Some(UnderlineStyle {
                thickness: px(1.),
                color: Some(self.color),
                wavy: false,
            });
        }
        TextRun {
            len,
            font,
            color,
            background_color,
            underline,
            strikethrough,
        }
    }
}

/// Runs for the hard line `line` (a byte range of the whole text); IME
/// composition text is underlined on top of the formatting.
fn line_runs(
    segs: &[Seg],
    line: Range<usize>,
    marked: Option<&Range<usize>>,
    style: &RunStyle,
) -> Vec<TextRun> {
    let mut out = Vec::new();
    let mut pos = line.start;
    let mut push = |a: usize, b: usize, seg: Option<&Seg>| {
        if a >= b {
            return;
        }
        match marked {
            Some(m) if m.start < b && m.end > a && m.start < m.end => {
                let (ms, me) = (m.start.clamp(a, b), m.end.clamp(a, b));
                for (x, y, composing) in [(a, ms, false), (ms, me, true), (me, b, false)] {
                    if x < y {
                        out.push(style.run(y - x, seg, composing));
                    }
                }
            }
            _ => out.push(style.run(b - a, seg, false)),
        }
    };
    for seg in segs {
        if seg.range.end <= line.start {
            continue;
        }
        if seg.range.start >= line.end {
            break;
        }
        let a = seg.range.start.max(line.start);
        let b = seg.range.end.min(line.end);
        if a > pos {
            push(pos, a, None);
        }
        push(a, b, Some(seg));
        pos = b;
    }
    if pos < line.end {
        push(pos, line.end, None);
    }
    out
}

/// Runs for the hard line `line` of a code block: the highlighted tokens coloured, the rest plain.
fn code_line_runs(tokens: &[Token], line: Range<usize>, marked: Option<&Range<usize>>, style: &RunStyle) -> Vec<TextRun> {
    let mut pieces: Vec<(usize, usize, Option<Tok>)> = Vec::new();
    let mut pos = line.start;
    // First token that can reach the line (tokens are sorted and disjoint).
    let first = tokens.partition_point(|t| t.range.end <= line.start);
    for t in &tokens[first..] {
        if t.range.start >= line.end {
            break;
        }
        let (a, b) = (t.range.start.max(line.start), t.range.end.min(line.end));
        if a > pos {
            pieces.push((pos, a, None));
        }
        pieces.push((a, b, Some(t.tok)));
        pos = b;
    }
    if pos < line.end {
        pieces.push((pos, line.end, None));
    }
    let mut out = Vec::with_capacity(pieces.len());
    for (a, b, tok) in pieces {
        if a >= b {
            continue;
        }
        match marked {
            Some(m) if m.start < b && m.end > a && m.start < m.end => {
                let (ms, me) = (m.start.clamp(a, b), m.end.clamp(a, b));
                for (x, y, composing) in [(a, ms, false), (ms, me, true), (me, b, false)] {
                    if x < y {
                        out.push(style.code_run(y - x, tok, composing));
                    }
                }
            }
            _ => out.push(style.code_run(b - a, tok, false)),
        }
    }
    out
}

struct EditorElement {
    editor: Entity<TextEditor>,
}

struct Prepaint {
    layout: TextLayout,
    selection: Vec<PaintQuad>,
    cursor: Option<PaintQuad>,
    /// Drawings of the folded formulas and the tooltips of those that fail.
    maths: Vec<AnyElement>,
}

fn shape_lines(
    text: &str,
    window: &Window,
    font_size: Pixels,
    runs_for: &dyn Fn(Range<usize>) -> Vec<TextRun>,
    wrap_width: Option<Pixels>,
) -> (Vec<WrappedLine>, Vec<usize>) {
    let mut lines = Vec::new();
    let mut starts = Vec::new();
    let mut start = 0;
    for hard in text.split('\n') {
        let runs = runs_for(start..start + hard.len());
        let shaped = window
            .text_system()
            .shape_text(
                SharedString::from(hard.to_string()),
                font_size,
                &runs,
                wrap_width,
                None,
            )
            .ok()
            .and_then(|v| v.into_iter().next())
            .unwrap_or_default();
        lines.push(shaped);
        starts.push(start);
        start += hard.len() + 1;
    }
    (lines, starts)
}

impl Element for EditorElement {
    type RequestLayoutState = ();
    type PrepaintState = Prepaint;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let editor = self.editor.read(cx);
        let t = folio_ui::tokens(cx);
        editor.motion.set(if t.reduce_motion { Duration::ZERO } else { t.motion_base });
        editor.glyphs.set(inline_math::measure(window));
        let Display { text, segs, marked, .. } = editor.display();
        let code = editor.code.as_ref().map(|c| (c.wrap, c.tokens.clone()));
        let no_wrap = code.as_ref().is_some_and(|c| !c.0);
        let style = RunStyle::new(window, cx.global::<Theme>());
        let font_size = window.text_style().font_size.to_pixels(window.rem_size());
        let line_height = window.line_height();
        let mut layout_style = Style::default();
        if no_wrap {
            // As wide as the longest line, but never narrower than the block.
            layout_style.min_size.width = relative(1.).into();
        } else {
            layout_style.size.width = relative(1.).into();
        }
        let layout_id = window.request_measured_layout(
            layout_style,
            move |known: Size<Option<Pixels>>, available: Size<AvailableSpace>, window, _cx| {
                let width = known.width.or(match available.width {
                    AvailableSpace::Definite(w) => Some(w),
                    _ => None,
                });
                let runs_for = |r: Range<usize>| match &code {
                    Some((_, tokens)) => code_line_runs(tokens, r, marked.as_ref(), &style),
                    None => line_runs(&segs, r, marked.as_ref(), &style),
                };
                let (lines, _) = shape_lines(&text, window, font_size, &runs_for, if no_wrap { None } else { width });
                let height = lines
                    .iter()
                    .map(|l| l.size(line_height).height)
                    .fold(Pixels::ZERO, |a, b| a + b);
                let widest = lines.iter().map(|l| l.width()).fold(Pixels::ZERO, |a, b| a.max(b));
                let w = if no_wrap { widest + px(2.) } else { width.unwrap_or(Pixels::ZERO) };
                size(w, height.max(line_height))
            },
        );
        (layout_id, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Prepaint {
        let editor = self.editor.read(cx);
        let theme = cx.global::<Theme>();
        let mut display = editor.display();
        let code = editor.code.as_ref().map(|c| (c.wrap, c.tokens.clone()));
        let h_scroll = editor.code.as_ref().filter(|c| !c.wrap).and_then(|c| c.scroll.clone());
        let no_wrap = code.as_ref().is_some_and(|c| !c.0);
        let pending = editor.pending;
        let src_len = editor.content.len();
        let style = RunStyle::new(window, theme);
        let font_size = window.text_style().font_size.to_pixels(window.rem_size());
        let line_height = window.line_height();

        let build = |window: &Window, d: &Display| {
            let runs_for = |r: Range<usize>| match &code {
                Some((_, tokens)) => code_line_runs(tokens, r, d.marked.as_ref(), &style),
                None => line_runs(&d.segs, r, d.marked.as_ref(), &style),
            };
            let (lines, starts) = shape_lines(
                &d.text,
                window,
                font_size,
                &runs_for,
                if no_wrap { None } else { Some(bounds.size.width) },
            );
            let mut tops = Vec::with_capacity(lines.len());
            let mut y = Pixels::ZERO;
            for l in &lines {
                tops.push(y);
                y += l.size(line_height).height;
            }
            TextLayout {
                lines,
                starts,
                tops,
                line_height,
                bounds,
                text_len: src_len,
                fold: d.fold.clone(),
            }
        };
        let mut layout = build(window, &display);

        // A caret placement requested while this block was not laid out yet
        // (Up/Down from a neighbouring block) resolves now.
        if let Some(p) = pending {
            let y = if p.bottom {
                layout.total_height() - line_height * 0.5
            } else {
                line_height * 0.5
            };
            let ix = text::snap_nearest(
                &self.editor.read(cx).content,
                layout.index_for_point(point(p.x - bounds.origin.x, y)),
            );
            self.editor.update(cx, |e, _| {
                e.pending = None;
                e.selected_range = ix..ix;
                e.selection_reversed = false;
            });
            // The caret may have landed inside a link: that unfolds it, so shape again.
            let now = self.editor.read(cx).display();
            if now.fold != display.fold {
                display = now;
                layout = build(window, &display);
                self.editor.update(cx, |_, cx| cx.notify());
            }
        }
        let editor = self.editor.read(cx);
        let selected = editor.selected_range.clone();
        let cursor = editor.cursor_offset();
        if self.editor.read(cx).reveal {
            let p = layout.position_for_index(cursor);
            let caret = Bounds::new(
                bounds.origin + p,
                size(px(1.5), line_height),
            );
            // A little air above/below, so the line is not flush with the edge.
            let air = px(6.);
            window.request_autoscroll(Bounds::from_corners(
                point(caret.left(), caret.top() - air),
                point(caret.right(), caret.bottom() + air),
            ));
            // Unwrapped code scrolls sideways: keep the caret inside the visible columns.
            if let Some(scroll) = &h_scroll {
                let view = scroll.bounds();
                if view.size.width > px(0.) {
                    let margin = px(28.);
                    let mut off = scroll.offset();
                    if caret.left() + margin > view.right() {
                        off.x -= caret.left() + margin - view.right();
                    } else if caret.left() - margin < view.left() {
                        off.x += view.left() - (caret.left() - margin);
                    }
                    off.x = off.x.min(px(0.));
                    if off != scroll.offset() {
                        scroll.set_offset(off);
                        window.on_next_frame(|w, _| w.refresh());
                    }
                }
            }
            self.editor.update(cx, |e, _| e.reveal = false);
        }
        let theme = cx.global::<Theme>();

        let mut selection = Vec::new();
        let mut cursor_quad = None;
        if selected.is_empty() {
            let p = layout.position_for_index(cursor);
            cursor_quad = Some(fill(
                Bounds::new(bounds.origin + p, size(px(1.5), line_height)),
                theme.accent,
            ));
        } else {
            let a = layout.position_for_index(selected.start);
            let b = layout.position_for_index(selected.end);
            let right = bounds.size.width;
            if a.y == b.y {
                selection.push(Bounds::from_corners(a, point(b.x, b.y + line_height)));
            } else {
                selection.push(Bounds::from_corners(a, point(right, a.y + line_height)));
                if b.y > a.y + line_height {
                    selection.push(Bounds::from_corners(
                        point(Pixels::ZERO, a.y + line_height),
                        point(right, b.y),
                    ));
                }
                selection.push(Bounds::from_corners(
                    point(Pixels::ZERO, b.y),
                    point(b.x, b.y + line_height),
                ));
            }
        }
        let selection = selection
            .into_iter()
            .map(|r| {
                fill(
                    Bounds::new(bounds.origin + r.origin, r.size),
                    theme.selection,
                )
            })
            .collect();

        // Formulas: their drawings over the placeholders, tooltips over those that fail.
        let mut marks = Vec::new();
        for (m, mark) in std::mem::take(&mut display.maths) {
            let a = bounds.origin + layout.position_for_index(m.start);
            let b = bounds.origin + layout.position_for_index(m.end);
            match mark {
                MathMark::Draw(src, opacity) => marks.push((a, b, inline_math::Mark::Draw { src, opacity })),
                MathMark::Tip(msg) => marks.push((a, b, inline_math::Mark::Tip { msg })),
                MathMark::Ask(src) => {
                    let _ = inline_math::image(&src, f32::from(font_size), style.color, window.scale_factor());
                }
            }
        }
        let id = self.editor.entity_id().as_u64();
        let maths = inline_math::overlay(id, marks, f32::from(font_size), line_height, style.color, window, cx);
        if display.animating {
            let e = self.editor.clone();
            window.on_next_frame(move |_, cx| e.update(cx, |_, cx| cx.notify()));
        }

        Prepaint {
            layout,
            selection,
            cursor: cursor_quad,
            maths,
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        prepaint: &mut Prepaint,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.editor.read(cx).focus_handle.clone();
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.editor.clone()),
            cx,
        );

        // Drag-selection keeps tracking the mouse outside the editor's bounds.
        if self.editor.read(cx).is_selecting {
            let editor = self.editor.clone();
            window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
                if phase != gpui::DispatchPhase::Bubble {
                    return;
                }
                editor.update(cx, |e, cx| {
                    if !e.is_selecting {
                        return;
                    }
                    if ev.pressed_button != Some(MouseButton::Left) {
                        e.is_selecting = false;
                        return;
                    }
                    // Out of the text's own lines (a few pixels of slack): hand over to the page,
                    // which selects blocks from here on.
                    if let Some(b) = e.valid_layout().map(|l| l.bounds)
                        && (ev.position.y < b.top() - px(6.) || ev.position.y > b.bottom() + px(6.))
                    {
                        e.is_selecting = false;
                        cx.emit(EditorEvent::DragOutOfText(ev.position));
                        return;
                    }
                    let ix = e.index_for_mouse(ev.position);
                    e.select_to(ix, window, cx);
                });
            });
            let editor = self.editor.clone();
            window.on_mouse_event(move |_: &MouseUpEvent, _, _, cx| {
                editor.update(cx, |e, _| e.is_selecting = false);
            });
        }

        let lh = prepaint.layout.line_height;
        // Run backgrounds (inline code, highlight, folded mentions): `paint` draws only the glyphs.
        for (line, top) in prepaint.layout.lines.iter().zip(&prepaint.layout.tops) {
            let origin = point(bounds.left(), bounds.top() + *top);
            line.paint_background(origin, lh, gpui::TextAlign::Left, None, window, cx).ok();
        }
        for quad in prepaint.selection.drain(..) {
            window.paint_quad(quad);
        }
        for (line, top) in prepaint.layout.lines.iter().zip(&prepaint.layout.tops) {
            let origin = point(bounds.left(), bounds.top() + *top);
            line.paint(origin, lh, gpui::TextAlign::Left, None, window, cx)
                .ok();
        }
        for el in prepaint.maths.iter_mut() {
            el.paint(window, cx);
        }
        if focus_handle.is_focused(window)
            && let Some(cursor) = prepaint.cursor.take()
        {
            window.paint_quad(cursor);
        }
        let layout = std::mem::replace(
            &mut prepaint.layout,
            TextLayout::empty(lh, bounds),
        );
        self.editor.update(cx, |e, _| e.layout = Some(layout));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_core::Marks;

    fn style() -> RunStyle {
        RunStyle {
            font: gpui::font("Test"),
            color: gpui::black(),
            marker: gpui::white(),
            link: gpui::red(),
            code_bg: gpui::blue(),
            marks: [gpui::yellow(); 9],
            inks: [gpui::green(); 9],
            error: gpui::red(),
            mono: "Mono".into(),
            tok_colors: [gpui::red(); 7],
        }
    }

    #[test]
    fn runs_cover_each_line_exactly() {
        let text = "a **b** `c`\n~~d~~ é😀 [x](u)";
        let parsed = markup::parse(text);
        let mut start = 0;
        for line in text.split('\n') {
            let range = start..start + line.len();
            let runs = line_runs(&parsed.segs, range.clone(), None, &style());
            assert_eq!(runs.iter().map(|r| r.len).sum::<usize>(), line.len());
            assert!(runs.iter().all(|r| r.len > 0));
            start += line.len() + 1;
        }
    }

    #[test]
    fn markers_are_dimmed_and_content_formatted() {
        let text = "**b**";
        let parsed = markup::parse(text);
        let runs = line_runs(&parsed.segs, 0..text.len(), None, &style());
        assert_eq!(runs.len(), 3);
        assert_eq!(runs[0].color, gpui::white());
        assert_eq!(runs[1].font.weight, FontWeight::BOLD);
        assert_eq!(runs[1].color, gpui::black());
        assert_eq!(runs[2].color, gpui::white());
        let _ = Marks::default();
    }

    #[test]
    fn composition_is_underlined_across_segments() {
        let text = "ab**cd**";
        let parsed = markup::parse(text);
        let marked = 1..5;
        let runs = line_runs(&parsed.segs, 0..text.len(), Some(&marked), &style());
        assert_eq!(runs.iter().map(|r| r.len).sum::<usize>(), text.len());
        let underlined: usize = runs.iter().filter(|r| r.underline.is_some()).map(|r| r.len).sum();
        assert_eq!(underlined, 4);
    }

    #[test]
    fn code_runs_cover_each_line_and_colour_tokens() {
        let text = "let x = 1; // c\nfoo";
        let tokens = code::highlight("rust", text);
        let mut start = 0;
        for line in text.split('\n') {
            let range = start..start + line.len();
            let runs = code_line_runs(&tokens, range, None, &style());
            assert_eq!(runs.iter().map(|r| r.len).sum::<usize>(), line.len());
            assert!(runs.iter().all(|r| r.len > 0));
            start += line.len() + 1;
        }
        // "let" is a keyword, " x = " plain: the first run is coloured, the second is not.
        let runs = code_line_runs(&tokens, 0..15, None, &style());
        assert_eq!(runs[0].color, gpui::red());
        assert_eq!(runs[1].color, gpui::black());
        // An IME composition inside a token splits it.
        let marked = 1..2;
        let runs = code_line_runs(&tokens, 0..15, Some(&marked), &style());
        assert_eq!(runs.iter().map(|r| r.len).sum::<usize>(), 15);
        assert_eq!(runs.iter().filter(|r| r.underline.is_some()).map(|r| r.len).sum::<usize>(), 1);
    }

    #[test]
    fn folded_link_and_mention_labels_are_styled_like_the_read_only_text() {
        let src = "a [x](u) [@P](folio://open/i) **b**";
        let parsed = markup::parse(src);
        let fold = Fold::new(&parsed.links, &[0]);
        let text = fold.display_text(src).into_owned();
        assert_eq!(text, "a x @P **b**");
        let segs = fold.display_segs(&parsed.segs);
        let runs = line_runs(&segs, 0..text.len(), None, &style());
        assert_eq!(runs.iter().map(|r| r.len).sum::<usize>(), text.len());
        let at = |t: &str| {
            let mut pos = 0;
            let ix = text.find(t).unwrap();
            runs.iter().find(|r| { let hit = pos <= ix && ix < pos + r.len; pos += r.len; hit }).unwrap()
        };
        // Link: link colour and underline. Mention: chip tint, no underline. Bold markers stay dimmed.
        assert_eq!(at("x").color, gpui::red());
        assert!(at("x").underline.is_some());
        assert_eq!(at("@P").color, gpui::red());
        assert!(at("@P").underline.is_none());
        assert_eq!(at("@P").background_color, Some(gpui::blue()));
        assert_eq!(at("**b").color, gpui::white());
    }

    #[test]
    fn empty_and_unmarked_text() {
        assert!(line_runs(&[], 0..0, None, &style()).is_empty());
        let runs = line_runs(&[], 0..3, None, &style());
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].len, 3);
    }
}
