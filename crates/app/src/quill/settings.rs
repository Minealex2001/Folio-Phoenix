//! Ajustes › Quill (mockup f-set): on/off, the connections (each with its key, region or address and models;
//! added, changed and removed here, picked from the chat's chip), the permission given to each cloud provider,
//! the notebook's index, local meaning search, the engine and its models on disk.

use folio_i18n::tr;
use folio_llm::ProviderKind;
use folio_ui::forms::{Segmented, SettingsGroup, SettingsRow, SettingsSection};
use folio_ui::motion::{fade_in, replay_id};
use folio_ui::prelude::*;
use gpui::prelude::*;
use gpui::{AnyElement, Context, SharedString, Window, div};

use super::engine_glue::EngineStatus;
use super::engine_impl::{self, DlView};
use super::keys::{self, KeyPlace};
use super::service::{QuillHub, needs_consent};
use super::setup::Path as SetupPath;
use super::prefs::{Connection, ENGINE_ID};

impl QuillHub {
    /// Only the sub-page of Ajustes › «Quill e IA» that is selected (`super::settings_page`); Ajustes draws its title.
    pub(crate) fn render_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx).clone();
        let page = super::settings_page(cx);
        let body = match page {
            super::SettingsPage::General => self.settings_general(cx),
            super::SettingsPage::Model => self.settings_model(cx),
            super::SettingsPage::Index => self.settings_index(cx),
            super::SettingsPage::Memory => self.render_memory_settings(window, cx),
            super::SettingsPage::Permissions => self.settings_permissions(cx),
            super::SettingsPage::Usage => self.settings_usage(cx),
            // Drawn by Ajustes itself (`settings_mcp::section`).
            super::SettingsPage::Apps => div().into_any_element(),
            // Drawn by Ajustes itself (`settings_ext_mcp::section`).
            super::SettingsPage::External => div().into_any_element(),
            super::SettingsPage::Web => super::settings_web::section(cx),
            // Drawn by Ajustes itself (`assist::settings`).
            super::SettingsPage::Computer => div().into_any_element(),
        };
        fade_in(div().w_full().child(body), replay_id("quill-settings", page as usize), &t).into_any_element()
    }

    /// «General»: Quill on or off.
    fn settings_general(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let hub = cx.entity();
        let p = self.prefs.clone();
        let fake = super::service::fake_mode();
        let phone = tokens(cx).phone.is_some();
        SettingsGroup::new()
            .row(
                SettingsRow::new(tr!("quillset-set-enable"))
                    .description(tr!("quillset-set-enable-desc"))
                    .control(Switch::new("quill-set-on", p.enabled).disabled(fake).on_change(move |on, _, cx| hub.update(cx, |this, cx| this.change_prefs(|p| p.enabled = on, cx)))),
            )
            // «Quill en la esquina» (corner.rs): «Ocultar siempre» and «Ocultar en esta página» are undone here
            // (a phone has Quill in its bar, not in a corner)
            .when(!phone, |g| {
                let h = cx.entity();
                g.row(
                    SettingsRow::new(tr!("quillset-set-corner"))
                        .description(tr!("quillset-set-corner-desc"))
                        .control(Switch::new("quill-set-corner", p.corner.shown).on_change(move |on, _, cx| h.update(cx, |this, cx| this.change_prefs(|p| p.corner.shown = on, cx)))),
                )
            })
            .when(!phone && p.corner.shown, |g| {
                let h = cx.entity();
                g.row(
                    SettingsRow::new(tr!("quillset-set-corner-where"))
                        .description(tr!("quillset-set-corner-where-desc"))
                        .control(Segmented::new("quill-set-rail", vec![(tr!("quillset-set-floating").into(), None), (tr!("quillset-set-in-bar").into(), None)], p.corner.in_rail as usize).on_select(move |i, _, cx| {
                            h.update(cx, |this, cx| this.change_prefs(|p| p.corner.in_rail = i == 1, cx))
                        })),
                )
            })
            .when(!phone && !p.corner.hidden_pages.is_empty(), |g| {
                let h = cx.entity();
                let n = p.corner.hidden_pages.len();
                g.row(
                    SettingsRow::new(tr!("quillset-set-hidden-in", count = n))
                        .description(tr!("quillset-set-hidden-desc"))
                        .control(Button::new("quill-set-corner-pages", tr!("quillset-set-show-all")).sm().outline().on_click(move |_, _, cx| h.update(cx, |this, cx| this.change_prefs(|p| p.corner.hidden_pages.clear(), cx)))),
                )
            })
            .row(SettingsRow::new(tr!("quillset-set-own")).description(tr!("quillset-set-own-desc")).below(div().w_full().pt(tokens(cx).space_2).child(self.own_area.clone())))
            .into_any_element()
    }

    /// «Permisos» (mockup image 6): a rule per kind of change, «Borrar para siempre» fixed, what Quill never
    /// touches, and «Restablecer».
    fn settings_permissions(&mut self, cx: &mut Context<Self>) -> AnyElement {
        use folio_quill::tools::{Action, Rule};
        let t = tokens(cx).clone();
        let p = self.prefs.clone();
        let describe = |a: Action| match a {
            Action::EditPage => folio_i18n::tr_static!("quillset-set-action-edit"),
            Action::CreatePage => folio_i18n::tr_static!("quillset-set-action-create"),
            Action::OrganizePages => folio_i18n::tr_static!("quillset-set-action-organize"),
            Action::Tasks => folio_i18n::tr_static!("quillset-set-action-tasks"),
            Action::Calendar => folio_i18n::tr_static!("quillset-set-action-calendar"),
            Action::Trash => folio_i18n::tr_static!("quillset-set-action-trash"),
            Action::DeleteForever => folio_i18n::tr_static!("quillset-set-action-delete"),
            Action::Appearance => folio_i18n::tr_static!("quillset-set-action-appearance"),
        };
        let hub = cx.entity();
        let mut group = SettingsGroup::new()
            .row(
                SettingsRow::new(tr!("quillset-set-tools"))
                    .description(tr!("quillset-set-tools-desc"))
                    .control(Switch::new("quill-set-tools", p.tools).on_change(move |on, _, cx| hub.update(cx, |this, cx| this.change_prefs(|p| p.tools = on, cx)))),
            );
        if p.tools {
            group = group.row(
            SettingsRow::new(tr!("quillset-set-read"))
                .description(tr!("quillset-set-read-desc"))
                .control(fixed(&t, IconName::Eye, tr!("quillset-set-never-asks"))),
            );
        }
        for a in Action::ALL.into_iter().filter(|_| p.tools) {
            let row = SettingsRow::new(a.label()).description(describe(a));
            let row = if !a.can_always() {
                row.control(fixed(&t, IconName::Lock, tr!("quillset-set-always-asks")))
            } else {
                let rules = [Rule::Ask, Rule::Always, Rule::Never];
                let sel = rules.iter().position(|r| *r == p.rule(a)).unwrap_or(0);
                let hub = cx.entity();
                row.control(
                    Segmented::new(("quill-perm", a as usize), rules.iter().map(|r| (super::changes::rule_label(*r).into(), None)).collect(), sel).on_select(move |i, _, cx| {
                        let r = rules[i];
                        hub.update(cx, |this, cx| {
                            this.change_prefs(|p| p.set_rule(a, r), cx);
                            crate::diag::info("quill: rule", &[("action", a.id().into()), ("rule", super::changes::rule_label(r).into())]);
                        })
                    }),
                )
            };
            group = group.row(row);
        }
        group = group.row(
            SettingsRow::new(tr!("quillset-set-security"))
                .description(tr!("quillset-set-security-desc"))
                .control(fixed(&t, IconName::Lock, tr!("quillset-set-only-you"))),
        );
        let changed = !p.rules.is_empty();
        let reset = Button::new("quill-perm-reset", tr!("quillset-set-reset")).sm().ghost().icon(IconName::Undo2).disabled(!changed).on_click(cx.listener(|this, _, _, cx| {
            this.change_prefs(|p| p.rules.clear(), cx);
            cx.emit(super::service::QuillEvent::Toast { message: tr!("quillset-set-perm-reset"), error: false });
        }));
        div()
            .flex()
            .flex_col()
            .gap(t.space_4)
            .w_full()
            .child(div().text_size(t.text_sm).text_color(t.text_muted).child(tr!("quillset-set-perm-hint")))
            .child(group)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_3)
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .items_start()
                            .gap(t.space_1_5)
                            .text_size(t.text_xs)
                            .text_color(t.text_faint)
                            .child(Icon::new(IconName::TriangleAlert).size(t.icon_xs).color(t.text_faint))
                            .child(tr!("quillset-set-perm-meeting")),
                    )
                    .child(reset),
            )
            .into_any_element()
    }

    /// «Modelo y proveedor»: the connections (each with its provider, where it sends, its key and its models;
    /// «Usar», «Cambiar…», «Eliminar»), «Añadir conexión», the engine in memory, and the permission of each cloud
    /// provider.
    fn settings_model(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx).clone();
        let p = self.prefs.clone();
        let mut col = div().flex().flex_col().gap(t.space_6).w_full();

        // -- the connections
        let engine_models = super::connections::engine_models();
        let mut list = div().flex().flex_col().gap(t.space_2).w_full();
        let leaving = self.conns.leaving.as_ref().filter(|l| l.2.mounted()).map(|l| (l.0.clone(), l.1));
        let all = p.all_connections();
        for (i, c) in all.iter().enumerate() {
            // the one just removed leaves from where it was (index among the saved ones, after the engine)
            if let Some((gone, at)) = &leaving
                && i == at + 1
            {
                list = list.children(self.render_leaving_connection(gone, &t, cx));
            }
            list = list.child(self.connection_card(c, &engine_models, &t, cx));
        }
        if let Some((gone, at)) = &leaving
            && *at + 1 >= all.len()
        {
            list = list.children(self.render_leaving_connection(gone, &t, cx));
        }
        list = list.child(
            div().flex().pt(t.space_1).child(
                Button::new("quill-set-add-conn", tr!("quillset-set-add-conn")).sm().icon(IconName::Plus).on_click(cx.listener(|this, _, _, cx| this.open_add_connection(cx))),
            ),
        );
        col = col.child(
            div()
                .flex()
                .flex_col()
                .gap(t.space_3)
                .child(div().text_size(t.text_sm).text_color(t.text_muted).child(tr!("quillset-set-conns-desc")))
                .child(list),
        );

        // «Qué usa cada cosa»: the model of each task (`settings_tasks.rs`)
        col = col.child(self.settings_tasks(&t, cx));

        // Also with the chat in the cloud: Memory (or another task) may use the engine.
        let status = self.engine.status();
        let chat_engine = p.provider == Some(ProviderKind::Embedded);
        if chat_engine || status != EngineStatus::Off || !p.engine_models_used(&engine_models).is_empty() {
            let (s, loaded) = match &status {
                EngineStatus::Off if chat_engine => (tr!("quillset-set-engine-off"), false),
                EngineStatus::Off => (tr!("quillset-set-engine-off-tasks"), false),
                EngineStatus::Loading { first: true, .. } => (tr!("quillset-set-engine-first"), true),
                EngineStatus::Loading { .. } => (tr!("quillset-set-engine-loading"), true),
                EngineStatus::Ready { .. } => (tr!("quillset-set-engine-ready", idle = super::engine_glue::idle_label()), true),
                EngineStatus::Yielded => (tr!("quillset-set-engine-yielded"), false),
                EngineStatus::Failed(e) => (tr!("quillset-set-engine-failed", error = e.as_str()), false),
            };
            col = col.child(
                SettingsGroup::new().row(
                    SettingsRow::new(tr!("quillset-set-engine-title"))
                        .description(s)
                        .control(Button::new("quill-set-unload", tr!("quillset-set-unload")).sm().ghost().disabled(!loaded).on_click(cx.listener(|this, _, _, cx| {
                            this.engine.unload();
                            cx.notify();
                        }))),
                ),
            );
        }

        // -- consent per cloud provider
        let mut privacy = SettingsGroup::new();
        let consented: Vec<ProviderKind> = p.consent.iter().filter_map(|id| ProviderKind::from_id(id)).filter(|k| needs_consent(*k)).chain(p.consent.iter().any(|c| folio_quill::cloud::is_permission(c)).then_some(ProviderKind::Cloud)).collect();
        if consented.is_empty() {
            privacy = privacy.row(SettingsRow::new(tr!("quillset-set-no-consent")).badge(crate::notebook_prefs::chip()).description(tr!("quillset-set-no-consent-desc")));
        }
        for (i, k) in consented.into_iter().enumerate() {
            privacy = privacy.row(
                SettingsRow::new(tr!("quillset-set-can-receive", name = k.label()))
                    .badge(crate::notebook_prefs::chip())
                    .description(tr!("quillset-set-can-receive-desc"))
                    .control(Button::new(("quill-set-revoke", i), tr!("quillset-set-withdraw")).sm().ghost().on_click(cx.listener(move |this, _, _, cx| this.revoke_consent(k, cx)))),
            );
        }
        col = col.child(SettingsSection::new(tr!("quillset-set-privacy")).child(privacy));
        col.into_any_element()
    }

    /// Delete a downloaded model. Any task may have it loaded (not only the chat), and Windows does not delete a file
    /// in use: the engine lets go first, and llama-server takes a moment to close it.
    fn delete_engine_model(&mut self, id: String, cx: &mut Context<Self>) {
        self.engine.unload();
        cx.spawn(async move |this, cx| {
            let mut res = engine_impl::delete(&id);
            for _ in 0..10 {
                if res.is_ok() {
                    break;
                }
                cx.background_executor().timer(web_time::Duration::from_millis(500)).await;
                res = engine_impl::delete(&id);
            }
            this.update(cx, |this, cx| {
                cx.emit(match res {
                    Ok(()) => super::service::QuillEvent::Toast { message: tr!("quillset-set-model-deleted"), error: false },
                    Err(e) => super::service::QuillEvent::Toast { message: e, error: true },
                });
                // Memory stops asking for a model that is gone.
                this.reload_prefs(cx);
            })
            .ok();
        })
        .detach();
    }

    /// One connection in Ajustes: name, provider, where it sends, key, models; «Usar», «Cambiar…», «Eliminar».
    fn connection_card(&mut self, c: &Connection, engine_models: &[String], t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        if c.id == super::prefs::CLOUD_ID {
            return self.cloud_card(c, t, cx);
        }
        let p = &self.prefs;
        let active = p.active.as_ref().filter(|a| a.connection == c.id);
        let is_engine = c.id == ENGINE_ID;
        let models: Vec<String> = if is_engine {
            engine_models.to_vec()
        } else if c.is_local_server() {
            self.conns.servers.get(&c.id).and_then(|r| r.as_ref().ok()).cloned().filter(|l| !l.is_empty()).unwrap_or_else(|| c.models.clone())
        } else {
            c.models.clone()
        };
        let shown: Vec<String> = models.iter().map(|m| super::service::model_display(c.kind, m)).collect();
        let models_line = match (shown.len(), is_engine) {
            (0, true) => tr!("quillset-set-no-model-downloaded"),
            (0, false) => tr!("quillset-set-no-models"),
            (_, _) => shown.join(" · "),
        };
        let where_ = c.where_();
        let mut facts: Vec<String> = vec![c.kind.label().to_string()];
        match &where_ {
            super::prefs::Where::Local => facts.push(tr!("quillset-set-fact-local")),
            super::prefs::Where::Own(h) => facts.push(tr!("quillset-set-fact-own", host = h.as_str())),
            w => {
                let region = c.region_for().filter(|_| !c.kind.regions().is_empty());
                facts.push(match region {
                    Some(r) => tr!("quillset-set-fact-region", region = r.label()),
                    None => w.label().to_string(),
                });
            }
        }
        if c.kind == ProviderKind::Copilot {
            facts.push(c.custom_url().map(|u| u.trim_start_matches("https://").to_string()).unwrap_or_else(|| "github.com".into()));
            // Ajustes › Quill › Herramientas externas › «Dejar que GitHub Copilot use herramientas»
            facts.push(if self.prefs.copilot_tools { tr!("quillset-set-fact-tools") } else { tr!("quillset-set-fact-no-tools") });
        }
        if c.kind.needs_key() {
            facts.push(match keys::known(&c.id) {
                Some(KeyPlace::Keyring) => tr!("quillset-set-fact-key-saved"),
                Some(KeyPlace::Session) => tr!("quillset-set-fact-key-session"),
                None => tr!("quillset-set-fact-no-key"),
            });
        }
        let (cu, ce, cd) = (c.id.clone(), c.id.clone(), c.id.clone());
        let mut buttons = div().flex().flex_none().items_center().gap(t.space_1_5);
        if active.is_none() {
            buttons = buttons.child(Button::new(SharedString::from(format!("quill-conn-use-{}", c.id)), tr!("quillset-set-use")).sm().on_click(cx.listener(move |this, _, _, cx| this.use_connection(&cu, cx))));
        }
        buttons = buttons.child(Button::new(SharedString::from(format!("quill-conn-edit-{}", c.id)), tr!("quillset-set-change")).sm().ghost().on_click(cx.listener(move |this, _, _, cx| {
            if ce == ENGINE_ID {
                this.setup = super::setup::Setup::start(Some(SetupPath::Engine), &this.prefs, None);
                this.show_setup(cx);
            } else {
                this.open_edit_connection(&ce, cx);
            }
        })));
        if !is_engine {
            buttons = buttons.child(
                IconButton::new(SharedString::from(format!("quill-conn-del-{}", c.id)), IconName::Trash2).sm().tooltip(tr!("common-remove")).on_click(cx.listener(move |this, _, _, cx| this.ask_delete_connection(&cd, cx))),
            );
        }
        let on = active.is_some();
        let head = div()
            .flex()
            .items_center()
            .gap(t.space_3)
            .child(Icon::new(super::connections::kind_icon(c.kind)).size(t.icon_md).color(if on { t.accent_text } else { t.text_muted }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(t.space_0_5)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.space_2)
                            .child(div().min_w_0().truncate().font_weight(gpui::FontWeight::SEMIBOLD).text_color(t.text_strong).child(c.display_name()))
                            .children(on.then(|| fade_in(div().flex_none().child(StatusChip::new(tr!("quillset-set-in-use")).tone(Tone::Accent).icon(IconName::Check)), replay_id(format!("quill-conn-on-{}", c.id), self.conns.active_epoch), t))),
                    )
                    .child(div().text_size(t.text_xs).text_color(t.text_muted).child(facts.join(" · ")))
                    .child(div().text_size(t.text_xs).text_color(t.text_faint).child(match active {
                        Some(a) if !a.model.is_empty() => tr!("quillset-set-models-in-use", models = models_line.as_str(), model = super::service::model_display(c.kind, &a.model)),
                        _ => tr!("quillset-set-models", models = models_line.as_str()),
                    })),
            )
            .child(buttons);
        let mut card = div()
            .flex()
            .flex_col()
            .gap(t.space_2)
            .p(t.space_3)
            .rounded(t.radius_md)
            .border_1()
            .border_color(if on { t.accent_soft } else { t.border })
            .bg(if on { t.surface_sunken } else { t.bg_content })
            .child(head)
            .children(self.conn_question(c, t, cx));
        // Where it sends, said where it is seen: the notice of a provider with no EU option, the region's note.
        if c.custom_url().is_none() || c.kind == ProviderKind::Copilot {
            if let Some(n) = super::service::no_eu_notice(c.kind) {
                card = card.child(Callout::new().tone(folio_ui::surfaces::CalloutTone::Warning).icon(IconName::TriangleAlert).text(n));
            } else if let Some(n) = super::service::provider_note(c.kind, c.region_for()) {
                card = card.child(div().text_size(t.text_xs).text_color(t.text_faint).child(n));
            }
        } else if c.kind.needs_key() {
            card = card.child(div().text_size(t.text_xs).text_color(t.text_faint).child(tr!("quillset-set-own-address")));
        }
        // context.rs: «Contexto», the level of a local model (mockup `contexto.html`, frame 3)
        let ctx_model = active.map(|a| a.model.clone()).filter(|m| !m.is_empty()).or_else(|| models.first().cloned()).unwrap_or_default();
        if let Some(block) = self.render_context_card(c, &ctx_model, t, cx) {
            card = card.child(block);
        }
        // New rows (and the first paint of the page) come in; the rest stay still.
        fade_in(card, replay_id(format!("quill-conn-{}", c.id), 0), t).into_any_element()
    }

    /// The connection just removed, fading out where it was.
    fn render_leaving_connection(&mut self, c: &Connection, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (_, _, presence) = self.conns.leaving.as_ref()?;
        let el = div()
            .flex()
            .items_center()
            .gap(t.space_3)
            .p(t.space_3)
            .rounded(t.radius_md)
            .border_1()
            .border_color(t.border)
            .child(Icon::new(super::connections::kind_icon(c.kind)).size(t.icon_md).color(t.text_faint))
            .child(div().flex_1().min_w_0().truncate().text_color(t.text_muted).child(c.display_name()))
            .id(SharedString::from(format!("quill-conn-gone-{}", c.id)));
        folio_ui::motion::present(presence, el, format!("quill-conn-gone-{}", c.id), t, folio_ui::motion::Edge::Left, gpui::px(8.), cx)
    }

    /// «Índice y motor»: the notebook's index, meaning search and the engine's models on disk.
    fn settings_index(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx).clone();
        let hub = cx.entity();
        let p = self.prefs.clone();
        let mut col = div().flex().flex_col().gap(t.space_6).w_full();

        // -- the index
        let ix = &self.index;
        let ix_desc = if self.nb.is_none() {
            tr!("quillset-set-index-no-nb")
        } else if !p.enabled {
            tr!("quillset-set-index-off")
        } else if let Some(e) = &ix.error {
            e.clone()
        } else if ix.paused {
            tr!("quillset-set-index-paused", count = ix.chunks)
        } else if ix.pc_paused && ix.pending > 0 {
            tr!("quillset-set-index-pc-paused", count = ix.chunks)
        } else if ix.pending > 0 {
            tr!("quillset-set-index-pending", count = ix.chunks, pending = ix.pending)
        } else {
            tr!("quillset-set-index-done", count = ix.chunks)
        };
        let badge = if ix.running && !ix.paused { Some(StatusChip::new(tr!("quillset-set-indexing")).tone(Tone::Accent).icon(IconName::LoaderCircle)) } else { None };
        let mut ix_row = SettingsRow::new(tr!("quillset-set-index")).description(ix_desc).control(
            Button::new("quill-set-rebuild", tr!("quillset-set-rebuild"))
                .sm()
                .ghost()
                .icon(IconName::RefreshCw)
                .disabled(self.nb.is_none() || !p.enabled)
                .on_click(cx.listener(|this, _, _, cx| this.rebuild_index(cx))),
        );
        if let Some(b) = badge {
            ix_row = ix_row.badge(b);
        }
        let h = hub.clone();
        let emb_desc = if p.local_embeddings {
            if ix.vectors > 0 {
                tr!("quillset-set-semantic-ready", count = ix.vectors)
            } else {
                tr!("quillset-set-semantic-needs")
            }
        } else {
            tr!("quillset-set-semantic-off")
        };
        let mut ix_group = SettingsGroup::new().row(ix_row).row(
            SettingsRow::new(tr!("quillset-set-semantic"))
                .description(emb_desc)
                .control(Switch::new("quill-set-emb", p.local_embeddings).on_change(move |on, _, cx| h.update(cx, |this, cx| this.change_prefs(|p| p.local_embeddings = on, cx)))),
        );
        // Switched on without its model on disk: offer it here (once it downloads it is listed below).
        if p.local_embeddings
            && let Some(e) = engine_impl::embedding_choice()
            && matches!(engine_impl::dl_state(&e.id), DlView::Missing)
        {
            let id = e.id.clone();
            ix_group = ix_group.row(
                SettingsRow::new(tr!("quillset-set-emb-missing", name = e.name.as_str()))
                    .description(tr!("quillset-set-emb-missing-desc", size = crate::meeting_models::size_label(e.bytes)))
                    .control(
                        Button::new("quill-set-emb-dl", tr!("quillset-set-download", size = crate::meeting_models::size_label(e.bytes)))
                            .sm()
                            .primary()
                            .icon(IconName::Download)
                            .on_click(cx.listener(move |this, _, _, cx| this.setup_download(id.clone(), cx))),
                    ),
            );
        }
        col = col.child(ix_group);

        // -- models on disk
        let mut models = SettingsGroup::new();
        let cat = engine_impl::catalog();
        let mut any = false;
        for (i, m) in cat.iter().enumerate() {
            let st = engine_impl::dl_state(&m.id);
            if matches!(st, DlView::Missing) {
                continue;
            }
            any = true;
            let size = crate::meeting_models::size_label(m.bytes);
            let desc = match &st {
                DlView::Ready => format!("{size} · {}", m.note),
                DlView::Downloading(a, b) => tr!("quillset-set-downloading", done = crate::meeting_models::size_label(*a), total = crate::meeting_models::size_label(*b)),
                DlView::Verifying => tr!("quillset-set-verifying"),
                DlView::Paused(a, b) => tr!("quillset-set-download-paused", done = crate::meeting_models::size_label(*a), total = crate::meeting_models::size_label(*b)),
                DlView::DiskLow { need_mb, free_mb } => tr!("quillset-set-disk-low", need = *need_mb, free = *free_mb),
                DlView::Failed(e) => tr!("quillset-set-download-failed", error = e.as_str()),
                DlView::Missing => String::new(),
            };
            let id = m.id.clone();
            let id2 = m.id.clone();
            let mut ctl = div().flex().gap(t.space_2);
            if matches!(st, DlView::Paused(..) | DlView::Failed(_)) {
                ctl = ctl.child(Button::new(("quill-set-resume", i), tr!("quillset-set-resume")).sm().on_click(cx.listener(move |this, _, _, cx| this.setup_download(id2.clone(), cx))));
            }
            if matches!(st, DlView::Downloading(..)) {
                ctl = ctl.child(Button::new(("quill-set-pause", i), tr!("quillset-set-pause")).sm().ghost().on_click(cx.listener(|this, _, _, cx| this.setup_pause(cx))));
            }
            ctl = ctl.child(Button::new(("quill-set-del", i), tr!("common-delete")).sm().ghost().icon(IconName::Trash2).on_click(cx.listener(move |this, _, _, cx| {
                this.delete_engine_model(id.clone(), cx);
            })));
            let mut row = SettingsRow::new(m.name.clone()).description(desc).control(ctl);
            if let DlView::Downloading(a, b) = st {
                let f = if b > 0 { a as f32 / b as f32 } else { 0. };
                row = row.below(ProgressBar::new(f).animated(("quill-set-prog", i)));
            }
            if m.embedding {
                row = row.badge(StatusChip::new(tr!("quillset-set-search-badge")).tone(Tone::Neutral));
            }
            models = models.row(row);
        }
        if !any {
            models = models.row(SettingsRow::new(tr!("quillset-set-none-downloaded")).description(tr!("quillset-set-none-downloaded-desc")));
        }
        col = col.child(SettingsSection::new(tr!("quillset-set-models-section")).child(models));
        // Hugging Face or the organisation's mirror, and «Importar desde un fichero» (shared with Reuniones)
        if super::engine_glue::models_dir().is_some() {
            col = col.child(crate::model_source_ui::section(cx));
        }
        col.into_any_element()
    }
}

/// A fixed value instead of a control («Nunca pregunta», «Pregunta siempre», «Solo tú»).
fn fixed(t: &folio_ui::Tokens, icon: IconName, label: String) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(t.space_1_5)
        .h(gpui::px(28.))
        .px(t.space_2_5)
        .rounded(t.radius_md)
        .border_1()
        .border_dashed()
        .border_color(t.border_strong)
        .text_size(t.text_sm)
        .text_color(t.text_secondary)
        .child(Icon::new(icon).size(t.icon_xs).color(t.text_faint))
        .child(label)
        .into_any_element()
}
