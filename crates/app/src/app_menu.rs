//! Folio's one menu, defined once (dueño, 2026-12-19; maqueta `crates/ui/mockup/marco/`).
//! macOS: the menu bar at the top of the screen and the Dock menu. Windows and Linux: the «≡» button of
//! the title bar (`app_menu_ui.rs`, also F10). Same entries, same actions, same shortcuts everywhere.
//!
//! Interface used by the title bar (`titlebar.rs`, `chrome.rs`, `main.rs`):
//! - [`install`]: once at start-up (global actions, macOS menu bar and Dock menu).
//! - [`bind`]: on the root element of the main window, every frame (window-level actions; keeps the
//!   macOS menu bar in step with the app's state).
//!
//! Every entry is an action. The main window handles them on its root ([`bind`]); when no window of
//! Folio is in front (macOS: hidden to the menu bar, or a click in the Dock menu), the global handler
//! of [`install`] shows the main window and does the same ([`perform`]). The shortcuts are never written
//! here: macOS reads them from the keymap, and the «≡» menu shows the keymap's too ([`shortcut_of`]).

use web_time::Instant;

use gpui::{
    Action, App, Context, Div, InteractiveElement, KeyBinding, Keymap, Keystroke, OsAction,
    Pixels, Point, SharedString, SystemMenuType, Window, WindowHandle, actions, point, px,
};

use folio_ui::motion::Presence;

use crate::app::{Dest, FolioApp, ROOT_CONTEXT};
use crate::prefs::AppearancePref;
use crate::screens::MainView;

actions!(
    folio_menu,
    [
        ToggleAppMenu,
        NewNotebook,
        ImportPages,
        ImportNotebook,
        RestoreBackup,
        ExportPage,
        BackupNow,
        PanelOutline,
        PanelHistory,
        PanelTalk,
        ThemeSystem,
        ThemeLight,
        ThemeDark,
        ThemeOled,
        ToggleFullScreen,
        SizeUp,
        SizeDown,
        SizeReset,
        GoHome,
        GoTasks,
        GoCalendar,
        GoMeetings,
        AskAnywhere,
        RecordMeeting,
        PauseMeeting,
        ResumeMeeting,
        ToggleMicMute,
        ShowMeetingPopup,
        OpenMeetingPage,
        StopMeeting,
        ReleaseNotes,
        ReportBug,
        RequestFeature,
        OpenLogs,
        About,
        InstallWeb,
        CheckUpdates,
        Quit,
        Hide,
        HideOthers,
        ShowAll,
        Minimize,
        Zoom,
        BringAllToFront,
    ]
);

/// «Cambiar de libreta»: open this notebook.
#[derive(Clone, PartialEq, Debug, gpui::Action)]
#[action(namespace = folio_menu, no_json)]
pub struct SwitchNotebook {
    pub id: String,
}

/// The menu's own keys. The rest of the shortcuts it shows are the app's (`app::bind_keys` and friends).
pub fn bind_keys(cx: &mut App) {
    if cfg!(target_os = "macos") {
        // What every Mac app answers to; the menu bar shows them.
        cx.bind_keys([
            KeyBinding::new("cmd-q", Quit, None),
            KeyBinding::new("cmd-h", Hide, None),
            KeyBinding::new("alt-cmd-h", HideOthers, None),
            KeyBinding::new("cmd-m", Minimize, None),
            KeyBinding::new("ctrl-cmd-f", ToggleFullScreen, None),
        ]);
    } else {
        cx.bind_keys([KeyBinding::new("f10", ToggleAppMenu, Some(ROOT_CONTEXT)), KeyBinding::new("shift-f11", ToggleFullScreen, Some(ROOT_CONTEXT))]);
    }
    // The size of the interface, with the keys of a browser («=» is the key of «+» where it needs Shift). The first
    // of each is the one the menu shows.
    cx.bind_keys([
        KeyBinding::new(crate::keys::cmd!("+"), SizeUp, Some(ROOT_CONTEXT)),
        KeyBinding::new(crate::keys::cmd!("="), SizeUp, Some(ROOT_CONTEXT)),
        KeyBinding::new(crate::keys::cmd!("shift-+"), SizeUp, Some(ROOT_CONTEXT)),
        KeyBinding::new(crate::keys::cmd!("-"), SizeDown, Some(ROOT_CONTEXT)),
        KeyBinding::new(crate::keys::cmd!("0"), SizeReset, Some(ROOT_CONTEXT)),
    ]);
}

// -- the definition -------------------------------------------------------------------------------

/// One row of a menu.
pub enum Entry {
    Item(Item),
    /// A submenu (macOS) or, in the «≡» menu, a group under a heading inside its parent.
    Sub(SharedString, Vec<Entry>),
    Sep,
    /// macOS «Servicios».
    Services,
}

pub struct Item {
    pub label: SharedString,
    pub action: Box<dyn Action>,
    /// Copy, Paste…: macOS routes them to the focused text natively.
    pub os: Option<OsAction>,
    pub checked: bool,
    pub disabled: bool,
}

impl Entry {
    fn checked(mut self, on: bool) -> Self {
        if let Entry::Item(i) = &mut self {
            i.checked = on;
        }
        self
    }
    fn off(mut self, off: bool) -> Self {
        if let Entry::Item(i) = &mut self {
            i.disabled = off;
        }
        self
    }
    fn os(mut self, os: OsAction) -> Self {
        if let Entry::Item(i) = &mut self {
            i.os = Some(os);
        }
        self
    }
    #[cfg(test)]
    pub fn label(&self) -> Option<&SharedString> {
        match self {
            Entry::Item(i) => Some(&i.label),
            Entry::Sub(l, _) => Some(l),
            _ => None,
        }
    }
}

fn it(label: impl Into<SharedString>, action: impl Action) -> Entry {
    Entry::Item(Item { label: label.into(), action: Box::new(action), os: None, checked: false, disabled: false })
}

fn sub(label: &'static str, entries: Vec<Entry>) -> Entry {
    Entry::Sub(label.into(), entries)
}

