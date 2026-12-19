//! What «No perder datos» shows: the «Copias de seguridad» pane of Ajustes, the restore dialog, the
//! notebook trash, the delete confirmations, the status bar entries and the way out when a notebook
//! cannot be opened. The logic is in `backups.rs`.

use folio_ui::forms::{Segmented, SettingsGroup, SettingsRow, SettingsSection, Slider};
use folio_ui::motion::{fade_in, replay_id};
use folio_ui::prelude::*;
use folio_ui::primitives::{Button, ProgressBar, Switch};
use folio_ui::surfaces::{CalloutTone, EmptyState};
use folio_ui::{Tokens, tokens};
use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, SharedString, div, px};

use crate::app::FolioApp;
use crate::backups::{self, BackupAction, BackupPane, RestoreStep, UNITS};
use crate::settings_view::{SettingsEvent, SettingsView};

// ------------------------------------------------------------------ Ajustes › Copias de seguridad

impl SettingsView {
    /// The app's current backup state (also every 120 ms while a backup runs).
    pub fn set_backups(&mut self, pane: BackupPane, cx: &mut Context<Self>) {
        let every = pane.prefs.every_minutes;
        if every != self.bk_shown_every {
            // Changed elsewhere (or first time): show it as number + unit.
            let (n, u) = backups::split_every(every);
            self.bk_unit = u;
            self.bk_shown_every = every;
            self.bk_err = None;
            self.bk_every.update(cx, |f, cx| f.set_value(&n.to_string(), cx));
        }
        self.bk = Some(pane);
        cx.notify();
    }

    /// The interval number or unit changed: save it if valid, else say what is allowed.
    pub(crate) fn backup_interval_edited(&mut self, cx: &mut Context<Self>) {
        let text = self.bk_every.read(cx).value().to_string();
        match backups::parse_every(&text, self.bk_unit) {
            Ok(m) => {
                self.bk_err = None;
                if m != self.bk_shown_every {
                    self.bk_shown_every = m;
                    cx.emit(SettingsEvent::Backup(BackupAction::SetEvery(m)));
                }
            }
            Err(e) => self.bk_err = Some(e),
        }
        cx.notify();
    }

    fn emit_backup(cx: &Context<Self>, a: BackupAction) -> impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static {
        let f = Self::bind(cx, move |_: &mut Self, _: (), cx| cx.emit(SettingsEvent::Backup(a.clone())));
        move |_, w, cx| f((), w, cx)
    }

