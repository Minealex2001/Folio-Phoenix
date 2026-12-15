//! The create-notebook flow, and the first use of this installation built around it.
//!
//! Three modes share the same frame (side stepper and stage) and the same notebook steps:
//! - **Nueva libreta** (`Mode::NewNotebook`): name and icon, protection, password, recovery key,
//!   done, with «Nueva | Importar» above the first step.
//! - **Primer uso** (`Mode::FirstRun`): a welcome screen, the same notebook steps, then «Hazlo
//!   tuyo», «En tu equipo» and «Extras», and the hand-off into Folio (no «Lista» screen). Every
//!   step is written to the first-run mark (`prefs::FirstRunMark`) so closing mid-way resumes.
//! - **Volver a ver la bienvenida** (`Mode::Replay`): only the three settings screens.
//!
//! The notebook is created on the background executor as soon as the password is accepted (or at
//! the protection step for a plain one), so the recovery key shown is real. Going back is not
//! possible after that point. «Ahora no» at the key step asks first (what is lost, plainly) and then
//! removes the key. The recovery key lives in a zeroizing buffer that is wiped when the flow ends.
//! The welcome, import, resume and settings screens are drawn in `first_run_ui.rs`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use folio_ui::Appearance;
use folio_ui::forms::{CheckRow, RadioCard, Segmented, StepState, Stepper, StepperItem, StrengthMeter};
use folio_ui::motion::{Edge, Presence, fade_in, leave, replay_id, slide_in};
use folio_ui::overlays::{Dialog, DialogButton, DialogButtonKind};
use folio_ui::prelude::*;
use folio_ui::primitives::{Button, ControlSize};
use folio_ui::surfaces::CalloutTone;
use folio_ui::tokens;
use gpui::prelude::*;
use gpui::{AnimationExt, AnyElement, Context, Entity, EventEmitter, FontWeight, Render, SharedString, Subscription, Task, Window, div, px};
use zeroize::Zeroizing;

use crate::backups::BackupPrefs;
use crate::field::{FieldEvent, TextField};
use crate::first_run::{OldVault, Resume};
use crate::keys;
use crate::nbmeta;
use crate::notebooks::{self, NotebookInfo};
use crate::opener;
use crate::prefs::{FirstRunMark, Settings};
use crate::recovery_ui;
use crate::strength::{requirements, strength};

/// What the flow tells the app.
pub enum OnboardingEvent {
    /// The flow is gone (cancelled, or after opening).
    Closed,
    /// Open this notebook (by id): the user pressed "Abrir libreta".
    Open(String),
    /// «Copia de seguridad»: pick a backup file (the restore dialog shows over this flow).
    RestoreBackup,
    /// «Papelera de libretas».
    NotebookTrash,
    /// «Markdown, Obsidian o Notion»: the import dialog, making a new notebook.
    Import,
    /// «Folio anterior»: the guided migration (the import dialog: list, password, progress, summary)
    /// over the notebooks in `dirs`, with `select` (a notebook folder) already chosen. Each old
    /// notebook, encrypted or not, becomes a new notebook; the old one is only read.
    ImportOld { dirs: Vec<PathBuf>, select: Option<PathBuf> },
    /// First use and replay: the preferences changed (look, tray, the first-run mark). Applied at once.
    Settings(Settings),
    /// «Abrir Folio al iniciar…» (the app writes it and answers with `set_autostart`).
    Autostart(bool),
    /// The backup settings of the notebook were written (the app reloads them if it is open).
    BackupChanged,
    /// The first use is finished: enter Folio with this notebook.
    Enter(String),
}

/// Which of the three flows this is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    FirstRun,
    NewNotebook,
    Replay,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Step {
    Welcome,
    Resume,
    Import,
    Name,
    Protection,
    Password,
    Key,
    Done,
    Look,
    Device,
    Extras,
}

impl Step {
    pub(crate) fn number(self) -> usize {
        match self {
            Step::Welcome | Step::Resume => 0,
            Step::Import | Step::Name => 1,
            Step::Protection => 2,
            Step::Password => 3,
            Step::Key => 4,
            Step::Done => 5,
            Step::Look => 6,
            Step::Device => 7,
            Step::Extras => 8,
        }
    }

    /// The name written in the first-run mark.
    pub(crate) fn key(self) -> &'static str {
        match self {
            Step::Welcome | Step::Resume => "welcome",
            Step::Import => "import",
            Step::Name => "name",
            Step::Protection => "protection",
            Step::Password => "password",
            Step::Key => "key",
            Step::Done => "done",
            Step::Look => "look",
            Step::Device => "device",
            Step::Extras => "extras",
        }
    }

    fn from_key(k: &str) -> Option<Self> {
        [Step::Name, Step::Protection, Step::Password, Step::Key, Step::Look, Step::Device, Step::Extras].into_iter().find(|s| s.key() == k)
    }
}

/// The steps of the side stepper for this flow.
pub(crate) fn path(mode: Mode, encrypted: bool, imported: bool) -> &'static [Step] {
    match (mode, encrypted, imported) {
        (Mode::NewNotebook, true, _) => &[Step::Name, Step::Protection, Step::Password, Step::Key, Step::Done],
        (Mode::NewNotebook, false, _) => &[Step::Name, Step::Protection, Step::Done],
        (Mode::FirstRun, _, true) => &[Step::Import, Step::Look, Step::Device, Step::Extras],
        (Mode::FirstRun, true, false) => &[Step::Name, Step::Protection, Step::Password, Step::Key, Step::Look, Step::Device, Step::Extras],
        (Mode::FirstRun, false, false) => &[Step::Name, Step::Protection, Step::Look, Step::Device, Step::Extras],
        (Mode::Replay, ..) => &[Step::Look, Step::Device, Step::Extras],
    }
}

/// "Paso 2 de 4" for `step` on this path (None on the «Lista» screen and off the path).
pub fn step_counter(mode: Mode, encrypted: bool, imported: bool, step: Step) -> Option<(usize, usize)> {
    let p = path(mode, encrypted, imported);
    let total = p.iter().filter(|s| **s != Step::Done).count();
    let idx = p.iter().position(|s| *s == step)?;
    (step != Step::Done).then_some((idx + 1, total))
}

pub(crate) fn icon_for(key: &str) -> IconName {
    match key {
        "book-open" => IconName::BookOpen,
        "folder" => IconName::Folder,
        "star" => IconName::Star,
        "rocket" => IconName::Rocket,
        "feather" => IconName::Feather,
        "sparkles" => IconName::Sparkles,
        "target" => IconName::Target,
        "zap" => IconName::Zap,
        "layers" => IconName::Layers,
        "house" => IconName::House,
        "file-text" => IconName::FileText,
        _ => IconName::Leaf,
    }
}

