//! Ajustes: a full-window overlay with a searchable category list on the left and the pane of the
//! chosen category on the right. General, Apariencia, Editor, Libreta y seguridad and Acerca de are real;
//! the other categories of the design exist in the list and say honestly that they are coming
//! ("Próximamente") instead of showing controls that do nothing.
//!
//! Every change is applied at once (no Save button) by emitting `SettingsEvent::Changed`; the app
//! installs the tokens and writes the preferences file.

use web_time::Duration;

use folio_ui::Appearance;
use folio_ui::forms::{Segmented, SettingsGroup, SettingsRow, SettingsSection, Slider};
use folio_ui::motion::{Presence, fade_in, replay_id};
use folio_ui::prelude::*;
use folio_ui::primitives::{Button, Switch};
use folio_ui::surfaces::{CalloutTone, EmptyState};
use folio_ui::tokens;
use gpui::prelude::*;
use gpui::{AnyElement, App, Context, Entity, EventEmitter, FontWeight, Render, SharedString, Subscription, Task, Window, div, px};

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
    /// «Cabecera de Inicio»: Home with its «Personalizar» open (Ajustes closes itself).
    CustomiseHome,
    /// «Volver a ver la bienvenida»: the three settings screens of the first use.
    ReplayWelcome,
    /// Ajustes is gone.
    Closed,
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

/// The overlay.
pub struct SettingsView {
    pub(crate) settings: Settings,
    nb: NotebookSecurity,
    /// What the registry says about «Abrir Folio al iniciar Windows».
    autostart: bool,
    system: Appearance,
    cat: Cat,
    cat_epoch: usize,
    /// On a phone, where the list and the page do not fit together: the page is shown.
    in_page: bool,
    query: Entity<TextField>,
    presence: Presence,
    focus_request: bool,
    task: Option<Task<()>>,
    _subs: Vec<Subscription>,
    /// «Copias de seguridad»: what the app says, the interval field and its unit (see `backup_ui.rs`).
    pub(crate) bk: Option<crate::backups::BackupPane>,
    pub(crate) bk_every: Entity<TextField>,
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
}

impl EventEmitter<SettingsEvent> for SettingsView {}

