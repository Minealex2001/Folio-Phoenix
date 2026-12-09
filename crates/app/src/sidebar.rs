//! Left sidebar: vault name + virtualized page tree (uniform_list).

use std::ops::Range;

use gpui::{Context, IntoElement, SharedString, Window, div, prelude::*, px, uniform_list};

use crate::app::FolioApp;
use crate::theme::Theme;

impl FolioApp {
    pub(crate) fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>();
        let header = div()
            .flex_shrink_0()
            .px(px(16.))
            .pt(px(18.))
            .pb(px(12.))
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(
                div()
                    .text_size(theme.small_size)
                    .line_height(theme.small_size * 1.4)
                    .text_color(theme.text_faint)
                    .child(crate::theme::APP_NAME.to_uppercase()),
            )
            .child(
                div()
                    .font_family(theme.serif.clone())
                    .text_size(px(19.))
                    .line_height(px(26.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .truncate()
                    .child(if self.vault_name.is_empty() {
                        SharedString::from("…")
                    } else {
                        self.vault_name.clone()
                    }),
            );

        let body = if let Some((msg, is_error)) = &self.sidebar_message {
            div()
                .flex_1()
                .px(px(16.))
                .text_size(theme.small_size)
                .line_height(theme.small_size * 1.5)
                .text_color(if *is_error { theme.error } else { theme.text_faint })
                .child(msg.clone())
                .into_any_element()
        } else {
            uniform_list(
                "page-tree",
                self.rows.len(),
                cx.processor(|this, range: Range<usize>, _window: &mut Window, cx| {
                    range.map(|ix| this.render_row(ix, cx)).collect::<Vec<_>>()
                }),
            )
            .track_scroll(&self.sidebar_scroll)
            .flex_1()
            .pb(px(12.))
            .into_any_element()
        };

        div()
            .w(theme.sidebar_width)
            .flex_shrink_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(theme.sidebar_bg)
            .border_r_1()
            .border_color(theme.border)
            .child(header)
            .child(body)
    }

    fn render_row(&self, ix: usize, cx: &mut Context<Self>) -> gpui::AnyElement {
        let theme = cx.global::<Theme>();
        let row = &self.rows[ix];
        let selected = self.selected == Some(ix);
        let indent = px(10.) + theme.sidebar_indent_per_depth * row.depth.min(12) as f32;
        div()
            .id(("page", ix))
            .h(theme.sidebar_row_height)
            .mx(px(8.))
            .pl(indent)
            .pr(px(8.))
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded(theme.radius_small)
            .cursor_pointer()
            .text_size(px(14.))
            .line_height(px(20.))
            .text_color(if selected { theme.text } else { theme.text_muted })
            .when(selected, |d| d.bg(theme.sidebar_selected))
            .when(!selected, |d| d.hover(|s| s.bg(theme.sidebar_hover)))
            .on_click(cx.listener(move |this, _, _, cx| this.open_page(ix, cx)))
            .child(
                div()
                    .w(px(18.))
                    .flex_shrink_0()
                    .flex()
                    .justify_center()
                    .text_color(theme.text_faint)
                    .child(row.emoji.clone().unwrap_or_else(|| SharedString::from("·"))),
            )
            .child(div().flex_1().min_w_0().truncate().child(row.title.clone()))
            .into_any_element()
    }
}
