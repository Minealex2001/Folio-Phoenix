//! «Servidor o NAS» in Ajustes › Copias de seguridad: set it up in its own row (it is tried before it counts), what
//! this notebook does with it, and the backups it has.

use std::path::PathBuf;

use folio_i18n::tr;
use folio_store::backup_far::FarBackup;
use folio_ui::forms::{Segmented, SettingsGroup, SettingsRow, SettingsSection};
use folio_ui::motion::{fade_in, replay_id};
use folio_ui::prelude::*;
use folio_ui::primitives::{Button, ProgressBar, Switch};
use folio_ui::{Tokens, tokens};
use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, EventEmitter, KeyDownEvent, SharedString, Subscription, Task, Window, div, px};
use zeroize::Zeroizing;

use super::{Config, explain};
use crate::backups::{self, BackupAction, BackupPane, size_label};
use crate::field::{FieldEvent, TextField};
use crate::settings_view::{SettingsEvent, SettingsView};

pub enum FormEvent {
    Cancel,
    /// It answered, and its password is kept.
    Done(Config),
}

pub struct FarForm {
    folder_kind: bool,
    address: Entity<TextField>,
    user: Entity<TextField>,
    password: Entity<TextField>,
    folder: Option<PathBuf>,
    task: Option<Task<()>>,
    error: Option<String>,
    epoch: usize,
    _subs: Vec<Subscription>,
}

impl EventEmitter<FormEvent> for FarForm {}

impl FarForm {
    fn new(now: Option<&Config>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let address = cx.new(|cx| TextField::plain("far-address", &tr!("data-backup-far-address-hint"), cx));
        let user = cx.new(|cx| TextField::plain("far-user", "", cx));
        let password = cx.new(|cx| TextField::secret("far-password", "", cx));
        let mut folder = None;
        match now {
            Some(Config::Dav { address: a, user: u }) => {
                address.update(cx, |f, cx| f.set_value(a, cx));
                user.update(cx, |f, cx| f.set_value(u, cx));
            }
            Some(Config::Folder { path }) => folder = Some(path.clone()),
            None => {}
        }
        let mut subs = Vec::new();
        for (i, f) in [&address, &user, &password].into_iter().enumerate() {
            subs.push(cx.subscribe_in(f, window, move |this: &mut Self, _, ev: &FieldEvent, window, cx| match ev {
                FieldEvent::Changed => {
                    this.error = None;
                    cx.notify();
                }
                FieldEvent::Submit if i < 2 => [&this.user, &this.password][i].clone().update(cx, |f, cx| f.focus(window, cx)),
                FieldEvent::Submit => this.connect(window, cx),
                FieldEvent::Escape => cx.emit(FormEvent::Cancel),
            }));
        }
        if folder.is_none() {
            address.update(cx, |f, cx| f.focus(window, cx));
        }
        Self { folder_kind: folder.is_some(), address, user, password, folder, task: None, error: None, epoch: 0, _subs: subs }
    }

    fn fail(&mut self, text: String, cx: &mut Context<Self>) {
        self.task = None;
        self.error = Some(text);
        self.epoch += 1;
        cx.notify();
    }

