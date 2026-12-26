//! «Mover a…»: the dialog that moves a page (or a folder) under another page or folder, or to the
//! root of the notebook, at the end. A search field filters the destinations; the page itself and its
//! subpages are never offered (a page cannot go inside itself). Arrows choose, Enter moves, Escape closes.
//! The previous Folio had the same dialog («Mover», with the list of destinations).

use web_time::Duration;

use folio_ui::motion::Presence;
use folio_ui::overlays::{Dialog, DialogButton, DialogButtonKind};
use folio_ui::prelude::*;
use folio_ui::tokens;
use gpui::prelude::*;
use gpui::{Context, Entity, EventEmitter, Focusable, KeyDownEvent, ScrollHandle, SharedString, Subscription, Task, Window, div, px};

use crate::field::{FieldEvent, TextField};

/// The most destinations listed at once (the search narrows a big notebook down).
const MAX_SHOWN: usize = 300;

/// One place a page can go.
#[derive(Clone, Debug)]
pub struct Candidate {
    /// `None`: the root of the notebook.
    pub id: Option<String>,
    pub title: SharedString,
    pub emoji: Option<SharedString>,
    pub folder: bool,
    /// A section of the notebook (with sections the root is not offered: pages go inside sections).
    pub section: bool,
    pub depth: u32,
    /// «Padre › Abuelo» (empty at the root).
    pub path: SharedString,
    /// The page is already directly under it.
    pub current: bool,
}

pub enum MoveEvent {
    /// Move there (`None`: the root).
    Pick(Option<String>),
    /// The dialog is gone (after its leave animation).
    Closed,
}

pub struct MoveDialog {
    page_title: SharedString,
    subtitle: String,
    field: Entity<TextField>,
    all: Vec<Candidate>,
    /// Indices into `all` that match the search.
    shown: Vec<usize>,
    sel: usize,
    presence: Presence,
    focused: bool,
    scroll: ScrollHandle,
    task: Option<Task<()>>,
    _sub: Subscription,
}

impl EventEmitter<MoveEvent> for MoveDialog {}

/// Destinations that match `q` (already folded): all of them without a query, otherwise those whose
/// title (or path) contains it. The root is always first.
pub fn filter(all: &[Candidate], q: &str) -> Vec<usize> {
    let q = q.trim();
    all.iter()
        .enumerate()
        .filter(|(_, c)| {
            c.id.is_none() || q.is_empty() || crate::slash::fold(&c.title).contains(q) || crate::slash::fold(&c.path).contains(q)
        })
        .map(|(i, _)| i)
        .take(MAX_SHOWN)
        .collect()
}

impl MoveDialog {
    pub fn new(page_title: SharedString, all: Vec<Candidate>, cx: &mut Context<Self>) -> Self {
        let field = cx.new(|cx| TextField::plain("move-search", &folio_i18n::tr!("data-notebooks-move-search"), cx).icon(IconName::Search).max_chars(80));
        let sub = cx.subscribe(&field, |this, _, ev: &FieldEvent, cx| match ev {
            FieldEvent::Changed => this.refilter(cx),
            FieldEvent::Submit => this.pick_selected(cx),
            FieldEvent::Escape => this.close(cx),
        });
        let shown = filter(&all, "");
        // Start on the current parent's row when there is one, else on the first destination.
        let sel = shown.iter().position(|&i| all[i].current).unwrap_or(0);
        let mut me = Self {
            page_title,
            subtitle: folio_i18n::tr!("data-notebooks-move-sub"),
            field,
            all,
            shown,
            sel,
            presence: Presence::new(false),
            focused: false,
            scroll: ScrollHandle::new(),
            task: None,
            _sub: sub,
        };
        let hold = tokens(cx).motion_base;
        me.presence.set(true, hold, cx);
        me
    }

    pub fn subtitle(mut self, text: String) -> Self {
        self.subtitle = text;
        self
    }

    fn refilter(&mut self, cx: &mut Context<Self>) {
        let q = crate::slash::fold(self.field.read(cx).value());
        self.shown = filter(&self.all, &q);
        // With a query, the first match below the root is the likely one.
        let root_first = self.shown.first().is_some_and(|&i| self.all[i].id.is_none());
        self.sel = if q.trim().is_empty() { 0 } else { usize::from(root_first && self.shown.len() > 1) };
        self.scroll.scroll_to_item(self.sel);
        cx.notify();
    }

    fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.shown.is_empty() {
            return;
        }
        let n = self.shown.len() as isize;
        self.sel = (self.sel as isize + delta).clamp(0, n - 1) as usize;
        self.scroll.scroll_to_item(self.sel);
        cx.notify();
    }

    fn pick_selected(&mut self, cx: &mut Context<Self>) {
        let Some(&i) = self.shown.get(self.sel) else { return };
        self.pick(i, cx);
    }

    fn pick(&mut self, i: usize, cx: &mut Context<Self>) {
        if !self.presence.is_open() {
            return;
        }
        let Some(c) = self.all.get(i) else { return };
        cx.emit(MoveEvent::Pick(c.id.clone()));
        self.close(cx);
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        if !self.presence.is_open() {
            return;
        }
        let hold = tokens(cx).motion_base;
        self.presence.set(false, hold, cx);
        self.task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(hold + Duration::from_millis(40)).await;
            this.update(cx, |_, cx| cx.emit(MoveEvent::Closed)).ok();
        }));
    }
}