impl SettingsView {
    /// Ajustes with the current preferences, opened on General, the first category.
    pub fn new(settings: Settings, nb: NotebookSecurity, cx: &mut Context<Self>) -> Self {
        let query = cx.new(|cx| TextField::plain("set-search", folio_i18n::tr_static!("shell-settings-search"), cx));
        let sub = cx.subscribe(&query, |this, _, ev: &FieldEvent, cx| match ev {
            FieldEvent::Escape => this.close(cx),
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
        let mut me = Self {
            settings,
            nb,
            autostart: false,
            system: Appearance::Light,
            cat: Cat::General,
            cat_epoch: 0,
            in_page: false,
            query,
            presence: Presence::new(false),
            focus_request: true,
            task: None,
            _subs: vec![sub, sub2],
            bk: None,
            bk_every,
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
        };
        let hold = tokens(cx).motion_base;
        me.presence.set(true, hold, cx);
        me
    }

    /// Show it again (it was already open or leaving).
    pub fn reopen(&mut self, cx: &mut Context<Self>) {
        let hold = tokens(cx).motion_base;
        self.presence.set(true, hold, cx);
        self.focus_request = true;
        cx.notify();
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

    fn select(&mut self, c: Cat, cx: &mut Context<Self>) {
        self.in_page = true;
        cx.notify();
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

    /// The sub-pages of «Folio Cloud» under it in the sidebar while signed in (same look as `quill_subnav`).
    fn cloud_subnav(&self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        use gpui::AnimationExt as _;
        let current = self.cloud.as_ref()?.0.read(cx).page(cx)?;
        let mut col = div().flex().flex_col().gap(t.space_0_5).ml(t.space_5).pl(t.space_2).border_l_1().border_color(t.border_subtle);
        for (i, page) in crate::cloud::settings_ui::CloudPage::ALL.into_iter().enumerate() {
            let on = page == current;
            col = col.child(
                div()
                    .id(SharedString::from(format!("set-cloud-sub-{i}")))
                    .flex()
                    .items_center()
                    .h(t.control_md)
                    .px(t.space_2_5)
                    .rounded(t.radius_md)
                    .cursor_pointer()
                    .text_size(t.text_sm)
                    .bg(if on { t.surface_hover } else { gpui::transparent_black() })
                    .text_color(if on { t.text_strong } else { t.text_muted })
                    .when(on, |d| d.font_weight(FontWeight::MEDIUM))
                    .hover(|s| if on { s } else { s.bg(t.surface_hover).text_color(t.text) })
                    .child(page.label())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.in_page = true;
                        cx.notify();
                        let Some((v, _)) = this.cloud.as_ref().filter(|_| !on) else { return };
                        v.update(cx, |v, cx| v.set_page(page, cx));
                        this.cat_epoch += 1;
                        cx.notify();
                    })),
            );
        }
        if t.reduce_motion {
            return Some(col.into_any_element());
        }
        Some(
            // (not replayed when only the page changes)
            col.with_animation("set-cloud-sub", folio_ui::motion::anim(t, t.motion_base, t.ease_out), |d, v| d.opacity(v).mt(px(-6. * (1. - v)))).into_any_element(),
        )
    }

    /// The sub-pages of «Quill e IA» under it in the sidebar: indented, with a guide line, sliding in.
    fn quill_subnav(&self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        use gpui::AnimationExt as _;
        let current = crate::quill::settings_page(cx);
        let mut col = div().flex().flex_col().gap(t.space_0_5).ml(t.space_5).pl(t.space_2).border_l_1().border_color(t.border_subtle);
        for (i, &page) in crate::quill::SettingsPage::offered().iter().enumerate() {
            let on = page == current;
            col = col.child(
                div()
                    .id(SharedString::from(format!("set-quill-sub-{i}")))
                    .flex()
                    .items_center()
                    .h(t.control_md)
                    .px(t.space_2_5)
                    .rounded(t.radius_md)
                    .cursor_pointer()
                    .text_size(t.text_sm)
                    .bg(if on { t.surface_hover } else { gpui::transparent_black() })
                    .text_color(if on { t.text_strong } else { t.text_muted })
                    .when(on, |d| d.font_weight(FontWeight::MEDIUM))
                    .hover(|s| if on { s } else { s.bg(t.surface_hover).text_color(t.text) })
                    .child(page.label())
                    .on_click(cx.listener(move |this, _, _, cx| this.select_quill_page(page, cx))),
            );
        }
        if t.reduce_motion {
            return col.into_any_element();
        }
        col.with_animation(
            folio_ui::motion::replay_id("set-quill-sub", self.cat_epoch),
            folio_ui::motion::anim(t, t.motion_base, t.ease_out),
            |d, v| d.opacity(v).mt(px(-6. * (1. - v))),
        )
        .into_any_element()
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

    /// The sub-pages of «Reuniones» under it in the sidebar (same look as `quill_subnav`).
    fn meetings_subnav(&self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        use gpui::AnimationExt as _;
        let current = crate::meeting_settings::settings_page(cx);
        let mut col = div().flex().flex_col().gap(t.space_0_5).ml(t.space_5).pl(t.space_2).border_l_1().border_color(t.border_subtle);
        for (i, &page) in crate::meeting_settings::MeetingsPage::offered().iter().enumerate() {
            let on = page == current;
            col = col.child(
                div()
                    .id(SharedString::from(format!("set-meet-sub-{i}")))
                    .flex()
                    .items_center()
                    .h(t.control_md)
                    .px(t.space_2_5)
                    .rounded(t.radius_md)
                    .cursor_pointer()
                    .text_size(t.text_sm)
                    .bg(if on { t.surface_hover } else { gpui::transparent_black() })
                    .text_color(if on { t.text_strong } else { t.text_muted })
                    .when(on, |d| d.font_weight(FontWeight::MEDIUM))
                    .hover(|s| if on { s } else { s.bg(t.surface_hover).text_color(t.text) })
                    .child(page.label())
                    .on_click(cx.listener(move |this, _, _, cx| this.select_meetings_page(page, cx))),
            );
        }
        if t.reduce_motion {
            return col.into_any_element();
        }
        col.with_animation(
            folio_ui::motion::replay_id("set-meet-sub", self.cat_epoch),
            folio_ui::motion::anim(t, t.motion_base, t.ease_out),
            |d, v| d.opacity(v).mt(px(-6. * (1. - v))),
        )
        .into_any_element()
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

    /// On a phone, «back»: from a page to the list, and from the list out.
    pub(crate) fn step_back(&mut self, cx: &mut Context<Self>) {
        if self.in_page {
            self.in_page = false;
            cx.notify();
        } else {
            self.close(cx);
        }
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        let hold = tokens(cx).motion_base;
        self.presence.set(false, hold, cx);
        self.task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(hold + Duration::from_millis(40)).await;
            this.update(cx, |_, cx| cx.emit(SettingsEvent::Closed)).ok();
        }));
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

    fn appearance_pane(&self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let s = &self.settings;
        let mode = match s.appearance {
            AppearancePref::System => 0,
            AppearancePref::Dark => 1,
            AppearancePref::Light => 2,
        };
        let theme = Segmented::new(
            "set-theme",
            vec![(folio_i18n::tr_static!("shell-settings-theme-system").into(), Some(IconName::Monitor)), (folio_i18n::tr_static!("shell-settings-theme-dark").into(), Some(IconName::Moon)), (folio_i18n::tr_static!("shell-settings-theme-light").into(), Some(IconName::Sun))],
            mode,
        )
        .on_select(Self::bind(cx, |this: &mut Self, i: usize, cx| {
            this.change(|s| s.appearance = [AppearancePref::System, AppearancePref::Dark, AppearancePref::Light][i], cx)
        }));
        let mut swatches = div().flex().items_center().gap(t.space_2);
        for a in Accent::ALL {
            let on = s.accent == a;
            let color = a.color(t);
            swatches = swatches.child(
                div()
                    .id(SharedString::from(format!("set-accent-{}", a.label())))
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(28.))
                    .rounded(t.radius_full)
                    .border_2()
                    .border_color(if on { t.text_strong } else { gpui::transparent_black() })
                    .cursor_pointer()
                    .child(div().size(px(18.)).rounded(t.radius_full).bg(color))
                    .on_click(cx.listener(move |this, _, _, cx| this.change(|s| s.accent = a, cx))),
            );
        }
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
        let mut langs: Vec<(SharedString, Option<IconName>)> =
            vec![(folio_i18n::tr!("language-system", name = folio_i18n::system_lang().native_name()).into(), Some(IconName::Monitor))];
        langs.extend(folio_i18n::Lang::ALL.iter().map(|l| (SharedString::from(l.native_name()), None)));
        let lang_now = s.language.as_deref().and_then(folio_i18n::Lang::from_code);
        let lang_sel = lang_now.and_then(|l| folio_i18n::Lang::ALL.iter().position(|x| *x == l)).map_or(0, |i| i + 1);
        let language = Segmented::new("set-language", langs, lang_sel).on_select(Self::bind(cx, |this: &mut Self, i: usize, cx| {
            this.change(|s| s.language = i.checked_sub(1).and_then(|i| folio_i18n::Lang::ALL.get(i)).map(|l| l.code().to_string()), cx)
        }));
        let motion = Switch::new("set-motion", s.reduce_motion)
            .on_change(Self::bind(cx, |this: &mut Self, v: bool, cx| this.change(|s| s.reduce_motion = v, cx)));
        let home = Button::new("set-home-header", folio_i18n::tr_static!("shell-settings-customise")).outline().sm().disabled(!self.nb.has_notebook).on_click(cx.listener(|this, _, _, cx| {
            cx.emit(SettingsEvent::CustomiseHome);
            this.close(cx);
        }));
        // (a phone has its own frame: where the sidebar's sections go is not its business)
        let nav = tokens(cx).phone.is_none().then(|| SettingsRow::new(folio_i18n::tr_static!("shell-settings-nav")).description(folio_i18n::tr_static!("shell-settings-nav-detail")).control(nav));
        let names = tokens(cx).phone.is_none().then(|| SettingsRow::new(folio_i18n::tr_static!("shell-settings-rail-names")).description(folio_i18n::tr_static!("shell-settings-rail-names-detail")).control(names));
        let look = SettingsSection::new(folio_i18n::tr_static!("shell-settings-appearance"))
            .child(
                SettingsGroup::new()
                    .row(SettingsRow::new(folio_i18n::tr!("language-title")).description(folio_i18n::tr!("language-detail")).control(language))
                    .row(SettingsRow::new(folio_i18n::tr_static!("shell-settings-theme")).description(crate::wording::theme_setting_note()).control(theme))
                    .row(SettingsRow::new(folio_i18n::tr_static!("shell-settings-density")).description(folio_i18n::tr_static!("shell-settings-density-detail")).control(density))
                    .row(SettingsRow::new(folio_i18n::tr_static!("shell-settings-accent")).description(folio_i18n::tr_static!("shell-settings-accent-detail")).control(swatches))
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
                    .row(
                        SettingsRow::new(crate::wording::tray_close_title())
                            .description(crate::wording::tray_close_detail())
                            .control(close),
                    )
                    .row(SettingsRow::new(crate::wording::minimize_title()).description(crate::wording::minimize_detail()).control(min))
                    .row(SettingsRow::new(crate::wording::autostart_title()).description(crate::wording::autostart_detail()).control(auto)),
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
        let desktop = cfg!(not(target_arch = "wasm32"));
        let browser = crate::settings_browser_search::section(s.browser_search_server.clone(), cx);
        div().flex().flex_col().gap(t.space_6).when(desktop, |d| d.child(bg)).child(calendar).when(desktop, |d| d.child(browser).child(self.crash_section(t, cx))).child(welcome).into_any_element()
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
                        .row(SettingsRow::new(folio_i18n::tr_static!("shell-tray-lock-now")).description(folio_i18n::tr!("shell-settings-shortcut", shortcut = crate::wording::shortcut("Mod+L"))).control(lock_now)),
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
            SettingsSection::new(folio_i18n::tr_static!("shell-settings-privacy")).child(SettingsGroup::new().row(
                SettingsRow::new(folio_i18n::tr_static!("shell-settings-remote-images"))
                    .description(folio_i18n::tr_static!("shell-settings-remote-images-detail"))
                    .control(remote),
            )),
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
            other => {
                let (_, icon) = CATS.iter().find(|c| c.0 == other).copied().unwrap();
                EmptyState::new(icon, other.label()).description(folio_i18n::tr!("shell-settings-coming-soon")).into_any_element()
            }
        }
    }
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        if !self.presence.mounted() {
            return div().into_any_element();
        }
        // a modal backdrop: no tooltip from underneath draws over it
        folio_ui::overlays::mark_modal(window, cx);
        self.system = crate::prefs::system_appearance(window.appearance());
        if self.focus_request {
            self.focus_request = false;
            if t.phone.is_none() {
                self.query.update(cx, |f, cx| f.focus(window, cx)); // (on a phone it would bring the keyboard)
            }
        }
        let phone = t.phone.is_some();
        let hits = filter_categories(self.query.read(cx).value());
        let mut list = div().flex().flex_col().gap(t.space_0_5);
        for &i in &hits {
            let (c, icon) = CATS[i];
            if phone && c == Cat::Shortcuts {
                continue; // (no keys to press)
            }
            let label = c.label();
            let on = c == self.cat;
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
            // «Quill e IA» opens its sub-pages under it, indented, only while it is selected.
            if c == Cat::Quill && on {
                list = list.child(self.quill_subnav(&t, cx));
            }
            if c == Cat::Cloud && on {
                list = list.children(self.cloud_subnav(&t, cx));
            }
            if c == Cat::Meetings && on {
                list = list.child(self.meetings_subnav(&t, cx));
            }
        }
        if hits.is_empty() {
            list = list.child(div().px(t.space_2_5).py(t.space_2).text_size(t.text_sm).text_color(t.text_faint).child(folio_i18n::tr_static!("shell-settings-no-results")));
        }
        let side = div()
            .flex()
            .flex_col()
            .flex_none()
            .map(|d| if phone { d.w_full() } else { d.w(px(240.)) })
            .h_full()
            .p(t.space_4)
            .gap(t.space_3)
            .when(!phone, |d| d.rounded_l(t.radius_lg).border_r_1())
            .bg(t.bg_chrome)
            .border_color(t.border_subtle)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().font_family(t.title_family()).text_size(t.text_xl).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(folio_i18n::tr_static!("shell-settings-title")))
                    .children(phone.then(|| IconButton::new("set-close-list", IconName::X).tooltip(folio_i18n::tr_static!("shell-settings-close")).on_click(cx.listener(|this, _, _, cx| this.close(cx))))),
            )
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
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .h(px(48.))
                    .px(t.space_4)
                    .when(phone, |d| {
                        d.child(IconButton::new("set-back", IconName::ArrowLeft).tooltip(folio_i18n::tr_static!("shell-phone-back")).on_click(cx.listener(|this, _, _, cx| {
                            this.in_page = false;
                            cx.notify();
                        })))
                        .child(div().flex_1().min_w_0().truncate().px(t.space_2).font_family(t.title_family()).text_size(t.text_xl).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(self.cat.label()))
                    })
                    .child(
                    IconButton::new("set-close", IconName::X).tooltip(folio_i18n::tr_static!("shell-settings-close")).on_click(cx.listener(|this, _, _, cx| this.close(cx))),
                ),
            )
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
                    .pb(t.space_8)
                    .child(div().w_full().max_w(px(680.)).map(|d| if own_scroll { d.flex_1().min_h_0() } else { d.flex_none() }).child(pane)),
            );
        // A dialog over the app, as Notion or Claude do it: a dimmed backdrop and a centred
        // card. Clicking outside the card, or Esc, closes it.
        let card = div()
            .flex()
            .flex_row()
            .overflow_hidden()
            .map(|d| {
                if phone {
                    // The whole screen, without what the system covers.
                    let covered = folio_ui::touch::covered(window);
                    return d.size_full().pt(covered.top).pb(covered.bottom);
                }
                d.w(px(980.)).max_w(gpui::relative(0.94)).h(px(700.)).max_h(gpui::relative(0.9)).rounded(t.radius_lg).border_1().border_color(t.border)
            })
            .bg(t.bg_content)
            .shadow(t.shadow_raised())
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .children((!phone || !self.in_page).then_some(side))
            .children((!phone || self.in_page).then_some(main));
        let card = if self.presence.is_open() {
            folio_ui::motion::pop_in(card, replay_id("set-card-in", self.presence.epoch()), &t).into_any_element()
        } else {
            card.into_any_element()
        };
        let root = div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(t.backdrop)
            .font_family(t.sans.clone())
            .text_size(t.text_md)
            .text_color(t.text)
            .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| this.close(cx)))
            .on_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, _, cx| {
                if ev.keystroke.key == "escape" {
                    this.close(cx);
                }
            }))
            .child(card);
        // The dialogs of «Integraciones» cover the whole window, over Ajustes.
        let root = match self.integ.as_ref().filter(|_| self.presence.is_open()) {
            Some(i) => root.children(i.update(cx, |i, cx| i.overlays(cx))),
            None => root,
        };
        if self.presence.is_open() {
            fade_in(root, replay_id("set-root-in", self.presence.epoch()), &t).into_any_element()
        } else {
            root.opacity(0.).into_any_element()
        }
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
