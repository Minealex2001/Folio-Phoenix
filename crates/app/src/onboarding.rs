//! The create-notebook flow, and the first use of this installation built around it.
//!
//! Three modes share the same card, landscape and Quill (`onb_scene.rs`) and the same notebook steps:
//! - **Nueva libreta** (`Mode::NewNotebook`): name and icon, protection, password, recovery key,
//!   done, with «Nueva | Importar» above the first step.
//! - **Primer uso** (`Mode::FirstRun`): the welcome, Quill's introduction, the same notebook steps, then
//!   «Hazlo tuyo», «En tu equipo», «Reuniones» and «Quill», and the hand-off into Folio. Every step is
//!   written to the first-run mark (`prefs::FirstRunMark`) so closing mid-way resumes.
//! - **Volver a ver la bienvenida** (`Mode::Replay`): only the settings steps.
//!
//! The settings steps have tabs: the large button turns to the next one and only leaves the step from the
//! last; «Atrás» does the same backwards. Every control changes the real setting at once; «Dejar como
//! está» puts the whole step back as it was and leaves it.
//!
//! The notebook is created on the background executor as soon as the password is accepted (or at
//! the protection step for a plain one), so the recovery key shown is real. Going back is not
//! possible after that point. «Ahora no» at the key step asks first (what is lost, plainly) and then
//! removes the key. The recovery key lives in a zeroizing buffer that is wiped when the flow ends.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use web_time::{Duration, Instant};

use folio_ui::Appearance;
use folio_ui::motion::{Edge, Presence, fade_in, leave, replay_id};
use folio_ui::overlays::{Dialog, DialogButton, DialogButtonKind, modal_shown};
use folio_ui::prelude::*;
use folio_ui::tokens;
use gpui::prelude::*;
use gpui::{AnimationExt, AnyElement, Context, Entity, EventEmitter, FocusHandle, KeyDownEvent, Pixels, Render, ScrollHandle, SharedString, Subscription, Task, Window, div, px};
use zeroize::Zeroizing;

use crate::backups::BackupPrefs;
use crate::field::{FieldEvent, TextField};
use crate::first_run::{OldVault, Resume};
use crate::keys;
use crate::meeting_prefs::{self, MeetingPrefs};
use crate::nbmeta;
use crate::notebooks::{self, NotebookInfo};
use crate::cloud::Cloud;
use crate::cloud::ui::AccountFlow;
use crate::onb_scene::{Act, CloudPick, DevicePane, Part, Scene, SceneState, Skill};
use crate::opener;
use crate::prefs::{FirstRunMark, Settings};
use crate::quick_unlock::QuickState;
use crate::quill::mascot::Gesture;
use crate::quill::prefs::QuillPrefs;
use crate::quill::service::QuillHub;
use crate::sec_dialogs::SecDialog;
use crate::strength::requirements;

mod cloud;
mod device;
mod frame;
mod intro;
mod lines;
mod look;
mod meet;
mod notebook;
mod parts;
mod quill;

/// The name of a notebook left without one (in the language of the moment).
pub(crate) fn default_name() -> String {
    folio_i18n::tr!("onb-default-name")
}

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
    /// «Crear cuenta…» or «Entrar…» of the step «Folio Cloud»: the dialog shows over this flow.
    Account(AccountFlow),
    /// «Folio Cloud» in «¿Qué quieres traer?»: sign in if needed, and the list of its notebooks.
    CloudNotebooks,
    /// Put this notebook (by id; None: the one already open) in the cloud once it is open.
    Sync(Option<String>),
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
    Hello,
    Resume,
    Import,
    Name,
    Protection,
    Password,
    Key,
    Done,
    Look,
    Device,
    Cloud,
    Meet,
    Quill,
}

impl Step {
    /// Position in the flow.
    fn number(self) -> usize {
        self as usize
    }

    /// A step of settings: it has tabs and «Dejar como está».
    fn is_settings(self) -> bool {
        self.number() >= Step::Look.number()
    }

    /// The name written in the first-run mark.
    fn key(self) -> &'static str {
        match self {
            Step::Welcome | Step::Hello | Step::Resume => "welcome",
            Step::Import => "import",
            Step::Name => "name",
            Step::Protection => "protection",
            Step::Password => "password",
            Step::Key => "key",
            Step::Done => "done",
            Step::Look => "look",
            Step::Device => "device",
            Step::Cloud => "cloud",
            Step::Meet => "meet",
            Step::Quill => "quill",
        }
    }

    fn from_key(k: &str) -> Option<Self> {
        // «Extras» was one step with Reuniones and Quill before they had one each.
        let k = if k == "extras" { "meet" } else { k };
        [Step::Name, Step::Protection, Step::Password, Step::Key, Step::Look, Step::Device, Step::Cloud, Step::Meet, Step::Quill].into_iter().find(|s| s.key() == k)
    }
}

/// The steps of the progress bar for this flow. `account`: there is one already, so «Folio Cloud» is not a step.
fn path(mode: Mode, encrypted: bool, imported: bool, account: bool) -> Vec<Step> {
    use Step::*;
    let all: &[Step] = match (mode, encrypted, imported) {
        (Mode::NewNotebook, true, _) => &[Name, Protection, Password, Key, Done],
        (Mode::NewNotebook, false, _) => &[Name, Protection, Done],
        (Mode::FirstRun, _, true) => &[Import, Look, Device, Cloud, Meet, Quill],
        (Mode::FirstRun, true, false) => &[Name, Protection, Password, Key, Look, Device, Cloud, Meet, Quill],
        (Mode::FirstRun, false, false) => &[Name, Protection, Look, Device, Cloud, Meet, Quill],
        (Mode::Replay, ..) => &[Look, Device, Cloud, Meet, Quill],
    };
    // In a browser there is no tray, no backups folder and, for now, no recording and no Quill.
    let web = cfg!(target_arch = "wasm32");
    all.iter().copied().filter(|s| (!account || *s != Cloud) && !(web && matches!(s, Device | Meet | Quill))).collect()
}

/// (2, 4) for the second of four steps of a path (None on «Lista» and off it).
fn step_counter(p: &[Step], step: Step) -> Option<(usize, usize)> {
    let total = p.iter().filter(|s| **s != Step::Done).count();
    let idx = p.iter().position(|s| *s == step)?;
    (step != Step::Done).then_some((idx + 1, total))
}

