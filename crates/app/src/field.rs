//! A small single-line text field: plain (the notebook name) or secret (passwords).
//!
//! A secret field keeps its text in a zeroizing buffer, draws bullets unless the user pressed the
//! eye, never hands its text to the platform (accessibility / IME queries get nothing), cannot be
//! copied or cut, and is never logged.
//!
//! Editing is the usual one of a single-line field: a caret and a selection placed with the mouse
//! (click, drag, double click selects a word, triple click everything, Shift+click extends) or the
//! keyboard (arrows, Home/End, word jumps, Shift to select), select all, copy, cut, paste, Delete and
//! Backspace (with the command key, the word before the caret; in a secret field, everything before
//! it). The model is [`Caret`], tested without a window; typed characters arrive through GPUI's input
//! handler. Shortcuts follow the system: Ctrl on Windows and Linux, ⌘ on macOS, where ⌥ jumps words
//! and ⌘+arrows go to the ends (Apple, «Mac keyboard shortcuts», text editing).

use std::ops::Range;

use folio_ui::primitives::{IconButton, InputShell};
use folio_ui::{IconName, tokens};
use gpui::prelude::*;
use gpui::{
    Bounds, ClipboardItem, Context, ElementInputHandler, Entity, EntityInputHandler, EventEmitter, FocusHandle, Focusable, KeyDownEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, ShapedLine, SharedString, TextRun, UTF16Selection,
    UnderlineStyle, Window, canvas, div, fill, point, px, size,
};

use crate::text;
use zeroize::Zeroizing;

/// What a field tells its owner.
pub enum FieldEvent {
    /// The text changed.
    Changed,
    /// Enter was pressed.
    Submit,
    /// Escape was pressed.
    Escape,
}

/// The field entity.
pub struct TextField {
    id: SharedString,
    focus: FocusHandle,
    value: Zeroizing<String>,
    marked: String,
    secret: bool,
    revealed: bool,
    mono: bool,
    uppercase: bool,
    max_chars: usize,
    placeholder: SharedString,
    invalid: bool,
    shake_epoch: usize,
    disabled: bool,
    icon: Option<IconName>,
    /// Caret and selection, in bytes of `value`.
    caret: Caret,
    /// The mouse button is down after a press in the field (drag selects).
    selecting: bool,
    /// How far the text is scrolled left so the caret stays in view.
    scroll_x: Pixels,
    /// The last painted line and its bounds (mouse hit-testing, IME placement).
    layout: Option<(ShapedLine, Bounds<Pixels>)>,
    /// Long text continues on new lines (the field grows) instead of scrolling sideways.
    wrap: bool,
    /// Enter starts a new line (Ctrl/Cmd+Enter submits). Implies `wrap`.
    newlines: bool,
    /// When wrapping: the rows of the last painted line (display offsets) and their height.
    rows: Vec<Range<usize>>,
    row_h: Pixels,
}

/// Where a shaped line breaks to fit `width`: after spaces, greedily; a word longer than a row stays
/// whole (and is cut at the edge). Never empty.
fn wrap_rows(line: &ShapedLine, text: &str, width: Pixels) -> Vec<Range<usize>> {
    let mut rows = Vec::new();
    let mut at = 0;
    for para in text.split('\n') {
        for r in wrap_para(line, para, at, width) {
            rows.push(r);
        }
        at += para.len() + 1;
    }
    rows
}

/// [`wrap_rows`] for one paragraph starting at `base` in the shaped line.
fn wrap_para(line: &ShapedLine, text: &str, base: usize, width: Pixels) -> Vec<Range<usize>> {
    let x = |i: usize| line.x_for_index(base + i);
    let mut rows = Vec::new();
    let (mut start, mut fit) = (0, None::<usize>);
    let breaks = text.char_indices().filter(|(_, c)| *c == ' ').map(|(i, _)| i + 1).chain(std::iter::once(text.len()));
    for p in breaks {
        let end = if p < text.len() || text.ends_with(' ') { p.saturating_sub(1).max(start) } else { p };
        if x(end) - x(start) > width
            && let Some(f) = fit.filter(|f| *f > start)
        {
            rows.push(base + start..base + f);
            start = f;
        }
        fit = Some(p);
    }
    rows.push(base + start..base + text.len());
    rows
}