    pub(crate) fn backups_pane(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let Some(b) = self.bk.clone().filter(|b| b.has_notebook) else {
            return EmptyState::new(IconName::History, "No hay una libreta abierta")
                .description("Abre una libreta para ver y crear sus copias de seguridad.")
                .into_any_element();
        };
        let p = &b.prefs;
        let muted = |s: String| div().text_size(t.text_sm).text_color(t.text_muted).child(s);
        let mut col = div().flex().flex_col().gap(t.space_6);
        col = col.child(muted(format!(
            "Una copia es un solo archivo .foliobackup con toda «{}»: páginas, historial y adjuntos. Si la libreta está cifrada, la copia también lo está.",
            b.notebook_name
        )));

        // -- automatic --
        let enabled = Switch::new("set-bk-on", p.enabled)
            .on_change(Self::bind(cx, |_: &mut Self, v: bool, cx| cx.emit(SettingsEvent::Backup(BackupAction::SetEnabled(v)))));
        let units = Segmented::new("set-bk-unit", UNITS.iter().map(|(l, _)| (SharedString::from(*l), None)).collect(), self.bk_unit)
            .on_select(Self::bind(cx, |this: &mut Self, i: usize, cx| {
                this.bk_unit = i;
                this.backup_interval_edited(cx);
            }));
        // A row's description is plain text; problems go in red under it.
        let red = |s: String| div().pt(t.space_1).text_size(t.text_sm).text_color(t.danger).child(s);
        let mut every_row = SettingsRow::new("Frecuencia")
            .description(format!("Se hace una copia {} si hubo cambios, y también al cerrar o bloquear la libreta. Entre 5 minutos y 30 días.", backups::every_label(p.every_minutes)))
            .control(div().flex().items_center().gap(t.space_2).child(div().w(px(64.)).child(self.bk_every.clone())).child(units));
        if let Some(e) = self.bk_err {
            every_row = every_row.below(fade_in(red(e.to_string()), replay_id("set-bk-every-err", 0), t));
        }
        let keep = Slider::new("set-bk-keep", 1, backups::MAX_KEEP, p.keep)
            .scale([(1, "1"), (25, "25"), (50, "50"), (backups::MAX_KEEP, "99")])
            .on_change(Self::bind(cx, |_: &mut Self, v: u32, cx| cx.emit(SettingsEvent::Backup(BackupAction::SetKeep(v)))));
        let folder_text = match &b.folder {
            Some(f) => f.display().to_string(),
            None => "No se encuentra la carpeta Documentos de este equipo.".into(),
        };

        let folder_btns = div()
            .flex()
            .gap(t.space_2)
            .child(Button::new("set-bk-change", "Cambiar…").sm().on_click(Self::emit_backup(cx, BackupAction::ChangeFolder)))
            .child(Button::new("set-bk-open", "Abrir carpeta").sm().ghost().icon(IconName::FolderOpen).disabled(!b.folder_ok).on_click(Self::emit_backup(cx, BackupAction::OpenFolder)));
        let mut folder_row = SettingsRow::new("Carpeta").description(folder_text.clone()).control(folder_btns);
        if !b.folder_ok {
            folder_row = folder_row.below(red("Esta carpeta no está disponible ahora (¿un disco desconectado?). Las copias fallarán hasta que vuelva o elijas otra.".into()));
        }
        if b.custom_folder {
            folder_row = folder_row.below(
                div().pt(t.space_1).child(Button::new("set-bk-default", "Usar la carpeta predeterminada").sm().ghost().on_click(Self::emit_backup(cx, BackupAction::DefaultFolder))),
            );
        }
        col = col.child(
            SettingsSection::new("Copias automáticas").child(
                SettingsGroup::new()
                    .row(SettingsRow::new("Hacer copias automáticas").description("Nunca durante una reunión: se espera a que termine.").control(enabled))
                    .row(every_row)

                    .row(
                        SettingsRow::new("Copias que se guardan")
                            .description(format!("Se guardan las últimas {} de esta libreta; la más antigua se borra solo después de comprobar la nueva.", p.keep))
                            .control(div().w(px(220.)).child(keep)),
                    )
                    .row(folder_row),
            ),
        );
        // Honest about what a copy next to the notebook protects against.
        col = col.child(
            Callout::new().tone(CalloutTone::Warning).icon(IconName::TriangleAlert).child(
                "Una copia en el mismo disco que Folio no te protege si ese disco se estropea o se pierde el equipo. Elige una carpeta en otro disco o una carpeta sincronizada (OneDrive, Dropbox, iCloud…).",
            ),
        );

        // -- now --
        let last = match &p.last {
            Some(l) => format!("Última copia: {}, {}, en {}", backups::date_time_label(l.ms, b.offset_ms), backups::size_label(l.size), l.path.display()),
            None => "Todavía no hay ninguna copia de esta libreta.".into(),
        };
        let mut now_row = SettingsRow::new("Crear una copia ahora").description(last);
        if let (true, Some((ms, msg, _))) = (p.failed(), &p.last_error) {
            now_row = now_row.below(fade_in(red(format!("La última copia falló ({}): {msg}", backups::date_time_label(*ms, b.offset_ms))), replay_id("set-bk-failed", *ms as usize), t));
        }
        match &b.running {
            Some((label, frac)) => {
                now_row = now_row.control(Button::new("set-bk-cancel", "Cancelar").sm().on_click(Self::emit_backup(cx, BackupAction::Cancel))).below(fade_in(
                    div()
                        .w_full()
                        .pt(t.space_2)
                        .flex()
                        .flex_col()
                        .gap(t.space_1)
                        .child(ProgressBar::new(*frac).animated("set-bk-progress"))
                        .child(div().text_size(t.text_xs).text_color(t.text_muted).child(label.clone())),
                    replay_id("set-bk-run", 1),
                    t,
                ));
            }
            None => {
                let btn = Button::new("set-bk-now", "Crear copia ahora")
                    .primary()
                    .icon(IconName::Download)
                    .disabled(b.meeting_busy)
                    .tooltip(if b.meeting_busy { "Espera a que termine la reunión" } else { "Copia completa, comprobada al terminar" })
                    .on_click(Self::emit_backup(cx, BackupAction::CreateNow));
                now_row = now_row.control(btn);
            }
        }

        // -- list --
        let mut list = SettingsGroup::new();
        if b.list.is_empty() {
            list = list.row(SettingsRow::new("Sin copias").description("Todavía no hay copias de esta libreta en la carpeta elegida."));
        }
        for (i, e) in b.list.iter().enumerate() {
            let m = &e.manifest;
            let mut desc = format!("{} · {}", backups::size_label(e.size), e.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
            if m.encrypted {
                desc.push_str(" · cifrada");
            }
            list = list.row(
                SettingsRow::new(backups::date_time_label(m.created_ms, b.offset_ms))
                    .description(desc)
                    .control(Button::new(("set-bk-restore", i), "Restaurar…").sm().on_click(Self::emit_backup(cx, BackupAction::Restore(e.path.clone())))),
            );
        }
        list = list.row(
            SettingsRow::new("Restaurar desde un archivo")
                .description("Cualquier copia .foliobackup, de esta u otra libreta. Siempre se crea una libreta nueva; no se sobrescribe nada.")
                .control(Button::new("set-bk-file", "Restaurar desde un archivo…").sm().icon(IconName::Upload).on_click(Self::emit_backup(cx, BackupAction::RestoreFromFile))),
        );
        col = col
            .child(SettingsSection::new("Ahora").child(SettingsGroup::new().row(now_row)))
            .child(SettingsSection::new("Copias de esta libreta").child(fade_in(div().w_full().child(list), replay_id("set-bk-list", b.list.len()), t)));

        // -- delete --
        col = col.child(
            SettingsSection::new("Zona de peligro").child(
                SettingsGroup::new()
                    .danger(true)
                    .row(
                        SettingsRow::new("Papelera de libretas")
                            .description(format!("Las libretas eliminadas se guardan {} días y luego se borran solas.", crate::notebooks::TRASH_DAYS))
                            .control(Button::new("set-bk-trash", "Abrir papelera").sm().icon(IconName::Trash2).on_click(Self::emit_backup(cx, BackupAction::OpenTrash))),
                    )
                    .row(
                        SettingsRow::new("Eliminar esta libreta")
                            .danger(true)
                            .description("Va a la papelera de libretas; puedes restaurarla durante 30 días.")
                            .control(Button::new("set-bk-delete", "Eliminar libreta…").sm().danger().disabled(b.meeting_busy).on_click(Self::emit_backup(cx, BackupAction::DeleteNotebook))),
                    ),
            ),
        );
        SettingsSection::new("Copias de seguridad").child(col).into_any_element()
    }
}

// ------------------------------------------------------------------ the app's overlays

/// Fill the window with a dialog (its backdrop is sized to its parent).
fn full(el: impl IntoElement) -> AnyElement {
    div().absolute().top_0().left_0().size_full().child(el).into_any_element()
}

impl FolioApp {
    /// Open Ajustes on «Copias de seguridad» (the status bar entries).
    pub(crate) fn open_backup_settings(&mut self, cx: &mut Context<Self>) {
        self.open_settings(cx);
        if let Some(v) = self.sec.settings.clone() {
            v.update(cx, |v, cx| v.open_backups(cx));
        }
    }

