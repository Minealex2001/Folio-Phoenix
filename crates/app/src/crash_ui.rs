//! What crash reports show: the dialog offered on the start after a crash, and the «Registro e informes
//! de fallo» section of Ajustes › General. The logic is in `crash.rs` and `diag.rs`.
//!
//! The dialog shows the report exactly as it is stored (that same text is what «Copiar» copies and
//! «Guardar como…» writes). «Abrir un aviso en GitHub» only opens the browser on a new issue of the public
//! repository with the version and the system filled in: the user pastes the report there if they want to.

use std::path::PathBuf;
use web_time::Duration;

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
        self.say(folio_i18n::tr!("data-crash-copied"), false, cx);
    }

    fn save_as(&mut self, cx: &mut Context<Self>) {
        let text = self.report.text.clone();
        let name = format!("{}.txt", self.report.id);
        save_report(cx, text, name, |this: &mut Self, r, cx| match r {
            Ok(Some(p)) => this.say(folio_i18n::tr!("data-crash-saved", path = crate::diag::scrub(&p.to_string_lossy()).as_str()), false, cx),
            Ok(None) => {}
            Err(e) => this.say(folio_i18n::tr!("data-crash-save-failed", error = e.as_str()), true, cx),
        });
    }

    fn open_issue(&mut self, cx: &mut Context<Self>) {
        crate::kinds::open_url(cx, &crash::issue_url(&crash::facts()));
        self.say(folio_i18n::tr!("data-crash-issue-opened"), false, cx);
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
            (crash::Kind::Panic, false) => folio_i18n::tr_static!("data-crash-title-closed"),
            (crash::Kind::Panic, true) => folio_i18n::tr_static!("data-crash-title-open"),
            (k, _) => k.label(),
        };
        let dlg = Dialog::new(title)
            .subtitle(folio_i18n::tr!("data-crash-subtitle"))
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
            .action(Button::new("crash-close", folio_i18n::tr!("common-close")).on_click(cx.listener(|this, _, _, cx| this.close(cx))))
            .action(Button::new("crash-save", folio_i18n::tr!("data-crash-save-as")).icon(IconName::Download).on_click(cx.listener(|this, _, _, cx| this.save_as(cx))))
            .action(Button::new("crash-copy", folio_i18n::tr!("common-copy")).icon(IconName::Copy).on_click(cx.listener(|this, _, _, cx| this.copy(cx))))
            .action(
                Button::new("crash-issue", folio_i18n::tr!("data-crash-open-issue"))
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
        crate::diag::debug("crash: report copied (test, clipboard untouched)", &[("bytes", text.len().into())]);
        return;
    }
    cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
}