/// The row of `rows` that shows offset `i` (the end of a row belongs to the next one, but the end of
/// the text to the last).
fn row_of(rows: &[Range<usize>], i: usize) -> usize {
    // a row ending in a line break owns its end; a row broken at a space gives it to the next
    let n = rows.len();
    rows.iter()
        .enumerate()
        .position(|(k, r)| i >= r.start && (i < r.end || (i == r.end && (k + 1 == n || rows[k + 1].start > r.end))))
        .unwrap_or(n.saturating_sub(1))
}

/// Caret and selection over a text: `anchor` stays where the selection started, `head` moves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Caret {
    pub anchor: usize,
    pub head: usize,
}

impl Caret {
    pub fn at(i: usize) -> Self {
        Self { anchor: i, head: i }
    }
    pub fn range(&self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }
    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }
    /// Move the head to `i`; `extend` keeps the anchor (Shift), otherwise the selection collapses.
    pub fn go(&mut self, i: usize, extend: bool) {
        self.head = i;
        if !extend {
            self.anchor = i;
        }
    }
    /// An arrow without Shift on a selection lands on its edge instead of moving.
    pub fn step(&mut self, text: &str, right: bool, word: bool, extend: bool) {
        if !extend && !self.is_empty() {
            let r = self.range();
            *self = Self::at(if right { r.end } else { r.start });
            return;
        }
        let i = match (right, word) {
            (true, false) => text::next_grapheme(text, self.head),
            (false, false) => text::prev_grapheme(text, self.head),
            (true, true) => text::word_right(text, self.head),
            (false, true) => text::word_left(text, self.head),
        };
        self.go(i, extend);
    }
    /// Kept inside `text` and on character boundaries (after the text changed under it).
    pub fn clamp(&mut self, text: &str) {
        self.anchor = text::clamp_char(text, self.anchor.min(text.len()));
        self.head = text::clamp_char(text, self.head.min(text.len()));
    }
}

impl EventEmitter<FieldEvent> for TextField {}

impl Focusable for TextField {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl TextField {
    fn base(id: &str, placeholder: &str, secret: bool, cx: &mut Context<Self>) -> Self {
        Self {
            id: SharedString::from(id.to_string()),
            focus: cx.focus_handle(),
            value: Zeroizing::new(String::new()),
            marked: String::new(),
            secret,
            revealed: false,
            mono: false,
            uppercase: false,
            max_chars: if secret { 256 } else { 64 },
            placeholder: placeholder.to_string().into(),
            invalid: false,
            shake_epoch: 0,
            disabled: false,
            icon: None,
            caret: Caret::default(),
            selecting: false,
            scroll_x: px(0.),
            layout: None,
            wrap: false,
            newlines: false,
            rows: Vec::new(),
            row_h: px(0.),
        }
    }

    /// Long text wraps onto more lines and the field grows, for sentences rather than names.
    pub fn wrap(mut self) -> Self {
        self.wrap = true;
        self
    }

    /// Several paragraphs (notes): wraps, Enter starts a new line and Ctrl/Cmd+Enter submits.
    pub fn multiline(mut self) -> Self {
        self.wrap = true;
        self.newlines = true;
        self
    }

    /// A leading icon inside the frame.
    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    /// A password field (bullets, zeroizing buffer, eye button). `id` must be unique in the window.
    pub fn secret(id: &str, placeholder: &str, cx: &mut Context<Self>) -> Self {
        Self::base(id, placeholder, true, cx)
    }

    /// An ordinary text field.
    pub fn plain(id: &str, placeholder: &str, cx: &mut Context<Self>) -> Self {
        Self::base(id, placeholder, false, cx)
    }

    /// Monospace text, upper-cased as typed (the recovery key).
    pub fn key_style(mut self) -> Self {
        self.mono = true;
        self.uppercase = true;
        self.max_chars = 64;
        self
    }

