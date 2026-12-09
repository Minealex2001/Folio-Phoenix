//! Left sidebar: notebook name, "New page" button and the virtualized page tree.

use std::ops::Range;

use gpui::{
    Context, IntoElement, MouseButton, SharedString, Window, div, prelude::*, px, uniform_list,
};

use crate::app::{FolioApp, SIDEBAR_CONTEXT, sidebar_action_handlers};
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
                    .child(if self.notebook_name.is_empty() {
                        SharedString::from("…")
                    } else {
                        self.notebook_name.clone()
                    }),
            )
            .child(
                div()
                    .id("new-page")
                    .mt(px(8.))
                    .px(px(8.))
                    .py(px(4.))
                    .rounded(theme.radius_small)
                    .cursor_pointer()
                    .border_1()
                    .border_color(theme.border)
                    .text_size(px(13.))
                    .text_color(theme.text_muted)
                    .hover(|s| s.bg(theme.sidebar_hover))
                    .on_click(cx.listener(|this, _, _, cx| this.new_page(None, cx)))
                    .child("+ New page   Ctrl+N"),
            )
            .child(
                div()
                    .id("search-button")
                    .px(px(8.))
                    .py(px(4.))
                    .rounded(theme.radius_small)
                    .cursor_pointer()
                    .border_1()
                    .border_color(theme.border)
                    .text_size(px(13.))
                    .text_color(theme.text_muted)
                    .hover(|s| s.bg(theme.sidebar_hover))
                    .on_click(cx.listener(|this, _, window, cx| this.open_search(window, cx)))
                    .child("Search   Ctrl+K"),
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

        sidebar_action_handlers(div(), cx)
            .key_context(SIDEBAR_CONTEXT)
            .track_focus(&self.sidebar_focus)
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
        let parent_id = row.id.clone();
        div()
            .id(("page", ix))
            .group("sidebar-row")
            .h(theme.sidebar_row_height)
            .mx(px(8.))
            .pl(indent)
            .pr(px(4.))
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
            .on_click(cx.listener(move |this, _, window, cx| {
                window.focus(&this.sidebar_focus, cx);
                this.open_page(ix, cx)
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, _, window, cx| this.ask_trash(ix, window, cx)),
            )
            .child(
                div()
                    .w(px(18.))
                    .flex_shrink_0()
                    .flex()
                    .justify_center()
                    .text_color(theme.text_faint)
                    .child(row.emoji.clone().unwrap_or_else(|| SharedString::from("·"))),
            )
            .child(div().flex_1().min_w_0().truncate().child(row.display_title()))
            .child(
                div()
                    .id(("add-child", ix))
                    .w(px(20.))
                    .h(px(20.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(theme.radius_small)
                    .text_color(theme.text_muted)
                    .invisible()
                    .group_hover("sidebar-row", |s| s.visible())
                    .hover(|s| s.bg(theme.sidebar_selected))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.new_page(Some(parent_id.clone()), cx)
                    }))
                    .child("+"),
            )
            .into_any_element()
    }
}
