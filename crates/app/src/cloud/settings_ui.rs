//! Ajustes › Folio Cloud: the account, its devices and passkeys, its keys and the server; and
//! «Sincronizar esta libreta», which Ajustes › Libreta y seguridad shows too.

use web_time::Duration;

use folio_cloud_proto::api::PasskeyInfo;
use folio_i18n::tr;
use folio_sync::DeviceInfo;
use folio_sync::find::{self, FindError, Found};
use folio_ui::forms::{Segmented, SettingsGroup, SettingsRow, SettingsSection};
use folio_ui::motion::{fade_in, replay_id};
use folio_ui::prelude::*;
use folio_ui::primitives::{Avatar, Button, Chip, ProgressBar, Switch, Tone};
use folio_ui::surfaces::CalloutTone;
use folio_ui::{Tokens, tokens};
use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, FontWeight, Render, SharedString, Subscription, Task, WeakEntity, Window, div};

use super::notebooks_dialog::{Load, fold_away, tile};
use super::account_dialog::Yours;
use super::status_ui::{OpenState, open_state};
use super::sync_dialog::{Ask, error_text, is_offline};
use super::ui::AccountFlow;
use super::{Cloud, CloudEvent, Server, Session, folio_server, other_builds};
use crate::app::FolioApp;
use crate::field::{FieldEvent, TextField};
use crate::recovery_pdf::spanish_date;

/// From here the space is said in another colour.
/// The plan, and the way to the website, which is where it is bought and changed. Nothing where there is nothing to say: a
/// server that sells nothing.
fn plan_row(i: &folio_sync::AccountInfo) -> Option<SettingsRow> {
    let plan = i.plan.as_ref()?;
    let free = plan.id == "free";
    if free && i.plans_at.is_none() {
        return None;
    }
    let day = |ms: i64| super::account_dialog::day(ms);
    let line = i.paid.map(|p| match p.ends_ms {
        Some(at) => tr!("cloud-plan-ends", date = day(at).as_str()),
        None if p.late => tr!("cloud-plan-late"),
        None => tr!("cloud-plan-renews", date = day(p.renews_ms).as_str()),
    });
    let mut row = SettingsRow::new(tr!("cloud-plan-title", name = super::copies::plan_name(plan).as_str()));
    if let Some(l) = line {
        row = row.description(l);
    }
    if let Some(at) = i.plans_at.clone() {
        let text = if free { tr!("cloud-plan-more") } else { tr!("cloud-plan-manage") };
        let b = Button::new("cset-plan", text).icon(IconName::ExternalLink);
        row = row.control(if free { b.primary() } else { b.outline() }.on_click(move |_, _, cx| cx.open_url(&at)));
    }
    Some(row)
}

const NEARLY_FULL: f32 = 0.8;

/// The sub-pages, under the category in the sidebar while signed in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloudPage {
    Account,
    Prefs,
    Team,
    Published,
    Devices,
    Security,
    Server,
}

impl CloudPage {
    pub const ALL: [CloudPage; 7] = [CloudPage::Account, CloudPage::Prefs, CloudPage::Team, CloudPage::Published, CloudPage::Devices, CloudPage::Security, CloudPage::Server];

    pub fn label(self) -> &'static str {
        match self {
            CloudPage::Account => folio_i18n::tr_static!("cloud-set-page-account"),
            CloudPage::Prefs => folio_i18n::tr_static!("cloud-prefs-page"),
            CloudPage::Team => folio_i18n::tr_static!("cloud-team-page"),
            CloudPage::Published => folio_i18n::tr_static!("cloud-pub-page"),
            CloudPage::Devices => folio_i18n::tr_static!("cloud-set-page-devices"),
            CloudPage::Security => folio_i18n::tr_static!("cloud-set-page-security"),
            CloudPage::Server => folio_i18n::tr_static!("cloud-set-page-server"),
        }
    }
}

/// «Propio», step by step.
enum Own {
    /// Looking in the network of the house.
    Searching,
    Found(Vec<Found>),
    /// Asking the typed address who it is.
    Asking,
    /// Is it theirs? `changed`: at that address there was another server before.
    Confirm { it: Found, changed: bool },
    Failed(String, Option<String>),
    /// The saved one; with what it said, if it has been asked now.
    Chosen(Option<Found>),
}

/// A row that folds away after what it shows was removed.
#[derive(Clone, PartialEq, Eq)]
enum Gone {
    Passkey(String),
    Device(folio_cloud_proto::Uuid),
}

pub struct CloudSettings {
    app: WeakEntity<FolioApp>,
    cloud: Entity<Cloud>,
    page: CloudPage,
    /// «Propio» is chosen (its address may not be saved yet).
    own: bool,
    f_server: Entity<TextField>,
    f_name: Entity<TextField>,
    /// What the server last said of the name: what is written goes over it only if it changed there.
    said_name: Option<String>,
    at: Own,
    /// Changes with `at`, for the animations.
    at_epoch: usize,
    find_task: Option<Task<()>>,
    passkeys: Load<Vec<PasskeyInfo>>,
    devices: Load<Vec<DeviceInfo>>,
    notebooks: Load<usize>,
    gone: Option<Gone>,
    /// «¿Qué ajustes usamos aquí?»: those of this computer.
    use_mine: bool,
    /// Of each setting changed in two places, whether the other is marked.
    picked: std::collections::HashMap<String, bool>,
    /// «Equipo», from the first time it is seen.
    team: Option<Entity<super::team_ui::TeamPage>>,
    published: Option<Entity<super::publish_ui::PublishedPage>>,
    /// «Folio en el navegador»: what was found, or why it could not be looked at. `None`: not asked.
    #[cfg(not(target_arch = "wasm32"))]
    web: Option<Result<super::web_page::Verdict, String>>,
    web_task: Option<Task<()>>,
    load_task: Option<Task<()>>,
    gone_task: Option<Task<()>>,
    _subs: Vec<Subscription>,
}

/// One of two to choose from, with where it comes from.
fn side_card(id: String, what: String, from: String, on: bool, t: &Tokens, click: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static) -> impl IntoElement {
    folio_ui::tap(SharedString::from(id))
        .flex_1()
        .min_w(gpui::px(180.))
        .px(t.space_3)
        .py(t.space_2_5)
        .rounded(t.radius_md)
        .border_1()
        .border_color(if on { t.accent } else { t.border })
        .when(on, |d| d.bg(t.accent_soft))
        .cursor_pointer()
        .child(div().truncate().text_size(t.text_md).text_color(t.text_strong).child(what))
        .child(div().text_size(t.text_sm).text_color(t.text_muted).child(from))
        .on_click(click)
}

