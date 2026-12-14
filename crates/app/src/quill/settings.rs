//! Ajustes › Quill (mockup f-set): on/off, the model and where it runs, the key, the permission given to
//! each cloud provider, the notebook's index, local meaning search, the engine and its models on disk.

use folio_llm::ProviderKind;
use folio_ui::forms::{SettingsGroup, SettingsRow, SettingsSection};
use folio_ui::motion::{fade_in, replay_id};
use folio_ui::prelude::*;
use gpui::prelude::*;
use gpui::{AnyElement, Context, Window, div};

use super::engine_glue::EngineStatus;
use super::engine_impl::{self, DlView};
use super::keys::{self, KeyPlace};
use super::service::{QuillHub, needs_consent};
use super::setup::Path as SetupPath;

impl QuillHub {
    pub(crate) fn render_settings(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx).clone();
        let hub = cx.entity();
        let p = self.prefs.clone();
        let fake = super::service::fake_mode();
        let mut col = div().flex().flex_col().gap(t.space_6).w_full();

        // -- Quill on/off
        let h = hub.clone();
        col = col.child(
            SettingsSection::new("General").child(
                SettingsGroup::new().row(
                    SettingsRow::new("Activar Quill")
                        .description("Pregunta lo que quieras sobre la libreta abierta. Con Quill apagado no se carga ningún modelo ni se indexa nada.")
                        .control(Switch::new("quill-set-on", p.enabled).disabled(fake).on_change(move |on, _, cx| h.update(cx, |this, cx| this.change_prefs(|p| p.enabled = on, cx)))),
                ),
            ),
        );

        // -- the model
        let (title, desc) = match p.provider {
            None => ("Sin elegir".to_string(), "Quill necesita un modelo para responder.".to_string()),
            Some(k) => {
                let model = super::service::model_display(k, &p.model_for(k));
                let where_ = match k {
                    ProviderKind::Embedded => "En este equipo, con el motor de Folio. Nada sale del equipo.".to_string(),
                    ProviderKind::Ollama | ProviderKind::LmStudio => format!("En este equipo, con {}. Nada sale del equipo.", k.label()),
                    ProviderKind::Fake => "Proveedor de prueba (solo en desarrollo): no usa ningún modelo.".to_string(),
                    _ => format!("Con tu clave de {}. Lo que Quill lea para responder va a {}.", k.label(), k.label()),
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
        col = col.child(SettingsSection::new("Modelo").child(model_group));

        // -- consent per cloud provider
        let mut privacy = SettingsGroup::new();
        let consented: Vec<ProviderKind> = p.consent.iter().filter_map(|id| ProviderKind::from_id(id)).filter(|k| needs_consent(*k)).collect();
        if consented.is_empty() {
            privacy = privacy.row(SettingsRow::new("Ningún proveedor en la nube tiene permiso").description("Antes de la primera pregunta a Mistral, OpenAI, Anthropic o Google, Quill te dice qué enviará y te pide permiso."));
        }
        for (i, k) in consented.into_iter().enumerate() {
            privacy = privacy.row(
                SettingsRow::new(format!("{} puede recibir fragmentos de la libreta", k.label()))
                    .description("Tu pregunta, los fragmentos que Quill encuentre y parte de la página abierta. Si lo retiras, te lo preguntará otra vez.")
                    .control(Button::new(("quill-set-revoke", i), "Retirar").sm().ghost().on_click(cx.listener(move |this, _, _, cx| this.revoke_consent(k, cx)))),
            );
        }
        col = col.child(SettingsSection::new("Privacidad").child(privacy));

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
        col = col.child(SettingsSection::new("Índice").child(ix_group));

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

        fade_in(col, replay_id("quill-settings", 0), &t).into_any_element()
    }
}
