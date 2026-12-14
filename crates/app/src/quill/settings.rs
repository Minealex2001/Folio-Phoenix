//! Ajustes › Quill (mockup f-set): on/off, the model and where it runs, the key, the permission given to
//! each cloud provider, the notebook's index, local meaning search, the engine and its models on disk.

use folio_llm::{ProviderKind, Region};
use folio_ui::forms::{Segmented, SettingsGroup, SettingsRow, SettingsSection};
use folio_ui::motion::{fade_in, replay_id};
use folio_ui::prelude::*;
use gpui::prelude::*;
use gpui::{AnyElement, Context, Window, div};

use super::engine_glue::EngineStatus;
use super::engine_impl::{self, DlView};
use super::keys::{self, KeyPlace};
use super::service::{QuillHub, needs_consent};
use super::setup::Path as SetupPath;
use super::view::run_blocking;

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
            // Drawn by Ajustes itself (`settings_mcp::section`).
            super::SettingsPage::Apps => div().into_any_element(),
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
            Action::Trash => "Se puede recuperar desde la papelera.",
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
                            crate::diag::info("quill: regla", &[("accion", a.id().into()), ("regla", super::changes::rule_label(r).into())]);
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

    /// «Modelo y proveedor»: provider and model, key, region, «Avanzado», and the permission of each cloud provider.
    fn settings_model(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx).clone();
        let hub = cx.entity();
        let p = self.prefs.clone();
        let mut col = div().flex().flex_col().gap(t.space_6).w_full();

        // -- the model
        let (title, desc) = match p.provider {
            None => ("Sin elegir".to_string(), "Quill necesita un modelo para responder.".to_string()),
            Some(k) => {
                let model = super::service::model_display(k, &p.model_for(k));
                let where_ = match k {
                    ProviderKind::Embedded => "En este equipo, con el motor de Folio. Nada sale del equipo.".to_string(),
                    ProviderKind::Ollama | ProviderKind::LmStudio => format!("En este equipo, con {}. Nada sale del equipo.", k.label()),
                    ProviderKind::Fake => "Proveedor de prueba (solo en desarrollo): no usa ningún modelo.".to_string(),
                    _ => {
                        let url = p.base_url_for(k);
                        match super::service::endpoint_of(k, &url) {
                            (_, Some(host)) => format!("Con tu clave de {}. Lo que Quill lea para responder va a {host}, una dirección que pusiste tú.", k.label()),
                            (region, None) => format!(
                                "Con tu clave de {}. Lo que Quill lea para responder va a {}{}.{}",
                                k.label(),
                                k.label(),
                                super::service::region_suffix(region),
                                super::service::provider_note(k, region).filter(|_| super::service::no_eu_notice(k).is_none()).map(|n| format!(" {n}")).unwrap_or_default()
                            ),
                        }
                    }
                };
                (if model.is_empty() { k.label().to_string() } else { format!("{model} · {}", k.label()) }, where_)
            }
        };
        let mut model_group = SettingsGroup::new().row(
            SettingsRow::new(title).description(desc).control(Button::new("quill-set-change", "Cambiar…").sm().on_click(cx.listener(|this, _, _, cx| this.open_setup(None, cx)))),
        );
        if let Some(k) = p.provider.filter(|k| k.needs_key()) {
            let place = keys::known(k);
            let desc = match place {
                Some(pl) => keys::place_text(pl),
                None => "No hay ninguna clave guardada.".to_string(),
            };
            let mut ctl = div().flex().gap(t.space_2).child(Button::new("quill-set-key", if place.is_some() { "Reemplazar" } else { "Añadir" }).sm().on_click(cx.listener(|this, _, _, cx| this.open_setup(Some(SetupPath::Key), cx))));
            if place.is_some() {
                ctl = ctl.child(Button::new("quill-set-unkey", "Quitar").sm().ghost().on_click(cx.listener(move |this, _, _, cx| {
                    std::thread::spawn(move || keys::delete(k));
                    cx.emit(super::service::QuillEvent::Toast { message: "Clave quitada.".into(), error: false });
                    this.reload_prefs(cx);
                })));
            }
            let badge = match place {
                Some(KeyPlace::Session) => Some(StatusChip::new("Solo en esta sesión").tone(Tone::Warning)),
                _ => None,
            };
            let mut row = SettingsRow::new(format!("Clave de {}", k.label())).description(desc).control(ctl);
            if let Some(b) = badge {
                row = row.badge(b);
            }
            model_group = model_group.row(row);
            // The region, for providers that offer several, unless the user set their own address.
            let regions = k.regions();
            if !regions.is_empty() && p.custom_url(k).is_none() {
                let cur = p.region_for(k);
                let sel = regions.iter().position(|r| Some(*r) == cur).unwrap_or(0);
                let h = hub.clone();
                let mut row = SettingsRow::new("Región")
                    .description(super::service::provider_note(k, cur).unwrap_or_default())
                    .control(Segmented::new("quill-set-region", regions.iter().map(|r| (r.label().into(), None)).collect(), sel).on_select(move |i, _, cx| {
                        let r = regions[i];
                        h.update(cx, |this, cx| this.settings_region(k, r, cx));
                    }));
                if let Some((msg, eu_refused)) = self.set_region_problem.clone() {
                    let mut body = div().flex().flex_col().items_start().gap(t.space_2).child(div().text_size(t.text_sm).text_color(t.text).child(msg));
                    if eu_refused {
                        body = body.child(
                            Button::new("quill-set-use-global", "Usar la región Global")
                                .sm()
                                .on_click(cx.listener(move |this, _, _, cx| this.settings_region(k, Region::Global, cx))),
                        );
                    }
                    row = row.below(fade_in(
                        folio_ui::surfaces::Callout::new().tone(folio_ui::surfaces::CalloutTone::Danger).icon(IconName::CircleAlert).child(body),
                        replay_id("quill-set-region-problem", 0),
                        &t,
                    ));
                }
                model_group = model_group.row(row);
            }
            // No EU option: said where it is seen, not only in the sentence above.
            if let Some(n) = super::service::no_eu_notice(k).filter(|_| p.custom_url(k).is_none()) {
                model_group = model_group.row(
                    SettingsRow::new("Fuera de la Unión Europea")
                        .below(folio_ui::surfaces::Callout::new().tone(folio_ui::surfaces::CalloutTone::Warning).icon(IconName::TriangleAlert).text(n)),
                );
            }
            model_group = model_group.row(self.settings_address_row(k, &t, cx));
        }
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
            model_group = model_group.row(
                SettingsRow::new("Motor de Folio")
                    .description(s)
                    .control(Button::new("quill-set-unload", "Descargar de la memoria").sm().ghost().disabled(!loaded).on_click(cx.listener(|this, _, _, cx| {
                        this.engine.unload();
                        cx.notify();
                    }))),
            );
        }
        col = col.child(model_group);

        // -- consent per cloud provider
        let mut privacy = SettingsGroup::new();
        let consented: Vec<ProviderKind> = p.consent.iter().filter_map(|id| ProviderKind::from_id(id)).filter(|k| needs_consent(*k)).collect();
        if consented.is_empty() {
            privacy = privacy.row(SettingsRow::new("Ningún proveedor en la nube tiene permiso").description("Antes de la primera pregunta a Mistral, OpenAI, Anthropic, Google, Meta o DeepSeek, Quill te dice qué enviará y te pide permiso."));
        }
        for (i, k) in consented.into_iter().enumerate() {
            privacy = privacy.row(
                SettingsRow::new(format!("{} puede recibir fragmentos de la libreta", k.label()))
                    .description("Tu pregunta, los fragmentos que Quill encuentre y parte de la página abierta. Si lo retiras, te lo preguntará otra vez.")
                    .control(Button::new(("quill-set-revoke", i), "Retirar").sm().ghost().on_click(cx.listener(move |this, _, _, cx| this.revoke_consent(k, cx)))),
            );
        }
        col = col.child(SettingsSection::new("Privacidad").child(privacy));
        col.into_any_element()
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
        col.into_any_element()
    }
}

