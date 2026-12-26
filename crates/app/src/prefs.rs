//! User preferences (appearance, accent, title font): a small JSON file in the
//! app's data folder, applied to the design tokens at startup and on change.

use std::path::{Path, PathBuf};

use folio_ui::sidebar_nav::NavLayout;
use folio_ui::{Appearance, Density, TitleFont, Tokens};
use gpui::{App, Global, Hsla};
use serde_json::{Value, json};

pub const FILE_NAME: &str = "settings.json";

/// Which look the user asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppearancePref {
    /// Follow the operating system.
    System,
    Dark,
    Light,
    /// Dark on pure black.
    Oled,
}

/// Where the text format bar (Quill, bold, italic, code, link) lives in the editor. Floating by default: the
/// page then has no fixed toolbar, only its path and a menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormatBar {
    /// In the fixed toolbar at the top of the page.
    Top,
    /// Floating just above the selected text.
    Float,
    /// In both places.
    Both,
}

impl FormatBar {
    pub const ALL: [FormatBar; 3] = [FormatBar::Top, FormatBar::Float, FormatBar::Both];

    pub fn label(self) -> &'static str {
        match self {
            FormatBar::Top => folio_i18n::tr_static!("data-prefs-bar-top"),
            FormatBar::Float => folio_i18n::tr_static!("data-prefs-bar-float"),
            FormatBar::Both => folio_i18n::tr_static!("data-prefs-bar-both"),
        }
    }

    fn key(self) -> &'static str {
        match self {
            FormatBar::Top => "top",
            FormatBar::Float => "float",
            FormatBar::Both => "both",
        }
    }

    pub fn top(self) -> bool {
        self != FormatBar::Float
    }

    pub fn floating(self) -> bool {
        self != FormatBar::Top
    }

    /// The one in force (from the app's settings).
    pub fn current(cx: &gpui::App) -> Self {
        cx.try_global::<PrefsGlobal>().map(|g| g.0.format_bar).unwrap_or(FormatBar::Float)
    }
}

/// What can go in the bar at the bottom of a phone, in the order it is offered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhoneTool {
    Tree,
    Search,
    New,
    Tabs,
    Quill,
    Task,
    Home,
}

impl PhoneTool {
    pub const ALL: [(PhoneTool, &str); 7] = [
        (PhoneTool::Tree, "tree"),
        (PhoneTool::Search, "search"),
        (PhoneTool::New, "new"),
        (PhoneTool::Tabs, "tabs"),
        (PhoneTool::Quill, "quill"),
        (PhoneTool::Task, "task"),
        (PhoneTool::Home, "home"),
    ];
    /// The bar as it comes.
    pub const BAR: [PhoneTool; 5] = [PhoneTool::Tree, PhoneTool::Search, PhoneTool::New, PhoneTool::Tabs, PhoneTool::Quill];
    /// More do not fit under a finger.
    pub const MOST: usize = 6;

    pub fn label(self) -> &'static str {
        match self {
            PhoneTool::Tree => folio_i18n::tr_static!("shell-phone-tree"),
            PhoneTool::Search => folio_i18n::tr_static!("shell-phone-search"),
            PhoneTool::New => folio_i18n::tr_static!("shell-phone-new"),
            PhoneTool::Tabs => folio_i18n::tr_static!("shell-phone-tabs"),
            PhoneTool::Quill => "Quill",
            PhoneTool::Task => folio_i18n::tr_static!("shell-phone-new-task"),
            PhoneTool::Home => folio_i18n::tr_static!("shell-phone-home"),
        }
    }

    fn key(self) -> &'static str {
        Self::ALL.iter().find(|(t, _)| *t == self).map_or("", |(_, k)| k)
    }

    /// Put it in the bar (last) or take it out. «+» always stays: it is how anything is made.
    pub fn toggle(self, bar: &mut Vec<PhoneTool>) {
        match bar.iter().position(|t| *t == self) {
            Some(_) if self == PhoneTool::New => {}
            Some(i) => {
                bar.remove(i);
            }
            None if bar.len() < Self::MOST => bar.push(self),
            None => {}
        }
    }
}

/// What pulling a phone's screen down does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhonePull {
    Search,
    Page,
    Task,
    Nothing,
}

impl PhonePull {
    pub const ALL: [(PhonePull, &str); 4] = [(PhonePull::Search, "search"), (PhonePull::Page, "page"), (PhonePull::Task, "task"), (PhonePull::Nothing, "nothing")];

    pub fn label(self) -> &'static str {
        match self {
            PhonePull::Search => folio_i18n::tr_static!("shell-phone-search"),
            PhonePull::Page => folio_i18n::tr_static!("shell-phone-page"),
            PhonePull::Task => folio_i18n::tr_static!("shell-phone-task"),
            PhonePull::Nothing => folio_i18n::tr_static!("shell-phone-pull-nothing"),
        }
    }
}

/// The bar and the pull in force.
pub fn phone(cx: &App) -> (Vec<PhoneTool>, PhonePull) {
    cx.try_global::<PrefsGlobal>().map(|g| (g.0.phone_bar.clone(), g.0.phone_pull)).unwrap_or((PhoneTool::BAR.to_vec(), PhonePull::Search))
}

/// The two layouts of the sidebar's navigation, as offered in Ajustes and in the first use.
pub const NAV_LAYOUTS: [(NavLayout, &str, &str); 2] = [(NavLayout::Row, "row", "Iconos"), (NavLayout::List, "list", "Lista")];