/// The create-notebook screen (and the first use around it).
pub struct Onboarding {
    pub(crate) mode: Mode,
    can_cancel: bool,
    pub(crate) data_dir: PathBuf,
    pub(crate) step: Step,
    /// Step being left (for its exit animation) and when that animation ends.
    leaving: Option<(Step, Instant)>,
    forward: bool,
    pub(crate) epoch: usize,
    presence: Presence,
    /// The whole flow leaves into Folio (shrink and fade) instead of a plain fade.
    handoff: bool,
    name: Entity<TextField>,
    pw1: Entity<TextField>,
    pw2: Entity<TextField>,
    /// Resume at the key step: the password, to make a new key.
    pub(crate) resume_pw: Entity<TextField>,
    pub(crate) icon: &'static str,
    pub(crate) encrypted: bool,
    pub(crate) busy: bool,
    pub(crate) error: Option<SharedString>,
    pub(crate) created: Option<NotebookInfo>,
    key: Option<Zeroizing<String>>,
    created_ms: i64,
    key_saved: bool,
    skipped_key: bool,
    copied: bool,
    note: Option<SharedString>,
    focus_request: Option<u8>,
    pub(crate) task: Option<Task<()>>,
    _subs: Vec<Subscription>,
    /// «Ahora no» at the key step: the warning that says what is lost.
    confirm_skip: Presence,
    /// «Nueva libreta»: the «Importar» side of the selector is shown.
    pub(crate) import_tab: bool,
    /// The first use went through «Traer lo que ya tengo» and a notebook came from it.
    pub(crate) imported: bool,
    pub(crate) resume: Option<Resume>,
    pub(crate) old_vaults: Vec<OldVault>,
    /// The preferences as they are now (the flow edits a copy and sends it back).
    pub(crate) settings: Settings,
    pub(crate) system: Appearance,
    pub(crate) autostart: bool,
    /// Backup settings of the notebook (En tu equipo).
    pub(crate) bk: Option<BackupPrefs>,
    /// What a settings screen had when it was entered («Dejar como está» puts it back).
    pub(crate) snapshot: Option<(Settings, bool, Option<BackupPrefs>)>,
    /// «Más tarde» on the Reuniones card.
    pub(crate) meetings_later: bool,
    /// Stops the queued speaker-model download when the model download is cancelled.
    pub(crate) dl_cancel: Arc<AtomicBool>,
    pub(crate) narrow: bool,
    pub(crate) repaint: Option<Task<()>>,
}

impl EventEmitter<OnboardingEvent> for Onboarding {}

