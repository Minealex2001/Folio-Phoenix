//! «Origen de los modelos»: where the public models come from (Hugging Face or the organisation's mirror, with
//! «Probar»), and «Importar desde un fichero». The same component sits in Ajustes › Reuniones, in Ajustes › Quill
//! e IA › Índice y motor and, folded to one line, under the download of Quill's set-up (where a blocked network
//! shows first). The state is shared (`model_source`, `model_import`); each place owns its own view.

use std::path::PathBuf;
use std::time::Duration;

use folio_ui::forms::{Segmented, SettingsGroup, SettingsRow, SettingsSection};
use folio_ui::motion::{fade_in, replay_id};
use folio_ui::prelude::*;
use gpui::prelude::*;
use gpui::{AnyElement, App, Context, Entity, Global, SharedString, Task, Window, div};

use crate::field::{FieldEvent, TextField};
use crate::model_import::{self, ImportView};
use crate::model_source::{self, Source};

#[derive(Clone, Debug, PartialEq)]
enum Probe {
    Idle,
    Running,
    Ok,
    Failed(String),
}

pub struct ModelSourceView {
    /// Folded to one line until «Más opciones» (Quill's set-up).
    compact: bool,
    expanded: bool,
    field: Entity<TextField>,
    /// Why the typed address is not one (shown once the field was left or «Probar» pressed).
    addr_error: Option<&'static str>,
    probe: Probe,
    /// Bumped when a result line changes, so it fades in again.
    epoch: usize,
    poll: Option<Task<()>>,
    work: Option<Task<()>>,
    _sub: gpui::Subscription,
}

struct Views {
    full: Entity<ModelSourceView>,
    compact: Entity<ModelSourceView>,
}
impl Global for Views {}

fn views(cx: &mut App) -> &Views {
    if cx.try_global::<Views>().is_none() {
        let full = cx.new(|cx| ModelSourceView::new(false, cx));
        let compact = cx.new(|cx| ModelSourceView::new(true, cx));
        cx.set_global(Views { full, compact });
    }
    cx.global::<Views>()
}

/// The whole section (Ajustes).
pub fn section(cx: &mut App) -> AnyElement {
    views(cx).full.clone().into_any_element()
}

/// One line that unfolds (Quill's set-up, under a model's download).
pub fn compact(cx: &mut App) -> AnyElement {
    views(cx).compact.clone().into_any_element()
}

impl ModelSourceView {
    fn new(compact: bool, cx: &mut Context<Self>) -> Self {
        let s = model_source::get();
        let field = cx.new(|cx| {
            let mut f = TextField::plain(if compact { "ms-addr-c" } else { "ms-addr" }, "https://servidor/ruta-de-la-replica", cx).icon(IconName::Link).max_chars(400);
            f.set_value(&s.mirror, cx);
            f
        });
        let sub = cx.subscribe(&field, |this, f, ev: &FieldEvent, cx| match ev {
            FieldEvent::Changed => {
                let text = f.read(cx).value().to_string();
                model_source::set(Source { mirror: text, ..model_source::get() });
                this.addr_error = None;
                this.probe = Probe::Idle;
                cx.notify();
            }
            FieldEvent::Submit => this.run_probe(cx),
            FieldEvent::Escape => {}
        });
        let mut me = Self { compact, expanded: false, field, addr_error: None, probe: Probe::Idle, epoch: 0, poll: None, work: None, _sub: sub };
        if matches!(model_import::view(), ImportView::Running { .. }) {
            me.start_poll(cx);
        }
        me
    }

    fn set_use_mirror(&mut self, on: bool, cx: &mut Context<Self>) {
        let mut s = model_source::get();
        s.use_mirror = on;
        // the other place's field shows the same address
        s.mirror = self.field.read(cx).value().to_string();
        model_source::set(s);
        self.probe = Probe::Idle;
        self.addr_error = None;
        cx.refresh_windows();
    }

    fn run_probe(&mut self, cx: &mut Context<Self>) {
        let endpoint = match model_source::normalize(self.field.read(cx).value()) {
            Ok(e) => e,
            Err(e) => {
                self.addr_error = Some(e);
                self.epoch += 1;
                cx.notify();
                return;
            }
        };
        self.addr_error = None;
        self.probe = Probe::Running;
        self.epoch += 1;
        cx.notify();
        self.work = Some(cx.spawn(async move |this, cx| {
            let r = cx.background_executor().spawn(async move { model_source::probe(&endpoint) }).await;
            this.update(cx, |this, cx| {
                this.probe = match r {
                    Ok(()) => Probe::Ok,
                    Err(e) => Probe::Failed(e),
                };
                this.epoch += 1;
                cx.notify();
            })
            .ok();
        }));
    }

