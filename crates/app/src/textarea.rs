//! The one text box that wraps: every field whose text can take more than one line (`field.rs` is only the
//! single-line and password field). Three modes, for what each place needs:
//!
//! - [`TextArea::new`], **wrap**: a sentence (a title, a subtask, a cell). Soft wrap and the box grows with the
//!   text, but there are no line breaks: Enter (with or without modifiers) is [`FieldEvent::Submit`] and pasted
//!   line breaks become spaces.
//! - [`TextArea::multiline`], **notes**: paragraphs. Enter and Shift+Enter put a new line; Ctrl+Enter (⌘+Enter
//!   on macOS) is Submit.
//! - [`TextArea::chat`], **chat** (Quill's composer, docs/QUILL_ARQUITECTURA.md): Enter is Submit; Shift+Enter
//!   and Ctrl+Enter (⌘+Enter) put a new line.
//!
//! The box grows up to [`TextArea::max_lines`] and from there scrolls inside, keeping the caret in view; the
//! height glides (instant with «Reducir movimiento»). By default it is drawn in the app's input frame
//! (`InputShell`: focus ring, red border and shake on [`TextArea::fail`], optional icon); [`TextArea::bare`]
//! leaves the frame to its owner. It speaks [`FieldEvent`] like `TextField`, plus [`AreaFocus`] when the
//! keyboard focus comes or goes. Editing is the one of `field.rs`: caret
//! and selection with the mouse (click, drag, double click a word, triple click everything, Shift+click) and the
//! keyboard (arrows, word jumps, Shift to select), plus up and down between visual lines keeping the column,
//! Home/End of the visual line, select all, copy, cut, paste, undo and redo, and IME through GPUI's input
//! handler. Shortcuts follow the system: Ctrl on Windows and Linux, ⌘ on macOS (⌥ jumps words there).
//!
//! The model (wrapping, caret moves, undo history) is plain Rust and tested without a window: [`wrap`],
//! [`Cursor`], [`History`]. The view paints one shaped line per visual line.
//!
//! Debug-only test hook: `FOLIO_TEST_AREA_DRAFT=<text>` (`\n` for a line break) fills every new text area of a
//! window with that draft, to see wrapping, growth and inner scroll without the modifier keys a UI test cannot
//! press.

use std::ops::Range;
use web_time::{Duration, Instant};

use folio_ui::primitives::InputShell;
use folio_ui::{IconName, tokens};
use gpui::prelude::*;
use gpui::{
    Bounds, ClipboardItem, ContentMask, Context, ElementInputHandler, Entity, EntityInputHandler, EventEmitter, FocusHandle, Focusable,
    KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollEvent, SharedString, TextRun,
    UTF16Selection, UnderlineStyle, Window, canvas, div, fill, point, px, size,
};

pub use crate::field::FieldEvent;
use crate::field::Caret;
use crate::text;

/// The keyboard focus came (`true`) or went: for owners that draw their own frame (`bare`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AreaFocus(pub bool);

/// A navigation key the owner asked for ([`TextArea::set_owner_keys`]): `up`, `down`, `enter`, `tab` or `escape`,
/// sent instead of moving the caret or submitting (a suggestion list open under the caret uses them).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AreaKey(pub &'static str);

/// Ctrl+V (⌘V) with pictures or files in the clipboard, in a box that takes them ([`TextArea::accept_pastes`]): the
/// clipboard's entries, for the owner. Text in the same clipboard is not pasted then.
#[derive(Clone, Debug)]
pub struct AreaPaste(pub Vec<gpui::ClipboardEntry>);

/// What Enter does and whether line breaks exist (see the module docs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Wrap,
    Notes,
    Chat,
}

/// What a key press of Enter means in `mode`: `Some(true)` a new line, `Some(false)` submit, `None` nothing
/// (the IME is composing). `command` is Ctrl (⌘ on macOS).
pub fn enter_action(mode: Mode, composing: bool, shift: bool, command: bool) -> Option<bool> {
    if composing {
        return None;
    }
    Some(match mode {
        Mode::Wrap => false,
        Mode::Notes => !command,
        Mode::Chat => shift || command,
    })
}

/// Text coming in (paste, `set_value`): line breaks of any system become `\n`, or spaces where the mode has
/// none; other control characters go (tabs become spaces).
pub fn clean_for(mode: Mode, s: &str) -> String {
    let t = clean_paste(s);
    if mode == Mode::Wrap { t.replace('\n', " ") } else { t }
}

// ------------------------------------------------------------------ model: wrapping

/// One visual line: bytes `start..end` of the text (a hard line break is not part of any line), and the x of
/// every character boundary from `start` to `end`, measured from the start of the line.
#[derive(Clone, Debug, PartialEq)]
pub struct VLine {
    pub start: usize,
    pub end: usize,
    pub xs: Vec<(usize, f32)>,
    /// The line ends at a `\n` or at the end of the text (not at a soft wrap).
    pub hard: bool,
}

impl VLine {
    /// x of `offset` in this line (clamped to it).
    pub fn x_of(&self, offset: usize) -> f32 {
        let o = offset.clamp(self.start, self.end);
        self.xs.iter().find(|(i, _)| *i >= o).or(self.xs.last()).map(|(_, x)| *x).unwrap_or(0.)
    }
    /// The boundary closest to `x`.
    pub fn index_at_x(&self, x: f32) -> usize {
        let mut best = (self.start, f32::MAX);
        for (i, bx) in &self.xs {
            let d = (bx - x).abs();
            if d < best.1 {
                best = (*i, d);
            }
        }
        best.0
    }
}

/// Break `text` into visual lines no wider than `width`. `measure(paragraph)` gives the x of every character
/// boundary of a paragraph (as many values as characters plus one). Lines break after spaces; a word longer than
/// the line breaks between characters; trailing spaces hang past the edge. An empty text is one empty line.
pub fn wrap(text: &str, width: f32, measure: &mut dyn FnMut(&str) -> Vec<f32>) -> Vec<VLine> {
    let mut out = Vec::new();
    let mut para_start = 0;
    for para in text.split('\n') {
        let base = para_start;
        para_start += para.len() + 1;
        let xs = measure(para);
        // boundaries: (byte offset in the paragraph, x)
        let bounds: Vec<(usize, f32)> = para
            .char_indices()
            .map(|(i, _)| i)
            .chain(std::iter::once(para.len()))
            .enumerate()
            .map(|(k, i)| (i, xs.get(k).copied().unwrap_or_else(|| xs.last().copied().unwrap_or(0.))))
            .collect();
        let chars: Vec<char> = para.chars().collect();
        let mut line_start = 0usize; // index into `bounds`
        let mut break_at: Option<usize> = None;
        let mut i = 1;
        while i < bounds.len() {
            let c = chars[i - 1];
            if c.is_whitespace() {
                // Break after spaces; spaces themselves may hang past the edge.
                break_at = Some(i);
            } else if bounds[i].1 - bounds[line_start].1 > width && i - 1 > line_start {
                let at = match break_at {
                    Some(b) if b > line_start => b,
                    _ => i - 1,
                };
                out.push(make_line(base, &bounds, line_start, at, false));
                line_start = at;
                break_at = None;
                continue; // measure the same character again on the new line
            }
            i += 1;
        }
        out.push(make_line(base, &bounds, line_start, bounds.len() - 1, true));
    }
    out
}

