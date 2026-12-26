//! Where a quickly caught task goes: the page chosen last in this notebook on this device, or the inbox (as
//! the phone does, `Likes.into`). The chip at the end of the capture field shows it and changes it.

use std::collections::HashSet;
use std::sync::Arc;

use crate::writer::WriterHandle;
use folio_ui::motion::{Edge, slide_in};
use folio_ui::prelude::*;
use folio_ui::tokens;
use gpui::{AnyElement, App, ClickEvent, Context, Entity, Global, IntoElement, ParentElement, SharedString, Styled, Subscription, Window, deferred, div, prelude::*, px};

use crate::capture::CaptureField;
use crate::editor::{EditorEvent, TextEditor};
use crate::mention::{Directory, Hit};
use crate::screens::inbox_title;

/// In the notebook's `kv` table; `ui.` keys are of this device and nobody else gets them.
pub const KEY: &str = "ui.tasks_into";
/// Pages the list shows.
const SHOWN: usize = 8;

#[derive(Default)]
struct IntoGlobal {
    dir: Arc<Directory>,
    /// They only hold pages.
    sections: HashSet<String>,
    page: Option<String>,
    writer: Option<WriterHandle>,
}

impl Global for IntoGlobal {}

/// Another notebook is open, with the page it remembers.
pub fn opened(page: Option<String>, writer: WriterHandle, cx: &mut App) {
    cx.set_global(IntoGlobal { page: page.filter(|p| !p.is_empty()), writer: Some(writer), ..Default::default() });
}

/// Its pages, each time they change.
pub fn directory(dir: Arc<Directory>, sections: HashSet<String>, cx: &mut App) {
    let g = cx.default_global::<IntoGlobal>();
    (g.dir, g.sections) = (dir, sections);
}

/// The page tasks go to. `None`: the inbox, also when the page is gone.
pub fn chosen(cx: &App) -> Option<(String, String)> {
    let g = cx.try_global::<IntoGlobal>()?;
    let e = g.dir.get(g.page.as_deref()?)?;
    Some((e.id.clone(), e.display_title().to_string()))
}

/// Its name, as the interface calls it.
pub fn name(cx: &App) -> String {
    chosen(cx).map_or_else(inbox_title, |(_, t)| t)
}

fn choose(page: Option<String>, cx: &mut App) {
    let g = cx.default_global::<IntoGlobal>();
    g.page = page;
    let bytes = g.page.clone().unwrap_or_default().into_bytes();
    if let Some(w) = &g.writer {
        // Losing it only means the inbox next time.
        let _ = w.run_job("destino de tareas", move |s| s.kv_set(KEY, &bytes));
    }
    cx.refresh_windows();
}

fn hits(q: &str, cx: &App) -> Vec<Hit> {
    let Some(g) = cx.try_global::<IntoGlobal>() else { return Vec::new() };
    pages(&g.dir, &g.sections, q)
}

fn pages(dir: &Directory, sections: &HashSet<String>, q: &str) -> Vec<Hit> {
    dir.search(q, SHOWN + sections.len()).into_iter().filter(|h| !sections.contains(&h.id)).take(SHOWN).collect()
}

/// The list while it is open.
pub struct Choosing {
    editor: Entity<TextEditor>,
    hits: Vec<Hit>,
    _sub: Subscription,
}

impl CaptureField {
    fn open_into(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let editor = cx.new(|cx| {
            let mut e = TextEditor::new(window, cx);
            e.set_placeholder(folio_i18n::tr!("cal-capture-into-search"));
            e
        });
        editor.update(cx, |e, cx| {
            e.load(String::new(), 0..0, window, cx);
            e.focus(window, cx);
        });
        let sub = cx.subscribe_in(&editor, window, |this, ed, ev: &EditorEvent, window, cx| match ev {
            EditorEvent::Edited { .. } => {
                let q = ed.read(cx).text().to_string();
                let found = hits(&q, cx);
                if let Some(c) = &mut this.choosing {
                    c.hits = found;
                }
                cx.notify();
            }
            EditorEvent::Enter => {
                // With nothing written, Enter leaves it as it is.
                let first = this.choosing.as_ref().and_then(|c| c.hits.first()).map(|h| h.id.clone()).filter(|_| !ed.read(cx).text().trim().is_empty());
                match first {
                    Some(id) => this.pick_into(Some(id), window, cx),
                    None => this.close_into(window, cx),
                }
            }
            EditorEvent::Escape => this.close_into(window, cx),
            _ => {}
        });
        self.choosing = Some(Choosing { editor, hits: hits("", cx), _sub: sub });
        cx.notify();
    }

    fn close_into(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.choosing = None;
        self.focus(window, cx);
        cx.notify();
    }

    fn pick_into(&mut self, page: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        choose(page, cx);
        self.close_into(window, cx);
    }