    fn pick(&mut self, cx: &mut Context<Self>) {
        let forced = backups::test_pick("FOLIO_TEST_PICK_FOLDER");
        let ask = forced.is_none().then(|| {
            crate::picker::paths(cx, gpui::PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some(tr!("data-backup-use-folder").into()) })
        });
        cx.spawn(async move |this, cx| {
            let picked = match (forced, ask) {
                (Some(p), _) => Some(p),
                (None, Some(rx)) => rx.await.ok().and_then(|r| r.ok()).flatten().and_then(|v| v.into_iter().next()),
                _ => None,
            };
            let Some(dir) = picked else { return };
            this.update(cx, |this, cx| {
                this.folder = Some(dir);
                this.error = None;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Write something there and read it back, and only then use it.
    fn connect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.task.is_some() {
            return;
        }
        let (config, password) = if self.folder_kind {
            let Some(path) = self.folder.clone() else {
                let t = tr!("data-backup-far-no-folder");
                return self.fail(t, cx);
            };
            (Config::Folder { path }, None)
        } else {
            let address = match folio_core::webdav::address(self.address.read(cx).value()) {
                Ok(a) => a,
                Err(e) => {
                    self.address.update(cx, |f, cx| {
                        f.fail(cx);
                        f.focus(window, cx);
                    });
                    let t = match e {
                        folio_core::webdav::AddressError::Invalid => tr!("data-backup-far-err-address"),
                        folio_core::webdav::AddressError::NotSecure => tr!("data-backup-far-err-insecure"),
                    };
                    return self.fail(t, cx);
                }
            };
            let user = self.user.read(cx).value().trim().to_string();
            (Config::Dav { address, user }, Some(Zeroizing::new(self.password.read(cx).value().to_string())))
        };
        self.error = None;
        self.task = Some(cx.spawn(async move |this, cx| {
            let c = config.clone();
            let r = cx
                .background_spawn(async move {
                    let p = password.as_ref().map(|p| p.as_str());
                    folio_store::backup_far::try_out(&*super::open(&c, p)?)?;
                    if let Some(p) = p {
                        crate::quill::keys::put_named(super::SECRET, p).map_err(anyhow::Error::msg)?;
                    }
                    anyhow::Ok(())
                })
                .await;
            this.update(cx, |this, cx| match r {
                Ok(()) => {
                    this.task = None;
                    cx.emit(FormEvent::Done(config));
                }
                Err(e) => {
                    crate::diag::info("backups: the server did not pass the check", &[("error", crate::diag::err(&e))]);
                    this.fail(explain(&e), cx);
                }
            })
            .ok();
        }));
        cx.notify();
    }
}

impl Render for FarForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        let busy = self.task.is_some();
        let me = cx.entity();
        let kinds = Segmented::new("far-kind", vec![(tr!("data-backup-far-webdav").into(), None), (tr!("data-backup-folder").into(), None)], self.folder_kind as usize).on_select(move |i, _, cx| {
            me.update(cx, |this, cx| {
                this.folder_kind = i == 1;
                this.error = None;
                cx.notify();
            })
        });
        let field = |label: String, el: AnyElement| {
            div().flex().flex_col().gap(t.space_1).child(div().text_size(t.text_sm).text_color(t.text_muted).child(label)).child(el)
        };
        let fields = if self.folder_kind {
            let path = self.folder.as_ref().map_or_else(|| tr!("data-backup-far-no-folder"), |p| p.display().to_string());
            div()
                .flex()
                .items_center()
                .gap(t.space_3)
                .child(div().flex_1().min_w_0().text_size(t.text_sm).text_color(t.text).child(path))
                .child(Button::new("far-pick", tr!("data-backup-far-choose")).sm().icon(IconName::FolderOpen).on_click(cx.listener(|this, _, _, cx| this.pick(cx))))
        } else {
            let two = div().flex().gap(t.space_3);
            let two = if t.phone.is_some() { two.flex_col() } else { two };
            div()
                .flex()
                .flex_col()
                .gap(t.space_3)
                .child(field(tr!("data-backup-far-address"), self.address.clone().into_any_element()))
                .child(
                    two.child(field(tr!("data-backup-far-user"), self.user.clone().into_any_element()).flex_1().min_w_0())
                        .child(field(tr!("data-backup-far-password"), self.password.clone().into_any_element()).flex_1().min_w_0()),
                )
        };
        let connect = if busy { tr!("data-backup-far-connecting") } else { tr!("data-backup-far-connect") };
        let body = div()
            .w_full()
            .pt(t.space_3)
            .flex()
            .flex_col()
            .gap(t.space_3)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                if ev.keystroke.key != "tab" || this.folder_kind {
                    return;
                }
                let fields = [&this.address, &this.user, &this.password];
                let Some(at) = fields.iter().position(|f| f.read(cx).has_focus(window)) else { return };
                let next = fields[(at + if ev.keystroke.modifiers.shift { 2 } else { 1 }) % 3].clone();
                next.update(cx, |f, cx| f.focus(window, cx));
                cx.stop_propagation();
            }))
            .child(div().flex().child(kinds))
            .child(fade_in(fields, replay_id("far-fields", self.folder_kind as usize), &t))
            .children(self.error.clone().map(|e| fade_in(div().text_size(t.text_sm).text_color(t.danger).child(e), replay_id("far-err", self.epoch), &t)))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(t.space_2)
                    .child(Button::new("far-no", tr!("common-cancel")).sm().ghost().on_click(cx.listener(|_, _, _, cx| cx.emit(FormEvent::Cancel))))
                    .child(Button::new("far-yes", connect).sm().primary().busy(busy).disabled(busy).on_click(cx.listener(|this, _, window, cx| this.connect(window, cx)))),
            );
        fade_in(body, "far-form", &t).into_any_element()
    }
}