    /// Longest text accepted, in characters.
    pub fn max_chars(mut self, n: usize) -> Self {
        self.max_chars = n;
        self
    }

    /// The text. For a secret field, treat it as sensitive: do not store or log it.
    pub fn value(&self) -> &str {
        &self.value
    }

    /// Whether nothing is typed.
    pub fn is_empty(&self) -> bool {
        self.value.is_empty()
    }

    /// Number of characters typed.
    pub fn len_chars(&self) -> usize {
        self.value.chars().count()
    }

    /// Replace the text (and wipe the old one).
    pub fn set_value(&mut self, text: &str, cx: &mut Context<Self>) {
        self.value = Zeroizing::new(text.to_string());
        self.caret = Caret::at(self.value.len());
        self.marked.clear();
        self.invalid = false;
        cx.emit(FieldEvent::Changed);
        cx.notify();
    }

    /// Select the whole text (typing then replaces it).
    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        self.caret = Caret { anchor: 0, head: self.value.len() };
        cx.notify();
    }

    /// Empty the field, wiping the buffer, and hide the text again.
    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.value.clear();
        self.caret = Caret::default();
        self.marked.clear();
        self.revealed = false;
        self.invalid = false;
        cx.emit(FieldEvent::Changed);
        cx.notify();
    }

    /// Mark the field as wrong (red border) and replay the shake.
    pub fn fail(&mut self, cx: &mut Context<Self>) {
        self.invalid = true;
        self.shake_epoch += 1;
        cx.notify();
    }

    /// Dim the field and ignore typing (while an attempt runs or a wait is pending).
    pub fn set_disabled(&mut self, disabled: bool, cx: &mut Context<Self>) {
        if self.disabled != disabled {
            self.disabled = disabled;
            cx.notify();
        }
    }

    /// Put the keyboard focus here.
    pub fn focus(&self, window: &mut Window, cx: &mut gpui::App) {
        window.focus(&self.focus, cx);
    }

    /// Replace the selection by `text` (filtered, upper-cased for keys, cut to `max_chars`). The new
    /// text is built in a fresh zeroizing buffer, so no stale copy of a secret is left behind.
    /// Where ↑ / ↓ / Inicio / Fin take the caret in a wrapped field: the same place on the row above or
    /// below (the start or end of the text past the first or last row), or the row's ends.
    fn row_move(&self, key: &str) -> usize {
        let len = self.value.len();
        let Some((line, _)) = &self.layout else { return if matches!(key, "up" | "home") { 0 } else { len } };
        let rows = &self.rows;
        let head = self.caret.head.min(len);
        let k = row_of(rows, head);
        match key {
            "home" => rows[k].start,
            "end" => rows[k].end.min(len),
            _ => {
                let up = key == "up";
                if (up && k == 0) || (!up && k + 1 >= rows.len()) {
                    return if up { 0 } else { len };
                }
                let r = &rows[if up { k - 1 } else { k + 1 }];
                let x = line.x_for_index(head) - line.x_for_index(rows[k].start);
                line.closest_index_for_x(x + line.x_for_index(r.start)).clamp(r.start, r.end).min(len)
            }
        }
    }

    fn insert_newline(&mut self, cx: &mut Context<Self>) {
        let r = self.caret.range();
        let kept = self.value[..r.start].chars().count() + self.value[r.end..].chars().count();
        if kept >= self.max_chars {
            return;
        }
        let mut next = Zeroizing::new(String::with_capacity(self.value.len() + 1));
        next.push_str(&self.value[..r.start]);
        next.push('\n');
        next.push_str(&self.value[r.end..]);
        self.value = next;
        self.caret = Caret::at(r.start + 1);
        self.invalid = false;
        cx.emit(FieldEvent::Changed);
        cx.notify();
    }

    fn replace_selection(&mut self, text: &str, cx: &mut Context<Self>) {
        if self.disabled {
            return;
        }
        let r = self.caret.range();
        let kept = self.value[..r.start].chars().count() + self.value[r.end..].chars().count();
        let room = self.max_chars.saturating_sub(kept);
        let newlines = self.newlines;
        let clean: String = text
            .replace("\r\n", "\n")
            .chars()
            .filter(|c| !c.is_control() || (newlines && *c == '\n'))
            .map(|c| if self.uppercase { c.to_ascii_uppercase() } else { c })
            .take(room)
            .collect();
        if clean.is_empty() && r.is_empty() {
            return;
        }
        let mut next = Zeroizing::new(String::with_capacity(self.value.len() + clean.len()));
        next.push_str(&self.value[..r.start]);
        next.push_str(&clean);
        next.push_str(&self.value[r.end..]);
        self.value = next;
        self.caret = Caret::at(r.start + clean.len());
        self.invalid = false;
        cx.emit(FieldEvent::Changed);
        cx.notify();
    }

    /// Delete the selection, or select from the caret to `to` and delete that.
    fn delete_to(&mut self, to: usize, cx: &mut Context<Self>) {
        if self.caret.is_empty() {
            self.caret.go(to, true);
        }
        self.replace_selection("", cx);
    }

    fn selected_text(&self) -> Option<String> {
        let r = self.caret.range();
        (!self.secret && !r.is_empty()).then(|| self.value[r].to_string())
    }

    fn moved(&mut self, cx: &mut Context<Self>) {
        cx.notify();
    }

    fn on_key(&mut self, ev: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let m = ev.keystroke.modifiers;
        let mac = cfg!(target_os = "macos");
        // The command key: ⌘ on macOS, Ctrl elsewhere. Word jumps: ⌥ on macOS, Ctrl elsewhere.
        let cmd = if mac { m.platform } else { m.control };
        let word = if mac { m.alt } else { m.control };
        let len = self.value.len();
        match ev.keystroke.key.as_str() {
            "enter" if self.newlines && !cmd && !self.disabled => {
                self.insert_newline(cx);
            }
            "enter" => cx.emit(FieldEvent::Submit),
            "escape" => cx.emit(FieldEvent::Escape),
            _ if self.disabled => return,
            "a" if cmd => {
                self.caret = Caret { anchor: 0, head: len };
                self.moved(cx);
            }
            "c" if cmd => {
                if let Some(t) = self.selected_text() {
                    cx.write_to_clipboard(ClipboardItem::new_string(t));
                }
            }
            "x" if cmd => {
                if let Some(t) = self.selected_text() {
                    cx.write_to_clipboard(ClipboardItem::new_string(t));
                    self.replace_selection("", cx);
                }
            }
            "v" if cmd => {
                if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
                    self.replace_selection(&text, cx);
                }
            }
            "backspace" if cmd || word => {
                let to = if self.secret || (mac && m.platform) { 0 } else { text::word_left(&self.value, self.caret.head) };
                self.delete_to(to, cx);
            }
            "backspace" => {
                let to = text::prev_grapheme(&self.value, self.caret.head);
                self.delete_to(to, cx);
            }
            "delete" if word => {
                let to = if self.secret { len } else { text::word_right(&self.value, self.caret.head) };
                self.delete_to(to, cx);
            }
            "delete" => {
                let to = text::next_grapheme(&self.value, self.caret.head);
                self.delete_to(to, cx);
            }
            "up" | "down" | "home" | "end" if self.wrap && self.rows.len() > 1 && self.marked.is_empty() => {
                let key = ev.keystroke.key.as_str();
                let to = self.row_move(key);
                self.caret.go(to, m.shift);
                self.moved(cx);
            }
            "home" | "up" => {
                self.caret.go(0, m.shift);
                self.moved(cx);
            }
            "end" | "down" => {
                self.caret.go(len, m.shift);
                self.moved(cx);
            }
            "left" | "right" => {
                let right = ev.keystroke.key == "right";
                if mac && m.platform {
                    self.caret.go(if right { len } else { 0 }, m.shift);
                } else {
                    // A hidden password has no visible words: jump by characters there.
                    let by_word = word && !(self.secret && !self.revealed);
                    self.caret.step(&self.value, right, by_word, m.shift);
                }
                self.moved(cx);
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    /// Byte offset in `value` → byte offset in the painted text (bullets are 3 bytes each; the
    /// composition being typed sits at the caret).
    fn display_offset(&self, i: usize) -> usize {
        let after_marked = !self.marked.is_empty() && i >= self.caret.head;
        if self.secret && !self.revealed {
            let chars = self.value.get(..i.min(self.value.len())).map_or(0, |p| p.chars().count());
            let marked = if after_marked { self.marked.chars().count() } else { 0 };
            (chars + marked) * '\u{2022}'.len_utf8()
        } else if after_marked {
            i + self.marked.len()
        } else {
            i
        }
    }

    /// Painted offset → byte offset in `value` (nearest character boundary).
    fn value_offset(&self, d: usize) -> usize {
        let hidden = self.secret && !self.revealed;
        let chars = if hidden { d / '\u{2022}'.len_utf8() } else { usize::MAX };
        let mut best = 0;
        for (i, _) in self.value.char_indices().chain(std::iter::once((self.value.len(), ' '))) {
            let here = if hidden { self.value[..i].chars().count() } else { i };
            if (hidden && here > chars) || (!hidden && here > d) {
                break;
            }
            best = i;
        }
        best
    }

    /// The offset under a window position, from the last painted line.
    fn offset_at(&self, p: Point<Pixels>) -> usize {
        match &self.layout {
            Some((line, b)) if self.wrap && !self.rows.is_empty() && self.row_h > px(0.) => {
                let k = (((p.y - b.top()) / self.row_h).floor().max(0.) as usize).min(self.rows.len() - 1);
                let r = self.rows[k].clone();
                let i = line.closest_index_for_x(p.x - b.left() + line.x_for_index(r.start)).clamp(r.start, r.end);
                self.value_offset(i)
            }
            Some((line, b)) => self.value_offset(line.closest_index_for_x(p.x - b.left() + self.scroll_x)),
            None => self.value.len(),
        }
    }

    fn on_mouse_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        if self.disabled {
            return;
        }
        let i = self.offset_at(ev.position);
        match ev.click_count {
            0 | 1 => {
                self.caret.go(i, ev.modifiers.shift);
                self.selecting = true;
            }
            // A hidden password has no visible words: a double click selects it all.
            2 if !(self.secret && !self.revealed) => {
                let r = text::word_range(&self.value, i);
                self.caret = Caret { anchor: r.start, head: r.end };
            }
            _ => self.caret = Caret { anchor: 0, head: self.value.len() },
        }
        self.moved(cx);
    }

    fn on_mouse_move(&mut self, ev: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selecting {
            return;
        }
        if ev.pressed_button != Some(MouseButton::Left) {
            self.selecting = false;
            return;
        }
        let i = self.offset_at(ev.position);
        if i != self.caret.head {
            self.caret.go(i, true);
            self.moved(cx);
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.selecting = false;
    }

    /// What the field paints. Hidden (the default) it is only bullets: the secret never leaves the
    /// zeroizing buffer. REVEALED (the eye button) the text has to be handed to GPUI to be drawn, so
    /// a copy is rebuilt from the buffer on every frame, used for that frame and dropped; GPUI's
    /// text-shaping cache may keep it a little longer and that copy is not zeroized (it is not ours
    /// to wipe). `wipe` and locking hide the field again, so the exposure lasts only while the user
    /// is looking at the password on purpose.
    fn shown_text(&self) -> SharedString {
        if self.secret && !self.revealed {
            "\u{2022}".repeat(self.len_chars() + self.marked.chars().count()).into()
        } else {
            let h = self.caret.head.min(self.value.len());
            format!("{}{}{}", &self.value[..h], self.marked, &self.value[h..]).into()
        }
    }

    fn utf16_to_offset(&self, u: usize) -> usize {
        text::offset_from_utf16(&self.value, u)
    }

    fn offset_to_utf16(&self, i: usize) -> usize {
        text::offset_to_utf16(&self.value, i)
    }
}

impl EntityInputHandler for TextField {
    fn text_for_range(&mut self, r: Range<usize>, actual: &mut Option<Range<usize>>, _: &mut Window, _: &mut Context<Self>) -> Option<String> {
        // Never expose a password to the platform.
        if self.secret {
            return None;
        }
        let r = self.utf16_to_offset(r.start)..self.utf16_to_offset(r.end);
        *actual = Some(self.offset_to_utf16(r.start)..self.offset_to_utf16(r.end));
        self.value.get(r).map(str::to_string)
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        let r = self.caret.range();
        Some(UTF16Selection { range: self.offset_to_utf16(r.start)..self.offset_to_utf16(r.end), reversed: self.caret.head < self.caret.anchor })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        (!self.marked.is_empty()).then(|| {
            let n = self.offset_to_utf16(self.caret.head);
            n..n + self.marked.encode_utf16().count()
        })
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let m = std::mem::take(&mut self.marked);
        self.replace_selection(&m, cx);
    }

    fn replace_text_in_range(&mut self, range: Option<Range<usize>>, new_text: &str, _: &mut Window, cx: &mut Context<Self>) {
        // A range from the platform (an IME correcting text it saw) is honoured for plain fields.
        if let Some(r) = range.filter(|_| !self.secret && self.marked.is_empty()) {
            self.caret = Caret { anchor: self.utf16_to_offset(r.start), head: self.utf16_to_offset(r.end) };
            self.caret.clamp(&self.value);
        }
        self.marked.clear();
        self.replace_selection(new_text, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        new_text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Composing replaces the selection first; the composition is drawn at the caret.
        if !self.caret.is_empty() && self.marked.is_empty() {
            self.replace_selection("", cx);
        }
        self.marked = new_text.chars().filter(|c| !c.is_control()).collect();
        cx.notify();
    }

    fn bounds_for_range(&mut self, r: Range<usize>, bounds: Bounds<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        let Some((line, b)) = &self.layout else { return Some(bounds) };
        let start = self.display_offset(self.utf16_to_offset(r.start));
        if self.wrap && !self.rows.is_empty() {
            let k = row_of(&self.rows, start);
            let x = b.left() + line.x_for_index(start) - line.x_for_index(self.rows[k].start);
            return Some(Bounds::new(point(x, b.top() + self.row_h * k as f32), size(px(1.), self.row_h)));
        }
        let x = b.left() + line.x_for_index(start) - self.scroll_x;
        Some(Bounds::new(point(x, b.top()), size(px(1.), b.size.height)))
    }

    fn character_index_for_point(&mut self, p: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        if self.secret {
            return None;
        }
        Some(self.offset_to_utf16(self.offset_at(p)))
    }
}

impl Render for TextField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        let focused = self.focus.is_focused(window) && !self.disabled;
        let empty = self.value.is_empty() && self.marked.is_empty();
        let me: Entity<Self> = cx.entity();
        let focus = self.focus.clone();
        let shown = self.shown_text();
        let sel = self.caret.range();
        let (sel_start, sel_end, head) = (self.display_offset(sel.start), self.display_offset(sel.end), self.display_offset(self.caret.head));
        let marked = (!self.marked.is_empty()).then(|| {
            let hidden = self.secret && !self.revealed;
            let h = self.caret.head.min(self.value.len());
            let s = if hidden { self.value[..h].chars().count() * '\u{2022}'.len_utf8() } else { h };
            let n = if hidden { self.marked.chars().count() * '\u{2022}'.len_utf8() } else { self.marked.len() };
            s..s + n
        });
        let (accent, selection_bg, scroll_x, selecting) = (t.accent, t.accent.opacity(0.3), self.scroll_x, self.selecting);
        let (text_color, caret_h) = (t.text, t.text_md * 1.15);
        let (wrap, n_rows) = (self.wrap, self.rows.len().max(1));
        // The line, the selection and the caret, painted from one shaped line so a click or a drag
        // maps back to the same characters.
        let line = canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                window.handle_input(&focus, ElementInputHandler::new(bounds, me.clone()), cx);
                let style = window.text_style();
                let font_size = style.font_size.to_pixels(window.rem_size());
                let run = TextRun { len: shown.len(), font: style.font(), color: text_color, background_color: None, underline: None, strikethrough: None };
                let runs: Vec<TextRun> = match marked.clone() {
                    Some(m) => [
                        TextRun { len: m.start, ..run.clone() },
                        TextRun { len: m.end - m.start, underline: Some(UnderlineStyle { color: Some(text_color), thickness: px(1.), wavy: false }), ..run.clone() },
                        TextRun { len: shown.len() - m.end, ..run.clone() },
                    ]
                    .into_iter()
                    .filter(|r| r.len > 0)
                    .collect(),
                    None => vec![run],
                };
                // A line break is shaped as a space (same length, so offsets agree) and breaks the row.
                let raw = shown.clone();
                let shaped: SharedString = if raw.contains('\n') { raw.replace('\n', " ").into() } else { raw.clone() };
                let line = window.text_system().shape_line(shaped, font_size, &runs, None);
                if wrap {
                    let lh = window.line_height();
                    let rows = wrap_rows(&line, &raw, bounds.size.width - px(2.));
                    let (left, top) = (bounds.left(), bounds.top());
                    for (k, r) in rows.iter().enumerate() {
                        // up to the last letter: the next row's first glyph must not peek in
                        let vis_end = r.start + raw[r.start..r.end].trim_end().len();
                        let (x0, x1) = (line.x_for_index(r.start), line.x_for_index(vis_end));
                        let y = top + lh * k as f32;
                        let (a, b) = (sel_start.clamp(r.start, r.end), sel_end.clamp(r.start, r.end));
                        if a < b {
                            window.paint_quad(fill(Bounds::from_corners(point(left + line.x_for_index(a) - x0, y), point(left + line.x_for_index(b) - x0, y + lh)), selection_bg));
                        }
                        let mask = gpui::ContentMask { bounds: Bounds::new(point(left, y), size(x1 - x0, lh)) };
                        window.with_content_mask(Some(mask), |window| {
                            line.paint(point(left - x0, y), lh, gpui::TextAlign::Left, None, window, cx).ok();
                        });
                    }
                    if focused && sel_start == sel_end {
                        let k = row_of(&rows, head);
                        let x = line.x_for_index(head) - line.x_for_index(rows[k].start);
                        let ch = caret_h.min(lh);
                        window.paint_quad(fill(Bounds::new(point(left + x, top + lh * k as f32 + (lh - ch) / 2.), size(px(1.), ch)), accent));
                    }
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
                    me.update(cx, |f, cx| {
                        // A new number of rows changes the field's height: lay it out again.
                        if f.rows.len() != rows.len() || f.row_h != lh {
                            cx.notify();
                        }
                        f.scroll_x = px(0.);
                        f.rows = rows;
                        f.row_h = lh;
                        f.layout = Some((line, bounds));
                    });
                    return;
                }
                // Keep the caret in view: scroll as little as needed, never past the end.
                let width = bounds.size.width - px(2.);
                let caret_x = line.x_for_index(head);
                let mut sx = scroll_x;
                if caret_x - sx > width {
                    sx = caret_x - width;
                }
                if caret_x < sx {
                    sx = caret_x;
                }
                sx = sx.min((line.width - width).max(px(0.))).max(px(0.));
                let lh = window.line_height();
                let top = bounds.top() + (bounds.size.height - lh) / 2.;
                let left = bounds.left() - sx;
                if sel_start != sel_end {
                    let a = point(left + line.x_for_index(sel_start), top);
                    let b = point(left + line.x_for_index(sel_end), top + lh);
                    window.paint_quad(fill(Bounds::from_corners(a, b), selection_bg));
                }
                line.paint(point(left, top), lh, gpui::TextAlign::Left, None, window, cx).ok();
                if focused && sel_start == sel_end {
                    let ch = caret_h.min(bounds.size.height);
                    let caret = Bounds::new(point(left + caret_x, bounds.top() + (bounds.size.height - ch) / 2.), size(px(1.), ch));
                    window.paint_quad(fill(caret, accent));
                }
                // A drag that leaves the field keeps selecting until the button is released.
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
                me.update(cx, |f, _| {
                    f.scroll_x = sx;
                    f.layout = Some((line, bounds));
                });
            },
        )
        .size_full();
        // Its own height: InputShell's slot is not a flex container, so `h_full` would be 0 here.
        let rows_h = if self.row_h > px(0.) { self.row_h * n_rows as f32 } else { t.text_md * 1.6 };
        let content = div()
            .relative()
            .w_full()
            .h(if wrap { rows_h.max(t.text_md * 1.6) } else { t.text_md * 1.6 })
            .when(wrap, |d| d.my(t.space_1))
            .overflow_hidden()
            .whitespace_nowrap()
            .when(self.mono, |d| d.font_family(t.mono.clone()))
            // The placeholder (left), under the painted line, whose caret sits before it while focused.
            .when(empty, |d| d.flex().items_center().child(div().text_color(t.text_faint).child(self.placeholder.clone())))
            .child(div().absolute().top_0().left_0().size_full().child(line));
        let mut shell = InputShell::new(gpui::ElementId::Name(self.id.clone()))
            .focused(focused)
            .invalid(self.invalid)
            .disabled(self.disabled)
            .grow(self.wrap)
            .content(content);
        if let Some(icon) = self.icon {
            shell = shell.icon(icon);
        }
        if self.secret {
            shell = shell.trailing(
                IconButton::new(gpui::ElementId::Name(format!("{}-eye", self.id).into()), IconName::Eye)
                    .sm()
                    .selected(self.revealed)
                    .tooltip(if self.revealed { "Ocultar contraseña" } else { "Mostrar contraseña" })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.revealed = !this.revealed;
                        cx.notify();
                    })),
            );
        }
        let frame = div()
            .w_full()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .cursor_text()
            .child(shell);
        if self.shake_epoch > 0 {
            folio_ui::motion::shake(frame, folio_ui::motion::replay_id("field-shake", self.shake_epoch), &t).into_any_element()
        } else {
            frame.into_any_element()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Caret;

    #[test]
    fn a_row_broken_at_a_space_gives_its_end_to_the_next_row_but_a_line_break_keeps_it() {
        use super::row_of;
        // "hola mundo" broken after the space; then "a\nb"
        let rows = vec![0..5, 5..10];
        assert_eq!(row_of(&rows, 4), 0);
        assert_eq!(row_of(&rows, 5), 1, "the start of the next row");
        assert_eq!(row_of(&rows, 10), 1, "the end of the text is on the last row");
        let rows = vec![0..1, 2..3];
        assert_eq!(row_of(&rows, 1), 0, "before the line break");
        assert_eq!(row_of(&rows, 2), 1);
    }

    #[test]
    fn the_caret_moves_selects_and_collapses_like_a_text_field() {
        let t = "hola mundo año";
        let mut c = Caret::at(0);
        c.step(t, true, false, false);
        assert_eq!(c, Caret::at(1));
        c.step(t, true, true, true);
        assert_eq!(c.range(), 1..4, "Shift+word jump selects to the end of the word");
        c.step(t, false, false, false);
        assert_eq!(c, Caret::at(1), "an arrow on a selection lands on its start");
        c.go(t.len(), true);
        assert_eq!(c.range(), 1..t.len());
        c.step(t, true, false, false);
        assert_eq!(c, Caret::at(t.len()));
        // «ñ» is two bytes: stepping back lands on a character boundary
        c.step(t, false, false, false);
        assert!(t.is_char_boundary(c.head) && c.head == t.len() - 1);
        c.step(t, false, false, false);
        assert_eq!(&t[c.head..], "ño");
        let mut c = Caret { anchor: 50, head: 3 };
        c.clamp(t);
        assert_eq!(c.range(), 3..t.len());
    }
}
