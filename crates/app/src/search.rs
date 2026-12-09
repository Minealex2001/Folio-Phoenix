//! Ctrl+K / Ctrl+P overlay: type, see results from the store's FTS5 index
//! (queried on the background executor, debounced), Enter or click opens.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use gpui::{
    Context, Entity, EventEmitter, IntoElement, MouseButton, Render, SharedString, Subscription, Task,
    Window, div, prelude::*, px,
};

use crate::editor::{EditorEvent, Nav, TextEditor};
use crate::opener::open_reader;
use crate::theme::Theme;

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
    task: Option<Task<()>>,
    _sub: Subscription,
}

impl EventEmitter<SearchEvent> for SearchView {}

impl SearchView {
    pub fn new(
        db: PathBuf,
        titles: HashMap<String, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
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
            task: None,
            _sub: sub,
        }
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
                        this.message = hits.is_empty().then(|| "No results".to_string());
                        this.hits = hits
                            .into_iter()
                            .map(|h| Hit {
                                title: this.titles.get(&h.page_id).cloned().unwrap_or_else(|| "Untitled".into()),
                                page_id: h.page_id,
                                block_id: h.block_id,
                                snippet: h.snippet,
                            })
                            .collect();
                        this.selected = 0;
                    }
                    Err(e) => {
                        this.hits.clear();
                        this.message = Some(format!("Search failed: {e}"));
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
        let theme = cx.global::<Theme>();
        let empty_query = self.editor.read(cx).text().trim().is_empty();
        let rows: Vec<_> = self
            .hits
            .iter()
            .enumerate()
            .map(|(i, h)| {
                let selected = i == self.selected;
                div()
                    .id(("hit", i))
                    .px(px(12.))
                    .py(px(6.))
                    .rounded(theme.radius_small)
                    .cursor_pointer()
                    .when(selected, |d| d.bg(theme.sidebar_selected))
                    .hover(|s| s.bg(theme.sidebar_hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.selected = i;
                        this.open_selected(cx);
                    }))
                    .child(div().truncate().child(SharedString::from(h.title.clone())))
                    .when(h.block_id.is_some(), |d| {
                        d.child(
                            div()
                                .truncate()
                                .text_size(theme.small_size)
                                .text_color(theme.text_muted)
                                .child(SharedString::from(h.snippet.replace('\n', " "))),
                        )
                    })
            })
            .collect();
        div()
            .absolute()
            .size_full()
            .bg(theme.backdrop)
            .flex()
            .flex_col()
            .items_center()
            .pt(px(90.))
            .on_mouse_down(MouseButton::Left, cx.listener(|_, _, _, cx| cx.emit(SearchEvent::Close)))
            .child(
                div()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .w(px(620.))
                    .max_h(px(520.))
                    .p(px(12.))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .rounded(theme.radius)
                    .bg(theme.overlay_bg)
                    .border_1()
                    .border_color(theme.border)
                    .child(div().px(px(4.)).child(self.editor.clone()))
                    .child(div().h(px(1.)).bg(theme.border))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .overflow_hidden()
                            .when(empty_query, |d| {
                                d.child(div().px(px(12.)).text_color(theme.text_faint).child("Type to search pages and blocks"))
                            })
                            .when_some(self.message.clone().filter(|_| !empty_query), |d, m| {
                                d.child(div().px(px(12.)).text_color(theme.text_faint).child(m))
                            })
                            .children(rows),
                    ),
            )
    }
}