    /// Quiet while a backup runs; visible when the last automatic one failed or the folder is gone.
    pub(crate) fn backup_status_items(&self, t: &Tokens, cx: &Context<Self>) -> Vec<AnyElement> {
        let mut out = Vec::new();
        fn open(cx: &Context<FolioApp>) -> impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static {
            cx.listener(|this, _, _, cx| this.open_backup_settings(cx))
        }
        if let Some(j) = &self.bk.job {
            let pct = (j.prog.fraction() * 100.).round() as u32;
            let item = StatusItem::new(format!("Copia de seguridad {pct} %")).icon(IconName::LoaderCircle).spin(true).on_click(open(cx));
            out.push(fade_in(div().child(item), replay_id("bk-status-run", 0), t).into_any_element());
        } else if let Some((_, p)) = &self.bk.prefs {
            if p.failed() && p.last_error.as_ref().is_some_and(|e| e.2) {
                let item = StatusItem::new("La última copia falló").icon(IconName::CircleAlert).color(t.danger).on_click(open(cx));
                out.push(fade_in(div().child(item), replay_id("bk-status-fail", 0), t).into_any_element());
            } else if p.enabled && !self.bk.folder_ok {
                let item = StatusItem::new("Carpeta de copias no disponible").icon(IconName::TriangleAlert).color(t.warning).on_click(open(cx));
                out.push(fade_in(div().child(item), replay_id("bk-status-folder", 0), t).into_any_element());
            }
        }
        out
    }