impl Onboarding {
    /// The flow. `can_cancel`: «Cancelar» is offered (there is something to go back to).
    pub fn new(mode: Mode, can_cancel: bool, data_dir: PathBuf, settings: Settings, autostart: bool, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| TextField::plain("onb-name", "Nombre de la libreta", cx).max_chars(40));
        name.update(cx, |f, cx| f.set_value("Libreta personal", cx));
        let pw1 = cx.new(|cx| TextField::secret("onb-pw1", "Al menos 10 caracteres", cx));
        let pw2 = cx.new(|cx| TextField::secret("onb-pw2", "", cx));
        let resume_pw = cx.new(|cx| TextField::secret("onb-rpw", "Tu contraseña", cx));
        let mut subs = Vec::new();
        for f in [&name, &pw1, &pw2] {
            subs.push(cx.subscribe(f, move |this, _, ev: &FieldEvent, cx| match ev {
                FieldEvent::Submit => this.next(cx),
                FieldEvent::Changed => cx.notify(),
                // Esc goes one step back and never leaves the flow.
                FieldEvent::Escape => this.back(cx),
            }));
        }
        subs.push(cx.subscribe(&resume_pw, |_, _, _ev: &FieldEvent, cx| cx.notify()));
        if crate::meeting_models::dir().is_none() {
            crate::meeting_models::init(&data_dir);
        }
        if let Some(exe) = crate::engine_worker::worker_exe() {
            crate::engine_worker::probe_status(exe);
        }
        let mut presence = Presence::new(false);
        let hold = tokens(cx).motion_base;
        presence.set(true, hold, cx);
        let step = match mode {
            Mode::FirstRun => Step::Welcome,
            Mode::NewNotebook => Step::Name,
            Mode::Replay => Step::Look,
        };
        let mut me = Self {
            mode,
            can_cancel,
            data_dir,
            step,
            leaving: None,
            forward: true,
            epoch: 0,
            presence,
            handoff: false,
            name,
            pw1,
            pw2,
            resume_pw,
            icon: nbmeta::DEFAULT_ICON,
            encrypted: true,
            busy: false,
            error: None,
            created: None,
            key: None,
            created_ms: 0,
            key_saved: false,
            skipped_key: false,
            copied: false,
            note: None,
            focus_request: (step == Step::Name).then_some(0),
            task: None,
            _subs: subs,
            confirm_skip: Presence::new(false),
            import_tab: false,
            imported: false,
            resume: None,
            old_vaults: Vec::new(),
            settings,
            system: Appearance::Dark,
            autostart,
            bk: None,
            snapshot: None,
            meetings_later: false,
            dl_cancel: Arc::new(AtomicBool::new(false)),
            narrow: false,
            repaint: None,
        };
        if mode != Mode::Replay {
            me.load_old_vaults(cx);
        }
        if mode == Mode::Replay {
            me.take_snapshot();
        }
        me
    }

    /// «Volver a ver la bienvenida»: the settings screens for the open notebook (None: no backups part).
    pub fn for_notebook(&mut self, info: Option<NotebookInfo>) {
        self.bk = info.as_ref().map(|i| BackupPrefs::load(&i.dir));
        self.encrypted = info.as_ref().is_some_and(|i| keys::is_encrypted(&i.db));
        self.created = info;
        self.take_snapshot();
    }

    /// Resume an unfinished first use from its mark.
    pub fn resume_from(&mut self, mark: &FirstRunMark, resume: Option<Resume>, cx: &mut Context<Self>) {
        let name = if mark.name.trim().is_empty() { "Libreta personal" } else { mark.name.as_str() };
        self.name.update(cx, |f, cx| f.set_value(name, cx));
        self.icon = nbmeta::ICONS.into_iter().find(|k| *k == mark.icon).unwrap_or(nbmeta::DEFAULT_ICON);
        self.encrypted = mark.encrypted;
        self.created = mark.notebook.as_deref().and_then(|id| notebooks::list(&self.data_dir).into_iter().find(|n| n.id == id));
        self.bk = self.created.as_ref().map(|i| BackupPrefs::load(&i.dir));
        self.resume = resume;
        self.settings.first_run = Some(mark.clone());
        if resume.is_some() {
            self.step = Step::Resume;
            self.focus_request = (resume == Some(Resume::AtKey)).then_some(3);
        }
        cx.notify();
    }

    /// A notebook came from an import or a restore made from this flow (first use): go on with the
    /// settings screens.
    pub fn notebook_ready(&mut self, info: NotebookInfo, cx: &mut Context<Self>) {
        if self.created.is_some() {
            return;
        }
        self.imported = true;
        self.busy = false;
        self.encrypted = keys::is_encrypted(&info.db);
        self.bk = Some(BackupPrefs::load(&info.dir));
        self.created = Some(info);
        self.go(Step::Look, cx);
    }

    /// Something failed outside the flow while it is shown (an import that opens a notebook).
    pub fn show_error(&mut self, e: String, cx: &mut Context<Self>) {
        self.busy = false;
        self.error = Some(e.into());
        cx.notify();
    }

    pub fn set_autostart(&mut self, on: bool, cx: &mut Context<Self>) {
        self.autostart = on;
        cx.notify();
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// On screen and not leaving.
    pub fn is_live(&self) -> bool {
        self.presence.is_open()
    }

    fn load_old_vaults(&mut self, cx: &mut Context<Self>) {
        let t = cx.spawn(async move |this, cx| {
            let found = cx.background_spawn(async move { crate::first_run::old_vaults() }).await;
            this.update(cx, |this, cx| {
                this.old_vaults = found;
                cx.notify();
            })
            .ok();
        });
        t.detach();
    }

    pub(crate) fn name_text(&self, cx: &gpui::App) -> String {
        let n = self.name.read(cx).value().trim().to_string();
        if n.is_empty() { "Libreta sin nombre".to_string() } else { n }
    }

    fn valid(&self, cx: &Context<Self>) -> bool {
        match self.step {
            Step::Name => !self.name.read(cx).value().trim().is_empty(),
            Step::Password => requirements(self.pw1.read(cx).value(), self.pw2.read(cx).value()).ok(),
            Step::Key => self.key_saved,
            _ => true,
        }
    }

    /// The preferences changed: apply them (the app writes the file).
    pub(crate) fn push_settings(&mut self, cx: &mut Context<Self>) {
        cx.emit(OnboardingEvent::Settings(self.settings.clone()));
        cx.notify();
    }

    /// Write where the first use is (never the password).
    fn save_mark(&mut self, cx: &mut Context<Self>) {
        if self.mode != Mode::FirstRun {
            return;
        }
        let prev_done = self.settings.first_run.as_ref().is_some_and(|m| m.done);
        let step = if self.step == Step::Resume { self.settings.first_run.as_ref().map(|m| m.step.clone()).unwrap_or_default() } else { self.step.key().to_string() };
        self.settings.first_run = Some(FirstRunMark {
            done: prev_done,
            step,
            notebook: self.created.as_ref().map(|i| i.id.clone()),
            name: self.name.read(cx).value().trim().to_string(),
            icon: self.icon.to_string(),
            encrypted: self.encrypted,
            at_ms: keys::now_ms(),
        });
        self.push_settings(cx);
    }

    fn take_snapshot(&mut self) {
        self.snapshot = Some((self.settings.clone(), self.autostart, self.bk.clone()));
    }

    pub(crate) fn go(&mut self, to: Step, cx: &mut Context<Self>) {
        let t = tokens(cx).clone();
        self.forward = to.number() >= self.step.number();
        let hold = if t.reduce_motion { t.motion_fast } else { Duration::from_millis(160) };
        self.leaving = Some((self.step, Instant::now() + hold));
        self.step = to;
        self.epoch += 1;
        self.error = None;
        self.focus_request = Some(match to {
            Step::Name => 0,
            Step::Password => 1,
            _ => 9,
        });
        if matches!(to, Step::Look | Step::Device | Step::Extras) {
            self.take_snapshot();
        }
        self.save_mark(cx);
        self.task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(hold + Duration::from_millis(30)).await;
            this.update(cx, |this, cx| {
                this.leaving = None;
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    pub(crate) fn next(&mut self, cx: &mut Context<Self>) {
        if self.busy || !self.valid(cx) || self.leaving.is_some() {
            return;
        }
        match self.step {
            Step::Name => self.go(Step::Protection, cx),
            Step::Protection if !self.encrypted => self.create(None, cx),
            Step::Protection => self.go(Step::Password, cx),
            Step::Password => {
                let pw = Zeroizing::new(self.pw1.read(cx).value().to_string());
                self.create(Some(pw), cx);
            }
            Step::Key => self.finish_key(cx),
            Step::Look => self.go(Step::Device, cx),
            Step::Device => self.go(Step::Extras, cx),
            Step::Extras => self.finish(cx),
            Step::Welcome | Step::Resume | Step::Import | Step::Done => {}
        }
    }

    pub(crate) fn back(&mut self, cx: &mut Context<Self>) {
        if self.busy || self.leaving.is_some() {
            return;
        }
        if self.mode == Mode::FirstRun && matches!(self.step, Step::Name | Step::Import) && self.created.is_none() {
            self.go(Step::Welcome, cx);
            return;
        }
        let p = path(self.mode, self.encrypted, self.imported);
        let Some(i) = p.iter().position(|s| *s == self.step).filter(|i| *i > 0) else { return };
        let prev = p[i - 1];
        // Nothing before the notebook can be changed once it exists.
        if self.created.is_some() && prev.number() < Step::Look.number() {
            return;
        }
        self.go(prev, cx);
    }

    /// «Dejar como está»: put back what this screen changed, then go on.
    pub(crate) fn leave_as_is(&mut self, cx: &mut Context<Self>) {
        if let Some((s, auto, bk)) = self.snapshot.clone() {
            let mark = self.settings.first_run.clone();
            self.settings = Settings { first_run: mark, ..s };
            self.push_settings(cx);
            if auto != self.autostart {
                cx.emit(OnboardingEvent::Autostart(auto));
            }
            if bk != self.bk {
                self.bk = bk;
                self.write_backup_prefs(cx);
            }
        }
        self.next(cx);
    }

    pub(crate) fn write_backup_prefs(&mut self, cx: &mut Context<Self>) {
        let (Some(p), Some(info)) = (self.bk.as_ref(), self.created.as_ref()) else { return };
        if let Err(e) = p.save(&info.dir) {
            self.error = Some(format!("No se pudieron guardar las copias: {e}").into());
        }
        cx.emit(OnboardingEvent::BackupChanged);
        cx.notify();
    }

    /// Make the notebook on the background executor.
    fn create(&mut self, password: Option<Zeroizing<String>>, cx: &mut Context<Self>) {
        self.busy = true;
        self.error = None;
        let (data, name, icon) = (self.data_dir.clone(), self.name_text(cx), self.icon);
        let encrypted = password.is_some();
        let starter = self.mode == Mode::FirstRun;
        self.task = Some(cx.spawn(async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    let c = opener::create_notebook(&data, &name, icon, password.as_ref().map(|p| p.as_str()), true)?;
                    // The first use opens on «Empieza aquí» (B keeps the empty first page of always).
                    if starter && let Err(e) = crate::first_week::seed(&c.info.db, encrypted) {
                        crate::diag::warn("libreta: no se pudo escribir la página «Empieza aquí»", &[("error", crate::diag::err(&e))]);
                    }
                    anyhow::Ok((c.info, c.recovery.map(|k| k.to_text())))
                })
                .await;
            this.update(cx, |this, cx| {
                this.busy = false;
                match res {
                    Ok((info, key)) => {
                        this.bk = Some(BackupPrefs::load(&info.dir));
                        this.created = Some(info);
                        this.created_ms = keys::now_ms();
                        for f in [&this.pw1, &this.pw2] {
                            f.update(cx, |f, cx| f.clear(cx));
                        }
                        if encrypted {
                            this.key = key;
                            this.go(Step::Key, cx);
                        } else if this.mode == Mode::FirstRun {
                            this.go(Step::Look, cx);
                        } else {
                            this.go(Step::Done, cx);
                        }
                    }
                    Err(e) => this.error = Some(format!("No se pudo crear la libreta: {e:#}").into()),
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    /// "Continuar"/"Terminar" with the key saved: the key is wiped from memory.
    fn finish_key(&mut self, cx: &mut Context<Self>) {
        self.key = None;
        let to = if self.mode == Mode::FirstRun { Step::Look } else { Step::Done };
        self.go(to, cx);
    }

    fn ask_skip_key(&mut self, cx: &mut Context<Self>) {
        let hold = tokens(cx).motion_base;
        self.confirm_skip.set(true, hold, cx);
    }

    fn cancel_skip(&mut self, cx: &mut Context<Self>) {
        let hold = tokens(cx).motion_base;
        self.confirm_skip.set(false, hold, cx);
    }

    /// Confirmed «Seguir sin clave»: remove the key (resuming: unlock with the password first).
    fn skip_key(&mut self, cx: &mut Context<Self>) {
        self.cancel_skip(cx);
        let Some(info) = self.created.clone() else { return };
        let pw = (self.step == Step::Resume).then(|| Zeroizing::new(self.resume_pw.read(cx).value().to_string()));
        self.busy = true;
        self.task = Some(cx.spawn(async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    if let Some(pw) = pw {
                        keys::unlock_with_password(&info.db, &pw)?;
                    }
                    keys::drop_recovery_key(&info.db)
                })
                .await;
            this.update(cx, |this, cx| {
                this.busy = false;
                match res {
                    Ok(_) => {
                        this.skipped_key = true;
                        this.key = None;
                        this.resume_pw.update(cx, |f, cx| f.clear(cx));
                        let to = if this.mode == Mode::FirstRun { Step::Look } else { Step::Done };
                        this.go(to, cx);
                    }
                    Err(e) => this.error = Some(pw_error("No se pudo quitar la clave", &e).into()),
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    /// Resuming at the key: unlock with the password and make a new key (the old one stops working).
    pub(crate) fn new_key(&mut self, cx: &mut Context<Self>) {
        let Some(info) = self.created.clone() else { return };
        let pw = Zeroizing::new(self.resume_pw.read(cx).value().to_string());
        if pw.is_empty() {
            return;
        }
        self.busy = true;
        self.error = None;
        self.task = Some(cx.spawn(async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    keys::unlock_with_password(&info.db, &pw)?;
                    keys::new_recovery_key(&info.db, &pw).map(|k| k.to_text())
                })
                .await;
            this.update(cx, |this, cx| {
                this.busy = false;
                match res {
                    Ok(k) => {
                        this.key = Some(k);
                        this.created_ms = keys::now_ms();
                        this.key_saved = false;
                        this.resume_pw.update(cx, |f, cx| f.clear(cx));
                        this.go(Step::Key, cx);
                    }
                    Err(e) => {
                        this.resume_pw.update(cx, |f, cx| f.fail(cx));
                        this.focus_request = Some(3);
                        this.error = Some(pw_error("No se pudo crear la clave", &e).into());
                    }
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    /// «Empezar de cero» (nothing was created yet).
    pub(crate) fn start_over(&mut self, cx: &mut Context<Self>) {
        self.resume = None;
        self.name.update(cx, |f, cx| f.set_value("Libreta personal", cx));
        self.icon = nbmeta::DEFAULT_ICON;
        self.encrypted = true;
        self.go(Step::Welcome, cx);
    }

    /// «Continuar» on the resume screen.
    pub(crate) fn continue_resume(&mut self, cx: &mut Context<Self>) {
        let saved = self.settings.first_run.as_ref().and_then(|m| Step::from_key(&m.step));
        let to = match self.resume {
            Some(Resume::BeforeNotebook) => match saved {
                Some(s @ (Step::Protection | Step::Password)) => s,
                _ => Step::Name,
            },
            _ => match saved {
                Some(s @ (Step::Look | Step::Device | Step::Extras)) => s,
                _ => Step::Look,
            },
        };
        self.resume = None;
        self.go(to, cx);
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.key = None;
        for f in [&self.pw1, &self.pw2, &self.resume_pw] {
            f.update(cx, |f, cx| f.clear(cx));
        }
        let t = tokens(cx).clone();
        let hold = if self.handoff { t.motion_slow } else { t.motion_base };
        self.presence.set(false, hold, cx);
        self.task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(hold + Duration::from_millis(40)).await;
            this.update(cx, |_, cx| cx.emit(OnboardingEvent::Closed)).ok();
        }));
    }

    /// The end of the first use («Entrar en Folio», «Entrar ya»), or of the replay («Listo»).
    pub(crate) fn finish(&mut self, cx: &mut Context<Self>) {
        if self.mode == Mode::Replay {
            self.close(cx);
            return;
        }
        let Some(id) = self.created.as_ref().map(|i| i.id.clone()) else { return };
        if let Some(m) = self.settings.first_run.as_mut() {
            m.done = true;
            m.step = "done".into();
        }
        self.push_settings(cx);
        self.handoff = true;
        cx.emit(OnboardingEvent::Enter(id));
        self.close(cx);
    }

    fn open_created(&mut self, cx: &mut Context<Self>) {
        if let Some(info) = self.created.clone() {
            cx.emit(OnboardingEvent::Open(info.id));
            self.close(cx);
        }
    }

    // -- rendering of each step ------------------------------------------------------------------

    pub(crate) fn heading(&self, t: &folio_ui::Tokens, title: &str, sub: &str) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap(t.space_2)
            .child(
                div()
                    .font_family(t.title_family())
                    .text_size(px(28.))
                    .line_height(gpui::relative(t.line_tight))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.text_strong)
                    .child(title.to_string()),
            )
            .child(div().text_size(t.text_xl).line_height(gpui::relative(t.line_relaxed)).text_color(t.text_muted).child(sub.to_string()))
            .into_any_element()
    }

    fn step_body(&mut self, step: Step, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let label = |s: &'static str| div().text_size(t.text_sm).font_weight(FontWeight::MEDIUM).text_color(t.text_secondary).child(s);
        let error = self.error.clone().map(|e| {
            div()
                .flex()
                .items_center()
                .gap(t.space_1_5)
                .text_size(t.text_sm)
                .text_color(t.danger_text)
                .child(Icon::new(IconName::CircleAlert).size(t.icon_sm).color(t.danger))
                .child(e)
        });
        let mut col = div().flex().flex_col().gap(t.space_5).w_full().max_w(px(if step.number() >= Step::Look.number() { 760. } else { 540. }));
        // «Nueva | Importar» over the first step of «Nueva libreta».
        if self.mode == Mode::NewNotebook && step == Step::Name && self.created.is_none() {
            let me = cx.entity();
            col = col.child(
                Segmented::new("onb-newimp", vec![("Nueva".into(), Some(IconName::Plus)), ("Importar".into(), Some(IconName::Download))], usize::from(self.import_tab))
                    .on_select(move |i, _, app| {
                        me.update(app, |this, cx| {
                            this.import_tab = i == 1;
                            this.epoch += 1;
                            cx.notify();
                        })
                    }),
            );
            if self.import_tab {
                col = col.child(self.import_body(t, cx));
                if let Some(e) = error {
                    col = col.child(e);
                }
                return col.into_any_element();
            }
        }
        match step {
            Step::Welcome | Step::Resume | Step::Import | Step::Look | Step::Device | Step::Extras => {
                col = col.child(match step {
                    Step::Welcome => self.welcome_body(t, cx),
                    Step::Resume => self.resume_body(t, cx),
                    Step::Import => self.import_body(t, cx),
                    Step::Look => self.look_body(t, cx),
                    Step::Device => self.device_body(t, cx),
                    _ => self.extras_body(t, cx),
                });
            }
            Step::Name => {
                let mut grid = div().flex().flex_wrap().gap(t.space_2).max_w(px(330.));
                for key in nbmeta::ICONS {
                    let on = key == self.icon;
                    grid = grid.child(
                        div()
                            .id(SharedString::from(format!("onb-icon-{key}")))
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(44.))
                            .rounded(t.radius_md)
                            .border_1()
                            .border_color(if on { t.accent } else { t.border })
                            .bg(if on { t.accent_soft } else { t.surface })
                            .cursor_pointer()
                            .hover(|s| s.bg(t.surface_hover))
                            .child(Icon::new(icon_for(key)).size(t.icon_lg).color(if on { t.accent_text } else { t.text_muted }))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.icon = key;
                                cx.notify();
                            })),
                    );
                }
                let preview_name = self.name_text(cx);
                col = col
                    .child(self.heading(t, "Ponle nombre a tu libreta", "Una libreta es una colección independiente de páginas. Puedes tener tantas como quieras."))
                    .child(div().flex().flex_col().gap(t.space_2).child(label("Nombre")).child(self.name.clone()))
                    .child(div().flex().flex_col().gap(t.space_2).child(label("Icono")).child(grid))
                    .child(
                        div().flex().flex_col().gap(t.space_2).child(label("Así se verá en el selector")).child(
                            div()
                                .flex()
                                .items_center()
                                .gap(t.space_2_5)
                                .w(px(230.))
                                .h(t.control_lg)
                                .px(t.space_2_5)
                                .rounded(t.radius_md)
                                .border_1()
                                .border_color(t.border)
                                .bg(t.surface)
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .size(px(20.))
                                        .rounded(t.radius_xs)
                                        .bg(t.accent_soft)
                                        .child(Icon::new(icon_for(self.icon)).size(t.icon_xs).color(t.accent_text)),
                                )
                                .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_color(t.text_strong).child(preview_name))
                                .child(Icon::new(IconName::ChevronDown).size(t.icon_sm).color(t.text_faint)),
                        ),
                    );
            }
            Step::Protection => {
                col = col
                    .child(self.heading(t, "¿Cómo quieres protegerla?", "Puedes cifrar esta libreta o dejarla como un archivo normal. Es decisión tuya, libreta a libreta."))
                    .child(
                        RadioCard::new(
                            "onb-enc",
                            IconName::Lock,
                            "Cifrada con contraseña",
                            "Todo lo que escribas, adjuntos incluidos, se guarda ilegible en tu disco y solo se abre con tu contraseña.",
                            self.encrypted,
                        )
                        .chip("Recomendada")
                        .on_select(cx.listener(|this, _, _, cx| {
                            this.encrypted = true;
                            this.save_mark(cx);
                        })),
                    )
                    .child(
                        RadioCard::new(
                            "onb-plain",
                            IconName::FileText,
                            "Sin cifrar",
                            "Se abre al instante, pero cualquiera con acceso a tu equipo, o a una copia de su carpeta, puede leerla.",
                            !self.encrypted,
                        )
                        .on_select(cx.listener(|this, _, _, cx| {
                            this.encrypted = false;
                            this.save_mark(cx);
                        })),
                    );
                if !self.encrypted {
                    col = col.child(fade_in(
                        Callout::new().tone(CalloutTone::Warning).icon(IconName::TriangleAlert).text(
                            "Sin contraseña no hay pantalla de bloqueo ni clave de recuperación. Podrás cifrarla más adelante desde Ajustes.",
                        ),
                        "onb-plain-warn",
                        t,
                    ));
                }
            }
            Step::Password => {
                let (p1, p2) = (Zeroizing::new(self.pw1.read(cx).value().to_string()), Zeroizing::new(self.pw2.read(cx).value().to_string()));
                let s = strength(&p1);
                let req = requirements(&p1, &p2);
                let mut reqs = div().flex().flex_col().gap(t.space_1_5);
                for (ok, text) in [
                    (req.long_enough, "10 caracteres como mínimo"),
                    (req.good_enough, "Nivel «Buena» o superior"),
                    (req.matches, "Las dos contraseñas coinciden"),
                ] {
                    reqs = reqs.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.space_2)
                            .text_size(t.text_sm)
                            .text_color(if ok { t.text } else { t.text_faint })
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .size(px(16.))
                                    .rounded(t.radius_full)
                                    .bg(if ok { t.accent } else { t.chip })
                                    .child(Icon::new(IconName::Check).size(px(10.)).color(if ok { t.on_accent } else { t.text_faint })),
                            )
                            .child(text),
                    );
                }
                col = col
                    .child(self.heading(t, "Elige una contraseña", "Con ella se abrirá la libreta cada vez que Folio se bloquee. Una frase larga es mejor que una palabra rara."))
                    .child(div().flex().flex_col().gap(t.space_2).child(label("Contraseña")).child(self.pw1.clone()))
                    .child(StrengthMeter::new("onb-meter", s.level(), s.label()))
                    .child(div().flex().flex_col().gap(t.space_2).child(label("Repite la contraseña")).child(self.pw2.clone()))
                    .child(reqs)
                    .child(
                        Callout::new().tone(CalloutTone::Warning).icon(IconName::TriangleAlert).text(
                            "Folio no puede recuperar esta contraseña. No se guarda en ningún sitio. Si la olvidas, solo la clave de recuperación del paso siguiente abrirá tu libreta.",
                        ),
                    );
            }
            Step::Key => {
                if let Some(key) = self.key.clone() {
                    let (k1, k2) = (key.clone(), key.clone());
                    let (nb_name, created) = (self.name_text(cx), self.created_ms);
                    let me = cx.entity();
                    let me2 = cx.entity();
                    let panel = recovery_ui::key_panel(
                        "onb-key",
                        &key,
                        self.epoch,
                        self.copied,
                        move |_, _, cx| {
                            let (n, k) = (nb_name.clone(), k1.clone());
                            me.update(cx, |_, cx| {
                                recovery_ui::save_pdf(cx, n, created, k, |this: &mut Onboarding, res, cx| {
                                    match res {
                                        Ok(Some(p)) => this.note = Some(format!("PDF guardado en {}", p.display()).into()),
                                        Ok(None) => {}
                                        Err(e) => this.note = Some(e.into()),
                                    }
                                    cx.notify();
                                })
                            });
                        },
                        move |_, _, cx| {
                            recovery_ui::copy_key(cx, &k2);
                            me2.update(cx, |this, cx| {
                                this.copied = true;
                                cx.notify();
                            });
                        },
                        t,
                    );
                    col = col
                        .child(self.heading(t, "Guarda tu clave de recuperación", "Es la única forma de entrar si olvidas la contraseña. Se muestra ahora, una sola vez."))
                        .child(panel);
                }
                if let Some(n) = self.note.clone() {
                    col = col.child(div().text_size(t.text_xs).text_color(t.text_muted).child(n));
                }
                let me = cx.entity();
                col = col
                    .child(
                        div()
                            .text_size(t.text_md)
                            .line_height(gpui::relative(t.line_relaxed))
                            .text_color(t.text_muted)
                            .child("Quien tenga esta clave puede abrir tu libreta sin contraseña. Guárdala fuera de este equipo: impresa, o en tu gestor de contraseñas."),
                    )
                    .child(
                        CheckRow::new("onb-saved", self.key_saved, "La he guardado")
                            .detail("en un lugar que no es solo este equipo")
                            .on_change(move |v, _, cx| {
                                me.update(cx, |this, cx| {
                                    this.key_saved = v;
                                    cx.notify();
                                })
                            }),
                    );
            }
            Step::Done => {
                let name = self.name_text(cx);
                let plain = !self.encrypted;
                let sub = if plain {
                    format!("«{name}» se abrirá directamente, sin pantalla de bloqueo.")
                } else {
                    format!("«{name}» está creada y cifrada. La verás en el selector de libretas.")
                };
                let row = |icon: IconName, warn: bool, title: &str, detail: &str| {
                    div()
                        .flex()
                        .items_start()
                        .gap(t.space_3)
                        .px(t.space_4)
                        .py(t.space_3)
                        .child(Icon::new(icon).size(t.icon_lg).color(if warn { t.warning } else { t.accent_text }))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .child(div().text_size(t.text_md).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(title.to_string()))
                                .children((!detail.is_empty()).then(|| div().text_size(t.text_sm).text_color(t.text_muted).child(detail.to_string()))),
                        )
                };
                let mut sum = div()
                    .flex()
                    .flex_col()
                    .rounded(t.radius_lg)
                    .border_1()
                    .border_color(t.border)
                    .bg(t.surface)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.space_3)
                            .px(t.space_4)
                            .py(t.space_3)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .size(px(28.))
                                    .rounded(t.radius_sm)
                                    .bg(t.accent_soft)
                                    .child(Icon::new(icon_for(self.icon)).size(t.icon_md).color(t.accent_text)),
                            )
                            .child(div().text_size(t.text_md).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(name)),
                    );
                sum = sum.child(div().h_px().bg(t.border_subtle));
                if plain {
                    sum = sum.child(row(IconName::TriangleAlert, true, "Sin cifrar", "Su contenido queda legible en el disco. Puedes cifrarla desde Ajustes."));
                } else {
                    sum = sum.child(row(IconName::Lock, false, "Cifrada con contraseña", "Base de datos y adjuntos")).child(div().h_px().bg(t.border_subtle));
                    sum = sum.child(if self.skipped_key {
                        row(IconName::TriangleAlert, true, "Sin clave de recuperación", "Puedes crearla cuando quieras en Ajustes. Hasta entonces, no olvides la contraseña.")
                    } else {
                        row(IconName::KeyRound, false, "Clave de recuperación guardada", "Está en tus manos: Folio no conserva copia legible.")
                    });
                }
                let mark = div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(56.))
                    .rounded(t.radius_lg)
                    .bg(t.accent_soft)
                    .child(Icon::new(IconName::Check).size(px(28.)).color(t.accent_text));
                let mark = folio_ui::motion::pop_in(mark, replay_id("onb-done-mark", self.epoch), t);
                col = col
                    .child(mark)
                    .child(self.heading(t, if plain { "Tu libreta está creada" } else { "Tu libreta está lista" }, &sub))
                    .child(sum)
                    .child(
                        Button::new("onb-open", "Abrir libreta")
                            .primary()
                            .size(ControlSize::Lg)
                            .trailing_icon(IconName::ArrowRight)
                            .on_click(cx.listener(|this, _, _, cx| this.open_created(cx))),
                    );
            }
        }
        // Welcome, resume and «En tu equipo» show their error in place.
        if let Some(e) = error.filter(|_| !matches!(step, Step::Welcome | Step::Resume | Step::Device)) {
            col = col.child(e);
        }
        col.into_any_element()
    }

    /// The warning before going on without a recovery key.
    fn skip_dialog(&self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.confirm_skip.mounted() {
            return None;
        }
        let name = self.name_text(cx);
        Some(
            Dialog::new("¿Seguir sin clave de recuperación?")
                .icon(IconName::TriangleAlert, true)
                .width(px(460.))
                .leaving(!self.confirm_skip.is_open())
                .epoch(self.confirm_skip.epoch())
                .on_backdrop_click(cx.listener(|this, _, _, cx| this.cancel_skip(cx)))
                .child(div().child(format!(
                    "Sin la clave, tu contraseña es la única forma de abrir «{name}». Si la olvidas, nadie podrá abrirla: ni tú, ni Folio, ni nadie. Todo lo que guardes en ella se perderá."
                )))
                .child(div().text_color(t.text_muted).child("Puedes crear la clave más tarde en Ajustes › Libreta y seguridad."))
                .action(DialogButton::new("Seguir sin clave").kind(DialogButtonKind::Danger).on_click(cx.listener(|this, _, _, cx| this.skip_key(cx))))
                .action(DialogButton::new("Volver y guardarla").kind(DialogButtonKind::Primary).on_click(cx.listener(|this, _, _, cx| this.cancel_skip(cx))))
                .into_any_element(),
        )
    }

    pub(crate) fn open_skip_warning(&mut self, cx: &mut Context<Self>) {
        self.ask_skip_key(cx);
    }
}

