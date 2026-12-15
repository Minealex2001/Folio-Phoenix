//! What crash reports show: the dialog offered on the start after a crash, and the «Registro e informes
//! de fallo» section of Ajustes › General. The logic is in `crash.rs` and `diag.rs`.
//!
//! The dialog shows the report exactly as it is stored (that same text is what «Copiar» copies and
//! «Guardar como…» writes). «Abrir un aviso en GitHub» only opens the browser on a new issue of the public
//! repository with the version and the system filled in: the user pastes the report there if they want to.

use std::path::PathBuf;
use std::time::Duration;

use folio_ui::forms::{SettingsGroup, SettingsRow, SettingsSection};
use folio_ui::motion::{Edge, Presence, fade_in, replay_id, slide_in};
use folio_ui::overlays::Dialog;
use folio_ui::prelude::*;
use folio_ui::primitives::{Button, Switch};
use folio_ui::{Tokens, tokens};
use gpui::prelude::*;
use gpui::{AnyElement, App, ClipboardItem, Context, EventEmitter, FocusHandle, Render, SharedString, Task, Window, div, px};

use crate::crash::{self, Report};
use crate::settings_view::SettingsView;

pub enum CrashEvent {
    /// The dialog is gone (after its leave animation).
    Closed,
}

/// The dialog «Folio se cerró por un error interno».
pub struct CrashDialog {
    report: Report,
    /// Folio is still running (an error it survived), not the start after a crash.
    live: bool,
    presence: Presence,
    focus: FocusHandle,
    focused: bool,
    /// A short line after an action («Copiado», «Guardado en …») and a counter that replays its entrance.
    note: Option<(SharedString, bool)>,
    note_epoch: usize,
    task: Option<Task<()>>,
}

impl EventEmitter<CrashEvent> for CrashDialog {}

impl CrashDialog {
    pub fn new(report: Report, live: bool, cx: &mut Context<Self>) -> Self {
        let mut me = Self { report, live, presence: Presence::new(false), focus: cx.focus_handle(), focused: false, note: None, note_epoch: 0, task: None };
        let hold = tokens(cx).motion_base;
        me.presence.set(true, hold, cx);
        me
    }

    fn say(&mut self, text: impl Into<SharedString>, error: bool, cx: &mut Context<Self>) {
        self.note = Some((text.into(), error));
        self.note_epoch += 1;
        cx.notify();
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        copy_text(&self.report.text, cx);
        self.say("Copiado. Pégalo donde quieras: Folio no lo envía a ningún sitio.", false, cx);
    }

    fn save_as(&mut self, cx: &mut Context<Self>) {
        let text = self.report.text.clone();
        let name = format!("{}.txt", self.report.id);
        save_report(cx, text, name, |this: &mut Self, r, cx| match r {
            Ok(Some(p)) => this.say(format!("Guardado en {}", crate::diag::scrub(&p.to_string_lossy())), false, cx),
            Ok(None) => {}
            Err(e) => this.say(format!("No se pudo guardar: {e}"), true, cx),
        });
    }

    fn open_issue(&mut self, cx: &mut Context<Self>) {
        crate::kinds::open_url(cx, &crash::issue_url(&crash::facts()));
        self.say("Se ha abierto GitHub en el navegador. Copia el informe y pégalo en el aviso si quieres incluirlo.", false, cx);
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        if !self.presence.is_open() {
            return;
        }
        let hold = tokens(cx).motion_base;
        self.presence.set(false, hold, cx);
        self.task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(hold + Duration::from_millis(40)).await;
            this.update(cx, |_, cx| cx.emit(CrashEvent::Closed)).ok();
        }));
    }
}

