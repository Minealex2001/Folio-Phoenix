//! The read-only preview of a page that opens beside the graph when a node is clicked.
//! The blocks are read on the background executor and drawn with the same read-only blocks the
//! version history uses; the first `PREVIEW_BLOCKS` are shown, the page itself shows the rest.

use folio_i18n::tr;
use std::path::PathBuf;

use folio_ui::prelude::*;
use folio_ui::tokens;
use gpui::{
    AnyElement, Context, EventEmitter, FontWeight, IntoElement, ParentElement, Render, SharedString, Styled, Task, Window, div,
    prelude::*, px,
};

use crate::history_view::read_only_block;
use crate::model::{DocBlock, prepare_blocks};
use crate::opener::open_reader;
use crate::theme::Theme;

/// Blocks drawn in the preview.
const PREVIEW_BLOCKS: usize = 150;

pub enum PreviewEvent {
    Open,
    Close,
}

pub struct PagePreview {
    page_id: String,
    title: SharedString,
    emoji: Option<String>,
    trail: SharedString,
    docs: Option<Vec<DocBlock>>,
    total: usize,
    error: Option<String>,
    scroll: gpui::ScrollHandle,
    _task: Task<()>,
}

impl EventEmitter<PreviewEvent> for PagePreview {}

impl PagePreview {
    pub fn new(db: PathBuf, page_id: String, title: String, emoji: Option<String>, trail: String, cx: &mut Context<Self>) -> Self {
        let id = page_id.clone();
        let task = cx.spawn(async move |this, cx| {
            let r = cx
                .background_spawn(async move {
                    let work = || -> anyhow::Result<(Vec<folio_core::Block>, usize)> {
                        let mut blocks = open_reader(&db)?.load_blocks(&id)?;
                        let total = blocks.len();
                        blocks.truncate(PREVIEW_BLOCKS);
                        Ok((blocks, total))
                    };
                    work().map_err(|e| format!("{e:#}"))
                })
                .await;
            this.update(cx, |this, cx| {
                match r {
                    Ok((blocks, total)) => {
                        this.total = total;
                        this.docs = Some(prepare_blocks(blocks));
                    }
                    Err(e) => this.error = Some(e),
                }
                cx.notify();
            })
            .ok();
        });
        Self {
            page_id,
            title: if title.trim().is_empty() { folio_i18n::tr!("common-untitled").into() } else { title.into() },
            emoji: emoji.filter(|e| !e.trim().is_empty()),
            trail: trail.into(),
            docs: None,
            total: 0,
            error: None,
            scroll: gpui::ScrollHandle::new(),
            _task: task,
        }
    }

    pub fn page_id(&self) -> &str {
        &self.page_id
    }
}

impl Render for PagePreview {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        let lead: AnyElement = match &self.emoji {
            Some(e) => div().flex_none().text_size(t.text_xl).child(folio_ui::Glyph::new(e.clone()).size(t.icon_lg)).into_any_element(),
            None => Icon::new(IconName::FileText).size(t.icon_lg).color(t.text_faint).into_any_element(),
        };
        let header = div()
            .flex_none()
            .w_full()
            .flex()
            .flex_col()
            .gap(t.space_2)
            .px(t.space_4)
            .pt(t.space_3)
            .pb(t.space_3)
            .border_b_1()
            .border_color(t.border_subtle)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(t.text_caption)
                            .text_color(t.text_faint)
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(SharedString::from(tr!("views-graph-preview-title", trail = self.trail.to_uppercase()))),
                    )
                    .child(
                        IconButton::new("gp-close", IconName::X)
                            .sm()
                            .tooltip(folio_i18n::tr_static!("views-graph-close-preview"))
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(PreviewEvent::Close))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(t.space_2_5)
                    .child(lead)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_family(t.title_family())
                            .text_size(t.text_h2)
                            .line_height(gpui::relative(t.line_tight))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text_strong)
                            .child(self.title.clone()),
                    ),
            )
            .child(
                div().flex().items_center().gap(t.space_2).child(
                    Button::new("gp-open", folio_i18n::tr_static!("views-graph-open-page-btn"))
                        .primary()
                        .sm()
                        .trailing_icon(IconName::ArrowUpRight)
                        .tooltip(folio_i18n::tr_static!("views-graph-open-page-tip"))
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(PreviewEvent::Open))),
                ),
            );
        let body: AnyElement = if let Some(e) = &self.error {
            div().p(t.space_4).text_size(t.text_sm).text_color(t.danger_text).child(tr!("views-graph-err-page", error = e.to_string())).into_any_element()
        } else if let Some(docs) = &self.docs {
            let theme = cx.global::<Theme>();
            if docs.is_empty() || docs.iter().all(|d| d.display().trim().is_empty()) {
                div().p(t.space_4).text_size(t.text_sm).text_color(t.text_faint).child(folio_i18n::tr_static!("views-graph-page-empty")).into_any_element()
            } else {
                let mut col = div().w_full().flex().flex_col().px(t.space_4).py(t.space_3);
                for d in docs {
                    col = col.child(read_only_block(d, theme, false));
                }
                if self.total > docs.len() {
                    col = col.child(
                        div()
                            .pt(t.space_3)
                            .text_size(t.text_xs)
                            .text_color(t.text_faint)
                            .child(tr!("views-graph-shown-blocks", shown = docs.len(), total = self.total)),
                    );
                }
                col.into_any_element()
            }
        } else {
            div()
                .p(t.space_4)
                .flex()
                .flex_col()
                .gap(t.space_2_5)
                .child(ProgressBar::new(0.35).animated("gp-loading"))
                .child(div().text_size(t.text_sm).text_color(t.text_faint).child(folio_i18n::tr_static!("views-graph-loading-page")))
                .into_any_element()
        };
        div()
            .id("graph-preview")
            .size_full()
            .flex()
            .flex_col()
            .bg(t.bg_content)
            .border_l_1()
            .border_color(t.border)
            .shadow(t.shadow_raised())
            .occlude()
            .child(header)
            .child(
                div()
                    .id("graph-preview-body")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(body),
            )
            .into_any_element()
    }
}

/// Keep the size literal out of callers: how wide the preview is.
pub fn preview_width(t: &folio_ui::Tokens) -> gpui::Pixels {
    t.side_panel_width + px(0.) + t.space_10 * 2.
}
