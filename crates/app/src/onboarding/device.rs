//! «En tu equipo»: copies, the lock of an encrypted notebook, and how Folio behaves in the system.

use folio_ui::Tokens;
use folio_ui::forms::Slider;
use folio_ui::motion::slide_in;
use gpui::PathPromptOptions;

use super::*;
use crate::backups::{self, MAX_KEEP};
use crate::first_run::test_pick;
use crate::quick_unlock::{self, Availability};
use crate::sec_dialogs::{DialogEvent, DialogKind};
use crate::wording;

const EVERY: [(u32, &str); 3] = [(360, "Cada 6 h"), (1440, "Cada día"), (10_080, "Cada semana")];
/// The end of the lock slider: never by itself.
const NEVER: u32 = 61;

fn copies_label(n: u32) -> SharedString {
    if n == 1 { "1 copia".into() } else { format!("{n} copias").into() }
}

fn minutes_label(n: u32) -> SharedString {
    match n {
        NEVER.. => "Nunca".into(),
        1 => "1 minuto".into(),
        _ => format!("{n} minutos").into(),
    }
}

impl Onboarding {
    pub(super) fn device_body(&mut self, tab: usize, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        match self.device_pane(tab) {
            DevicePane::Copies => self.copies_pane(t, cx),
            DevicePane::Lock => self.lock_pane(t, cx),
            DevicePane::System => self.system_pane(t, cx),
        }
    }

    fn change_copies(&mut self, f: impl FnOnce(&mut BackupPrefs), cx: &mut Context<Self>) {
        if let Some(b) = self.bk.as_mut() {
            f(b);
            self.write_backup_prefs(cx);
        }
        cx.notify();
    }

    fn copies_pane(&mut self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let Some(bk) = self.bk.clone() else { return div().into_any_element() };
        let what = if self.encrypted { "De toda la libreta, con su cifrado." } else { "De toda la libreta, también sin cifrar." };
        let on = parts::switch_row(t, "onb-bk-on", "Copias automáticas", what, bk.enabled, parts::select(cx, |this, v, cx| {
            this.change_copies(|b| b.enabled = v, cx);
            this.say(lines::switch("copies", v), Some(if v { Gesture::Happy } else { Gesture::Oops }), cx);
        }));
        let mut col = div().flex().flex_col().gap(t.space_3).child(on);
        if !bk.enabled {
            return col.into_any_element();
        }
        let mut every: Vec<(u32, String)> = EVERY.iter().map(|(m, l)| (*m, l.to_string())).collect();
        if !every.iter().any(|(m, _)| *m == bk.every_minutes) {
            // What was chosen in Ajustes.
            let l = backups::every_label(bk.every_minutes);
            every.insert(0, (bk.every_minutes, l.replacen('c', "C", 1)));
        }
        let every = every.into_iter().map(|(m, label)| {
            parts::Choice::new(t, label)
                .selected(m == bk.every_minutes)
                .on_click(
                    SharedString::from(format!("onb-every-{m}")),
                    cx.listener(move |this, _, _, cx| {
                        this.change_copies(|b| b.every_minutes = m, cx);
                        this.say(lines::copies_every(m), None, cx);
                    }),
                )
                .into_any_element()
        });
        let keep = Slider::new("onb-keep", 1, MAX_KEEP, bk.keep).value_label(copies_label).on_change(parts::select(cx, |this, n, cx| this.change_copies(|b| b.keep = n, cx)));
        let folder = match (&bk.folder, std::env::var_os("FOLIO_BACKUP_DIR").is_some()) {
            (None, false) => "Documentos › Folio › Copias de seguridad".to_string(),
            _ => bk.folder_in_use().map(|p| p.display().to_string()).unwrap_or_else(|| "Sin carpeta Documentos: elige una".into()),
        };
        let rest = div()
            .flex()
            .flex_col()
            .gap(t.space_3)
            .child(parts::field(t, "Cada cuánto", parts::chips(t, every)))
            .child(parts::field_value(t, "Se guardan las últimas", copies_label(bk.keep), keep))
            .child(parts::path_row(t, "onb-bk-folder", IconName::FolderOpen, folder, "Cambiar…", cx.listener(|this, _, _, cx| this.pick_backup_folder(cx))))
            .child(parts::tip(t, IconName::Info, "En otro disco, o en una carpeta sincronizada, te protege también si este disco se estropea."));
        col = col.child(slide_in(rest, "onb-bk-rest", t, Edge::Top, px(8.), Duration::from_millis(200)));
        col.into_any_element()
    }

