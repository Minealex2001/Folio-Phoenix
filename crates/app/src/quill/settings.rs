//! Ajustes › Quill (mockup f-set): on/off, the connections (each with its key, region or address and models;
//! added, changed and removed here, picked from the chat's chip), the permission given to each cloud provider,
//! the notebook's index, local meaning search, the engine and its models on disk.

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
        };
        fade_in(div().w_full().child(body), replay_id("quill-settings", page as usize), &t).into_any_element()
    }

    /// «General»: Quill on or off.
    fn settings_general(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let hub = cx.entity();
        let p = self.prefs.clone();
        let fake = super::service::fake_mode();
        SettingsGroup::new()
            .row(
                SettingsRow::new("Activar Quill")
                    .description("Pregunta lo que quieras sobre la libreta abierta. Con Quill apagado no se carga ningún modelo ni se indexa nada.")
                    .control(Switch::new("quill-set-on", p.enabled).disabled(fake).on_change(move |on, _, cx| hub.update(cx, |this, cx| this.change_prefs(|p| p.enabled = on, cx)))),
            )
            // «Quill en la esquina» (corner.rs): «Ocultar siempre» and «Ocultar en esta página» are undone here
            .row({
                let h = cx.entity();
                SettingsRow::new("Quill en la esquina")
                    .description("Un botón abajo a la derecha para preguntar desde cualquier pantalla, con la página abierta como contexto.")
                    .control(Switch::new("quill-set-corner", p.corner.shown).on_change(move |on, _, cx| h.update(cx, |this, cx| this.change_prefs(|p| p.corner.shown = on, cx))))
            })
            .when(p.corner.shown, |g| {
                let h = cx.entity();
                g.row(
                    SettingsRow::new("Dónde se queda en las páginas")
                        .description("Flotando sobre la página, o al pie de la barra de iconos de la derecha. En las demás pantallas siempre flota.")
                        .control(Segmented::new("quill-set-rail", vec![("Flotando".into(), None), ("En la barra".into(), None)], p.corner.in_rail as usize).on_select(move |i, _, cx| {
                            h.update(cx, |this, cx| this.change_prefs(|p| p.corner.in_rail = i == 1, cx))
                        })),
                )
            })
            .when(!p.corner.hidden_pages.is_empty(), |g| {
                let h = cx.entity();
                let n = p.corner.hidden_pages.len();
                g.row(
                    SettingsRow::new(if n == 1 { "Oculto en 1 página".to_string() } else { format!("Oculto en {n} páginas") })
                        .description("Las páginas donde elegiste «Ocultar en esta página».")
                        .control(Button::new("quill-set-corner-pages", "Mostrar en todas").sm().outline().on_click(move |_, _, cx| h.update(cx, |this, cx| this.change_prefs(|p| p.corner.hidden_pages.clear(), cx)))),
                )
            })
            .into_any_element()
    }

    /// «Permisos» (mockup image 6): a rule per kind of change, «Borrar para siempre» fixed, what Quill never
    /// touches, and «Restablecer».
    fn settings_permissions(&mut self, cx: &mut Context<Self>) -> AnyElement {
        use folio_quill::tools::{Action, Rule};
        let t = tokens(cx).clone();
        let p = self.prefs.clone();
        let describe = |a: Action| match a {
            Action::EditPage => "Añadir, cambiar o quitar texto en una página que ya existe.",
            Action::CreatePage => "Páginas nuevas, como una agenda o un resumen.",
            Action::OrganizePages => "Renombrar, mover o cambiar el icono de una página.",
            Action::Tasks => "Crear tareas, completarlas, cambiar su fecha o su prioridad.",
            Action::Calendar => "Crear, cambiar o borrar eventos de los calendarios propios de la libreta. Los de cuentas, no.",
            Action::Trash => "Mover páginas a la papelera o sacarlas de ella. Se pueden recuperar.",
            Action::DeleteForever => "Vaciar la papelera o borrar una página sin papelera. No se puede deshacer.",
            Action::Appearance => "Solo el tema, el color de acento y la letra de los títulos.",
        };
        let mut group = SettingsGroup::new().row(
            SettingsRow::new("Leer la libreta")
                .description("Páginas, tareas, reuniones, eventos y memoria.")
                .control(fixed(&t, IconName::Eye, "Nunca pregunta")),
        );
        for a in Action::ALL {
            let row = SettingsRow::new(a.label()).description(describe(a));
            let row = if !a.can_always() {
                row.control(fixed(&t, IconName::Lock, "Pregunta siempre"))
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
            SettingsRow::new("Seguridad y ajustes de Quill")
                .description("Bloqueo y cifrado de la libreta, contraseñas, claves, cuentas, y los ajustes de Quill (modelo, permisos, memoria y apps conectadas). Quill nunca los cambia: solo tú.")
                .control(fixed(&t, IconName::Lock, "Solo tú")),
        );
        let changed = !p.rules.is_empty();
        let reset = Button::new("quill-perm-reset", "Restablecer").sm().ghost().icon(IconName::Undo2).disabled(!changed).on_click(cx.listener(|this, _, _, cx| {
            this.change_prefs(|p| p.rules.clear(), cx);
            cx.emit(super::service::QuillEvent::Toast { message: "Permisos restablecidos: Quill preguntará antes de cada cambio.".into(), error: false });
        }));
        div()
            .flex()
            .flex_col()
            .gap(t.space_4)
            .w_full()
            .child(div().text_size(t.text_sm).text_color(t.text_muted).child("Leer nunca pregunta. Para cambiar algo, Quill te pregunta salvo que hayas dicho «Permitir siempre» a ese tipo de acción."))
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
                            .child("Lo que se pide después de que Quill lea una reunión se pregunta siempre, aunque diga «Siempre»."),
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
                Button::new("quill-set-add-conn", "Añadir conexión").sm().icon(IconName::Plus).on_click(cx.listener(|this, _, _, cx| this.open_add_connection(cx))),
            ),
        );
        col = col.child(
            div()
                .flex()
                .flex_col()
                .gap(t.space_3)
                .child(div().text_size(t.text_sm).text_color(t.text_muted).child("Cada conexión es un proveedor con su clave, su región o su dirección, y los modelos que quieras tener a mano. Cambias de modelo desde el chat; las preguntas que ya se están respondiendo siguen con el suyo."))
                .child(list),
        );

        // «Qué usa cada cosa»: the model of each task (`settings_tasks.rs`)
        col = col.child(self.settings_tasks(&t, cx));

        if p.provider == Some(ProviderKind::Embedded) {
            let status = self.engine.status();
            let (s, loaded) = match &status {
                EngineStatus::Off => ("Descargado de la memoria. Se carga con la primera pregunta.".to_string(), false),
                EngineStatus::Loading { first: true, .. } => ("Preparando el modelo por primera vez…".to_string(), true),
                EngineStatus::Loading { .. } => ("Cargando el modelo…".to_string(), true),
                EngineStatus::Ready { .. } => (format!("En memoria. Se descarga solo tras {} sin preguntas.", super::engine_glue::idle_label()), true),
                EngineStatus::Yielded => ("Descargado mientras se graba una reunión.".to_string(), false),
                EngineStatus::Failed(e) => (format!("No arrancó: {e}"), false),
            };
            col = col.child(
                SettingsGroup::new().row(
                    SettingsRow::new("Motor de Folio en memoria")
                        .description(s)
                        .control(Button::new("quill-set-unload", "Descargar de la memoria").sm().ghost().disabled(!loaded).on_click(cx.listener(|this, _, _, cx| {
                            this.engine.unload();
                            cx.notify();
                        }))),
                ),
            );
        }

        // -- consent per cloud provider
        let mut privacy = SettingsGroup::new();
        let consented: Vec<ProviderKind> = p.consent.iter().filter_map(|id| ProviderKind::from_id(id)).filter(|k| needs_consent(*k)).collect();
        if consented.is_empty() {
            privacy = privacy.row(SettingsRow::new("Ningún proveedor en la nube tiene permiso").badge(crate::notebook_prefs::chip()).description("Antes de la primera pregunta a Mistral, OpenAI, Anthropic, Google, Meta o DeepSeek, Quill te dice qué enviará y te pide permiso."));
        }
        for (i, k) in consented.into_iter().enumerate() {
            privacy = privacy.row(
                SettingsRow::new(format!("{} puede recibir fragmentos de la libreta", k.label()))
                    .badge(crate::notebook_prefs::chip())
                    .description("Tu pregunta, los fragmentos que Quill encuentre y parte de la página abierta. Si lo retiras, te lo preguntará otra vez.")
                    .control(Button::new(("quill-set-revoke", i), "Retirar").sm().ghost().on_click(cx.listener(move |this, _, _, cx| this.revoke_consent(k, cx)))),
            );
        }
        col = col.child(SettingsSection::new("Privacidad").child(privacy));
        col.into_any_element()
    }

    /// One connection in Ajustes: name, provider, where it sends, key, models; «Usar», «Cambiar…», «Eliminar».
    fn connection_card(&mut self, c: &Connection, engine_models: &[String], t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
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
            (0, true) => "Ningún modelo descargado.".to_string(),
            (0, false) => "Sin modelos.".to_string(),
            (_, _) => shown.join(" · "),
        };
        let where_ = c.where_();
        let mut facts: Vec<String> = vec![c.kind.label().to_string()];
        match &where_ {
            super::prefs::Where::Local => facts.push("en este equipo, nada sale de él".into()),
            super::prefs::Where::Own(h) => facts.push(format!("va a {h}, una dirección tuya")),
            w => {
                let region = c.region_for().filter(|_| !c.kind.regions().is_empty());
                facts.push(match region {
                    Some(r) => format!("región {}", r.label()),
                    None => w.label().to_string(),
                });
            }
        }
        if c.kind == ProviderKind::Copilot {
            facts.push(c.custom_url().map(|u| u.trim_start_matches("https://").to_string()).unwrap_or_else(|| "github.com".into()));
            // Ajustes › Quill › Herramientas externas › «Dejar que GitHub Copilot use herramientas»
            facts.push(if self.prefs.copilot_tools { "con las herramientas de Quill (los cambios, con tus permisos)".into() } else { "solo preguntar, sin herramientas".into() });
        }
        if c.kind.needs_key() {
            facts.push(match keys::known(&c.id) {
                Some(KeyPlace::Keyring) => "clave guardada".into(),
                Some(KeyPlace::Session) => "clave solo en esta sesión".into(),
                None => "sin clave".into(),
            });
        }
        let (cu, ce, cd) = (c.id.clone(), c.id.clone(), c.id.clone());
        let mut buttons = div().flex().flex_none().items_center().gap(t.space_1_5);
        if active.is_none() {
            buttons = buttons.child(Button::new(SharedString::from(format!("quill-conn-use-{}", c.id)), "Usar").sm().on_click(cx.listener(move |this, _, _, cx| this.use_connection(&cu, cx))));
        }
        buttons = buttons.child(Button::new(SharedString::from(format!("quill-conn-edit-{}", c.id)), "Cambiar…").sm().ghost().on_click(cx.listener(move |this, _, _, cx| {
            if ce == ENGINE_ID {
                this.setup = super::setup::Setup::start(Some(SetupPath::Engine), &this.prefs, None);
                this.show_setup(cx);
            } else {
                this.open_edit_connection(&ce, cx);
            }
        })));
        if !is_engine {
            buttons = buttons.child(
                IconButton::new(SharedString::from(format!("quill-conn-del-{}", c.id)), IconName::Trash2).sm().tooltip("Eliminar").on_click(cx.listener(move |this, _, _, cx| this.ask_delete_connection(&cd, cx))),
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
                            .children(on.then(|| fade_in(div().flex_none().child(StatusChip::new("En uso").tone(Tone::Accent).icon(IconName::Check)), replay_id(format!("quill-conn-on-{}", c.id), self.conns.active_epoch), t))),
                    )
                    .child(div().text_size(t.text_xs).text_color(t.text_muted).child(facts.join(" · ")))
                    .child(div().text_size(t.text_xs).text_color(t.text_faint).child(match active {
                        Some(a) if !a.model.is_empty() => format!("Modelos: {models_line} · en uso: {}", super::service::model_display(c.kind, &a.model)),
                        _ => format!("Modelos: {models_line}"),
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
            .child(head);
        // Where it sends, said where it is seen: the notice of a provider with no EU option, the region's note.
        if c.custom_url().is_none() || c.kind == ProviderKind::Copilot {
            if let Some(n) = super::service::no_eu_notice(c.kind) {
                card = card.child(Callout::new().tone(folio_ui::surfaces::CalloutTone::Warning).icon(IconName::TriangleAlert).text(n));
            } else if let Some(n) = super::service::provider_note(c.kind, c.region_for()) {
                card = card.child(div().text_size(t.text_xs).text_color(t.text_faint).child(n));
            }
        } else if c.kind.needs_key() {
            card = card.child(div().text_size(t.text_xs).text_color(t.text_faint).child("Con una dirección propia, Folio no sabe dónde se procesa."));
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
            "Abre una libreta para ver su índice.".to_string()
        } else if !p.enabled {
            "Con Quill apagado no se indexa.".to_string()
        } else if let Some(e) = &ix.error {
            e.clone()
        } else if ix.paused {
            format!("{} fragmentos. En pausa mientras se graba una reunión.", ix.chunks)
        } else if ix.pending > 0 {
            format!("{} fragmentos · faltan {} elementos por leer.", ix.chunks, ix.pending)
        } else {
            format!("{} fragmentos, al día. Se hace en este equipo y se guarda dentro de la libreta.", ix.chunks)
        };
        let badge = if ix.running && !ix.paused { Some(StatusChip::new("Indexando").tone(Tone::Accent).icon(IconName::LoaderCircle)) } else { None };
        let mut ix_row = SettingsRow::new("Índice de la libreta").description(ix_desc).control(
            Button::new("quill-set-rebuild", "Reconstruir")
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
                format!("Encuentra notas por lo que dicen, no solo por las palabras exactas. {} fragmentos ya se pueden buscar así.", ix.vectors)
            } else {
                "Encuentra notas por lo que dicen, no solo por las palabras exactas. Necesita el modelo de búsqueda descargado y un equipo que pueda; si no, Quill busca por palabras.".to_string()
            }
        } else {
            "Apagada: Quill busca solo por palabras.".to_string()
        };
        let mut ix_group = SettingsGroup::new().row(ix_row).row(
            SettingsRow::new("Búsqueda por significado en este equipo")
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
                SettingsRow::new(format!("Falta el modelo de búsqueda ({})", e.name))
                    .description(format!("{} · se descarga una vez y vale para todas las libretas. Sin él, Quill busca por palabras.", crate::meeting_models::size_label(e.bytes)))
                    .control(
                        Button::new("quill-set-emb-dl", format!("Descargar ({})", crate::meeting_models::size_label(e.bytes)))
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
                DlView::Downloading(a, b) => format!("Descargando: {} de {}", crate::meeting_models::size_label(*a), crate::meeting_models::size_label(*b)),
                DlView::Verifying => "Comprobando el archivo…".into(),
                DlView::Paused(a, b) => format!("Descarga en pausa: {} de {}", crate::meeting_models::size_label(*a), crate::meeting_models::size_label(*b)),
                DlView::DiskLow { need_mb, free_mb } => format!("No hay espacio: hacen falta {need_mb} MB y quedan {free_mb} MB."),
                DlView::Failed(e) => format!("La descarga falló: {e}"),
                DlView::Missing => String::new(),
            };
            let id = m.id.clone();
            let id2 = m.id.clone();
            let mut ctl = div().flex().gap(t.space_2);
            if matches!(st, DlView::Paused(..) | DlView::Failed(_)) {
                ctl = ctl.child(Button::new(("quill-set-resume", i), "Reanudar").sm().on_click(cx.listener(move |this, _, _, cx| this.setup_download(id2.clone(), cx))));
            }
            if matches!(st, DlView::Downloading(..)) {
                ctl = ctl.child(Button::new(("quill-set-pause", i), "Pausar").sm().ghost().on_click(cx.listener(|this, _, _, cx| this.setup_pause(cx))));
            }
            ctl = ctl.child(Button::new(("quill-set-del", i), "Borrar").sm().ghost().icon(IconName::Trash2).on_click(cx.listener(move |this, _, _, cx| {
                let id = id.clone();
                if this.prefs.model_for(ProviderKind::Embedded) == id {
                    this.engine.unload();
                }
                match engine_impl::delete(&id) {
                    Ok(()) => cx.emit(super::service::QuillEvent::Toast { message: "Modelo borrado del equipo.".into(), error: false }),
                    Err(e) => cx.emit(super::service::QuillEvent::Toast { message: e, error: true }),
                }
                cx.notify();
            })));
            let mut row = SettingsRow::new(m.name.clone()).description(desc).control(ctl);
            if let DlView::Downloading(a, b) = st {
                let f = if b > 0 { a as f32 / b as f32 } else { 0. };
                row = row.below(ProgressBar::new(f).animated(("quill-set-prog", i)));
            }
            if m.embedding {
                row = row.badge(StatusChip::new("Búsqueda").tone(Tone::Neutral));
            }
            models = models.row(row);
        }
        if !any {
            models = models.row(SettingsRow::new("Ningún modelo descargado").description("Los modelos del motor de Folio se guardan fuera de las libretas y valen para todas."));
        }
        col = col.child(SettingsSection::new("Modelos en este equipo").child(models));
        // Hugging Face or the organisation's mirror, and «Importar desde un fichero» (shared with Reuniones)
        if super::engine_glue::models_dir().is_some() {
            col = col.child(crate::model_source_ui::section(cx));
        }
        col.into_any_element()
    }
}

/// A fixed value instead of a control («Nunca pregunta», «Pregunta siempre», «Solo tú»).
fn fixed(t: &folio_ui::Tokens, icon: IconName, label: &'static str) -> AnyElement {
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