impl Render for CrashDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        if !self.presence.mounted() {
            return div().into_any_element();
        }
        if !self.focused {
            self.focused = true;
            window.focus(&self.focus, cx);
        }
        let body = div()
            .id("crash-report-text")
            .max_h(px(300.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .p(t.space_3)
            .rounded(t.radius_md)
            .border_1()
            .border_color(t.border_subtle)
            .bg(t.bg_chrome)
            .font_family(t.mono.clone())
            .text_size(t.text_xs)
            .text_color(t.text)
            .children(self.report.text.lines().map(|l| div().flex_none().child(SharedString::from(if l.is_empty() { " ".to_string() } else { l.to_string() }))));
        let note = self.note.clone().map(|(text, error)| {
            slide_in(
                div().text_size(t.text_sm).text_color(if error { t.danger_text } else { t.text_muted }).child(text),
                replay_id("crash-note", self.note_epoch),
                &t,
                Edge::Top,
                px(4.),
                t.motion_base,
            )
        });
        let title = match (self.report.kind, self.live) {
            (crash::Kind::Panic, false) => "Folio se cerró por un error interno",
            (crash::Kind::Panic, true) => "Folio ha tenido un error, pero sigue abierto",
            (k, _) => k.label(),
        };
        let dlg = Dialog::new(title)
            .subtitle("Este es el informe tal como está guardado en tu equipo. Folio no lo envía: puedes copiarlo, guardarlo o abrir un aviso en GitHub y pegarlo allí.")
            .icon(IconName::TriangleAlert, true)
            .width(px(680.))
            .layer(true)
            .leaving(!self.presence.is_open())
            .epoch(self.presence.epoch())
            .on_backdrop_click(cx.listener(|this, _, _, cx| this.close(cx)))
            .child(
                div()
                    .track_focus(&self.focus)
                    .on_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, _, cx| {
                        if ev.keystroke.key == "escape" {
                            this.close(cx);
                        }
                    }))
                    .flex()
                    .flex_col()
                    .gap(t.space_2)
                    .child(body)
                    .children(note),
            )
            .action(Button::new("crash-close", "Cerrar").on_click(cx.listener(|this, _, _, cx| this.close(cx))))
            .action(Button::new("crash-save", "Guardar como…").icon(IconName::Download).on_click(cx.listener(|this, _, _, cx| this.save_as(cx))))
            .action(Button::new("crash-copy", "Copiar").icon(IconName::Copy).on_click(cx.listener(|this, _, _, cx| this.copy(cx))))
            .action(
                Button::new("crash-issue", "Abrir un aviso en GitHub")
                    .icon(IconName::ExternalLink)
                    .primary()
                    .on_click(cx.listener(|this, _, _, cx| this.open_issue(cx))),
            );
        dlg.into_any_element()
    }
}

/// Put a report on the clipboard (debug builds skip it with `FOLIO_TEST_NO_CLIPBOARD`, as the rest of Folio).
fn copy_text(text: &str, cx: &mut App) {
    if cfg!(debug_assertions) && std::env::var_os("FOLIO_TEST_NO_CLIPBOARD").is_some() {
        crate::diag::debug("sistema: informe copiado (prueba, sin tocar el portapapeles)", &[("bytes", text.len().into())]);
        return;
    }
    cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
}

/// «Guardar como…»: the native save dialog, then the text. Debug builds write to `FOLIO_TEST_SAVE_REPORT`
/// instead of asking (automated runs).
fn save_report<V: 'static>(cx: &mut Context<V>, text: String, name: String, done: impl FnOnce(&mut V, Result<Option<PathBuf>, String>, &mut Context<V>) + 'static) {
    let forced = if cfg!(debug_assertions) { std::env::var_os("FOLIO_TEST_SAVE_REPORT").map(PathBuf::from) } else { None };
    let dir = dirs::document_dir().or_else(dirs::home_dir).unwrap_or_else(|| PathBuf::from("."));
    let ask = forced.is_none().then(|| cx.prompt_for_new_path(&dir, Some(&name)));
    cx.spawn(async move |this, cx| {
        let path = match (forced, ask) {
            (Some(p), _) => Some(p),
            (None, Some(rx)) => match rx.await {
                Ok(Ok(p)) => p,
                Ok(Err(e)) => {
                    this.update(cx, |v, cx| done(v, Err(format!("el cuadro de guardado no se abrió ({e})")), cx)).ok();
                    return;
                }
                Err(_) => None,
            },
            (None, None) => None,
        };
        let res = match path {
            None => Ok(None),
            Some(p) => {
                let target = p.clone();
                cx.background_spawn(async move { std::fs::write(&target, text) }).await.map(|_| Some(p)).map_err(|e| e.to_string())
            }
        };
        this.update(cx, |v, cx| done(v, res, cx)).ok();
    })
    .detach();
}

