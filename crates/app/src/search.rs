//! Ctrl+K / Ctrl+P overlay: type, see results from the store's FTS5 index
//! (queried on the background executor, debounced), Enter or click opens.
//! Drawn with the design system's `CommandPalette` inside a fading backdrop.

use std::collections::HashMap;
use std::path::PathBuf;
use web_time::Duration;

use folio_ui::motion::{Edge, anim, fade_in, leave};
use folio_ui::overlays::{CommandPalette, PaletteItem};
use folio_ui::{IconName, tokens};
use gpui::{
    AnimationExt, Context, Entity, EventEmitter, IntoElement, Render, SharedString, Subscription, Task, Window, deferred, div,
    prelude::*, px,
};

use crate::cal_home::EventHit;
use crate::clock::Clock;
use crate::editor::{EditorEvent, Nav, TextEditor};
use crate::opener::open_reader;

const MAX_HITS: usize = 30;
const DEBOUNCE: Duration = Duration::from_millis(120);

/// Things the palette can do besides opening a page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    /// The notebook graph.
    Graph,
    /// The gallery of templates.
    Templates,
    /// Not in a browser.
    Music,
}

/// Commands offered for what has been typed (all of them while it is empty).
fn commands_for(query: &str) -> Vec<(Command, &'static str, IconName)> {
    let q = crate::graph_model::fold(query.trim());
    let all = [(Command::Graph, "shell-search-graph-view", folio_i18n::tr_static!("shell-search-graph-view"), IconName::GitBranch), (Command::Templates, "tpl-title", folio_i18n::tr_static!("tpl-title"), IconName::LayoutGrid), (Command::Music, "music-title", folio_i18n::tr_static!("music-title"), IconName::Music)];
    // Matches the name in both languages («grafo» finds it in English too).
    all.into_iter()
        .filter(|c| c.0 != Command::Music || !cfg!(target_arch = "wasm32"))
        .filter(|(_, id, label, _)| {
            q.is_empty()
                || crate::graph_model::fold(label).contains(&q)
                || folio_i18n::Lang::ALL.iter().any(|l| crate::graph_model::fold(&folio_i18n::tr_in(*l, id, None)).contains(&q))
        })
        .map(|(c, _, label, icon)| (c, label, icon))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn result_icons() {
        let page = PageLook::default();
        assert_eq!(hit_icon(false, &page), (IconName::FileText, None));
        assert_eq!(hit_icon(true, &PageLook { folder: true, ..Default::default() }), (IconName::Type, None));
        let folder = PageLook { folder: true, ..Default::default() };
        assert_eq!(hit_icon(false, &folder), (IconName::Folder, None));
        let e = PageLook { emoji: Some("🥘".into()), ..Default::default() };
        // the section comes first, the hits move along with the text
        let (d, h) = hit_detail(Some("🧭 Producto"), "el plan".into(), vec![3..7], None);
        assert_eq!(d, "🧭 Producto · el plan");
        assert_eq!(&d[h[0].clone()], "plan");
        assert_eq!(hit_detail(Some("S"), String::new(), vec![], Some("Carpeta")).0, "S · Carpeta");
        assert_eq!(hit_detail(None, String::new(), vec![], None).0, "");
        assert_eq!(hit_icon(false, &e).1.as_deref(), Some("🥘"));
    }
}

pub enum SearchEvent {
    Close,
    Command(Command),
    /// «Preguntar a Quill» with what is typed (empty: just open it).
    AskQuill(String),
    Open { page_id: String, block_id: Option<String> },
    /// Open the calendar on `day` with the detail card of the item `key`.
    OpenEvent { day: i64, key: String },
}

struct Hit {
    page_id: String,
    block_id: Option<String>,
    /// What matched is the page's description, tags or properties: shown like the text of a block.
    about: bool,
    title: String,
    snippet: String,
    emoji: Option<SharedString>,
    folder: bool,
    section: Option<String>,
    is_section: bool,
}