    /// The notebook could not be opened: why, and what can be done.
    pub(crate) fn render_open_error(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let err = self.bk.open_error.clone().filter(|_| self.notebook_id.is_none() && !self.is_locked())?;
        let t = tokens(cx).clone();
        let body = div()
            .flex()
            .flex_col()
            .items_center()
            .gap(t.space_3)
            .max_w(px(520.))
            .child(Icon::new(IconName::TriangleAlert).size(t.icon_xl).color(t.danger))
            .child(div().font_family(t.title_family()).text_size(t.text_xl).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child("No se pudo abrir la libreta"))
            .child(div().text_size(t.text_sm).text_color(t.text_muted).text_center().child(err))
            .child(
                div()
                    .flex()
                    .gap(t.space_2)
                    .pt(t.space_2)
                    .child(Button::new("err-restore", "Restaurar desde una copia…").primary().icon(IconName::Upload).on_click(cx.listener(|this, _, _, cx| this.pick_backup_file(cx))))
                    .child(Button::new("err-trash", "Papelera de libretas").icon(IconName::Trash2).on_click(cx.listener(|this, _, _, cx| this.open_notebook_trash(cx))))
                    .child(Button::new("err-new", "Nueva libreta").ghost().icon(IconName::Plus).on_click(cx.listener(|this, _, _, cx| this.show_onboarding(false, cx)))),
            );
        Some(fade_in(div().flex_1().min_h_0().flex().items_center().justify_center().p(t.space_6).child(body), replay_id("open-error", 0), &t).into_any_element())
    }

