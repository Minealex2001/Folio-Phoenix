//! The `/` menu inside columns and template buttons: the page's menu (`slash.rs`), limited to the
//! kinds a column holds (`composite::COLUMN_KINDS`). Typed at the start of an inner block or after
//! a space it opens under the caret; arrows move, Enter or Tab converts, Esc closes, a click on an
//! entry converts without taking the focus from the editor.

use std::collections::HashMap;
use std::time::Duration;

use folio_interop::composite;
use folio_ui::motion::{Edge, leave, pop_in, replay_id};
use folio_ui::overlays::{MenuItem, MenuLabel};
use folio_ui::prelude::Menu;
use folio_ui::{IconName, tokens};
use gpui::{Anchor, AnyElement, Context, Edges, MouseButton, Window, anchored, deferred, div, point, prelude::*, px};

use super::{CompositeView, code_like, type_name};
use crate::history::{Caret, Class};
use crate::model::Kind;
use crate::slash::{self, SlashAction};

/// One entry of the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InnerItem {
    /// Inner kind it converts to (one of `composite::COLUMN_KINDS`).
    pub kind: &'static str,
    pub label: &'static str,
    pub icon: IconName,
    keywords: &'static str,
}

/// The open menu.
pub(super) struct InnerSlash {
    pub list: usize,
    pub uid: u64,
    /// Byte offset of the `/` in the inner block's text.
    pub start: usize,
    pub query: String,
    pub selected: usize,
}

/// The page menu's entry for each inner kind; the equation has its own (the page offers it elsewhere).
fn inner_kind(a: SlashAction) -> Option<&'static str> {
    Some(match a {
        SlashAction::Paragraph => "paragraph",
        SlashAction::H1 => "h1",
        SlashAction::H2 => "h2",
        SlashAction::H3 => "h3",
        SlashAction::Quote => "quote",
        SlashAction::Divider => "divider",
        SlashAction::Callout => "callout",
        SlashAction::Bullet => "bullet",
        SlashAction::Numbered => "numbered",
        SlashAction::Todo => "todo",
        SlashAction::Code => "code",
        _ => return None,
    })
}

const EQUATION: InnerItem = InnerItem { kind: "equation", label: "Ecuación", icon: IconName::Hash, keywords: "equation ecuacion latex formula matematicas math tex" };

/// Every entry, in the page menu's order (the equation after the code).
pub fn catalogue() -> Vec<InnerItem> {
    let mut v: Vec<InnerItem> = Vec::new();
    for it in slash::ITEMS {
        let Some(kind) = inner_kind(it.action) else { continue };
        v.push(InnerItem { kind, label: it.label, icon: it.icon, keywords: it.keywords });
        if kind == "code" {
            v.push(EQUATION);
        }
    }
    if !v.iter().any(|i| i.kind == "equation") {
        v.push(EQUATION);
    }
    debug_assert!(v.iter().all(|i| composite::column_kind_ok(i.kind)));
    v
}

/// Entries matching `query` (same rules as the page menu: label contains it or a keyword starts
/// with it, accents ignored), most recently used first.
pub fn filter(query: &str, recent: &HashMap<&'static str, u32>) -> Vec<InnerItem> {
    let q = slash::fold(query.trim());
    let mut hits: Vec<(usize, InnerItem)> = catalogue()
        .into_iter()
        .enumerate()
        .filter(|(_, it)| q.is_empty() || slash::fold(it.label).contains(&q) || slash::fold(it.keywords).split_whitespace().any(|k| k.starts_with(&q)))
        .collect();
    hits.sort_by_key(|(i, it)| {
        let prefix = q.is_empty() || slash::fold(it.label).starts_with(&q);
        (std::cmp::Reverse(recent.get(it.kind).copied().unwrap_or(0)), !prefix, *i)
    });
    hits.into_iter().map(|(_, it)| it).collect()
}

impl CompositeView {
    pub(super) fn slash_items(&self) -> Vec<InnerItem> {
        self.slash.as_ref().map(|s| filter(&s.query, &self.slash_recent)).unwrap_or_default()
    }