/// The name of a navigation layout in the interface language (the third text of [`NAV_LAYOUTS`] is Spanish only).
pub fn nav_layout_label(layout: NavLayout) -> &'static str {
    match layout {
        NavLayout::Row => folio_i18n::tr_static!("data-prefs-nav-row"),
        NavLayout::List => folio_i18n::tr_static!("data-prefs-nav-list"),
    }
}

/// The sizes of the interface, as offered in Ajustes and as the file names them.
pub const DENSITIES: [(Density, &str); 3] = [(Density::Compact, "compact"), (Density::Normal, "normal"), (Density::Large, "large")];

/// The next size up (`1`) or down (`-1`), staying at the ends.
pub fn density_step(from: Density, by: i32) -> Density {
    let at = DENSITIES.iter().position(|(d, _)| *d == from).unwrap_or(1) as i32;
    DENSITIES[(at + by).clamp(0, DENSITIES.len() as i32 - 1) as usize].0
}

pub fn density_label(density: Density) -> &'static str {
    match density {
        Density::Compact => folio_i18n::tr_static!("data-prefs-density-compact"),
        Density::Normal => folio_i18n::tr_static!("data-prefs-density-normal"),
        Density::Large => folio_i18n::tr_static!("data-prefs-density-large"),
    }
}

/// The layout in force (from the app's settings).
pub fn nav_layout(cx: &App) -> NavLayout {
    cx.try_global::<PrefsGlobal>().map(|g| g.0.nav).unwrap_or_default()
}

/// The accent colours: eleven of Folio, the system's and one's own. The first four of the old list are hues of the
/// tokens; the others are made readable in each look ([`Tokens::readable`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Accent {
    Green,
    Forest,
    Sea,
    Blue,
    Indigo,
    Violet,
    Plum,
    Rose,
    Brick,
    Amber,
    Graphite,
    System,
    /// `0xRRGGBB`.
    Own(u32),
}

impl Accent {
    pub const ALL: [Accent; 11] = [
        Accent::Green,
        Accent::Forest,
        Accent::Sea,
        Accent::Blue,
        Accent::Indigo,
        Accent::Violet,
        Accent::Plum,
        Accent::Rose,
        Accent::Brick,
        Accent::Amber,
        Accent::Graphite,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Accent::Green => folio_i18n::tr_static!("data-prefs-accent-green"),
            Accent::Forest => folio_i18n::tr_static!("data-prefs-accent-forest"),
            Accent::Sea => folio_i18n::tr_static!("data-prefs-accent-sea"),
            Accent::Blue => folio_i18n::tr_static!("data-prefs-accent-blue"),
            Accent::Indigo => folio_i18n::tr_static!("data-prefs-accent-indigo"),
            Accent::Violet => folio_i18n::tr_static!("data-prefs-accent-violet"),
            Accent::Plum => folio_i18n::tr_static!("data-prefs-accent-plum"),
            Accent::Rose => folio_i18n::tr_static!("data-prefs-accent-rose"),
            Accent::Brick => folio_i18n::tr_static!("data-prefs-accent-brick"),
            Accent::Amber => folio_i18n::tr_static!("data-prefs-accent-amber"),
            Accent::Graphite => folio_i18n::tr_static!("data-prefs-accent-graphite"),
            Accent::System => folio_i18n::tr_static!("data-prefs-accent-system"),
            Accent::Own(_) => folio_i18n::tr_static!("data-prefs-accent-own"),
        }
    }

    pub fn key(self) -> String {
        match self {
            Accent::Own(c) => format!("#{c:06x}"),
            Accent::Green => "green".into(),
            Accent::Forest => "forest".into(),
            Accent::Sea => "sea".into(),
            Accent::Blue => "blue".into(),
            Accent::Indigo => "indigo".into(),
            Accent::Violet => "violet".into(),
            Accent::Plum => "plum".into(),
            Accent::Rose => "rose".into(),
            Accent::Brick => "brick".into(),
            Accent::Amber => "amber".into(),
            Accent::Graphite => "graphite".into(),
            Accent::System => "system".into(),
        }
    }

    pub fn from_key(s: &str) -> Option<Self> {
        match s.strip_prefix('#') {
            Some(h) if h.len() == 6 => u32::from_str_radix(h, 16).ok().map(Accent::Own),
            Some(_) => None,
            None => Self::ALL.into_iter().chain([Accent::System]).find(|a| a.key() == s),
        }
    }

    /// The colour in the given tokens (for this appearance).
    pub fn color(self, t: &Tokens) -> Hsla {
        t.readable(match self {
            Accent::Green => return t.success,
            Accent::Amber => return t.warning,
            Accent::Blue => return t.info,
            Accent::Violet => return t.violet,
            Accent::Forest => 0x2f6b4f,
            Accent::Sea => 0x1f7a80,
            Accent::Indigo => 0x4a5bb0,
            Accent::Plum => 0x93437f,
            Accent::Rose => 0xb8476a,
            Accent::Brick => 0xb0492f,
            Accent::Graphite => 0x55574f,
            Accent::System => match crate::sys_accent::known() {
                Some(c) => c,
                None => return t.success,
            },
            Accent::Own(c) => c,
        })
    }
}

/// The settings in force, reachable from window callbacks (the system look changing).
pub struct PrefsGlobal(pub Settings);