    pub(crate) fn backup_overlays(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = Vec::new();
        if !self.bk.restore_presence.mounted() {
            self.bk.restore = None;
        }
        if let Some(el) = self.render_restore(cx) {
            out.push(el);
        }
        if self.bk.trash_presence.mounted() {
            out.push(self.render_notebook_trash(cx));
        }
        if self.bk.purge_presence.mounted() {
            let name = self.bk.purge_target.as_ref().map(|t| t.name.clone()).unwrap_or_default();
            let d = ConfirmDialog::new(
                format!("¿Eliminar «{name}» definitivamente?"),
                "Se borrarán de este equipo la libreta, sus páginas y sus adjuntos. No se puede deshacer.",
            )
            .confirm_label("Eliminar definitivamente")
            .cancel_label("Cancelar")
            .danger(true)
            .leaving(!self.bk.purge_presence.is_open())
            .epoch(self.bk.purge_presence.epoch())
            .on_confirm(cx.listener(|this, _, _, cx| this.do_purge(cx)))
            .on_cancel(cx.listener(|this, _, _, cx| this.cancel_purge(cx)));
            out.push(full(d));
        }
        if self.bk.delete_presence.mounted() {
            let name = self.bk.delete_target.as_ref().map(|t| t.1.clone()).unwrap_or_default();
            let d = ConfirmDialog::new(
                format!("¿Eliminar «{name}»?"),
                format!("Se moverá a la papelera de libretas. Podrás restaurarla durante {} días; después se borrará sola.", crate::notebooks::TRASH_DAYS),
            )
            .confirm_label("Mover a la papelera")
            .cancel_label("Cancelar")
            .danger(true)
            .leaving(!self.bk.delete_presence.is_open())
            .epoch(self.bk.delete_presence.epoch())
            .on_confirm(cx.listener(|this, _, _, cx| this.do_delete_notebook(cx)))
            .on_cancel(cx.listener(|this, _, _, cx| this.cancel_delete_notebook(cx)));
            out.push(full(d));
        }
        out
    }

    fn render_restore(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let flow = self.bk.restore.as_ref()?;
        let t = tokens(cx).clone();
        let file = flow.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let fact = |k: &str, v: String| {
            div()
                .flex()
                .gap(t.space_3)
                .child(div().w(px(130.)).flex_none().text_color(t.text_muted).child(k.to_string()))
                .child(div().flex_1().min_w_0().text_color(t.text_strong).child(v))
        };
        let progress = |frac: f32, label: String| {
            div()
                .flex()
                .flex_col()
                .gap(t.space_1)
                .child(ProgressBar::new(frac).animated("restore-progress"))
                .child(div().text_size(t.text_xs).text_color(t.text_muted).child(label))
        };
        let pct = (flow.prog.fraction() * 100.).round() as u32;
        let (step_ix, dialog) = match &flow.step {
            RestoreStep::Checking => (
                0,
                Dialog::new("Comprobando la copia…")
                    .icon(IconName::ShieldCheck, false)
                    .subtitle(file)
                    .child(progress(flow.prog.fraction(), format!("Se comprueba cada archivo antes de tocar nada. {pct} %")))
                    .action(Button::new("rs-cancel", "Cancelar").on_click(cx.listener(|this, _, _, cx| this.cancel_restore(cx)))),
            ),
            RestoreStep::Confirm { manifest, size, new_name } => (
                1,
                Dialog::new("¿Restaurar esta copia?")
                    .icon(IconName::Upload, false)
                    .subtitle("La copia está completa. Se creará una libreta nueva; no se sobrescribe ninguna.")
                    .child(fact("Libreta", manifest.notebook_name.clone()))
                    .child(fact("Copia del", backups::date_time_label(manifest.created_ms, crate::clock::Clock::now().offset_ms)))
                    .child(fact("Tamaño", backups::size_label(*size)))
                    .child(fact("Cifrada", if manifest.encrypted { "Sí: al abrirla pedirá la contraseña que tenía entonces".into() } else { "No".into() }))
                    .child(fact("Libreta nueva", format!("«{new_name}»")))
                    .action(Button::new("rs-no", "Cancelar").on_click(cx.listener(|this, _, _, cx| this.cancel_restore(cx))))
                    .action(Button::new("rs-go", "Restaurar como libreta nueva").primary().on_click(cx.listener(|this, _, _, cx| this.confirm_restore(cx)))),
            ),
            RestoreStep::Restoring { new_name } => (
                2,
                Dialog::new("Restaurando…")
                    .icon(IconName::Upload, false)
                    .subtitle(format!("«{new_name}»"))
                    .child(progress(flow.prog.fraction(), format!("{pct} %")))
                    .action(Button::new("rs-cancel2", "Cancelar").on_click(cx.listener(|this, _, _, cx| this.cancel_restore(cx)))),
            ),
            RestoreStep::Done { info, encrypted } => (
                3,
                Dialog::new("Copia restaurada")
                    .icon(IconName::CircleCheck, false)
                    .subtitle(format!("«{}» ya está entre tus libretas.", info.name))
                    .children(encrypted.then(|| div().child("Está cifrada: al abrirla te pedirá la contraseña que tenía cuando se hizo la copia.")))
                    .action(Button::new("rs-later", "Ahora no").on_click(cx.listener(|this, _, _, cx| this.close_restore(cx))))
                    .action(Button::new("rs-open", "Abrirla ahora").primary().on_click(cx.listener(|this, _, _, cx| this.open_restored(cx)))),
            ),
            RestoreStep::Failed(msg) => (
                4,
                Dialog::new("No se puede restaurar")
                    .icon(IconName::CircleAlert, true)
                    .subtitle(file)
                    .child(div().child(msg.clone()))
                    .action(Button::new("rs-close", "Cerrar").primary().on_click(cx.listener(|this, _, _, cx| this.close_restore(cx)))),
            ),
        };
        let dialog = dialog
            .width(px(520.))
            .leaving(!self.bk.restore_presence.is_open())
            .epoch(self.bk.restore_presence.epoch() * 8 + step_ix);
        Some(full(dialog))
    }

