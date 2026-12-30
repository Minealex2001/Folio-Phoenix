//! Ajustes › Quill e IA › «Memoria» (its own sub-page): the per-source switches (the same as in Quill ›
//! Memoria, with the warning for a cloud provider) and the way to the memory screen. Ajustes draws the page
//! title; `settings.rs` calls [`QuillHub::render_memory_settings`] when the page is `SettingsPage::Memory`.

use folio_ui::forms::{Segmented, SettingsGroup, SettingsRow};
use folio_ui::prelude::*;
use gpui::prelude::*;
use gpui::{AnyElement, Context, Window, div};

use folio_i18n::tr;

use folio_quill::learning::DAILY_LIMITS;

use super::learn::{is_local, memory_kind};
use super::service::QuillHub;

impl QuillHub {
    /// The body of the «Memoria» page.
    pub(crate) fn render_memory_settings(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx).clone();
        if self.nb.is_some() && !self.mem.loaded {
            self.memory_reload(cx);
        }
        let desc = match memory_kind(&self.prefs) {
            _ if !self.prefs.configured() => tr!("quillset-memset-off"),
            None => tr!("quillset-memset-no-model"),
            Some(k) if is_local(k) => tr!("quillset-memset-learning"),
            Some(k) if self.prefs.memory.sources(k).next().is_none() => tr!("quillset-memset-not-allowed", name = k.label()),
            Some(k) => tr!("quillset-memset-learning-cloud", name = k.label()),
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
        let help = self.render_learn_help(&t, "quill-set-mem", cx);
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
            .child(
                SettingsGroup::new().row(SettingsRow::new(tr!("quillset-memset-learn-from")).badge(crate::notebook_prefs::chip()).description(desc).below(div().pt(t.space_1).flex().flex_col().gap(t.space_2).child(switches).children(help)))
                    .when(memory_kind(&self.prefs).is_some_and(|k| !is_local(k)), |g| {
                        let sel = DAILY_LIMITS.iter().position(|n| *n == self.prefs.memory.cloud_per_day).unwrap_or(0);
                        let names = DAILY_LIMITS.iter().map(|n| (if *n == 0 { tr!("quillset-memset-limit-none") } else { n.to_string() }.into(), None)).collect();
                        g.row(
                            SettingsRow::new(tr!("quillset-memset-limit")).badge(crate::notebook_prefs::chip()).description(tr!("quillset-memset-limit-desc")).control(Segmented::new("quill-set-mem-limit", names, sel).on_select({
                                let this = cx.entity().downgrade();
                                move |i, _, cx| {
                                    this.update(cx, |this, cx| this.change_prefs(|p| p.memory.cloud_per_day = DAILY_LIMITS[i], cx)).ok();
                                }
                            })),
                        )
                    }),
            )
            .into_any_element()
    }
}
