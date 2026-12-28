//! Ajustes: a tab with a searchable category list on the left and the pane of the
//! chosen category on the right. General, Apariencia, Editor, Libreta y seguridad and Acerca de are real;
//! the other categories of the design exist in the list and say honestly that they are coming
//! ("Próximamente") instead of showing controls that do nothing.
//!
//! Every change is applied at once (no Save button) by emitting `SettingsEvent::Changed`; the app
//! installs the tokens and writes the preferences file.

use folio_ui::Appearance;
use folio_ui::forms::{Segmented, SettingsGroup, SettingsRow, SettingsSection, Slider};
use folio_ui::motion::{fade_in, replay_id};
use folio_ui::prelude::*;
use folio_ui::primitives::{Button, Switch};
use folio_ui::surfaces::{CalloutTone, EmptyState};
use folio_ui::tokens;
use gpui::prelude::*;
use gpui::{AnyElement, App, Context, Entity, EventEmitter, FontWeight, Render, SharedString, Subscription, Window, div, px};

use crate::field::{FieldEvent, TextField};
use crate::prefs::{Accent, AppearancePref, DEFAULT_AUTO_LOCK_MINUTES, Settings};
use crate::recovery_pdf::spanish_date;
use crate::sec_dialogs::DialogKind;
use folio_ui::TitleFont;

/// What Ajustes needs to know about the open notebook.
#[derive(Clone, Debug)]
pub struct NotebookSecurity {
    pub encrypted: bool,
    pub recovery_ms: Option<i64>,
    pub name: String,
    pub has_notebook: bool,
    pub panel_open: bool,
    /// «Desbloqueo rápido» on this computer (None while it is being read).
    pub quick: Option<crate::quick_unlock::QuickState>,
}

/// What Ajustes asks of the app.
pub enum SettingsEvent {
    /// Preferences changed (new value, system appearance to resolve "Sistema" against).
    Changed(Settings, Appearance),
    /// folio_i18n::tr_static!("shell-tray-lock-now").
    LockNow,
    /// «Desbloqueo rápido» switched off (turning it on opens `DialogKind::QuickUnlock`).
    QuickOff,
    /// Open a password dialog.
    Dialog(DialogKind),
    /// The folio_i18n::tr_static!("shell-settings-side-panel") switch.
    PanelOpen(bool),
    /// «Abrir Folio al iniciar Windows» (the app writes the registry and answers with `set_autostart`).
    Autostart(bool),
    /// Something of «Copias de seguridad» (see `backups.rs`).
    Backup(crate::backups::BackupAction),
    /// Something of «Actualizaciones» (see `updates.rs`).
    Update(crate::updates::UpdateAction),
    /// «Cabecera de Inicio»: Home with its «Personalizar» open (the tab of Ajustes stays).
    CustomiseHome,
    /// «Volver a ver la bienvenida»: the three settings screens of the first use.
    ReplayWelcome,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Cat {
    General,
    Appearance,
    Editor,
    Security,
    Backups,
    Cloud,
    Quill,
    Meetings,
    Integrations,
    Shortcuts,
    About,
}

const CATS: [(Cat, IconName); 11] = [
    (Cat::General, IconName::SlidersHorizontal),
    (Cat::Appearance, IconName::Sun),
    (Cat::Editor, IconName::Type),
    (Cat::Security, IconName::ShieldCheck),
    (Cat::Backups, IconName::Cloud),
    (Cat::Cloud, IconName::CloudCheck),
    (Cat::Quill, IconName::Quill),
    (Cat::Meetings, IconName::Video),
    (Cat::Integrations, IconName::Link),
    (Cat::Shortcuts, IconName::Hash),
    (Cat::About, IconName::Info),
];

impl Cat {
    fn key(self) -> &'static str {
        match self {
            Cat::General => "general",
            Cat::Appearance => "appearance",
            Cat::Editor => "editor",
            Cat::Security => "security",
            Cat::Backups => "backups",
            Cat::Cloud => "cloud",
            Cat::Quill => "quill",
            Cat::Meetings => "meetings",
            Cat::Integrations => "integrations",
            Cat::Shortcuts => "shortcuts",
            Cat::About => "about",
        }
    }

    /// The category's name in the interface language.
    fn label(self) -> &'static str {
        match self {
            Cat::General => folio_i18n::tr_static!("shell-settings-cat-general"),
            Cat::Appearance => folio_i18n::tr_static!("shell-settings-cat-appearance"),
            Cat::Editor => folio_i18n::tr_static!("shell-settings-cat-editor"),
            Cat::Security => folio_i18n::tr_static!("shell-settings-cat-security"),
            Cat::Backups => folio_i18n::tr_static!("shell-settings-cat-backups"),
            Cat::Cloud => folio_i18n::tr_static!("shell-settings-cat-cloud"),
            Cat::Quill => folio_i18n::tr_static!("shell-settings-cat-quill"),
            Cat::Meetings => folio_i18n::tr_static!("shell-settings-cat-meetings"),
            Cat::Integrations => folio_i18n::tr_static!("shell-settings-cat-integrations"),
            Cat::Shortcuts => folio_i18n::tr_static!("shell-settings-cat-shortcuts"),
            Cat::About => folio_i18n::tr_static!("shell-settings-cat-about"),
        }
    }

    /// What the search matches for this category: its name and keywords in every language Folio ships
    /// (searching «password» finds «Contraseña» in a Spanish interface and the other way round).
    fn search_text(self) -> String {
        let mut out = String::new();
        for lang in folio_i18n::Lang::ALL {
            out.push(' ');
            out.push_str(&folio_i18n::tr_in(lang, &format!("shell-settings-cat-{}", self.key()), None));
            out.push(' ');
            out.push_str(&match self {
                Cat::General => crate::wording::general_search_words_in(lang).to_string(),
                _ => folio_i18n::tr_in(lang, &format!("shell-settings-words-{}", self.key()), None),
            });
        }
        out
    }
}

/// Which categories match a search text (label or keywords, accents and case ignored).
pub fn filter_categories(query: &str) -> Vec<usize> {
    let q = fold(query);
    CATS.iter()
        .enumerate()
        // A browser has no tray, no folder for copies and, for now, no recording, Quill or accounts of calendars.
        .filter(|(_, (c, _))| !(cfg!(target_arch = "wasm32") && matches!(c, Cat::Backups | Cat::Meetings | Cat::Integrations)))
        .filter(|(_, (c, _))| {
            q.is_empty()
                || fold(&c.search_text()).contains(&q)
                || (*c == Cat::Quill && crate::quill::SettingsPage::offered().iter().any(|p| fold(p.label()).contains(&q) || fold(p.keywords()).contains(&q)))
                || (*c == Cat::Meetings && crate::meeting_settings::MeetingsPage::offered().iter().any(|p| fold(p.label()).contains(&q) || fold(p.keywords()).contains(&q)))
        })
        .map(|(i, _)| i)
        .collect()
}

fn fold(s: &str) -> String {
    s.to_lowercase().chars().map(|c| match c { 'á' => 'a', 'é' => 'e', 'í' => 'i', 'ó' => 'o', 'ú' => 'u', 'ñ' => 'n', _ => c }).collect()
}

/// A page of a category that has several.
#[derive(Clone, Copy)]
enum SubPage {
    Quill(crate::quill::SettingsPage),
    Meetings(crate::meeting_settings::MeetingsPage),
    Cloud(crate::cloud::settings_ui::CloudPage),
}

/// Less than this and the list and the page do not fit together.
const TWO_COLUMNS: f32 = 700.;

/// A page of Ajustes. The ones of Quill and Reuniones are remembered by themselves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    cat: Cat,
    cloud: Option<crate::cloud::settings_ui::CloudPage>,
}