/// The tabs of «En tu equipo»: copies need a notebook on disk, the lock one that is encrypted.
fn device_panes(notebook: bool, encrypted: bool) -> &'static [DevicePane] {
    match (notebook, encrypted) {
        (true, true) => &[DevicePane::Copies, DevicePane::Lock, DevicePane::System, DevicePane::Search],
        (true, false) => &[DevicePane::Copies, DevicePane::System, DevicePane::Search],
        (false, _) => &[DevicePane::System, DevicePane::Search],
    }
}

fn tab_names(step: Step, notebook: bool, encrypted: bool) -> Vec<&'static str> {
    match step {
        Step::Look => vec![folio_i18n::tr_static!("onb-tab-color"), folio_i18n::tr_static!("onb-tab-shape"), folio_i18n::tr_static!("onb-tab-landscape"), folio_i18n::tr_static!("onb-tab-details")],
        Step::Device => device_panes(notebook, encrypted)
            .iter()
            .map(|p| match p {
                DevicePane::Copies => folio_i18n::tr_static!("onb-tab-copies"),
                DevicePane::Lock => folio_i18n::tr_static!("onb-tab-lock"),
                DevicePane::System => folio_i18n::tr_static!("onb-tab-system"),
                DevicePane::Search => folio_i18n::tr_static!("onb-tab-search"),
            })
            .collect(),
        Step::Meet => vec![folio_i18n::tr_static!("onb-tab-transcribe"), folio_i18n::tr_static!("onb-tab-audio"), folio_i18n::tr_static!("onb-tab-alerts")],
        Step::Quill => vec![folio_i18n::tr_static!("onb-tab-brain"), folio_i18n::tr_static!("onb-tab-memory"), folio_i18n::tr_static!("onb-tab-permissions")],
        _ => Vec::new(),
    }
}

/// The tab «Continuar» (or «Atrás») turns to. None: it leaves the step.
fn turned(tab: usize, tabs: usize, forward: bool) -> Option<usize> {
    match (forward, tabs) {
        (_, 0) => None,
        (true, n) => Some(tab + 1).filter(|i| *i < n),
        (false, _) => tab.checked_sub(1),
    }
}