/// A menu of the macOS menu bar; the «≡» menu shows those that are not `mac_only` as its first rows.
pub struct Top {
    pub name: &'static str,
    pub mac_only: bool,
    pub entries: Vec<Entry>,
}

/// What the menus show that changes: the macOS menu bar is rebuilt only when this changes.
#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub mac: bool,
    /// (id, name) of every notebook.
    pub notebooks: Vec<(String, String)>,
    pub current: Option<String>,
    /// A notebook is open and unlocked (not the in-memory demo).
    pub notebook: bool,
    /// A page is shown (exporting it, the right panel, modo zen).
    pub page: bool,
    pub tab: bool,
    /// The right panel's open section.
    pub panel: Option<usize>,
    /// The notebook is shared: there is somebody to talk to.
    pub talk: bool,
    pub theme: AppearancePref,
    pub zen: bool,
    pub back: bool,
    pub forward: bool,
    pub can_lock: bool,
    /// A meeting records, is processing or is being stored: no new one.
    pub meeting_busy: bool,
    pub meeting: Option<Meeting>,
    /// Quill can be asked over any program (`assist`).
    pub anywhere: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Meeting {
    pub paused: bool,
    /// None: the microphone is not recorded.
    pub mic_muted: Option<bool>,
    pub popup: bool,
}

impl State {
    pub fn of(app: &FolioApp, notebooks: Vec<(String, String)>) -> Self {
        let unlocked = app.db.is_some() && !app.is_locked();
        let page = app.page_chrome() && app.current_page_id().is_some();
        let meeting = app.meet.live.as_ref().filter(|l| l.is_active()).map(|l| Meeting {
            paused: l.phase == crate::meeting_live::Phase::Paused,
            mic_muted: l.mic_on.then_some(l.mic_muted),
            popup: app.meet_popup().is_some(),
        });
        Self {
            mac: cfg!(target_os = "macos"),
            notebooks,
            current: app.notebook_id.clone(),
            notebook: unlocked && !app.in_memory,
            page,
            tab: app.tabs.active_index().is_some() || matches!(app.screens.main, crate::screens::MainView::Notebooks | crate::screens::MainView::Templates | crate::screens::MainView::Music | crate::screens::MainView::Settings),
            talk: app.talk_here(),
            panel: (app.panel.is_open() && app.page_chrome()).then_some(app.panel_tab),
            theme: app.settings.appearance,
            zen: app.zen.is_some(),
            back: app.nav.can_back(),
            forward: app.nav.can_forward(),
            // The same rule as the tray's «Bloquear ahora» (`shell.rs`).
            can_lock: unlocked && app.current_is_encrypted() && !app.meet.busy() && !app.sec.busy,
            anywhere: crate::assist::enabled(),
            meeting_busy: app.meet.busy(),
            meeting,
        }
    }
}

/// In a browser there is nothing to update, no folder to open and no program to quit.
const WEB: bool = cfg!(target_arch = "wasm32");