/// Why there is no server there, and what to do about it.
fn why_not(e: &anyhow::Error, host: &str) -> (String, Option<String>) {
    match e.downcast_ref::<FindError>() {
        Some(FindError::Address) => (tr!("cloud-set-server-bad"), None),
        Some(FindError::Bare) => (tr!("cloud-set-server-bare"), Some(tr!("cloud-set-server-bare-sub"))),
        Some(FindError::Other) => (tr!("cloud-set-server-other"), Some(tr!("cloud-set-server-silent-sub"))),
        Some(FindError::Nobody) => (tr!("cloud-set-server-silent", host = host), Some(tr!("cloud-set-server-silent-sub"))),
        None if is_offline(e) => (tr!("cloud-set-server-silent", host = host), Some(tr!("cloud-set-server-silent-sub"))),
        None => (error_text(e), None),
    }
}

impl CloudSettings {
    pub fn new(app: WeakEntity<FolioApp>, cloud: Entity<Cloud>, cx: &mut Context<Self>) -> Self {
        let f_server = cx.new(|cx| TextField::plain("cset-server", "192.168.1.2", cx).icon(IconName::Server).max_chars(300));
        let server = cloud.read(cx).server().clone();
        if let Server::Own(b) = &server {
            f_server.update(cx, |f, cx| f.set_value(find::shown(b), cx));
        }
        let said_name = cloud.read(cx).info.as_ref().and_then(|i| i.name.clone());
        let f_name = cx.new(|cx| TextField::plain("cset-name", &tr!("cloud-set-name-hint"), cx).max_chars(60));
        if let Some(n) = &said_name {
            f_name.update(cx, |f, cx| f.set_value(n, cx));
        }
        let subs = vec![
            cx.subscribe(&f_name, |this, _, ev: &FieldEvent, cx| match ev {
                FieldEvent::Submit => this.save_name(cx),
                FieldEvent::Changed => cx.notify(),
                FieldEvent::Escape => {
                    let n = this.said_name.clone().unwrap_or_default();
                    this.f_name.update(cx, |f, cx| f.set_value(&n, cx));
                    cx.notify();
                }
            }),
            cx.subscribe(&f_server, |this, _, ev: &FieldEvent, cx| match ev {
                FieldEvent::Submit => this.try_server(cx),
                FieldEvent::Changed => {
                    // What it said was of another address; a search goes on.
                    if matches!(this.at, Own::Failed(..) | Own::Asking) {
                        this.go(Own::Found(Vec::new()), cx);
                    }
                    cx.notify();
                }
                FieldEvent::Escape => {}
            }),
            cx.subscribe(&cloud, |this, cloud, ev: &CloudEvent, cx| {
                this.name_came(cx);
                match ev {
                    CloudEvent::Account if cloud.read(cx).account().is_none() => {
                        this.page = CloudPage::Account;
                        this.passkeys = Load::Waiting;
                        this.devices = Load::Waiting;
                        this.notebooks = Load::Waiting;
                        this.team = None;
                    }
                    CloudEvent::Invites => {
                        if let Some(t) = &this.team {
                            t.update(cx, |t, cx| t.load(cx));
                        }
                    }
                    // Signing in, and publishing or deleting a notebook, end here: the counts change with them.
                    CloudEvent::Account | CloudEvent::PasskeysChanged => this.load(cx),
                    _ => {}
                }
                cx.notify();
            }),
        ];
        let mut me = Self {
            app,
            own: server != Server::Folio,
            cloud,
            page: CloudPage::Account,
            f_server,
            f_name,
            said_name,
            at: Own::Chosen(None),
            at_epoch: 0,
            find_task: None,
            passkeys: Load::Waiting,
            devices: Load::Waiting,
            notebooks: Load::Waiting,
            gone: None,
            use_mine: false,
            picked: Default::default(),
            team: None,
            published: None,
            #[cfg(not(target_arch = "wasm32"))]
            web: None,
            web_task: None,
            load_task: None,
            gone_task: None,
            _subs: subs,
        };
        me.load(cx);
        me
    }

    /// The sub-page on screen; `None` while signed out (there is one page).
    pub fn page(&self, cx: &gpui::App) -> Option<CloudPage> {
        self.cloud.read(cx).account().map(|_| self.page)
    }

    pub fn set_page(&mut self, p: CloudPage, cx: &mut Context<Self>) {
        self.page = p;
        self.refresh(cx);
        cx.notify();
    }