impl Global for PrefsGlobal {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub appearance: AppearancePref,
    pub accent: Accent,
    pub title_font: TitleFont,
    /// Collapse every animation to an instant change.
    pub reduce_motion: bool,
    /// Download the pictures of `http(s)` image blocks without asking (default: off).
    pub remote_images: bool,
    /// Minutes of inactivity before an encrypted notebook locks (1..=60); `None` is "Nunca".
    pub auto_lock_minutes: Option<u32>,
    /// Lock an encrypted notebook when the window is minimised.
    pub lock_on_minimize: bool,
    /// «Subir copias a Folio Cloud».
    pub cloud_copies: bool,
    /// «Enlaces», at the foot of «Esquema», unfolded.
    pub links_open: bool,
    /// Closing the main window hides it; Folio stays in the notification area (old app: on).
    pub close_to_tray: bool,
    /// Minimising the main window hides it to the notification area (old app: off).
    pub minimize_to_tray: bool,
    /// The one-time notice «Folio sigue en la bandeja» was shown.
    pub tray_notice_shown: bool,
    /// First use of this installation (`onboarding` in the file): None until it starts.
    pub first_run: Option<FirstRunMark>,
    /// Weekday the week starts on in the calendar views: 0 Monday (default), 5 Saturday, 6 Sunday.
    pub week_start: u32,
    /// «Informes de fallo»: after a crash, prepare the report and offer it on the next start (default: off;
    /// reports are written locally either way, and nothing is ever sent by Folio).
    pub crash_reports: bool,
    /// Drive block: delete the original files from the disk once they are in the notebook (old app:
    /// `driveDeleteOriginalsOnUpload`, off by default).
    pub drive_delete_originals: bool,
    /// Where the editor's format bar goes: at the top, floating over the selection, or both.
    pub format_bar: FormatBar,
    /// Enter starts a new block (default); off: it breaks the line and Shift+Enter starts the block.
    pub enter_new_block: bool,
    /// Notify the tasks that are due.
    pub task_alerts: bool,
    /// «Páginas incrustadas» (Ajustes › Editor): shown as a link card instead of the page inside
    /// (default: the page inside, like Obsidian). Each block can override it.
    pub page_embeds_as_link: bool,
    /// The sidebar's navigation: a row of icons (default) or a short list.
    pub nav: NavLayout,
    /// Names below the icons at the right edge of a page.
    pub rail_names: bool,
    /// How big letters, rows and buttons are.
    pub density: Density,
    /// Widths dragged by the user (`None`: Folio's own).
    pub sidebar_width: Option<u32>,
    pub panel_width: Option<u32>,
    /// The bar at the bottom of a phone, and what pulling its screen down does.
    pub phone_bar: Vec<PhoneTool>,
    pub phone_pull: PhonePull,
    /// The head of Home: landscape, colours, motion or the user's picture.
    pub home: crate::home_header::HomeHeaderPrefs,
    /// The parts of Home shown, in order.
    pub home_parts: crate::home::parts::HomeParts,
    pub home_look: crate::home::more::HomeLook,
    pub home_weather: crate::home::weather::WeatherPrefs,
    /// «Abrir búsquedas en el navegador con» (Ajustes › General): `folio_web::engines::BrowserEngine::id`; `None`:
    /// not chosen yet.
    pub browser_search: Option<String>,
    /// The user's SearXNG address, when that is the browser search engine.
    pub browser_search_server: Option<String>,
    /// The shortcuts changed (`keymap.rs`), and the ones for any application (`global_keys.rs`).
    pub shortcuts: crate::keymap::Keys,
    pub global_shortcuts: crate::global_keys::Keys,
    /// Interface language chosen by the user (`"es"`, `"en"`); `None`: the system's (`folio_i18n::resolve`).
    pub language: Option<String>,
    /// «Ahora no» of the screen that offers to put Folio in Applications (macOS) or in the apps menu (Linux):
    /// the version it was said for. It asks again when the version changes (`relocate.rs`).
    pub relocate_declined: Option<String>,
    /// Language of the names of folders and keychain entries Folio finds again by name
    /// (`folio_i18n::names_lang`), fixed the first time this installation starts: see [`names_language_at_start`].
    pub names_language: Option<String>,
}

/// The week starts the user can pick, as weekday numbers (Monday = 0). The third text is Spanish and kept only for
/// old callers: use [`week_start_label`] for what the user reads.
pub const WEEK_STARTS: [(u32, &str); 3] = [(0, "Lunes"), (5, "Sábado"), (6, "Domingo")];

/// The name of a week start in the interface language (`0` Monday, `5` Saturday, `6` Sunday).
pub fn week_start_label(day: u32) -> &'static str {
    match day {
        5 => folio_i18n::tr_static!("data-prefs-week-sat"),
        6 => folio_i18n::tr_static!("data-prefs-week-sun"),
        _ => folio_i18n::tr_static!("data-prefs-week-mon"),
    }
}

/// Where the first use of this installation got to (see `first_run.rs`). Never holds a password.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct FirstRunMark {
    pub done: bool,
    /// welcome, import, name, protection, password, key, look, device, cloud, meet, quill (and «extras», the last two
    /// before they had a step each).
    pub step: String,
    /// The notebook made by the flow, once it exists (id).
    pub notebook: Option<String>,
    pub name: String,
    pub icon: String,
    pub encrypted: bool,
    /// The notebook goes to Folio Cloud when the flow ends (its account was opened in it).
    pub cloud: bool,
    pub at_ms: i64,
}

/// Version of the first-use flow written in the mark.
pub const FIRST_RUN_VERSION: u64 = 1;

impl FirstRunMark {
    fn to_json(&self) -> Value {
        json!({"done": self.done, "version": FIRST_RUN_VERSION, "step": self.step, "notebook": self.notebook,
               "name": self.name, "icon": self.icon, "encrypted": self.encrypted, "cloud": self.cloud, "at": self.at_ms})
    }