/// Every menu, in the order of the macOS menu bar.
pub fn menus(s: &State) -> Vec<Top> {
    let nb = !s.notebook;
    let notebooks = s.notebooks.iter().map(|(id, name)| it(name.clone(), SwitchNotebook { id: id.clone() }).checked(s.current.as_deref() == Some(id))).collect();
    let panel = |label: &'static str, tab: usize, a: Box<dyn Action>| {
        Entry::Item(Item { label: label.into(), action: a, os: None, checked: s.panel == Some(tab), disabled: !s.page })
    };
    let mut side = vec![
        panel(folio_i18n::tr_static!("shell-menu-outline"), 0, Box::new(PanelOutline)),
        panel(folio_i18n::tr_static!("shell-menu-history"), crate::side_screens::TAB_HISTORY, Box::new(PanelHistory)),
    ];
    if s.talk {
        side.push(panel(folio_i18n::tr_static!("cloud-talk-title"), crate::cloud::talk::TAB_TALK, Box::new(PanelTalk)));
    }
    let mut view = vec![
        sub(folio_i18n::tr_static!("shell-menu-right-panel"), side),
        Entry::Sep,
        sub(
            folio_i18n::tr_static!("shell-menu-theme"),
            vec![
                it(folio_i18n::tr_static!("shell-menu-like-the-system"), ThemeSystem).checked(s.theme == AppearancePref::System),
                it(folio_i18n::tr_static!("shell-menu-light"), ThemeLight).checked(s.theme == AppearancePref::Light),
                it(folio_i18n::tr_static!("shell-menu-dark"), ThemeDark).checked(s.theme == AppearancePref::Dark),
                it(folio_i18n::tr_static!("shell-settings-theme-oled"), ThemeOled).checked(s.theme == AppearancePref::Oled),
            ],
        ),
        Entry::Sep,
        it(folio_i18n::tr_static!("shell-menu-zen-mode"), crate::app::ToggleZen).checked(s.zen).off(!s.page && !s.zen),
    ];
    view.extend([
        it(folio_i18n::tr_static!("shell-menu-full-screen"), ToggleFullScreen),
        Entry::Sep,
        it(folio_i18n::tr_static!("shell-menu-size-up"), SizeUp),
        it(folio_i18n::tr_static!("shell-menu-size-down"), SizeDown),
        it(folio_i18n::tr_static!("shell-menu-size-reset"), SizeReset),
    ]);
    let meeting = match &s.meeting {
        Some(m) => vec![
            if m.paused { it(folio_i18n::tr_static!("shell-menu-resume-recording"), ResumeMeeting) } else { it(folio_i18n::tr_static!("shell-menu-pause-recording"), PauseMeeting) },
            it(folio_i18n::tr_static!("shell-menu-add-marker"), crate::meetings_glue::AddMeetingBookmark),
            match m.mic_muted {
                Some(true) => it(folio_i18n::tr_static!("shell-menu-unmute-microphone"), ToggleMicMute),
                _ => it(folio_i18n::tr_static!("shell-menu-mute-microphone"), ToggleMicMute).off(m.mic_muted.is_none()),
            },
            Entry::Sep,
            it(folio_i18n::tr_static!("shell-menu-show-floating-window"), ShowMeetingPopup).off(m.popup),
            it(folio_i18n::tr_static!("shell-menu-go-to-the-meeting-page"), OpenMeetingPage),
            Entry::Sep,
            it(folio_i18n::tr_static!("shell-menu-stop"), StopMeeting),
        ],
        None => vec![
            it(folio_i18n::tr_static!("shell-menu-record-meeting"), RecordMeeting).off(nb || s.meeting_busy),
            Entry::Sep,
            it(folio_i18n::tr_static!("shell-menu-pause-recording"), PauseMeeting).off(true),
            it(folio_i18n::tr_static!("shell-menu-add-marker"), crate::meetings_glue::AddMeetingBookmark).off(true),
            it(folio_i18n::tr_static!("shell-menu-stop"), StopMeeting).off(true),
        ],
    };
    vec![
        Top {
            name: "Folio",
            mac_only: true,
            entries: vec![
                it(folio_i18n::tr_static!("shell-menu-about-folio"), About),
                it(folio_i18n::tr_static!("shell-menu-check-for-updates"), CheckUpdates),
                Entry::Sep,
                it(folio_i18n::tr_static!("shell-menu-settings"), crate::lock::OpenSettings),
                Entry::Sep,
                Entry::Services,
                Entry::Sep,
                it(folio_i18n::tr_static!("shell-menu-hide-folio"), Hide),
                it(folio_i18n::tr_static!("shell-menu-hide-others"), HideOthers),
                it(folio_i18n::tr_static!("shell-menu-show-all"), ShowAll),
                Entry::Sep,
                it(folio_i18n::tr_static!("shell-menu-quit-folio"), Quit),
            ],
        },
        Top {
            name: folio_i18n::tr_static!("shell-menu-file"),
            mac_only: false,
            entries: vec![
                it(folio_i18n::tr_static!("shell-menu-new-page"), crate::app::NewPage).off(nb),
                it(folio_i18n::tr_static!("shell-menu-quick-capture"), crate::capture::QuickTask).off(nb),
                Entry::Sep,
                it(folio_i18n::tr_static!("shell-menu-new-notebook"), NewNotebook),
                sub(folio_i18n::tr_static!("shell-menu-switch-notebook"), notebooks),
                Entry::Sep,
                sub(
                    folio_i18n::tr_static!("shell-menu-import"),
                    vec![
                        it(folio_i18n::tr_static!("shell-menu-pages-into-this-notebook"), ImportPages).off(nb),
                        it(folio_i18n::tr_static!("shell-menu-new-notebook-notion-onenote-obsidian"), ImportNotebook),
                        it(folio_i18n::tr_static!("shell-menu-backup-foliobackup"), RestoreBackup),
                    ],
                ),
                it(folio_i18n::tr_static!("shell-menu-export-page"), ExportPage).off(!s.page || nb),
                it(folio_i18n::tr_static!("shell-menu-back-up-now"), BackupNow).off(nb),
                Entry::Sep,
                it(folio_i18n::tr_static!("shell-menu-close-tab"), crate::app::CloseTab).off(!s.tab),
                it(folio_i18n::tr_static!("shell-menu-lock-notebook"), crate::lock::LockNow).off(!s.can_lock),
            ],
        },
        Top {
            name: folio_i18n::tr_static!("shell-menu-edit"),
            mac_only: false,
            entries: vec![
                it(folio_i18n::tr_static!("shell-menu-undo"), crate::page::Undo).os(OsAction::Undo),
                it(folio_i18n::tr_static!("shell-menu-redo"), crate::page::Redo).os(OsAction::Redo),
                Entry::Sep,
                it(folio_i18n::tr_static!("shell-menu-cut"), crate::editor::Cut).os(OsAction::Cut),
                it(folio_i18n::tr_static!("shell-menu-copy"), crate::editor::Copy).os(OsAction::Copy),
                it(folio_i18n::tr_static!("shell-menu-paste"), crate::editor::Paste).os(OsAction::Paste),
                it(folio_i18n::tr_static!("shell-menu-select-all"), crate::editor::SelectAll).os(OsAction::SelectAll),
                Entry::Sep,
                it(folio_i18n::tr_static!("shell-menu-search-folio"), crate::app::OpenSearch).off(nb),
            ],
        },
        Top { name: folio_i18n::tr_static!("shell-menu-view"), mac_only: false, entries: view },
        Top {
            name: folio_i18n::tr_static!("shell-menu-go"),
            mac_only: false,
            entries: vec![
                it(folio_i18n::tr_static!("shell-menu-back"), crate::app::NavBack).off(!s.back),
                it(folio_i18n::tr_static!("shell-menu-forward"), crate::app::NavForward).off(!s.forward),
                Entry::Sep,
                it(folio_i18n::tr_static!("shell-menu-home"), GoHome).off(nb),
                it(folio_i18n::tr_static!("shell-menu-tasks"), GoTasks).off(nb),
                it(folio_i18n::tr_static!("shell-menu-calendar"), GoCalendar).off(nb),
                it(folio_i18n::tr_static!("shell-menu-meetings"), GoMeetings).off(nb),
                Entry::Sep,
                it(folio_i18n::tr_static!("shell-menu-next-tab"), crate::app::NextTab).off(!s.tab),
                it(folio_i18n::tr_static!("shell-menu-previous-tab"), crate::app::PrevTab).off(!s.tab),
                Entry::Sep,
                it(folio_i18n::tr_static!("shell-menu-ask-quill"), crate::app::ToggleQuill).off(nb),
                it(folio_i18n::tr_static!("assist-pc-on"), AskAnywhere).off(!s.anywhere),
            ],
        },
        Top { name: folio_i18n::tr_static!("shell-menu-meeting"), mac_only: false, entries: meeting },
        Top {
            name: folio_i18n::tr_static!("shell-menu-window"),
            mac_only: true,
            entries: vec![
                it(folio_i18n::tr_static!("shell-menu-minimize"), Minimize),
                it(folio_i18n::tr_static!("shell-menu-zoom"), Zoom),
                Entry::Sep,
                it(folio_i18n::tr_static!("shell-menu-meeting-floating-window"), ShowMeetingPopup).off(s.meeting.as_ref().is_none_or(|m| m.popup)),
                Entry::Sep,
                it(folio_i18n::tr_static!("shell-menu-bring-all-to-front"), BringAllToFront),
            ],
        },
        Top {
            name: folio_i18n::tr_static!("shell-menu-help"),
            mac_only: false,
            entries: vec![
                it(folio_i18n::tr_static!("shell-menu-release-notes"), ReleaseNotes),
                Entry::Sep,
                it(folio_i18n::tr_static!("shell-menu-report-a-bug"), ReportBug),
                it(folio_i18n::tr_static!("shell-menu-request-a-feature"), RequestFeature),
                it(folio_i18n::tr_static!("shell-menu-open-logs-folder"), OpenLogs),
            ]
            .into_iter()
            .take(if WEB { 4 } else { 5 })
            .collect(),
        },
    ]
}