fn make_line(base: usize, bounds: &[(usize, f32)], from: usize, to: usize, hard: bool) -> VLine {
    let x0 = bounds[from].1;
    VLine { start: base + bounds[from].0, end: base + bounds[to].0, xs: bounds[from..=to].iter().map(|(i, x)| (base + i, x - x0)).collect(), hard }
}

/// The line holding `offset`. At a soft wrap the offset is both the end of a line and the start of the next:
/// `upstream` picks the first one (after End, or a click past the end of a line).
pub fn line_of(lines: &[VLine], offset: usize, upstream: bool) -> usize {
    for (k, l) in lines.iter().enumerate() {
        if offset < l.end || (offset == l.end && (l.hard || upstream)) {
            if offset >= l.start {
                return k;
            }
        }
        if offset == l.end && !l.hard && !upstream {
            continue;
        }
    }
    lines.len().saturating_sub(1)
}

// ------------------------------------------------------------------ model: caret

/// The caret with what moving it up and down needs: the column it wants to keep and the side of a soft wrap.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cursor {
    pub caret: Caret,
    pub goal_x: Option<f32>,
    pub upstream: bool,
}

impl Cursor {
    pub fn at(i: usize) -> Self {
        Self { caret: Caret::at(i), goal_x: None, upstream: false }
    }

    /// Any move that is not vertical forgets the column.
    pub fn set(&mut self, i: usize, extend: bool) {
        self.caret.go(i, extend);
        self.goal_x = None;
        self.upstream = false;
    }

    /// Up (`down` false) or down one visual line, keeping the column; past the first or last line, to the start
    /// or end of the text.
    pub fn vertical(&mut self, lines: &[VLine], text_len: usize, down: bool, extend: bool) {
        if !extend && !self.caret.is_empty() {
            // Like an arrow on a selection: start from the edge in that direction.
            let r = self.caret.range();
            self.caret = Caret::at(if down { r.end } else { r.start });
        }
        if lines.is_empty() {
            self.set(if down { text_len } else { 0 }, extend);
            return;
        }
        let l = line_of(lines, self.caret.head, self.upstream);
        let goal = self.goal_x.unwrap_or_else(|| lines[l].x_of(self.caret.head));
        let target = if down { l + 1 } else { l.wrapping_sub(1) };
        let Some(line) = lines.get(target) else {
            self.caret.go(if down { text_len } else { 0 }, extend);
            self.goal_x = Some(goal);
            self.upstream = false;
            return;
        };
        let i = line.index_at_x(goal);
        self.caret.go(i, extend);
        self.upstream = i == line.end && !line.hard;
        self.goal_x = Some(goal);
    }

    /// Home / End of the visual line.
    pub fn line_edge(&mut self, lines: &[VLine], end: bool, extend: bool) {
        if lines.is_empty() {
            return;
        }
        let l = &lines[line_of(lines, self.caret.head, self.upstream)];
        let i = if end { l.end } else { l.start };
        self.caret.go(i, extend);
        self.goal_x = None;
        self.upstream = end && !l.hard;
    }
}

// ------------------------------------------------------------------ model: undo

/// What an edit did, to group typing into one undo step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditKind {
    Type,
    Delete,
    /// Paste, cut, new line, IME commit… never grouped.
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snap {
    pub text: String,
    pub caret: Caret,
}

/// Undo and redo of a text area: a step per paste or deletion run, typing grouped while it goes on.
#[derive(Clone, Debug, Default)]
pub struct History {
    undo: Vec<Snap>,
    redo: Vec<Snap>,
    last: Option<(EditKind, Instant)>,
}

const GROUP_FOR: Duration = Duration::from_millis(900);
const MAX_STEPS: usize = 200;