    fn from_json(v: &Value) -> Option<Self> {
        let o = v.as_object()?;
        let s = |k: &str| o.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        Some(Self {
            done: o.get("done").and_then(Value::as_bool).unwrap_or(false),
            step: s("step"),
            notebook: o.get("notebook").and_then(Value::as_str).filter(|n| !n.is_empty()).map(str::to_string),
            name: s("name"),
            icon: s("icon"),
            encrypted: o.get("encrypted").and_then(Value::as_bool).unwrap_or(true),
            cloud: o.get("cloud").and_then(Value::as_bool).unwrap_or(false),
            at_ms: o.get("at").and_then(Value::as_i64).unwrap_or(0),
        })
    }
}

/// Default minutes before auto-lock.
pub const DEFAULT_AUTO_LOCK_MINUTES: u32 = 15;

impl Default for Settings {
    fn default() -> Self {
        Self {
            appearance: AppearancePref::System,
            accent: Accent::Green,
            title_font: TitleFont::Serif,
            reduce_motion: false,
            remote_images: false,
            auto_lock_minutes: Some(DEFAULT_AUTO_LOCK_MINUTES),
            lock_on_minimize: false,
            cloud_copies: false,
            links_open: false,
            close_to_tray: true,
            minimize_to_tray: false,
            tray_notice_shown: false,
            first_run: None,
            week_start: 0,
            crash_reports: false,
            drive_delete_originals: false,
            format_bar: FormatBar::Float,
            enter_new_block: true,
            task_alerts: true,
            page_embeds_as_link: false,
            // Who opens Folio in a browser may not know it: names, not only icons.
            nav: if cfg!(target_arch = "wasm32") { NavLayout::List } else { NavLayout::Row },
            rail_names: cfg!(target_arch = "wasm32"),
            density: Density::default(),
            sidebar_width: None,
            panel_width: None,
            phone_bar: PhoneTool::BAR.to_vec(),
            phone_pull: PhonePull::Search,
            home: Default::default(),
            home_parts: Default::default(),
            home_look: Default::default(),
            home_weather: Default::default(),
            browser_search: None,
            browser_search_server: None,
            shortcuts: Default::default(),
            global_shortcuts: Default::default(),
            language: None,
            relocate_declined: None,
            names_language: None,
        }
    }
}

impl Settings {
    pub fn to_json(&self) -> Value {
        json!({
            "appearance": match self.appearance {
                AppearancePref::System => "system",
                AppearancePref::Dark => "dark",
                AppearancePref::Light => "light",
                AppearancePref::Oled => "oled",
            },
            "accent": self.accent.key(),
            "titleFont": match self.title_font { TitleFont::Serif => "serif", TitleFont::Sans => "sans" },
            "reduceMotion": self.reduce_motion,
            "remoteImages": self.remote_images,
            // 0 means "Nunca".
            "autoLockMinutes": self.auto_lock_minutes.unwrap_or(0),
            "lockOnMinimize": self.lock_on_minimize,
            "cloudCopies": self.cloud_copies,
            "linksOpen": self.links_open,
            "closeToTray": self.close_to_tray,
            "minimizeToTray": self.minimize_to_tray,
            "trayNoticeShown": self.tray_notice_shown,
            "weekStart": self.week_start,
            "onboarding": self.first_run.as_ref().map(FirstRunMark::to_json),
            "crashReports": self.crash_reports,
            "driveDeleteOriginalsOnUpload": self.drive_delete_originals,
            // (a new name: every file from before has the old default «both» in `formatBar`, chosen or not)
            "textBar": self.format_bar.key(),
            "enterNewBlock": self.enter_new_block,
            "taskAlerts": self.task_alerts,
            "pageEmbeds": if self.page_embeds_as_link { "link" } else { "inside" },
            "phoneBar": self.phone_bar.iter().map(|t| t.key()).collect::<Vec<_>>(),
            "phonePull": PhonePull::ALL.iter().find(|(p, _)| *p == self.phone_pull).map(|(_, k)| *k),
            "sidebarNav": NAV_LAYOUTS.iter().find(|(l, ..)| *l == self.nav).map(|(_, k, _)| *k),
            "railNames": self.rail_names,
            "density": DENSITIES.iter().find(|(d, _)| *d == self.density).map(|(_, k)| *k),
            "sidebarWidth": self.sidebar_width,
            "panelWidth": self.panel_width,
            "homeHeader": self.home.to_json(),
            "homeParts": self.home_parts.to_json(),
            "homeLook": self.home_look.to_json(),
            "homeWeather": self.home_weather.to_json(),
            "browserSearch": self.browser_search,
            "browserSearchServer": self.browser_search_server,
            "shortcuts": self.shortcuts,
            "globalShortcuts": crate::global_keys::to_json(&self.global_shortcuts),
            "language": self.language,
            "relocateDeclined": self.relocate_declined,
            "namesLanguage": self.names_language,
        })
    }