/// The «≡» menu of Windows and Linux: the same menus, then what macOS keeps in its «Folio» menu.
pub fn hamburger(s: &State) -> Vec<Entry> {
    let mut out: Vec<Entry> = menus(s).into_iter().filter(|t| !t.mac_only).map(|t| Entry::Sub(t.name.into(), t.entries)).collect();
    out.extend([
        Entry::Sep,
        it(folio_i18n::tr_static!("shell-menu-settings"), crate::lock::OpenSettings),
    ]);
    if !WEB {
        out.push(it(folio_i18n::tr_static!("shell-menu-check-for-updates"), CheckUpdates));
    }
    out.push(it(folio_i18n::tr_static!("shell-menu-about-folio"), About));
    if crate::desktop_only::can_install() {
        out.extend([Entry::Sep, it(folio_i18n::tr_static!("shell-menu-install-web"), InstallWeb)]);
    }
    if !WEB {
        out.extend([Entry::Sep, it(folio_i18n::tr_static!("shell-menu-quit-folio"), Quit)]);
    }
    out
}

/// The Dock menu of macOS.
pub fn dock(s: &State) -> Vec<Entry> {
    vec![
        it(folio_i18n::tr_static!("shell-menu-new-page"), crate::app::NewPage),
        it(folio_i18n::tr_static!("shell-menu-quick-capture"), crate::capture::QuickTask),
        if s.meeting.is_some() { it(folio_i18n::tr_static!("shell-menu-stop-meeting"), StopMeeting) } else { it(folio_i18n::tr_static!("shell-menu-record-meeting"), RecordMeeting) },
        if s.anywhere { it(folio_i18n::tr_static!("assist-pc-menu"), AskAnywhere) } else { it(folio_i18n::tr_static!("shell-menu-ask-quill"), crate::app::ToggleQuill) },
    ]
}

// -- shortcuts ------------------------------------------------------------------------------------

/// The shortcut of `action` as the app writes it (Ctrl+N, ⌘N): the keymap's first binding (the one the
/// macOS menu bar shows too), only single keystrokes. Never invented: no binding, no text.
pub fn shortcut_of(keymap: &Keymap, action: &dyn Action, mac: bool) -> Option<String> {
    let b = keymap.bindings_for_action(action).next()?;
    match b.keystrokes() {
        [k] => Some(keys_text(k.inner(), mac)),
        _ => None,
    }
}

pub(crate) fn keys_text(k: &Keystroke, mac: bool) -> String {
    let os = if mac { crate::wording::Os::MacOs } else { crate::wording::Os::Windows };
    crate::wording::shortcut_for(os, &key_names(k, mac))
}

/// `Mod+Mayús+T`, as `wording` reads it.
pub(crate) fn key_names(k: &Keystroke, mac: bool) -> String {
    let m = &k.modifiers;
    let mut parts: Vec<String> = Vec::new();
    if m.control {
        parts.push(if mac { "⌃" } else { "Mod" }.into());
    }
    if m.alt {
        parts.push("Alt".into());
    }
    if m.shift {
        parts.push("Mayús".into());
    }
    if m.platform {
        parts.push(if mac { "Mod" } else { "Win" }.into());
    }
    let key = match k.key.as_str() {
        "left" => "←".to_string(),
        "right" => "→".to_string(),
        "up" => "↑".to_string(),
        "down" => "↓".to_string(),
        "escape" => "Esc".to_string(),
        "enter" => "Intro".to_string(),
        "tab" => if mac { "⇥".to_string() } else { "Tab".to_string() },
        k if k.chars().count() == 1 => k.to_uppercase(),
        k if k.starts_with('f') && k[1..].chars().all(|c| c.is_ascii_digit()) => k.to_uppercase(),
        k => {
            let mut c = k.chars();
            c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
        }
    };
    parts.push(key);
    parts.join("+")
}

/// The shortcuts are others: the menus say them too.
pub fn rebuild(cx: &mut App) {
    cx.defer(|cx| {
        let Some(main) = crate::shell::main_window(cx) else { return };
        main.update(cx, |app, _, cx| {
            app.app_menu.shown = None;
            cx.notify();
        })
        .ok();
    });
}

// -- the «≡» menu's state -------------------------------------------------------------------------

/// The «≡» menu (Windows, Linux) and what the macOS menu bar last showed.
pub struct AppMenu {
    pub(crate) presence: Presence,
    /// Top-left corner of the open menu.
    pub(crate) at: Point<Pixels>,
    /// Where F10 opens it: under the last click on the «≡» button.
    pub(crate) anchor: Option<Point<Pixels>>,
    /// The top-level row whose entries are shown next to it.
    pub(crate) sub: Option<usize>,
    /// The row chosen with the keyboard: (0, row of the top level) or (1, row of the open group).
    pub(crate) hi: Option<(u8, usize)>,
    /// The editing actions (Copiar…) the focused element answers to, read when the menu opened.
    pub(crate) edit_ok: Vec<std::any::TypeId>,
    pub(crate) notebooks: Vec<(String, String)>,
    /// When a click outside closed it: the click on «≡» that closes it must not open it again.
    pub(crate) dismissed: Option<Instant>,
    /// macOS: the state the menu bar shows, and the notebook it listed the notebooks for.
    pub(crate) shown: Option<State>,
    listed_for: Option<(Option<String>, SharedString)>,
}