/// What the palette shows of a page besides the hit: its shown title, its own icon and whether it is a
/// folder (a folder opens in the tree).
#[derive(Clone, Debug, Default)]
pub struct PageLook {
    pub title: String,
    pub emoji: Option<SharedString>,
    pub folder: bool,
    /// The section the page is in («🧭 Producto»), shown first in its detail; a section itself has none.
    pub section: Option<String>,
    /// It is a section itself.
    pub is_section: bool,
}

/// A result's detail: its section first, then the snippet (with the hits moved along) or what it is.
pub(crate) fn hit_detail(section: Option<&str>, snippet: String, hits: Vec<std::ops::Range<usize>>, kind: Option<&str>) -> (String, Vec<std::ops::Range<usize>>) {
    let rest = if snippet.is_empty() { kind.unwrap_or_default().to_string() } else { snippet };
    let Some(sec) = section else { return (rest, hits) };
    if rest.is_empty() {
        return (sec.to_string(), Vec::new());
    }
    let head = format!("{sec} · ");
    let n = head.len();
    (head + &rest, hits.into_iter().map(|r| r.start + n..r.end + n).collect())
}

/// The icon of a result row: a block hit shows the text icon; a page its emoji, else a folder or a page.
pub(crate) fn hit_icon(block: bool, look: &PageLook) -> (IconName, Option<SharedString>) {
    if block {
        return (IconName::Type, None);
    }
    match (&look.emoji, look.folder) {
        (Some(e), _) => (if look.folder { IconName::Folder } else { IconName::FileText }, Some(e.clone())),
        (None, true) if look.is_section => (IconName::Layers, None),
        (None, true) => (IconName::Folder, None),
        (None, false) => (IconName::FileText, None),
    }
}

pub struct SearchView {
    editor: Entity<TextEditor>,
    db: PathBuf,
    titles: HashMap<String, PageLook>,
    hits: Vec<Hit>,
    events: Vec<EventHit>,
    /// Today's year, for dates in the event rows.
    year: i64,
    selected: usize,
    message: Option<String>,
    generation: u64,
    /// The generation the hits on screen belong to.
    loaded: u64,
    /// Offer «Preguntar a Quill» as the last entry.
    quill: bool,
    leaving: bool,
    task: Option<Task<()>>,
    _sub: Subscription,
}

impl EventEmitter<SearchEvent> for SearchView {}

impl SearchView {
    pub fn new(db: PathBuf, titles: HashMap<String, PageLook>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let editor = cx.new(|cx| TextEditor::new(window, cx));
        editor.update(cx, |e, cx| {
            e.load(String::new(), 0..0, window, cx);
            e.focus(window, cx);
        });
        let sub = cx.subscribe_in(&editor, window, |this, _, ev: &EditorEvent, _, cx| match ev {
            EditorEvent::Edited { .. } => this.schedule(cx),
            EditorEvent::Escape => cx.emit(SearchEvent::Close),
            EditorEvent::Enter => this.open_selected(cx),
            EditorEvent::Nav(Nav::Up(_)) => this.step(-1, cx),
            EditorEvent::Nav(Nav::Down(_)) => this.step(1, cx),
            _ => {}
        });
        Self {
            editor,
            db,
            titles,
            hits: Vec::new(),
            events: Vec::new(),
            year: folio_store::queries::civil_from_days(Clock::now().today()).0,
            selected: 0,
            message: None,
            generation: 0,
            loaded: 0,
            quill: false,
            leaving: false,
            task: None,
            _sub: sub,
        }
    }

    /// Offer «Preguntar a Quill» (Quill can be used in this notebook).
    pub fn offer_quill(mut self, on: bool) -> Self {
        self.quill = on;
        self
    }

    /// Play the leave animation (the owner unmounts the view afterwards).
    pub fn set_leaving(&mut self, cx: &mut Context<Self>) {
        self.leaving = true;
        cx.notify();
    }