impl Render for MoveDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        if !self.presence.mounted() {
            return div().into_any_element();
        }
        if !self.focused {
            self.focused = true;
            let focus = self.field.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
        }
        let rows = self.shown.iter().enumerate().map(|(pos, &i)| {
            let c = &self.all[i];
            let icon = match (&c.id, c.folder) {
                (None, _) => IconName::House,
                _ if c.section => IconName::Layers,
                (_, true) => IconName::Folder,
                _ => IconName::FileText,
            };
            let label: SharedString = if c.id.is_none() {
                folio_i18n::tr!("data-notebooks-move-root").into()
            } else if c.title.trim().is_empty() {
                folio_i18n::tr!("common-untitled").into()
            } else {
                c.title.clone()
            };
            let title = div()
                .flex()
                .items_center()
                .gap(t.space_1_5)
                .min_w_0()
                .children(c.emoji.clone().map(|e| div().flex_none().child(folio_ui::Glyph::new(e).size(t.icon_md))))
                .child(div().min_w_0().truncate().child(label));
            let mut row = ListRow::new("").id(SharedString::from(format!("move-to-{pos}"))).rich_title(title);
            // A page with its own emoji shows it instead of the generic icon.
            if c.emoji.is_none() {
                row = row.icon(icon);
            }
            let mut row = row.selected(pos == self.sel).on_click(cx.listener(move |this, _, _, cx| this.pick(i, cx)));
            // The tree's indentation while nothing is searched; the path once results are mixed.
            let searching = !self.field.read(cx).value().trim().is_empty();
            if searching && !c.path.is_empty() {
                row = row.secondary(c.path.clone());
            }
            if c.current {
                row = row.trailing(div().text_size(t.text_xs).text_color(t.text_faint).child(folio_i18n::tr!("data-notebooks-move-current")));
            }
            // Under the root's row one level in; with sections (no root row) the sections start at the edge.
            let base = if self.all.first().is_some_and(|c| c.id.is_none()) { 1. } else { 0. };
            let indent = if searching || c.id.is_none() { px(0.) } else { t.tree_indent * (c.depth as f32 + base) };
            div().flex_none().pl(indent).child(row)
        });
        let list = div()
            .id("move-list")
            .track_scroll(&self.scroll)
            .h(px(320.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .rounded(t.radius_md)
            .border_1()
            .border_color(t.border_subtle)
            .p(t.space_1)
            .children(rows)
            .when(self.shown.iter().all(|&i| self.all[i].id.is_none()) && !self.field.read(cx).value().trim().is_empty(), |d| {
                d.child(
                    div()
                        .flex_none()
                        .p(t.space_3)
                        .text_size(t.text_sm)
                        .text_color(t.text_faint)
                        .child(folio_i18n::tr!("data-notebooks-move-none")),
                )
            });
        let cancel = DialogButton::new(folio_i18n::tr!("common-cancel")).on_click(cx.listener(|this, _, _, cx| this.close(cx)));
        let go =
            DialogButton::new(folio_i18n::tr!("data-notebooks-move-here")).kind(DialogButtonKind::Primary).on_click(cx.listener(|this, _, _, cx| this.pick_selected(cx)));
        Dialog::new(folio_i18n::tr!("data-notebooks-move-title", title = self.page_title.as_str()))
            .subtitle(self.subtitle.clone())
            .width(px(400.))
            .layer(true)
            .beside()
            .leaving(!self.presence.is_open())
            .epoch(self.presence.epoch())
            .on_backdrop_click(cx.listener(|this, _, _, cx| this.close(cx)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(t.space_2)
                    // Before the field: arrows choose the destination.
                    .capture_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| match ev.keystroke.key.as_str() {
                        "up" => {
                            this.step(-1, cx);
                            cx.stop_propagation();
                        }
                        "down" => {
                            this.step(1, cx);
                            cx.stop_propagation();
                        }
                        _ => {}
                    }))
                    .child(self.field.clone())
                    .child(list),
            )
            .action(cancel)
            .action(go)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(id: Option<&str>, title: &str, path: &str) -> Candidate {
        Candidate {
            id: id.map(str::to_string),
            title: title.to_string().into(),
            emoji: None,
            folder: false,
            section: false,
            depth: 0,
            path: path.to_string().into(),
            current: false,
        }
    }

    #[test]
    fn the_root_stays_and_the_search_ignores_case_and_accents() {
        let all = vec![c(None, "", ""), c(Some("a"), "Diseño", ""), c(Some("b"), "Notas", "Diseño"), c(Some("c"), "Otra", "")];
        assert_eq!(filter(&all, ""), [0, 1, 2, 3]);
        // «diseno» finds the page and the one under it (by its path)
        assert_eq!(filter(&all, &crate::slash::fold("DISENO")), [0, 1, 2]);
        assert_eq!(filter(&all, "zzz"), [0]);
    }
}
