//! Quill at full size (mockup f-full), reached from its corner or the side column. Conversations on the left (new, temporary,
//! search, rename, delete), the conversation on the right in a reading column, and the buttons to shrink it, put it beside or close it.

use folio_ui::motion::{fade_in, replay_id};
use folio_ui::prelude::*;
use gpui::prelude::*;
use gpui::{AnyElement, Context, Window, div, px};

use super::service::{QuillHub, Surface};

impl QuillHub {
    pub(crate) fn render_full(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.take_focus(Surface::Full, window, cx);
        let t = tokens(cx).clone();
        let ready = self.nb.is_some() && !self.locked && self.prefs.configured();
        let mut left = div().w(px(264.)).flex_none().h_full().min_h_0().flex().flex_col().bg(t.bg_chrome).border_r_1().border_color(t.border_subtle);
        left = left.child(
            div()
                .flex_none()
                .flex()
                .flex_col()
                .gap(t.space_1)
                .px(t.space_2_5)
                .pt(t.space_4)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.space_2)
                        .px(t.space_1)
                        .pb(t.space_2)
                        .child(self.look.mark.clone())
                        .child(div().font_family(t.title_family()).text_size(t.text_xl).text_color(t.text_strong).child("Quill")),
                )
                .child(nav_button("quill-f-new", IconName::Plus, folio_i18n::tr_static!("quillui-misc-nav-new"), !self.mem.shown && self.chat.conv_id.is_none() && self.chat.turns.is_empty(), ready, cx.listener(|this, _, _, cx| {
                    this.new_chat(cx);
                    this.chat.temporary = false;
                })))
                // memory: Quill › Memoria
                .child(nav_button("quill-f-mem", IconName::Brain, folio_i18n::tr_static!("quillui-misc-nav-mem"), self.mem.shown, self.nb.is_some() && !self.locked, cx.listener(|this, _, _, cx| this.open_memory(None, cx)))),
        );
        if self.nb.is_some() {
            left = left.child(div().flex_1().min_h_0().flex().flex_col().child(self.render_conv_list(false, window, cx)));
        }
        let title = if self.chat.temporary {
            folio_i18n::tr!("quillui-misc-title-temporary")
        } else if !self.chat.title.is_empty() {
            self.chat.title.clone()
        } else {
            folio_i18n::tr!("quillui-misc-title-new")
        };
        let header = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(t.space_2)
            .h(px(48.))
            .px(t.space_5)
            .border_b_1()
            .border_color(t.border_subtle)
            .child(div().flex_1().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().font_weight(gpui::FontWeight::SEMIBOLD).text_color(t.text_strong).child(title))
            .children(if ready && !self.mem.shown { self.render_temp_toggle("quill-f-temp", &t, cx) } else { None })
            .child(self.render_model_chip(Surface::Full, cx))
            // «Consumo»: the conversation's total, next to the model (settings_usage.rs)
            .children(if self.mem.shown { None } else { self.render_conv_total(Surface::Full, &t, cx) })
            .child(IconButton::new("quill-f-corner", IconName::Minimize2).sm().tooltip(folio_i18n::tr_static!("quillui-misc-tip-shrink")).on_click(cx.listener(|this, _, _, cx| this.go_corner(cx))))
            .child(IconButton::new("quill-f-panel", IconName::PanelRight).sm().tooltip(folio_i18n::tr_static!("quillui-misc-tip-side")).on_click(cx.listener(|this, _, _, cx| this.go_panel(cx))))
            .child(IconButton::new("quill-f-close", IconName::X).sm().tooltip(folio_i18n::tr_static!("quillui-misc-tip-close")).on_click(cx.listener(|this, _, _, cx| this.leave_all(cx))));
        // memory: Quill › Memoria takes the place of the conversation
        if self.mem.shown && self.nb.is_some() && !self.locked {
            let mem = fade_in(div().flex_1().min_w_0().h_full().flex().flex_col().child(self.render_memory(window, cx)), replay_id("quill-full-mem", self.mem.epoch), &t);
            return div().size_full().relative().flex().child(left).child(mem).children(self.render_import(cx)).into_any_element();
        }
        let right = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(t.bg_content)
            .child(header)
            .child(fade_in(div().flex_1().min_h_0().flex().flex_col().child(self.render_conversation(Surface::Full, window, cx)), replay_id("quill-full-conv", self.chat.epoch), &t));
        div().size_full().flex().child(left).child(right).into_any_element()
    }
}

fn nav_button(id: &'static str, icon: IconName, label: &'static str, on: bool, enabled: bool, f: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static) -> impl IntoElement {
    NavRow { id, icon, label, on, enabled, f: Box::new(f) }
}

#[derive(IntoElement)]
struct NavRow {
    id: &'static str,
    icon: IconName,
    label: &'static str,
    on: bool,
    enabled: bool,
    f: Box<dyn Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App)>,
}

impl RenderOnce for NavRow {
    fn render(self, _window: &mut Window, cx: &mut gpui::App) -> impl IntoElement {
        let t = tokens(cx).clone();
        let f = self.f;
        folio_ui::tap(self.id)
            .flex()
            .items_center()
            .gap(t.space_2_5)
            .h(t.nav_row)
            .px(t.space_2)
            .rounded(t.radius_md)
            .text_size(t.text_md)
            .when(self.on, |d| d.bg(t.accent_soft).text_color(t.text_strong))
            .when(!self.on, |d| d.text_color(t.text_secondary))
            .when(self.enabled, |d| d.cursor_pointer().hover(|s| s.bg(t.surface_hover)).on_click(move |e, w, cx| f(e, w, cx)))
            .when(!self.enabled, |d| d.opacity(t.disabled_opacity))
            .child(Icon::new(self.icon).size(t.icon_md).color(if self.on { t.accent_text } else { t.text_muted }))
            .child(self.label)
    }
}