impl AppMenu {
    pub fn new() -> Self {
        Self {
            presence: Presence::new(false),
            at: point(px(0.), px(0.)),
            anchor: None,
            sub: None,
            hi: None,
            edit_ok: Vec::new(),
            notebooks: Vec::new(),
            dismissed: None,
            shown: None,
            listed_for: None,
        }
    }
}

fn notebook_list(app: &FolioApp) -> Vec<(String, String)> {
    app.data_dir_for_menu().map(|d| crate::notebooks::list(&d)).unwrap_or_default().into_iter().map(|n| (n.id, n.name)).collect()
}

/// The editing actions whose availability decides whether the «≡» rows are enabled.
pub(crate) fn edit_actions() -> [Box<dyn Action>; 6] {
    [
        Box::new(crate::page::Undo),
        Box::new(crate::page::Redo),
        Box::new(crate::editor::Cut),
        Box::new(crate::editor::Copy),
        Box::new(crate::editor::Paste),
        Box::new(crate::editor::SelectAll),
    ]
}

impl FolioApp {
    /// The state the menus show now (the notebook list is the one read when it last changed).
    pub(crate) fn app_menu_state(&self) -> State {
        State::of(self, self.app_menu.notebooks.clone())
    }

    /// Open the «≡» menu at `at` (None: where F10 opens it).
    pub(crate) fn app_menu_open(&mut self, at: Option<Point<Pixels>>, window: &mut Window, cx: &mut Context<Self>) {
        if cfg!(target_os = "macos") {
            return;
        }
        let t = folio_ui::tokens(cx).clone();
        self.app_menu.at = at.or(self.app_menu.anchor).unwrap_or(point(t.space_2, px(40.)));
        if at.is_some() {
            self.app_menu.anchor = at;
        }
        self.app_menu.notebooks = notebook_list(self);
        // The focus stays where it is (an editor keeps its selection for Copiar); the keys reach the
        // menu through the interceptor of `install`.
        self.app_menu.edit_ok = match window.focused(cx) {
            Some(f) => edit_actions().iter().filter(|a| window.is_action_available_in(a.as_ref(), &f, cx)).map(|a| a.as_any().type_id()).collect(),
            None => Vec::new(),
        };
        self.app_menu.sub = None;
        self.app_menu.hi = None;
        if self.app_menu.presence.is_open() {
            self.app_menu.presence.set(false, web_time::Duration::ZERO, cx);
        }
        self.app_menu.presence.set(true, t.motion_base, cx);
        crate::diag::debug("menu: opened", &[]);
        cx.notify();
    }

    pub(crate) fn app_menu_close(&mut self, cx: &mut Context<Self>) {
        if self.app_menu.presence.is_open() {
            let hold = folio_ui::tokens(cx).motion_base;
            self.app_menu.presence.set(false, hold, cx);
            cx.notify();
        }
    }

    pub(crate) fn app_menu_toggle(&mut self, at: Option<Point<Pixels>>, window: &mut Window, cx: &mut Context<Self>) {
        if self.app_menu.presence.is_open() {
            self.app_menu_close(cx);
        } else {
            self.app_menu_open(at, window, cx);
        }
    }

    /// A row of the «≡» menu was chosen: close it and send the action to the focused element (an
    /// editor for Copiar; the window's root for the rest).
    pub(crate) fn app_menu_run(&mut self, action: Box<dyn Action>, window: &mut Window, cx: &mut Context<Self>) {
        self.app_menu_close(cx);
        window.dispatch_action(action, cx);
    }

    /// macOS: rebuild the menu bar and the Dock menu when what they show changed.
    fn app_menu_sync(&mut self, cx: &mut Context<Self>) {
        let key = (self.notebook_id.clone(), self.notebook_name.clone());
        if self.app_menu.listed_for.as_ref() != Some(&key) {
            // ponytail: re-read only when the open notebook changes; a notebook renamed elsewhere shows
            // its old name until then.
            self.app_menu.notebooks = notebook_list(self);
            self.app_menu.listed_for = Some(key);
        }
        let s = self.app_menu_state();
        if self.app_menu.shown.as_ref() == Some(&s) {
            return;
        }
        cx.set_menus(menus(&s).into_iter().map(|t| gpui::Menu::new(t.name).items(t.entries.into_iter().map(to_os))));
        cx.set_dock_menu(dock(&s).into_iter().map(to_os).collect());
        self.app_menu.shown = Some(s);
    }
}

fn to_os(e: Entry) -> gpui::MenuItem {
    match e {
        Entry::Sep => gpui::MenuItem::separator(),
        Entry::Services => gpui::MenuItem::os_submenu(folio_i18n::tr!("shell-menu-services"), SystemMenuType::Services),
        Entry::Sub(label, entries) => gpui::MenuItem::submenu(gpui::Menu::new(label).items(entries.into_iter().map(to_os))),
        Entry::Item(i) => gpui::MenuItem::Action { name: i.label, action: i.action, os_action: i.os, checked: i.checked, disabled: i.disabled },
    }
}

// -- doing what an entry says ---------------------------------------------------------------------