/// «Contraseña incorrecta» for a wrong password, the error otherwise.
fn pw_error(what: &str, e: &anyhow::Error) -> String {
    if keys::needs_password(e) || format!("{e:#}").to_lowercase().contains("password") {
        "La contraseña no es correcta.".to_string()
    } else {
        format!("{what}: {e:#}")
    }
}

impl Render for Onboarding {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        if !self.presence.mounted() {
            return div().into_any_element();
        }
        self.system = crate::prefs::system_appearance(window.appearance());
        self.narrow = window.viewport_size().width < px(1100.);
        if let Some(which) = self.focus_request.take() {
            let f = match which {
                0 => Some(&self.name),
                1 => Some(&self.pw1),
                3 => Some(&self.resume_pw),
                _ => None,
            };
            if let Some(f) = f {
                f.update(cx, |f, cx| f.focus(window, cx));
            }
        }
        let leaving_out = self.leaving.filter(|(_, until)| Instant::now() < *until).map(|(s, _)| s);
        let bare = matches!(self.step, Step::Welcome | Step::Resume);

        let dir_forward = self.forward;
        let (out_edge, in_edge) = if dir_forward { (Edge::Left, Edge::Right) } else { (Edge::Right, Edge::Left) };
        let body: AnyElement = if let Some(old) = leaving_out {
            let b = self.step_body(old, &t, cx);
            leave(div().w_full().flex().justify_center().child(b), replay_id("onb-out", self.epoch), &t, out_edge, px(24.)).into_any_element()
        } else {
            let b = self.step_body(self.step, &t, cx);
            slide_in(div().w_full().flex().justify_center().child(b), replay_id("onb-in", self.epoch), &t, in_edge, px(24.), Duration::from_millis(240)).into_any_element()
        };
        let pad_x = if self.narrow { px(36.) } else { t.space_6 };