    fn pick_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let forced = crate::first_run::test_pick("FOLIO_TEST_PICK_MODEL");
        let ask = forced.is_none().then(|| cx.prompt_for_paths(gpui::PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Importar".into()) }));
        cx.spawn_in(window, async move |this, cx| {
            let path: Option<PathBuf> = match (forced, ask) {
                (Some(p), _) => Some(p),
                (None, Some(rx)) => rx.await.ok().and_then(|r| r.ok()).flatten().and_then(|v| v.into_iter().next()),
                _ => None,
            };
            let Some(path) = path else { return };
            this.update(cx, |this, cx| {
                model_import::start(path);
                this.epoch += 1;
                this.start_poll(cx);
                cx.refresh_windows();
            })
            .ok();
        })
        .detach();
    }

    /// Repaint while an import runs; once it ends, every window (the model lists show it ready).
    fn start_poll(&mut self, cx: &mut Context<Self>) {
        self.poll = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(250)).await;
                let running = matches!(model_import::view(), ImportView::Running { .. });
                let ok = this
                    .update(cx, |this, cx| {
                        if !running {
                            this.epoch += 1;
                            cx.refresh_windows();
                        }
                        cx.notify();
                    })
                    .is_ok();
                if !running || !ok {
                    break;
                }
            }
        }));
    }

    fn id(&self, s: &str) -> SharedString {
        SharedString::from(format!("{s}{}", if self.compact { "-c" } else { "" }))
    }

    fn import_control(&mut self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let _ = t;
        let running = matches!(model_import::view(), ImportView::Running { .. });
        Button::new(self.id("ms-import"), "Importar desde un fichero…")
            .sm()
            .outline()
            .icon(IconName::FolderOpen)
            .disabled(running)
            .on_click(cx.listener(|this, _, window, cx| this.pick_file(window, cx)))
            .into_any_element()
    }

    fn import_below(&mut self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        let size = crate::meeting_models::size_label;
        let el: AnyElement = match model_import::view() {
            ImportView::Idle => return None,
            ImportView::Running { name, done, total } => {
                let f = if total > 0 { done as f32 / total as f32 } else { 0. };
                div()
                    .flex()
                    .flex_col()
                    .gap(t.space_1)
                    .child(ProgressBar::new(f).animated(self.id("ms-import-prog")))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.space_2)
                            .child(div().flex_1().text_size(t.text_xs).text_color(t.text_muted).child(SharedString::from(format!("Copiando y comprobando {name}: {} de {} · {} %", size(done), size(total), (f * 100.).round() as u32))))
                            .child(Button::new(self.id("ms-import-cancel"), "Cancelar").sm().ghost().icon(IconName::X).on_click(|_, _, _| model_import::cancel())),
                    )
                    .into_any_element()
            }
            ImportView::Done(name) => result_line(t, IconName::CircleCheck, t.accent_text, format!("{name} importado: comprobado con su huella SHA-256 y listo para usar."), self.id("ms-import-x"), cx),
            ImportView::Failed(e) => result_line(t, IconName::CircleAlert, t.danger_text, e, self.id("ms-import-x"), cx),
        };
        Some(fade_in(div().child(el), replay_id(self.id("ms-import-line"), self.epoch), t).into_any_element())
    }

    fn mirror_rows(&mut self, t: &folio_ui::Tokens, g: SettingsGroup, cx: &mut Context<Self>) -> SettingsGroup {
        let s = model_source::get();
        let ix = usize::from(s.use_mirror);
        let seg = Segmented::new(self.id("ms-origin"), vec![("Hugging Face".into(), None), ("Réplica de tu organización".into(), None)], ix).on_select({
            let me = cx.entity();
            move |ix, _, app| me.update(app, |this, cx| this.set_use_mirror(ix == 1, cx))
        });
        let mut g = g.row(
            SettingsRow::new("Descargar de")
                .description("Los modelos de Quill y de las transcripciones vienen de Hugging Face. Si tu red no llega a Hugging Face, usa una réplica de tu organización (Artifactory, Nexus…) con las mismas rutas que huggingface.co. Venga de donde venga, Folio comprueba la huella SHA-256 de cada fichero con la del oficial. Los modelos de separar hablantes vienen de GitHub y no cambian.")
                .control(seg),
        );
        if s.use_mirror {
            let probe_btn = Button::new(self.id("ms-probe"), "Probar").sm().outline().icon(IconName::RefreshCw).disabled(self.probe == Probe::Running).on_click(cx.listener(|this, _, _, cx| this.run_probe(cx)));
            let line: Option<AnyElement> = match (&self.addr_error, &self.probe) {
                (Some(e), _) => Some(status_line(t, IconName::CircleAlert, t.danger_text, (*e).to_string())),
                (None, Probe::Running) => Some(status_line(t, IconName::LoaderCircle, t.text_muted, "Preguntando a la réplica…".into())),
                (None, Probe::Ok) => Some(status_line(t, IconName::CircleCheck, t.accent_text, "La réplica responde y tiene los modelos.".into())),
                (None, Probe::Failed(e)) => Some(status_line(t, IconName::CircleAlert, t.danger_text, e.clone())),
                (None, Probe::Idle) => None,
            };
            let mut row = SettingsRow::new("Dirección de la réplica")
                .description("La que tu departamento de sistemas use para Hugging Face, por ejemplo https://artifactory.empresa/artifactory/api/huggingfaceml/huggingface. Folio no envía credenciales.")
                .control(div().flex().items_center().gap(t.space_2).child(div().w(gpui::px(320.)).child(self.field.clone())).child(probe_btn));
            if let Some(l) = line {
                row = row.below(fade_in(div().child(l), replay_id(self.id("ms-probe-line"), self.epoch), t));
            }
            g = g.row(row);
        }
        g
    }
}