/// Carry out a menu action on the main window. Also the actions of the app the menu shows (Nueva
/// página…), for when they arrive without the main window in front (see [`install`]).
pub(crate) fn perform(app: &mut FolioApp, a: &dyn Action, window: &mut Window, cx: &mut Context<FolioApp>) {
    use crate::meeting_page::LiveCmd;
    crate::diag::debug("menu: action", &[("action", a.name().into())]);
    let any = a.as_any();
    let is = |t: std::any::TypeId| any.type_id() == t;
    macro_rules! on {
        ($t:ty) => {
            is(std::any::TypeId::of::<$t>())
        };
    }
    let go = |app: &mut FolioApp, view: MainView, window: &mut Window, cx: &mut Context<FolioApp>| {
        app.show_main(view, cx);
        // As the sidebar does: the task list takes the keyboard.
        if view == MainView::Tasks {
            let focus = gpui::Focusable::focus_handle(app.screens.tasks.read(cx), cx);
            window.focus(&focus, cx);
        }
    };
    let panel = |app: &mut FolioApp, tab: usize, cx: &mut Context<FolioApp>| {
        if app.page_chrome() {
            app.rail_select(tab, cx);
        }
    };
    let theme = |app: &mut FolioApp, p: AppearancePref, window: &mut Window, cx: &mut Context<FolioApp>| app.update_settings(window, |s| s.appearance = p, cx);
    // Compacto, Normal, Grande: one step, or back to the usual one.
    let size = |app: &mut FolioApp, by: Option<i32>, window: &mut Window, cx: &mut Context<FolioApp>| {
        app.update_settings(window, |s| s.density = by.map_or_else(Default::default, |by| crate::prefs::density_step(s.density, by)), cx)
    };
    if let Some(s) = any.downcast_ref::<SwitchNotebook>() {
        if app.notebook_id.as_deref() != Some(s.id.as_str()) {
            app.switch_notebook(&s.id, cx);
        }
    } else if on!(NewNotebook) {
        app.show_onboarding(false, cx);
    } else if on!(ImportPages) {
        app.open_import(cx);
    } else if on!(ImportNotebook) {
        app.open_import_new(cx);
    } else if on!(RestoreBackup) {
        app.pick_backup_file(cx);
    } else if on!(ExportPage) {
        if let Some(id) = app.current_page_id().map(str::to_string) {
            app.open_export(Some(&id), cx);
        }
    } else if on!(BackupNow) {
        app.backup_action(crate::backups::BackupAction::CreateNow, cx);
    } else if on!(PanelOutline) {
        panel(app, 0, cx);
    } else if on!(PanelHistory) {
        panel(app, crate::side_screens::TAB_HISTORY, cx);
    } else if on!(PanelTalk) {
        panel(app, crate::cloud::talk::TAB_TALK, cx);
    } else if on!(ThemeSystem) {
        theme(app, AppearancePref::System, window, cx);
    } else if on!(ThemeLight) {
        theme(app, AppearancePref::Light, window, cx);
    } else if on!(ThemeDark) {
        theme(app, AppearancePref::Dark, window, cx);
    } else if on!(ThemeOled) {
        theme(app, AppearancePref::Oled, window, cx);
    } else if on!(ToggleFullScreen) {
        window.toggle_fullscreen();
    } else if on!(SizeUp) {
        size(app, Some(1), window, cx);
    } else if on!(SizeDown) {
        size(app, Some(-1), window, cx);
    } else if on!(SizeReset) {
        size(app, None, window, cx);
    } else if on!(GoHome) {
        go(app, MainView::Home, window, cx);
    } else if on!(GoTasks) {
        go(app, MainView::Tasks, window, cx);
    } else if on!(GoCalendar) {
        go(app, MainView::Calendar, window, cx);
    } else if on!(AskAnywhere) {
        cx.defer(crate::assist::toggle);
    } else if on!(GoMeetings) {
        app.show_meetings(cx);
    } else if on!(RecordMeeting) {
        if !app.meet.busy() {
            app.meet_open_sheet(cx);
        }
    } else if on!(PauseMeeting) {
        app.meet_live_cmd(LiveCmd::Pause, cx);
    } else if on!(ResumeMeeting) {
        app.meet_live_cmd(LiveCmd::Resume, cx);
    } else if on!(ToggleMicMute) {
        if let Some(muted) = app.meet.live.as_ref().map(|l| l.mic_muted) {
            app.meet_live_cmd(LiveCmd::Mute { mic: true, on: !muted }, cx);
        }
    } else if on!(ShowMeetingPopup) {
        if app.meet_popup().is_none() && app.meet.is_recording() {
            app.meet_open_popup(false, cx);
        }
    } else if on!(OpenMeetingPage) {
        app.meet_open_live(cx);
    } else if on!(StopMeeting) {
        app.meet_live_cmd(LiveCmd::Stop, cx);
    } else if on!(ReleaseNotes) {
        crate::kinds::open_url(cx, folio_update::updater::RELEASES_PAGE_URL);
    } else if on!(ReportBug) {
        crate::kinds::open_url(cx, &crate::crash::issue_url(&crate::crash::facts()));
    } else if on!(RequestFeature) {
        crate::kinds::open_url(cx, &format!("{}?template=peticion.yml", crate::crash::ISSUES_URL));
    } else if on!(OpenLogs) {
        match crate::crash::data_dir() {
            Some(data) => {
                let logs = crate::crash::logs_dir(&data);
                let _ = folio_store::fs::create_dir_all(&logs);
                crate::kinds::open_path(cx, &logs);
            }
            None => app.toast_info(folio_i18n::tr!("shell-menu-no-data-folder"), cx),
        }
    } else if on!(InstallWeb) {
        crate::desktop_only::install();
    } else if on!(About) {
        app.open_update_settings(cx);
    } else if on!(CheckUpdates) {
        app.open_update_settings(cx);
        app.update_action(crate::updates::UpdateAction::CheckNow, cx);
    } else if on!(Minimize) {
        window.minimize_window();
    } else if on!(Zoom) {
        window.zoom_window();
    } else if on!(ToggleAppMenu) {
        app.app_menu_toggle(None, window, cx);
    // The app's own actions (handled on the root by `chrome.rs` when the window is in front).
    } else if on!(crate::app::NewPage) {
        app.new_page(None, Dest::NewTab, cx);
    } else if on!(crate::capture::QuickTask) {
        app.quick_task_action(window, cx);
    } else if on!(crate::app::OpenSearch) {
        app.open_search(window, cx);
    } else if on!(crate::app::ToggleQuill) {
        app.quill_toggle(cx);
    } else if on!(crate::app::CloseTab) {
        if let Some(i) = app.tabs.active_index() {
            app.close_tab(i, cx);
        }
    } else if on!(crate::lock::LockNow) {
        app.lock_now(cx);
    } else if on!(crate::lock::OpenSettings) {
        app.open_settings(cx);
    } else if on!(crate::meetings_glue::AddMeetingBookmark) {
        app.meet_live_cmd(LiveCmd::Bookmark(crate::meeting::BookmarkType::Important), cx);
    } else if on!(crate::app::ToggleZen) {
        app.zen_toggle(window, cx);
    } else if on!(crate::app::NavBack) {
        app.nav_step(-1, window, cx);
    } else if on!(crate::app::NavForward) {
        app.nav_step(1, window, cx);
    } else if on!(crate::app::NextTab) {
        app.cycle_tab(1, cx);
    } else if on!(crate::app::PrevTab) {
        app.cycle_tab(-1, cx);
    }
}

