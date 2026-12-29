//! The `/` menu inside columns and template buttons: the page's menu (`slash.rs`), limited to the
//! commands that make a block. Those a column writes itself (`BlockCaps::in_columns` in the registry) convert the one
//! being written; the others make a block of the page in that place (only in columns: see `crate::columns`). Typed
//! at the start of an inner block or after a space it opens under the caret; arrows move, Enter or
//! Tab converts, Esc closes, a click on an entry converts without taking the focus from the editor.

use folio_i18n::tr;
use std::collections::HashMap;
use web_time::Duration;

use folio_ui::motion::{Edge, leave, pop_in, replay_id};
use folio_ui::overlays::{MenuItem, MenuLabel};
use folio_ui::prelude::Menu;
use folio_ui::{IconName, tokens};
use gpui::{Anchor, AnyElement, Context, Edges, MouseButton, Window, anchored, deferred, div, point, prelude::*, px};

use super::{CompositeView, code_like, type_name};
use crate::history::{Caret, Class};
use crate::model::Kind;
use crate::slash;
use folio_core::extensions::{CommandDesc, Registry};

/// One entry of the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InnerItem {
    /// The `/` command (registry id).
    pub id: &'static str,
    /// Inner kind it converts to (a registered type that can live in columns).
    pub kind: &'static str,
    /// The column writes it itself.
    pub inside: bool,
    pub label: &'static str,
    pub icon: IconName,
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

/// The block type a command makes, and whether a column writes it itself. `any`: also if it does not. (No columns
/// inside columns from here: there is hardly room.)
fn column_type(reg: &'static Registry, cmd: &CommandDesc, any: bool) -> Option<(&'static str, bool)> {
    let t = reg.block_type(cmd.block_type()?)?;
    (t.caps.in_columns || any && t.type_name != folio_core::columns::LIST).then_some((t.type_name.as_str(), t.caps.in_columns))
}

/// Entries matching `query` (same rules as the page menu: label contains it or a keyword starts
/// with it, accents ignored), most recently used first.
pub fn filter(query: &str, recent: &HashMap<String, u32>, any: bool) -> Vec<InnerItem> {
    let reg = slash::registry();
    slash::filter_where(reg, query, recent, |c| column_type(reg, c, any).is_some())
        .into_iter()
        .filter_map(|it| {
            let (kind, inside) = column_type(reg, it.cmd, any)?;
            Some(InnerItem { id: it.id(), kind, inside, label: it.label(), icon: it.icon })
        })
        .collect()
}

impl CompositeView {
    pub(super) fn slash_items(&self) -> Vec<InnerItem> {
        self.slash.as_ref().map(|s| filter(&s.query, &self.slash_recent, self.mode == super::Mode::Columns && self.host.is_some())).unwrap_or_default()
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
                Some(it) => self.apply_slash(*it, window, cx),
                None => self.close_slash(cx),
            },
            MenuKey::Close => self.close_slash(cx),
            _ => {}
        }
    }

    /// Carry out an entry: the `/query` text goes and the inner block becomes `kind` (a divider
    /// typed after text goes below it, as in the page).
    pub(super) fn apply_slash(&mut self, item: InnerItem, window: &mut Window, cx: &mut Context<Self>) {
        let kind = item.kind;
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
        *self.slash_recent.entry(item.id.to_string()).or_insert(0) += 1;
        let now = self.now();
        cx.emit(super::CompositeEvent::Seal);
        if !item.inside {
            // An empty paragraph is what becomes the block; after some text, it goes below.
            let blank = crate::text::is_blank(&rest);
            let mut c = folio_interop::composite::Columns::load(&self.encode(), &mut String::new);
            let list = &mut c.columns[l].blocks;
            let at = if blank && list.len() > 1 {
                list.remove(ix);
                ix
            } else {
                list[ix].text = rest;
                ix + usize::from(!blank)
            };
            self.editing = None;
            cx.emit(super::CompositeEvent::Make { json: c.encode(), col: l, at, command: item.id });
            return;
        }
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
            menu = menu.entry(MenuLabel::new(tr!("editor-blocks-no-results")));
        } else {
            for i in slash::window(items.len(), selected, 9) {
                let it = items[i];
                menu = menu.entry(
                    MenuItem::new(it.label)
                        .id(("inner-slash", i))
                        .icon(it.icon)
                        .selected(i == selected)
                        .on_click(cx.listener(move |this, _, window, cx| this.apply_slash(it, window, cx))),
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
    use folio_interop::composite;

    #[test]
    fn only_the_kinds_a_column_holds() {
        let all = filter("", &HashMap::new(), false);
        let kinds: Vec<&str> = all.iter().map(|i| i.kind).collect();
        let any = filter("", &HashMap::new(), true);
        assert!(any.iter().any(|i| i.kind == "database" && !i.inside) && any.iter().all(|i| i.kind != "column_list"));
        assert_eq!(kinds.len(), composite::COLUMN_KINDS.len());
        for k in composite::COLUMN_KINDS {
            assert!(kinds.contains(&k), "{k}");
        }
        assert_eq!(kinds[0], "paragraph");
    }

    #[test]
    fn filters_like_the_page_menu() {
        let none = HashMap::new();
        let labels = |q: &str| filter(q, &none, false).iter().map(|i| i.label).collect::<Vec<_>>();
        assert!(labels("titulo").starts_with(&["Título 1", "Título 2", "Título 3"]));
        assert_eq!(labels("latex"), vec!["Ecuación"]);
        assert_eq!(labels("todo"), vec!["Casilla"]);
        assert!(labels("tabla").is_empty(), "not written in a column");
        assert!(!filter("tabla", &none, true).is_empty());
        assert!(labels("kanban").is_empty());
        let mut recent = HashMap::new();
        recent.insert("folio.command.quote".to_string(), 2);
        assert_eq!(filter("", &recent, false)[0].kind, "quote");
    }
}