    /// Lenient: unknown or missing fields keep their defaults.
    pub fn from_json(v: &Value) -> Self {
        let mut s = Self::default();
        match v.get("appearance").and_then(Value::as_str) {
            Some("dark") => s.appearance = AppearancePref::Dark,
            Some("light") => s.appearance = AppearancePref::Light,
            Some("oled") => s.appearance = AppearancePref::Oled,
            _ => {}
        }
        if let Some(a) = v.get("accent").and_then(Value::as_str).and_then(Accent::from_key) {
            s.accent = a;
        }
        if v.get("titleFont").and_then(Value::as_str) == Some("sans") {
            s.title_font = TitleFont::Sans;
        }
        s.reduce_motion = v.get("reduceMotion").and_then(Value::as_bool).unwrap_or(false);
        s.remote_images = v.get("remoteImages").and_then(Value::as_bool).unwrap_or(false);
        if let Some(n) = v.get("autoLockMinutes").and_then(Value::as_u64) {
            s.auto_lock_minutes = if n == 0 { None } else { Some((n as u32).clamp(1, 60)) };
        }
        if let Some(b) = v.get("lockOnMinimize").and_then(Value::as_bool) {
            s.lock_on_minimize = b;
        }
        for (key, field) in [("enterNewBlock", &mut s.enter_new_block), ("taskAlerts", &mut s.task_alerts), ("cloudCopies", &mut s.cloud_copies), ("linksOpen", &mut s.links_open), ("closeToTray", &mut s.close_to_tray), ("minimizeToTray", &mut s.minimize_to_tray), ("trayNoticeShown", &mut s.tray_notice_shown), ("crashReports", &mut s.crash_reports), ("driveDeleteOriginalsOnUpload", &mut s.drive_delete_originals)] {
            if let Some(b) = v.get(key).and_then(Value::as_bool) {
                *field = b;
            }
        }
        if let Some(n) = v.get("weekStart").and_then(Value::as_u64).map(|n| n as u32).filter(|n| WEEK_STARTS.iter().any(|(w, _)| w == n)) {
            s.week_start = n;
        }
        let bar = |key: &str| v.get(key).and_then(Value::as_str).and_then(|k| FormatBar::ALL.into_iter().find(|f| f.key() == k));
        // In an older file only «top» says something: «both» was what everybody had.
        if let Some(f) = bar("textBar").or_else(|| bar("formatBar").filter(|f| *f != FormatBar::Both)) {
            s.format_bar = f;
        }
        s.page_embeds_as_link = v.get("pageEmbeds").and_then(Value::as_str) == Some("link");
        if let Some((l, ..)) = v.get("sidebarNav").and_then(Value::as_str).and_then(|k| NAV_LAYOUTS.into_iter().find(|(_, key, _)| *key == k)) {
            s.nav = l;
        }
        if let Some(b) = v.get("railNames").and_then(Value::as_bool) {
            s.rail_names = b;
        }
        if let Some((d, _)) = v.get("density").and_then(Value::as_str).and_then(|k| DENSITIES.into_iter().find(|(_, key)| *key == k)) {
            s.density = d;
        }
        let width = |key: &str, (min, max): (f32, f32)| v.get(key).and_then(Value::as_f64).map(|w| (w as f32).clamp(min, max).round() as u32);
        s.sidebar_width = width("sidebarWidth", folio_ui::SIDEBAR_RANGE);
        s.panel_width = width("panelWidth", folio_ui::PANEL_RANGE);
        if let Some(bar) = v.get("phoneBar").and_then(Value::as_array) {
            // Whatever the file says: «+» is there, nothing twice and no more than what fits.
            let mut tools: Vec<PhoneTool> = Vec::new();
            for t in bar.iter().filter_map(|k| PhoneTool::ALL.iter().find(|(_, key)| k.as_str() == Some(key)).map(|(t, _)| *t)) {
                if !tools.contains(&t) && tools.len() < PhoneTool::MOST {
                    tools.push(t);
                }
            }
            if !tools.contains(&PhoneTool::New) {
                tools.truncate(PhoneTool::MOST - 1);
                tools.insert(tools.len() / 2, PhoneTool::New);
            }
            s.phone_bar = tools;
        }
        if let Some((p, _)) = v.get("phonePull").and_then(Value::as_str).and_then(|k| PhonePull::ALL.into_iter().find(|(_, key)| *key == k)) {
            s.phone_pull = p;
        }
        s.home = v.get("homeHeader").map(crate::home_header::HomeHeaderPrefs::from_json).unwrap_or_default();
        s.home_look = v.get("homeLook").map(crate::home::more::HomeLook::from_json).unwrap_or_default();
        s.home_weather = v.get("homeWeather").map(crate::home::weather::WeatherPrefs::from_json).unwrap_or_default();
        s.home_parts = v.get("homeParts").map(crate::home::parts::HomeParts::from_json).unwrap_or_default();
        s.browser_search_server = v.get("browserSearchServer").and_then(Value::as_str).map(str::trim).filter(|u| !u.is_empty()).map(str::to_string);
        s.browser_search = v.get("browserSearch").and_then(Value::as_str).filter(|e| folio_web::engines::BrowserEngine::from_id(e).is_some()).map(str::to_string);
        s.first_run = v.get("onboarding").and_then(FirstRunMark::from_json);
        s.shortcuts = crate::keymap::from_json(v.get("shortcuts"));
        s.global_shortcuts = crate::global_keys::from_json(v.get("globalShortcuts"));
        s.language = v
            .get("language")
            .and_then(Value::as_str)
            .and_then(folio_i18n::Lang::from_code)
            .map(|l| l.code().to_string());
        s.relocate_declined = v.get("relocateDeclined").and_then(Value::as_str).map(str::to_string).filter(|t| !t.is_empty());
        s.names_language = v
            .get("namesLanguage")
            .and_then(Value::as_str)
            .and_then(folio_i18n::Lang::from_code)
            .map(|l| l.code().to_string());
        s
    }

    /// Where a search opens in the user's browser (Quill's «Buscar en …»).
    /// `None`: not chosen yet (no default: the user picks it, like a browser asks).
    pub fn browser_engine(&self) -> Option<folio_web::engines::BrowserEngine> {
        self.browser_search.as_deref().and_then(folio_web::engines::BrowserEngine::from_id)
    }

    pub fn path(dir: &Path) -> PathBuf {
        dir.join(FILE_NAME)
    }

    /// Read the file (defaults if it is missing or damaged).
    pub fn load(dir: &Path) -> Self {
        folio_store::fs::read(Self::path(dir))
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .map(|v| Self::from_json(&v))
            .unwrap_or_default()
    }