    fn commands(&self, cx: &Context<Self>) -> Vec<(Command, &'static str, IconName)> {
        commands_for(&self.editor.read(cx).text().to_string())
    }

    fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        let total = self.commands(cx).len() + self.hits.len() + self.events.len() + usize::from(self.quill);
        if total == 0 {
            return;
        }
        self.selected = (self.selected as isize + delta).clamp(0, total as isize - 1) as usize;
        cx.notify();
    }

    fn open_selected(&mut self, cx: &mut Context<Self>) {
        let cmds = self.commands(cx);
        if let Some((c, _, _)) = cmds.get(self.selected) {
            cx.emit(SearchEvent::Command(*c));
            return;
        }
        let at = self.selected - cmds.len().min(self.selected);
        if let Some(h) = self.hits.get(at) {
            cx.emit(SearchEvent::Open { page_id: h.page_id.clone(), block_id: h.block_id.clone() });
        } else if let Some(e) = self.events.get(at - self.hits.len()) {
            cx.emit(SearchEvent::OpenEvent { day: e.day, key: e.key.clone() });
        } else if self.quill && self.loaded == self.generation {
            // (not while the results are on their way: Enter was meant for them)
            cx.emit(SearchEvent::AskQuill(self.editor.read(cx).text().trim().to_string()));
        }
    }

    fn schedule(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        let generation = self.generation;
        let query = self.editor.read(cx).text().to_string();
        let db = self.db.clone();
        // Replacing the task cancels the previous (not yet run) query.
        self.task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(DEBOUNCE).await;
            let result = cx
                .background_spawn(async move {
                    let s = open_reader(&db).map_err(|e| format!("{e:#}"))?;
                    // Words being typed match the start of words («Vac» finds «Vacía»).
                    let pages = s.search(&folio_store::search::as_you_type(&query), MAX_HITS).map_err(|e| format!("{e:#}"))?;
                    // A calendar that cannot be read only leaves the events out.
                    let events = crate::cal_home::search_events(&s, &query, &Clock::now(), &crate::cal_data::offset_at, crate::cal_home::MAX_EVENT_HITS)
                        .unwrap_or_default();
                    Ok::<_, String>((pages, events))
                })
                .await;
            this.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                this.loaded = generation;
                match result {
                    Ok((hits, events)) => {
                        this.message = (hits.is_empty() && events.is_empty()).then(|| folio_i18n::tr!("shell-settings-no-results"));
                        this.events = events;
                        this.year = folio_store::queries::civil_from_days(Clock::now().today()).0;
                        this.hits = hits
                            .into_iter()
                            .map(|h| {
                                let look = this.titles.get(&h.page_id).cloned().unwrap_or_else(|| PageLook { title: folio_i18n::tr!("common-untitled"), ..Default::default() });
                                Hit {
                                title: look.title,
                                emoji: look.emoji,
                                folder: look.folder,
                                section: look.section,
                                is_section: look.is_section,
                                page_id: h.page_id,
                                block_id: h.block_id,
                                about: h.about,
                                snippet: h.snippet,
                            }})
                            .collect();
                        this.selected = 0;
                    }
                    Err(e) => {
                        this.hits.clear();
                        this.events.clear();
                        this.message = Some(folio_i18n::tr!("shell-search-failed", error = e.to_string()));
                    }
                }
                cx.notify();
            })
            .ok();
        }));
    }
}