        let main = if bare {
            // Welcome and resume: no stepper, the screen is the content.
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .h_full()
                .child(div().flex().items_center().h(px(56.)).px(t.space_6).child(BrandRow::new(crate::theme::app_name())))
                .child(
                    div()
                        .id("onb-stage")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .px(pad_x)
                        .py(t.space_6)
                        .child(div().flex_none().w_full().child(body)),
                )
        } else {
            let p = path(self.mode, self.encrypted, self.imported);
            // -- left rail ----------------------------------------------------------------------
            let cur = self.step.number();
            let items: Vec<StepperItem> = p
                .iter()
                .map(|s| {
                    let n = s.number();
                    let state = if n < cur { StepState::Done } else if n == cur { StepState::Current } else { StepState::Todo };
                    let (title, sub) = match s {
                        Step::Import => ("Qué traes", Some("Origen y archivo")),
                        Step::Name => ("Tu libreta", Some("Nombre e icono")),
                        Step::Protection => ("Protección", Some("Cifrada o sin cifrar")),
                        Step::Password => ("Contraseña", Some("Con la que se abrirá")),
                        Step::Key => ("Clave de recuperación", Some("Tu red de seguridad")),
                        Step::Done => ("Lista", None),
                        Step::Look => ("Hazlo tuyo", Some("Tema, color y letra")),
                        Step::Device => ("En tu equipo", Some("Copias y segundo plano")),
                        Step::Extras => ("Extras", Some("Reuniones y Quill")),
                        Step::Welcome | Step::Resume => ("", None),
                    };
                    let mut it = StepperItem::new(title, state);
                    if let Some(sub) = sub.filter(|_| !self.narrow) {
                        it = it.subtitle(sub);
                    }
                    if *s == Step::Done {
                        it = it.icon(IconName::Leaf);
                    }
                    it
                })
                .collect();
            let can_jump = self.created.is_none() && !self.busy && self.step.number() < Step::Done.number();
            let stepper = Stepper::new("onb-stepper", items).on_select(cx.listener_jump(can_jump));
            let caption = match self.mode {
                Mode::FirstRun => "PRIMER USO",
                Mode::NewNotebook if self.import_tab => "IMPORTAR A UNA LIBRETA NUEVA",
                Mode::NewNotebook => "NUEVA LIBRETA",
                Mode::Replay => "BIENVENIDA",
            };
            let rail = div()
                .flex()
                .flex_col()
                .flex_none()
                .w(px(if self.narrow { 220. } else { 300. }))
                .h_full()
                .p(t.space_6)
                .gap(t.space_5)
                .bg(t.bg_chrome)
                .border_r_1()
                .border_color(t.border_subtle)
                .child(BrandRow::new(crate::theme::app_name()))
                .child(div().text_size(t.text_caption).text_color(t.text_faint).child(caption))
                .child(stepper)
                .child(div().flex_1())
                .child(
                    div()
                        .flex()
                        .items_start()
                        .gap(t.space_2)
                        .text_size(t.text_sm)
                        .text_color(t.text_muted)
                        .child(Icon::new(IconName::Info).size(t.icon_sm).color(t.text_faint))
                        .child(div().flex_1().min_w_0().child("Lo que elijas aquí se puede cambiar más tarde desde Ajustes.")),
                );

            // -- stage --------------------------------------------------------------------------
            let counter = step_counter(self.mode, self.encrypted, self.imported, self.step).map(|(i, n)| format!("Paso {i} de {n}")).unwrap_or_else(|| "Listo".into());
            let can_cancel = (self.can_cancel && self.created.is_none() && !self.busy) || self.mode == Mode::Replay;
            let top = div()
                .flex()
                .items_center()
                .justify_between()
                .h(px(48.))
                .px(pad_x)
                .child(div().text_size(t.text_sm).text_color(t.text_faint).child(counter))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.space_2)
                        .children((self.mode == Mode::NewNotebook && self.step == Step::Name && self.created.is_none() && !self.busy).then(|| {
                            Button::new("onb-trash", "Papelera de libretas").ghost().sm().icon(IconName::Trash2).on_click(cx.listener(|_, _, _, cx| cx.emit(OnboardingEvent::NotebookTrash)))
                        }))
                        .children(can_cancel.then(|| {
                            Button::new("onb-cancel", if self.mode == Mode::Replay { "Cerrar" } else { "Cancelar" }).ghost().sm().on_click(cx.listener(|this, _, _, cx| this.close(cx)))
                        })),
                );
            let stage = div()
                .id("onb-stage")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .px(pad_x)
                .py(t.space_8)
                .child(div().flex_none().w_full().child(body));

            // -- footer -------------------------------------------------------------------------
            let valid = self.valid(cx);
            let busy = self.busy;
            let step = self.step;
            let in_import = step == Step::Import || (step == Step::Name && self.import_tab);
            let back_ok = match step {
                Step::Name | Step::Import => self.mode == Mode::FirstRun && self.created.is_none(),
                Step::Protection | Step::Password => self.created.is_none(),
                Step::Device | Step::Extras => true,
                _ => false,
            } && !(step == Step::Name && self.import_tab);
            let next_label = if busy {
                "Creando…"
            } else {
                match step {
                    Step::Key if self.mode == Mode::FirstRun => "Continuar",
                    Step::Key => "Terminar",
                    Step::Protection if !self.encrypted => "Crear libreta",
                    Step::Password if self.mode == Mode::FirstRun => "Crear libreta",
                    Step::Extras if self.mode == Mode::Replay => "Listo",
                    Step::Extras => "Entrar en Folio",
                    _ => "Continuar",
                }
            };
            let skippable = matches!(step, Step::Look | Step::Device);
            let mut next = Button::new("onb-next", next_label).primary().disabled(!valid || busy).on_click(cx.listener(|this, _, _, cx| this.next(cx)));
            if step == Step::Extras {
                next = next.trailing_icon(IconName::ArrowRight);
            }
            let foot = div()
                .flex()
                .items_center()
                .gap(t.space_2)
                .h(px(64.))
                .px(pad_x)
                .border_t_1()
                .border_color(t.border_subtle)
                .child(div().w(px(100.)).children(back_ok.then(|| {
                    Button::new("onb-back", "Atrás").ghost().icon(IconName::ArrowLeft).disabled(busy).on_click(cx.listener(|this, _, _, cx| this.back(cx)))
                })))
                .child(div().flex_1())
                .children((step == Step::Key).then(|| Button::new("onb-skip", "Ahora no").ghost().disabled(busy).on_click(cx.listener(|this, _, _, cx| this.ask_skip_key(cx)))))
                .children(skippable.then(|| Button::new("onb-asis", "Dejar como está").ghost().disabled(busy).on_click(cx.listener(|this, _, _, cx| this.leave_as_is(cx)))))
                .children((step != Step::Done && !in_import).then_some(next));
            let skip_hint = (step == Step::Key).then(|| {
                div()
                    .px(pad_x)
                    .pb(t.space_2)
                    .text_size(t.text_xs)
                    .text_color(t.text_faint)
                    .text_right()
                    .child("Si eliges «Ahora no», solo tu contraseña abrirá la libreta: no podrás recuperarla si la olvidas.")
            });
            let main = div().flex().flex_col().flex_1().min_w_0().h_full().child(top).child(stage).children(skip_hint).child(foot);
            div().flex().flex_row().size_full().child(rail).child(main)
        };

        let root = div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .flex()
            .flex_row()
            .bg(t.bg_content)
            .font_family(t.sans.clone())
            .text_size(t.text_md)
            .text_color(t.text)
            .child(main)
            .children(self.skip_dialog(&t, cx));
        if self.presence.is_open() {
            fade_in(root, replay_id("onb-root-in", self.presence.epoch()), &t).into_any_element()
        } else if self.handoff {
            // The hand-off: the first use shrinks a little and fades while Folio shows through.
            let still = t.reduce_motion;
            root.with_animation(
                replay_id("onb-handoff", self.presence.epoch()),
                folio_ui::motion::anim(&t, t.motion_slow, t.ease_in),
                move |e, v| {
                    // GPUI cannot scale a div: shrink its box to 96.5 % around the centre instead.
                    let k = if still { 0. } else { 0.035 * v };
                    e.top(gpui::relative(k / 2.)).left(gpui::relative(k / 2.)).w(gpui::relative(1. - k)).h(gpui::relative(1. - k)).opacity(1. - v)
                },
            )
            .into_any_element()
        } else {
            leave(root, replay_id("onb-root-out", self.presence.epoch()), &t, Edge::Bottom, px(0.)).into_any_element()
        }
    }
}

