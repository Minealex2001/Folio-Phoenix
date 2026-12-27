//! Ajustes › Atajos: press a shortcut and type the new one.

use folio_i18n::tr;
use folio_ui::forms::{SettingsGroup, SettingsRow, SettingsSection};
use folio_ui::IconName;
use folio_ui::primitives::{Button, IconButton, Kbd, Switch};
use folio_ui::{Tokens, tap};
use gpui::prelude::*;
use gpui::{AnyElement, Context, Keystroke, SharedString, Subscription, div};

use crate::global_keys::{self, Key};
use crate::keymap::{self, COMMANDS};
use crate::settings_view::SettingsView;

/// Which one: for any application, or in Folio.
type Which = (bool, &'static str);

#[derive(Default)]
pub struct Typing {
    now: Option<(Which, Subscription)>,
    /// Why what was typed is not it.
    refused: Option<(Which, String)>,
}

impl SettingsView {
    fn start_typing(&mut self, which: Which, cx: &mut Context<Self>) {
        let me = cx.weak_entity();
        // Before anybody else: what is typed is not carried out.
        let sub = cx.intercept_keystrokes(move |e, _, cx| {
            cx.stop_propagation();
            let k = e.keystroke.clone();
            me.update(cx, |this, cx| this.typed(k, cx)).ok();
        });
        global_keys::pause(cx);
        self.typing = Typing { now: Some((which, sub)), refused: None };
        cx.notify();
    }

    pub(crate) fn stop_typing(&mut self, cx: &mut Context<Self>) {
        self.typing.refused = None;
        if self.typing.now.take().is_some() {
            global_keys::set(&self.settings.global_shortcuts, cx);
            cx.notify();
        }
    }

    fn typed(&mut self, k: Keystroke, cx: &mut Context<Self>) {
        let Some((which, _)) = &self.typing.now else { return };
        let (global, id) = *which;
        // (only Ctrl, Alt… so far)
        if matches!(k.key.as_str(), "" | "control" | "alt" | "shift" | "platform" | "function" | "super" | "meta" | "cmd" | "ctrl") {
            return;
        }
        let plain = !k.modifiers.modified();
        if plain && k.key == "escape" {
            return self.stop_typing(cx);
        }
        let checked = if global { global_keys::check(&self.settings.global_shortcuts, id, &k) } else { keymap::check(id, &k) };
        if let Err(why) = checked {
            self.typing.refused = Some(((global, id), why.text()));
            return cx.notify();
        }
        let keys = keymap::canonical(&k);
        self.typing = Typing::default();
        self.change(
            |s| {
                if global {
                    s.global_shortcuts.insert(id.into(), Key { on: true, keys });
                } else {
                    s.shortcuts.insert(id.into(), keys);
                    s.shortcuts.retain(|_, k| !k.is_empty());
                }
            },
            cx,
        );
    }

    /// The keys of one, that are pressed to change them.
    fn keys_button(&self, which: Which, keys: &str, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let id = SharedString::from(format!("keys-{}-{}", which.0, which.1));
        if self.typing.now.as_ref().is_some_and(|(w, _)| *w == which) {
            let field = div()
                .id(id)
                .h(t.control_sm)
                .px(t.space_2)
                .flex()
                .items_center()
                .rounded(t.radius_sm)
                .border_1()
                .border_color(t.accent)
                .text_size(t.text_sm)
                .text_color(t.accent_text)
                .child(tr!("keys-press"))
                .on_mouse_down_out(cx.listener(|this, _, _, cx| this.stop_typing(cx)));
            return folio_ui::motion::tween_bool(field, SharedString::from(format!("keys-in-{}-{}", which.0, which.1)), t, true, t.motion_fast, 0., |d, v| d.opacity(v.clamp(0., 1.))).into_any_element();
        }
        if keys.is_empty() {
            return Button::new(id, tr!("keys-add")).ghost().sm().on_click(cx.listener(move |this, _, _, cx| this.start_typing(which, cx))).into_any_element();
        }
        let hover = t.surface_hover;
        tap(id)
            .h(t.control_sm)
            .px(t.space_1_5)
            .flex()
            .items_center()
            .gap(t.space_1)
            .rounded(t.radius_sm)
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .children(keymap::caps(keys).into_iter().map(Kbd::new))
            .on_click(cx.listener(move |this, _, _, cx| this.start_typing(which, cx)))
            .into_any_element()
    }

    /// Why it is not it, under its name.
    fn keys_note(&self, which: Which) -> Option<String> {
        self.typing.refused.as_ref().filter(|(w, _)| *w == which).map(|(_, why)| why.clone())
    }

    pub(crate) fn shortcuts_pane(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let mut out = div().flex().flex_col().gap(t.space_6);
        if global_keys::available() {
            let mut group = SettingsGroup::new();
            for (id, _) in global_keys::ALL {
                let key = global_keys::of(&self.settings.global_shortcuts, id);
                let which = (true, id);
                let mut row = SettingsRow::new(global_keys::label(id));
                let status = if key.on && self.typing.now.is_none() { global_keys::status(id) } else { Ok(None) };
                if let Some(note) = self.keys_note(which).or(status.clone().err()) {
                    row = row.description(note);
                } else if let Ok(Some(given)) = status {
                    row = row.description(tr!("keys-given", keys = given));
                }
                let mut control = div().flex().items_center().gap(t.space_3).child(self.keys_button(which, &key.keys, t, cx));
                if !key.keys.is_empty() {
                    let keys = key.keys.clone();
                    control = control.child(Switch::new(SharedString::from(format!("keys-on-{id}")), key.on).on_change(Self::bind(cx, move |this: &mut Self, on: bool, cx| {
                        let keys = keys.clone();
                        this.change(|s| drop(s.global_shortcuts.insert(id.into(), Key { on, keys })), cx);
                    })));
                }
                group = group.row(row.control(control));
            }
            out = out.child(SettingsSection::new(tr!("keys-anywhere")).child(group));
        }
        let mut group = SettingsGroup::new();
        for c in COMMANDS {
            let which = (false, c.id);
            let mut row = SettingsRow::new(c.label());
            if let Some(note) = self.keys_note(which) {
                row = row.description(note);
            }
            let control = div()
                .flex()
                .items_center()
                .gap(t.space_1)
                .when(c.is_changed(), |d| {
                    d.child(IconButton::new(SharedString::from(format!("keys-back-{}", c.id)), IconName::Undo2).sm().tooltip(tr!("keys-reset")).on_click(cx.listener(|this, _, _, cx| {
                        this.stop_typing(cx);
                        this.change(|s| drop(s.shortcuts.remove(c.id)), cx);
                    })))
                })
                .child(self.keys_button(which, &c.keys(), t, cx));
            group = group.row(row.control(control));
        }
        let changed = COMMANDS.iter().any(|c| c.is_changed());
        out = out.child(
            SettingsSection::new(tr!("keys-in-folio")).child(group).when(changed, |s| {
                s.child(div().flex().justify_end().child(Button::new("keys-reset-all", tr!("keys-reset-all")).ghost().sm().on_click(cx.listener(|this, _, _, cx| {
                    this.stop_typing(cx);
                    this.change(|s| s.shortcuts.clear(), cx);
                }))))
            }),
        );
        out.into_any_element()
    }
}