    /// Write the file (temporary file + rename, so a crash never leaves half of it).
    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        folio_store::fs::create_dir_all(dir)?;
        let tmp = dir.join(format!("{FILE_NAME}.tmp"));
        // the notebook's own fields go to the notebook (notebook_prefs.rs)
        folio_store::fs::write(&tmp, serde_json::to_vec_pretty(&crate::notebook_prefs::for_file(self).to_json())?)?;
        folio_store::fs::rename(&tmp, Self::path(dir))
    }

    /// The look to use given what the system currently shows.
    pub fn resolved(&self, system: Appearance) -> Appearance {
        match self.appearance {
            AppearancePref::System => system,
            AppearancePref::Dark | AppearancePref::Oled => Appearance::Dark,
            AppearancePref::Light => Appearance::Light,
        }
    }

    /// Install matching tokens (the theme adapter follows) and repaint every window.
    pub fn apply(&self, system: Appearance, cx: &mut App) {
        let mut t = Tokens::new(self.resolved(system), cx);
        t.title_font = self.title_font;
        t.reduce_motion = self.reduce_motion;
        t.set_density(self.density);
        t.set_widths(self.sidebar_width.map(|w| w as f32), self.panel_width.map(|w| w as f32));
        t.set_rail_names(self.rail_names);
        t.set_phone(cx.try_global::<Tokens>().and_then(|t| t.phone));
        if self.appearance == AppearancePref::Oled {
            t.set_oled();
        }
        let accent = self.accent.color(&t);
        t.set_accent(accent);
        show(t, cx);
        crate::keymap::set(&self.shortcuts, cx);
        crate::global_keys::set(&self.global_shortcuts, cx);
    }
}

/// «Del sistema»: look at its colour again, and show it if it is another.
pub fn follow_accent(cx: &mut App) {
    if cx.try_global::<PrefsGlobal>().is_some_and(|g| g.0.accent == Accent::System) {
        crate::sys_accent::ask(cx, |cx| {
            let s = cx.global::<PrefsGlobal>().0.clone();
            s.apply(system_appearance(cx.window_appearance()), cx);
        });
    }
}

/// The change of theme on its way (a new one takes its place).
#[derive(Default)]
struct Arriving(Option<gpui::Task<()>>);
impl gpui::Global for Arriving {}

/// Put the tokens in force. Other colours (theme, accent) arrive little by little, but for the first ones and with
/// «Reducir movimiento».
fn show(t: Tokens, cx: &mut App) {
    let first = !cx.has_global::<Arriving>();
    let from = cx.try_global::<Tokens>().cloned().filter(|f| !first && !t.reduce_motion && (f.bg_content != t.bg_content || f.accent != t.accent));
    // What was on its way stops: this is newer.
    cx.set_global(Arriving(None));
    let Some(from) = from else {
        cx.set_global(t);
        cx.refresh_windows();
        return;
    };
    cx.set_global(t.arriving(&from, 0.));
    let task = cx.spawn(async move |cx| {
        let (start, long) = (web_time::Instant::now(), t.motion_slow.as_secs_f32());
        loop {
            cx.background_executor().timer(web_time::Duration::from_millis(16)).await;
            let k = (start.elapsed().as_secs_f32() / long).min(1.);
            // Slows down as it gets there.
            let now = if k < 1. { t.arriving(&from, 1. - (1. - k) * (1. - k)) } else { t.clone() };
            cx.update(|cx| {
                // What changed meanwhile and is not a colour (the phone's width) stays.
                let phone = cx.global::<Tokens>().phone;
                let mut now = now;
                if now.phone != phone {
                    now.set_phone(phone);
                }
                cx.set_global(now);
                cx.refresh_windows();
            });
            if k >= 1. {
                return;
            }
        }
    });
    cx.set_global(Arriving(Some(task)));
}

/// Dark or light, from the window appearance the platform reports.
pub fn system_appearance(a: gpui::WindowAppearance) -> Appearance {
    match a {
        gpui::WindowAppearance::Light | gpui::WindowAppearance::VibrantLight => Appearance::Light,
        gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark => Appearance::Dark,
    }
}