    /// Ask the server again for what the page shows (it is on screen again).
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.cloud.update(cx, |c, cx| c.refresh_info(cx));
        if let Some(t) = self.team.as_ref().filter(|_| self.page == CloudPage::Team) {
            t.update(cx, |t, cx| t.load(cx));
        }
        if self.page == CloudPage::Published {
            self.app(cx, |a, cx| a.cloud_pages_load(cx));
        }
        self.load(cx);
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        if self.cloud.read(cx).account().is_none() {
            return;
        }
        fn shown<T>(r: anyhow::Result<T>, old: &mut Load<T>) {
            match r {
                Ok(v) => *old = Load::Ready(v),
                Err(e) => {
                    crate::diag::info("cloud: could not read a part of the account", &[("error", crate::diag::err(&e))]);
                    *old = Load::Failed(error_text(&e));
                }
            }
        }
        let (keys, devices, nbs) = self.cloud.update(cx, |c, cx| {
            (
                c.with_account(|a| async move { a.passkeys().await }, cx),
                c.with_account(|a| async move { a.devices().await }, cx),
                c.with_account(|a| async move { Ok(a.notebooks().await?.len()) }, cx),
            )
        });
        self.load_task = Some(cx.spawn(async move |this, cx| {
            let (keys, devices, nbs) = (keys.await, devices.await, nbs.await);
            this.update(cx, |this, cx| {
                shown(keys, &mut this.passkeys);
                shown(devices, &mut this.devices);
                shown(nbs, &mut this.notebooks);
                cx.notify();
            })
            .ok();
        }));
    }

    /// Ask something of the app, which may be on its way here: never while it is updating this view.
    fn app(&self, cx: &mut Context<Self>, f: impl FnOnce(&mut FolioApp, &mut Context<FolioApp>) + 'static) {
        let app = self.app.clone();
        cx.defer(move |cx| {
            app.update(cx, f).ok();
        });
    }

    // ---------------------------------------------------------------- the server

    fn choose_server(&mut self, own: bool, cx: &mut Context<Self>) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.web = None;
        }
        self.web_task = None;
        if own == self.own {
            return;
        }
        self.own = own;
        self.find_task = None;
        if own {
            self.search(cx);
        } else {
            self.save_server(Server::Folio, cx);
        }
        cx.notify();
    }

    fn save_server(&mut self, s: Server, cx: &mut Context<Self>) -> bool {
        let r = self.cloud.update(cx, |c, cx| c.set_server(s, cx));
        if let Err(e) = &r {
            crate::diag::error("cloud: could not save the server", &[("error", crate::diag::err(e))]);
            self.go(Own::Failed(tr!("cloud-set-server-not-saved"), None), cx);
        }
        r.is_ok()
    }

    fn go(&mut self, to: Own, cx: &mut Context<Self>) {
        self.at = to;
        self.at_epoch += 1;
        self.find_task = None;
        cx.notify();
    }

    /// «Propio» with no server chosen: signing in now would go to another one.
    fn server_pending(&self) -> bool {
        self.own && !matches!(self.at, Own::Chosen(_))
    }

    /// Look for the servers of the house.
    fn search(&mut self, cx: &mut Context<Self>) {
        self.go(Own::Searching, cx);
        let t = self.cloud.update(cx, |c, cx| c.run(async move { Ok(find::search().await) }, cx));
        self.find_task = Some(cx.spawn(async move |this, cx| {
            let found = t.await.unwrap_or_default();
            this.update(cx, |this, cx| {
                crate::diag::info("cloud: looked for servers in the network", &[("found", found.len().into())]);
                this.go(Own::Found(found), cx);
            })
            .ok();
        }));
    }

    /// «Conectar»: ask the typed address who it is.
    fn try_server(&mut self, cx: &mut Context<Self>) {
        let text = self.f_server.read(cx).value().trim().to_string();
        let Some(host) = find::base_of(&text) else {
            self.f_server.update(cx, |f, cx| f.fail(cx));
            self.go(Own::Failed(tr!("cloud-set-server-bad"), None), cx);
            return;
        };
        if other_builds(&host, folio_server()) {
            self.go(Own::Failed(tr!("cloud-set-server-edition"), None), cx);
            return;
        }
        self.go(Own::Asking, cx);
        let asked = text.clone();
        let t = self.cloud.update(cx, |c, cx| c.run(async move { find::look(&asked).await }, cx));
        self.find_task = Some(cx.spawn(async move |this, cx| {
            let r = t.await;
            this.update(cx, |this, cx| match r {
                Ok(f) => this.meet(f, cx),
                Err(e) => {
                    crate::diag::info("cloud: no server at that address", &[("error", crate::diag::err(&e))]);
                    let (what, more) = why_not(&e, host.trim_start_matches("https://"));
                    this.go(Own::Failed(what, more), cx);
                }
            })
            .ok();
        }));
    }

    /// One was found: confirm it, unless something else vouches for it.
    fn meet(&mut self, f: Found, cx: &mut Context<Self>) {
        if f.confirm.is_none() {
            return self.choose(f, cx);
        }
        let changed = match self.cloud.read(cx).server() {
            Server::Own(b) if *b == f.base => return self.choose(f, cx),
            Server::Own(b) => find::shown(b) == f.address,
            Server::Folio => false,
        };
        self.go(Own::Confirm { it: f, changed }, cx);
    }

    fn choose(&mut self, f: Found, cx: &mut Context<Self>) {
        if self.save_server(Server::Own(f.base.clone()), cx) {
            self.f_server.update(cx, |t, cx| t.set_value(&f.address, cx));
            self.go(Own::Chosen(Some(f)), cx);
        }
    }

    fn server_section(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let me = cx.entity();
        let seg = Segmented::new("cset-which", vec![("Folio".into(), None), (tr!("cloud-set-server-own").into(), None)], usize::from(self.own))
            .on_select(move |i, _, cx| me.update(cx, |this, cx| this.choose_server(i == 1, cx)));
        let mut g = SettingsGroup::new().row(SettingsRow::new(tr!("cloud-set-page-server")).description(tr!("cloud-set-server-sub")).control(seg));
        if self.own {
            for (i, row) in self.own_rows(t, cx).into_iter().enumerate() {
                g = g.row(fade_in(div().child(row), replay_id(SharedString::from(format!("cset-own-{i}")), self.at_epoch), t));
            }
            if !matches!(self.at, Own::Chosen(_) | Own::Confirm { .. }) {
                let asking = matches!(self.at, Own::Asking);
                let label = if matches!(self.at, Own::Failed(..)) { tr!("cloud-set-server-try") } else { tr!("cloud-set-server-connect") };
                let button = Button::new("cset-probe", label).outline().busy(asking).disabled(asking || self.f_server.read(cx).is_empty()).on_click(cx.listener(|this, _, _, cx| this.try_server(cx)));
                g = g.row(div().flex().items_center().gap(t.space_2).px(t.space_4).py(t.space_3).child(div().flex_1().min_w_0().child(self.f_server.clone())).child(button));
            }
        }
        if !self.server_pending() {
            g = g.rows(self.web_row(cx));
        }
        SettingsSection::new(tr!("cloud-set-page-server")).child(g).into_any_element()
    }

    /// Whether the web page of the server is Folio's (`web_page.rs`). A page has nothing to say of itself.
    #[cfg(target_arch = "wasm32")]
    fn web_row(&self, _: &mut Context<Self>) -> Option<SettingsRow> {
        None
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn web_row(&self, cx: &mut Context<Self>) -> Option<SettingsRow> {
        use super::web_page::Verdict;
        let at = find::shown(super::web_page::address(self.cloud.read(cx).server())).to_string();
        let said = match &self.web {
            None => at,
            Some(Ok(Verdict::Good { version })) => tr!("cloud-set-web-good", version = version.as_str()),
            Some(Ok(Verdict::Unsigned)) => tr!("cloud-set-web-unsigned"),
            Some(Ok(Verdict::Altered)) => tr!("cloud-set-web-altered"),
            Some(Ok(Verdict::NoPage)) => tr!("cloud-set-web-none"),
            Some(Err(e)) => e.clone(),
        };
        let mut row = SettingsRow::new(tr!("cloud-set-web")).description(said).control(
            Button::new("cset-web", tr!("cloud-set-web-check")).outline().busy(self.web_task.is_some()).disabled(self.web_task.is_some()).on_click(cx.listener(|this, _, _, cx| this.check_web(cx))),
        );
        match &self.web {
            Some(Ok(Verdict::Good { .. })) => row = row.badge(Chip::new(tr!("cloud-set-web-original")).selected(true)),
            Some(Ok(Verdict::Altered)) => row = row.danger(true),
            _ => {}
        }
        Some(row)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn check_web(&mut self, cx: &mut Context<Self>) {
        let base = super::web_page::address(self.cloud.read(cx).server()).to_string();
        let t = self.cloud.update(cx, |c, cx| c.run(async move { super::web_page::check(&base, &folio_update::TrustedKeys::release()?).await }, cx));
        self.web = None;
        self.web_task = Some(cx.spawn(async move |this, cx| {
            let r = t.await;
            this.update(cx, |this, cx| {
                if let Err(e) = &r {
                    crate::diag::info("cloud: the web page could not be looked at", &[("error", crate::diag::err(e))]);
                }
                this.web = Some(r.map_err(|e| error_text(&e)));
                this.web_task = None;
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    /// Where it is, under «Propio».
    fn own_rows(&self, t: &Tokens, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let again = |label: String, cx: &mut Context<Self>| Button::new("cset-search", label).ghost().on_click(cx.listener(|this, _, _, cx| this.search(cx)));
        let named = |f: &Found| SettingsRow::new(f.name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| "Folio Cloud".into())).description(format!("{} · Folio Cloud {}", f.address, f.info.version));
        match &self.at {
            Own::Searching => vec![
                SettingsRow::new(tr!("cloud-set-server-searching"))
                    .control(Icon::new(IconName::LoaderCircle).size(t.icon_sm).color(t.text_muted).spin(true))
                    .into_any_element(),
            ],
            Own::Asking => Vec::new(),
            Own::Found(v) if v.is_empty() => {
                vec![SettingsRow::new(tr!("cloud-set-server-none")).description(tr!("cloud-set-server-type")).control(again(tr!("cloud-set-server-again"), cx)).into_any_element()]
            }
            Own::Found(v) => v
                .iter()
                .enumerate()
                .map(|(i, f)| {
                    let it = f.clone();
                    let go = Button::new(SharedString::from(format!("cset-found-{i}")), tr!("cloud-set-server-connect")).primary().on_click(cx.listener(move |this, _, _, cx| this.meet(it.clone(), cx)));
                    named(f).control(go).into_any_element()
                })
                .collect(),
            Own::Confirm { it, changed } => {
                let f = it.clone();
                let code = div()
                    .py(t.space_4)
                    .rounded(t.radius_md)
                    .bg(t.surface_sunken)
                    .text_center()
                    .font_family(t.mono.clone())
                    .text_size(t.text_xl)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.text_strong)
                    .child(it.confirm.clone().unwrap_or_default());
                let buttons = div()
                    .flex()
                    .justify_end()
                    .gap(t.space_2)
                    .child(Button::new("cset-not", tr!("cloud-set-server-not-mine")).on_click(cx.listener(|this, _, _, cx| this.search(cx))))
                    .child(Button::new("cset-yes", tr!("cloud-set-server-mine")).primary().on_click(cx.listener(move |this, _, _, cx| this.choose(f.clone(), cx))));
                let (title, sub) = if *changed { (tr!("cloud-set-server-changed"), tr!("cloud-set-server-changed-sub")) } else { (tr!("cloud-set-server-confirm"), tr!("cloud-set-server-confirm-sub")) };
                vec![SettingsRow::new(title).description(sub).below(div().flex().flex_col().gap(t.space_3).child(code).child(buttons)).into_any_element()]
            }
            Own::Failed(what, more) => {
                let mut row = SettingsRow::new(what.clone()).control(again(tr!("cloud-set-server-search"), cx));
                if let Some(m) = more {
                    row = row.description(m.clone());
                }
                vec![row.into_any_element()]
            }
            Own::Chosen(f) => {
                let row = match (f, self.cloud.read(cx).server()) {
                    (Some(f), _) => named(f).badge(Chip::new(tr!("cloud-set-server-connected")).selected(true)),
                    (None, s) => SettingsRow::new(find::shown(s.base()).to_string()),
                };
                vec![row.control(again(tr!("cloud-set-change"), cx)).into_any_element()]
            }
        }
    }

    // ---------------------------------------------------------------- pages

    fn signed_out(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        if let Some(g) = self.cloud.read(cx).going().cloned() {
            return self.going(g, t, cx);
        }
        let wait = self.server_pending();
        let buttons = div()
            .flex()
            .gap(t.space_2)
            .child(Button::new("cset-in", tr!("cloud-set-sign-in")).outline().disabled(wait).on_click(cx.listener(|this, _, _, cx| this.app(cx, |a, cx| a.open_cloud_account(AccountFlow::SignIn, cx)))))
            .child(Button::new("cset-new", tr!("cloud-set-create")).primary().disabled(wait).on_click(cx.listener(|this, _, _, cx| this.app(cx, |a, cx| a.open_cloud_account(AccountFlow::Create, cx)))));
        div()
            .flex()
            .flex_col()
            .gap(t.space_6)
            .child(
                SettingsSection::new(tr!("shell-settings-cat-cloud"))
                    .child(div().px(t.space_1).text_color(t.text_muted).child(tr!("cloud-set-intro")))
                    .child(SettingsGroup::new().row(SettingsRow::new(tr!("cloud-set-page-account")).description(tr!("cloud-set-no-session")).control(buttons))),
            )
            .child(self.server_section(t, cx))
            .into_any_element()
    }

    /// The person deleted the account, and there is still time.
    fn going(&self, g: super::Going, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let day = super::account_dialog::day(g.at_ms);
        let buttons = Button::new("cset-keep", tr!("cloud-set-sign-in")).primary().on_click(cx.listener(|this, _, _, cx| this.app(cx, |a, cx| a.open_cloud_account(AccountFlow::SignIn, cx))));
        let new = Button::new("cset-new", tr!("cloud-set-create")).outline().on_click(cx.listener(|this, _, _, cx| this.app(cx, |a, cx| a.open_cloud_account(AccountFlow::Create, cx))));
        div()
            .flex()
            .flex_col()
            .gap(t.space_6)
            .child(Callout::new().tone(CalloutTone::Warning).icon(IconName::TriangleAlert).text(tr!("cloud-yours-going", email = g.email.as_str(), date = day.as_str())))
            .child(
                SettingsSection::new(tr!("cloud-set-page-account"))
                    .child(SettingsGroup::new().row(SettingsRow::new(g.email).description(tr!("cloud-yours-going-sub")).control(buttons)).row(SettingsRow::new(tr!("cloud-yours-going-other")).control(new))),
            )
            .child(self.server_section(t, cx))
            .into_any_element()
    }

    /// The server ended the session: the account is still this one, its notebooks stopped syncing.
    fn ended(&self, email: String, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let buttons = div()
            .flex()
            .gap(t.space_2)
            .child(Button::new("cset-forget", tr!("cloud-set-sign-out")).ghost().on_click(cx.listener(|this, _, _, cx| this.ask_sign_out(cx))))
            .child(Button::new("cset-again", tr!("cloud-set-sign-in")).primary().on_click(cx.listener(|this, _, _, cx| this.app(cx, |a, cx| a.open_cloud_account(AccountFlow::SignIn, cx)))));
        div()
            .flex()
            .flex_col()
            .gap(t.space_6)
            .child(Callout::new().tone(CalloutTone::Warning).icon(IconName::TriangleAlert).text(tr!("cloud-set-ended")))
            .child(SettingsSection::new(tr!("cloud-set-page-account")).child(SettingsGroup::new().row(SettingsRow::new(email).control(buttons))))
            .child(self.server_fixed(t, cx))
            .into_any_element()
    }

    fn ask_sign_out(&self, cx: &mut Context<Self>) {
        let cloud = self.cloud.clone();
        self.app(cx, move |a, cx| {
            a.cloud_ask(
                |cx| {
                    Ask::new(IconName::LogOut, tr!("cloud-set-out-title"), tr!("cloud-set-out-sub"), tr!("cloud-set-out-title"), cx).run(move |cx| {
                        let t = cloud.update(cx, |c, cx| c.sign_out(cx));
                        // The keys leave this computer whatever the server says.
                        cx.background_spawn(async move {
                            if let Err(e) = t.await {
                                crate::diag::info("cloud: signed out without telling the server", &[("error", crate::diag::err(&e))]);
                            }
                            Ok(())
                        })
                    })
                },
                cx,
            )
        });
    }

    fn name_came(&mut self, cx: &mut Context<Self>) {
        let now = self.cloud.read(cx).info.as_ref().and_then(|i| i.name.clone());
        if now != self.said_name {
            self.said_name = now;
            let n = self.said_name.clone().unwrap_or_default();
            self.f_name.update(cx, |f, cx| f.set_value(&n, cx));
        }
    }

    fn save_name(&mut self, cx: &mut Context<Self>) {
        let name = self.f_name.read(cx).value().trim().to_string();
        let Some(a) = self.cloud.read(cx).account().filter(|_| Some(&name) != self.said_name.as_ref()) else { return };
        let done = self.cloud.update(cx, |c, cx| c.run(async move { a.set_name(&name).await }, cx));
        cx.spawn(async move |this, cx| {
            let r = done.await;
            this.update(cx, |this, cx| match r {
                Ok(()) => this.cloud.update(cx, |c, cx| c.refresh_info(cx)),
                Err(e) => {
                    crate::diag::warn("cloud: could not keep the account's name", &[("error", crate::diag::err(&e))]);
                    let text = super::sync_dialog::error_text(&e);
                    this.app(cx, move |a, cx| a.toast_error(text, cx));
                }
            })
            .ok();
        })
        .detach();
    }

    /// Another address, a copy of everything, and deleting the account.
    fn yours(&self, email: String, cx: &mut Context<Self>) -> impl IntoElement {
        let last = self.cloud.read(cx).exported_ms();
        let what = last.map_or_else(|| tr!("cloud-yours-export-row-sub"), |ms| tr!("cloud-yours-export-last", date = super::account_dialog::day(ms).as_str()));
        let name = self.said_name.as_ref().map(|said| {
            let changed = self.f_name.read(cx).value().trim() != said;
            SettingsRow::new(tr!("cloud-set-name")).description(tr!("cloud-set-name-sub")).control(
                div()
                    .flex()
                    .items_center()
                    .gap(tokens(cx).space_2)
                    .child(div().w(gpui::px(180.)).child(self.f_name.clone()))
                    .when(changed, |d| d.child(Button::new("cset-name-save", tr!("common-save")).on_click(cx.listener(|this, _, _, cx| this.save_name(cx))))),
            )
        });
        let g = match name {
            Some(n) => SettingsGroup::new().row(n),
            None => SettingsGroup::new(),
        };
        SettingsSection::new(tr!("cloud-yours-section")).child(
            g
                .row(
                    SettingsRow::new(tr!("cloud-acct-email"))
                        .description(email)
                        .control(Button::new("cset-mail", tr!("cloud-set-change")).on_click(cx.listener(|this, _, _, cx| this.app(cx, |a, cx| a.open_cloud_yours(Yours::Email, cx))))),
                )
                .row(
                    SettingsRow::new(tr!("cloud-yours-export-title"))
                        .description(what)
                        .control(Button::new("cset-export", tr!("cloud-yours-export-open")).icon(IconName::Download).on_click(cx.listener(|this, _, _, cx| this.app(cx, |a, cx| a.open_cloud_export(cx))))),
                )
                .row(
                    SettingsRow::new(tr!("cloud-yours-delete-go"))
                        .description(tr!("cloud-yours-delete-row-sub"))
                        .control(Button::new("cset-delete", tr!("cloud-yours-delete-open")).danger().on_click(cx.listener(|this, _, _, cx| this.app(cx, |a, cx| a.open_cloud_yours(Yours::Delete, cx))))),
                ),
        )
    }

    fn account_page(&self, email: String, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let info = self.cloud.read(cx).info.clone();
        let head = div()
            .flex()
            .items_center()
            .gap(t.space_3)
            .px(t.space_4)
            .py(t.space_3_5)
            .child(Avatar::new(email.clone()).soft())
            .child(div().flex_1().min_w_0().truncate().text_size(t.text_md).font_weight(FontWeight::MEDIUM).text_color(t.text_strong).child(email.clone()))
            .when(self.cloud.read(cx).is_away(), |d| d.child(div().flex_none().text_size(t.text_sm).text_color(t.text_muted).child(tr!("cloud-set-st-away"))))
            .child(Button::new("cset-out", tr!("cloud-set-sign-out")).on_click(cx.listener(|this, _, _, cx| this.ask_sign_out(cx))));
        let mut g = SettingsGroup::new().row(head);
        let mut full = matches!(open_state(self.cloud.read(cx)), Some(OpenState::Full));
        if let Some(i) = info {
            if let Some(row) = plan_row(&i) {
                g = g.row(row);
            }
            let size = super::sync_dialog::space_label;
            let mut space = SettingsRow::new(tr!("cloud-set-space"))
                .control(Button::new("cset-what", tr!("cloud-set-what-takes")).outline().on_click(cx.listener(|this, _, _, cx| this.app(cx, |a, cx| a.open_cloud_space(cx)))));
            space = if i.quota_bytes > 0 {
                let f = (i.used_bytes as f64 / i.quota_bytes as f64).min(1.) as f32;
                full |= f >= 1.;
                let tone = if full { Tone::Danger } else if f >= NEARLY_FULL { Tone::Warning } else { Tone::Accent };
                let mut what = tr!("cloud-set-space-of", used = size(i.used_bytes).as_str(), total = size(i.quota_bytes).as_str());
                let kept = super::space_dialog::kept(i.used_bytes, i.quota_bytes);
                if kept > 0 {
                    what = format!("{what} · {}", tr!("cloud-space-kept", size = size(kept).as_str()));
                }
                space
                    .description(what)
                    .below(ProgressBar::new(f).tone(tone).animated("cset-space"))
            } else {
                space.description(size(i.used_bytes))
            };
            g = g.row(space);
        }
        let count = match &self.notebooks {
            Load::Waiting => tr!("common-loading"),
            Load::Ready(n) => tr!("cloud-set-notebooks-count", count = *n as i64),
            Load::Failed(e) => e.clone(),
        };
        let see = Button::new("cset-list", tr!("cloud-set-see")).outline().on_click(cx.listener(|this, _, _, cx| this.app(cx, |a, cx| a.open_cloud_notebooks(cx))));
        let warn = full.then(|| Callout::new().tone(CalloutTone::Danger).icon(IconName::CloudOff).text(tr!("cloud-set-full")));
        let mut col = div().flex().flex_col().gap(t.space_6).children(warn).child(SettingsSection::new(tr!("cloud-set-page-account")).child(g));
        if let Some(row) = self.sync_row(false, cx) {
            col = col.child(SettingsSection::new(tr!("cloud-set-this-notebook")).child(self.to_settle(cx).into_iter().fold(SettingsGroup::new().row(row), |g, r| g.row(r))));
        }
        col.child(SettingsSection::new(tr!("cloud-set-notebooks")).child(SettingsGroup::new().row(SettingsRow::new(tr!("cloud-set-list-title")).description(count).control(see))))
            .child(self.yours(email, cx))
            .into_any_element()
    }

    /// «Ajustes»: which ones are shared, and what the person has to say about them.
    fn prefs_page(&mut self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        use super::prefs_sync::{self, AI, How, KEYS, LOOK};
        let c = self.cloud.read(cx);
        let (on, away, how, ask) = (c.shares_settings(), c.is_away(), c.sharing().how.clone(), c.sharing().ask.clone());
        let groups = [LOOK, AI, KEYS].map(|g| c.shares_group(g));
        let clashes = c.settings_clashes();
        self.picked.retain(|k, _| clashes.iter().any(|c| &c.key == k));
        let line = if !on {
            tr!("cloud-prefs-off")
        } else {
            match how {
                _ if ask.is_some() => tr!("cloud-prefs-asking"),
                How::Waiting => tr!("cloud-prefs-waiting"),
                How::Done => tr!("cloud-prefs-done"),
                How::OldServer => tr!("cloud-prefs-old-server"),
                How::Failed(e) => e,
            }
        };
        let mut g = SettingsGroup::new().row(
            SettingsRow::new(tr!("cloud-prefs-all"))
                .description(line)
                .control(Switch::new("cset-prefs", on).on_change({
                    let me = cx.entity();
                    move |on, _, cx| me.update(cx, |this, cx| this.cloud.update(cx, |c, cx| c.share_settings(on, cx)))
                })),
        );
        if on {
            let ai = groups[1];
            for (i, (which, title, sub)) in [
                (LOOK, tr!("cloud-prefs-look"), tr!("cloud-prefs-look-sub")),
                (AI, tr!("cloud-prefs-quill"), tr!("cloud-prefs-quill-sub")),
                (KEYS, tr!("cloud-prefs-keys"), if away { tr!("cloud-prefs-keys-away") } else { tr!("cloud-prefs-keys-sub") }),
            ]
            .into_iter()
            .enumerate()
            {
                // The keys go with what they are for.
                let idle = which == KEYS && (away || !ai);
                let me = cx.entity();
                let sw = Switch::new(SharedString::from(format!("cset-prefs-{which}")), groups[i] && !idle)
                    .disabled(idle)
                    .on_change(move |on, _, cx| me.update(cx, |this, cx| this.cloud.update(cx, |c, cx| c.share_group(which, on, cx))));
                g = g.row(SettingsRow::new(title).description(sub).control(sw));
            }
        }
        let mut col = div().flex().flex_col().gap(t.space_6);
        if let Some(whose) = ask.filter(|_| on) {
            col = col.child(self.whose_card(whose, t, cx));
        }
        if !clashes.is_empty() {
            let mut g = SettingsGroup::new();
            for c in clashes {
                let other = self.picked.get(&c.key).copied().unwrap_or(false);
                let clock = crate::clock::Clock::now();
                let sides = [&c.now, &c.other].map(|s| {
                    let what = prefs_sync::value_of(&c.key, &s.v);
                    let from = tr!("cloud-prefs-from", device = s.name.as_str(), when = crate::clock::relative(&clock, s.at_ms).as_str());
                    (what.unwrap_or_else(|| s.name.clone()), from)
                });
                let (k, k2) = (c.key.clone(), c.key.clone());
                let pick = div().flex().flex_wrap().gap(t.space_2).children(sides.into_iter().enumerate().map(|(i, (what, from))| {
                    let k = k.clone();
                    side_card(format!("cset-pick-{k}-{i}"), what, from, (i == 1) == other, t, cx.listener(move |this, _, _, cx| {
                        this.picked.insert(k.clone(), i == 1);
                        cx.notify();
                    }))
                }));
                let done = Button::new(SharedString::from(format!("cset-pick-ok-{k2}")), tr!("cloud-prefs-ready"))
                    .sm()
                    .on_click(cx.listener(move |this, _, _, cx| this.cloud.update(cx, |cl, cx| cl.settings_choose(k2.clone(), other, cx))));
                g = g.row(SettingsRow::new(prefs_sync::name_of(&c.key, &c.now.v, &c.other.v)).control(done).below(pick));
            }
            col = col.child(SettingsSection::new(tr!("cloud-prefs-clash-title")).child(g));
        }
        col.child(SettingsSection::new(tr!("cloud-prefs-title")).child(g)).into_any_element()
    }

    /// «¿Qué ajustes usamos aquí?», once.
    fn whose_card(&self, whose: String, t: &Tokens, cx: &mut Context<Self>) -> impl IntoElement {
        let mine = self.use_mine;
        let account = if whose.is_empty() { tr!("cloud-prefs-first-account-any") } else { tr!("cloud-prefs-first-account-sub", device = whose.as_str()) };
        let side = |id: &str, what: String, sub: String, is: bool, cx: &mut Context<Self>| {
            let card = side_card(id.to_string(), what, sub, mine == is, t, cx.listener(move |this, _, _, cx| {
                this.use_mine = is;
                cx.notify();
            }));
            card.into_any_element()
        };
        let pick = div()
            .flex()
            .flex_wrap()
            .gap(t.space_2)
            .child(side("cset-first-account", tr!("cloud-prefs-first-account"), account, false, cx))
            .child(side("cset-first-mine", tr!("cloud-prefs-first-mine"), tr!("cloud-prefs-first-mine-sub"), true, cx));
        let foot = div()
            .flex()
            .flex_wrap()
            .justify_end()
            .gap(t.space_2)
            .px(t.space_4)
            .py(t.space_3)
            .child(Button::new("cset-first-no", tr!("cloud-prefs-first-no")).ghost().on_click(cx.listener(|this, _, _, cx| this.cloud.update(cx, |c, cx| c.share_settings(false, cx)))))
            .child(Button::new("cset-first-go", tr!("cloud-prefs-first-go")).primary().on_click(cx.listener(move |this, _, _, cx| {
                let first = if mine { folio_sync::settings::First::Mine } else { folio_sync::settings::First::Account };
                this.cloud.update(cx, |c, cx| c.settings_first(first, cx));
            })));
        let row = SettingsRow::new(tr!("cloud-prefs-first-title")).description(tr!("cloud-prefs-first-sub")).below(pick);
        fade_in(div().child(SettingsSection::new(tr!("cloud-prefs-first-section")).child(SettingsGroup::new().row(row).row(foot))), "cset-first", t)
    }

    fn team_page(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let (app, cloud) = (self.app.clone(), self.cloud.clone());
        self.team.get_or_insert_with(|| cx.new(|cx| super::team_ui::TeamPage::new(app, cloud, cx))).clone().into_any_element()
    }

    fn published_page(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let app = self.app.clone();
        self.published.get_or_insert_with(|| cx.new(|_| super::publish_ui::PublishedPage::new(app))).clone().into_any_element()
    }

    /// A row of a thing that can be removed, with its confirmation.
    #[allow(clippy::too_many_arguments)]
    fn thing_row(&self, id: String, icon: IconName, title: String, sub: String, here: bool, what: Option<Gone>, confirm: String, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let folding = what.is_some() && what == self.gone;
        let remove = what.map(|what| {
            let name = title.clone();
            Button::new(SharedString::from(format!("cset-rm-{id}")), tr!("common-remove")).sm().on_click(cx.listener(move |this, _, _, cx| this.ask_remove(what.clone(), name.clone(), confirm.clone(), cx)))
        });
        let row = div()
            .flex()
            .items_center()
            .gap(t.space_3)
            .px(t.space_4)
            .py(t.space_3)
            .child(tile(icon, t))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(t.space_0_5)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.space_2)
                            .child(div().min_w_0().truncate().font_weight(FontWeight::MEDIUM).text_color(t.text_strong).child(title))
                            .children(here.then(|| Chip::new(tr!("cloud-set-this-device")).selected(true))),
                    )
                    .child(div().text_size(t.text_sm).text_color(t.text_muted).child(sub)),
            )
            .children(remove);
        fold_away(row, folding, SharedString::from(format!("cset-fold-{id}")), t)
    }

    fn ask_remove(&self, what: Gone, name: String, sub: String, cx: &mut Context<Self>) {
        let (me, cloud) = (cx.weak_entity(), self.cloud.clone());
        self.app(cx, move |a, cx| {
            let gone = what.clone();
            a.cloud_ask(
                |cx| {
                    Ask::new(IconName::Trash2, tr!("cloud-set-remove-title", name = name.as_str()), sub, tr!("common-remove"), cx)
                        .run(move |cx| {
                            let what = what.clone();
                            cloud.update(cx, |c, cx| {
                                c.with_account(
                                    move |a| async move {
                                        match what {
                                            Gone::Device(id) => a.remove_device(id).await,
                                            Gone::Passkey(id) => {
                                                let l = a.passkeys().await?;
                                                match l.iter().find(|p| p.credential.to_string() == id) {
                                                    Some(p) => a.remove_passkey(&p.credential).await,
                                                    None => Ok(()),
                                                }
                                            }
                                        }
                                    },
                                    cx,
                                )
                            })
                        })
                        .after(move |cx| {
                            me.update(cx, |this, cx| this.fold(gone, cx)).ok();
                        })
                },
                cx,
            )
        });
    }

    fn fold(&mut self, what: Gone, cx: &mut Context<Self>) {
        self.gone = Some(what.clone());
        let hold = tokens(cx).motion_slow;
        self.gone_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(hold + Duration::from_millis(20)).await;
            this.update(cx, |this, cx| {
                this.gone = None;
                match &what {
                    Gone::Passkey(id) => {
                        if let Load::Ready(l) = &mut this.passkeys {
                            l.retain(|p| p.credential.to_string() != *id);
                        }
                    }
                    Gone::Device(id) => {
                        if let Load::Ready(l) = &mut this.devices {
                            l.retain(|d| d.id != *id);
                        }
                    }
                }
                this.load(cx);
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    /// Loading, or why there is no list, with «Reintentar».
    fn unread<T>(&self, l: &Load<T>, id: &'static str, cx: &mut Context<Self>) -> SettingsRow {
        match l {
            Load::Failed(e) => SettingsRow::new(e.clone()).control(Button::new(id, tr!("common-retry")).sm().icon(IconName::RefreshCw).on_click(cx.listener(|this, _, _, cx| this.load(cx)))),
            _ => SettingsRow::new(tr!("common-loading")),
        }
    }

    fn devices_page(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let day = |ms: i64| spanish_date(ms + crate::clock::Clock::now().offset_ms);
        let mut keys = SettingsGroup::new();
        match &self.passkeys {
            Load::Ready(l) => {
                for (i, p) in l.iter().enumerate() {
                    let sub = match p.last_used_ms {
                        Some(ms) => tr!("cloud-set-used", date = day(ms).as_str()),
                        None => tr!("cloud-set-created", date = day(p.created_ms).as_str()),
                    };
                    let what = Some(Gone::Passkey(p.credential.to_string()));
                    keys = keys.row(self.thing_row(format!("pk{i}"), IconName::KeyRound, p.label.clone(), sub, false, what, tr!("cloud-set-remove-passkey-sub"), t, cx));
                }
                let mut add = SettingsRow::new(if l.is_empty() { tr!("cloud-set-no-passkeys") } else { tr!("cloud-set-another-passkey") });
                let usable = folio_sync::passkey::usable(self.cloud.read(cx).server().base());
                if usable {
                    add = add.control(Button::new("cset-pk-add", tr!("cloud-set-add-passkey")).outline().icon(IconName::Plus).on_click(cx.listener(|this, _, _, cx| this.app(cx, |a, cx| a.cloud_add_passkey(cx)))));
                }
                if l.is_empty() || usable {
                    keys = keys.row(add);
                }
            }
            l => keys = keys.row(self.unread(l, "cset-pk-retry", cx)),
        }
        let mut devs = SettingsGroup::new();
        match &self.devices {
            Load::Ready(l) => {
                for (i, d) in l.iter().enumerate() {
                    let sub = match d.last_seen_ms {
                        Some(ms) if !d.this_device => tr!("cloud-set-seen", date = day(ms).as_str()),
                        _ => tr!("cloud-set-added", date = day(d.added_ms).as_str()),
                    };
                    let what = (!d.this_device).then_some(Gone::Device(d.id));
                    devs = devs.row(self.thing_row(format!("dev{i}"), device_icon(&d.label), d.label.clone(), sub, d.this_device, what, tr!("cloud-set-remove-device-sub"), t, cx));
                }
            }
            l => devs = devs.row(self.unread(l, "cset-dev-retry", cx)),
        }
        div()
            .flex()
            .flex_col()
            .gap(t.space_6)
            .child(SettingsSection::new("Passkeys").child(keys))
            .child(SettingsSection::new(tr!("cloud-set-page-devices")).child(devs))
            .into_any_element()
    }

    fn security_page(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let key = self.cloud.read(cx).info.as_ref().map(|i| i.recovery_ms);
        let (desc, button) = match key {
            Some(Some(ms)) => (tr!("cloud-set-key-created", date = spanish_date(ms + crate::clock::Clock::now().offset_ms).as_str()), tr!("cloud-set-key-new")),
            Some(None) => (tr!("cloud-set-key-none"), tr!("cloud-set-key-make")),
            None => (self.cloud.read(cx).info_failed.clone().unwrap_or_else(|| tr!("common-loading")), tr!("cloud-set-key-new")),
        };
        let me = cx.entity();
        let sw = Switch::new("cset-locked", self.cloud.read(cx).locked_sync()).on_change(move |on, _, cx| me.update(cx, |this, cx| this.cloud.update(cx, |c, cx| c.set_locked_sync(on, cx))));
        let locked = SettingsSection::new(tr!("cloud-set-locked"))
            .child(SettingsGroup::new().row(SettingsRow::new(tr!("cloud-set-locked-sync")).description(tr!("cloud-set-locked-sync-sub")).control(sw)));
        SettingsSection::new(tr!("cloud-set-page-security"))
            .child(
                SettingsGroup::new()
                    .row(
                        SettingsRow::new(tr!("cloud-set-password"))
                            .description(tr!("cloud-set-password-sub"))
                            .control(Button::new("cset-pw", tr!("cloud-set-change")).on_click(cx.listener(|this, _, _, cx| this.app(cx, |a, cx| a.cloud_change_password(cx))))),
                    )
                    .row(
                        SettingsRow::new(tr!("cloud-set-recovery-key"))
                            .description(desc)
                            .control(Button::new("cset-key", button).disabled(key.is_none()).on_click(cx.listener(|this, _, _, cx| this.app(cx, |a, cx| a.cloud_new_recovery_key(cx))))),
                    )
                    .rows(self.cloud.read(cx).account().map(|a| {
                        SettingsRow::new(tr!("cloud-share-code")).description(tr!("cloud-share-code-sub")).control(super::share_dialog::code(&a.fingerprint(), t))
                    })),
            )
            .map(|s| div().flex().flex_col().gap(t.space_6).child(s).child(locked))
            .into_any_element()
    }

    /// Which server, while there is a session: it cannot change.
    fn server_fixed(&self, _t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let c = self.cloud.read(cx);
        let title = match c.server() {
            Server::Folio => format!("Folio · {}", folio_server().trim_start_matches("https://")),
            Server::Own(b) => find::shown(b).to_string(),
        };
        let state = match (c.session(), &c.status().state) {
            (Session::In(_), folio_sync::SyncState::Offline { .. }) => tr!("cloud-set-st-offline"),
            (Session::In(_), folio_sync::SyncState::Connecting) => tr!("cloud-set-server-connecting"),
            (Session::In(_), _) => tr!("cloud-set-server-connected"),
            _ => tr!("cloud-set-no-session"),
        };
        SettingsSection::new(tr!("cloud-set-page-server"))
            .child(SettingsGroup::new().row(SettingsRow::new(title).description(state)).row(SettingsRow::new(tr!("cloud-set-server-change")).description(tr!("cloud-set-server-change-sub"))).rows(self.web_row(cx)))
            .into_any_element()
    }

    /// «Sincronizar esta libreta». `chip`: with «Solo esta libreta» (in Libreta y seguridad). `None`: no
    /// notebook open.
    fn sync_row(&self, chip: bool, cx: &mut Context<Self>) -> Option<SettingsRow> {
        let c = self.cloud.read(cx);
        let open = c.open_notebook()?;
        let mut row = SettingsRow::new(tr!("cloud-set-sync-row"));
        if chip {
            row = row.badge(crate::notebook_prefs::chip());
        }
        if c.account().is_none() {
            return Some(match c.session() {
                Session::Opening { .. } => row.description(tr!("common-loading")).control(Switch::new("cset-sync", open.cloud.is_some()).disabled(true)),
                _ => row
                    .description(if open.cloud.is_some() { tr!("cloud-set-sync-stopped") } else { tr!("cloud-set-no-session") })
                    .control(Button::new("cset-sync-in", tr!("cloud-set-sign-in")).outline().on_click(cx.listener(|this, _, _, cx| this.app(cx, |a, cx| a.open_cloud_account(AccountFlow::SignIn, cx))))),
            });
        }
        let state = open_state(c);
        let line = state.as_ref().map_or_else(|| tr!("cloud-set-sync-off"), OpenState::line);
        let me = cx.entity();
        let sw = Switch::new("cset-sync", state.is_some()).on_change(move |on, _, cx| me.update(cx, |this, cx| this.app(cx, move |a, cx| a.cloud_sync_toggle(on, cx))));
        let unlock = matches!(state, Some(OpenState::NeedsPassword))
            .then(|| Button::new("cset-unlock", tr!("cloud-set-open-go")).sm().icon(IconName::Lock).on_click(cx.listener(|this, _, _, cx| this.app(cx, |a, cx| a.cloud_unlock_open(cx)))));
        Some(row.description(line).control(div().flex().items_center().gap_2().children(unlock).child(sw)))
    }

    /// What two devices changed at once in the open notebook: a row for each.
    fn to_settle(&self, cx: &mut Context<Self>) -> Vec<SettingsRow> {
        let all = self.app.read_with(cx, |a, cx| a.cloud_conflicts(cx)).unwrap_or_default();
        all.into_iter()
            .map(|c| {
                let id = c.id;
                SettingsRow::new(c.title).description(c.detail).control(
                    Button::new(("cset-settle", id as u64), tr!("cloud-set-settle")).outline().on_click(cx.listener(move |this, _, _, cx| this.app(cx, move |a, cx| a.cloud_open_conflict(id, cx)))),
                )
            })
            .collect()
    }

    /// The section of Ajustes › Libreta y seguridad.
    pub fn notebook_section(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let row = self.sync_row(true, cx)?;
        Some(SettingsSection::new(tr!("shell-settings-cat-cloud")).child(self.to_settle(cx).into_iter().fold(SettingsGroup::new().row(row), |g, r| g.row(r))).into_any_element())
    }
}

/// The label is what the device called itself («Folio en PC-ANA», «iPhone»).
fn device_icon(label: &str) -> IconName {
    let l = label.to_lowercase();
    if ["iphone", "android", "pixel", "galaxy"].iter().any(|w| l.contains(w)) { IconName::Smartphone } else { IconName::Laptop }
}

impl Render for CloudSettings {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        let session = self.cloud.read(cx).session().clone();
        let (key, body) = match session {
            Session::None => (0, self.signed_out(&t, cx)),
            Session::Ended { email } => (1, self.ended(email, &t, cx)),
            Session::Opening { email } => {
                (2, SettingsSection::new(tr!("cloud-set-page-account")).child(SettingsGroup::new().row(SettingsRow::new(email).description(tr!("common-loading")))).into_any_element())
            }
            Session::In(_) => {
                let email = self.cloud.read(cx).email().unwrap_or_default();
                let body = match self.page {
                    CloudPage::Account => self.account_page(email, &t, cx),
                    CloudPage::Prefs => self.prefs_page(&t, cx),
                    CloudPage::Team => self.team_page(cx),
                    CloudPage::Published => self.published_page(cx),
                    CloudPage::Devices => self.devices_page(&t, cx),
                    CloudPage::Security => self.security_page(&t, cx),
                    CloudPage::Server => self.server_fixed(&t, cx),
                };
                (3 + self.page as usize, body)
            }
        };
        // Signing in or out changes the page under the same category: it fades in like the others.
        fade_in(div().w_full().child(body), replay_id("cset-pane", key), &t).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phones_have_their_icon() {
        assert_eq!(device_icon("iPhone de Ana"), IconName::Smartphone);
        assert_eq!(device_icon("Folio en PC"), IconName::Laptop);
    }
}
