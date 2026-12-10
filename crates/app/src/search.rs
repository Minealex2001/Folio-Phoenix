//! Ctrl+K / Ctrl+P overlay: type, see results from the store's FTS5 index
//! (queried on the background executor, debounced), Enter or click opens.
//! Drawn with the design system's `CommandPalette` inside a fading backdrop.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use folio_ui::motion::{Edge, anim, fade_in, leave};
use folio_ui::overlays::{CommandPalette, PaletteItem};
use folio_ui::{IconName, tokens};
use gpui::{
    AnimationExt, Context, Entity, EventEmitter, IntoElement, Render, SharedString, Subscription, Task, Window, deferred, div,
    prelude::*, px,
};

use crate::editor::{EditorEvent, Nav, TextEditor};
use crate::opener::open_reader;

const MAX_HITS: usize = 30;
const DEBOUNCE: Duration = Duration::from_millis(120);

pub enum SearchEvent {
    Close,
    Open { page_id: String, block_id: Option<String> },
}

struct Hit {
    page_id: String,
    block_id: Option<String>,
    title: String,
    snippet: String,
}

pub struct SearchView {
    editor: Entity<TextEditor>,
    db: PathBuf,
    titles: HashMap<String, String>,
    hits: Vec<Hit>,
    selected: usize,
    message: Option<String>,
    generation: u64,
    leaving: bool,
    task: Option<Task<()>>,
    _sub: Subscription,
}

impl EventEmitter<SearchEvent> for SearchView {}

impl SearchView {
    pub fn new(db: PathBuf, titles: HashMap<String, String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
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
            selected: 0,
            message: None,
            generation: 0,
            leaving: false,
            task: None,
            _sub: sub,
        }
    }

    /// Play the leave animation (the owner unmounts the view afterwards).
    pub fn set_leaving(&mut self, cx: &mut Context<Self>) {
        self.leaving = true;
        cx.notify();
    }

    fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.hits.is_empty() {
            return;
        }
        self.selected = (self.selected as isize + delta).clamp(0, self.hits.len() as isize - 1) as usize;
        cx.notify();
    }

    fn open_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(h) = self.hits.get(self.selected) {
            cx.emit(SearchEvent::Open { page_id: h.page_id.clone(), block_id: h.block_id.clone() });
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
                    open_reader(&db).and_then(|s| s.search(&query, MAX_HITS)).map_err(|e| format!("{e:#}"))
                })
                .await;
            this.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                match result {
                    Ok(hits) => {
                        this.message = hits.is_empty().then(|| "Sin resultados".to_string());
                        this.hits = hits
                            .into_iter()
                            .map(|h| Hit {
                                title: this.titles.get(&h.page_id).cloned().unwrap_or_else(|| "Sin título".into()),
                                page_id: h.page_id,
                                block_id: h.block_id,
                                snippet: h.snippet,
                            })
                            .collect();
                        this.selected = 0;
                    }
                    Err(e) => {
                        this.hits.clear();
                        this.message = Some(format!("La búsqueda falló: {e}"));
                    }
                }
                cx.notify();
            })
            .ok();
        }));
    }
}

impl Render for SearchView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        let empty_query = self.editor.read(cx).text().trim().is_empty();
        let mut palette = CommandPalette::new("Buscar páginas y bloques…")
            .input(self.editor.clone())
            .footer("↑ ↓ para moverte · Enter para abrir · Esc para cerrar")
            .still();
        if empty_query {
            palette = palette.message("Escribe para buscar en páginas y bloques");
        } else if let Some(m) = self.message.clone() {
            palette = palette.message(m);
        }
        if !empty_query {
            for (i, h) in self.hits.iter().enumerate() {
                let detail = if h.block_id.is_some() { h.snippet.replace('\n', " ") } else { String::new() };
                let mut item = PaletteItem::new(
                    if h.block_id.is_some() { IconName::Type } else { IconName::FileText },
                    SharedString::from(h.title.clone()),
                )
                .selected(i == self.selected)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.selected = i;
                    this.open_selected(cx);
                }));
                if !detail.is_empty() {
                    item = item.detail(detail);
                }
                palette = palette.item(item);
            }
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