/// The language of the names of folders and keychain entries (`folio_i18n::names_lang`) for the
/// installation whose data folder is `dir`, written to `settings.json` the first time so it never
/// changes. An installation from before English existed (it has a `settings.json` or a log already)
/// keeps Spanish, so it finds its backups and quick-unlock entries; a new one takes `new_install`
/// (the system's language, or `FOLIO_LANG`).
pub fn names_language_at_start(dir: &Path, new_install: folio_i18n::Lang) -> folio_i18n::Lang {
    let mut s = Settings::load(dir);
    if let Some(l) = s.names_language.as_deref().and_then(folio_i18n::Lang::from_code) {
        return l;
    }
    let existing = Settings::path(dir).exists() || dir.join(crate::crash::LOGS_DIR).exists();
    let lang = if existing { folio_i18n::Lang::Es } else { new_install };
    s.names_language = Some(lang.code().to_string());
    if let Err(e) = s.save(dir) {
        crate::diag::warn("startup: names language not saved", &[("error", crate::diag::err(&e))]);
    }
    lang
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn defaults_follow_the_system_with_the_serif_title() {
        let s = Settings::default();
        assert_eq!(s.appearance, AppearancePref::System);
        assert_eq!(s.title_font, TitleFont::Serif);
        assert!(!s.remote_images, "remote pictures are opt-in");
        assert_eq!(s.to_json()["remoteImages"], false);
        assert_eq!(s.resolved(Appearance::Light), Appearance::Light);
        assert_eq!(s.resolved(Appearance::Dark), Appearance::Dark);
    }

    #[test]
    fn json_round_trip_keeps_every_choice() {
        for appearance in [AppearancePref::System, AppearancePref::Dark, AppearancePref::Light, AppearancePref::Oled] {
            for accent in Accent::ALL.into_iter().chain([Accent::System, Accent::Own(0x12ab00)]) {
                for title_font in [TitleFont::Serif, TitleFont::Sans] {
                    for reduce_motion in [false, true] {
                        let s = Settings { appearance, accent, title_font, reduce_motion, remote_images: reduce_motion, ..Settings::default() };
                        assert_eq!(Settings::from_json(&s.to_json()), s);
                    }
                }
            }
        }
    }

    #[test]
    fn file_round_trip_and_damaged_files() {
        let d = TempDir::new().unwrap();
        assert_eq!(Settings::load(d.path()), Settings::default());
        let s = Settings { appearance: AppearancePref::Light, accent: Accent::Violet, title_font: TitleFont::Sans, reduce_motion: true, remote_images: true, ..Settings::default() };
        s.save(d.path()).unwrap();
        assert_eq!(Settings::load(d.path()), s);
        assert!(!d.path().join("settings.json.tmp").exists());
        folio_store::fs::write(Settings::path(d.path()), b"{ not json").unwrap();
        assert_eq!(Settings::load(d.path()), Settings::default());
        folio_store::fs::write(Settings::path(d.path()), br#"{"appearance":"dark","accent":"nope","extra":1}"#).unwrap();
        let l = Settings::load(d.path());
        assert_eq!(l.appearance, AppearancePref::Dark);
        assert_eq!(l.accent, Accent::Green);
    }

    #[test]
    fn security_and_privacy_preferences_round_trip() {
        let d = TempDir::new().unwrap();
        let def = Settings::default();
        assert!(!def.remote_images && !def.reduce_motion && !def.lock_on_minimize);
        assert_eq!(def.auto_lock_minutes, Some(15));
        let s = Settings { remote_images: true, reduce_motion: true, lock_on_minimize: true, auto_lock_minutes: None, ..def.clone() };
        s.save(d.path()).unwrap();
        assert_eq!(Settings::load(d.path()), s);
        let raw: Value = serde_json::from_slice(&folio_store::fs::read(Settings::path(d.path())).unwrap()).unwrap();
        assert_eq!(raw["remoteImages"], true);
        assert_eq!(raw["reduceMotion"], true);
        // out-of-range minutes are clamped, junk keeps the default
        let v = json!({"autoLockMinutes": 500, "remoteImages": "yes"});
        let l = Settings::from_json(&v);
        assert_eq!(l.auto_lock_minutes, Some(60));
        assert!(!l.remote_images);
    }

    #[test]
    fn page_embeds_default_inside_and_round_trip() {
        assert!(!Settings::default().page_embeds_as_link);
        let s = Settings { page_embeds_as_link: true, ..Settings::default() };
        assert!(Settings::from_json(&s.to_json()).page_embeds_as_link);
        assert!(!Settings::from_json(&json!({"pageEmbeds": "otra"})).page_embeds_as_link);
    }

    #[test]
    fn format_bar_round_trips_and_defaults_to_floating() {
        assert_eq!(Settings::default().format_bar, FormatBar::Float);
        for f in FormatBar::ALL {
            let s = Settings { format_bar: f, ..Settings::default() };
            assert_eq!(Settings::from_json(&s.to_json()).format_bar, f);
        }
        assert_eq!(Settings::from_json(&json!({"textBar": "sideways"})).format_bar, FormatBar::Float);
        // files from before: the old default does not count as a choice, the others do
        assert_eq!(Settings::from_json(&json!({"formatBar": "both"})).format_bar, FormatBar::Float);
        assert_eq!(Settings::from_json(&json!({"formatBar": "top"})).format_bar, FormatBar::Top);
        assert!(FormatBar::Top.top() && !FormatBar::Top.floating());
        assert!(!FormatBar::Float.top() && FormatBar::Float.floating());
    }

    #[test]
    fn sizes_and_widths_round_trip() {
        let old = Settings::from_json(&json!({"sidebarNav": "row"}));
        assert_eq!((old.density, old.rail_names, old.sidebar_width, old.panel_width), (Density::Normal, false, None, None));
        for (density, _) in DENSITIES {
            let s = Settings { density, rail_names: true, sidebar_width: Some(310), panel_width: Some(420), ..Settings::default() };
            assert_eq!(Settings::from_json(&s.to_json()), s);
        }
        assert_eq!((density_step(Density::Normal, 1), density_step(Density::Large, 1), density_step(Density::Compact, -1)), (Density::Large, Density::Large, Density::Compact));
        let s = Settings { enter_new_block: false, task_alerts: false, ..Settings::default() };
        assert_eq!(Settings::from_json(&s.to_json()), s);
        assert!(Settings::from_json(&json!({})).enter_new_block);
        let odd = Settings::from_json(&json!({"density": "huge", "sidebarWidth": 5, "panelWidth": "wide"}));
        assert_eq!((odd.density, odd.sidebar_width, odd.panel_width), (Density::Normal, Some(200), None));
    }

    #[test]
    fn the_bar_of_a_phone() {
        let bar = |v: Value| Settings::from_json(&json!({ "phoneBar": v })).phone_bar;
        assert_eq!(Settings::from_json(&json!({})).phone_bar, PhoneTool::BAR);
        assert_eq!(bar(json!(["quill", "new", "quill", "other", "tree"])), [PhoneTool::Quill, PhoneTool::New, PhoneTool::Tree]);
        // «+» cannot be missing, from the file or from Ajustes.
        assert_eq!(bar(json!(["tree", "tabs"])), [PhoneTool::Tree, PhoneTool::New, PhoneTool::Tabs]);
        let full = bar(json!(["tree", "search", "tabs", "quill", "task", "home"]));
        assert!(full.contains(&PhoneTool::New) && full.len() == PhoneTool::MOST);
        let mut b = PhoneTool::BAR.to_vec();
        PhoneTool::New.toggle(&mut b);
        assert_eq!(b, PhoneTool::BAR);
        PhoneTool::Tabs.toggle(&mut b);
        PhoneTool::Task.toggle(&mut b);
        PhoneTool::Home.toggle(&mut b);
        PhoneTool::Tabs.toggle(&mut b); // there is no room left
        assert_eq!(b.len(), PhoneTool::MOST);
        let s = Settings { phone_bar: b, phone_pull: PhonePull::Task, ..Settings::default() };
        assert_eq!(Settings::from_json(&s.to_json()), s);
    }

    #[test]
    fn the_navigation_layout_round_trips_and_starts_as_a_row() {
        assert_eq!(Settings::from_json(&json!({})).nav, NavLayout::Row);
        assert_eq!(Settings::from_json(&json!({"sidebarNav": 3})).nav, NavLayout::Row);
        for (nav, ..) in NAV_LAYOUTS {
            let s = Settings { nav, ..Settings::default() };
            assert_eq!(Settings::from_json(&s.to_json()), s);
        }
    }

    #[test]
    fn week_start_defaults_to_monday_and_ignores_junk() {
        assert_eq!(Settings::default().week_start, 0);
        for w in [0, 5, 6] {
            let s = Settings { week_start: w, ..Settings::default() };
            assert_eq!(Settings::from_json(&s.to_json()).week_start, w);
        }
        assert_eq!(Settings::from_json(&json!({"weekStart": 3})).week_start, 0);
        assert_eq!(Settings::from_json(&json!({})).week_start, 0);
    }

    #[test]
    fn tray_preferences_default_like_the_old_app_and_round_trip() {
        let def = Settings::default();
        assert!(def.close_to_tray && !def.minimize_to_tray && !def.tray_notice_shown);
        let s = Settings { close_to_tray: false, minimize_to_tray: true, tray_notice_shown: true, ..def };
        assert_eq!(Settings::from_json(&s.to_json()), s);
        assert!(Settings::from_json(&json!({})).close_to_tray, "a file from before the setting keeps it on");
    }

    #[test]
    fn names_language_follows_the_system_on_a_new_installation_and_never_changes() {
        use folio_i18n::Lang;
        // New installation (empty data folder): the system's language, written down.
        let d = TempDir::new().unwrap();
        assert_eq!(names_language_at_start(d.path(), Lang::En), Lang::En);
        assert_eq!(Settings::load(d.path()).names_language.as_deref(), Some("en"));
        // Later starts keep it, whatever the system or the interface says now.
        assert_eq!(names_language_at_start(d.path(), Lang::Es), Lang::En);
        let mut s = Settings::load(d.path());
        s.language = Some("es".into());
        s.save(d.path()).unwrap();
        assert_eq!(names_language_at_start(d.path(), Lang::Es), Lang::En);

        // An installation from before (settings.json without the field): Spanish, on any system.
        let old = TempDir::new().unwrap();
        folio_store::fs::write(Settings::path(old.path()), br#"{"appearance":"dark"}"#).unwrap();
        assert_eq!(names_language_at_start(old.path(), Lang::En), Lang::Es);
        assert_eq!(Settings::load(old.path()).names_language.as_deref(), Some("es"));
        // Only a log folder (settings never saved): also from before.
        let logs_only = TempDir::new().unwrap();
        folio_store::fs::create_dir_all(logs_only.path().join(crate::crash::LOGS_DIR)).unwrap();
        assert_eq!(names_language_at_start(logs_only.path(), Lang::En), Lang::Es);
    }

    #[test]
    fn the_first_run_mark_round_trips_and_is_absent_by_default() {
        assert_eq!(Settings::default().first_run, None);
        assert!(Settings::default().to_json()["onboarding"].is_null());
        let m = FirstRunMark { done: false, step: "look".into(), notebook: Some("nb1".into()), name: "Diario".into(), icon: "star".into(), encrypted: true, cloud: true, at_ms: 5 };
        let s = Settings { first_run: Some(m.clone()), ..Settings::default() };
        assert_eq!(Settings::from_json(&s.to_json()).first_run, Some(m));
        assert_eq!(s.to_json()["onboarding"]["version"], FIRST_RUN_VERSION);
        assert!(s.to_json()["onboarding"].get("password").is_none());
        // junk is ignored
        assert_eq!(Settings::from_json(&json!({"onboarding": 3})).first_run, None);
    }

    #[test]
    fn crash_reports_are_off_by_default_and_round_trip() {
        assert!(!Settings::default().crash_reports);
        assert!(!Settings::from_json(&json!({})).crash_reports, "a file from before the setting keeps it off");
        let s = Settings { crash_reports: true, ..Settings::default() };
        assert_eq!(Settings::from_json(&s.to_json()), s);
        assert_eq!(s.to_json()["crashReports"], true);
    }

    #[test]
    fn explicit_looks_ignore_the_system() {
        let dark = Settings { appearance: AppearancePref::Dark, ..Settings::default() };
        assert_eq!(dark.resolved(Appearance::Light), Appearance::Dark);
        let light = Settings { appearance: AppearancePref::Light, ..Settings::default() };
        assert_eq!(light.resolved(Appearance::Dark), Appearance::Light);
    }
}