/// The tab.
pub struct SettingsView {
    pub(crate) settings: Settings,
    nb: NotebookSecurity,
    /// What the registry says about «Abrir Folio al iniciar Windows».
    autostart: bool,
    system: Appearance,
    cat: Cat,
    cat_epoch: usize,
    /// The width it is painted in.
    room: gpui::Pixels,
    /// On a phone or in a narrow window, where the list and the page do not fit together: the page is shown.
    in_page: bool,
    /// The remembered remote pictures: where, and what they take.
    pictures: Option<(std::path::PathBuf, u64)>,
    query: Entity<TextField>,
    /// The code of the accent of one's own.
    accent_code: Entity<TextField>,
    focus_request: bool,
    /// Has the keys when no field of Ajustes has them.
    focus: gpui::FocusHandle,
    _subs: Vec<Subscription>,
    /// «Copias de seguridad»: what the app says, the interval field and its unit (see `backup_ui.rs`).
    pub(crate) bk: Option<crate::backups::BackupPane>,
    pub(crate) bk_every: Entity<TextField>,
    /// The server or NAS being set up, in its row, and how the others' backups show.
    pub(crate) far_form: Option<Entity<crate::far::ui::FarForm>>,
    pub(crate) far_others: bool,
    pub(crate) far_stop: bool,
    pub(crate) bk_unit: usize,
    pub(crate) bk_err: Option<&'static str>,
    pub(crate) bk_shown_every: u32,
    /// «Acerca de» and «Licencias de terceros» (see `about_view.rs`).
    pub(crate) about: crate::about_view::AboutState,
    /// «Actualizaciones»: what the app says (see `update_ui.rs`).
    pub(crate) upd: Option<crate::updates::UpdatePane>,
    /// «Registro e informes de fallo»: the line after an action (see `crash_ui.rs`).
    pub(crate) crash_note: crate::crash_ui::CrashPaneNote,
    /// «Integraciones» of the open notebook (the app owns it; see `integrations_view.rs`).
    pub(crate) integ: Option<Entity<crate::integrations_view::IntegrationsView>>,
    integ_sub: Option<Subscription>,
    /// «Folio Cloud», and «Sincronizar esta libreta» (see `cloud/settings_ui.rs`).
    cloud: Option<(Entity<crate::cloud::settings_ui::CloudSettings>, Subscription)>,
    /// Ajustes › Reuniones › Grabación: the open device dropdown (see `meeting_settings.rs`).
    pub(crate) dev_menu: crate::meeting_settings::DeviceMenu,
    /// «Atajos»: the one being typed (see `keys_view.rs`).
    pub(crate) typing: crate::keys_view::Typing,
}

impl EventEmitter<SettingsEvent> for SettingsView {}

