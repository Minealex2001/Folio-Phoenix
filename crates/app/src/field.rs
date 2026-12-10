//! A small single-line text field: plain (the notebook name) or secret (passwords).
//!
//! A secret field keeps its text in a zeroizing buffer, draws bullets unless the user pressed the
//! eye, never hands its text to the platform (accessibility / IME queries get nothing), and is
//! never logged. Editing is deliberately simple: type, Backspace, Ctrl+Backspace (clear), paste.
//! Typed characters arrive through GPUI's input handler (WM_CHAR on Windows).

use std::ops::Range;

use folio_ui::primitives::{IconButton, InputShell};
use folio_ui::{IconName, tokens};
use gpui::prelude::*;
use gpui::{
    Bounds, Context, ElementInputHandler, Entity, EntityInputHandler, EventEmitter, FocusHandle, Focusable, KeyDownEvent,
    MouseButton, Pixels, Point, SharedString, UTF16Selection, Window, canvas, div, px,
};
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
        }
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
        *self.value = text.to_string();
        self.marked.clear();
        self.invalid = false;
        cx.emit(FieldEvent::Changed);
        cx.notify();
    }

    /// Empty the field, wiping the buffer, and hide the text again.
    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.value.clear();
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

    /// Remove the error look.
    pub fn clear_error(&mut self, cx: &mut Context<Self>) {
        if self.invalid {
            self.invalid = false;
            cx.notify();
        }
    }

    /// Whether the error look is shown.
    pub fn is_invalid(&self) -> bool {
        self.invalid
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

    fn insert(&mut self, text: &str, cx: &mut Context<Self>) {
        if self.disabled {
            return;
        }
        let room = self.max_chars.saturating_sub(self.len_chars());
        let clean: String = text
            .chars()
            .filter(|c| !c.is_control())
            .map(|c| if self.uppercase { c.to_ascii_uppercase() } else { c })
            .take(room)
            .collect();
        if clean.is_empty() {
            return;
        }
        self.value.push_str(&clean);
        self.invalid = false;
        cx.emit(FieldEvent::Changed);
        cx.notify();
    }

    fn backspace(&mut self, cx: &mut Context<Self>) {
        if self.disabled || self.value.pop().is_none() {
            return;
        }
        self.invalid = false;
        cx.emit(FieldEvent::Changed);
        cx.notify();
    }

    fn on_key(&mut self, ev: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let m = ev.keystroke.modifiers;
        match ev.keystroke.key.as_str() {
            "backspace" if m.control => {
                self.value.clear();
                self.invalid = false;
                cx.emit(FieldEvent::Changed);
                cx.notify();
            }
            "backspace" => self.backspace(cx),
            "enter" => cx.emit(FieldEvent::Submit),
            "escape" => cx.emit(FieldEvent::Escape),
            "v" if m.control => {
                if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
                    self.insert(&text, cx);
                }
            }
            _ => return,
        }
        cx.stop_propagation();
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
            format!("{}{}", &*self.value, self.marked).into()
        }
    }
}

impl EntityInputHandler for TextField {
    fn text_for_range(&mut self, _: Range<usize>, _: &mut Option<Range<usize>>, _: &mut Window, _: &mut Context<Self>) -> Option<String> {
        // Never expose what is typed to the platform.
        None
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        let n = self.value.encode_utf16().count();
        Some(UTF16Selection { range: n..n, reversed: false })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        (!self.marked.is_empty()).then(|| {
            let n = self.value.encode_utf16().count();
            n..n + self.marked.encode_utf16().count()
        })
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let m = std::mem::take(&mut self.marked);
        self.insert(&m, cx);
    }

    fn replace_text_in_range(&mut self, _: Option<Range<usize>>, new_text: &str, _: &mut Window, cx: &mut Context<Self>) {
        self.marked.clear();
        self.insert(new_text, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        new_text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked = new_text.chars().filter(|c| !c.is_control()).collect();
        cx.notify();
    }

    fn bounds_for_range(&mut self, _: Range<usize>, bounds: Bounds<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        Some(bounds)
    }

    fn character_index_for_point(&mut self, _: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.value.encode_utf16().count())
    }
}

impl Render for TextField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        let focused = self.focus.is_focused(window) && !self.disabled;
        let empty = self.value.is_empty() && self.marked.is_empty();
        let me: Entity<Self> = cx.entity();
        let focus = self.focus.clone();
        let text = div()
            .flex()
            .items_center()
            .justify_end()
            .size_full()
            .overflow_hidden()
            .whitespace_nowrap()
            .when(self.mono, |d| d.font_family(t.mono.clone()))
            .child(div().text_color(if empty { t.text_faint } else { t.text }).child(if empty {
                self.placeholder.clone()
            } else {
                self.shown_text()
            }))
            .when(focused && !empty, |d| d.child(div().flex_none().w(px(1.)).h(t.text_md * 1.15).ml(px(1.)).bg(t.accent)));
        // Placeholder left-aligned, typed text right-aligned (so the end stays visible).
        let text = text.justify_start();
        let input = canvas(|_, _, _| (), move |bounds, _, window, cx| {
            window.handle_input(&focus, ElementInputHandler::new(bounds, me.clone()), cx);
        })
        .absolute()
        .size_full();
        let content = div().relative().w_full().h_full().child(text).child(input);
        let mut shell = InputShell::new(gpui::ElementId::Name(self.id.clone()))
            .focused(focused)
            .invalid(self.invalid)
            .disabled(self.disabled)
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
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| this.focus.focus(window, cx)))
            .cursor_text()
            .child(shell);
        if self.shake_epoch > 0 {
            folio_ui::motion::shake(frame, folio_ui::motion::replay_id("field-shake", self.shake_epoch), &t).into_any_element()
        } else {
            frame.into_any_element()
        }
    }
}