/// Window-level menu actions that are new (the app's own are bound by `chrome.rs`).
macro_rules! window_actions {
    ($m:ident) => {
        $m!(SwitchNotebook, NewNotebook, ImportPages, ImportNotebook, RestoreBackup, ExportPage, BackupNow, PanelOutline,
            PanelHistory, PanelTalk, ThemeSystem, ThemeLight, ThemeDark, ThemeOled, ToggleFullScreen, SizeUp, SizeDown, SizeReset, GoHome, GoTasks,
            GoCalendar, GoMeetings, AskAnywhere, RecordMeeting, PauseMeeting, ResumeMeeting, ToggleMicMute, ShowMeetingPopup,
            OpenMeetingPage, StopMeeting, ReleaseNotes, ReportBug, RequestFeature, OpenLogs, About, InstallWeb, CheckUpdates, Minimize,
            Zoom, ToggleAppMenu)
    };
}

/// The app's actions the menu shows, handled by `chrome.rs` on the root: only their fallback is here.
macro_rules! app_actions {
    ($m:ident) => {
        $m!(crate::app::NewPage, crate::capture::QuickTask, crate::app::OpenSearch, crate::app::ToggleQuill, crate::app::CloseTab,
            crate::lock::LockNow, crate::lock::OpenSettings, crate::meetings_glue::AddMeetingBookmark, crate::app::ToggleZen,
            crate::app::NavBack, crate::app::NavForward, crate::app::NextTab, crate::app::PrevTab)
    };
}

/// The actions that act on the recording (from the floating window's menu bar or the Dock): they do
/// not bring the main window forward.
fn keeps_main_hidden(a: &dyn Action) -> bool {
    let t = a.as_any().type_id();
    [
        std::any::TypeId::of::<AskAnywhere>(),
        std::any::TypeId::of::<PauseMeeting>(),
        std::any::TypeId::of::<ResumeMeeting>(),
        std::any::TypeId::of::<ToggleMicMute>(),
        std::any::TypeId::of::<StopMeeting>(),
        std::any::TypeId::of::<ShowMeetingPopup>(),
        std::any::TypeId::of::<crate::meetings_glue::AddMeetingBookmark>(),
        std::any::TypeId::of::<crate::lock::LockNow>(),
        std::any::TypeId::of::<ReleaseNotes>(),
        std::any::TypeId::of::<ReportBug>(),
        std::any::TypeId::of::<RequestFeature>(),
        std::any::TypeId::of::<OpenLogs>(),
        std::any::TypeId::of::<Minimize>(),
        std::any::TypeId::of::<ToggleAppMenu>(),
    ]
    .contains(&t)
}

fn main_window(cx: &App) -> Option<WindowHandle<FolioApp>> {
    cx.windows().into_iter().find_map(|w| w.downcast::<FolioApp>())
}

/// No window of Folio took the action (macOS: the window hidden in the menu bar, a click in the Dock
/// menu, the floating window in front): do it on the main window, showing it first.
fn later(a: Box<dyn Action>, cx: &mut App) {
    cx.defer(move |cx| {
        let Some(main) = main_window(cx) else { return };
        // Another window of Folio in front (the floating meeting window): ⌘W or ⌘N pressed there is not
        // for the hidden main window; the recording's own actions are.
        let other = cx.active_window().is_some_and(|w| w.downcast::<FolioApp>().is_none());
        if other && !keeps_main_hidden(a.as_ref()) {
            return;
        }
        if !keeps_main_hidden(a.as_ref()) {
            crate::shell::show_main(cx);
        }
        main.update(cx, |app, window, cx| perform(app, a.as_ref(), window, cx)).ok();
    });
}

/// Once, before the main window opens.
pub fn install(cx: &mut App) {
    macro_rules! fallback {
        ($($t:ty),*) => {
            $( cx.on_action(|a: &$t, cx: &mut App| later(Box::new(a.clone()), cx)); )*
        };
    }
    window_actions!(fallback);
    app_actions!(fallback);
    cx.on_action(|_: &Quit, cx: &mut App| cx.defer(crate::shell::request_quit));
    cx.on_action(|_: &Hide, cx: &mut App| cx.hide());
    cx.on_action(|_: &HideOthers, cx: &mut App| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx: &mut App| cx.unhide_other_apps());
    cx.on_action(|_: &BringAllToFront, cx: &mut App| cx.activate(true));
    if cfg!(target_os = "macos") {
        // A first menu bar before the window's first frame; `bind` keeps it in step afterwards.
        let s = State {
            mac: true,
            notebooks: Vec::new(),
            current: None,
            notebook: false,
            page: false,
            tab: false,
            panel: None,
            talk: false,
            theme: AppearancePref::System,
            zen: false,
            back: false,
            forward: false,
            can_lock: false,
            meeting_busy: false,
            anywhere: crate::assist::enabled(),
            meeting: None,
        };
        cx.set_menus(menus(&s).into_iter().map(|t| gpui::Menu::new(t.name).items(t.entries.into_iter().map(to_os))));
        cx.set_dock_menu(dock(&s).into_iter().map(to_os).collect());
    } else {
        // The keys of the open «≡» menu: it never takes the focus (an editor would lose its selection
        // and Copiar would have nothing to copy), so they are caught before the focused element's.
        cx.intercept_keystrokes(|ev, window, cx| {
            let Some(Some(app)) = window.root::<FolioApp>() else { return };
            if !app.read(cx).app_menu.presence.is_open() {
                return;
            }
            let key = ev.keystroke.key.clone();
            if key == "f10" {
                return;
            }
            cx.stop_propagation();
            app.update(cx, |app, cx| app.app_menu_key(&key, window, cx));
        })
        .detach();
    }
}