trait JumpExt {
    fn listener_jump(&self, enabled: bool) -> Box<dyn Fn(usize, &mut Window, &mut gpui::App) + 'static>;
}

impl JumpExt for Context<'_, Onboarding> {
    /// Click on a finished step of the side stepper: go back to it (only before the notebook exists).
    fn listener_jump(&self, enabled: bool) -> Box<dyn Fn(usize, &mut Window, &mut gpui::App) + 'static> {
        let me = self.entity();
        Box::new(move |i, _, cx| {
            if !enabled {
                return;
            }
            me.update(cx, |this, cx| {
                let p = path(this.mode, this.encrypted, this.imported);
                if let Some(s) = p.get(i).copied().filter(|s| s.number() < this.step.number()) {
                    this.go(s, cx);
                }
            })
        })
    }
}

/// The notebook (if any) a first-run mark names, in this data folder.
pub fn mark_notebook(data: &Path, mark: Option<&FirstRunMark>) -> Option<NotebookInfo> {
    let id = mark?.notebook.as_deref()?;
    notebooks::list(data).into_iter().find(|n| n.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_step_counter_adapts_to_the_choice() {
        let nb = Mode::NewNotebook;
        assert_eq!(step_counter(nb, true, false, Step::Name), Some((1, 4)));
        assert_eq!(step_counter(nb, true, false, Step::Key), Some((4, 4)));
        assert_eq!(step_counter(nb, true, false, Step::Done), None);
        assert_eq!(step_counter(nb, false, false, Step::Protection), Some((2, 2)));
        assert_eq!(step_counter(nb, false, false, Step::Done), None);
        // The password and key steps do not exist on the plain path.
        assert_eq!(step_counter(nb, false, false, Step::Password), None);
    }

    #[test]
    fn the_first_use_has_seven_steps_and_no_done_screen() {
        let fr = Mode::FirstRun;
        assert_eq!(step_counter(fr, true, false, Step::Name), Some((1, 7)));
        assert_eq!(step_counter(fr, true, false, Step::Extras), Some((7, 7)));
        assert_eq!(step_counter(fr, false, false, Step::Look), Some((3, 5)));
        assert!(!path(fr, true, false).contains(&Step::Done));
        assert_eq!(path(fr, true, true), &[Step::Import, Step::Look, Step::Device, Step::Extras]);
        assert_eq!(step_counter(Mode::Replay, true, false, Step::Device), Some((2, 3)));
        // the welcome screen is not a step
        assert_eq!(step_counter(fr, true, false, Step::Welcome), None);
    }

    #[test]
    fn paths_end_on_the_done_screen() {
        assert_eq!(path(Mode::NewNotebook, true, false).last(), Some(&Step::Done));
        assert_eq!(path(Mode::NewNotebook, false, false), &[Step::Name, Step::Protection, Step::Done]);
        assert_eq!(path(Mode::NewNotebook, true, false).len(), 5);
    }

    #[test]
    fn mark_steps_round_trip() {
        for s in [Step::Name, Step::Protection, Step::Password, Step::Key, Step::Look, Step::Device, Step::Extras] {
            assert_eq!(Step::from_key(s.key()), Some(s));
        }
        assert_eq!(Step::from_key("welcome"), None);
    }

    #[test]
    fn every_icon_of_the_picker_has_a_drawing() {
        for key in nbmeta::ICONS {
            if key != "leaf" {
                assert_ne!(format!("{:?}", icon_for(key)), format!("{:?}", IconName::Leaf), "{key}");
            }
        }
    }
}