/// «Guardar como…»: the native save dialog, then the text. Debug builds write to `FOLIO_TEST_SAVE_REPORT`
/// instead of asking (automated runs).
fn save_report<V: 'static>(cx: &mut Context<V>, text: String, name: String, done: impl FnOnce(&mut V, Result<Option<PathBuf>, String>, &mut Context<V>) + 'static) {
    let forced = if cfg!(debug_assertions) { std::env::var_os("FOLIO_TEST_SAVE_REPORT").map(PathBuf::from) } else { None };
    let dir = dirs::document_dir().or_else(dirs::home_dir).unwrap_or_else(|| PathBuf::from("."));
    let ask = forced.is_none().then(|| crate::picker::new_path(cx, &dir, Some(&name)));
    cx.spawn(async move |this, cx| {
        let path = match (forced, ask) {
            (Some(p), _) => Some(p),
            (None, Some(rx)) => match rx.await {
                Ok(Ok(p)) => p,
                Ok(Err(e)) => {
                    this.update(cx, |v, cx| done(v, Err(folio_i18n::tr!("data-crash-dialog-failed", error = e.to_string().as_str())), cx)).ok();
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
            crate::diag::info("crash: reports setting changed", &[("enabled", v.into())]);
        }));
        let Some(data) = crash::data_dir() else {
            return SettingsSection::new(folio_i18n::tr!("data-crash-section"))
                .child(SettingsGroup::new().row(SettingsRow::new(folio_i18n::tr!("data-crash-reports")).description(folio_i18n::tr!("data-crash-no-data-dir")).control(switch)))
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
                    this.crash_note(folio_i18n::tr!("data-crash-latest-copied"), false, cx);
                }
                None => this.crash_note(folio_i18n::tr!("data-crash-no-report"), true, cx),
            });
            Button::new("set-crash-copy", folio_i18n::tr!("common-copy")).outline().sm().icon(IconName::Copy).disabled(latest.is_none()).on_click(move |_, w, cx| f((), w, cx))
        };
        let save = {
            let me = cx.entity();
            Button::new("set-crash-save", folio_i18n::tr!("data-crash-save-as")).outline().sm().disabled(latest.is_none()).on_click(move |_, _, cx| {
                me.update(cx, |_, cx| {
                    let Some(r) = crash::latest(&crash::data_dir().unwrap_or_default()) else { return };
                    save_report(cx, r.text, format!("{}.txt", r.id), |this: &mut Self, res, cx| match res {
                        Ok(Some(p)) => this.crash_note(folio_i18n::tr!("data-crash-saved", path = crate::diag::scrub(&p.to_string_lossy()).as_str()), false, cx),
                        Ok(None) => {}
                        Err(e) => this.crash_note(folio_i18n::tr!("data-crash-save-failed", error = e.as_str()), true, cx),
                    });
                })
            })
        };
        let clear = {
            let f = Self::bind(cx, move |this: &mut Self, _: (), cx| match crash::clear_all(&crash::data_dir().unwrap_or_default()) {
                Ok(()) => this.crash_note(folio_i18n::tr!("data-crash-cleared"), false, cx),
                Err(e) => this.crash_note(folio_i18n::tr!("data-crash-clear-failed", error = e.to_string().as_str()), true, cx),
            });
            Button::new("set-log-clear", folio_i18n::tr!("data-crash-clear")).outline().sm().icon(IconName::Trash2).on_click(move |_, w, cx| f((), w, cx))
        };
        let latest_desc = match &latest {
            Some(r) => folio_i18n::tr!("data-crash-latest-desc", kind = r.kind.label(), date = report_date(&r.id).as_str(), count = reports.len()),
            None => folio_i18n::tr!("data-crash-none-saved"),
        };
        let note = self.crash_note.text.clone().map(|(text, error)| {
            fade_in(div().pt(t.space_2).text_size(t.text_sm).text_color(if error { t.danger_text } else { t.text_muted }).child(text), replay_id("set-crash-note", self.crash_note.epoch), t)
        });
        SettingsSection::new(folio_i18n::tr!("data-crash-section"))
            .child(div().text_size(t.text_sm).text_color(t.text_muted).pb(t.space_2).child(
                folio_i18n::tr!("data-crash-intro"),
            ))
            .child(
                SettingsGroup::new()
                    .row(
                        SettingsRow::new(folio_i18n::tr!("data-crash-reports"))
                            .description(if on { folio_i18n::tr!("data-crash-reports-on") } else { folio_i18n::tr!("data-crash-reports-off") })
                            .control(switch),
                    )
                    .row(
                        SettingsRow::new(folio_i18n::tr!("data-crash-log"))
                            .description(format!("{shown} · {}", human_size(size)))
                            .control(open_dir),
                    )
                    .row(
                        SettingsRow::new(folio_i18n::tr!("data-crash-latest"))
                            .description(latest_desc)
                            .control(div().flex().gap(t.space_2).child(save).child(copy)),
                    )
                    .row(SettingsRow::new(folio_i18n::tr!("data-crash-mine")).control(
                        Button::new("set-crash-mine", folio_i18n::tr!("data-crash-mine-see")).outline().sm().icon(IconName::ExternalLink).on_click(|_, _, cx| crate::kinds::open_url(cx, crash::MINE_URL)),
                    ))
                    .row(SettingsRow::new(folio_i18n::tr!("data-crash-clear")).description(folio_i18n::tr!("data-crash-clear-detail")).control(clear)),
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