/// The actions of the menu handled by the main window. Called from `FolioApp::render` on its root.
pub fn bind(root: Div, cx: &mut Context<FolioApp>) -> Div {
    macro_rules! handlers {
        ($($t:ty),*) => {{
            let mut root = root;
            $( root = root.on_action(cx.listener(|this, a: &$t, window, cx| perform(this, a, window, cx))); )*
            root
        }};
    }
    let root = window_actions!(handlers);
    if cfg!(target_os = "macos") {
        // After the frame: the view is being drawn now and cannot be read from here.
        let me = cx.entity();
        cx.defer(move |cx| me.update(cx, |this, cx| this.app_menu_sync(cx)));
    }
    root
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(meeting: Option<Meeting>, mac: bool) -> State {
        State {
            mac,
            notebooks: vec![("a".into(), "Personal".into()), ("b".into(), "Trabajo".into())],
            current: Some("a".into()),
            notebook: true,
            page: true,
            tab: true,
            panel: Some(0),
            talk: true,
            theme: AppearancePref::Dark,
            zen: false,
            back: true,
            forward: false,
            can_lock: true,
            meeting_busy: meeting.is_some(),
            anywhere: true,
            meeting,
        }
    }

    fn no_duplicates(where_: &str, entries: &[Entry]) {
        let mut seen = std::collections::HashSet::new();
        for e in entries {
            if let Some(l) = e.label() {
                assert!(seen.insert(l.to_string()), "«{l}» twice in {where_}");
            }
            if let Entry::Sub(l, inner) = e {
                no_duplicates(l, inner);
            }
        }
    }

    #[test]
    fn no_label_twice_in_a_menu() {
        let rec = Meeting { paused: false, mic_muted: Some(false), popup: false };
        for mac in [false, true] {
            for m in [None, Some(rec.clone())] {
                let s = state(m, mac);
                for t in menus(&s) {
                    no_duplicates(t.name, &t.entries);
                }
                no_duplicates("≡", &hamburger(&s));
                no_duplicates("Dock", &dock(&s));
            }
        }
    }

    #[test]
    fn the_meeting_menu_follows_the_recording() {
        let only = |s: &State| -> Vec<(String, bool)> {
            let t = menus(s).into_iter().find(|t| t.name == "Reunión").unwrap();
            t.entries.into_iter().filter_map(|e| if let Entry::Item(i) = e { Some((i.label.to_string(), !i.disabled)) } else { None }).collect()
        };
        let idle = only(&State { meeting_busy: false, ..state(None, false) });
        assert_eq!(idle.iter().filter(|(_, on)| *on).map(|(l, _)| l.as_str()).collect::<Vec<_>>(), ["Grabar reunión"]);
        let rec = only(&state(Some(Meeting { paused: true, mic_muted: Some(true), popup: true }), false));
        assert!(rec.contains(&("Reanudar grabación".into(), true)));
        assert!(rec.contains(&("Activar el micrófono".into(), true)));
        assert!(rec.contains(&("Mostrar la ventana flotante".into(), false)));
        assert!(rec.contains(&("Detener".into(), true)));
    }

    #[test]
    fn shortcuts_come_only_from_the_keymap() {
        let keymap = Keymap::new(vec![
            KeyBinding::new("ctrl-n", crate::app::NewPage, Some(ROOT_CONTEXT)),
            KeyBinding::new("ctrl-shift-b", crate::meetings_glue::AddMeetingBookmark, Some(ROOT_CONTEXT)),
            KeyBinding::new("alt-left", crate::app::NavBack, Some(ROOT_CONTEXT)),
            KeyBinding::new("f11", crate::app::ToggleZen, Some(ROOT_CONTEXT)),
            KeyBinding::new("ctrl-,", crate::lock::OpenSettings, Some(ROOT_CONTEXT)),
            KeyBinding::new("ctrl-tab", crate::app::NextTab, Some(ROOT_CONTEXT)),
            KeyBinding::new("cmd-shift-z", crate::page::Redo, None),
        ]);
        assert_eq!(shortcut_of(&keymap, &crate::app::NewPage, false).as_deref(), Some("Ctrl+N"));
        assert_eq!(shortcut_of(&keymap, &crate::meetings_glue::AddMeetingBookmark, false).as_deref(), Some("Ctrl+Mayús+B"));
        assert_eq!(shortcut_of(&keymap, &crate::app::NavBack, false).as_deref(), Some("Alt+←"));
        assert_eq!(shortcut_of(&keymap, &crate::app::ToggleZen, false).as_deref(), Some("F11"));
        assert_eq!(shortcut_of(&keymap, &crate::lock::OpenSettings, false).as_deref(), Some("Ctrl+,"));
        assert_eq!(shortcut_of(&keymap, &crate::app::NextTab, false).as_deref(), Some("Ctrl+Tab"));
        assert_eq!(shortcut_of(&keymap, &crate::page::Redo, true).as_deref(), Some("⇧⌘Z"));
        // Every row of every menu: a shortcut only when the keymap has one.
        let s = state(None, false);
        let mut rows = Vec::new();
        fn walk<'a>(e: &'a [Entry], out: &mut Vec<&'a Item>) {
            for e in e {
                match e {
                    Entry::Item(i) => out.push(i),
                    Entry::Sub(_, inner) => walk(inner, out),
                    _ => {}
                }
            }
        }
        let all = hamburger(&s);
        walk(&all, &mut rows);
        for i in rows {
            let bound = keymap.bindings_for_action(i.action.as_ref()).next().is_some();
            assert_eq!(shortcut_of(&keymap, i.action.as_ref(), false).is_some(), bound, "{}", i.label);
        }
    }
}