    /// «Bandeja de entrada ⌄», at the end of the field.
    pub(crate) fn into_chip(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx).clone();
        let page = chosen(cx);
        let title = name(cx);
        let open = self.choosing.is_some();
        folio_ui::tap(SharedString::from(format!("{}-into", self.id)))
            .flex()
            .flex_none()
            .items_center()
            .gap(t.space_1)
            .max_w(px(190.))
            .px(t.space_1_5)
            .py(t.space_0_5)
            .rounded(t.radius_sm)
            .text_size(t.text_xs)
            .text_color(if page.is_some() { t.text_strong } else { t.text_muted })
            .cursor_pointer()
            .when(open, |d| d.bg(t.surface_hover))
            .hover(|s| s.bg(t.surface_hover))
            .when(!open, |d| d.tooltip(Tooltip::text(folio_i18n::tr!("cal-capture-into", page = title.as_str()))))
            // The field keeps the cursor while this is pressed; the list, open, shuts itself before the click.
            .capture_any_mouse_down(cx.listener(|this, _, window, _| {
                window.prevent_default();
                this.into_was_open = this.choosing.is_some();
            }))
            .child(Icon::new(if page.is_some() { IconName::FileText } else { IconName::Inbox }).size(t.icon_xs).color(t.text_faint))
            .child(div().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().child(title))
            .child(Icon::new(IconName::ChevronDown).size(t.icon_xs).color(t.text_faint))
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| if this.into_was_open { this.close_into(window, cx) } else { this.open_into(window, cx) }))
            .into_any_element()
    }

    /// The pages, under the field.
    pub(crate) fn into_list(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let c = self.choosing.as_ref()?;
        let t = tokens(cx).clone();
        let now = chosen(cx).map(|(id, _)| id);
        let searching = !c.editor.read(cx).text().trim().is_empty();
        let mut list = div()
            .occlude()
            .capture_any_mouse_down(|_, window, _| window.prevent_default())
            .on_mouse_down_out(cx.listener(|this, _, window, cx| this.close_into(window, cx)))
            .w(px(300.))
            .p(t.space_1)
            .flex()
            .flex_col()
            .rounded(t.radius_md)
            .border_1()
            .border_color(t.border)
            .bg(t.surface_raised)
            .shadow_lg()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .px(t.space_2)
                    .py(t.space_1_5)
                    .child(Icon::new(IconName::Search).size(t.icon_sm).color(t.text_faint))
                    .child(div().flex_1().min_w_0().text_size(t.text_sm).child(c.editor.clone())),
            );
        let row = |key: String, icon: AnyElement, title: String, on: bool, page: Option<String>| {
            folio_ui::tap(SharedString::from(format!("{}-into-{key}", self.id)))
                .flex()
                .items_center()
                .gap(t.space_2)
                .px(t.space_2)
                .py(t.space_1_5)
                .rounded(t.radius_sm)
                .text_size(t.text_sm)
                .text_color(t.text)
                .cursor_pointer()
                .hover(|s| s.bg(t.surface_hover))
                .child(div().flex_none().w(t.icon_md).child(icon))
                .child(div().flex_1().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().child(title))
                .when(on, |d| d.child(Icon::new(IconName::Check).size(t.icon_sm).color(t.accent_text)))
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.pick_into(page.clone(), window, cx)))
        };
        if !searching {
            list = list.child(row("inbox".into(), Icon::new(IconName::Inbox).size(t.icon_sm).color(t.text_faint).into_any_element(), inbox_title(), now.is_none(), None));
        }
        for h in &c.hits {
            let icon = match &h.emoji {
                Some(e) => folio_ui::Glyph::new(e.clone()).size(t.icon_sm).into_any_element(),
                None => Icon::new(IconName::FileText).size(t.icon_sm).color(t.text_faint).into_any_element(),
            };
            let title = if h.title.trim().is_empty() { folio_i18n::tr!("common-untitled") } else { h.title.trim().to_string() };
            list = list.child(row(h.id.clone(), icon, title, now.as_deref() == Some(h.id.as_str()), Some(h.id.clone())));
        }
        if searching && c.hits.is_empty() {
            list = list.child(div().px(t.space_2).py(t.space_1_5).text_size(t.text_sm).text_color(t.text_faint).child(folio_i18n::tr!("cal-capture-into-none")));
        }
        let anim = slide_in(list, SharedString::from(format!("{}-into-in", self.id)), &t, Edge::Top, t.space_1, t.motion_fast);
        Some(deferred(div().absolute().top_full().right_0().mt(t.space_1).child(anim)).with_priority(2).into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mention::Entry;

    #[test]
    fn the_list_has_pages_and_not_the_sections_that_hold_them() {
        let dir = Directory::new([("s", "Trabajo"), ("a", "Trabajos del huerto"), ("b", "Árbol")].map(|(i, t)| Entry::new(i, t, None)).into());
        let sections = HashSet::from(["s".to_string()]);
        let ids = |q: &str| pages(&dir, &sections, q).into_iter().map(|h| h.id).collect::<Vec<_>>();
        assert_eq!(ids("trabajo"), ["a"]);
        assert_eq!(ids("arbol"), ["b"]);
        assert_eq!(ids("").len(), 2);
    }
}