/// How full a stretch of the progress bar is: the steps behind are, the current one fills with its tabs.
fn stretch(at: usize, current: usize, tab: usize, tabs: usize) -> f32 {
    match at.cmp(&current) {
        std::cmp::Ordering::Less => 1.,
        std::cmp::Ordering::Equal => (tab + 1) as f32 / tabs.max(1) as f32,
        std::cmp::Ordering::Greater => 0.,
    }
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

/// What a settings step had when it was entered («Dejar como está» puts it back).
#[derive(Clone)]
struct Snapshot {
    settings: Settings,
    autostart: bool,
    bk: Option<BackupPrefs>,
    meet: MeetingPrefs,
    quill: QuillPrefs,
    /// Quick unlock was on.
    quick: bool,
}

/// The settings as they were when the step began. How far the first use has got is not one of them.
fn put_back(now: &Settings, was: Settings) -> Settings {
    Settings { first_run: now.first_run.clone(), ..was }
}

/// The create-notebook screen (and the first use around it).
pub struct Onboarding {
    mode: Mode,
    can_cancel: bool,
    data_dir: PathBuf,
    step: Step,
    /// Tab of a settings step, from 0.
    tab: usize,
    /// Step and tab being left (for the exit animation) and when that animation ends.
    leaving: Option<(Step, usize, Instant)>,
    forward: bool,
    epoch: usize,
    /// The epoch the current step came in with (turning its tabs goes on from there).
    entry: usize,
    presence: Presence,
    /// The whole flow leaves into Folio (shrink and fade) instead of a plain fade.
    handoff: bool,
    /// The keyboard is here unless a field or a control has it: Intro continues, Esc goes back.
    focus: FocusHandle,
    scroll: ScrollHandle,
    name: Entity<TextField>,
    pw1: Entity<TextField>,
    pw2: Entity<TextField>,
    /// Resume at the key step: the password, to make a new key.
    resume_pw: Entity<TextField>,
    icon: &'static str,
    encrypted: bool,
    busy: bool,
    error: Option<SharedString>,
    created: Option<NotebookInfo>,
    key: Option<Zeroizing<String>>,
    created_ms: i64,
    key_saved: bool,
    skipped_key: bool,
    copied: bool,
    note: Option<SharedString>,
    focus_request: Option<u8>,
    task: Option<Task<()>>,
    /// The exit of a step or tab (apart from `task`: a picker or a notebook being made goes on).
    turning: Option<Task<()>>,
    _subs: Vec<Subscription>,
    /// The subscriptions of the four text fields (they are made again when the language changes).
    field_subs: Vec<Subscription>,
    /// «Ahora no» at the key step: the warning that says what is lost.
    confirm_skip: Presence,
    /// «Nueva libreta»: the «Importar» side of the selector is shown.
    import_tab: bool,
    /// The first use goes through «Traer lo que ya tengo».
    imported: bool,
    resume: Option<Resume>,
    old_vaults: Vec<OldVault>,
    /// The preferences as they are now (the flow edits a copy and sends it back).
    settings: Settings,
    pub(crate) system: Appearance,
    autostart: bool,
    /// Backup settings of the notebook (En tu equipo).
    bk: Option<BackupPrefs>,
    snapshot: Option<Snapshot>,
    // -- En tu equipo
    /// What this computer offers for quick unlock (None: not asked, or the notebook is not open).
    quick: Option<QuickState>,
    /// It was switched off in this step: done when the step is left.
    quick_off: bool,
    quick_dialog: Option<(Entity<SecDialog>, Subscription)>,
    // -- Reuniones
    /// The list of devices that is open: 0 microphone, 1 the computer's sound.
    devices: Option<u8>,
    /// Stops the queued speaker-model download when the model download is cancelled.
    dl_cancel: Arc<AtomicBool>,
    /// A download started here: its pill stays until it ends.
    dl_meet: bool,
    /// The model of Quill being fetched, likewise.
    dl_quill: Option<String>,
    repaint: Option<Task<()>>,
    // -- Folio Cloud
    cloud: Entity<Cloud>,
    cloud_pick: CloudPick,
    /// The notebook goes to the account opened in this flow.
    cloud_sync: bool,
    /// There was an account already: its step is not shown.
    has_account: bool,
    // -- Quill
    hub: Entity<QuillHub>,
    /// The way picked in «Cerebro» (None: Quill stays as it is).
    brain: Option<crate::quill::setup::Path>,
    act: Act,
    // -- Buscador
    /// The main engines in this run's random order (no favourite, like a browser's choice screen).
    engines: Vec<folio_web::engines::BrowserEngine>,
    picker: Entity<crate::settings_browser_search::EnginePicker>,
    search_server: Entity<TextField>,
    /// Where «Más buscadores» was drawn (the list opens under it).
    more_at: std::rc::Rc<std::cell::Cell<gpui::Bounds<Pixels>>>,
    /// The engine under the pointer (its line shows under the grid).
    engine_over: Option<folio_web::engines::BrowserEngine>,
    // -- the scene
    scene: Entity<Scene>,
    scene_was: Option<SceneState>,
    skill: Option<Skill>,
    password_ok: bool,
    /// The consent sheet was over the flow when it was last drawn.
    covered: bool,
    narrow: bool,
    /// The width of a phone (`onb_scene::PHONE`).
    phone: Option<f32>,
    short: bool,
    /// The small Folio fills the window: the hand-off only fades.
    grown: bool,
    /// The skill of Quill under the pointer.
    skill_over: Option<Skill>,
}

impl EventEmitter<OnboardingEvent> for Onboarding {}

impl Onboarding {
    /// The flow. `can_cancel`: «Cancelar» is offered (there is something to go back to).
    pub fn new(mode: Mode, can_cancel: bool, data_dir: PathBuf, settings: Settings, autostart: bool, hub: Entity<QuillHub>, cloud: Entity<Cloud>, cx: &mut Context<Self>) -> Self {
        let (name, pw1, pw2, resume_pw, field_subs) = Self::text_fields(&default_name(), cx);
        let mut subs = Vec::new();
        let picker = cx.new(crate::settings_browser_search::EnginePicker::new);
        subs.push(cx.subscribe(&picker, |this, _, ev: &crate::settings_browser_search::PickerEvent, cx| {
            let crate::settings_browser_search::PickerEvent::Picked(b) = ev;
            this.pick_engine(*b, cx);
        }));
        let search_server = cx.new(|cx| TextField::plain("onb-searx", "https://searx.example.org", cx).max_chars(400));
        search_server.update(cx, |f, cx| f.set_value(settings.browser_search_server.as_deref().unwrap_or_default(), cx));
        subs.push(cx.subscribe(&search_server, |this, f, ev: &FieldEvent, cx| {
            if matches!(ev, FieldEvent::Changed | FieldEvent::Submit) {
                let v = f.read(cx).value().trim().to_string();
                let v = (!v.is_empty()).then_some(v);
                if this.settings.browser_search_server != v {
                    this.change(|s| s.browser_search_server = v, cx);
                }
            }
        }));
        let scene = cx.new(Scene::new);
        // (the scene's own timers, and Quill's set-up, which answers through the hub)
        subs.push(cx.observe(&scene, |_, _, cx| cx.notify()));
        subs.push(cx.observe(&hub, |_, _, cx| cx.notify()));
        subs.push(cx.subscribe(&cloud, Self::cloud_event));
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
            tab: 0,
            leaving: None,
            forward: true,
            epoch: 0,
            entry: 0,
            presence,
            handoff: false,
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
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
            focus_request: Some(if step == Step::Name { 0 } else { 9 }),
            task: None,
            turning: None,
            _subs: subs,
            field_subs,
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
            quick: None,
            quick_off: false,
            quick_dialog: None,
            devices: None,
            dl_cancel: Arc::new(AtomicBool::new(false)),
            dl_meet: false,
            dl_quill: None,
            repaint: None,
            cloud,
            cloud_pick: CloudPick::default(),
            cloud_sync: false,
            has_account: false,
            hub,
            brain: None,
            act: Act::default(),
            engines: crate::settings_browser_search::shuffled_main(),
            picker,
            search_server,
            more_at: Default::default(),
            engine_over: None,
            scene,
            scene_was: None,
            skill: None,
            password_ok: false,
            covered: false,
            narrow: false,
            phone: tokens(cx).phone.map(f32::from),
            short: false,
            grown: false,
            skill_over: None,
        };
        me.look_for_account(cx);
        if mode != Mode::Replay {
            me.load_old_vaults(cx);
        }
        match mode {
            Mode::Replay => me.entered(cx),
            Mode::NewNotebook => me.say(me.entry_line(Step::Name), Some(Gesture::Hello), cx),
            Mode::FirstRun => {}
        }
        me
    }

    /// «Volver a ver la bienvenida»: the settings screens for the open notebook (None: no backups part).
    pub fn for_notebook(&mut self, info: Option<NotebookInfo>, cx: &mut Context<Self>) {
        self.bk = info.as_ref().map(|i| BackupPrefs::load(&i.dir));
        self.encrypted = info.as_ref().is_some_and(|i| keys::is_encrypted(&i.db));
        self.created = info;
        self.entered(cx);
    }

    /// Resume an unfinished first use from its mark.
    pub fn resume_from(&mut self, mark: &FirstRunMark, resume: Option<Resume>, cx: &mut Context<Self>) {
        self.name.update(cx, |f, cx| f.set_value(mark.name.trim(), cx));
        self.icon = nbmeta::ICONS.into_iter().find(|k| *k == mark.icon).unwrap_or(nbmeta::DEFAULT_ICON);
        self.encrypted = mark.encrypted;
        self.cloud_sync = mark.cloud;
        self.look_for_account(cx);
        self.created = mark.notebook.as_deref().and_then(|id| notebooks::list(&self.data_dir).into_iter().find(|n| n.id == id));
        self.bk = self.created.as_ref().map(|i| BackupPrefs::load(&i.dir));
        self.resume = resume;
        self.settings.first_run = Some(mark.clone());
        if resume.is_some() {
            self.step = Step::Resume;
            self.focus_request = Some(if resume == Some(Resume::AtKey) { 3 } else { 9 });
            self.say(lines::step(Step::Resume), Some(Gesture::Hello), cx);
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
        self.look_for_account(cx);
        self.busy = false;
        self.encrypted = keys::is_encrypted(&info.db);
        self.bk = Some(BackupPrefs::load(&info.dir));
        self.created = Some(info);
        // On somebody else's computer nothing chosen here would be kept.
        if self.cloud.read(cx).is_away() {
            return self.finish(cx);
        }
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
        self.presence.is_open() && !self.handoff
    }

    /// It is giving way to the notebook it opened (or to its unlock screen), under it.
    pub fn is_handing_over(&self) -> bool {
        self.handoff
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

    /// The name, the two password fields and the one of the resume screen, with their subscriptions.
    fn text_fields(name: &str, cx: &mut Context<Self>) -> (Entity<TextField>, Entity<TextField>, Entity<TextField>, Entity<TextField>, Vec<Subscription>) {
        let name = cx.new(|cx| TextField::plain("onb-name", name, cx).icon(IconName::BookOpen).large().max_chars(40));
        let pw1 = cx.new(|cx| TextField::secret("onb-pw1", &folio_i18n::tr!("onb-ph-password"), cx).icon(IconName::KeyRound).large());
        let pw2 = cx.new(|cx| TextField::secret("onb-pw2", &folio_i18n::tr!("onb-ph-repeat"), cx).icon(IconName::Check).large());
        let resume_pw = cx.new(|cx| TextField::secret("onb-rpw", &folio_i18n::tr!("onb-ph-your-password"), cx).icon(IconName::KeyRound).large());
        let mut subs = Vec::new();
        for f in [&name, &pw1, &pw2] {
            subs.push(cx.subscribe(f, move |this, _, ev: &FieldEvent, cx| match ev {
                FieldEvent::Submit => this.next(cx),
                FieldEvent::Changed => this.typed(cx),
                // Esc goes one step back and never leaves the flow.
                FieldEvent::Escape => this.back(cx),
            }));
        }
        subs.push(cx.subscribe(&resume_pw, |this, _, ev: &FieldEvent, cx| match ev {
            FieldEvent::Submit => this.next(cx),
            _ => cx.notify(),
        }));
        (name, pw1, pw2, resume_pw, subs)
    }

    /// The language was chosen on the welcome screen: the fields made in the old one get the new words
    /// (their placeholders are fixed when they are made). What was typed in the name stays.
    fn relocalize_fields(&mut self, cx: &mut Context<Self>) {
        let typed = self.name.read(cx).value().to_string();
        let secrets_empty = [&self.pw1, &self.pw2, &self.resume_pw].iter().all(|f| f.read(cx).is_empty());
        if !secrets_empty {
            return;
        }
        let (n, p1, p2, rp, subs) = Self::text_fields(&default_name(), cx);
        if !typed.is_empty() {
            n.update(cx, |f, cx| f.set_value(&typed, cx));
        }
        (self.name, self.pw1, self.pw2, self.resume_pw, self.field_subs) = (n, p1, p2, rp, subs);
        cx.notify();
    }

    /// «Idioma» of the welcome screen: `None` follows the system. Applied at once (the app stores it and
    /// refreshes its windows when it takes the settings).
    pub(super) fn choose_language(&mut self, code: Option<&str>, cx: &mut Context<Self>) {
        let code = code.map(str::to_string);
        if self.settings.language == code {
            return;
        }
        self.settings.language = code;
        folio_i18n::set_lang(folio_i18n::resolve(self.settings.language.as_deref()));
        self.relocalize_fields(cx);
        self.push_settings(cx);
        cx.refresh_windows();
    }

    fn name_text(&self, cx: &gpui::App) -> String {
        let n = self.name.read(cx).value().trim().to_string();
        if n.is_empty() { default_name() } else { n }
    }

    /// Something was typed in a field of the notebook steps.
    fn typed(&mut self, cx: &mut Context<Self>) {
        let ok = self.step == Step::Password && requirements(self.pw1.read(cx).value(), self.pw2.read(cx).value()).ok();
        if ok && !self.password_ok {
            self.say(folio_i18n::tr_static!("onb-say-password-ok"), Some(Gesture::Happy), cx);
        }
        self.password_ok = ok;
        cx.notify();
    }

    fn can_go_on(&self, cx: &gpui::App) -> bool {
        match self.step {
            Step::Password => requirements(self.pw1.read(cx).value(), self.pw2.read(cx).value()).ok(),
            Step::Key => self.key_saved,
            // a choice screen: no engine is chosen for the user («Dejar como está» leaves it unchosen)
            Step::Device if self.device_pane(self.tab) == DevicePane::Search => self.settings.browser_engine().is_some(),
            _ => true,
        }
    }

    fn say(&mut self, line: &'static str, gesture: Option<Gesture>, cx: &mut Context<Self>) {
        self.scene.update(cx, |s, cx| s.say(line, gesture, cx));
    }

    /// The preferences changed: apply them (the app writes the file).
    fn push_settings(&mut self, cx: &mut Context<Self>) {
        cx.emit(OnboardingEvent::Settings(self.settings.clone()));
        cx.notify();
    }

    fn change(&mut self, f: impl FnOnce(&mut Settings), cx: &mut Context<Self>) {
        f(&mut self.settings);
        self.push_settings(cx);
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
            cloud: self.cloud_sync,
            at_ms: keys::now_ms(),
        });
        self.push_settings(cx);
    }

    fn tabs(&self) -> Vec<&'static str> {
        self.tabs_of(self.step)
    }

    fn tabs_of(&self, step: Step) -> Vec<&'static str> {
        let mut names = tab_names(step, self.bk.is_some(), self.encrypted);
        if step == Step::Look && self.phone.is_some() {
            names.remove(1);
        }
        names
    }

    /// The page of «Hazlo tuyo» at `tab`: a phone has no «Forma», which places what only a wide window has.
    fn look_page(&self, tab: usize) -> usize {
        if self.phone.is_some() && tab > 0 { tab + 1 } else { tab }
    }

    /// What Quill says on entering a step.
    fn entry_line(&self, step: Step) -> &'static str {
        // (on a phone the notebook with its name on the cover does not fit)
        if step == Step::Name && self.phone.is_some() { folio_i18n::tr_static!("onb-lines-003-phone") } else { lines::step(step) }
    }

    /// The pane of «En tu equipo» at `tab`.
    fn device_pane(&self, tab: usize) -> DevicePane {
        device_panes(self.bk.is_some(), self.encrypted).get(tab).copied().unwrap_or(DevicePane::System)
    }

    /// A settings step starts: remember everything as it is.
    fn entered(&mut self, cx: &mut Context<Self>) {
        self.snapshot = Some(Snapshot {
            settings: self.settings.clone(),
            autostart: self.autostart,
            bk: self.bk.clone(),
            meet: meeting_prefs::get(cx),
            quill: crate::quill::prefs::get(cx),
            quick: false,
        });
        self.devices = None;
        self.brain = None;
        if self.step == Step::Device {
            self.quick = None;
            self.ask_quick(true, cx);
        }
        self.say(self.entry_line(self.step), (self.step == Step::Look).then_some(Gesture::Happy), cx);
    }

    fn go(&mut self, to: Step, cx: &mut Context<Self>) {
        let was = self.step;
        self.forward = to.number() >= was.number();
        self.leave_for(cx);
        self.entry = self.epoch;
        self.step = to;
        self.tab = 0;
        self.error = None;
        self.skill = None;
        self.focus_request = Some(match to {
            Step::Name => 0,
            Step::Password => 1,
            _ => 9,
        });
        if to.is_settings() {
            self.entered(cx);
        } else {
            let gesture = matches!(was, Step::Welcome | Step::Hello).then_some(Gesture::Hello);
            self.say(self.entry_line(to), gesture, cx);
        }
        self.save_mark(cx);
        cx.notify();
    }

    /// What is on the card now goes out; what comes slides in after it.
    fn leave_for(&mut self, cx: &mut Context<Self>) {
        let t = tokens(cx).clone();
        let hold = if t.reduce_motion { t.motion_fast } else { Duration::from_millis(150) };
        self.leaving = Some((self.step, self.tab, Instant::now() + hold));
        self.epoch += 1;
        self.turning = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(hold + Duration::from_millis(10)).await;
            this.update(cx, |this, cx| {
                this.leaving = None;
                this.scroll.set_offset(gpui::point(px(0.), px(0.)));
                cx.notify();
            })
            .ok();
        }));
    }

    /// Another tab of the same step.
    fn turn_to(&mut self, tab: usize, cx: &mut Context<Self>) {
        if tab == self.tab || self.leaving.is_some() {
            return;
        }
        self.forward = tab > self.tab;
        self.leave_for(cx);
        self.tab = tab;
        self.error = None;
        self.focus_request = Some(9);
        let page = if self.step == Step::Look { self.look_page(tab) } else { tab };
        let line = lines::tab(self.step, page, self.device_pane(tab));
        self.say(line, None, cx);
        cx.notify();
    }

    fn next(&mut self, cx: &mut Context<Self>) {
        if self.busy || self.leaving.is_some() || !self.can_go_on(cx) {
            return;
        }
        if let Some(tab) = turned(self.tab, self.tabs().len(), true) {
            self.turn_to(tab, cx);
            return;
        }
        match self.step {
            Step::Welcome => self.start(false, cx),
            Step::Hello => self.go(if self.imported { Step::Import } else { Step::Name }, cx),
            Step::Resume => match self.resume {
                Some(Resume::AtKey) => self.new_key(cx),
                _ => self.continue_resume(cx),
            },
            Step::Import => {}
            Step::Name if self.import_tab => {}
            Step::Name => self.go(Step::Protection, cx),
            Step::Protection if !self.encrypted => self.create(None, cx),
            Step::Protection => self.go(Step::Password, cx),
            Step::Password => {
                let pw = Zeroizing::new(self.pw1.read(cx).value().to_string());
                self.create(Some(pw), cx);
            }
            Step::Key => self.finish_key(cx),
            Step::Done => self.open_created(cx),
            Step::Look | Step::Device => self.advance(cx),
            Step::Cloud => self.cloud_next(cx),
            Step::Meet => {
                if matches!(self.meeting_need(cx), meet::Need::Download(_)) {
                    self.start_download(cx);
                }
                self.advance(cx);
            }
            Step::Quill => {
                self.connect_quill(cx);
                self.advance(cx);
            }
        }
    }

    /// «Empezar» or «Traer lo que ya tengo»: Quill introduces itself first.
    fn start(&mut self, import: bool, cx: &mut Context<Self>) {
        self.imported = import;
        self.use_account(cx);
        self.go(Step::Hello, cx);
    }

    fn path(&self) -> Vec<Step> {
        path(self.mode, self.encrypted, self.imported, self.has_account)
    }

    /// A settings step is over, with whatever it has now: the next one, or Folio.
    fn advance(&mut self, cx: &mut Context<Self>) {
        self.settle(cx);
        let p = self.path();
        match p.iter().position(|s| *s == self.step).and_then(|i| p.get(i + 1)) {
            Some(s) => self.go(*s, cx),
            None => self.finish(cx),
        }
    }

    /// What waits for the user to leave a settings step, by any side.
    fn settle(&mut self, cx: &mut Context<Self>) {
        match self.step {
            Step::Look => self.tidy_pictures(cx),
            Step::Device if self.quick_off => self.turn_quick_off(cx),
            Step::Quill => self.hub.update(cx, |h, cx| h.close_setup(cx)),
            _ => {}
        }
        self.quick_off = false;
    }

    fn back(&mut self, cx: &mut Context<Self>) {
        if self.busy || self.leaving.is_some() {
            return;
        }
        if let Some(tab) = turned(self.tab, self.tabs().len(), false) {
            self.turn_to(tab, cx);
        } else if let Some(prev) = self.before() {
            self.settle(cx);
            self.go(prev, cx);
        }
    }

    /// The step before this one, if going back is possible.
    fn before(&self) -> Option<Step> {
        if self.step == Step::Hello {
            return Some(Step::Welcome);
        }
        if self.mode == Mode::FirstRun && matches!(self.step, Step::Name | Step::Import) && self.created.is_none() {
            return Some(Step::Hello);
        }
        let p = self.path();
        let i = p.iter().position(|s| *s == self.step).filter(|i| *i > 0)?;
        // Nothing before the notebook can be changed once it exists.
        (self.created.is_none() || p[i - 1].is_settings()).then_some(p[i - 1])
    }

    /// «Dejar como está», «Ahora no»: put back what this step changed, all its tabs, and leave it.
    fn leave_as_is(&mut self, cx: &mut Context<Self>) {
        if self.busy || self.leaving.is_some() {
            return;
        }
        if let Some(s) = self.snapshot.clone() {
            let settings = put_back(&self.settings, s.settings);
            if settings != self.settings {
                self.settings = settings;
                self.push_settings(cx);
            }
            if s.autostart != self.autostart {
                cx.emit(OnboardingEvent::Autostart(s.autostart));
            }
            if s.bk != self.bk {
                self.bk = s.bk;
                self.write_backup_prefs(cx);
            }
            if meeting_prefs::get(cx) != s.meet {
                meeting_prefs::update(cx, |p| *p = s.meet);
            }
            if crate::quill::prefs::get(cx) != s.quill {
                self.hub.update(cx, |h, cx| h.change_prefs(|p| *p = s.quill, cx));
            }
            // Switched on here: off again. Switched off here: nothing was done yet.
            self.quick_off = !s.quick && self.quick.as_ref().is_some_and(|q| q.on);
        }
        if self.step == Step::Cloud {
            self.cloud_pick = CloudPick::Here;
            self.cloud_sync = false;
        }
        self.advance(cx);
    }

    fn write_backup_prefs(&mut self, cx: &mut Context<Self>) {
        let (Some(p), Some(info)) = (self.bk.as_ref(), self.created.as_ref()) else { return };
        if let Err(e) = p.save(&info.dir) {
            self.error = Some(folio_i18n::tr!("onb-err-save-copies", error = e.to_string()).into());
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
                        crate::diag::warn("notebook: could not write the “Start here” page", &[("error", crate::diag::err(&e))]);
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
                    Err(e) => this.error = Some(folio_i18n::tr!("onb-err-create-notebook", error = format!("{e:#}")).into()),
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
                    Err(e) => this.error = Some(pw_error(&folio_i18n::tr!("onb-err-remove-key"), &e).into()),
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    /// Resuming at the key: unlock with the password and make a new key (the old one stops working).
    fn new_key(&mut self, cx: &mut Context<Self>) {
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
                        this.error = Some(pw_error(&folio_i18n::tr!("onb-err-create-key"), &e).into());
                    }
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    /// «Empezar de cero» (nothing was created yet).
    fn start_over(&mut self, cx: &mut Context<Self>) {
        self.resume = None;
        self.name.update(cx, |f, cx| f.set_value("", cx));
        self.icon = nbmeta::DEFAULT_ICON;
        self.encrypted = true;
        self.go(Step::Welcome, cx);
    }

    /// «Continuar» on the resume screen.
    fn continue_resume(&mut self, cx: &mut Context<Self>) {
        let saved = self.settings.first_run.as_ref().and_then(|m| Step::from_key(&m.step));
        let to = match self.resume {
            Some(Resume::BeforeNotebook) => match saved {
                Some(s @ (Step::Protection | Step::Password)) => s,
                _ => Step::Name,
            },
            _ => match saved {
                Some(s) if s.is_settings() => s,
                _ => Step::Look,
            },
        };
        self.resume = None;
        self.go(to, cx);
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        // (leaving the welcome seen again with its cross counts too: the step said that it would be synced)
        if std::mem::take(&mut self.cloud_sync) {
            cx.emit(OnboardingEvent::Sync(self.created.as_ref().map(|i| i.id.clone())));
        }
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
    fn finish(&mut self, cx: &mut Context<Self>) {
        if self.mode == Mode::Replay {
            self.close(cx);
            return;
        }
        let Some(id) = self.created.as_ref().map(|i| i.id.clone()) else { return };
        if let Some(m) = self.settings.first_run.as_mut() {
            m.done = true;
            m.step = "done".into();
            m.cloud = false;
        }
        self.push_settings(cx);
        self.handoff = true;
        self.busy = true;
        cx.emit(OnboardingEvent::Enter(id));
        // The small Folio grows into the window while the real one opens under it.
        let wait = self.scene.update(cx, |s, cx| s.farewell(cx));
        if wait.is_zero() {
            self.close(cx);
            return;
        }
        self.grown = true;
        self.task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            this.update(cx, |this, cx| this.close(cx)).ok();
        }));
    }

    fn open_created(&mut self, cx: &mut Context<Self>) {
        if let Some(info) = self.created.clone() {
            cx.emit(OnboardingEvent::Open(info.id));
            self.close(cx);
        }
    }

    // -- the scene ---------------------------------------------------------------------------------

    /// The state of the flow as the scene draws it. The password and the key never leave here.
    fn scene_state(&self, window: &Window, cx: &gpui::App) -> SceneState {
        let meet = meeting_prefs::get(cx);
        let quill = crate::quill::prefs::get(cx);
        let (brain_label, brain_cloud) = self.brain_for_scene(&quill, cx);
        let part = match self.step {
            Step::Welcome => Part::Welcome,
            Step::Hello => Part::Hello,
            Step::Resume => Part::Resume,
            Step::Import => Part::Import,
            Step::Name if self.import_tab => Part::Import,
            Step::Name => Part::Name,
            Step::Protection => Part::Protection,
            Step::Password => Part::Password,
            Step::Key => Part::Key,
            Step::Done => Part::Done,
            Step::Look => Part::Look(self.look_page(self.tab)),
            Step::Device => Part::Device(self.device_pane(self.tab)),
            Step::Cloud => Part::Cloud,
            Step::Meet => Part::Meet(self.tab),
            Step::Quill => Part::Quill(self.tab),
        };
        SceneState {
            part,
            settings: self.settings.clone(),
            name: self.name_text(cx).into(),
            icon: self.icon,
            encrypted: self.encrypted,
            password_ok: self.password_ok,
            password_focus: self.step == Step::Password && [&self.pw1, &self.pw2].into_iter().any(|f| f.read(cx).has_focus(window)),
            password_shown: [&self.pw1, &self.pw2].into_iter().any(|f| f.read(cx).is_revealed()),
            key_sheet: self.step == Step::Key && self.key.is_some(),
            skill: self.skill,
            copies: self.bk.as_ref().is_some_and(|b| b.enabled),
            copies_every_minutes: self.bk.as_ref().map(|b| b.every_minutes).unwrap_or_default(),
            stays: self.settings.close_to_tray || self.autostart,
            cloud: self.cloud_pick,
            cloud_account: self.cloud_email(cx).is_some(),
            meeting_model: self.meeting_model(cx).name.into(),
            meeting_language: meet.language.into(),
            meeting_speakers: meet.speakers,
            meeting_keep: lines::retention_foot(meet.retention).into(),
            meeting_detect: meet.call_detect,
            meeting_float: meet.popup_on_blur,
            brain_label,
            brain_cloud,
            learn_notes: quill.memory.pages,
            learn_meetings: quill.memory.meetings,
            learn_chats: quill.memory.chats,
            act: self.act,
            rule: quill::rule_shown(self.act, &quill),
        }
    }

    fn sync_scene(&mut self, window: &Window, cx: &mut Context<Self>) {
        let now = self.scene_state(window, cx);
        if self.scene_was.as_ref().is_some_and(|was| same_scene(was, &now)) {
            return;
        }
        self.scene_was = Some(now.clone());
        self.scene.update(cx, |s, cx| s.set(now, cx));
    }

    /// A text field has the keyboard.
    fn typing(&self, window: &Window, cx: &gpui::App) -> bool {
        let h = self.hub.read(cx);
        [&self.name, &self.pw1, &self.pw2, &self.resume_pw, &self.search_server, &h.key_field, &h.url_field, &h.ghe_field].into_iter().any(|f| f.read(cx).has_focus(window))
            || self.picker.read(cx).has_focus(window, cx)
    }

    fn on_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = ev.keystroke.key.as_str();
        // A dialog over the flow answers for itself; only the warning about the key is ours.
        if self.confirm_skip.is_open() {
            if matches!(key, "escape" | "enter") {
                self.cancel_skip(cx);
                cx.stop_propagation();
            }
            return;
        }
        if modal_shown(window, cx) {
            return;
        }
        match key {
            "tab" if ev.keystroke.modifiers.shift => window.focus_prev(cx),
            "tab" => window.focus_next(cx),
            // On a control, Intro is its click.
            "enter" if self.focus.is_focused(window) => self.next(cx),
            // (an open list of devices closes first)
            "escape" if self.devices.take().is_some() => cx.notify(),
            "escape" => self.back(cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    /// The warning before going on without a recovery key.
    fn skip_dialog(&self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.confirm_skip.mounted() {
            return None;
        }
        let name = self.name_text(cx);
        Some(
            Dialog::new(folio_i18n::tr!("onb-skip-title"))
                .icon(IconName::TriangleAlert, true)
                .width(px(460.))
                .leaving(!self.confirm_skip.is_open())
                .epoch(self.confirm_skip.epoch())
                .on_backdrop_click(cx.listener(|this, _, _, cx| this.cancel_skip(cx)))
                .child(div().child(folio_i18n::tr!("onb-skip-body", name = name.as_str())))
                .child(div().text_color(t.text_muted).child(folio_i18n::tr!("onb-skip-later")))
                .action(DialogButton::new(folio_i18n::tr!("onb-btn-no-key")).kind(DialogButtonKind::Danger).on_click(cx.listener(|this, _, _, cx| this.skip_key(cx))))
                .action(DialogButton::new(folio_i18n::tr!("onb-skip-back")).kind(DialogButtonKind::Primary).on_click(cx.listener(|this, _, _, cx| this.cancel_skip(cx))))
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
        folio_i18n::tr!("onb-err-wrong-password")
    } else {
        folio_i18n::tr!("onb-err-with-reason", what = what, error = format!("{e:#}"))
    }
}

/// Whether the scene would draw the same.
fn same_scene(a: &SceneState, b: &SceneState) -> bool {
    a.part == b.part
        && a.settings == b.settings
        && a.name == b.name
        && a.icon == b.icon
        && (a.encrypted, a.password_ok, a.password_focus, a.password_shown, a.key_sheet) == (b.encrypted, b.password_ok, b.password_focus, b.password_shown, b.key_sheet)
        && a.skill == b.skill
        && (a.copies, a.copies_every_minutes, a.stays) == (b.copies, b.copies_every_minutes, b.stays)
        && (a.cloud, a.cloud_account) == (b.cloud, b.cloud_account)
        && (&a.meeting_model, &a.meeting_language, &a.meeting_keep) == (&b.meeting_model, &b.meeting_language, &b.meeting_keep)
        && (a.meeting_speakers, a.meeting_detect, a.meeting_float) == (b.meeting_speakers, b.meeting_detect, b.meeting_float)
        && (&a.brain_label, a.brain_cloud, a.act, a.rule) == (&b.brain_label, b.brain_cloud, b.act, b.rule)
        && (a.learn_notes, a.learn_meetings, a.learn_chats) == (b.learn_notes, b.learn_meetings, b.learn_chats)
}

impl Render for Onboarding {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        if !self.presence.mounted() {
            return div().into_any_element();
        }
        self.system = crate::prefs::system_appearance(window.appearance());
        let view = window.viewport_size();
        self.phone = t.phone.map(f32::from);
        self.narrow = view.width < px(1100.);
        self.short = view.height < px(660.);
        // The keyboard comes back when a sheet that had it goes (the consent of a provider).
        let covered = self.hub.read(cx).consent_open();
        if std::mem::replace(&mut self.covered, covered) && !covered && self.focus_request.is_none() && self.presence.is_open() {
            self.focus_request = Some(9);
        }
        if let Some(which) = self.focus_request.take() {
            let field = match which {
                0 => Some(&self.name),
                1 => Some(&self.pw1),
                3 => Some(&self.resume_pw),
                _ => None,
            };
            match field {
                Some(f) => f.update(cx, |f, cx| f.focus(window, cx)),
                None => window.focus(&self.focus, cx),
            }
        }
        self.sync_scene(window, cx);
        let content = self.content(&t, window, cx);
        let stage = self.scene.clone().update(cx, |s, cx| s.compose(content, window, cx));
        let root = div()
            .id("onb-root")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            // A click leaves the keyboard on what was clicked, where Intro would press it again.
            .capture_any_mouse_up(cx.listener(|_, _, window, cx| {
                cx.defer_in(window, |this, window, cx| {
                    if this.presence.is_open() && !this.typing(window, cx) && !modal_shown(window, cx) {
                        window.focus(&this.focus, cx);
                    }
                });
            }))
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .bg(t.bg_content)
            .font_family(t.sans.clone())
            .text_size(t.text_md)
            .text_color(t.text)
            .child(stage)
            .child(self.corner(&t, cx))
            .children(self.skip_dialog(&t, cx))
            .children(self.quick_dialog.as_ref().map(|(d, _)| d.clone()));
        if self.presence.is_open() {
            fade_in(root, replay_id("onb-root-in", self.presence.epoch()), &t).into_any_element()
        } else if self.handoff {
            // The hand-off: the first use shrinks a little and fades while Folio shows through.
            let still = t.reduce_motion || self.grown;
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

/// The notebook (if any) a first-run mark names, in this data folder.
pub fn mark_notebook(data: &Path, mark: Option<&FirstRunMark>) -> Option<NotebookInfo> {
    let id = mark?.notebook.as_deref()?;
    notebooks::list(data).into_iter().find(|n| n.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaving_a_step_as_it_was_keeps_the_place_of_the_first_use() {
        let was = Settings::default();
        let mut now = was.clone();
        now.reduce_motion = !was.reduce_motion;
        now.close_to_tray = !was.close_to_tray;
        now.auto_lock_minutes = None;
        now.week_start = 6;
        now.home.motion = !was.home.motion;
        now.first_run = Some(FirstRunMark { step: "device".into(), ..Default::default() });
        let back = put_back(&now, was.clone());
        assert_eq!(back.first_run, now.first_run);
        assert_eq!(Settings { first_run: was.first_run.clone(), ..back }, was);
    }

    #[test]
    fn the_step_counter_adapts_to_the_choice() {
        let nb = Mode::NewNotebook;
        assert_eq!(step_counter(&path(nb, true, false, false), Step::Name), Some((1, 4)));
        assert_eq!(step_counter(&path(nb, true, false, false), Step::Key), Some((4, 4)));
        assert_eq!(step_counter(&path(nb, true, false, false), Step::Done), None);
        assert_eq!(step_counter(&path(nb, false, false, false), Step::Protection), Some((2, 2)));
        assert_eq!(step_counter(&path(nb, false, false, false), Step::Done), None);
        // The password and key steps do not exist on the plain path.
        assert_eq!(step_counter(&path(nb, false, false, false), Step::Password), None);
    }

    #[test]
    fn the_first_use_ends_with_five_steps_of_settings_and_no_done_screen() {
        let fr = Mode::FirstRun;
        let last = [Step::Look, Step::Device, Step::Cloud, Step::Meet, Step::Quill];
        assert_eq!(step_counter(&path(fr, true, false, false), Step::Name), Some((1, 9)));
        assert_eq!(step_counter(&path(fr, true, false, false), Step::Quill), Some((9, 9)));
        assert_eq!(step_counter(&path(fr, false, false, false), Step::Look), Some((3, 7)));
        for (enc, imp) in [(true, false), (false, false), (true, true), (false, true)] {
            let p = path(fr, enc, imp, false);
            assert!(!p.contains(&Step::Done));
            assert_eq!(p[p.len() - 5..], last);
        }
        assert_eq!(path(fr, true, true, false)[0], Step::Import);
        assert_eq!(path(Mode::Replay, true, false, false), last);
        // with an account already, «Folio Cloud» is not asked
        assert_eq!(path(fr, false, true, true), [Step::Import, Step::Look, Step::Device, Step::Meet, Step::Quill]);
        // the welcome and Quill's introduction are not steps
        assert_eq!(step_counter(&path(fr, true, false, false), Step::Welcome), None);
        assert_eq!(step_counter(&path(fr, true, false, false), Step::Hello), None);
    }

    #[test]
    fn paths_end_on_the_done_screen() {
        assert_eq!(path(Mode::NewNotebook, true, false, false).last(), Some(&Step::Done));
        assert_eq!(path(Mode::NewNotebook, false, false, false), &[Step::Name, Step::Protection, Step::Done]);
        assert_eq!(path(Mode::NewNotebook, true, false, false).len(), 5);
    }

    #[test]
    fn mark_steps_round_trip() {
        for s in [Step::Name, Step::Protection, Step::Password, Step::Key, Step::Look, Step::Device, Step::Cloud, Step::Meet, Step::Quill] {
            assert_eq!(Step::from_key(s.key()), Some(s));
        }
        // someone who closed Folio in the old «Extras» goes on at its first half
        assert_eq!(Step::from_key("extras"), Some(Step::Meet));
        assert_eq!(Step::from_key("welcome"), None);
    }

    #[test]
    fn continue_and_back_go_tab_by_tab() {
        for (step, n) in [(Step::Look, 4), (Step::Device, 4), (Step::Meet, 3), (Step::Quill, 3)] {
            let tabs = tab_names(step, true, true).len();
            assert_eq!(tabs, n, "{step:?}");
            let walk = |from: usize, forward: bool| {
                let mut seen = vec![from];
                while let Some(i) = turned(seen[seen.len() - 1], tabs, forward) {
                    seen.push(i);
                }
                seen
            };
            assert_eq!(walk(0, true), (0..n).collect::<Vec<_>>(), "every tab is seen before the step is left");
            assert_eq!(walk(n - 1, false), (0..n).rev().collect::<Vec<_>>());
        }
        // a step without tabs is left at once, both ways
        assert_eq!(turned(0, tab_names(Step::Name, true, true).len(), true), None);
        assert_eq!(turned(0, 0, false), None);
    }

    #[test]
    fn the_lock_tab_is_only_for_an_encrypted_notebook() {
        assert_eq!(tab_names(Step::Device, true, true), ["Copias", "Bloqueo", "Sistema", "Buscador"]);
        assert_eq!(tab_names(Step::Device, true, false), ["Copias", "Sistema", "Buscador"]);
        assert_eq!(device_panes(true, false)[1], DevicePane::System);
        // replay with no notebook open
        assert_eq!(tab_names(Step::Device, false, false), ["Sistema", "Buscador"]);
    }

    #[test]
    fn the_stretch_of_a_step_fills_with_its_tabs() {
        assert_eq!(stretch(0, 2, 0, 4), 1.);
        assert_eq!(stretch(3, 2, 3, 4), 0.);
        assert_eq!((0..4).map(|tab| stretch(2, 2, tab, 4)).collect::<Vec<_>>(), [0.25, 0.5, 0.75, 1.]);
        assert_eq!(stretch(1, 1, 0, 0), 1.);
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