    fn pick_backup_folder(&mut self, cx: &mut Context<Self>) {
        let forced = test_pick("FOLIO_TEST_PICK_FOLDER");
        let ask = forced.is_none().then(|| cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some("Usar esta carpeta".into()) }));
        self.task = Some(cx.spawn(async move |this, cx| {
            let picked = match (forced, ask) {
                (Some(p), _) => Some(p),
                (None, Some(rx)) => rx.await.ok().and_then(|r| r.ok()).flatten().and_then(|v| v.into_iter().next()),
                _ => None,
            };
            let Some(dir) = picked else { return };
            this.update(cx, |this, cx| {
                this.change_copies(|b| b.folder = Some(dir), cx);
                this.say("Apuntado: las guardo ahí.", None, cx);
            })
            .ok();
        }));
    }

    // -- lock ----------------------------------------------------------------------------------------

    fn lock_pane(&mut self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let s = &self.settings;
        let after = Slider::new("onb-lock", 1, NEVER, s.auto_lock_minutes.unwrap_or(NEVER))
            .value_label(minutes_label)
            .on_change(parts::select(cx, |this, n: u32, cx| this.change(|s| s.auto_lock_minutes = (n < NEVER).then_some(n), cx)));
        let mut rows = vec![
            parts::switch_row(t, "onb-lockmin", "Bloquear al minimizar", "Pide la contraseña al volver a la ventana.", s.lock_on_minimize, parts::select(cx, |this, v, cx| {
                this.change(|s| s.lock_on_minimize = v, cx);
                this.say(lines::switch("lockmin", v), None, cx);
            }))
            .into_any_element(),
        ];
        // Only where this computer can, and with the notebook open (its key is what the system keeps wrapped).
        if let Some(q) = self.quick.clone().filter(|q| q.on || matches!(q.availability, Availability::Ready(_))) {
            let m = q.availability.method();
            rows.push(
                parts::switch_row(t, "onb-quick", wording::quick_title(m), format!("{} La contraseña sigue valiendo.", wording::quick_detail(m)), q.on && !self.quick_off, parts::select(cx, |this, v, cx| this.set_quick(v, cx)))
                    .into_any_element(),
            );
        }
        div().flex().flex_col().gap(t.space_3).child(parts::field_value(t, "Bloquear si no la uso en", minutes_label(s.auto_lock_minutes.unwrap_or(NEVER)), after)).child(parts::rows(t, rows)).into_any_element()
    }

    /// What this computer offers (asked off the UI thread). `first`: on entering the step, what «Dejar como
    /// está» goes back to.
    pub(super) fn ask_quick(&mut self, first: bool, cx: &mut Context<Self>) {
        let Some(db) = self.created.as_ref().filter(|_| self.encrypted).map(|i| i.db.clone()).filter(|db| keys::is_unlocked(db)) else { return };
        cx.spawn(async move |this, cx| {
            let st = cx.background_spawn(async move { quick_unlock::folder_id(&db).map(|id| quick_unlock::state(quick_unlock::system(), &db, &id)) }).await;
            this.update(cx, |this, cx| {
                if let (true, Some(s), Some(q)) = (first, this.snapshot.as_mut(), &st) {
                    s.quick = q.on;
                }
                this.quick = st;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// On: the dialog of Ajustes asks for the password (this flow wiped its own) and enables it. Off: when the
    /// step is left, so that changing one's mind does not ask for it again.
    fn set_quick(&mut self, on: bool, cx: &mut Context<Self>) {
        let already = self.quick.as_ref().is_some_and(|q| q.on);
        if already {
            self.quick_off = !on;
            self.say(lines::switch("quick", on), None, cx);
            cx.notify();
            return;
        }
        let (true, Some(info), Some(q)) = (on, self.created.clone(), self.quick.clone()) else { return };
        let method = q.availability.method();
        let dialog = cx.new(|cx| {
            let mut d = SecDialog::new(DialogKind::QuickUnlock, info.db, info.name, Some(info.dir), cx);
            d.set_quick_method(method);
            d
        });
        let sub = cx.subscribe(&dialog, |this, _, ev: &DialogEvent, cx| match ev {
            DialogEvent::Changed => {
                this.ask_quick(false, cx);
                this.say(lines::switch("quick", true), Some(Gesture::Happy), cx);
            }
            DialogEvent::Closed => {
                this.quick_dialog = None;
                this.focus_request = Some(9);
                cx.notify();
            }
            _ => {}
        });
        self.quick_dialog = Some((dialog, sub));
        cx.notify();
    }

    pub(super) fn turn_quick_off(&mut self, cx: &mut Context<Self>) {
        let Some(db) = self.created.as_ref().map(|i| i.db.clone()) else { return };
        cx.background_spawn(async move {
            let res = match quick_unlock::folder_id(&db) {
                Some(id) => quick_unlock::disable(quick_unlock::system(), &db, &id),
                None => Ok(()),
            };
            if let Err(e) = res {
                crate::diag::warn("unlock: could not disable quick unlock", &[("error", crate::diag::err(&e))]);
            }
        })
        .detach();
        if let Some(q) = self.quick.as_mut() {
            q.on = false;
        }
    }

    // -- system --------------------------------------------------------------------------------------

    fn system_pane(&mut self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let s = &self.settings;
        let rows = [
            parts::switch_row(t, "onb-autostart", wording::autostart_title(), wording::autostart_detail(), self.autostart, parts::select(cx, |this, v, cx| {
                this.autostart = v;
                cx.emit(OnboardingEvent::Autostart(v));
                this.say(lines::switch("autostart", v), None, cx);
                cx.notify();
            }))
            .into_any_element(),
            parts::switch_row(t, "onb-tray", wording::tray_close_title(), wording::tray_close_detail(), s.close_to_tray, parts::select(cx, |this, v, cx| {
                this.change(|s| s.close_to_tray = v, cx);
                this.say(lines::switch("tray", v), None, cx);
            }))
            .into_any_element(),
            parts::switch_row(t, "onb-crash", "Enseñar informes de fallo", "Si algo falla, ves el informe y decides si lo compartes.", s.crash_reports, parts::select(cx, |this, v, cx| {
                this.change(|s| s.crash_reports = v, cx);
                this.say(lines::switch("crash", v), None, cx);
            }))
            .into_any_element(),
        ];
        div().flex().flex_col().gap(t.space_3).child(parts::rows(t, rows)).child(parts::tip(t, IconName::ShieldCheck, "Sin cuenta y sin estadísticas de uso.")).into_any_element()
    }
}