impl SettingsView {
    /// Ajustes with the current preferences, opened on General, the first category.
    /// Where remote pictures are remembered: what they take is counted now, off the UI thread.
    pub fn set_pictures(&mut self, dir: std::path::PathBuf, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let d = dir.clone();
            let n = cx.background_spawn(async move { crate::attach::cache_size(&d) }).await;
            this.update(cx, |this, cx| {
                this.pictures = Some((dir, n));
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn empty_pictures(&mut self, cx: &mut Context<Self>) {
        let Some((dir, n)) = &mut self.pictures else { return };
        *n = 0;
        let dir = dir.clone();
        cx.background_spawn(async move { crate::attach::empty_cache(&dir) }).detach();
        cx.notify();
    }

    pub fn new(settings: Settings, nb: NotebookSecurity, cx: &mut Context<Self>) -> Self {
        let query = cx.new(|cx| TextField::plain("set-search", folio_i18n::tr_static!("shell-settings-search"), cx));
        let sub = cx.subscribe(&query, |this, _, ev: &FieldEvent, cx| match ev {
            FieldEvent::Escape => this.query.update(cx, |f, cx| f.clear(cx)),
            FieldEvent::Changed => {
                let hits = filter_categories(this.query.read(cx).value());
                if let Some(&first) = hits.first() {
                    if !hits.iter().any(|&i| CATS[i].0 == this.cat) {
                        this.select(CATS[first].0, cx);
                    }
                }
                cx.notify();
            }
            FieldEvent::Submit => {}
        });
        let bk_every = cx.new(|cx| TextField::plain("set-bk-every", "1", cx).max_chars(5));
        let sub2 = cx.subscribe(&bk_every, |this, _, ev: &FieldEvent, cx| {
            if matches!(ev, FieldEvent::Changed | FieldEvent::Submit) {
                this.backup_interval_edited(cx);
            }
        });
        let accent_code = cx.new(|cx| TextField::plain("set-accent-code", "#5E7A2E", cx).max_chars(7).compact());
        let sub3 = cx.subscribe(&accent_code, |this, f, ev: &FieldEvent, cx| {
            if !matches!(ev, FieldEvent::Changed | FieldEvent::Submit) {
                return;
            }
            let typed = f.read(cx).value().trim().trim_start_matches('#').to_ascii_lowercase();
            match Accent::from_key(&format!("#{typed}")) {
                Some(a) if a != this.settings.accent && matches!(this.settings.accent, Accent::Own(_)) => this.change(|s| s.accent = a, cx),
                Some(_) => {}
                None if matches!(ev, FieldEvent::Submit) => f.update(cx, |f, cx| f.fail(cx)),
                None => {}
            }
        });
        Self {
            accent_code,
            settings,
            nb,
            autostart: false,
            system: Appearance::Light,
            cat: Cat::General,
            cat_epoch: 0,
            in_page: false,
            pictures: None,
            query,
            room: px(0.),
            focus: cx.focus_handle(),
            focus_request: true,
            _subs: vec![sub, sub2, sub3],
            bk: None,
            bk_every,
            far_form: None,
            far_others: false,
            far_stop: false,
            bk_unit: 2,
            bk_err: None,
            bk_shown_every: 0,
            about: crate::about_view::AboutState::new(cx),
            upd: None,
            crash_note: Default::default(),
            integ: None,
            integ_sub: None,
            cloud: None,
            dev_menu: Default::default(),
            typing: Default::default(),
        }
    }

    /// Asked for again with its tab already there: from the list, where there is one at a time.
    pub fn reopen(&mut self, cx: &mut Context<Self>) {
        self.in_page = false;
        self.focus_request = true;
        cx.notify();
    }

    /// Before each frame: what is set now (the app changes some by itself while the tab is there) and the room
    /// there is. No repaint is asked for: it is about to be painted.
    pub(crate) fn follow(&mut self, settings: &Settings, panel_open: bool, room: gpui::Pixels) {
        if self.settings != *settings {
            self.settings = settings.clone();
        }
        self.nb.panel_open = panel_open;
        self.room = room;
    }

    /// The name of what is shown, for the bar of a phone.
    pub(crate) fn phone_title(&self) -> &'static str {
        if self.in_page { self.cat.label() } else { folio_i18n::tr_static!("shell-settings-title") }
    }

    /// The open notebook changed (recovery key made, notebook encrypted...).
    pub fn set_notebook(&mut self, nb: NotebookSecurity, cx: &mut Context<Self>) {
        self.nb = nb;
        cx.notify();
    }

    /// The autostart entry as the registry has it now.
    pub fn set_autostart(&mut self, on: bool, cx: &mut Context<Self>) {
        self.autostart = on;
        cx.notify();
    }

    /// The «Integraciones» pane of the open notebook (`None`: no notebook).
    pub fn set_integrations(&mut self, integ: Option<Entity<crate::integrations_view::IntegrationsView>>, cx: &mut Context<Self>) {
        // Its dialogs draw over this view: repaint when it changes.
        self.integ_sub = integ.as_ref().map(|i| cx.observe(i, |_, _, cx| cx.notify()));
        self.integ = integ;
        cx.notify();
    }

    /// «Folio Cloud» (the app makes it: its rows ask the app for dialogs).
    pub(crate) fn set_cloud(&mut self, v: Entity<crate::cloud::settings_ui::CloudSettings>, cx: &mut Context<Self>) {
        // Its sub-pages are in this sidebar, and a row of it in «Libreta y seguridad».
        let sub = cx.observe(&v, |_, _, cx| cx.notify());
        self.cloud = Some((v, sub));
    }

    /// Where it is, to come back to it in another Ajustes.
    pub(crate) fn place(&self, cx: &gpui::App) -> Place {
        Place { cat: self.cat, cloud: self.cloud.as_ref().and_then(|(v, _)| v.read(cx).page(cx)) }
    }

    pub(crate) fn go_to(&mut self, p: Place, cx: &mut Context<Self>) {
        // Whatever asked to open the notebook again (a dialog) keeps the keys.
        self.focus_request = false;
        self.select(p.cat, cx);
        if let Some(page) = p.cloud.filter(|_| p.cat == Cat::Cloud) {
            self.select_sub(SubPage::Cloud(page), cx);
        }
    }

    /// Show «Folio Cloud» (from the status bar).
    pub(crate) fn open_cloud(&mut self, cx: &mut Context<Self>) {
        self.select(Cat::Cloud, cx);
    }

    /// Show «Copias de seguridad» (from the status bar after a failed backup).
    pub fn open_backups(&mut self, cx: &mut Context<Self>) {
        self.select(Cat::Backups, cx);
    }

    /// Show «Actualizaciones», which lives in «Acerca de» (from the status bar).
    pub(crate) fn open_updates(&mut self, cx: &mut Context<Self>) {
        self.select(Cat::About, cx);
        if self.about.sub {
            self.about.sub = false;
            cx.notify();
        }
    }

    pub(crate) fn show_integrations(&mut self, cx: &mut Context<Self>) {
        self.select(Cat::Integrations, cx);
    }

    fn select(&mut self, c: Cat, cx: &mut Context<Self>) {
        self.in_page = true;
        cx.notify();
        self.stop_typing(cx);
        if self.cat != c {
            self.cat = c;
            self.about.sub = false;
            self.cat_epoch += 1;
            if let (Cat::Cloud, Some((v, _))) = (c, &self.cloud) {
                v.update(cx, |v, cx| v.refresh(cx));
            }
            if c == Cat::Backups {
                cx.emit(SettingsEvent::Backup(crate::backups::BackupAction::Shown));
            }
            cx.notify();
        }
    }

    /// The pages of the open category, if it has some: their names, which one is shown and how to go.
    fn sub_pages(&self, cx: &mut Context<Self>) -> Vec<(&'static str, bool, SubPage)> {
        match self.cat {
            Cat::Quill => {
                let now = crate::quill::settings_page(cx);
                crate::quill::SettingsPage::offered().iter().map(|&p| (p.label(), p == now, SubPage::Quill(p))).collect()
            }
            Cat::Meetings => {
                let now = crate::meeting_settings::settings_page(cx);
                crate::meeting_settings::MeetingsPage::offered().iter().map(|&p| (p.label(), p == now, SubPage::Meetings(p))).collect()
            }
            Cat::Cloud => {
                let Some(now) = self.cloud.as_ref().and_then(|c| c.0.read(cx).page(cx)) else { return vec![] };
                crate::cloud::settings_ui::CloudPage::ALL.into_iter().map(|p| (p.label(), p == now, SubPage::Cloud(p))).collect()
            }
            _ => vec![],
        }
    }

    /// Folio Cloud › «Ajustes».
    pub(crate) fn open_prefs(&mut self, cx: &mut Context<Self>) {
        self.select_sub(SubPage::Cloud(crate::cloud::settings_ui::CloudPage::Prefs), cx);
    }

    /// Folio Cloud › «Equipo».
    pub(crate) fn open_team(&mut self, cx: &mut Context<Self>) {
        self.select_sub(SubPage::Cloud(crate::cloud::settings_ui::CloudPage::Team), cx);
    }

    fn select_sub(&mut self, page: SubPage, cx: &mut Context<Self>) {
        match page {
            SubPage::Quill(p) => self.select_quill_page(p, cx),
            SubPage::Meetings(p) => self.select_meetings_page(p, cx),
            SubPage::Cloud(p) => {
                self.in_page = true;
                cx.notify();
                let Some((v, _)) = self.cloud.as_ref().filter(|c| c.0.read(cx).page(cx) != Some(p)) else { return };
                v.update(cx, |v, cx| v.set_page(p, cx));
                self.cat_epoch += 1;
            }
        }
    }

    /// The pages of a category under it in the sidebar, indented, with a guide line, sliding in. On a phone, over the
    /// page itself, side by side.
    /// `phone`: lying over the page, where the list is not beside it.
    fn subnav(&self, phone: bool, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        use gpui::AnimationExt as _;
        let pages = self.sub_pages(cx);
        if pages.is_empty() {
            return None;
        }
        let items = pages.into_iter().enumerate().map(|(i, (label, on, page))| {
            div()
                .id(("set-sub", i))
                .flex()
                .flex_none()
                .items_center()
                .h(t.control_md)
                .px(if phone { t.space_3 } else { t.space_2_5 })
                .rounded(t.radius_md)
                .cursor_pointer()
                .text_size(t.text_sm)
                .bg(if on && phone { t.accent_soft } else if on { t.surface_hover } else { gpui::transparent_black() })
                .text_color(if on && phone { t.accent_text } else if on { t.text_strong } else { t.text_muted })
                .when(on, |d| d.font_weight(FontWeight::MEDIUM))
                .hover(|s| if on { s } else { s.bg(t.surface_hover).text_color(t.text) })
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| this.select_sub(page, cx)))
        });
        if phone {
            let row = div().flex().flex_none().w_full().gap(t.space_1).px(t.space_4).pb(t.space_3).id("set-subs").children(items);
            return Some(folio_ui::touch::sideways(row).into_any_element());
        }
        let col = div().flex().flex_col().gap(t.space_0_5).ml(t.space_5).pl(t.space_2).border_l_1().border_color(t.border_subtle).children(items);
        if t.reduce_motion {
            return Some(col.into_any_element());
        }
        // (not replayed when only the page changes)
        let id = SharedString::from(format!("set-subs-{}", self.cat.label()));
        Some(col.with_animation(id, folio_ui::motion::anim(t, t.motion_base, t.ease_out), |d, v| d.opacity(v).mt(px(-6. * (1. - v)))).into_any_element())
    }

    fn select_quill_page(&mut self, page: crate::quill::SettingsPage, cx: &mut Context<Self>) {
        self.in_page = true;
        cx.notify();
        if crate::quill::settings_page(cx) != page {
            crate::quill::set_settings_page(page, cx);
            self.cat_epoch += 1;
            cx.notify();
        }
    }

    fn select_meetings_page(&mut self, page: crate::meeting_settings::MeetingsPage, cx: &mut Context<Self>) {
        self.in_page = true;
        cx.notify();
        if crate::meeting_settings::settings_page(cx) != page {
            crate::meeting_settings::set_settings_page(page, cx);
            self.cat_epoch += 1;
            cx.notify();
        }
    }

    /// Show Ajustes › Quill (from Quill's model chip and its error cards).
    pub(crate) fn open_quill(&mut self, cx: &mut Context<Self>) {
        self.select(Cat::Quill, cx);
        self.select_quill_page(crate::quill::SettingsPage::Model, cx);
    }

