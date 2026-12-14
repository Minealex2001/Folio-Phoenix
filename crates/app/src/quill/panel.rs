//! Quill in the right panel (mockup f-chat): a bar with the model, temporary chat, conversations, new
//! conversation and «a pantalla completa», then the same conversation the full screen shows, with the
//! open page as context.

use folio_llm::ProviderKind;
use folio_ui::motion::{fade_in, replay_id, tween_bool};
use folio_ui::prelude::*;
use gpui::prelude::*;
use gpui::{AnyElement, App, Context, FontWeight, SharedString, Window, div, px};

use super::service::{QuillHub, Surface};

/// The panel's column for the Quill tab: like `SidePanel`, but the body fills the height without its own
/// scroll or padding (the conversation scrolls itself and keeps the composer at the bottom).
pub fn panel_column(header: impl IntoElement, open: bool, body: AnyElement, cx: &App) -> AnyElement {
    let t = tokens(cx).clone();
    let column = div()
        .w(t.side_panel_width)
        .h_full()
        .flex_none()
        .flex()
        .flex_col()
        .bg(t.bg_chrome)
        .border_l_1()
        .border_color(t.border_subtle)
        .text_color(t.text)
        .text_size(t.text_md)
        .child(header)
        .child(div().flex_1().min_h_0().flex().flex_col().child(body));
    let full = t.side_panel_width;
    let clip = div().h_full().flex_none().flex().justify_end().overflow_hidden().child(column);
    tween_bool(clip, "side-panel-slide", &t, open, t.motion_slow, 0., move |e, v| e.w(full * v.clamp(0., 1.))).into_any_element()
}

impl QuillHub {
    pub(crate) fn render_panel_body(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx).clone();
        let bar = self.render_panel_bar(&t, cx);
        let body = if self.panel_history && self.nb.is_some() {
            fade_in(div().flex_1().min_h_0().flex().flex_col().child(self.render_conv_list(true, window, cx)), replay_id("quill-panel-list", self.chat.epoch), &t).into_any_element()
        } else {
            div().flex_1().min_h_0().flex().flex_col().child(self.render_conversation(Surface::Panel, window, cx)).into_any_element()
        };
        div().size_full().min_h_0().flex().flex_col().child(bar).child(body).into_any_element()
    }

    fn render_panel_bar(&mut self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let ready = self.nb.is_some() && !self.locked && self.prefs.configured();
        let chip = model_chip(self, t, cx);
        let mut bar = div().flex_none().flex().items_center().gap(t.space_0_5).h(px(40.)).px(t.space_2_5).border_b_1().border_color(t.border_subtle).child(chip).child(div().flex_1());
        // memory: the brain opens Quill › Memoria
        if self.nb.is_some() && !self.locked {
            bar = bar.child(IconButton::new("quill-p-mem", IconName::Brain).sm().tooltip("Memoria de Quill").on_click(cx.listener(|this, _, _, cx| this.open_memory(None, cx))));
        }
        if ready {
            bar = bar
                .child(
                    IconButton::new("quill-p-temp", IconName::Clock)
                        .sm()
                        .selected(self.chat.temporary)
                        .tooltip(if self.chat.temporary { "Salir del chat temporal" } else { "Chat temporal" })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.panel_history = false;
                            this.toggle_temporary(cx)
                        })),
                )
                .child(
                    IconButton::new("quill-p-history", IconName::History).sm().selected(self.panel_history).tooltip("Conversaciones").on_click(cx.listener(|this, _, _, cx| {
                        this.panel_history = !this.panel_history;
                        if this.panel_history {
                            this.load_convs(cx);
                        }
                        cx.notify();
                    })),
                )
                .child(IconButton::new("quill-p-new", IconName::Plus).sm().tooltip("Conversación nueva").on_click(cx.listener(|this, _, _, cx| {
                    this.panel_history = false;
                    this.new_chat(cx)
                })));
        }
        bar = bar.child(IconButton::new("quill-p-full", IconName::Maximize2).sm().tooltip("Seguir a pantalla completa").on_click(cx.listener(|this, _, _, cx| {
            this.panel_history = false;
            this.go_full(cx)
        })));
        bar.into_any_element()
    }

    /// The stored conversations: search, rename, delete. `compact` in the panel.
    pub(crate) fn render_conv_list(&mut self, compact: bool, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx).clone();
        let list = self.filtered_convs(cx);
        let clock = crate::clock::Clock::now();
        let mut rows = div().flex().flex_col().flex_none().gap(t.space_0_5).px(t.space_2).py(t.space_2);
        if !self.convs_loaded {
            rows = rows.child(super::setup::busy_line(&t, "Cargando…").px(t.space_2));
        } else if self.convs.is_empty() {
            rows = rows.child(div().px(t.space_2).py(t.space_3).text_size(t.text_sm).text_color(t.text_faint).child("Aún no hay conversaciones guardadas."));
        } else if list.is_empty() {
            rows = rows.child(div().px(t.space_2).py(t.space_3).text_size(t.text_sm).text_color(t.text_faint).child("Ninguna conversación se llama así."));
        }
        for (i, c) in list.into_iter().enumerate() {
            let on = self.chat.conv_id.as_deref() == Some(c.id.as_str());
            if self.renaming.as_deref() == Some(c.id.as_str()) {
                let id = c.id.clone();
                rows = rows.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.space_1)
                        .child(div().flex_1().min_w_0().child(self.rename_field.clone()))
                        .child(IconButton::new(("quill-ren-ok", i), IconName::Check).sm().tooltip("Guardar").on_click(cx.listener(move |this, _, _, cx| {
                            let _ = &id;
                            this.finish_rename_now(cx)
                        }))),
                );
                continue;
            }
            let (id1, id2, id3) = (c.id.clone(), c.id.clone(), c.id.clone());
            let when = crate::clock::relative(&clock, c.updated_at);
            let title = if c.title.trim().is_empty() { "Sin título".to_string() } else { c.title.clone() };
            let group: SharedString = format!("quill-conv-{i}").into();
            rows = rows.child(
                div()
                    .id(SharedString::from(format!("quill-conv-{}-{i}", if compact { "p" } else { "f" })))
                    .group(group.clone())
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .pl(t.space_2_5)
                    .pr(t.space_1)
                    .h(if compact { px(40.) } else { px(44.) })
                    .rounded(t.radius_md)
                    .cursor_pointer()
                    .when(on, |d| d.bg(t.accent_soft))
                    .when(!on, |d| d.hover(|s| s.bg(t.surface_hover)))
                    .child(Icon::new(IconName::MessageSquare).size(t.icon_sm).color(if on { t.accent_text } else { t.text_faint }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().overflow_hidden().text_ellipsis().whitespace_nowrap().text_size(t.text_sm).text_color(if on { t.text_strong } else { t.text }).when(on, |d| d.font_weight(FontWeight::MEDIUM)).child(title))
                            .child(div().text_size(t.text_2xs).text_color(t.text_faint).child(when)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .invisible()
                            .group_hover(group, |s| s.visible())
                            .child(IconButton::new(("quill-conv-ren", i), IconName::Pencil).sm().tooltip("Renombrar").on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.start_rename(id2.clone(), window, cx)
                            })))
                            .child(IconButton::new(("quill-conv-del", i), IconName::Trash2).sm().tooltip("Borrar").on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.ask_delete(id3.clone(), cx)
                            }))),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.panel_history = false;
                        this.open_conv(id1.clone(), cx)
                    })),
            );
        }
        let search = div().flex_none().px(t.space_2_5).pt(t.space_2_5).child(self.conv_query.clone());
        let name = self.nb.as_ref().map(|n| n.name.clone()).unwrap_or_default();
        let foot = div()
            .flex_none()
            .px(t.space_3_5)
            .py(t.space_2_5)
            .border_t_1()
            .border_color(t.border_subtle)
            .flex()
            .items_start()
            .gap(t.space_1_5)
            .text_size(t.text_xs)
            .text_color(t.text_faint)
            .child(div().pt(px(1.)).child(Icon::new(IconName::Lock).size(t.icon_xs).color(t.text_faint)))
            .child(div().flex_1().min_w_0().child(format!("Se guardan dentro de «{name}» y viajan con ella. Los chats temporales, no.")));
        div()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .child(search)
            .child(div().id(if compact { "quill-convs-p" } else { "quill-convs-f" }).flex_1().min_h_0().overflow_y_scroll().flex().flex_col().child(rows))
            .child(foot)
            .into_any_element()
    }

    pub(crate) fn finish_rename_now(&mut self, cx: &mut Context<Self>) {
        self.finish_rename(cx);
    }
}

