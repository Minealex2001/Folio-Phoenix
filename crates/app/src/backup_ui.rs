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
use gpui::{AnyElement, Context, SharedString, div, px};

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

    pub(crate) fn emit_backup(cx: &Context<Self>, a: BackupAction) -> impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static {
        let f = Self::bind(cx, move |_: &mut Self, _: (), cx| cx.emit(SettingsEvent::Backup(a.clone())));
        move |_, w, cx| f((), w, cx)
    }

    pub(crate) fn backups_pane(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let Some(b) = self.bk.clone().filter(|b| b.has_notebook) else {
            return EmptyState::new(IconName::History, folio_i18n::tr!("data-backup-no-notebook"))
                .description(folio_i18n::tr!("data-backup-no-notebook-detail"))
                .into_any_element();
        };
        let p = &b.prefs;
        let muted = |s: String| div().text_size(t.text_sm).text_color(t.text_muted).child(s);
        let mut col = div().flex().flex_col().gap(t.space_6);
        col = col.child(muted(folio_i18n::tr!("data-backup-intro", name = b.notebook_name.as_str())));

        // -- automatic --
        let enabled = Switch::new("set-bk-on", p.enabled)
            .on_change(Self::bind(cx, |_: &mut Self, v: bool, cx| cx.emit(SettingsEvent::Backup(BackupAction::SetEnabled(v)))));
        let units = Segmented::new("set-bk-unit", (0..UNITS.len()).map(|i| (SharedString::from(backups::unit_label(i)), None)).collect(), self.bk_unit)
            .on_select(Self::bind(cx, |this: &mut Self, i: usize, cx| {
                this.bk_unit = i;
                this.backup_interval_edited(cx);
            }));
        // A row's description is plain text; problems go in red under it.
        let red = |s: String| div().pt(t.space_1).text_size(t.text_sm).text_color(t.danger).child(s);
        let mut every_row = SettingsRow::new(folio_i18n::tr!("data-backup-frequency"))
            .description(folio_i18n::tr!("data-backup-frequency-detail", every = backups::every_label(p.every_minutes).as_str()))
            .control(div().flex().items_center().gap(t.space_2).child(div().w(px(64.)).child(self.bk_every.clone())).child(units));
        if let Some(e) = self.bk_err {
            every_row = every_row.below(fade_in(red(e.to_string()), replay_id("set-bk-every-err", 0), t));
        }
        let keep = Slider::new("set-bk-keep", 1, backups::MAX_KEEP, p.keep)
            .scale([(1, "1"), (25, "25"), (50, "50"), (backups::MAX_KEEP, "99")])
            .on_change(Self::bind(cx, |_: &mut Self, v: u32, cx| cx.emit(SettingsEvent::Backup(BackupAction::SetKeep(v)))));
        let folder_text = match &b.folder {
            Some(f) => f.display().to_string(),
            None => folio_i18n::tr!("data-backup-no-documents"),
        };

        let folder_btns = div()
            .flex()
            .gap(t.space_2)
            .child(Button::new("set-bk-change", folio_i18n::tr!("data-backup-change")).sm().on_click(Self::emit_backup(cx, BackupAction::ChangeFolder)))
            .child(Button::new("set-bk-open", folio_i18n::tr!("data-backup-open-folder")).sm().ghost().icon(IconName::FolderOpen).disabled(!b.folder_ok).on_click(Self::emit_backup(cx, BackupAction::OpenFolder)));
        let mut folder_row = SettingsRow::new(folio_i18n::tr!("data-backup-folder")).description(folder_text.clone()).control(folder_btns);
        if !b.folder_ok {
            folder_row = folder_row.below(red(folio_i18n::tr!("data-backup-folder-gone").into()));
        }
        if b.custom_folder {
            folder_row = folder_row.below(
                div().pt(t.space_1).child(Button::new("set-bk-default", folio_i18n::tr!("data-backup-use-default")).sm().ghost().on_click(Self::emit_backup(cx, BackupAction::DefaultFolder))),
            );
        }
        col = col.child(
            SettingsSection::new(folio_i18n::tr!("data-backup-auto-section")).child(
                SettingsGroup::new()
                    .row(SettingsRow::new(folio_i18n::tr!("data-backup-auto")).description(folio_i18n::tr!("data-backup-auto-detail")).control(enabled))
                    .row(every_row)

                    .row(
                        SettingsRow::new(folio_i18n::tr!("data-backup-keep"))
                            .description(folio_i18n::tr!("data-backup-keep-detail", count = p.keep as i64))
                            .control(div().w(px(220.)).child(keep)),
                    )
                    .row(folder_row),
            ),
        );
        // Honest about what a copy next to the notebook protects against.
        col = col.child(
            Callout::new().tone(CalloutTone::Warning).icon(IconName::TriangleAlert).child(
                folio_i18n::tr!("data-backup-same-disk"),
            ),
        );

        // -- now --
        let last = match &p.last {
            Some(l) => folio_i18n::tr!("data-backup-last", date = backups::date_time_label(l.ms, b.offset_ms).as_str(), size = backups::size_label(l.size).as_str(), path = l.path.display().to_string().as_str()),
            None => folio_i18n::tr!("data-backup-none-yet"),
        };
        let mut now_row = SettingsRow::new(folio_i18n::tr!("data-backup-now-row")).description(last);
        if let (true, Some((ms, msg, _))) = (p.failed(), &p.last_error) {
            now_row = now_row.below(fade_in(red(folio_i18n::tr!("data-backup-last-failed", date = backups::date_time_label(*ms, b.offset_ms).as_str(), message = msg.as_str())), replay_id("set-bk-failed", *ms as usize), t));
        }
        match &b.running {
            Some((label, frac)) => {
                now_row = now_row.control(Button::new("set-bk-cancel", folio_i18n::tr!("common-cancel")).sm().on_click(Self::emit_backup(cx, BackupAction::Cancel))).below(fade_in(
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
                let btn = Button::new("set-bk-now", folio_i18n::tr!("data-backup-now-btn"))
                    .primary()
                    .icon(IconName::Download)
                    .disabled(b.meeting_busy)
                    .tooltip(if b.meeting_busy { folio_i18n::tr!("data-backup-wait-meeting") } else { folio_i18n::tr!("data-backup-full-checked") })
                    .on_click(Self::emit_backup(cx, BackupAction::CreateNow));
                now_row = now_row.control(btn);
            }
        }

        // -- Folio Cloud --
        let (mut cloud, mut in_cloud) = (None, None);
        if let Some(c) = &b.cloud {
            let on = c.plan.is_ok() && self.settings.cloud_copies;
            let what = match &c.plan {
                Ok(()) => folio_i18n::tr!("cloud-copy-daily"),
                Err(plan) => folio_i18n::tr!("cloud-copy-not-in-plan", plan = plan.as_str()),
            };
            let switch = Switch::new("set-bk-cloud", on).disabled(c.plan.is_err()).on_change(Self::bind(cx, |this: &mut Self, v: bool, cx| this.change(|s| s.cloud_copies = v, cx)));
            let mut g = SettingsGroup::new().row(SettingsRow::new(folio_i18n::tr!("cloud-copy-on")).badge(crate::notebook_prefs::chip()).description(what).control(switch));
            if c.plan.is_ok() {
                let said = match (&c.running, c.last_ms) {
                    (Some((s, _)), _) => s.clone(),
                    (None, Some(ms)) => folio_i18n::tr!("cloud-copy-last", date = backups::date_time_label(ms, b.offset_ms).as_str()),
                    (None, None) => folio_i18n::tr!("cloud-copy-none"),
                };
                let mut row = SettingsRow::new(folio_i18n::tr!("cloud-copy-now")).description(said);
                row = match &c.running {
                    Some((_, f)) => row
                        .control(Button::new("set-bk-cloud-stop", folio_i18n::tr!("common-cancel")).sm().on_click(Self::emit_backup(cx, BackupAction::CloudCancel)))
                        .below(fade_in(div().w_full().pt(t.space_2).child(ProgressBar::new(*f).animated("set-bk-cloud-bar")), replay_id("set-bk-cloud-run", 1), t)),
                    None => row.control(Button::new("set-bk-cloud-now", folio_i18n::tr!("cloud-copy-now-btn")).sm().outline().icon(IconName::Cloud).disabled(c.busy || b.meeting_busy).on_click(Self::emit_backup(cx, BackupAction::CloudNow))),
                };
                if let (Some(e), None) = (&c.error, &c.running) {
                    row = row.below(fade_in(red(e.clone()), "set-bk-cloud-err", t));
                }
                g = g.row(row);
            }
            cloud = Some(SettingsSection::new(folio_i18n::tr!("cloud-set-list-title")).child(g));
            if !c.rows.is_empty() {
                let mut g = SettingsGroup::new();
                for x in &c.rows {
                    let (restore, delete) = (Self::emit_backup(cx, BackupAction::CloudRestore(x.clone())), Self::emit_backup(cx, BackupAction::CloudDelete(x.clone())));
                    g = g.row(crate::cloud::copies::copy_row("set-bk-copy", x, c.folding, c.deleting, t, Box::new(restore), Box::new(delete)));
                }
                in_cloud = Some(SettingsSection::new(folio_i18n::tr!("cloud-copy-section")).child(fade_in(div().w_full().child(g), "set-bk-cloud-list", t)));
            }
        }

        // -- list --
        let mut list = SettingsGroup::new();
        if b.list.is_empty() {
            list = list.row(SettingsRow::new(folio_i18n::tr!("data-backup-empty")).description(folio_i18n::tr!("data-backup-empty-detail")));
        }
        for (i, e) in b.list.iter().enumerate() {
            let m = &e.manifest;
            let mut desc = format!("{} · {}", backups::size_label(e.size), e.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
            if m.encrypted {
                desc.push_str(&format!(" · {}", folio_i18n::tr!("data-backup-encrypted-tag")));
            }
            list = list.row(
                SettingsRow::new(backups::date_time_label(m.created_ms, b.offset_ms))
                    .description(desc)
                    .control(Button::new(("set-bk-restore", i), folio_i18n::tr!("data-backup-restore")).sm().on_click(Self::emit_backup(cx, BackupAction::Restore(e.path.clone())))),
            );
        }
        list = list.row(
            SettingsRow::new(folio_i18n::tr!("data-backup-from-file"))
                .description(folio_i18n::tr!("data-backup-from-file-detail"))
                .control(Button::new("set-bk-file", folio_i18n::tr!("data-backup-from-file-btn")).sm().icon(IconName::Upload).on_click(Self::emit_backup(cx, BackupAction::RestoreFromFile))),
        );
        col = col
            .child(SettingsSection::new(folio_i18n::tr!("data-backup-now-section")).child(SettingsGroup::new().row(now_row)))
            .children(self.far_section(&b, t, cx))
            .children(cloud)
            .children(in_cloud)
            .child(SettingsSection::new(folio_i18n::tr!("data-backup-list-section")).child(fade_in(div().w_full().child(list), replay_id("set-bk-list", b.list.len()), t)));

        // -- delete --
        col = col.child(
            SettingsSection::new(folio_i18n::tr!("data-backup-danger")).child(
                SettingsGroup::new()
                    .danger(true)
                    .row(
                        SettingsRow::new(folio_i18n::tr!("data-backup-trash"))
                            .description(folio_i18n::tr!("data-backup-trash-detail", days = crate::notebooks::TRASH_DAYS as i64))
                            .control(Button::new("set-bk-trash", folio_i18n::tr!("data-backup-open-trash")).sm().icon(IconName::Trash2).on_click(Self::emit_backup(cx, BackupAction::OpenTrash))),
                    )
                    .row(
                        SettingsRow::new(folio_i18n::tr!("data-backup-delete-row"))
                            .danger(true)
                            .description(folio_i18n::tr!("data-backup-delete-row-detail"))
                            .control(Button::new("set-bk-delete", folio_i18n::tr!("data-backup-delete-btn")).sm().danger().disabled(b.meeting_busy).on_click(Self::emit_backup(cx, BackupAction::DeleteNotebook))),
                    ),
            ),
        );
        SettingsSection::new(folio_i18n::tr!("data-backup-section")).child(col).into_any_element()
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
            let item = StatusItem::new(folio_i18n::tr!("data-backup-status-running", pct = pct)).icon(IconName::LoaderCircle).spin(true).on_click(open(cx));
            out.push(fade_in(div().child(item), replay_id("bk-status-run", 0), t).into_any_element());
        } else if let Some((_, p)) = &self.bk.prefs {
            let cloud = p.cloud_error.is_some() && self.settings.cloud_copies && self.cloud_copies_pane(cx).is_some_and(|c| c.plan.is_ok() && c.running.is_none());
            if cloud {
                let item = StatusItem::new(folio_i18n::tr!("cloud-copy-status-failed")).icon(IconName::CloudOff).color(t.danger).on_click(open(cx));
                out.push(fade_in(div().child(item), replay_id("bk-status-cloud", 0), t).into_any_element());
            }
            if p.far && p.far_error.is_some() && self.far.is_set() && !self.far.running() {
                let item = StatusItem::new(folio_i18n::tr!("data-backup-far-status")).icon(IconName::CloudOff).color(t.danger).on_click(open(cx));
                out.push(fade_in(div().child(item), replay_id("bk-status-far", 0), t).into_any_element());
            }
            if p.failed() && p.last_error.as_ref().is_some_and(|e| e.2) {
                let item = StatusItem::new(folio_i18n::tr!("data-backup-status-failed")).icon(IconName::CircleAlert).color(t.danger).on_click(open(cx));
                out.push(fade_in(div().child(item), replay_id("bk-status-fail", 0), t).into_any_element());
            } else if p.enabled && !self.bk.folder_ok {
                let item = StatusItem::new(folio_i18n::tr!("data-backup-status-folder")).icon(IconName::TriangleAlert).color(t.warning).on_click(open(cx));
                out.push(fade_in(div().child(item), replay_id("bk-status-folder", 0), t).into_any_element());
            }
        }
        out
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
                folio_i18n::tr!("data-backup-purge-title", name = name.as_str()),
                folio_i18n::tr!("data-backup-purge-detail"),
            )
            .confirm_label(folio_i18n::tr!("data-backup-purge-confirm"))
            .cancel_label(folio_i18n::tr!("common-cancel"))
            .danger(true)
            .leaving(!self.bk.purge_presence.is_open())
            .epoch(self.bk.purge_presence.epoch())
            .on_confirm(cx.listener(|this, _, _, cx| this.do_purge(cx)))
            .on_cancel(cx.listener(|this, _, _, cx| this.cancel_purge(cx)));
            out.push(full(d));
        }
        out
    }

    fn render_restore(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let flow = self.bk.restore.as_ref()?;
        let t = tokens(cx).clone();
        let file = flow.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let fact = |k: String, v: String| {
            div()
                .flex()
                .gap(t.space_3)
                .child(div().w(px(130.)).flex_none().text_color(t.text_muted).child(k))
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
            RestoreStep::CloudConfirm(b) => {
                let about = b.about.as_ref();
                (
                    5,
                    Dialog::new(folio_i18n::tr!("data-backup-confirm-title"))
                        .icon(IconName::Cloud, false)
                        .subtitle(folio_i18n::tr!("cloud-copy-restore-sub"))
                        .children(about.map(|a| fact(folio_i18n::tr!("data-backup-fact-notebook"), a.name.clone())))
                        .child(fact(folio_i18n::tr!("data-backup-fact-date"), backups::date_time_label(about.map_or(b.at_ms, |a| a.made_ms), crate::clock::Clock::now().offset_ms)))
                        .child(fact(folio_i18n::tr!("data-backup-fact-size"), backups::size_label(b.bytes)))
                        .children(about.filter(|a| a.locked).map(|_| fact(folio_i18n::tr!("data-backup-fact-encrypted"), folio_i18n::tr!("data-backup-fact-encrypted-yes"))))
                        .action(Button::new("rs-no-cloud", folio_i18n::tr!("common-cancel")).on_click(cx.listener(|this, _, _, cx| this.cancel_restore(cx))))
                        .action(Button::new("rs-fetch", folio_i18n::tr!("data-backup-restore-as-new")).primary().on_click(cx.listener(|this, _, _, cx| this.fetch_cloud_restore(cx)))),
                )
            }
            RestoreStep::FarConfirm(b) => {
                let m = &b.manifest;
                (
                    5,
                    Dialog::new(folio_i18n::tr!("data-backup-confirm-title"))
                        .icon(IconName::Upload, false)
                        .subtitle(folio_i18n::tr!("cloud-copy-restore-sub"))
                        .child(fact(folio_i18n::tr!("data-backup-fact-notebook"), m.notebook_name.clone()))
                        .child(fact(folio_i18n::tr!("data-backup-fact-date"), backups::date_time_label(m.created_ms, crate::clock::Clock::now().offset_ms)))
                        .child(fact(folio_i18n::tr!("data-backup-fact-size"), backups::size_label(m.total_bytes())))
                        .children(m.encrypted.then(|| fact(folio_i18n::tr!("data-backup-fact-encrypted"), folio_i18n::tr!("data-backup-fact-encrypted-yes"))))
                        .action(Button::new("rs-no-far", folio_i18n::tr!("common-cancel")).on_click(cx.listener(|this, _, _, cx| this.cancel_restore(cx))))
                        .action(Button::new("rs-fetch-far", folio_i18n::tr!("data-backup-restore-as-new")).primary().on_click(cx.listener(|this, _, _, cx| this.fetch_far_restore(cx)))),
                )
            }
            RestoreStep::Fetching => (
                6,
                Dialog::new(folio_i18n::tr!("cloud-copy-fetching"))
                    .icon(IconName::Cloud, false)
                    .subtitle(folio_i18n::tr!("cloud-copy-fetching-sub"))
                    .child(progress(flow.prog.fraction(), format!("{pct} %")))
                    .action(Button::new("rs-cancel3", folio_i18n::tr!("common-cancel")).on_click(cx.listener(|this, _, _, cx| this.cancel_restore(cx)))),
            ),
            RestoreStep::Checking => (
                0,
                Dialog::new(folio_i18n::tr!("data-backup-checking-title"))
                    .icon(IconName::ShieldCheck, false)
                    .subtitle(file)
                    .child(progress(flow.prog.fraction(), folio_i18n::tr!("data-backup-checking-detail", pct = pct)))
                    .action(Button::new("rs-cancel", folio_i18n::tr!("common-cancel")).on_click(cx.listener(|this, _, _, cx| this.cancel_restore(cx)))),
            ),
            RestoreStep::Confirm { manifest, size, new_name } => (
                1,
                Dialog::new(folio_i18n::tr!("data-backup-confirm-title"))
                    .icon(IconName::Upload, false)
                    .subtitle(folio_i18n::tr!("data-backup-confirm-sub"))
                    .child(fact(folio_i18n::tr!("data-backup-fact-notebook"), manifest.notebook_name.clone()))
                    .child(fact(folio_i18n::tr!("data-backup-fact-date"), backups::date_time_label(manifest.created_ms, crate::clock::Clock::now().offset_ms)))
                    .child(fact(folio_i18n::tr!("data-backup-fact-size"), backups::size_label(*size)))
                    .child(fact(folio_i18n::tr!("data-backup-fact-encrypted"), if manifest.encrypted { folio_i18n::tr!("data-backup-fact-encrypted-yes") } else { folio_i18n::tr!("common-no") }))
                    .child(fact(folio_i18n::tr!("data-backup-fact-new"), format!("“{new_name}”")))
                    .action(Button::new("rs-no", folio_i18n::tr!("common-cancel")).on_click(cx.listener(|this, _, _, cx| this.cancel_restore(cx))))
                    .action(Button::new("rs-go", folio_i18n::tr!("data-backup-restore-as-new")).primary().on_click(cx.listener(|this, _, _, cx| this.confirm_restore(cx)))),
            ),
            RestoreStep::Restoring { new_name } => (
                2,
                Dialog::new(folio_i18n::tr!("data-backup-restoring"))
                    .icon(IconName::Upload, false)
                    .subtitle(format!("“{new_name}”"))
                    .child(progress(flow.prog.fraction(), format!("{pct} %")))
                    .action(Button::new("rs-cancel2", folio_i18n::tr!("common-cancel")).on_click(cx.listener(|this, _, _, cx| this.cancel_restore(cx)))),
            ),
            RestoreStep::Done { info, encrypted } => (
                3,
                Dialog::new(folio_i18n::tr!("data-backup-restored-title"))
                    .icon(IconName::CircleCheck, false)
                    .subtitle(folio_i18n::tr!("data-backup-restored-subtitle", name = info.name.as_str()))
                    .children(encrypted.then(|| div().child(folio_i18n::tr!("data-backup-restored-encrypted"))))
                    .action(Button::new("rs-later", folio_i18n::tr!("data-backup-not-now")).on_click(cx.listener(|this, _, _, cx| this.close_restore(cx))))
                    .action(Button::new("rs-open", folio_i18n::tr!("data-backup-open-now")).primary().on_click(cx.listener(|this, _, _, cx| this.open_restored(cx)))),
            ),
            RestoreStep::Rescuing { name } => (
                6,
                Dialog::new(folio_i18n::tr!("data-rescue-running"))
                    .icon(IconName::ShieldCheck, false)
                    .subtitle(format!("“{name}”"))
                    .child(div().flex().items_center().gap(t.space_2).child(Icon::new(IconName::LoaderCircle).size(t.icon_sm).color(t.text_muted).spin(true)).child(folio_i18n::tr!("data-rescue-running-detail"))),
            ),
            RestoreStep::Rescued { info, out } => (
                7,
                Dialog::new(folio_i18n::tr!("data-rescue-done"))
                    .icon(IconName::CircleCheck, false)
                    .subtitle(format!("“{}”", info.name))
                    .child(fact(folio_i18n::tr!("data-rescue-pages"), folio_i18n::decimal(out.pages as f64, 0)))
                    .children((out.untitled > 0).then(|| fact(folio_i18n::tr!("data-rescue-untitled"), folio_i18n::decimal(out.untitled as f64, 0))))
                    .child(div().child(if out.damaged { folio_i18n::tr!("data-rescue-some-lost") } else { folio_i18n::tr!("data-rescue-all") }))
                    .action(Button::new("rs-later2", folio_i18n::tr!("data-backup-not-now")).on_click(cx.listener(|this, _, _, cx| this.close_restore(cx))))
                    .action(Button::new("rs-open2", folio_i18n::tr!("data-backup-open-now")).primary().on_click(cx.listener(|this, _, _, cx| this.open_restored(cx)))),
            ),
            RestoreStep::Failed(msg) => (
                4,
                Dialog::new(folio_i18n::tr!("data-backup-cannot-restore"))
                    .icon(IconName::CircleAlert, true)
                    .subtitle(file)
                    .child(div().child(msg.clone()))
                    .action(Button::new("rs-close", folio_i18n::tr!("common-close")).primary().on_click(cx.listener(|this, _, _, cx| this.close_restore(cx)))),
            ),
        };
        let dialog = dialog
            .width(px(520.))
            .leaving(!self.bk.restore_presence.is_open())
            .epoch(self.bk.restore_presence.epoch() * 8 + step_ix);
        let dialog = crate::ask::aside(dialog, self.sec.onboarding.is_none(), &t);
        Some(full(dialog))
    }

    fn render_notebook_trash(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx).clone();
        let offset = crate::clock::Clock::now().offset_ms;
        let mut list = div().id("nb-trash-list").flex().flex_col().gap(t.space_1).max_h(px(360.)).overflow_y_scroll();
        if self.bk.trash.is_empty() {
            list = list.child(div().py(t.space_4).text_color(t.text_muted).child(folio_i18n::tr!("data-backup-trash-empty")));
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
                        .child(div().text_size(t.text_xs).text_color(t.text_muted).child(folio_i18n::tr!("data-backup-trash-row", deleted = backups::date_time_label(n.trashed_ms as i64, offset).as_str(), purge = backups::date_time_label(n.purge_at_ms() as i64, offset).as_str()))),
                )
                .child(Button::new(("nbt-restore", i), folio_i18n::tr!("data-backup-restore-short")).sm().on_click(cx.listener(move |this, _, _, cx| this.restore_trashed(&a, cx))))
                .child(Button::new(("nbt-purge", i), folio_i18n::tr!("data-backup-purge-confirm")).sm().ghost().danger().on_click(cx.listener(move |this, _, _, cx| this.ask_purge(&b, cx))));
            list = list.child(fade_in(row, replay_id(SharedString::from(format!("nbt-row-{}", n.id)), self.bk.trash.len()), &t));
        }
        let d = Dialog::new(folio_i18n::tr!("data-backup-trash"))
            .icon(IconName::Trash2, false)
            .subtitle(folio_i18n::tr!("data-backup-trash-subtitle", days = crate::notebooks::TRASH_DAYS as i64))
            .width(px(620.))
            .leaving(!self.bk.trash_presence.is_open())
            .epoch(self.bk.trash_presence.epoch())
            .on_backdrop_click(cx.listener(|this, _, _, cx| this.close_notebook_trash(cx)))
            .child(list)
            .action(Button::new("nbt-close", folio_i18n::tr!("common-close")).on_click(cx.listener(|this, _, _, cx| this.close_notebook_trash(cx))));
        full(d)
    }
}