    /// On a phone, «back»: from a page to the list. `false`: it was the list already.
    pub(crate) fn step_back(&mut self, cx: &mut Context<Self>) -> bool {
        cx.notify();
        std::mem::take(&mut self.in_page)
    }

    pub(crate) fn change(&mut self, f: impl FnOnce(&mut Settings), cx: &mut Context<Self>) {
        f(&mut self.settings);
        cx.emit(SettingsEvent::Changed(self.settings.clone(), self.system));
        cx.notify();
    }

    /// A callback for the stateless builders that edits this view.
    pub(crate) fn bind<T: 'static>(
        cx: &Context<Self>,
        f: impl Fn(&mut Self, T, &mut Context<Self>) + 'static,
    ) -> impl Fn(T, &mut Window, &mut App) + 'static {
        let me = cx.entity();
        move |v, _, app| me.update(app, |this, cx| f(this, v, cx))
    }

    // -- panes ---------------------------------------------------------------------------------

    /// The accents: Folio's, one's own and the system's; under them, which one it is or how to choose one's own.
    fn accents(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let now = self.settings.accent;
        let own = match now {
            Accent::Own(c) => c,
            a => {
                // as it is over light: what is shown over dark is already lightened, and one's own is lightened then
                let c: gpui::Rgba = a.color(&Tokens::new(folio_ui::Appearance::Light, cx)).into();
                (((c.r * 255.) as u32) << 16) | (((c.g * 255.) as u32) << 8) | (c.b * 255.) as u32
            }
        };
        let dot = |id: String, on: bool, inside: gpui::Div| {
            folio_ui::tap(SharedString::from(id))
                .flex()
                .items_center()
                .justify_center()
                .size(px(30.))
                .rounded(t.radius_full)
                .border_2()
                .border_color(if on { t.text_strong } else { gpui::transparent_black() })
                .cursor_pointer()
                .child(inside.size(px(20.)).rounded(t.radius_full))
        };
        let mut row = div().flex().flex_wrap().items_center().gap(t.space_1_5).children(Accent::ALL.map(|a| {
            dot(format!("set-accent-{}", a.key()), now == a, div().bg(a.color(t)))
                .tooltip(folio_ui::primitives::Tooltip::text(a.label()))
                .on_click(cx.listener(move |this, _, _, cx| this.change(|s| s.accent = a, cx)))
        }));
        let wheel = div().overflow_hidden().flex().children((0..4).map(|i| {
            let hue = |i: u8| gpui::hsla(f32::from(i) / 4., 0.62, 0.55, 1.);
            let d = div().flex_1().h_full();
            // (a parent does not cut its children to its corners)
            let d = if i == 0 { d.rounded_l(px(10.)) } else if i == 3 { d.rounded_r(px(10.)) } else { d };
            d.bg(gpui::linear_gradient(90., gpui::linear_color_stop(hue(i), 0.), gpui::linear_color_stop(hue(i + 1), 1.)))
        }));
        row = row.child(
            dot("set-accent-own".into(), matches!(now, Accent::Own(_)), wheel)
                .tooltip(folio_ui::primitives::Tooltip::text(folio_i18n::tr_static!("data-prefs-accent-own")))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.accent_code.update(cx, |f, cx| f.set_value(&format!("#{own:06X}"), cx));
                    this.change(|s| s.accent = Accent::Own(own), cx)
                })),
        );
        if !cfg!(target_arch = "wasm32") {
            let b = Button::new("set-accent-system", folio_i18n::tr_static!("data-prefs-accent-system")).sm();
            // (the same ring as the colours')
            let ring = div().p(px(2.)).rounded(t.radius_md).border_2().border_color(if now == Accent::System { t.text_strong } else { gpui::transparent_black() });
            row = row.child(ring.child(b.outline().on_click(cx.listener(|this, _, _, cx| this.change(|s| s.accent = Accent::System, cx)))));
        }
        let under = if let Accent::Own(c) = now {
            let hue = gpui::Hsla::from(gpui::rgb(c)).h;
            let slider = folio_ui::forms::Slider::new("set-accent-hue", 0, 359, (hue * 360.) as u32 % 360).hues().value_label(|_| SharedString::default()).on_change(Self::bind(cx, |this: &mut Self, h: u32, cx| {
                let c: gpui::Rgba = gpui::hsla(h as f32 / 360., 0.5, 0.4, 1.).into();
                let b = |v: f32| (v * 255.).round() as u32;
                let c = (b(c.r) << 16) | (b(c.g) << 8) | b(c.b);
                this.change(|s| s.accent = Accent::Own(c), cx);
                this.accent_code.update(cx, |f, cx| f.set_value(&format!("#{c:06X}"), cx));
            }));
            let line = div()
                .flex()
                .items_center()
                .gap(t.space_4)
                .child(div().w(px(110.)).flex_none().child(self.accent_code.clone()))
                .child(div().flex_1().min_w_0().child(slider));
            let el = div().flex().flex_col().gap(t.space_1_5).child(line).child(div().text_size(t.text_xs).text_color(t.text_faint).child(folio_i18n::tr_static!("shell-settings-accent-own-hint")));
            folio_ui::motion::slide_in(el, "set-accent-own-line", t, folio_ui::motion::Edge::Top, px(4.), t.motion_base).into_any_element()
        } else {
            div().text_size(t.text_xs).text_color(t.text_muted).child(now.label()).into_any_element()
        };
        div().flex().flex_col().gap(t.space_2).child(row).child(under).into_any_element()
    }

    fn appearance_pane(&self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let s = &self.settings;
        let mode = match s.appearance {
            AppearancePref::System => 0,
            AppearancePref::Light => 1,
            AppearancePref::Dark => 2,
            AppearancePref::Oled => 3,
        };
        let theme = Segmented::new(
            "set-theme",
            vec![(folio_i18n::tr_static!("shell-settings-theme-system").into(), Some(IconName::Monitor)), (folio_i18n::tr_static!("shell-settings-theme-light").into(), Some(IconName::Sun)), (folio_i18n::tr_static!("shell-settings-theme-dark").into(), Some(IconName::Moon)), (folio_i18n::tr_static!("shell-settings-theme-oled").into(), None)],
            mode,
        )
        .on_select(Self::bind(cx, |this: &mut Self, i: usize, cx| {
            this.change(|s| s.appearance = [AppearancePref::System, AppearancePref::Light, AppearancePref::Dark, AppearancePref::Oled][i.min(3)], cx)
        }));
        let accents = self.accents(t, cx);
        let font = Segmented::new(
            "set-font",
            vec![("Serif".into(), None), ("Sans".into(), None)],
            if s.title_font == TitleFont::Serif { 0 } else { 1 },
        )
        .on_select(Self::bind(cx, |this: &mut Self, i: usize, cx| {
            this.change(|s| s.title_font = if i == 0 { TitleFont::Serif } else { TitleFont::Sans }, cx)
        }));
        let nav = Segmented::new(
            "set-nav",
            crate::prefs::NAV_LAYOUTS.iter().map(|(l, ..)| (crate::prefs::nav_layout_label(*l).into(), None)).collect(),
            crate::prefs::NAV_LAYOUTS.iter().position(|(l, ..)| *l == s.nav).unwrap_or(0),
        )
        .on_select(Self::bind(cx, |this: &mut Self, i: usize, cx| this.change(|s| s.nav = crate::prefs::NAV_LAYOUTS[i.min(1)].0, cx)));
        let density = Segmented::new(
            "set-density",
            crate::prefs::DENSITIES.iter().map(|(d, _)| (crate::prefs::density_label(*d).into(), None)).collect(),
            crate::prefs::DENSITIES.iter().position(|(d, _)| *d == s.density).unwrap_or(1),
        )
        .on_select(Self::bind(cx, |this: &mut Self, i: usize, cx| this.change(|s| s.density = crate::prefs::DENSITIES[i.min(2)].0, cx)));
        let names = Switch::new("set-rail-names", s.rail_names).on_change(Self::bind(cx, |this: &mut Self, v: bool, cx| this.change(|s| s.rail_names = v, cx)));
        // Interface language: the system's (named, so the user sees what it resolves to) or a fixed one.
        let mut langs: Vec<SharedString> = vec![folio_i18n::tr!("language-system", name = folio_i18n::system_lang().native_name()).into()];
        langs.extend(folio_i18n::Lang::ALL.iter().map(|l| SharedString::from(l.native_name())));
        let lang_now = s.language.as_deref().and_then(folio_i18n::Lang::from_code);
        let lang_sel = lang_now.and_then(|l| folio_i18n::Lang::ALL.iter().position(|x| *x == l)).map_or(0, |i| i + 1);
        let language = folio_ui::Dropdown::new("set-language", langs, lang_sel).icon(IconName::Languages).width(px(220.)).on_select(Self::bind(cx, |this: &mut Self, i: usize, cx| {
            this.change(|s| s.language = i.checked_sub(1).and_then(|i| folio_i18n::Lang::ALL.get(i)).map(|l| l.code().to_string()), cx)
        }));
        let motion = Switch::new("set-motion", s.reduce_motion)
            .on_change(Self::bind(cx, |this: &mut Self, v: bool, cx| this.change(|s| s.reduce_motion = v, cx)));
        let home = Button::new("set-home-header", folio_i18n::tr_static!("shell-settings-customise")).outline().sm().disabled(!self.nb.has_notebook).on_click(cx.listener(|this, _, _, cx| {
            cx.emit(SettingsEvent::CustomiseHome);
        }));
        // (a phone has its own frame: where the sidebar's sections go is not its business)
        let nav = tokens(cx).phone.is_none().then(|| SettingsRow::new(folio_i18n::tr_static!("shell-settings-nav")).description(folio_i18n::tr_static!("shell-settings-nav-detail")).control(nav));
        let names = tokens(cx).phone.is_none().then(|| SettingsRow::new(folio_i18n::tr_static!("shell-settings-rail-names")).description(folio_i18n::tr_static!("shell-settings-rail-names-detail")).control(names));
        let look = SettingsSection::new(folio_i18n::tr_static!("shell-settings-appearance"))
            .child(
                SettingsGroup::new()
                    .row(SettingsRow::new(folio_i18n::tr!("language-title")).description(folio_i18n::tr!("language-detail")).control(language))
                    .row(SettingsRow::new(folio_i18n::tr_static!("shell-settings-theme")).description(crate::wording::theme_setting_note()).control(theme))
                    .row(crate::cloud::prefs_sync::only_here(SettingsRow::new(folio_i18n::tr_static!("shell-settings-density")).description(folio_i18n::tr_static!("shell-settings-density-detail")).control(density), cx))
                    .row(SettingsRow::new(folio_i18n::tr_static!("shell-settings-accent")).description(folio_i18n::tr_static!("shell-settings-accent-detail")).below(accents))
                    .row(SettingsRow::new(folio_i18n::tr_static!("shell-settings-title-font")).description(folio_i18n::tr_static!("shell-settings-title-font-detail")).control(font))
                    .rows(nav)
                    .rows(names)
                    .row(SettingsRow::new(folio_i18n::tr_static!("shell-settings-home-header")).description(folio_i18n::tr_static!("shell-settings-home-header-detail")).control(home))
                    .row(
                        SettingsRow::new(folio_i18n::tr_static!("shell-settings-reduce-motion"))
                            .description(folio_i18n::tr_static!("shell-settings-reduce-motion-detail"))
                            .control(motion),
                    ),
            )
            .into_any_element();
        let bar = tokens(cx).phone.is_some().then(|| self.phone_bar_group(cx));
        div().flex().flex_col().gap(tokens(cx).space_6).child(look).children(bar).into_any_element()
    }

    /// On a phone: what goes in its bar, in which order, and what pulling the screen down does.
    fn phone_bar_group(&self, cx: &mut Context<Self>) -> AnyElement {
        use crate::prefs::{PhonePull, PhoneTool};
        let bar = &self.settings.phone_bar;
        let order = bar.iter().copied().chain(PhoneTool::ALL.iter().map(|(t, _)| *t).filter(|t| !bar.contains(t)));
        let mut group = SettingsGroup::new();
        for (i, what) in order.enumerate() {
            let on = i < bar.len();
            let up = IconButton::new(("phone-tool-up", i), IconName::ArrowUp).sm().tooltip(folio_i18n::tr_static!("shell-phone-bar-up")).disabled(!on || i == 0).on_click(cx.listener(move |this, _, _, cx| {
                this.change(|s| s.phone_bar.swap(i - 1, i), cx);
            }));
            let shown = Switch::new(("phone-tool", i), on)
                .disabled(what == PhoneTool::New || (!on && bar.len() >= PhoneTool::MOST))
                .on_change(Self::bind(cx, move |this: &mut Self, _: bool, cx| this.change(|s| what.toggle(&mut s.phone_bar), cx)));
            group = group.row(SettingsRow::new(what.label()).control(div().flex().items_center().gap(tokens(cx).space_2).child(up).child(shown)));
        }
        let pull = Segmented::new("phone-pull", PhonePull::ALL.iter().map(|(p, _)| (p.label().into(), None)).collect(), PhonePull::ALL.iter().position(|(p, _)| *p == self.settings.phone_pull).unwrap_or(0))
            .on_select(Self::bind(cx, |this: &mut Self, i: usize, cx| this.change(|s| s.phone_pull = PhonePull::ALL[i.min(3)].0, cx)));
        SettingsSection::new(folio_i18n::tr_static!("shell-phone-bar"))
            .child(group)
            .child(SettingsGroup::new().row(SettingsRow::new(folio_i18n::tr_static!("shell-phone-pull")).control(pull)))
            .into_any_element()
    }

    fn general_pane(&self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let s = &self.settings;
        let close = Switch::new("set-close-tray", s.close_to_tray)
            .on_change(Self::bind(cx, |this: &mut Self, v: bool, cx| this.change(|s| s.close_to_tray = v, cx)));
        let min = Switch::new("set-min-tray", s.minimize_to_tray)
            .on_change(Self::bind(cx, |this: &mut Self, v: bool, cx| this.change(|s| s.minimize_to_tray = v, cx)));
        let auto = Switch::new("set-autostart", self.autostart).on_change(Self::bind(cx, |this: &mut Self, v: bool, cx| {
            this.autostart = v;
            cx.emit(SettingsEvent::Autostart(v));
            cx.notify();
        }));
        let bg = SettingsSection::new(folio_i18n::tr_static!("shell-settings-background"))
            .child(
                div()
                    .text_size(t.text_sm)
                    .text_color(t.text_muted)
                    .pb(t.space_2)
                    .child(crate::wording::tray_intro()),
            )
            .child(
                SettingsGroup::new()
                    .row(crate::cloud::prefs_sync::only_here(SettingsRow::new(crate::wording::tray_close_title())
                            .description(crate::wording::tray_close_detail())
                            .control(close), cx),)
                    .row(crate::cloud::prefs_sync::only_here(SettingsRow::new(crate::wording::minimize_title()).description(crate::wording::minimize_detail()).control(min), cx))
                    .row(crate::cloud::prefs_sync::only_here(SettingsRow::new(crate::wording::autostart_title()).description(crate::wording::autostart_detail()).control(auto), cx)),
            );
        let replay = Self::bind(cx, |_: &mut Self, _: (), cx| cx.emit(SettingsEvent::ReplayWelcome));
        let welcome = SettingsSection::new(folio_i18n::tr_static!("shell-settings-welcome")).child(SettingsGroup::new().row(
            SettingsRow::new(folio_i18n::tr_static!("shell-settings-welcome-replay"))
                .description(folio_i18n::tr_static!("shell-settings-welcome-detail"))
                .control(Button::new("set-replay", folio_i18n::tr_static!("shell-settings-view")).outline().sm().on_click(move |_, w, cx| replay((), w, cx))),
        ));
        let week = Segmented::new(
            "set-week-start",
            crate::prefs::WEEK_STARTS.iter().map(|(w, _)| (crate::prefs::week_start_label(*w).into(), None)).collect(),
            crate::prefs::WEEK_STARTS.iter().position(|(w, _)| *w == s.week_start).unwrap_or(0),
        )
        .on_select(Self::bind(cx, |this: &mut Self, i: usize, cx| {
            this.change(|s| s.week_start = crate::prefs::WEEK_STARTS[i.min(2)].0, cx)
        }));
        let calendar = SettingsSection::new(folio_i18n::tr_static!("shell-menu-calendar")).child(SettingsGroup::new().row(
            SettingsRow::new(folio_i18n::tr_static!("shell-settings-week-start")).description(folio_i18n::tr_static!("shell-settings-week-start-detail")).control(week),
        ));
        let alerts = Switch::new("set-task-alerts", s.task_alerts).on_change(Self::bind(cx, |this: &mut Self, v: bool, cx| this.change(|s| s.task_alerts = v, cx)));
        let tasks = SettingsSection::new(folio_i18n::tr_static!("shell-menu-tasks")).child(SettingsGroup::new().row(crate::cloud::prefs_sync::only_here(
            SettingsRow::new(folio_i18n::tr_static!("shell-settings-task-alerts")).description(folio_i18n::tr_static!("shell-settings-task-alerts-detail")).control(alerts),
            cx,
        )));
        let desktop = cfg!(not(target_arch = "wasm32"));
        let browser = crate::settings_browser_search::section(s.browser_search_server.clone(), cx);
        div().flex().flex_col().gap(t.space_6).when(desktop, |d| d.child(bg)).child(calendar).when(desktop, |d| d.child(tasks).child(browser).child(self.crash_section(t, cx))).child(welcome).into_any_element()
    }

    fn editor_pane(&self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let on = self.nb.panel_open;
        let sw = Switch::new("set-panel", on).on_change(Self::bind(cx, |this: &mut Self, v: bool, cx| {
            this.nb.panel_open = v;
            cx.emit(SettingsEvent::PanelOpen(v));
            cx.notify();
        }));
        let bar = Segmented::new(
            "set-format-bar",
            crate::prefs::FormatBar::ALL.iter().map(|f| (f.label().into(), None)).collect(),
            crate::prefs::FormatBar::ALL.iter().position(|f| *f == self.settings.format_bar).unwrap_or(1),
        )
        .on_select(Self::bind(cx, |this: &mut Self, i: usize, cx| {
            this.change(|s| s.format_bar = crate::prefs::FormatBar::ALL[i.min(2)], cx)
        }));
        let embeds = Segmented::new("set-page-embeds", vec![(folio_i18n::tr_static!("shell-settings-embed-inside").into(), None), (folio_i18n::tr_static!("shell-settings-embed-link").into(), None)], usize::from(self.settings.page_embeds_as_link))
            .on_select(Self::bind(cx, |this: &mut Self, i: usize, cx| this.change(|s| s.page_embeds_as_link = i == 1, cx)));
        let enter = Switch::new("set-enter", self.settings.enter_new_block).on_change(Self::bind(cx, |this: &mut Self, v: bool, cx| this.change(|s| s.enter_new_block = v, cx)));
        let drive = crate::drive_dialogs::delete_originals_section(self.settings.drive_delete_originals, Self::bind(cx, |this: &mut Self, v: bool, cx| this.change(|s| s.drive_delete_originals = v, cx)));
        div()
            .flex()
            .flex_col()
            .gap(t.space_6)
            .child(SettingsSection::new(folio_i18n::tr_static!("shell-settings-editor")).child(
                SettingsGroup::new()
                    .row(SettingsRow::new(folio_i18n::tr_static!("shell-settings-side-panel")).description(folio_i18n::tr_static!("shell-settings-side-panel-detail")).control(sw))
                    .row(
                        SettingsRow::new(folio_i18n::tr_static!("shell-settings-format-bar"))
                            .description(folio_i18n::tr_static!("shell-settings-format-bar-detail"))
                            .control(bar),
                    )
                    .row(
                        SettingsRow::new(folio_i18n::tr_static!("shell-settings-enter"))
                            .description(folio_i18n::tr_static!("shell-settings-enter-detail"))
                            .control(enter),
                    )
                    .row(
                        SettingsRow::new(folio_i18n::tr_static!("shell-settings-embeds"))
                            .description(folio_i18n::tr_static!("shell-settings-embeds-detail"))
                            .control(embeds),
                    ),
            ))
            .child(drive)
            .into_any_element()
    }

    /// «Desbloqueo rápido»: the switch, with what protects the key here, or why it cannot be offered.
    fn quick_row(nb: &NotebookSecurity, cx: &mut Context<Self>) -> SettingsRow {
        use crate::quick_unlock::Availability;
        let Some(q) = nb.quick.clone() else {
            return SettingsRow::new(folio_i18n::tr_static!("shell-settings-quick-unlock"))
                .description(folio_i18n::tr_static!("shell-settings-quick-checking"))
                .control(Switch::new("set-quick", false).disabled(true));
        };
        let m = q.availability.method();
        let title = folio_i18n::tr!("shell-settings-quick-title", method = crate::wording::quick_title(m));
        let (desc, usable): (String, bool) = match &q.availability {
            Availability::Ready(_) => (crate::wording::quick_detail(m).to_string(), true),
            // When it is on but the system cannot answer now, it can still be switched off.
            Availability::Unavailable(_, why) => (why.clone(), q.on),
        };
        let sw = Switch::new("set-quick", q.on).disabled(!usable).on_change(Self::bind(cx, |_: &mut Self, v: bool, cx| {
            if v {
                cx.emit(SettingsEvent::Dialog(DialogKind::QuickUnlock));
            } else {
                cx.emit(SettingsEvent::QuickOff);
            }
        }));
        SettingsRow::new(title).description(desc).control(sw)
    }

    fn security_pane(&self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let nb = self.nb.clone();
        let s = self.settings.clone();
        if !nb.has_notebook {
            return EmptyState::new(IconName::ShieldCheck, folio_i18n::tr_static!("shell-settings-no-notebook"))
                .description(folio_i18n::tr_static!("shell-settings-no-notebook-detail"))
                .into_any_element();
        }
        let quick = Self::quick_row(&nb, cx);
        let cloud = self.cloud.as_ref().and_then(|(v, _)| v.update(cx, |v, cx| v.notebook_section(cx)));
        let dialog = |kind: DialogKind| {
            Self::bind(cx, move |_: &mut Self, _: (), cx| cx.emit(SettingsEvent::Dialog(kind)))
        };
        let open = |kind: DialogKind, id: &'static str, label: &'static str, danger: bool| {
            let f = dialog(kind);
            let b = Button::new(id, label).on_click(move |_, w, cx| f((), w, cx));
            if danger { b.danger() } else { b }
        };
        let mut col = div().flex().flex_col().gap(t.space_6);

        // Status card.
        let (tone, icon, title, text) = if nb.encrypted {
            (CalloutTone::Accent, IconName::ShieldCheck, folio_i18n::tr_static!("shell-settings-encrypted"), folio_i18n::tr_static!("shell-settings-encrypted-detail"))
        } else {
            (CalloutTone::Warning, IconName::TriangleAlert, folio_i18n::tr_static!("shell-settings-unencrypted"), folio_i18n::tr_static!("shell-settings-unencrypted-detail"))
        };
        col = col.child(
            Callout::new().tone(tone).icon(icon).child(
                div()
                    .flex()
                    .flex_col()
                    .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(folio_i18n::tr!("shell-settings-notebook-status", title = title, name = nb.name.as_str())))
                    .child(div().text_color(t.text_muted).child(text)),
            ),
        );

        if !nb.encrypted {
            col = col.child(
                SettingsSection::new(folio_i18n::tr_static!("shell-settings-protection")).child(
                    SettingsGroup::new().row(
                        SettingsRow::new(folio_i18n::tr_static!("shell-settings-encrypt"))
                            .description(folio_i18n::tr_static!("shell-settings-encrypt-detail"))
                            .control(open(DialogKind::Encrypt, "set-encrypt", folio_i18n::tr_static!("shell-settings-encrypt-button"), false).primary()),
                    ),
                ),
            );
        } else {
            let minutes = s.auto_lock_minutes;
            let slider = Slider::new("set-lock-min", 1, 60, minutes.unwrap_or(DEFAULT_AUTO_LOCK_MINUTES))
                .scale([(1, folio_i18n::tr_static!("shell-settings-min-1")), (15, "15"), (30, "30"), (60, folio_i18n::tr_static!("shell-settings-min-60"))])
                .value_label(|v| folio_i18n::tr!("shell-settings-minutes", count = v).into())
                .disabled(minutes.is_none())
                .on_change(Self::bind(cx, |this: &mut Self, v: u32, cx| this.change(|s| s.auto_lock_minutes = Some(v), cx)));
            let never = Switch::new("set-lock-never", minutes.is_some()).on_change(Self::bind(cx, |this: &mut Self, v: bool, cx| {
                this.change(|s| s.auto_lock_minutes = if v { Some(DEFAULT_AUTO_LOCK_MINUTES) } else { None }, cx)
            }));
            let min_sw = Switch::new("set-lock-min-sw", s.lock_on_minimize)
                .on_change(Self::bind(cx, |this: &mut Self, v: bool, cx| this.change(|s| s.lock_on_minimize = v, cx)));
            let lock_now = {
                let f = Self::bind(cx, |_: &mut Self, _: (), cx| cx.emit(SettingsEvent::LockNow));
                Button::new("set-lock-now", folio_i18n::tr_static!("shell-tray-lock-now")).icon(IconName::Lock).on_click(move |_, w, cx| f((), w, cx))
            };
            col = col.child(
                SettingsSection::new(folio_i18n::tr_static!("shell-settings-password-lock")).child(
                    SettingsGroup::new()
                        .row(SettingsRow::new(folio_i18n::tr_static!("shell-settings-change-password")).description(folio_i18n::tr_static!("shell-settings-change-password-detail")).control(open(DialogKind::ChangePassword, "set-change", folio_i18n::tr_static!("shell-settings-change-button"), false)))
                        .row(quick)
                        .row(
                            SettingsRow::new(folio_i18n::tr_static!("shell-settings-lock-idle"))
                                .badge(crate::notebook_prefs::chip())
                                .description(match minutes {
                                    Some(m) => folio_i18n::tr!("shell-settings-lock-idle-after", count = m),
                                    None => folio_i18n::tr_static!("shell-settings-lock-idle-never").to_string(),
                                })
                                .control(never)
                                .below(div().w_full().pt(t.space_2).child(slider)),
                        )
                        .row(SettingsRow::new(folio_i18n::tr_static!("shell-settings-lock-minimize")).badge(crate::notebook_prefs::chip()).description(folio_i18n::tr_static!("shell-settings-lock-minimize-detail")).control(min_sw))
                        .row(SettingsRow::new(folio_i18n::tr_static!("shell-tray-lock-now")).description(folio_i18n::tr!("shell-settings-shortcut", shortcut = crate::keymap::text("lock"))).control(lock_now)),
                ),
            );
            let rec = match nb.recovery_ms {
                Some(ms) => SettingsRow::new(folio_i18n::tr_static!("shell-settings-recovery-key"))
                    .description(folio_i18n::tr!("shell-settings-recovery-created", date = spanish_date(ms)))
                    .control(open(DialogKind::NewRecoveryKey, "set-newkey", folio_i18n::tr_static!("shell-settings-recovery-new"), false)),
                None => SettingsRow::new(folio_i18n::tr_static!("shell-settings-recovery-key"))
                    .description(folio_i18n::tr_static!("shell-settings-recovery-none"))
                    .control(open(DialogKind::NewRecoveryKey, "set-newkey", folio_i18n::tr_static!("shell-settings-recovery-create"), false).primary()),
            };
            col = col.child(SettingsSection::new(folio_i18n::tr_static!("shell-settings-recovery")).child(SettingsGroup::new().row(rec)));
        }

        col = col.children(cloud);

        let remote = Switch::new("set-remote", s.remote_images)
            .on_change(Self::bind(cx, |this: &mut Self, v: bool, cx| this.change(|s| s.remote_images = v, cx)));
        col = col.child(
            SettingsSection::new(folio_i18n::tr_static!("shell-settings-privacy")).child({
                let g = SettingsGroup::new().row(
                    SettingsRow::new(folio_i18n::tr_static!("shell-settings-remote-images"))
                        .description(folio_i18n::tr_static!("shell-settings-remote-images-detail"))
                        .control(remote),
                );
                match self.pictures.as_ref().map(|p| p.1).filter(|n| *n > 0) {
                    Some(n) => g.row(
                        SettingsRow::new(folio_i18n::tr_static!("shell-settings-pictures"))
                            .description(folio_i18n::tr!("shell-settings-pictures-detail", size = crate::backups::size_label(n)))
                            .control(Button::new("set-pictures", folio_i18n::tr_static!("shell-settings-pictures-empty")).sm().on_click(cx.listener(|this, _, _, cx| this.empty_pictures(cx)))),
                    ),
                    None => g,
                }
            }),
        );

        if nb.encrypted {
            col = col.child(
                SettingsSection::new(folio_i18n::tr_static!("shell-settings-danger")).child(
                    SettingsGroup::new().danger(true).row(
                        SettingsRow::new(folio_i18n::tr_static!("shell-settings-remove-password"))
                            .danger(true)
                            .description(folio_i18n::tr_static!("shell-settings-remove-password-detail"))
                            .control(open(DialogKind::RemovePassword, "set-remove", folio_i18n::tr_static!("shell-settings-remove-password-button"), true)),
                    ),
                ),
            );
        }
        col.into_any_element()
    }

    fn pane(&self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        match self.cat {
            Cat::General => self.general_pane(t, cx),
            Cat::Appearance => self.appearance_pane(t, cx),
            Cat::Editor => self.editor_pane(t, cx),
            Cat::Security => self.security_pane(t, cx),
            Cat::About => self.about_pane(t, cx),
            Cat::Shortcuts => self.shortcuts_pane(t, cx),
            Cat::Backups => self.backups_pane(t, cx),
            Cat::Cloud => match &self.cloud {
                Some((v, _)) => v.clone().into_any_element(),
                None => div().into_any_element(),
            },
            Cat::Meetings => SettingsSection::new(crate::meeting_settings::settings_page(cx).label()).child(crate::meeting_settings::pane(t, &crate::meeting_settings::current_status(cx), &self.dev_menu, cx)).into_any_element(),
            // Each sub-page of «Quill e IA» on its own (the sidebar lists them under it).
            Cat::Quill => {
                let page = crate::quill::settings_page(cx);
                let body = match page {
                    crate::quill::SettingsPage::Apps => crate::quill::settings_mcp::section(cx),
                    crate::quill::SettingsPage::External => crate::quill::settings_ext_mcp::section(cx),
                    crate::quill::SettingsPage::Computer => crate::assist::settings::section(cx),
                    _ => crate::quill::settings_pane(cx),
                };
                SettingsSection::new(page.label()).child(body).into_any_element()
            }
            Cat::Integrations => match &self.integ {
                Some(i) => i.clone().into_any_element(),
                None => EmptyState::new(IconName::Link, folio_i18n::tr_static!("shell-settings-no-notebook"))
                    .description(folio_i18n::tr_static!("shell-settings-accounts-per-notebook"))
                    .into_any_element(),
            },
        }
    }
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        self.system = crate::prefs::system_appearance(window.appearance());
        if self.focus_request {
            self.focus_request = false;
            if t.phone.is_none() {
                self.query.update(cx, |f, cx| f.focus(window, cx)); // (on a phone it would bring the keyboard)
            }
        }
        let phone = t.phone.is_some();
        let one = phone || self.room < px(TWO_COLUMNS);
        let hits = filter_categories(self.query.read(cx).value());
        let mut list = div().flex().flex_col().gap(t.space_0_5);
        for &i in &hits {
            let (c, icon) = CATS[i];
            if phone && c == Cat::Shortcuts {
                continue; // (no keys to press)
            }
            let label = c.label();
            let on = c == self.cat && !one;
            list = list.child(
                div()
                    .id(SharedString::from(format!("set-cat-{i}")))
                    .flex()
                    .items_center()
                    .gap(t.space_2_5)
                    .h(t.control_lg)
                    .px(t.space_2_5)
                    .rounded(t.radius_md)
                    .cursor_pointer()
                    .text_size(t.text_md)
                    .bg(if on { t.accent_soft } else { gpui::transparent_black() })
                    .text_color(if on { t.accent_text } else { t.text })
                    .hover(|s| if on { s } else { s.bg(t.surface_hover) })
                    .child(Icon::new(icon).size(t.icon_md).color(if on { t.accent_text } else { t.text_muted }))
                    .child(label)
                    .on_click(cx.listener(move |this, _, _, cx| this.select(c, cx))),
            );
            if on {
                list = list.children(self.subnav(false, &t, cx));
            }
        }
        if hits.is_empty() {
            list = list.child(div().px(t.space_2_5).py(t.space_2).text_size(t.text_sm).text_color(t.text_faint).child(folio_i18n::tr_static!("shell-settings-no-results")));
        }
        let side = div()
            .flex()
            .flex_col()
            .flex_none()
            .map(|d| if one { d.w_full().max_w(px(680.)) } else { d.w(px(240.)).border_r_1() })
            .h_full()
            .p(t.space_4)
            .gap(t.space_3)
            .border_color(t.border_subtle)
            // (on a phone the bar over it says it)
            .when(!phone, |d| {
                d.child(div().px(t.space_1).font_family(t.title_family()).text_size(t.text_h2).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(folio_i18n::tr_static!("shell-settings-title")))
            })
            .child(self.query.clone())
            // the list scrolls when the window is short (a column, its child keeping its height)
            .child(div().id("set-side-list").flex_1().min_h_0().overflow_y_scroll().flex().flex_col().child(list.flex_none()));

        // The licences page scrolls by itself, so it gets the whole height and this view stands still.
        let own_scroll = self.cat == Cat::About && self.about.sub;
        let pane = if own_scroll { self.licenses_page(&t, cx) } else { self.pane(&t, cx) };
        let pane = fade_in(div().w_full().when(own_scroll, |d| d.h_full()).child(pane), replay_id("set-pane", self.cat_epoch), &t);
        let main = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .children((one && !phone).then(|| {
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .h(px(48.))
                    .px(t.space_4)
                    .child(IconButton::new("set-back", IconName::ArrowLeft).tooltip(folio_i18n::tr_static!("shell-phone-back")).on_click(cx.listener(|this, _, _, cx| {
                            this.in_page = false;
                            cx.notify();
                        })))
                    .child(div().flex_1().min_w_0().truncate().px(t.space_2).font_family(t.title_family()).text_size(t.text_xl).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(self.cat.label()))
            }))
            .children(one.then(|| self.subnav(true, &t, cx)).flatten())
            .child(
                div()
                    // a new id per page: each page opens at the top, not where the last one was
                    .id(("set-scroll", self.cat_epoch))
                    .flex_1()
                    .min_h_0()
                    .when(!own_scroll, |d| d.overflow_y_scroll())
                    // A column whose child keeps its own height: in a row the child is stretched to
                    // the viewport and nothing overflows, so the pane could not be scrolled.
                    .flex()
                    .flex_col()
                    .items_center()
                    .px(if phone { t.space_4 } else { t.space_6 })
                    .when(!one, |d| d.pt(t.space_6))
                    .pb(if phone { t.space_8 } else { px(88.) }) // (the last row clears Quill's button)
                    .child(div().w_full().max_w(px(680.)).map(|d| if own_scroll { d.flex_1().min_h_0() } else { d.flex_none() }).child(pane)),
            );
        let body = div()
            .size_full()
            .flex()
            .justify_center()
            .text_color(t.text)
            .text_size(t.text_md)
            .track_focus(&self.focus)
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    if !window.default_prevented() {
                        this.focus.focus(window, cx);
                    }
                }),
            );
        if !one {
            return body.child(side).child(main).into_any_element();
        }
        // One at a time: the page comes from the right, the list back from the left.
        let (shown, id, edge) = if self.in_page { (main, "set-one-page", folio_ui::motion::Edge::Right) } else { (side, "set-one-list", folio_ui::motion::Edge::Left) };
        body.child(folio_ui::motion::slide_in(shown, id, &t, edge, t.space_4, t.motion_base)).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_finds_meeting_sub_pages() {
        for q in ["voces", "Calendario y llamadas", "almacenamiento", "whisper", "ventana flotante"] {
            let hits = filter_categories(q);
            assert!(hits.iter().any(|&i| CATS[i].0 == Cat::Meetings), "{q}");
        }
        assert_eq!(crate::meeting_settings::MeetingsPage::offered().len(), 5);
    }

    #[test]
    fn search_matches_labels_and_keywords_without_accents() {
        assert_eq!(filter_categories("").len(), CATS.len());
        let hits = filter_categories("contrasena");
        assert_eq!(hits.iter().map(|&i| CATS[i].0).collect::<Vec<_>>(), [Cat::Security]);
        let hits = filter_categories("MOVIMIENTO");
        assert_eq!(CATS[hits[0]].0, Cat::Appearance);
        assert!(filter_categories("zzz").is_empty());
        let hits = filter_categories("icloud");
        assert_eq!(hits.iter().map(|&i| CATS[i].0).collect::<Vec<_>>(), [Cat::Integrations]);
        for q in ["Folio Cloud", "sincronizar", "passkey"] {
            assert_eq!(filter_categories(q).iter().map(|&i| CATS[i].0).collect::<Vec<_>>(), [Cat::Cloud], "{q}");
        }
        let hits = filter_categories("nightly");
        assert_eq!(hits.iter().map(|&i| CATS[i].0).collect::<Vec<_>>(), [Cat::About]);
    }
}
