//! Ajustes › Quill e IA › «Memoria» (its own sub-page): the per-source switches (the same as in Quill ›
//! Memoria, with the warning for a cloud provider) and the way to the memory screen. Ajustes draws the page
//! title; `settings.rs` calls [`QuillHub::render_memory_settings`] when the page is `SettingsPage::Memory`.

use folio_ui::forms::{SettingsGroup, SettingsRow};
use folio_ui::prelude::*;
use gpui::prelude::*;
use gpui::{AnyElement, Context, Window, div};

use folio_i18n::tr;

use super::learn::memory_kind;
use super::service::QuillHub;

impl QuillHub {
    /// The body of the «Memoria» page.
    pub(crate) fn render_memory_settings(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx).clone();
        if self.nb.is_some() && !self.mem.loaded {
            self.memory_reload(cx);
        }
        // Memory only learns with a model on this computer («Qué usa cada cosa», Ajustes › Quill › Modelo y proveedor)
        let desc = if !self.prefs.configured() {
            tr!("quillset-memset-off")
        } else if memory_kind(&self.prefs).is_none() {
            tr!("quillset-memset-no-model")
        } else {
            tr!("quillset-memset-learning")
        };
        let total = self.mem.counts.total;
        let open_desc = if self.nb.is_none() {
            tr!("quillset-memset-open-nb")
        } else if self.locked {
            tr!("quillset-memset-locked")
        } else if total == 0 {
            tr!("quillset-memset-empty")
        } else { tr!("quillset-memset-count", count = total) };
        let switches = self.render_source_switches(&t, "quill-set-mem", cx);
        let closed = self.nb.is_none() || self.locked;
        div()
            .flex()
            .flex_col()
            .gap(t.space_4)
            .child(
                SettingsGroup::new()
                    .row(
                        SettingsRow::new(tr!("quillset-memset-see-edit")).description(open_desc).control(
                            Button::new("quill-set-mem-open", tr!("quillset-memset-open"))
                                .sm()
                                .icon(IconName::Brain)
                                .disabled(closed)
                                .on_click(cx.listener(|this, _, _, cx| this.open_memory(None, cx))),
                        ),
                    )
                    .row(
                        SettingsRow::new(tr!("quillset-memset-import"))
                            .description(tr!("quillset-memset-import-desc"))
                            .control(
                                Button::new("quill-set-mem-import", tr!("quillset-memset-import-btn"))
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
            // it learns with a model of this computer: not in the browser
            .children(
                cfg!(not(target_arch = "wasm32"))
                    .then(|| SettingsGroup::new().row(SettingsRow::new(tr!("quillset-memset-learn-from")).badge(crate::notebook_prefs::chip()).description(desc).below(div().pt(t.space_1).child(switches)))),
            )
            .into_any_element()
    }
}