impl QuillHub {
    /// «Región» in Ajustes: saved, then checked against the model in use (each region serves its own models).
    fn settings_region(&mut self, kind: ProviderKind, r: Region, cx: &mut Context<Self>) {
        self.change_prefs(|p| {
            p.regions.insert(kind.id().to_string(), r.id().to_string());
        }, cx);
        let url = self.prefs.base_url_for(kind);
        // The address editor, if open, follows the region.
        let shown = url.clone();
        self.set_url_field.update(cx, |f, cx| f.set_value(&shown, cx));
        let model = self.prefs.model_for(kind);
        let url_checked = url.clone();
        self.set_region_problem = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = run_blocking(move || {
                let key = keys::load(kind);
                super::backend::list_models(kind, &url, key.as_deref().map(|s| s.as_str()))
            })
            .await;
            this.update(cx, |this, cx| {
                // Said under «Región» (a toast would sit behind the Ajustes window).
                this.set_region_problem = match res {
                    Ok(list) if model.is_empty() || list.iter().any(|m| m.trim_start_matches("models/") == model) => None,
                    Ok(_) => Some((format!("{} no ofrece {} en la región {}. Elige otro modelo en «Cambiar…».", kind.label(), super::service::model_display(kind, &model), r.label()), false)),
                    Err(e) if super::service::eu_key_refused(kind, &url_checked, e.kind) => Some((super::service::EU_KEY_REFUSED.to_string(), true)),
                    Err(e) => Some((format!("No se pudo comprobar la región {}: {}", r.label(), e.message), false)),
                };
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// «Avanzado › Dirección del servidor» in Ajustes (folded): the official address of the region, or the user's own.
    fn settings_address_row(&mut self, kind: ProviderKind, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> SettingsRow {
        let custom = self.prefs.custom_url(kind);
        let current = self.prefs.base_url_for(kind);
        if !self.set_url_open {
            let desc = match &custom {
                Some(u) => format!("{u} (tuya). Folio no sabe dónde se procesa con ella."),
                None => format!("{current} (oficial)."),
            };
            return SettingsRow::new("Avanzado: dirección del servidor").description(desc).control(
                Button::new("quill-set-url-open", "Cambiar…").sm().ghost().on_click(cx.listener(move |this, _, _, cx| {
                    let url = this.prefs.base_url_for(kind);
                    this.set_url_field.update(cx, |f, cx| f.set_value(&url, cx));
                    this.set_url_error = None;
                    this.set_url_open = true;
                    cx.notify();
                })),
            );
        }
        let hint = self.set_url_error.clone().unwrap_or_else(|| {
            format!("Solo para un proxy o una pasarela que hable la API de {}. Al guardar, Folio la comprueba pidiendo la lista de modelos.", kind.label())
        });
        let field = div()
            .flex()
            .flex_col()
            .gap(t.space_1)
                        .child(self.set_url_field.clone())
            .child(div().text_size(t.text_xs).text_color(if self.set_url_error.is_some() { t.danger } else { t.text_faint }).child(hint));
        let buttons = div()
            .flex()
            .gap(t.space_2)
            .child(Button::new("quill-set-url-save", if self.set_url_busy { "Comprobando…" } else { "Guardar" }).sm().primary().disabled(self.set_url_busy).on_click(cx.listener(|this, _, _, cx| this.settings_save_url(cx))))
            .child(Button::new("quill-set-url-reset", "Restablecer").sm().ghost().disabled(custom.is_none() || self.set_url_busy).on_click(cx.listener(move |this, _, _, cx| {
                this.change_prefs(|p| {
                    p.custom_urls.remove(kind.id());
                }, cx);
                let url = this.prefs.base_url_for(kind);
                this.set_url_field.update(cx, |f, cx| f.set_value(&url, cx));
                this.set_url_error = None;
                cx.notify();
            })))
            .child(Button::new("quill-set-url-close", "Cerrar").sm().ghost().on_click(cx.listener(|this, _, _, cx| {
                this.set_url_open = false;
                cx.notify();
            })));
        SettingsRow::new("Avanzado: dirección del servidor")
            .description(format!("Oficial: {}", self.prefs.official_url(kind)))
            .below(fade_in(div().flex().flex_col().gap(t.space_2).child(field).child(buttons), replay_id("quill-set-url", 0), t))
    }

    /// Saves the address typed in Ajustes once the provider answers there with its list of models.
    pub(crate) fn settings_save_url(&mut self, cx: &mut Context<Self>) {
        let Some(kind) = self.prefs.provider.filter(|k| k.needs_key()) else { return };
        let typed = self.set_url_field.read(cx).value().trim().trim_end_matches('/').to_string();
        let official = self.prefs.official_url(kind);
        if typed.is_empty() || typed == official {
            self.change_prefs(|p| {
                p.custom_urls.remove(kind.id());
            }, cx);
            self.set_url_open = false;
            cx.notify();
            return;
        }
        let url = match super::prefs::check_server_url(&typed) {
            Ok(u) => u,
            Err(e) => {
                self.set_url_error = Some(e.into());
                cx.notify();
                return;
            }
        };
        self.set_url_busy = true;
        self.set_url_error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let u = url.clone();
            let res = run_blocking(move || {
                let key = keys::load(kind);
                super::backend::list_models(kind, &u, key.as_deref().map(|s| s.as_str()))
            })
            .await;
            this.update(cx, |this, cx| {
                this.set_url_busy = false;
                match res {
                    Ok(_) => {
                        this.change_prefs(|p| {
                            if super::prefs::is_official(kind, &url) {
                                p.custom_urls.remove(kind.id());
                                if let Some(r) = Region::of_url(&url).filter(|r| kind.regions().contains(r)) {
                                    p.regions.insert(kind.id().to_string(), r.id().to_string());
                                }
                            } else {
                                p.custom_urls.insert(kind.id().to_string(), url.clone());
                            }
                        }, cx);
                        this.set_url_open = false;
                    }
                    Err(e) => this.set_url_error = Some(format!("No responde como {}: {}", kind.label(), e.message)),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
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