    pub(super) fn close_slash(&mut self, cx: &mut Context<Self>) {
        if self.slash.take().is_none() {
            return;
        }
        self.editor.update(cx, |e, _| e.set_menu_open(false));
        let hold = tokens(cx).motion_fast;
        self.slash_presence.set(false, hold, cx);
        cx.notify();
    }

    /// After an edit or a caret move: open, update or close the menu.
    pub(super) fn refresh_slash(&mut self, cx: &mut Context<Self>) {
        let Some((l, ix)) = self.editing_ix() else {
            self.close_slash(cx);
            return;
        };
        let b = &self.lists[l].blocks[ix];
        let uid = b.uid;
        let can = b.kind.is_text() && !code_like(b);
        let (text, sel) = {
            let e = self.editor.read(cx);
            (e.text().to_string(), e.selection())
        };
        let trig = if can && sel.is_empty() { slash::trigger(&text, sel.end) } else { None };
        match (trig, self.slash.as_mut()) {
            (Some((start, query)), Some(s)) if s.list == l && s.uid == uid && s.start == start => {
                if s.query != query {
                    s.query = query;
                    s.selected = 0;
                    cx.notify();
                }
            }
            (Some((start, query)), _) => {
                self.slash = Some(InnerSlash { list: l, uid, start, query, selected: 0 });
                self.editor.update(cx, |e, _| e.set_menu_open(true));
                let hold = tokens(cx).motion_fast;
                if self.slash_presence.is_open() {
                    self.slash_presence.set(false, Duration::ZERO, cx);
                }
                self.slash_presence.set(true, hold, cx);
                cx.notify();
            }
            (None, _) => self.close_slash(cx),
        }
    }

    pub(super) fn on_slash_key(&mut self, key: crate::editor::MenuKey, window: &mut Window, cx: &mut Context<Self>) {
        use crate::editor::MenuKey;
        let items = self.slash_items();
        let Some(s) = self.slash.as_mut() else {
            self.editor.update(cx, |e, _| e.set_menu_open(false));
            return;
        };
        match key {
            MenuKey::Up if !items.is_empty() => {
                s.selected = (s.selected + items.len() - 1) % items.len();
                cx.notify();
            }
            MenuKey::Down if !items.is_empty() => {
                s.selected = (s.selected + 1) % items.len();
                cx.notify();
            }
            MenuKey::Accept => match items.get(s.selected) {
                Some(it) => self.apply_slash(it.kind, window, cx),
                None => self.close_slash(cx),
            },
            MenuKey::Close => self.close_slash(cx),
            _ => {}
        }
    }

    /// Carry out an entry: the `/query` text goes and the inner block becomes `kind` (a divider
    /// typed after text goes below it, as in the page).
    pub(super) fn apply_slash(&mut self, kind: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = self.slash.as_ref() else { return };
        let (l, uid, start) = (s.list, s.uid, s.start);
        self.close_slash(cx);
        let Some(d) = self.lists.get(l) else { return };
        let Some(ix) = d.index_of(uid) else { return };
        let (text, sel) = {
            let e = self.editor.read(cx);
            (e.text().to_string(), e.selection())
        };
        let start = crate::text::clamp_char(&text, start.min(text.len()));
        let end = crate::text::clamp_char(&text, sel.end.clamp(start, text.len()));
        let rest = format!("{}{}", &text[..start], &text[end..]);
        *self.slash_recent.entry(kind).or_insert(0) += 1;
        let now = self.now();
        cx.emit(super::CompositeEvent::Seal);
        let d = &mut self.lists[l];
        if d.edit_text(ix, &rest, sel.clone(), start..start, false, now) {
            d.blocks[ix].refresh();
        }
        if kind == "divider" {
            let blank = crate::text::is_blank(&rest);
            let at = if blank {
                // The block itself becomes the divider.
                let mut nb = d.blocks[ix].clone();
                nb.set_kind(Kind::Divider);
                nb.source.clear();
                nb.checked = false;
                nb.refresh();
                let caret = Caret { uid, sel: 0..0 };
                d.splice(ix, 1, vec![nb], caret.clone(), caret, Class::Discrete, now);
                ix
            } else {
                let nb = d.new_block(Kind::Divider, 0, String::new());
                d.insert_after(Some(ix), nb, now);
                ix + 1
            };
            // Something to type into after it, as in the page.
            let next_ok = d.blocks.get(at + 1).is_some_and(|b| b.kind.is_text());
            let target = if next_ok {
                Some(d.blocks[at + 1].uid)
            } else {
                let nb = d.new_block(Kind::Paragraph, 0, String::new());
                d.insert_after(Some(at), nb, now).map(|e| e.caret.uid)
            };
            self.editing = None;
            self.commit(false, cx);
            if let Some(t) = target {
                self.mark_appeared(l, Some(t));
                self.start_inner(l, t, 0..0, false, window, cx);
            }
            return;
        }
        if type_name(&self.lists[l].blocks[ix]) == kind {
            self.commit(false, cx);
            self.start_inner(l, uid, start..start, false, window, cx);
            return;
        }
        self.set_kind(l, uid, kind, window, cx);
        if matches!(kind, "code" | "equation") {
            let len = self.lists[l].blocks.get(ix).map_or(0, |b| b.source.len());
            self.start_inner(l, uid, len..len, false, window, cx);
        } else {
            self.start_inner(l, uid, start..start, false, window, cx);
        }
    }