    fn render_notebook_trash(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx).clone();
        let offset = crate::clock::Clock::now().offset_ms;
        let mut list = div().id("nb-trash-list").flex().flex_col().gap(t.space_1).max_h(px(360.)).overflow_y_scroll();
        if self.bk.trash.is_empty() {
            list = list.child(div().py(t.space_4).text_color(t.text_muted).child("La papelera está vacía."));
        }
        for (i, n) in self.bk.trash.iter().enumerate() {
            let (a, b) = (n.id.clone(), n.id.clone());
            let row = div()
                .flex_none()
                .flex()
                .items_center()
                .gap(t.space_3)
                .px(t.space_2)
                .py(t.space_2)
                .rounded(t.radius_md)
                .hover(|s| s.bg(t.surface_hover))
                .child(Icon::new(if n.encrypted { IconName::Lock } else { IconName::BookOpen }).size(t.icon_md).color(t.text_muted))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(div().text_color(t.text_strong).child(n.name.clone()))
                        .child(div().text_size(t.text_xs).text_color(t.text_muted).child(format!(
                            "Eliminada el {} · se borrará el {}",
                            backups::date_time_label(n.trashed_ms as i64, offset),
                            backups::date_time_label(n.purge_at_ms() as i64, offset)
                        ))),
                )
                .child(Button::new(("nbt-restore", i), "Restaurar").sm().on_click(cx.listener(move |this, _, _, cx| this.restore_trashed(&a, cx))))
                .child(Button::new(("nbt-purge", i), "Eliminar definitivamente").sm().ghost().danger().on_click(cx.listener(move |this, _, _, cx| this.ask_purge(&b, cx))));
            list = list.child(fade_in(row, replay_id(SharedString::from(format!("nbt-row-{}", n.id)), self.bk.trash.len()), &t));
        }
        let d = Dialog::new("Papelera de libretas")
            .icon(IconName::Trash2, false)
            .subtitle(format!("Las libretas eliminadas se guardan aquí {} días; después se borran solas.", crate::notebooks::TRASH_DAYS))
            .width(px(620.))
            .leaving(!self.bk.trash_presence.is_open())
            .epoch(self.bk.trash_presence.epoch())
            .on_backdrop_click(cx.listener(|this, _, _, cx| this.close_notebook_trash(cx)))
            .child(list)
            .action(Button::new("nbt-close", "Cerrar").on_click(cx.listener(|this, _, _, cx| this.close_notebook_trash(cx))));
        full(d)
    }
}