fn status_line(t: &folio_ui::Tokens, icon: IconName, color: gpui::Hsla, text: String) -> AnyElement {
    div()
        .flex()
        .items_start()
        .gap(t.space_1_5)
        .text_size(t.text_xs)
        .text_color(color)
        .child(Icon::new(icon).size(t.icon_xs).color(color))
        .child(div().flex_1().min_w_0().child(SharedString::from(text)))
        .into_any_element()
}

fn result_line(t: &folio_ui::Tokens, icon: IconName, color: gpui::Hsla, text: String, close_id: SharedString, cx: &mut Context<ModelSourceView>) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(t.space_2)
        .child(div().flex_1().child(status_line(t, icon, color, text)))
        .child(Button::new(close_id, "").sm().ghost().icon(IconName::X).tooltip("Quitar este aviso").on_click(cx.listener(|_, _, _, cx| {
            model_import::dismiss();
            cx.notify();
        })))
        .into_any_element()
}

impl Render for ModelSourceView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        // the address typed in the other place shows here too
        let saved = model_source::get().mirror;
        if self.field.read(cx).value() != saved {
            self.field.update(cx, |f, cx| f.set_value(&saved, cx));
        }
        if self.compact && !self.expanded {
            let mut col = div().flex().flex_col().gap(t.space_1_5);
            col = col.child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(t.space_2)
                    .child(div().text_size(t.text_xs).text_color(t.text_faint).child(if model_source::get().use_mirror { "Se descarga de la réplica de tu organización." } else { "¿Tu red no deja descargar de Hugging Face?" }))
                    .child(self.import_control(&t, cx))
                    .child(Button::new("ms-more", "Usar una réplica…").sm().ghost().icon(IconName::ChevronDown).on_click(cx.listener(|this, _, _, cx| {
                        this.expanded = true;
                        cx.notify();
                    }))),
            );
            if let Some(b) = self.import_below(&t, cx) {
                col = col.child(b);
            }
            return col.into_any_element();
        }
        let mut g = self.mirror_rows(&t, SettingsGroup::new(), cx);
        let mut import = SettingsRow::new("Importar desde un fichero")
            .description("Si ya tienes el fichero oficial de un modelo (un .gguf de Quill, un .bin de Whisper o los de separar hablantes, tal cual se descargan), Folio lo reconoce, comprueba su huella SHA-256 y lo copia a su carpeta. No necesita conexión y el fichero original no se toca.")
            .control(self.import_control(&t, cx));
        if let Some(b) = self.import_below(&t, cx) {
            import = import.below(b);
        }
        g = g.row(import);
        let section = SettingsSection::new("Origen de los modelos").child(g);
        if self.compact {
            return fade_in(div().w_full().child(section), replay_id("ms-expand", 1), &t).into_any_element();
        }
        section.into_any_element()
    }
}