impl Render for SearchView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        folio_ui::overlays::mark_modal(window, cx);
        let empty_query = self.editor.read(cx).text().trim().is_empty();
        let mut palette = CommandPalette::new(folio_i18n::tr!("shell-search-placeholder"))
            .input(self.editor.clone())
            .still();
        if t.phone.is_none() {
            palette = palette.footer(folio_i18n::tr!("shell-search-footer"));
        }
        if empty_query {
            palette = palette.message(folio_i18n::tr!("shell-search-type-to-search"));
        } else if let Some(m) = self.message.clone() {
            palette = palette.message(m);
        }
        let cmds = self.commands(cx);
        for (i, (cmd, label, icon)) in cmds.iter().enumerate() {
            let cmd = *cmd;
            palette = palette.item(
                PaletteItem::new(*icon, SharedString::from(*label))
                    .detail(folio_i18n::tr!("shell-search-command"))
                    .selected(i == self.selected)
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(SearchEvent::Command(cmd)))),
            );
        }
        let off = cmds.len();
        if !empty_query {
            for (i, h) in self.hits.iter().enumerate() {
                let i = i + off;
                let (detail, hits) = if h.block_id.is_some() || h.about { folio_store::search::split_hits(&crate::composite_view::tidy_snippet(&h.snippet).unwrap_or_else(|| h.snippet.clone()).replace('\n', " ")) } else { (String::new(), Vec::new()) };
                let look = PageLook { title: String::new(), emoji: h.emoji.clone(), folder: h.folder, section: None, is_section: h.is_section };
                let (icon, emoji) = hit_icon(h.block_id.is_some(), &look);
                let mut item = PaletteItem::new(icon, SharedString::from(h.title.clone()))
                .emoji(emoji)
                .selected(i == self.selected)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.selected = i;
                    this.open_selected(cx);
                }));
                let kind = match (h.is_section, h.folder) {
                    _ if h.block_id.is_some() => None,
                    (true, _) => Some(folio_i18n::tr_static!("shell-search-section")),
                    (_, true) => Some(folio_i18n::tr_static!("shell-search-folder")),
                    _ => None,
                };
                let (detail, hits) = hit_detail(h.section.as_deref(), detail, hits, kind);
                if !detail.is_empty() {
                    item = item.detail_hits(detail, hits);
                }
                palette = palette.item(item);
            }
            let off = off + self.hits.len();
            for (j, e) in self.events.iter().enumerate() {
                let i = j + off;
                let mut detail = crate::cal_home::hit_when(e, self.year);
                if !e.place.is_empty() {
                    detail = format!("{detail} · {}", e.place.replace('\n', " "));
                }
                let mut item = PaletteItem::new(IconName::Calendar, SharedString::from(e.title.clone()))
                    .detail(detail)
                    .selected(i == self.selected)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.selected = i;
                        this.open_selected(cx);
                    }));
                if j == 0 {
                    item = item.section(folio_i18n::tr!("shell-home-legend-events"));
                }
                palette = palette.item(item);
            }
        }
        if self.quill {
            let i = off + if empty_query { 0 } else { self.hits.len() + self.events.len() };
            let typed = self.editor.read(cx).text().trim().to_string();
            let label = if typed.is_empty() { folio_i18n::tr!("shell-search-ask-quill") } else { folio_i18n::tr!("shell-search-ask-quill-typed", text = typed.as_str()) };
            palette = palette.item(
                PaletteItem::new(IconName::Quill, SharedString::from(label))
                    .detail("Quill")
                    .selected(i == self.selected)
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(SearchEvent::AskQuill(typed.clone())))),
            );
        }
        let card = div()
            .id("search-card")
            .occlude()
            .max_h(px(560.))
            .child(palette);
        let backdrop = div()
            .id("search-backdrop")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .flex()
            .flex_col()
            .items_center()
            .pt(px(90.))
            .bg(t.backdrop)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(SearchEvent::Close)));
        let el = if self.leaving {
            let card = leave(card, "search-card-out", &t, Edge::Top, px(6.));
            backdrop
                .child(card)
                .with_animation("search-out", anim(&t, t.motion_base, t.ease_in), |e, v| e.opacity(1. - v))
                .into_any_element()
        } else {
            fade_in(backdrop.child(card), "search-in", &t).into_any_element()
        };
        deferred(el).with_priority(2)
    }
}