impl History {
    /// Before an edit: keep `before` unless it continues the same run of typing or deleting.
    pub fn record(&mut self, before: Snap, kind: EditKind, now: Instant) {
        let grouped = kind != EditKind::Other && self.last.is_some_and(|(k, at)| k == kind && now.duration_since(at) < GROUP_FOR);
        if !grouped {
            self.undo.push(before);
            if self.undo.len() > MAX_STEPS {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        self.last = Some((kind, now));
    }
    /// Close the current run (a caret move or a pause ends a group).
    pub fn seal(&mut self) {
        self.last = None;
    }
    pub fn undo(&mut self, now: Snap) -> Option<Snap> {
        let s = self.undo.pop()?;
        self.redo.push(now);
        self.last = None;
        Some(s)
    }
    pub fn redo(&mut self, now: Snap) -> Option<Snap> {
        let s = self.redo.pop()?;
        self.undo.push(now);
        self.last = None;
        Some(s)
    }
}

/// Pasted text: line breaks of any system become `\n`; other control characters (tabs become spaces) go.
pub fn clean_paste(s: &str) -> String {
    s.replace("\r\n", "\n").replace('\r', "\n").chars().map(|c| if c == '\t' { ' ' } else { c }).filter(|c| *c == '\n' || !c.is_control()).collect()
}

// ------------------------------------------------------------------ the view

/// What the last paint left, for the mouse, the IME and vertical moves.
struct Painted {
    lines: Vec<VLine>,
    bounds: Bounds<Pixels>,
    lh: Pixels,
    scroll: Pixels,
    /// Shown text and width the lines were made for (offsets include the IME composition).
    key: (String, f32),
}

pub struct TextArea {
    id: SharedString,
    focus: FocusHandle,
    value: String,
    marked: String,
    cur: Cursor,
    placeholder: folio_i18n::Kept,
    max_chars: usize,
    max_lines: usize,
    heading: bool,
    disabled: bool,
    selecting: bool,
    history: History,
    painted: Option<Painted>,
    /// Lines the text took at the last paint (the box's height follows it).
    lines: usize,
    scroll_y: Pixels,
    /// Scroll the caret into view at the next paint.
    reveal: bool,
    was_focused: bool,
    mode: Mode,
    framed: bool,
    icon: Option<IconName>,
    invalid: bool,
    shake_epoch: usize,
    /// The height follows the lines at once (inside a list that measures its rows).
    steady: bool,
    /// Ranges of the text drawn in the accent colour on a soft background (mentions).
    highlights: Vec<Range<usize>>,
    /// Up, down, Enter, Tab and Escape go to the owner as [`AreaKey`].
    owner_keys: bool,
    /// Pictures and files pasted go to the owner as [`AreaPaste`].
    accept_pastes: bool,
}

impl EventEmitter<FieldEvent> for TextArea {}
impl EventEmitter<AreaFocus> for TextArea {}
impl EventEmitter<AreaKey> for TextArea {}
impl EventEmitter<AreaPaste> for TextArea {}

impl Focusable for TextArea {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl TextArea {
    /// `id` must be unique in the window.
    pub fn new(id: &str, placeholder: &str, cx: &mut Context<Self>) -> Self {
        let mut me = Self {
            id: SharedString::from(id.to_string()),
            focus: cx.focus_handle(),
            value: String::new(),
            marked: String::new(),
            cur: Cursor::default(),
            placeholder: folio_i18n::Kept::new(placeholder),
            max_chars: 4000,
            max_lines: 1000,
            heading: false,
            disabled: false,
            selecting: false,
            history: History::default(),
            painted: None,
            lines: 1,
            scroll_y: px(0.),
            reveal: false,
            was_focused: false,
            mode: Mode::Wrap,
            framed: true,
            icon: None,
            invalid: false,
            shake_epoch: 0,
            steady: false,
            highlights: Vec::new(),
            owner_keys: false,
            accept_pastes: false,
        };
        if let Some(d) = test_draft() {
            me.value = d.replace('\n', " ");
            me.cur = Cursor::at(me.value.len());
        }
        me
    }

    /// Notes: Enter and Shift+Enter put a new line, Ctrl+Enter (⌘+Enter) submits.
    pub fn multiline(mut self) -> Self {
        self.mode = Mode::Notes;
        self.redraft();
        self
    }

    /// Chat: Enter submits, Shift+Enter and Ctrl+Enter (⌘+Enter) put a new line.
    pub fn chat(mut self) -> Self {
        self.mode = Mode::Chat;
        self.redraft();
        self
    }

    /// No frame: the owner draws it (and follows [`AreaFocus`]).
    pub fn bare(mut self) -> Self {
        self.framed = false;
        self
    }

    /// No height glide: for a box inside a `list`, whose rows are measured when the owner asks.
    pub fn steady(mut self) -> Self {
        self.steady = true;
        self
    }

    /// A leading icon inside the frame.
    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    /// The test draft keeps its line breaks where the mode has them.
    fn redraft(&mut self) {
        if let Some(d) = test_draft() {
            self.value = clean_for(self.mode, &d);
            self.cur = Cursor::at(self.value.len());
        }
    }

    pub fn max_chars(mut self, n: usize) -> Self {
        self.max_chars = n;
        self
    }

    /// Written as a heading.
    pub fn heading(mut self) -> Self {
        self.heading = true;
        self
    }

    /// Lines shown before the box scrolls inside.
    pub fn max_lines(mut self, n: usize) -> Self {
        self.max_lines = n.max(1);
        self
    }

    pub fn set_placeholder(&mut self, text: &str, cx: &mut Context<Self>) {
        self.placeholder = folio_i18n::Kept::new(text);
        cx.notify();
    }

    pub fn value(&self) -> &str {
        &self.value
    }

    /// Pictures and files pasted are given to the owner ([`AreaPaste`]) instead of being ignored.
    pub fn accept_pastes(mut self) -> Self {
        self.accept_pastes = true;
        self
    }

    /// The caret (a byte offset of the value).
    pub fn caret(&self) -> usize {
        self.cur.caret.head.min(self.value.len())
    }

    /// Draw these ranges of the value highlighted (mentions); ranges that do not fit the text are dropped.
    pub fn set_highlights(&mut self, ranges: Vec<Range<usize>>, cx: &mut Context<Self>) {
        let ok: Vec<Range<usize>> =
            ranges.into_iter().filter(|r| r.start < r.end && r.end <= self.value.len() && self.value.is_char_boundary(r.start) && self.value.is_char_boundary(r.end)).collect();
        if ok != self.highlights {
            self.highlights = ok;
            cx.notify();
        }
    }

    /// Send up, down, Enter, Tab and Escape to the owner ([`AreaKey`]) while `on`.
    pub fn set_owner_keys(&mut self, on: bool) {
        self.owner_keys = on;
    }

    /// Replace `range` of the value by `text` (undoable); the caret goes after it.
    pub fn replace_range(&mut self, range: Range<usize>, text: &str, cx: &mut Context<Self>) {
        if range.end > self.value.len() || !self.value.is_char_boundary(range.start) || !self.value.is_char_boundary(range.end) {
            return;
        }
        self.cur.caret = Caret { anchor: range.start, head: range.end };
        self.replace_selection(&clean_for(self.mode, text), EditKind::Other, cx);
    }

    /// Put `text` at the caret (replacing the selection), as typed text that can be undone: dictation.
    pub fn insert_at_caret(&mut self, text: &str, cx: &mut Context<Self>) {
        self.replace_selection(&clean_for(self.mode, text), EditKind::Other, cx);
    }

    /// Select the whole text (typing then replaces it).
    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        self.cur.caret = Caret { anchor: 0, head: self.value.len() };
        cx.notify();
    }

    /// Mark the box as wrong (red border) and replay the shake.
    pub fn fail(&mut self, cx: &mut Context<Self>) {
        self.invalid = true;
        self.shake_epoch += 1;
        cx.notify();
    }

    pub fn is_focused(&self, window: &Window) -> bool {
        self.focus.is_focused(window)
    }

    /// Replace the text (undoable), caret at the end.
    pub fn set_value(&mut self, text: &str, cx: &mut Context<Self>) {
        self.history.record(self.snap(), EditKind::Other, Instant::now());
        self.value = clean_for(self.mode, text).chars().take(self.max_chars).collect();
        self.highlights.clear();
        self.cur = Cursor::at(self.value.len());
        self.marked.clear();
        self.reveal = true;
        self.invalid = false;
        cx.emit(FieldEvent::Changed);
        cx.notify();
    }

    /// Empty it (after sending): back to one line, history kept so Ctrl+Z brings the text back.
    pub fn clear(&mut self, cx: &mut Context<Self>) {
        if self.value.is_empty() {
            return;
        }
        self.history.record(self.snap(), EditKind::Other, Instant::now());
        self.value.clear();
        self.highlights.clear();
        self.marked.clear();
        self.cur = Cursor::default();
        self.scroll_y = px(0.);
        self.invalid = false;
        cx.emit(FieldEvent::Changed);
        cx.notify();
    }

    pub fn focus(&self, window: &mut Window, cx: &mut gpui::App) {
        window.focus(&self.focus, cx);
    }

    fn snap(&self) -> Snap {
        Snap { text: self.value.clone(), caret: self.cur.caret }
    }

    fn restore(&mut self, s: Snap, cx: &mut Context<Self>) {
        self.highlights.clear();
        self.value = s.text;
        self.cur = Cursor { caret: s.caret, goal_x: None, upstream: false };
        self.cur.caret.clamp(&self.value);
        self.reveal = true;
        cx.emit(FieldEvent::Changed);
        cx.notify();
    }

    /// Replace the selection by `text` (already cleaned), cut to `max_chars`.
    fn replace_selection(&mut self, text: &str, kind: EditKind, cx: &mut Context<Self>) {
        if self.disabled {
            return;
        }
        let r = self.cur.caret.range();
        let kept = self.value[..r.start].chars().count() + self.value[r.end..].chars().count();
        let room = self.max_chars.saturating_sub(kept);
        let clean: String = text.chars().take(room).collect();
        if clean.is_empty() && r.is_empty() {
            return;
        }
        self.history.record(self.snap(), kind, Instant::now());
        // highlights are of the old text: the owner sets them again on `Changed`
        self.highlights.clear();
        self.value.replace_range(r.clone(), &clean);
        self.cur = Cursor::at(r.start + clean.len());
        self.reveal = true;
        self.invalid = false;
        cx.emit(FieldEvent::Changed);
        cx.notify();
    }

    fn delete_to(&mut self, to: usize, cx: &mut Context<Self>) {
        if self.cur.caret.is_empty() {
            self.cur.caret.go(to, true);
        }
        self.replace_selection("", EditKind::Delete, cx);
    }

    fn moved(&mut self, cx: &mut Context<Self>) {
        self.history.seal();
        self.reveal = true;
        cx.notify();
    }

    fn lines_now(&self) -> &[VLine] {
        // Vertical moves use the last painted lines only when they are of this very text (no composition).
        match &self.painted {
            Some(p) if self.marked.is_empty() && p.key.0 == self.value => &p.lines,
            _ => &[],
        }
    }

    fn on_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let m = ev.keystroke.modifiers;
        let mac = crate::keys::mac();
        let cmd = if mac { m.platform } else { m.control };
        let word = if mac { m.alt } else { m.control };
        let len = self.value.len();
        let key = ev.keystroke.key.as_str();
        if self.owner_keys && self.marked.is_empty() && !m.shift && !cmd && !m.alt {
            let owned = match key {
                "up" => Some("up"),
                "down" => Some("down"),
                "enter" => Some("enter"),
                "tab" => Some("tab"),
                "escape" => Some("escape"),
                _ => None,
            };
            if let Some(k) = owned {
                cx.emit(AreaKey(k));
                cx.stop_propagation();
                return;
            }
        }
        match key {
            // While composing, Enter belongs to the IME (it commits the composition).
            "enter" => match enter_action(self.mode, !self.marked.is_empty(), m.shift, cmd) {
                None => return,
                Some(true) if !self.disabled => self.replace_selection("\n", EditKind::Other, cx),
                Some(true) => return,
                Some(false) => cx.emit(FieldEvent::Submit),
            },
            "escape" => cx.emit(FieldEvent::Escape),
            _ if self.disabled => return,
            "a" if cmd => {
                self.cur.caret = Caret { anchor: 0, head: len };
                self.moved(cx);
            }
            "c" if cmd => {
                let r = self.cur.caret.range();
                if !r.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(self.value[r].to_string()));
                }
            }
            "x" if cmd => {
                let r = self.cur.caret.range();
                if !r.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(self.value[r].to_string()));
                    self.replace_selection("", EditKind::Other, cx);
                }
            }
            "v" if cmd => {
                let item = crate::picker::clipboard(cx);
                if self.accept_pastes {
                    let rich: Vec<gpui::ClipboardEntry> = item
                        .iter()
                        .flat_map(|i| i.entries().iter())
                        .filter(|e| matches!(e, gpui::ClipboardEntry::Image(_) | gpui::ClipboardEntry::ExternalPaths(_)))
                        .cloned()
                        .collect();
                    if !rich.is_empty() {
                        cx.emit(AreaPaste(rich));
                        cx.stop_propagation();
                        return;
                    }
                }
                if let Some(t) = item.and_then(|c| c.text()) {
                    self.replace_selection(&clean_for(self.mode, &t), EditKind::Other, cx);
                }
            }
            "z" if cmd && m.shift => self.redo(cx),
            "z" if cmd => self.undo(cx),
            "y" if cmd && !mac => self.redo(cx),
            "backspace" if cmd || word => {
                let to = if mac && m.platform { text::line_start(&self.value, self.cur.caret.head) } else { text::word_left(&self.value, self.cur.caret.head) };
                self.delete_to(to, cx);
            }
            "backspace" => {
                let to = text::prev_grapheme(&self.value, self.cur.caret.head);
                self.delete_to(to, cx);
            }
            "delete" if word => {
                let to = text::word_right(&self.value, self.cur.caret.head);
                self.delete_to(to, cx);
            }
            "delete" => {
                let to = text::next_grapheme(&self.value, self.cur.caret.head);
                self.delete_to(to, cx);
            }
            "up" | "down" => {
                let down = key == "down";
                if mac && m.platform {
                    self.cur.set(if down { len } else { 0 }, m.shift);
                } else {
                    let lines = self.lines_now().to_vec();
                    self.cur.vertical(&lines, len, down, m.shift);
                }
                self.moved(cx);
            }
            "home" | "end" => {
                let end = key == "end";
                if cmd {
                    self.cur.set(if end { len } else { 0 }, m.shift);
                } else {
                    let lines = self.lines_now().to_vec();
                    if lines.is_empty() {
                        let i = if end { text::line_end(&self.value, self.cur.caret.head) } else { text::line_start(&self.value, self.cur.caret.head) };
                        self.cur.set(i, m.shift);
                    } else {
                        self.cur.line_edge(&lines, end, m.shift);
                    }
                }
                self.moved(cx);
            }
            "left" | "right" => {
                let right = key == "right";
                if mac && m.platform {
                    let lines = self.lines_now().to_vec();
                    self.cur.line_edge(&lines, right, m.shift);
                } else {
                    self.cur.caret.step(&self.value, right, word, m.shift);
                    self.cur.goal_x = None;
                    self.cur.upstream = false;
                }
                self.moved(cx);
            }
            _ => return,
        }
        let _ = window;
        cx.stop_propagation();
    }

    pub fn undo(&mut self, cx: &mut Context<Self>) {
        if let Some(s) = self.history.undo(self.snap()) {
            self.restore(s, cx);
        }
    }

    pub fn redo(&mut self, cx: &mut Context<Self>) {
        if let Some(s) = self.history.redo(self.snap()) {
            self.restore(s, cx);
        }
    }

    // -- offsets with the IME composition shown at the caret --

    fn display_offset(&self, i: usize) -> usize {
        if !self.marked.is_empty() && i >= self.cur.caret.head { i + self.marked.len() } else { i }
    }

    fn value_offset(&self, d: usize) -> usize {
        if self.marked.is_empty() {
            return text::clamp_char(&self.value, d);
        }
        let h = self.cur.caret.head;
        if d <= h {
            d
        } else if d < h + self.marked.len() {
            h
        } else {
            text::clamp_char(&self.value, d - self.marked.len())
        }
    }

    fn shown(&self) -> String {
        if self.marked.is_empty() {
            return self.value.clone();
        }
        let h = self.cur.caret.head.min(self.value.len());
        format!("{}{}{}", &self.value[..h], self.marked, &self.value[h..])
    }

    /// (offset, upstream) under a window position.
    fn offset_at(&self, p: Point<Pixels>) -> (usize, bool) {
        let Some(pt) = &self.painted else { return (self.value.len(), false) };
        if pt.lines.is_empty() {
            return (0, false);
        }
        let y = p.y - pt.bounds.top() + pt.scroll;
        let k = ((y / pt.lh).floor().max(0.) as usize).min(pt.lines.len() - 1);
        let line = &pt.lines[k];
        let i = line.index_at_x(f32::from(p.x - pt.bounds.left()));
        (self.value_offset(i), i == line.end && !line.hard)
    }

    fn on_mouse_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        crate::fingers::keyboard(window);
        self.focus.focus(window, cx);
        if self.disabled {
            return;
        }
        let (i, up) = self.offset_at(ev.position);
        match ev.click_count {
            0 | 1 => {
                self.cur.set(i, ev.modifiers.shift);
                self.cur.upstream = up;
                self.selecting = true;
            }
            2 => {
                let r = text::word_range(&self.value, i);
                self.cur.caret = Caret { anchor: r.start, head: r.end };
            }
            _ => self.cur.caret = Caret { anchor: 0, head: self.value.len() },
        }
        self.history.seal();
        cx.notify();
    }

    /// The right button, or a finger held: the menu, over the word there if nothing was selected.
    fn on_right_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        if self.disabled {
            return;
        }
        self.focus.focus(window, cx);
        let (i, _) = self.offset_at(ev.position);
        let (from, to) = (self.cur.caret.anchor.min(self.cur.caret.head), self.cur.caret.anchor.max(self.cur.caret.head));
        if !(from..=to).contains(&i) || from == to {
            let r = text::word_range(&self.value, i);
            self.cur.caret = Caret { anchor: r.start, head: r.end };
        }
        self.history.seal();
        cx.notify();
        let can = crate::text_menu::Can { selected: self.cur.caret.anchor != self.cur.caret.head, write: true, all: !self.value.is_empty() };
        crate::text_menu::open(ev.position, can, cx);
    }

    fn on_mouse_move(&mut self, ev: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selecting {
            return;
        }
        if ev.pressed_button != Some(MouseButton::Left) {
            self.selecting = false;
            return;
        }
        let (i, up) = self.offset_at(ev.position);
        if i != self.cur.caret.head {
            self.cur.caret.go(i, true);
            self.cur.upstream = up;
            self.reveal = true;
            cx.notify();
        }
    }

    fn on_scroll(&mut self, ev: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(pt) = &self.painted else { return };
        let content = pt.lh * pt.lines.len() as f32;
        if content <= pt.bounds.size.height + px(0.5) {
            return; // nothing to scroll: the conversation scrolls instead
        }
        let dy = ev.delta.pixel_delta(pt.lh).y;
        let max = content - pt.bounds.size.height;
        self.scroll_y = (self.scroll_y - dy).max(px(0.)).min(max);
        cx.stop_propagation();
        cx.notify();
    }
}