// ------------------------------------------------------------------------- Ajustes › General

/// What the section says after an action.
#[derive(Clone, Default)]
pub struct CrashPaneNote {
    pub text: Option<(SharedString, bool)>,
    pub epoch: usize,
}

impl SettingsView {
    fn crash_note(&mut self, text: impl Into<SharedString>, error: bool, cx: &mut Context<Self>) {
        self.crash_note.text = Some((text.into(), error));
        self.crash_note.epoch += 1;
        cx.notify();
    }

    /// «Registro e informes de fallo».
    pub(crate) fn crash_section(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let on = self.settings.crash_reports;
        let switch = Switch::new("set-crash-reports", on).on_change(Self::bind(cx, |this: &mut Self, v: bool, cx| {
            this.change(|s| s.crash_reports = v, cx);
            crate::diag::info("informes de fallo", &[("activados", v.into())]);
        }));
        let Some(data) = crash::data_dir() else {
            return SettingsSection::new("Registro e informes de fallo")
                .child(SettingsGroup::new().row(SettingsRow::new("Informes de fallo").description("Esta ejecución no tiene carpeta de datos, así que no lleva registro.").control(switch)))
                .into_any_element();
        };
        let logs = crash::logs_dir(&data);
        let shown = crate::diag::scrub(&logs.to_string_lossy());
        let size = crate::diag::size_of(&logs);
        let reports = crash::list(&data);
        let latest = reports.last().cloned();

        let open_dir = {
            let logs = logs.clone();
            Button::new("set-log-open", crate::wording::open_in_file_manager()).outline().sm().icon(IconName::FolderOpen).on_click(move |_, _, cx| {
                let _ = std::fs::create_dir_all(&logs);
                crate::kinds::open_path(cx, &logs);
            })
        };
        let copy = {
            let f = Self::bind(cx, move |this: &mut Self, _: (), cx| match crash::latest(&crash::data_dir().unwrap_or_default()) {
                Some(r) => {
                    copy_text(&r.text, cx);
                    this.crash_note("Último informe copiado.", false, cx);
                }
                None => this.crash_note("No hay ningún informe.", true, cx),
            });
            Button::new("set-crash-copy", "Copiar").outline().sm().icon(IconName::Copy).disabled(latest.is_none()).on_click(move |_, w, cx| f((), w, cx))
        };
        let save = {
            let me = cx.entity();
            Button::new("set-crash-save", "Guardar como…").outline().sm().disabled(latest.is_none()).on_click(move |_, _, cx| {
                me.update(cx, |_, cx| {
                    let Some(r) = crash::latest(&crash::data_dir().unwrap_or_default()) else { return };
                    save_report(cx, r.text, format!("{}.txt", r.id), |this: &mut Self, res, cx| match res {
                        Ok(Some(p)) => this.crash_note(format!("Guardado en {}", crate::diag::scrub(&p.to_string_lossy())), false, cx),
                        Ok(None) => {}
                        Err(e) => this.crash_note(format!("No se pudo guardar: {e}"), true, cx),
                    });
                })
            })
        };
        let clear = {
            let f = Self::bind(cx, move |this: &mut Self, _: (), cx| match crash::clear_all(&crash::data_dir().unwrap_or_default()) {
                Ok(()) => this.crash_note("Registro e informes borrados.", false, cx),
                Err(e) => this.crash_note(format!("No se pudieron borrar: {e}"), true, cx),
            });
            Button::new("set-log-clear", "Borrar registros").outline().sm().icon(IconName::Trash2).on_click(move |_, w, cx| f((), w, cx))
        };
        let latest_desc = match &latest {
            Some(r) => format!("{} · {}. Hay {} en total; se guardan los 20 últimos.", r.kind.label(), report_date(&r.id), reports.len()),
            None => "No hay ningún informe guardado.".to_string(),
        };
        let note = self.crash_note.text.clone().map(|(text, error)| {
            fade_in(div().pt(t.space_2).text_size(t.text_sm).text_color(if error { t.danger_text } else { t.text_muted }).child(text), replay_id("set-crash-note", self.crash_note.epoch), t)
        });
        SettingsSection::new("Registro e informes de fallo")
            .child(div().text_size(t.text_sm).text_color(t.text_muted).pb(t.space_2).child(
                "Folio guarda en tu equipo un registro de lo que hace, sin el texto de tus notas, sus títulos, los nombres de las libretas, contraseñas, claves ni audio. No envía nada: no hay estadísticas de uso.",
            ))
            .child(
                SettingsGroup::new()
                    .row(
                        SettingsRow::new("Informes de fallo")
                            .description(if on {
                                "Si Folio tiene un error te enseña el informe, al momento o al volver a abrirlo si se cerró, para que decidas si lo compartes."
                            } else {
                                "Apagado: los informes se guardan igual en tu equipo, pero Folio no te los ofrece."
                            })
                            .control(switch),
                    )
                    .row(
                        SettingsRow::new("Registro")
                            .description(format!("{shown} · {}", human_size(size)))
                            .control(open_dir),
                    )
                    .row(
                        SettingsRow::new("Último informe")
                            .description(latest_desc)
                            .control(div().flex().gap(t.space_2).child(save).child(copy)),
                    )
                    .row(
                        SettingsRow::new("Registro detallado")
                            .description("Guarda también los pasos intermedios de cada tarea. Úsalo para encontrar un fallo; ocupa más.")
                            .control(Switch::new("set-log-verbose", self.settings.verbose_log).on_change(Self::bind(cx, |this: &mut Self, v: bool, cx| {
                                this.change(|s| s.verbose_log = v, cx);
                                crate::diag::set_verbose(v);
                                crate::diag::info("registro detallado", &[("activado", v.into())]);
                            }))),
                    )
                    .row(SettingsRow::new("Borrar registros").description("Vacía el registro y borra todos los informes guardados.").control(clear)),
            )
            .when_some(note, |s, n| s.child(n))
            .into_any_element()
    }
}

/// «2026-12-11 10:04 UTC» from a report id (`fallo-2026-12-11T10-04-05-123Z`).
fn report_date(id: &str) -> String {
    let s = id.split_once('-').map(|x| x.1).unwrap_or(id);
    match s.split_once('T') {
        Some((d, time)) => {
            let mut p = time.split('-');
            format!("{d} {}:{} UTC", p.next().unwrap_or("00"), p.next().unwrap_or("00"))
        }
        None => s.to_string(),
    }
}

fn human_size(b: u64) -> String {
    if b < 1024 {
        format!("{b} B")
    } else if b < 1024 * 1024 {
        format!("{} KB", b.div_ceil(1024))
    } else {
        format!("{:.1} MB", b as f64 / (1024. * 1024.))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_and_sizes_read_well() {
        assert_eq!(report_date("fallo-2026-12-11T10-04-05-123Z"), "2026-12-11 10:04 UTC");
        assert_eq!(human_size(0), "0 B");
        assert_eq!(human_size(2048), "2 KB");
        assert_eq!(human_size(3 * 1024 * 1024 / 2), "1.5 MB");
    }
}