/// «Modelo · proveedor» at the left of the bar: opens Ajustes › Quill.
pub(crate) fn model_chip(h: &QuillHub, t: &folio_ui::Tokens, cx: &mut Context<QuillHub>) -> AnyElement {
    let label = match (h.prefs.configured(), h.prefs.provider) {
        (true, Some(k)) => {
            let m = h.prefs.model_for(k);
            let posing = super::backend::fake_as();
            match (k, posing) {
                (ProviderKind::Fake, Some(p)) => format!("{} · prueba", p.label()),
                (ProviderKind::Fake, None) => "Proveedor de prueba".to_string(),
                (ProviderKind::Embedded, _) => format!("{} · en este equipo", short_model(&super::service::model_display(k, &m))),
                _ => format!("{} · {}", short_model(&m), k.label()),
            }
        }
        _ if !h.prefs.enabled => "Apagado".to_string(),
        _ => "Sin modelo".to_string(),
    };
    div()
        .id("quill-model-chip")
        .flex()
        .items_center()
        .gap(t.space_1_5)
        .min_w_0()
        .h(px(28.))
        .px(t.space_2)
        .rounded(t.radius_sm)
        .cursor_pointer()
        .hover(|s| s.bg(t.surface_hover))
        .text_size(t.text_xs)
        .text_color(t.text_secondary)
        .child(Icon::new(IconName::Sparkles).size(t.icon_xs).color(t.accent_text))
        .child(div().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().child(label))
        .child(Icon::new(IconName::ChevronDown).size(t.icon_xs).color(t.text_faint))
        .tooltip(Tooltip::text("Modelo de Quill (Ajustes)"))
        .on_click(cx.listener(|_, _, _, cx| cx.emit(super::service::QuillEvent::OpenSettings)))
        .into_any_element()
}

fn short_model(m: &str) -> String {
    let m = m.rsplit('/').next().unwrap_or(m);
    if m.chars().count() > 22 { format!("{}…", m.chars().take(21).collect::<String>()) } else { m.to_string() }
}