/// The draft of `FOLIO_TEST_AREA_DRAFT` (debug builds only).
fn test_draft() -> Option<String> {
    #[cfg(debug_assertions)]
    {
        std::env::var("FOLIO_TEST_AREA_DRAFT").ok().filter(|v| !v.is_empty()).map(|v| v.replace("\\n", "\n"))
    }
    #[cfg(not(debug_assertions))]
    {
        None
    }
}

impl EntityInputHandler for TextArea {
    fn text_for_range(&mut self, r: Range<usize>, actual: &mut Option<Range<usize>>, _: &mut Window, _: &mut Context<Self>) -> Option<String> {
        let r = text::offset_from_utf16(&self.value, r.start)..text::offset_from_utf16(&self.value, r.end);
        *actual = Some(text::offset_to_utf16(&self.value, r.start)..text::offset_to_utf16(&self.value, r.end));
        self.value.get(r).map(str::to_string)
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        let r = self.cur.caret.range();
        Some(UTF16Selection {
            range: text::offset_to_utf16(&self.value, r.start)..text::offset_to_utf16(&self.value, r.end),
            reversed: self.cur.caret.head < self.cur.caret.anchor,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        (!self.marked.is_empty()).then(|| {
            let n = text::offset_to_utf16(&self.value, self.cur.caret.head);
            n..n + self.marked.encode_utf16().count()
        })
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let m = std::mem::take(&mut self.marked);
        self.replace_selection(&m, EditKind::Other, cx);
    }

    fn replace_text_in_range(&mut self, range: Option<Range<usize>>, new_text: &str, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(r) = range.filter(|_| self.marked.is_empty()) {
            self.cur.caret = Caret { anchor: text::offset_from_utf16(&self.value, r.start), head: text::offset_from_utf16(&self.value, r.end) };
            self.cur.caret.clamp(&self.value);
        }
        let was_marked = !self.marked.is_empty();
        self.marked.clear();
        // Typed text never brings line breaks (those come from Shift/Ctrl+Enter and paste).
        let clean: String = new_text.chars().filter(|c| !c.is_control()).collect();
        let kind = if was_marked || clean.chars().count() > 1 { EditKind::Other } else { EditKind::Type };
        self.replace_selection(&clean, kind, cx);
    }

    fn replace_and_mark_text_in_range(&mut self, _: Option<Range<usize>>, new_text: &str, _: Option<Range<usize>>, _: &mut Window, cx: &mut Context<Self>) {
        if !self.cur.caret.is_empty() && self.marked.is_empty() {
            self.replace_selection("", EditKind::Other, cx);
        }
        self.marked = new_text.chars().filter(|c| !c.is_control()).collect();
        cx.notify();
    }

    fn bounds_for_range(&mut self, r: Range<usize>, bounds: Bounds<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        let Some(pt) = &self.painted else { return Some(bounds) };
        let d = self.display_offset(text::offset_from_utf16(&self.value, r.start));
        let k = line_of(&pt.lines, d, self.cur.upstream);
        let line = pt.lines.get(k)?;
        let x = pt.bounds.left() + px(line.x_of(d));
        let y = pt.bounds.top() + pt.lh * k as f32 - pt.scroll;
        Some(Bounds::new(point(x, y), size(px(1.), pt.lh)))
    }

    fn character_index_for_point(&mut self, p: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(text::offset_to_utf16(&self.value, self.offset_at(p).0))
    }
}

impl Render for TextArea {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        let focused = self.focus.is_focused(window) && !self.disabled;
        if focused != self.was_focused {
            self.was_focused = focused;
            cx.emit(AreaFocus(focused));
        }
        let empty = self.value.is_empty() && self.marked.is_empty();
        let me: Entity<Self> = cx.entity();
        let focus = self.focus.clone();
        let shown = self.shown();
        let sel = self.cur.caret.range();
        let (sel_start, sel_end, head) = (self.display_offset(sel.start), self.display_offset(sel.end), self.display_offset(self.cur.caret.head));
        let marked = (!self.marked.is_empty()).then(|| {
            let h = self.cur.caret.head.min(self.value.len());
            h..h + self.marked.len()
        });
        let upstream = self.cur.upstream;
        let (accent, selection_bg, text_color) = (t.accent, t.accent.opacity(0.3), t.text);
        let (hl_color, hl_bg) = (t.accent_text, t.accent_soft);
        let highlights: Vec<Range<usize>> = self.highlights.iter().map(|r| self.display_offset(r.start)..self.display_offset(r.end)).collect();
        let font = if self.heading { t.text_h2 } else { t.text_md };
        let lh = (font * if self.heading { 1.3 } else { 1.5 }).round();
        let shown_lines = self.lines.clamp(1, self.max_lines);
        let target_h = f32::from(lh) * shown_lines as f32;
        let selecting = self.selecting;
        let reveal = std::mem::take(&mut self.reveal);
        let scroll0 = self.scroll_y;
        let prev = self.painted.as_ref().map(|p| (p.key.clone(), p.lines.clone()));
        let surface = canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                window.handle_input(&focus, ElementInputHandler::new(bounds, me.clone()), cx);
                let style = window.text_style();
                let font_size = style.font_size.to_pixels(window.rem_size());
                let font = style.font();
                let width = f32::from(bounds.size.width - px(2.)).max(8.);
                let run = |len: usize| TextRun { len, font: font.clone(), color: text_color, background_color: None, underline: None, strikethrough: None };
                // Wrapping is redone only when the text or the width changed.
                let lines = match &prev {
                    Some(((s, w), lines)) if *s == shown && (*w - width).abs() < 0.5 => lines.clone(),
                    _ => {
                        let ts = window.text_system().clone();
                        let mut measure = |para: &str| -> Vec<f32> {
                            if para.is_empty() {
                                return vec![0.];
                            }
                            let line = ts.shape_line(SharedString::from(para.to_string()), font_size, &[run(para.len())], None);
                            para.char_indices().map(|(i, _)| i).chain(std::iter::once(para.len())).map(|i| f32::from(line.x_for_index(i))).collect()
                        };
                        wrap(&shown, width, &mut measure)
                    }
                };
                let content_h = lh * lines.len() as f32;
                let view_h = bounds.size.height;
                let mut scroll = scroll0;
                let caret_line = line_of(&lines, head, upstream);
                if reveal {
                    let top = lh * caret_line as f32;
                    if top < scroll {
                        scroll = top;
                    }
                    if top + lh > scroll + view_h {
                        scroll = top + lh - view_h;
                    }
                }
                scroll = scroll.min((content_h - view_h).max(px(0.))).max(px(0.));
                let origin = bounds.origin;
                window.with_content_mask(Some(ContentMask { bounds }), |window| {
                    for (k, l) in lines.iter().enumerate() {
                        let y = origin.y + lh * k as f32 - scroll;
                        if y + lh < bounds.top() || y > bounds.bottom() {
                            continue;
                        }
                        // selection on this line (a little past the end when it goes on to the next line)
                        if sel_start != sel_end && sel_start <= l.end && sel_end >= l.start {
                            let a = l.x_of(sel_start.max(l.start));
                            let mut b = l.x_of(sel_end.min(l.end));
                            if sel_end > l.end {
                                b += 6.;
                            }
                            if b > a {
                                window.paint_quad(fill(Bounds::from_corners(point(origin.x + px(a), y), point(origin.x + px(b), y + lh)), selection_bg));
                            }
                        }
                        let s = &shown[l.start..l.end];
                        if !s.is_empty() {
                            let runs: Vec<TextRun> = match &marked {
                                Some(m) if m.start < l.end && m.end > l.start => {
                                    let (ms, me_) = (m.start.max(l.start) - l.start, m.end.min(l.end) - l.start);
                                    [run(ms), TextRun { underline: Some(UnderlineStyle { color: Some(text_color), thickness: px(1.), wavy: false }), ..run(me_ - ms) }, run(s.len() - me_)]
                                        .into_iter()
                                        .filter(|r| r.len > 0)
                                        .collect()
                                }
                                _ if highlights.iter().any(|h| h.start < l.end && h.end > l.start) => {
                                    // mentions: accent text on a soft background
                                    let mut v = Vec::new();
                                    let mut at = l.start;
                                    for h in highlights.iter().filter(|h| h.start < l.end && h.end > l.start) {
                                        let (hs, he) = (h.start.max(l.start), h.end.min(l.end));
                                        if hs > at {
                                            v.push(run(hs - at));
                                        }
                                        if he > hs.max(at) {
                                            v.push(TextRun { color: hl_color, background_color: Some(hl_bg), ..run(he - hs.max(at)) });
                                        }
                                        at = he.max(at);
                                    }
                                    if l.end > at {
                                        v.push(run(l.end - at));
                                    }
                                    v
                                }
                                _ => vec![run(s.len())],
                            };
                            let shaped = window.text_system().shape_line(SharedString::from(s.to_string()), font_size, &runs, None);
                            shaped.paint(point(origin.x, y), lh, gpui::TextAlign::Left, None, window, cx).ok();
                        }
                        if focused && sel_start == sel_end && k == caret_line {
                            let ch = (font_size * 1.25).min(lh);
                            let cx_ = origin.x + px(l.x_of(head));
                            window.paint_quad(fill(Bounds::new(point(cx_, y + (lh - ch) / 2.), size(px(1.5), ch)), accent));
                        }
                    }
                });
                if selecting {
                    let m = me.clone();
                    window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
                        if phase == gpui::DispatchPhase::Bubble {
                            m.update(cx, |f, cx| f.on_mouse_move(ev, window, cx));
                        }
                    });
                    let m = me.clone();
                    window.on_mouse_event(move |_: &MouseUpEvent, _, _, cx| m.update(cx, |f, _| f.selecting = false));
                }
                let n = lines.len();
                me.update(cx, |f, cx| {
                    f.scroll_y = scroll;
                    f.painted = Some(Painted { lines, bounds, lh, scroll, key: (shown.clone(), width) });
                    if f.lines != n {
                        // The box grows or shrinks on the next frame.
                        f.lines = n;
                        cx.notify();
                    }
                });
            },
        )
        .size_full();
        let body = div()
            .relative()
            .w_full()
            .h_full()
            .overflow_hidden()
            .text_size(font)
            .line_height(lh)
            .when(empty, |d| d.child(div().absolute().top_0().left_0().w_full().text_color(t.text_faint).overflow_hidden().text_ellipsis().whitespace_nowrap().child(SharedString::from(self.placeholder.now().to_string()))))
            .child(div().absolute().top_0().left_0().size_full().child(surface));
        // The height glides to the new number of lines (instant with «Reducir movimiento»).
        let grow = if self.steady {
            div().w_full().overflow_hidden().h(px(target_h)).child(body).into_any_element()
        } else {
            folio_ui::motion::tween(
                div().w_full().overflow_hidden().child(body),
                gpui::ElementId::Name(format!("{}-h", self.id).into()),
                &t,
                target_h,
                t.motion_base,
                0.,
                |d, h: f32| d.h(px(h.max(1.))),
            )
            .into_any_element()
        };
        let inner: gpui::AnyElement = if self.framed {
            // In the app's input frame, a little air above and below the lines.
            let mut shell = InputShell::new(gpui::ElementId::Name(format!("{}-shell", self.id).into()))
                .focused(focused)
                .invalid(self.invalid)
                .disabled(self.disabled)
                .grow(true)
                .content(div().w_full().my(t.space_1).child(grow));
            if let Some(i) = self.icon {
                shell = shell.icon(i);
            }
            shell.into_any_element()
        } else {
            grow.into_any_element()
        };
        let frame = div()
            .id(gpui::ElementId::Name(self.id.clone()))
            .w_full()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::on_right_down))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, _, _| this.selecting = false))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, _, _| this.selecting = false))
            .on_scroll(cx.listener(Self::on_scroll))
            .cursor_text()
            .child(inner);
        if self.shake_epoch > 0 {
            folio_ui::motion::shake(frame, folio_ui::motion::replay_id(format!("{}-shake", self.id), self.shake_epoch), &t).into_any_element()
        } else {
            frame.into_any_element()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every character 10 px wide.
    fn mono(s: &str) -> Vec<f32> {
        (0..=s.chars().count()).map(|i| i as f32 * 10.).collect()
    }

    fn texts<'a>(t: &'a str, lines: &[VLine]) -> Vec<&'a str> {
        lines.iter().map(|l| &t[l.start..l.end]).collect()
    }

    #[test]
    fn textarea_wraps_at_spaces_and_long_words() {
        let t = "hola mundo que tal";
        // 10 columns: «hola mundo» fits exactly; the space hangs; «que» goes down
        let l = wrap(t, 100., &mut mono);
        assert_eq!(texts(t, &l), ["hola mundo ", "que tal"]);
        assert!(!l[0].hard && l[1].hard);
        let l = wrap(t, 60., &mut mono);
        assert_eq!(texts(t, &l), ["hola ", "mundo ", "que ", "tal"]);
        assert_eq!(l[1].x_of(l[1].start), 0.);
        // a word longer than the line breaks between characters
        let t = "abcdefghijklmno";
        let l = wrap(t, 50., &mut mono);
        assert_eq!(texts(t, &l), ["abcde", "fghij", "klmno"]);
        // hard breaks, empty lines and an empty text
        let t = "uno\n\ndos";
        let l = wrap(t, 100., &mut mono);
        assert_eq!(texts(t, &l), ["uno", "", "dos"]);
        assert!(l.iter().all(|l| l.hard));
        assert_eq!(wrap("", 100., &mut mono).len(), 1);
        // a newline at the end makes a last empty line (the caret goes there)
        let l = wrap("a\n", 100., &mut mono);
        assert_eq!(l.len(), 2);
        assert_eq!((l[1].start, l[1].end), (2, 2));
        // accents are one character each
        let t = "año año año";
        let l = wrap(t, 80., &mut mono);
        assert_eq!(texts(t, &l), ["año año ", "año"]);
    }

    #[test]
    fn textarea_caret_moves_between_visual_lines() {
        let t = "hola mundo que tal";
        let lines = wrap(t, 60., &mut mono); // «hola » «mundo » «que » «tal»
        // caret after «ho» (column 2) on line 0 → down keeps the column
        let mut c = Cursor::at(2);
        c.vertical(&lines, t.len(), true, false);
        assert_eq!(&t[lines[1].start..c.caret.head], "mu");
        c.vertical(&lines, t.len(), true, false);
        assert_eq!(&t[lines[2].start..c.caret.head], "qu");
        c.vertical(&lines, t.len(), true, false);
        assert_eq!(&t[lines[3].start..c.caret.head], "ta");
        // past the last line: the end of the text, and the column is kept for going back up
        c.vertical(&lines, t.len(), true, false);
        assert_eq!(c.caret.head, t.len());
        c.vertical(&lines, t.len(), false, false);
        assert_eq!(line_of(&lines, c.caret.head, c.upstream), 2);
        assert_eq!(&t[lines[2].start..c.caret.head], "qu");
        // up from the first line: the start
        let mut c = Cursor::at(3);
        c.vertical(&lines, t.len(), false, true);
        assert_eq!(c.caret.range(), 0..3, "Shift+up selects to the start");
        // a short line: the caret lands at its end and keeps the wish for the column
        let t = "abcdefgh\nab\nabcdefgh";
        let lines = wrap(t, 200., &mut mono);
        let mut c = Cursor::at(6);
        c.vertical(&lines, t.len(), true, false);
        assert_eq!(c.caret.head, 11, "end of «ab»");
        c.vertical(&lines, t.len(), true, false);
        assert_eq!(c.caret.head, 12 + 6, "back to column 6");
    }

    #[test]
    fn textarea_home_end_follow_the_visual_line() {
        let t = "hola mundo que tal";
        let lines = wrap(t, 60., &mut mono);
        let mut c = Cursor::at(7); // inside «mundo»
        c.line_edge(&lines, true, false);
        assert_eq!(c.caret.head, lines[1].end);
        assert!(c.upstream, "at a soft wrap the caret stays at the end of its line");
        assert_eq!(line_of(&lines, c.caret.head, c.upstream), 1);
        assert_eq!(line_of(&lines, c.caret.head, false), 2);
        c.line_edge(&lines, false, true);
        assert_eq!(c.caret.range(), lines[1].start..lines[1].end);
    }

    #[test]
    fn textarea_undo_groups_typing_and_keeps_pastes_apart() {
        let mut h = History::default();
        let t0 = Instant::now();
        let s = |t: &str| Snap { text: t.into(), caret: Caret::at(t.len()) };
        h.record(s(""), EditKind::Type, t0);
        h.record(s("h"), EditKind::Type, t0 + Duration::from_millis(100));
        h.record(s("ho"), EditKind::Type, t0 + Duration::from_millis(200));
        h.record(s("hol"), EditKind::Other, t0 + Duration::from_millis(300)); // a paste
        assert_eq!(h.undo(s("hol\nx")).unwrap().text, "hol");
        assert_eq!(h.undo(s("hol")).unwrap().text, "", "typing is one step");
        assert!(h.undo(s("")).is_none());
        assert_eq!(h.redo(s("")).unwrap().text, "hol");
        // a pause starts a new step
        let mut h = History::default();
        h.record(s(""), EditKind::Type, t0);
        h.record(s("a"), EditKind::Type, t0 + Duration::from_secs(2));
        assert_eq!(h.undo(s("ab")).unwrap().text, "a");
    }

    #[test]
    fn textarea_paste_keeps_line_breaks() {
        assert_eq!(clean_paste("uno\r\ndos\rtres\n\tcuatro\u{7}"), "uno\ndos\ntres\n cuatro");
    }

    /// The box grows with the text up to the limit and then scrolls (the number of lines is what sets the height).
    #[test]
    fn textarea_growth_follows_the_lines() {
        let max = 8;
        let shown = |t: &str| wrap(t, 100., &mut mono).len().clamp(1, max);
        assert_eq!(shown(""), 1);
        assert_eq!(shown("una línea"), 1);
        assert_eq!(shown("a\nb\nc"), 3);
        assert_eq!(shown(&"x\n".repeat(30)), 8, "past 8 lines it scrolls inside");
    }

    /// (From `field.rs`, when wrapping lived there.) A line broken at a space gives its end to the next line;
    /// a line ending in a hard break keeps it; the end of the text is on the last line.
    #[test]
    fn textarea_a_soft_break_gives_its_end_to_the_next_line_but_a_hard_break_keeps_it() {
        let t = "hola mundo";
        let l = wrap(t, 50., &mut mono); // «hola » «mundo»
        assert_eq!(line_of(&l, 4, false), 0);
        assert_eq!(line_of(&l, 5, false), 1, "the start of the next line");
        assert_eq!(line_of(&l, 10, false), 1, "the end of the text is on the last line");
        let t = "a\nb";
        let l = wrap(t, 50., &mut mono);
        assert_eq!(line_of(&l, 1, false), 0, "before the line break");
        assert_eq!(line_of(&l, 2, false), 1);
    }

    /// Wrap mode (titles, subtasks, cells): every Enter submits, there are no line breaks.
    #[test]
    fn textarea_wrap_mode_has_no_line_breaks() {
        for (shift, cmd) in [(false, false), (true, false), (false, true), (true, true)] {
            assert_eq!(enter_action(Mode::Wrap, false, shift, cmd), Some(false), "shift {shift} cmd {cmd}");
        }
        assert_eq!(clean_for(Mode::Wrap, "uno\r\ndos\rtres\n\tcuatro"), "uno dos tres  cuatro");
        // the text still wraps visually and grows
        assert_eq!(wrap("titulo de la reunion", 60., &mut mono).len(), 4);
    }

    /// Notes: Enter and Shift+Enter are new lines, Ctrl/⌘+Enter submits. Chat: the other way round.
    #[test]
    fn textarea_enter_follows_the_mode() {
        assert_eq!(enter_action(Mode::Notes, false, false, false), Some(true));
        assert_eq!(enter_action(Mode::Notes, false, true, false), Some(true));
        assert_eq!(enter_action(Mode::Notes, false, false, true), Some(false));
        assert_eq!(enter_action(Mode::Chat, false, false, false), Some(false));
        assert_eq!(enter_action(Mode::Chat, false, true, false), Some(true));
        assert_eq!(enter_action(Mode::Chat, false, false, true), Some(true));
        // while the IME composes, Enter is the IME's
        for m in [Mode::Wrap, Mode::Notes, Mode::Chat] {
            assert_eq!(enter_action(m, true, false, false), None);
        }
        assert_eq!(clean_for(Mode::Notes, "a\r\nb"), "a\nb");
        assert_eq!(clean_for(Mode::Chat, "a\rb"), "a\nb");
    }
}