impl SettingsView {
    fn open_far_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.bk.as_ref().and_then(|b| b.far.as_ref()).map(|f| f.config.clone());
        let form = cx.new(|cx| FarForm::new(now.as_ref(), window, cx));
        cx.subscribe(&form, |this, _, ev: &FormEvent, cx| {
            this.far_form = None;
            if let FormEvent::Done(c) = ev {
                cx.emit(SettingsEvent::Backup(BackupAction::FarSet(Some(c.clone()))));
            }
            cx.notify();
        })
        .detach();
        self.far_form = Some(form);
        self.far_stop = false;
        cx.notify();
    }

    pub(crate) fn far_section(&self, b: &BackupPane, t: &Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        // A browser reaches neither a folder nor a server that does not expect it.
        if cfg!(target_arch = "wasm32") {
            return None;
        }
        let set_up = |id: &'static str, label: String| Button::new(id, label).sm().on_click(cx.listener(|this: &mut Self, _, window, cx| this.open_far_form(window, cx)));
        let mut g = SettingsGroup::new();
        let mut rows = None;
        match &b.far {
            None => {
                let mut row = SettingsRow::new(tr!("data-backup-far-set")).description(tr!("data-backup-far-set-detail"));
                row = match &self.far_form {
                    Some(f) => row.below(f.clone()),
                    None => row.control(set_up("set-bk-far", tr!("data-backup-far-set-btn"))),
                };
                g = g.row(row);
            }
            Some(f) => {
                let mut row = SettingsRow::new(f.config.label());
                if let Config::Dav { user, .. } = &f.config {
                    row = row.description(user.clone());
                }
                row = if let Some(form) = &self.far_form {
                    row.below(form.clone())
                } else if self.far_stop {
                    row.below(crate::ask::ask_row(
                        "set-bk-far-ask",
                        tr!("data-backup-far-stop-ask"),
                        tr!("data-backup-far-stop-detail"),
                        Button::new("set-bk-far-keep", tr!("common-cancel")).sm().ghost().on_click(cx.listener(|this, _, _, cx| {
                            this.far_stop = false;
                            cx.notify();
                        })),
                        Button::new("set-bk-far-gone", tr!("data-backup-far-stop")).sm().danger().on_click(cx.listener(|this, _, _, cx| {
                            this.far_stop = false;
                            cx.emit(SettingsEvent::Backup(BackupAction::FarSet(None)));
                        })),
                        false,
                        t,
                    ))
                } else {
                    row.control(
                        div().flex().gap(t.space_2).child(set_up("set-bk-far-change", tr!("data-backup-change"))).child(Button::new("set-bk-far-stop", tr!("data-backup-far-stop")).sm().ghost().on_click(cx.listener(
                            |this, _, _, cx| {
                                this.far_stop = true;
                                cx.notify();
                            },
                        ))),
                    )
                };
                g = g.row(row);
                let what = if b.encrypted { tr!("data-backup-far-sealed") } else { tr!("data-backup-far-plain") };
                let on = Switch::new("set-bk-far-on", b.prefs.far).on_change(Self::bind(cx, |_: &mut Self, v: bool, cx| cx.emit(SettingsEvent::Backup(BackupAction::FarOn(v)))));
                g = g.row(SettingsRow::new(tr!("data-backup-far-on")).badge(crate::notebook_prefs::chip()).description(what).control(on));

                let said = match (f.running, b.prefs.far_last) {
                    (Some(p), _) => tr!("data-backup-far-sending", pct = (p * 100.).round() as i64),
                    (None, Some((ms, _))) => tr!("data-backup-far-last", date = backups::date_time_label(ms, b.offset_ms).as_str()),
                    (None, None) => tr!("data-backup-far-none"),
                };
                let mut now = SettingsRow::new(tr!("data-backup-far-now")).description(said);
                now = match f.running {
                    Some(p) => now
                        .control(Button::new("set-bk-far-cancel", tr!("common-cancel")).sm().on_click(Self::emit_backup(cx, BackupAction::FarCancel)))
                        .below(fade_in(div().w_full().pt(t.space_2).child(ProgressBar::new(p).animated("set-bk-far-bar")), replay_id("set-bk-far-run", 1), t)),
                    None => now.control(Button::new("set-bk-far-now", tr!("data-backup-far-now-btn")).sm().outline().icon(IconName::Upload).disabled(f.busy || b.meeting_busy).on_click(Self::emit_backup(cx, BackupAction::FarNow))),
                };
                if let (Some(e), None) = (&f.error, f.running) {
                    now = now.below(fade_in(div().pt(t.space_1).text_size(t.text_sm).text_color(t.danger).child(e.clone()), "set-bk-far-err", t));
                }
                g = g.row(now);
                rows = self.far_rows(b, f.rows.as_deref().unwrap_or_default(), t, cx);
            }
        }
        let el = div().w_full().flex().flex_col().gap(t.space_6).child(SettingsSection::new(tr!("data-backup-far-section")).child(g)).children(rows);
        Some(el.into_any_element())
    }

    /// Those of this notebook, and those of the others when asked for.
    fn far_rows(&self, b: &BackupPane, all: &[FarBackup], t: &Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (mine, others): (Vec<&FarBackup>, Vec<&FarBackup>) = all.iter().partition(|x| x.manifest.notebook_id == b.notebook_id);
        if all.is_empty() {
            return None;
        }
        let mut g = SettingsGroup::new();
        let row = |i: usize, x: &FarBackup, named: bool| {
            let m = &x.manifest;
            let when = backups::date_time_label(m.created_ms, b.offset_ms);
            let mut facts = vec![size_label(m.total_bytes())];
            if m.encrypted {
                facts.push(tr!("data-backup-encrypted-tag"));
            }
            if named {
                facts.insert(0, when.clone());
            }
            let title = if named { m.notebook_name.clone() } else { when };
            SettingsRow::new(title).description(facts.join(" · ")).control(Button::new(("set-bk-far-restore", i), tr!("data-backup-restore")).sm().on_click(Self::emit_backup(cx, BackupAction::FarRestore(x.clone()))))
        };
        for (i, x) in mine.iter().enumerate() {
            g = g.row(row(i, x, false));
        }
        if self.far_others {
            for (i, x) in others.iter().enumerate() {
                g = g.row(div().w_full().child(fade_in(div().w_full().child(row(1000 + i, x, true)), SharedString::from(format!("far-other-{}", x.manifest.notebook_id)), t)));
            }
        }
        if !others.is_empty() {
            let label = if self.far_others { tr!("data-backup-far-others-hide") } else { tr!("data-backup-far-others", count = others.len() as i64) };
            g = g.row(div().px(t.space_4).py(px(6.)).child(Button::new("set-bk-far-others", label).sm().ghost().on_click(cx.listener(|this, _, _, cx| {
                this.far_others = !this.far_others;
                cx.notify();
            }))));
        }
        Some(SettingsSection::new(tr!("data-backup-far-here")).child(fade_in(div().w_full().child(g), replay_id("set-bk-far-list", all.len()), t)).into_any_element())
    }
}