    /// The menu under the caret (deferred above everything, like the page's).
    pub(super) fn render_slash(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.slash_presence.mounted() {
            return None;
        }
        let t = tokens(cx).clone();
        let items = if self.slash.is_some() { self.slash_items() } else { self.slash_last.clone() };
        let selected = self.slash.as_ref().map_or(self.slash_last_sel, |s| s.selected);
        self.slash_last = items.clone();
        self.slash_last_sel = selected;
        let mut menu = Menu::new().width(t.menu_width + t.space_8);
        if items.is_empty() {
            menu = menu.entry(MenuLabel::new("Sin resultados"));
        } else {
            for i in slash::window(items.len(), selected, 9) {
                let it = items[i];
                menu = menu.entry(
                    MenuItem::new(it.label)
                        .id(("inner-slash", i))
                        .icon(it.icon)
                        .selected(i == selected)
                        .on_click(cx.listener(move |this, _, window, cx| this.apply_slash(it.kind, window, cx))),
                );
            }
        }
        let pos = self.editor.read(cx).caret_bounds().map(|b| point(b.left(), b.bottom() + t.space_1)).unwrap_or(self.slash_anchor);
        self.slash_anchor = pos;
        let epoch = self.slash_presence.epoch();
        // A press on an entry must not take the focus from the editor (it would stop editing and
        // close the menu before the click lands).
        let wrapper = div()
            .occlude()
            .capture_any_mouse_down(|_, window, _| window.prevent_default())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(menu);
        let body = if self.slash_presence.is_open() {
            pop_in(wrapper, replay_id("inner-slash-in", epoch), &t).into_any_element()
        } else {
            leave(wrapper, replay_id("inner-slash-out", epoch), &t, Edge::Bottom, px(6.)).into_any_element()
        };
        Some(deferred(anchored().position(pos).anchor(Anchor::TopLeft).snap_to_window_with_margin(Edges::all(t.space_2)).child(body)).with_priority(2).into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_kinds_a_column_holds() {
        let all = catalogue();
        let kinds: Vec<&str> = all.iter().map(|i| i.kind).collect();
        assert_eq!(kinds.len(), composite::COLUMN_KINDS.len());
        for k in composite::COLUMN_KINDS {
            assert!(kinds.contains(&k), "{k}");
        }
        assert_eq!(kinds[0], "paragraph");
    }

    #[test]
    fn filters_like_the_page_menu() {
        let none = HashMap::new();
        let labels = |q: &str| filter(q, &none).iter().map(|i| i.label).collect::<Vec<_>>();
        assert!(labels("titulo").starts_with(&["Título 1", "Título 2", "Título 3"]));
        assert_eq!(labels("latex"), vec!["Ecuación"]);
        assert_eq!(labels("todo"), vec!["Tarea"]);
        assert!(labels("tabla").is_empty(), "no tables in a column");
        assert!(labels("kanban").is_empty());
        let mut recent = HashMap::new();
        recent.insert("quote", 2);
        assert_eq!(filter("", &recent)[0].kind, "quote");
    }
}
