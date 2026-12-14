//! Ajustes › Quill e IA › «Memoria» (its own sub-page): the per-source switches (the same as in Quill ›
//! Memoria, with the warning for a cloud provider) and the way to the memory screen. Ajustes draws the page
//! title; `settings.rs` calls [`QuillHub::render_memory_settings`] when the page is `SettingsPage::Memory`.

use folio_ui::forms::{SettingsGroup, SettingsRow};
use folio_ui::prelude::*;
use gpui::prelude::*;
use gpui::{AnyElement, Context, Window, div};

use super::learn::{effective_kind, is_local};
use super::service::QuillHub;

impl QuillHub {
    /// The body of the «Memoria» page.
    pub(crate) fn render_memory_settings(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx).clone();
        if self.nb.is_some() && !self.mem.loaded {
            self.memory_reload(cx);
        }
        let provider = effective_kind(&self.prefs).filter(|_| self.prefs.configured());
        let desc = match provider {
            None => "Quill está apagado o sin modelo: no aprende nada hasta que lo configures.".to_string(),
            Some(p) if is_local(p) => "Quill aprende con el modelo de este equipo: nada sale del equipo.".to_string(),
            Some(p) => format!(
                "Quill usa {}. Aprende de los chats con el mismo proveedor que ya los vio; de las notas y las reuniones, solo si lo activas sabiendo que su texto sale a ese proveedor.",
                p.label()
            ),
        };
        let total = self.mem.counts.total;
        let open_desc = if self.nb.is_none() {
            "Abre una libreta: cada una tiene su propia memoria.".to_string()
        } else if self.locked {
            "Desbloquea la libreta para ver su memoria.".to_string()
        } else if total == 0 {
            "Todavía no recuerda nada de esta libreta.".to_string()
        } else if total == 1 {
            "1 recuerdo en esta libreta.".to_string()
        } else {
            format!("{total} recuerdos en esta libreta.")
        };
        let switches = self.render_source_switches(&t, "quill-set-mem", cx);
        let closed = self.nb.is_none() || self.locked;
        div()
            .flex()
            .flex_col()
            .gap(t.space_4)
            .child(
                SettingsGroup::new()
                    .row(
                        SettingsRow::new("Ver y corregir la memoria").description(open_desc).control(
                            Button::new("quill-set-mem-open", "Abrir Quill › Memoria")
                                .sm()
                                .icon(IconName::Brain)
                                .disabled(closed)
                                .on_click(cx.listener(|this, _, _, cx| this.open_memory(None, cx))),
                        ),
                    )
                    .row(
                        SettingsRow::new("Importar de otra IA")
                            .description("Trae lo que ChatGPT, Claude o Gemini recuerdan de ti. Ves la lista antes de guardar nada.")
                            .control(
                                Button::new("quill-set-mem-import", "Importar…")
                                    .sm()
                                    .outline()
                                    .icon(IconName::Download)
                                    .disabled(closed)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.open_memory(None, cx);
                                        this.import_open(cx);
                                    })),
                            ),
                    ),
            )
            .child(SettingsGroup::new().row(SettingsRow::new("Aprender de").description(desc).below(div().pt(t.space_1).child(switches))))
            .into_any_element()
    }
}
