//! Ajustes › Folio Cloud › «Equipo» (C7; mockup `crates/ui/mockup/equipos/`, design in `docs/FOLIO_CLOUD_EQUIPOS.md`).
//! Nothing opens over it: what cannot be undone is asked in the row it is about.

use folio_cloud_proto::Uuid;
use folio_cloud_proto::wire::Role;
use folio_i18n::tr;
use folio_sync::team::{Access, Team, TeamDid, TeamEvent, TeamInvitation, TeamNotebook, TeamPerson, TeamRole, read_team_link};
use folio_sync::{Account, AccountError, CloudNotebook};
use folio_ui::forms::{SettingsGroup, SettingsRow, SettingsSection, StrengthMeter};
use folio_ui::motion::{Presence, fade_in};
use folio_ui::overlays::{Menu, MenuItem, MenuSeparator, floating_presence};
use folio_ui::prelude::*;
use folio_ui::primitives::{Avatar, Button, IconButton, ProgressBar, Tone};
use folio_ui::surfaces::EmptyState;
use folio_ui::{Tokens, tokens};
use gpui::prelude::*;
use gpui::{AnyElement, ClickEvent, ClipboardItem, Context, Entity, FontWeight, Pixels, Point, Render, SharedString, Subscription, Task, WeakEntity, Window, div, px};
use std::sync::Arc;
use web_time::Duration;
use zeroize::Zeroizing;

use super::Cloud;
use super::account_dialog::error_words;
use super::notebooks_dialog::{Load, name_of, tile};
use super::share::{called, person};
use super::share_dialog::{code, looks_like_mail, person_color};
use super::sync_dialog::{error_line, space_label};
use crate::app::FolioApp;
use crate::field::{FieldEvent, TextField};
use crate::notebooks::NotebookInfo;
use crate::onboarding::icon_for;
use crate::strength::{requirements, strength};

/// Those of a new notebook, less the ones that look alike.
const ICONS: [&str; 10] = ["rocket", "leaf", "star", "folder", "zap", "house", "book-open", "feather", "target", "layers"];

/// The rows of «Actividad» before «Ver todo».
const EVENTS: usize = 6;

fn role_text(r: TeamRole) -> String {
    match r {
        TeamRole::Admin => tr!("cloud-team-admin"),
        TeamRole::Editor => tr!("cloud-team-editor"),
        TeamRole::Reader => tr!("cloud-team-reader"),
    }
}

fn access_text(a: Access) -> String {
    match a {
        Access::Team => tr!("cloud-team-access-team"),
        Access::TeamRead => tr!("cloud-team-access-read"),
        Access::Listed => tr!("cloud-team-access-listed"),
    }
}

fn email_name(email: Option<&str>) -> String {
    email.map(person).unwrap_or_else(|| tr!("cloud-share-somebody"))
}

/// The rights of somebody in one notebook, as its menu says them: `None`, whatever the team gives.
fn with_role(people: &[(Uuid, Role)], who: Uuid, role: Option<Role>) -> Vec<(Uuid, Role)> {
    people.iter().filter(|(a, _)| *a != who).copied().chain(role.map(|r| (who, r))).collect()
}

struct Seen {
    teams: Vec<Team>,
    invited: Vec<TeamInvitation>,
    /// Of the teams this account administrates.
    events: Vec<(Uuid, Vec<TeamEvent>)>,
    /// Notebooks of this account that could go to a team.
    mine: Vec<CloudNotebook>,
    /// Those it is in, whoever owns them.
    all: Vec<CloudNotebook>,
}

async fn read(a: Arc<Account>) -> anyhow::Result<Seen> {
    let teams = a.teams().await?;
    let invited = a.team_invitations().await?;
    let mut events = Vec::new();
    for t in teams.iter().filter(|t| t.role == TeamRole::Admin) {
        events.push((t.id, a.team_activity(t.id).await?));
    }
    let all = if teams.is_empty() { Vec::new() } else { a.notebooks().await? };
    let mine = all.iter().filter(|n| n.owned && teams.iter().any(|t| t.role != TeamRole::Reader)).cloned().collect();
    Ok(Seen { teams, invited, events, mine, all })
}

#[derive(Clone, PartialEq, Eq)]
enum Of {
    Icon,
    /// The role of who is to be invited.
    New,
    Team,
    Person(Uuid),
    Invite(Uuid),
    Notebook(Uuid),
    /// Somebody of the team in a notebook.
    In(Uuid, Uuid),
    /// Which notebook goes to the team.
    Bring,
}

/// What a row asks, or what is being written in it.
#[derive(Clone, PartialEq, Eq)]
enum Asked {
    Name,
    Code(Uuid),
    Remove(Uuid),
    Bring(Uuid),
    /// This notebook, to this person.
    Give(Uuid, Uuid),
    /// Its password, of this account.
    Password(Uuid),
    Leave,
    Dissolve,
}

pub struct TeamPage {
    app: WeakEntity<FolioApp>,
    cloud: Entity<Cloud>,
    state: Load<Seen>,
    /// The one on screen, with more than one.
    at: usize,
    /// The form of a new one is up.
    making: bool,
    icon: String,
    f_name: Entity<TextField>,
    f_mail: Entity<TextField>,
    f_link: Entity<TextField>,
    f_pw: Entity<TextField>,
    f_rep: Entity<TextField>,
    role: TeamRole,
    asking: Option<Asked>,
    /// The notebook whose people are unfolded.
    people_of: Option<Uuid>,
    all_events: bool,
    /// The notebooks of the account that are on this computer.
    here: Vec<(Uuid, NotebookInfo)>,
    /// The field to write in, as soon as it is on screen.
    focus: Option<Entity<TextField>>,
    menu: Option<(Of, Point<Pixels>)>,
    menu_presence: Presence,
    busy: bool,
    error: Option<SharedString>,
    copied: bool,
    load_task: Option<Task<()>>,
    task: Option<Task<()>>,
    copied_task: Option<Task<()>>,
    _subs: Vec<Subscription>,
}

impl TeamPage {
    pub fn new(app: WeakEntity<FolioApp>, cloud: Entity<Cloud>, cx: &mut Context<Self>) -> Self {
        let f_name = cx.new(|cx| TextField::plain("cteam-name", &tr!("cloud-team-name-hint"), cx).max_chars(60));
        let f_mail = cx.new(|cx| TextField::plain("cteam-mail", &tr!("cloud-share-mail"), cx).icon(IconName::Mail).max_chars(254));
        let f_link = cx.new(|cx| TextField::plain("cteam-link", &tr!("cloud-share-paste-hint"), cx).icon(IconName::Link).max_chars(600));
        let f_pw = cx.new(|cx| TextField::secret("cteam-pw", &tr!("data-security-dlg-min-chars"), cx));
        let f_rep = cx.new(|cx| TextField::secret("cteam-rep", &tr!("data-security-dlg-rep-pw"), cx));
        fn on(f: &Entity<TextField>, go: fn(&mut TeamPage, &mut Context<TeamPage>), cx: &mut Context<TeamPage>) -> Subscription {
            cx.subscribe(f, move |this, _, ev: &FieldEvent, cx| match ev {
                FieldEvent::Submit => go(this, cx),
                FieldEvent::Escape => this.cancel(cx),
                FieldEvent::Changed => {
                    this.error = None;
                    cx.notify();
                }
            })
        }
        let subs = vec![
            on(&f_name, Self::name_done, cx),
            on(&f_mail, Self::invite, cx),
            on(&f_link, Self::open_link, cx),
            on(&f_pw, Self::answer, cx),
            on(&f_rep, Self::answer, cx),
        ];
        let mut me = Self {
            app,
            cloud,
            state: Load::Waiting,
            at: 0,
            making: false,
            icon: ICONS[0].into(),
            f_name,
            f_mail,
            f_link,
            f_pw,
            f_rep,
            role: TeamRole::Editor,
            asking: None,
            people_of: None,
            all_events: false,
            here: Vec::new(),
            focus: None,
            menu: None,
            menu_presence: Presence::new(false),
            busy: false,
            error: None,
            copied: false,
            load_task: None,
            task: None,
            copied_task: None,
            _subs: subs,
        };
        me.load(cx);
        me
    }

    pub(super) fn load(&mut self, cx: &mut Context<Self>) {
        let (t, here) = self.cloud.update(cx, |c, cx| (c.with_account(read, cx), c.local_copies(cx)));
        self.load_task = Some(cx.spawn(async move |this, cx| {
            let (r, here) = (t.await, here.await);
            this.update(cx, |this, cx| {
                this.here = here.into_iter().collect();
                match r {
                    Ok(s) => {
                        this.at = this.at.min(s.teams.len().saturating_sub(1));
                        this.state = Load::Ready(s);
                    }
                    Err(e) => {
                        crate::diag::info("cloud: could not read the teams", &[("error", crate::diag::err(&e))]);
                        // What is on screen is better than nothing.
                        if this.state.ready().is_none() {
                            this.state = Load::Failed(error_words(&e).to_string());
                        }
                    }
                }
                cx.notify();
            })
            .ok();
        }));
    }

    fn team(&self) -> Option<&Team> {
        self.state.ready()?.teams.get(self.at)
    }

    fn me(&self, cx: &Context<Self>) -> Option<Uuid> {
        self.cloud.read(cx).account().map(|a| a.account)
    }

    /// Do it, read everything again, and say if it failed.
    fn act<T: Send + 'static, F: Future<Output = anyhow::Result<T>> + Send + 'static>(
        &mut self,
        f: impl FnOnce(Arc<Account>) -> F,
        then: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.error = None;
        let t = self.cloud.update(cx, |c, cx| c.with_account(f, cx));
        self.task = Some(cx.spawn(async move |this, cx| {
            let r = t.await;
            this.update(cx, |this, cx| {
                this.busy = false;
                match r {
                    Ok(v) => then(this, v, cx),
                    Err(e) if this.asking.is_some() && e.downcast_ref() == Some(&AccountError::ConfirmPassword) => {
                        let me = cx.weak_entity();
                        let then = move |_: &mut FolioApp, cx: &mut Context<FolioApp>| {
                            // `answer` may call the app: not while it is being updated.
                            cx.defer(move |cx| {
                                me.update(cx, |this, cx| this.answer(cx)).ok();
                            });
                        };
                        this.app.update(cx, |a, cx| a.cloud_confirm_password(Box::new(then), cx)).ok();
                    }
                    Err(e) => {
                        crate::diag::warn("cloud: something of a team failed", &[("error", crate::diag::err(&e))]);
                        this.error = Some(error_words(&e));
                    }
                }
                this.load(cx);
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn ask(&mut self, what: Asked, cx: &mut Context<Self>) {
        self.close_menu(cx);
        self.focus = match &what {
            Asked::Name => Some(self.f_name.clone()),
            Asked::Password(_) => Some(self.f_pw.clone()),
            _ => None,
        };
        self.asking = Some(what);
        self.error = None;
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.asking = None;
        self.making = false;
        self.error = None;
        for f in [&self.f_pw, &self.f_rep] {
            f.update(cx, |f, cx| f.clear(cx));
        }
        cx.notify();
    }

    fn open_menu(&mut self, of: Of, at: Point<Pixels>, cx: &mut Context<Self>) {
        let hold = tokens(cx).motion_base;
        self.menu = Some((of, at));
        self.menu_presence.set(true, hold, cx);
        cx.notify();
    }

    fn close_menu(&mut self, cx: &mut Context<Self>) {
        let hold = tokens(cx).motion_fast;
        self.menu_presence.set(false, hold, cx);
        cx.notify();
    }

    /// Enter in the name: of a new one, or the new one of this one.
    fn name_done(&mut self, cx: &mut Context<Self>) {
        let name = self.f_name.read(cx).value().trim().to_string();
        if name.is_empty() {
            return;
        }
        let icon = self.icon.clone();
        if self.asking == Some(Asked::Name) {
            let Some(id) = self.team().map(|t| t.id) else { return };
            self.act(move |a| async move { a.rename_team(id, &name, &icon).await }, |this, (), _| this.asking = None, cx);
        } else {
            self.act(
                move |a| async move { a.create_team(&name, &icon).await },
                |this, _, _| {
                    this.making = false;
                    // It is the last one: `load` brings it within what there is.
                    this.at = usize::MAX;
                },
                cx,
            );
        }
    }

    fn set_icon(&mut self, icon: &'static str, cx: &mut Context<Self>) {
        self.close_menu(cx);
        self.icon = icon.into();
        if self.making || self.asking == Some(Asked::Name) {
            return;
        }
        let Some((id, name)) = self.team().map(|t| (t.id, t.name.clone())) else { return };
        self.act(move |a| async move { a.rename_team(id, &name, icon).await }, |_, (), _| {}, cx);
    }

    fn invite(&mut self, cx: &mut Context<Self>) {
        let mail = self.f_mail.read(cx).value().trim().to_string();
        let Some(id) = self.team().map(|t| t.id).filter(|_| looks_like_mail(&mail)) else { return };
        let role = self.role;
        self.act(move |a| async move { a.invite_to_team(id, Some(&mail), role).await }, |this, _, cx| this.f_mail.update(cx, |f, cx| f.clear(cx)), cx);
    }

    /// A new link each time: one is for one person.
    fn copy_new_link(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.team().map(|t| t.id) else { return };
        let role = self.role;
        self.act(move |a| async move { a.invite_to_team(id, None, role).await }, |this, link, cx| this.copy(link, cx), cx);
    }

    fn copy(&mut self, link: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(link));
        self.copied = true;
        self.copied_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(2600)).await;
            this.update(cx, |this, cx| {
                this.copied = false;
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    /// The link of an invitation: it joins the others, to say yes or no.
    fn open_link(&mut self, cx: &mut Context<Self>) {
        let link = self.f_link.read(cx).value().to_string();
        if read_team_link(&link).map(|(base, ..)| base) != self.cloud.read(cx).account().map(|a| a.base.clone()) {
            self.error = Some(tr!("cloud-share-err-bad").into());
            cx.notify();
            return;
        }
        self.act(
            move |a| async move {
                let i = a.team_invitation_of(&link).await?;
                a.accept_team(&i).await
            },
            |this, (), cx| this.f_link.update(cx, |f, cx| f.clear(cx)),
            cx,
        );
    }

    /// Yes to what a row asked.
    fn answer(&mut self, cx: &mut Context<Self>) {
        let (Some(what), Some(team)) = (self.asking.clone(), self.team()) else { return };
        let id = team.id;
        let done = |this: &mut Self, (): (), _: &mut Context<Self>| this.asking = None;
        match what {
            Asked::Name => self.name_done(cx),
            Asked::Code(_) => self.cancel(cx),
            Asked::Remove(who) => self.act(move |a| async move { a.remove_from_team(id, who).await }, done, cx),
            Asked::Leave => self.act(move |a| async move { a.leave_team(id).await }, done, cx),
            Asked::Dissolve => self.act(move |a| async move { a.dissolve_team(id).await }, done, cx),
            Asked::Bring(nb) => {
                let Some(name) = self.state.ready().and_then(|s| s.mine.iter().find(|n| n.id == nb)).map(name_of) else { return };
                self.act(move |a| async move { a.move_to_team(nb, None, id, &name, Access::Team, &[]).await }, done, cx);
            }
            Asked::Give(nb, to) => self.act(move |a| async move { a.give_from_team(id, nb, to).await }, done, cx),
            Asked::Password(nb) => {
                let pw = Zeroizing::new(self.f_pw.read(cx).value().to_string());
                if !requirements(&pw, self.f_rep.read(cx).value()).ok() {
                    return;
                }
                self.act(move |a| async move { a.choose_team_password(nb, pw.as_bytes(), false).await.map(|_| ()) }, |this, (), cx| this.cancel(cx), cx);
            }
        }
    }

    fn set_access(&mut self, nb: Uuid, access: Access, people: Vec<(Uuid, Role)>, cx: &mut Context<Self>) {
        let Some(id) = self.team().map(|t| t.id) else { return };
        self.act(move |a| async move { a.set_access(id, nb, access, &people).await }, |_, (), _| {}, cx);
    }

    fn render_menu(&self, t: &Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (of, at) = self.menu.clone()?;
        let item = |label: String, icon: IconName| MenuItem::new(label).icon(icon);
        let mut menu = Menu::new().width(t.menu_width);
        let roles = |menu: Menu, now: TeamRole, set: fn(&mut Self, &Of, TeamRole, &mut Context<Self>), cx: &mut Context<Self>| {
            [(TeamRole::Admin, IconName::ShieldCheck), (TeamRole::Editor, IconName::Pencil), (TeamRole::Reader, IconName::Eye)].into_iter().fold(menu, |m, (r, icon)| {
                let of = of.clone();
                m.entry(item(role_text(r), icon).checked(now == r).on_click(cx.listener(move |this, _, _, cx| {
                    this.close_menu(cx);
                    set(this, &of, r, cx);
                })))
            })
        };
        let team = self.team();
        match &of {
            Of::Icon => {
                menu = ICONS.into_iter().fold(menu, |m, i| m.entry(item(icon_name(i), icon_for(i)).checked(self.icon == i).on_click(cx.listener(move |this, _, _, cx| this.set_icon(i, cx)))));
            }
            Of::New => menu = roles(menu, self.role, |this, _, r, _| this.role = r, cx),
            Of::Team => {
                let team = team?;
                if team.role == TeamRole::Admin {
                    let name = team.name.clone();
                    menu = menu
                        .entry(item(tr!("cloud-team-rename"), IconName::Pencil).on_click(cx.listener(move |this, _, _, cx| {
                            this.f_name.update(cx, |f, cx| f.set_value(&name, cx));
                            this.ask(Asked::Name, cx);
                        })))
                        .entry(MenuSeparator);
                }
                menu = menu.entry(item(tr!("cloud-team-leave"), IconName::LogOut).on_click(cx.listener(|this, _, _, cx| this.ask(Asked::Leave, cx))));
                if team.role == TeamRole::Admin {
                    menu = menu.entry(item(tr!("cloud-team-dissolve"), IconName::Trash2).danger(true).on_click(cx.listener(|this, _, _, cx| this.ask(Asked::Dissolve, cx))));
                }
            }
            Of::Person(id) => {
                let (team, id) = (team?, *id);
                let p = team.people.iter().find(|p| p.account == id)?;
                let admin = team.role == TeamRole::Admin;
                if admin {
                    menu = roles(
                        menu,
                        p.role,
                        |this, of, r, cx| {
                            if let (Of::Person(who), Some(id)) = (of, this.team().map(|t| t.id)) {
                                let who = *who;
                                this.act(move |a| async move { a.set_team_role(id, who, r).await }, |_, (), _| {}, cx);
                            }
                        },
                        cx,
                    );
                }
                if self.me(cx) != Some(id) {
                    if admin {
                        menu = menu.entry(MenuSeparator);
                    }
                    let name = called(p.name.as_deref(), p.email.as_deref());
                    menu = menu.entry(item(tr!("cloud-share-check", name = name.as_str()), IconName::ShieldCheck).on_click(cx.listener(move |this, _, _, cx| this.ask(Asked::Code(id), cx))));
                    if admin {
                        menu = menu.entry(item(tr!("cloud-team-remove"), IconName::X).danger(true).on_click(cx.listener(move |this, _, _, cx| this.ask(Asked::Remove(id), cx))));
                    }
                }
            }
            Of::Invite(id) => {
                let (team, id) = (team?, *id);
                let p = team.pending.iter().find(|p| p.id == id)?;
                let of = team.id;
                if let Some(link) = p.link.clone().filter(|_| !p.accepted) {
                    menu = menu.entry(item(tr!("cloud-share-link-again"), IconName::Link).on_click(cx.listener(move |this, _, _, cx| {
                        this.close_menu(cx);
                        this.copy(link.clone(), cx);
                    })));
                }
                menu = menu.entry(item(tr!("cloud-share-withdraw"), IconName::X).danger(true).on_click(cx.listener(move |this, _, _, cx| {
                    this.close_menu(cx);
                    this.act(move |a| async move { a.withdraw_team_invite(of, id).await }, |_, (), _| {}, cx);
                })));
            }
            Of::Notebook(id) => {
                let (team, id) = (team?, *id);
                let nb = team.notebooks.iter().find(|n| n.id == id)?;
                for (a, icon) in [(Access::Team, IconName::Users), (Access::TeamRead, IconName::Eye), (Access::Listed, IconName::Lock)] {
                    let people = nb.people.clone();
                    menu = menu.entry(item(access_text(a), icon).checked(nb.access == a).on_click(cx.listener(move |this, _, _, cx| {
                        this.close_menu(cx);
                        let mut people = people.clone();
                        if a == Access::Listed {
                            this.people_of = Some(id);
                            // Who says so stays in.
                            if let Some(me) = this.me(cx).filter(|me| !people.iter().any(|(who, _)| who == me)) {
                                people.push((me, Role::Editor));
                            }
                        }
                        this.set_access(id, a, people, cx);
                    })));
                }
                menu = menu.entry(MenuSeparator).entry(item(tr!("cloud-team-pick-people"), IconName::User).on_click(cx.listener(move |this, _, _, cx| {
                    this.close_menu(cx);
                    this.people_of = (this.people_of != Some(id)).then_some(id);
                })));
                let to: Vec<_> = team.people.iter().filter(|p| nb.access != Access::Listed || nb.people.iter().any(|(a, _)| *a == p.account)).map(|p| (p.account, called(p.name.as_deref(), p.email.as_deref()))).collect();
                if !to.is_empty() {
                    menu = menu.entry(MenuSeparator);
                }
                for (who, name) in to.into_iter().take(8) {
                    menu = menu.entry(item(tr!("cloud-team-give", who = name.as_str()), IconName::BookOpen).on_click(cx.listener(move |this, _, _, cx| this.ask(Asked::Give(id, who), cx))));
                }
            }
            Of::In(nb, who) => {
                let (team, nb, who) = (team?, *nb, *who);
                let n = team.notebooks.iter().find(|n| n.id == nb)?;
                let p = team.people.iter().find(|p| p.account == who)?;
                let now = n.people.iter().find(|(a, _)| *a == who).map(|(_, r)| *r);
                let none = if n.access == Access::Listed { (tr!("cloud-team-in-none"), IconName::Lock) } else { (tr!("cloud-team-in-role"), IconName::Users) };
                let mut all = vec![(None, none), (Some(Role::Reader), (tr!("cloud-team-reader"), IconName::Eye))];
                if p.role != TeamRole::Reader {
                    all.insert(1, (Some(Role::Editor), (tr!("cloud-team-editor"), IconName::Pencil)));
                }
                for (r, (text, icon)) in all {
                    let (access, people) = (n.access, with_role(&n.people, who, r));
                    menu = menu.entry(item(text, icon).checked(now == r).on_click(cx.listener(move |this, _, _, cx| {
                        this.close_menu(cx);
                        this.set_access(nb, access, people.clone(), cx);
                    })));
                }
            }
            Of::Bring => {
                for n in &self.state.ready()?.mine {
                    let id = n.id;
                    menu = menu.entry(item(name_of(n), if n.own_password { IconName::Lock } else { IconName::BookOpen }).on_click(cx.listener(move |this, _, _, cx| this.ask(Asked::Bring(id), cx))));
                }
            }
        }
        let me = cx.entity();
        floating_presence(at, menu, &self.menu_presence, move |_, cx| me.update(cx, |this, cx| this.close_menu(cx)), cx)
    }

    fn pick(&self, id: String, text: String, of: Of, cx: &mut Context<Self>) -> Button {
        Button::new(SharedString::from(id), text)
            .ghost()
            .sm()
            .trailing_icon(IconName::ChevronDown)
            .disabled(self.busy)
            .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| this.open_menu(of.clone(), e.position(), cx)))
    }

    /// A row that asks: what would happen, and yes or no.
    fn question(&self, title: String, sub: String, go: String, danger: bool, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let d = div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(t.space_3)
            .px(t.space_4)
            .py(t.space_3)
            .rounded(t.radius_lg)
            .bg(if danger { t.danger_soft } else { t.surface_sunken })
            .child(
                div()
                    .flex_1()
                    .min_w(px(180.))
                    .child(div().font_weight(FontWeight::MEDIUM).text_color(t.text_strong).child(title.clone()))
                    .child(div().text_size(t.text_sm).text_color(t.text_muted).child(sub))
                    .children(self.error.clone().map(|e| error_line(e, t))),
            )
            .child(self.answers(go, danger, true, t, cx));
        fade_in(d, SharedString::from(format!("cteam-ask-{title}")), t).into_any_element()
    }

    fn answers(&self, go: String, danger: bool, ok: bool, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .flex_none()
            .gap(t.space_2)
            .child(Button::new("cteam-no", tr!("common-cancel")).sm().disabled(self.busy).on_click(cx.listener(|this, _, _, cx| this.cancel(cx))))
            .child(Button::new("cteam-yes", go).sm().map(|b| if danger { b.danger() } else { b.primary() }).busy(self.busy).disabled(self.busy || !ok).on_click(cx.listener(|this, _, _, cx| {
                if this.making { this.name_done(cx) } else { this.answer(cx) }
            })))
            .into_any_element()
    }

    fn row(face: AnyElement, name: String, under: String, control: AnyElement, t: &Tokens) -> AnyElement {
        div()
            .flex()
            .items_center()
            .gap(t.space_3)
            .px(t.space_4)
            .py(t.space_2_5)
            .child(face)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().font_weight(FontWeight::MEDIUM).text_color(t.text_strong).child(name))
                    .child(div().truncate().text_size(t.text_sm).text_color(t.text_muted).child(under)),
            )
            .child(div().flex_none().child(control))
            .into_any_element()
    }

    /// The icon and the name, to write them.
    fn name_row(&self, go: String, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let ok = !self.f_name.read(cx).value().trim().is_empty();
        let d = div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(t.space_2)
            .px(t.space_4)
            .py(t.space_3)
            .child(self.icon_button("cteam-icon", &self.icon, t, cx))
            .child(div().flex_1().min_w(px(160.)).child(self.f_name.clone()))
            .child(self.answers(go, false, ok, t, cx))
            .children(self.error.clone().map(|e| div().w_full().child(error_line(e, t))));
        fade_in(d, "cteam-name-row", t).into_any_element()
    }

    fn icon_button(&self, id: &'static str, icon: &str, _: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        IconButton::new(id, icon_for(icon)).filled()
            .tooltip(tr!("cloud-team-icon"))
            .on_click(cx.listener(|this, e: &ClickEvent, _, cx| {
                if !this.making && this.asking != Some(Asked::Name) && let Some(i) = this.team().map(|t| t.icon.clone()) {
                    this.icon = i;
                }
                this.open_menu(Of::Icon, e.position(), cx)
            }))
            .into_any_element()
    }

    fn invitations(&self, s: &Seen, t: &Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        if s.invited.is_empty() {
            return None;
        }
        let mut g = SettingsGroup::new();
        for i in &s.invited {
            let who = person(&i.from);
            let control = if i.waiting {
                div().text_size(t.text_sm).text_color(t.text_muted).child(tr!("cloud-share-waiting", who = who.as_str())).into_any_element()
            } else {
                let (yes, no) = (i.clone(), i.clone());
                div()
                    .flex()
                    .gap(t.space_2)
                    .child(Button::new(SharedString::from(format!("cteam-no-{}", i.id)), tr!("cloud-share-decline")).sm().ghost().disabled(self.busy).on_click(cx.listener(move |this, _, _, cx| {
                        let i = no.clone();
                        this.act(move |a| async move { a.decline_team(&i).await }, |_, (), _| {}, cx);
                    })))
                    .child(Button::new(SharedString::from(format!("cteam-yes-{}", i.id)), tr!("cloud-share-accept")).sm().primary().disabled(self.busy).on_click(cx.listener(move |this, _, _, cx| {
                        let i = yes.clone();
                        this.act(move |a| async move { a.accept_team(&i).await }, |_, (), _| {}, cx);
                    })))
                    .into_any_element()
            };
            let under = format!("{} · {} · {}", i.from, role_text(i.role), tr!("cloud-share-people", count = i.members as i64));
            g = g.row(Self::row(tile(icon_for(&i.icon), t), tr!("cloud-team-invited", who = who.as_str(), name = i.name.as_str()), under, control, t));
        }
        Some(SettingsSection::new(tr!("cloud-team-invitations")).child(g).into_any_element())
    }

    /// Without a team: what one is, and how to make it or come into one.
    fn none(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        if self.making {
            return SettingsSection::new(tr!("cloud-team-create")).child(SettingsGroup::new().row(self.name_row(tr!("cloud-team-create-go"), t, cx))).into_any_element();
        }
        let ok = read_team_link(self.f_link.read(cx).value()).is_some();
        div()
            .flex()
            .flex_col()
            .gap(t.space_6)
            .child(EmptyState::new(IconName::Users, tr!("cloud-team-none")).description(tr!("cloud-team-none-sub")).action(Button::new("cteam-make", tr!("cloud-team-create")).primary().on_click(cx.listener(|this, _, _, cx| this.make(cx)))))
            .child(
                SettingsSection::new(tr!("cloud-share-paste")).child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.space_2)
                        .child(div().flex_1().min_w_0().child(self.f_link.clone()))
                        .child(Button::new("cteam-join", tr!("cloud-team-join")).disabled(!ok || self.busy).busy(self.busy).on_click(cx.listener(|this, _, _, cx| this.open_link(cx)))),
                ),
            )
            .children(self.error.clone().map(|e| error_line(e, t)))
            .into_any_element()
    }

    fn make(&mut self, cx: &mut Context<Self>) {
        self.asking = None;
        self.making = true;
        self.error = None;
        self.f_name.update(cx, |f, cx| f.clear(cx));
        self.focus = Some(self.f_name.clone());
        cx.notify();
    }

    fn head(&self, team: &Team, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let admin = team.role == TeamRole::Admin;
        let first = match &self.asking {
            Some(Asked::Name) => self.name_row(tr!("common-save"), t, cx),
            Some(Asked::Leave) => self.question(tr!("cloud-team-leave-title", name = team.name.as_str()), tr!("cloud-team-leave-sub"), tr!("cloud-team-leave-go"), true, t, cx),
            Some(Asked::Dissolve) => self.question(tr!("cloud-team-dissolve-title", name = team.name.as_str()), tr!("cloud-team-dissolve-sub"), tr!("cloud-team-dissolve-go"), true, t, cx),
            _ => {
                let face = if admin { self.icon_button("cteam-face", &team.icon, t, cx) } else { tile(icon_for(&team.icon), t) };
                let facts = format!("{} · {}", tr!("cloud-share-people", count = team.people.len() as i64), match team.seats {
                    Some(n) => tr!("cloud-team-seats", count = team.editors as i64, of = n as i64),
                    None => tr!("cloud-team-editors", count = team.editors as i64),
                });
                let more = IconButton::new("cteam-more", IconName::Ellipsis).tooltip(tr!("shell-chrome-more-options")).on_click(cx.listener(|this, e: &ClickEvent, _, cx| this.open_menu(Of::Team, e.position(), cx)));
                Self::row(face, team.name.clone(), facts, more.into_any_element(), t)
            }
        };
        let mut g = SettingsGroup::new().row(first);
        let used = space_label(team.used_bytes);
        let mut space = SettingsRow::new(tr!("cloud-team-space"));
        space = if team.payer.is_none() && team.quota_bytes == 0 && team.per_person > 0 {
            space.description(tr!("cloud-team-unpaid"))
        } else if team.quota_bytes > 0 {
            let f = (team.used_bytes as f64 / team.quota_bytes as f64).min(1.) as f32;
            let tone = if f >= 1. { Tone::Danger } else if f >= 0.8 { Tone::Warning } else { Tone::Accent };
            let of = tr!("cloud-set-space-of", used = used.as_str(), total = space_label(team.quota_bytes).as_str());
            space
                .description(format!("{of} · {}", tr!("cloud-team-each", size = space_label(team.per_person).as_str())))
                .below(ProgressBar::new(f).tone(tone).animated("cteam-space"))
        } else {
            space.description(used)
        };
        g = g.row(space);
        SettingsSection::new(tr!("cloud-team-page")).child(g).into_any_element()
    }

    fn people(&self, team: &Team, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let (admin, me) = (team.role == TeamRole::Admin, self.me(cx));
        let mut col = div().w_full().flex().flex_col().gap(t.space_3);
        if admin {
            let ok = looks_like_mail(self.f_mail.read(cx).value());
            let (icon, text) = if self.copied { (IconName::Check, tr!("cloud-share-link-copied")) } else { (IconName::Link, tr!("cloud-share-link")) };
            col = col.child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(t.space_2)
                    .child(div().flex_1().min_w(px(200.)).child(self.f_mail.clone()))
                    .child(self.pick("cteam-role".into(), role_text(self.role), Of::New, cx))
                    .child(Button::new("cteam-invite", tr!("cloud-share-invite")).primary().disabled(!ok || self.busy).on_click(cx.listener(|this, _, _, cx| this.invite(cx))))
                    .child(Button::new("cteam-copy", text).outline().icon(icon).disabled(self.busy).on_click(cx.listener(|this, _, _, cx| this.copy_new_link(cx)))),
            );
        }
        let mut g = SettingsGroup::new();
        for (i, p) in team.people.iter().enumerate() {
            g = g.row(self.person_row(team, i, p, admin, me, t, cx));
        }
        for p in &team.pending {
            let control = self.pick(format!("cteam-i-{}", p.id), role_text(p.role), Of::Invite(p.id), cx).into_any_element();
            let under = if p.accepted { tr!("cloud-share-accepted") } else if p.email.is_none() { tr!("cloud-share-once") } else { tr!("cloud-share-sent") };
            let icon = if p.email.is_some() { IconName::Mail } else { IconName::Link };
            g = g.row(Self::row(tile(icon, t), p.email.clone().unwrap_or_else(|| tr!("cloud-share-link-sent")), under, control, t));
        }
        SettingsSection::new(tr!("cloud-team-people")).child(col.child(g)).into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn person_row(&self, team: &Team, i: usize, p: &TeamPerson, admin: bool, me: Option<Uuid>, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let name = email_name(p.email.as_deref());
        match &self.asking {
            Some(Asked::Remove(id)) if *id == p.account => {
                return self.question(tr!("cloud-team-remove-title", name = name.as_str()), tr!("cloud-team-remove-sub"), tr!("common-remove"), true, t, cx);
            }
            Some(Asked::Code(id)) if *id == p.account => {
                let d = div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(t.space_2)
                    .px(t.space_4)
                    .py(t.space_3)
                    .child(div().font_weight(FontWeight::MEDIUM).text_color(t.text_strong).child(tr!("cloud-share-check-title", name = name.as_str())))
                    .child(div().p(t.space_2).rounded(t.radius_md).bg(t.surface_sunken).child(code(&p.fingerprint, t)))
                    .child(div().text_size(t.text_sm).text_color(t.text_muted).child(tr!("cloud-share-check-sub")))
                    .child(div().flex().justify_end().child(Button::new("cteam-seen", tr!("common-done")).sm().on_click(cx.listener(|this, _, _, cx| this.cancel(cx)))));
                return fade_in(d, SharedString::from(format!("cteam-code-{id}")), t).into_any_element();
            }
            _ => {}
        }
        let mine = me == Some(p.account);
        let face = Avatar::new(name.clone()).color(person_color(i, t)).into_any_element();
        let control = if admin || !mine {
            self.pick(format!("cteam-p-{}", p.account), role_text(p.role), Of::Person(p.account), cx).into_any_element()
        } else {
            div().px(t.space_2).text_size(t.text_sm).text_color(t.text_muted).child(role_text(p.role)).into_any_element()
        };
        let mut under = p.email.clone().unwrap_or_default();
        if team.payer == Some(p.account) {
            under = format!("{under} · {}", tr!("cloud-team-pays"));
        }
        Self::row(face, if mine { tr!("cloud-share-you", name = name.as_str()) } else { name }, under, control, t)
    }

    fn notebooks(&self, team: &Team, s: &Seen, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let mut g = SettingsGroup::new();
        for n in &team.notebooks {
            g = g.row(self.notebook_row(team, n, t, cx));
            if self.people_of == Some(n.id) && team.role == TeamRole::Admin {
                for (i, p) in team.people.iter().enumerate() {
                    let own = n.people.iter().find(|(a, _)| *a == p.account).map(|(_, r)| *r);
                    let text = match own {
                        Some(Role::Reader) => tr!("cloud-team-reader"),
                        Some(_) => tr!("cloud-team-editor"),
                        None if n.access == Access::Listed => tr!("cloud-team-in-none"),
                        None => tr!("cloud-team-in-role"),
                    };
                    let name = called(p.name.as_deref(), p.email.as_deref());
                    let control = self.pick(format!("cteam-in-{}-{}", n.id, p.account), text, Of::In(n.id, p.account), cx);
                    let row = div()
                        .flex()
                        .items_center()
                        .gap(t.space_3)
                        .pl(t.space_8)
                        .pr(t.space_4)
                        .py(t.space_1_5)
                        .child(Avatar::new(name.clone()).size(ControlSize::Sm).color(person_color(i, t)))
                        .child(div().flex_1().min_w_0().truncate().child(name))
                        .child(control);
                    g = g.row(fade_in(row, SharedString::from(format!("cteam-inrow-{}-{}", n.id, p.account)), t));
                }
            }
        }
        if let Some(Asked::Bring(id)) = &self.asking {
            let name = s.mine.iter().find(|n| n.id == *id).map(name_of).unwrap_or_default();
            g = g.row(self.question(tr!("cloud-team-bring-title", name = name.as_str(), team = team.name.as_str()), tr!("cloud-team-bring-sub"), tr!("cloud-team-bring-go"), false, t, cx));
        } else if team.role != TeamRole::Reader && !s.mine.is_empty() {
            g = g.row(div().px(t.space_2).py(t.space_1_5).flex().child(
                Button::new("cteam-bring", tr!("cloud-team-bring")).ghost().sm().icon(IconName::Plus).disabled(self.busy).on_click(cx.listener(|this, e: &ClickEvent, _, cx| this.open_menu(Of::Bring, e.position(), cx))),
            ));
        } else if team.notebooks.is_empty() {
            g = g.row(div().px(t.space_4).py(t.space_3).text_color(t.text_muted).child(tr!("cloud-team-no-notebooks")));
        }
        SettingsSection::new(tr!("cloud-team-notebooks")).child(g).into_any_element()
    }

    fn notebook_row(&self, team: &Team, n: &TeamNotebook, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let name = n.name.clone().unwrap_or_else(|| tr!("cloud-set-list-unnamed"));
        match &self.asking {
            Some(Asked::Give(id, to)) if *id == n.id => {
                let who = team.people.iter().find(|p| p.account == *to).map_or_else(|| tr!("cloud-share-somebody"), |p| called(p.name.as_deref(), p.email.as_deref()));
                return self.question(tr!("cloud-team-give-title", name = name.as_str(), who = who.as_str()), tr!("cloud-team-give-sub"), tr!("cloud-team-give-go"), false, t, cx);
            }
            Some(Asked::Password(id)) if *id == n.id => return self.password_row(&name, t, cx),
            _ => {}
        }
        let mut under = format!("{} · {}", access_text(n.access), space_label(n.bytes));
        if n.waiting {
            under = tr!("cloud-team-nb-waiting");
        }
        let id = n.id;
        let control = if n.needs_password {
            Button::new(SharedString::from(format!("cteam-pw-{id}")), tr!("cloud-team-choose-password")).sm().icon(IconName::Lock).on_click(cx.listener(move |this, _, _, cx| this.ask(Asked::Password(id), cx))).into_any_element()
        } else if team.role == TeamRole::Admin {
            IconButton::new(SharedString::from(format!("cteam-nb-{id}")), IconName::Ellipsis)
                .sm()
                .tooltip(tr!("cloud-team-who"))
                .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| this.open_menu(Of::Notebook(id), e.position(), cx)))
                .into_any_element()
        } else {
            div().into_any_element()
        };
        let control = div().flex().items_center().gap(t.space_1).children(self.open_button(n, cx)).child(control).into_any_element();
        Self::row(tile(if n.own_password { IconName::Lock } else { IconName::BookOpen }, t), name, under, control, t)
    }

    /// «Abrir» the one that is on this computer, or «Traer», which goes on in «Libretas».
    fn open_button(&self, n: &TeamNotebook, cx: &mut Context<Self>) -> Option<Button> {
        let key = SharedString::from(format!("cteam-open-{}", n.id));
        if let Some((_, info)) = self.here.iter().find(|(id, _)| *id == n.id) {
            let id = info.id.clone();
            if self.app.upgrade().is_some_and(|a| a.read(cx).notebook_id.as_ref() == Some(&id)) {
                return None;
            }
            return Some(Button::new(key, tr!("common-open")).ghost().sm().on_click(cx.listener(move |this, _, _, cx| {
                let (app, id) = (this.app.clone(), id.clone());
                cx.defer(move |cx| {
                    app.update(cx, |a, cx| a.switch_notebook(&id, cx)).ok();
                });
            })));
        }
        let nb = self.state.ready()?.all.iter().find(|x| x.id == n.id)?.clone();
        Some(Button::new(key, tr!("shell-notebooks-bring")).ghost().sm().on_click(cx.listener(move |this, _, _, cx| {
            let (app, nb) = (this.app.clone(), nb.clone());
            cx.defer(move |cx| {
                app.update(cx, |a, cx| a.add_cloud_notebook(nb, cx)).ok();
            });
        })))
    }

    fn password_row(&self, name: &str, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let (pw, rep) = (self.f_pw.read(cx).value().to_string(), self.f_rep.read(cx).value().to_string());
        let s = strength(&pw);
        let d = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(t.space_2)
            .px(t.space_4)
            .py(t.space_3)
            .child(div().font_weight(FontWeight::MEDIUM).text_color(t.text_strong).child(tr!("cloud-team-password-title", name = name)))
            .child(self.f_pw.clone())
            .child(StrengthMeter::new("cteam-meter", s.level(), s.label()))
            .child(self.f_rep.clone())
            .child(div().text_size(t.text_sm).text_color(t.text_muted).child(tr!("cloud-team-password-sub")))
            .children(self.error.clone().map(|e| error_line(e, t)))
            .child(div().flex().justify_end().child(self.answers(tr!("common-save"), false, requirements(&pw, &rep).ok(), t, cx)));
        fade_in(d, "cteam-password", t).into_any_element()
    }

    fn activity(&self, s: &Seen, team: &Team, t: &Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        let all = &s.events.iter().find(|(id, _)| *id == team.id)?.1;
        if all.is_empty() {
            return None;
        }
        let mut g = SettingsGroup::new();
        for (i, e) in all.iter().enumerate().take(if self.all_events { usize::MAX } else { EVENTS }) {
            let who = email_name(e.who.as_deref());
            let color = team.people.iter().position(|p| p.email.is_some() && p.email == e.who).map_or(t.text_faint, |i| person_color(i, t));
            let when = div().flex_none().text_size(t.text_sm).text_color(t.text_muted).child(super::account_dialog::day(e.at_ms));
            // On a phone the day goes under what happened: side by side it takes half of the row.
            let (under, beside) = if t.phone.is_some() { (Some(when), None) } else { (None, Some(when)) };
            let row = div()
                .flex()
                .items_center()
                .gap(t.space_3)
                .px(t.space_4)
                .py(t.space_2)
                .child(Avatar::new(who).size(ControlSize::Sm).color(color))
                .child(div().flex_1().min_w_0().child(event_text(e)).children(under))
                .children(beside);
            g = g.row(fade_in(row, SharedString::from(format!("cteam-ev-{i}")), t));
        }
        if all.len() > EVENTS && !self.all_events {
            g = g.row(div().px(t.space_2).py(t.space_1_5).flex().child(Button::new("cteam-all", tr!("cloud-team-all-events")).ghost().sm().on_click(cx.listener(|this, _, _, cx| {
                this.all_events = true;
                cx.notify();
            }))));
        }
        Some(SettingsSection::new(tr!("cloud-team-activity")).child(g).into_any_element())
    }

    /// With more than one: which.
    fn chooser(&self, s: &Seen, t: &Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        (s.teams.len() > 1).then(|| {
            s.teams
                .iter()
                .enumerate()
                .fold(div().flex().flex_wrap().gap(t.space_2), |d, (i, team)| {
                    let b = Button::new(("cteam-tab", i), team.name.clone()).icon(icon_for(&team.icon)).sm();
                    d.child(if i == self.at { b.primary() } else { b.outline() }.on_click(cx.listener(move |this, _, _, cx| {
                        this.cancel(cx);
                        this.at = i;
                        this.people_of = None;
                        this.all_events = false;
                    })))
                })
                .into_any_element()
        })
    }
}

fn icon_name(key: &str) -> String {
    match key {
        "rocket" => tr!("cloud-team-icon-rocket"),
        "star" => tr!("cloud-team-icon-star"),
        "folder" => tr!("cloud-team-icon-folder"),
        "zap" => tr!("cloud-team-icon-zap"),
        "house" => tr!("cloud-team-icon-house"),
        "book-open" => tr!("cloud-team-icon-book"),
        "feather" => tr!("cloud-team-icon-feather"),
        "target" => tr!("cloud-team-icon-target"),
        "layers" => tr!("cloud-team-icon-layers"),
        _ => tr!("cloud-team-icon-leaf"),
    }
}

fn event_text(e: &TeamEvent) -> String {
    let (who, whom) = (email_name(e.who.as_deref()), email_name(e.whom.as_deref()));
    let (who, whom) = (who.as_str(), whom.as_str());
    let nb = e.notebook_name.clone().unwrap_or_else(|| tr!("cloud-set-list-unnamed"));
    let nb = nb.as_str();
    match e.what {
        TeamDid::Created => tr!("cloud-team-ev-created", who = who),
        TeamDid::Renamed => tr!("cloud-team-ev-renamed", who = who),
        TeamDid::Came => tr!("cloud-team-ev-came", who = if e.whom.is_some() { whom } else { who }),
        TeamDid::Left => tr!("cloud-team-ev-left", who = who),
        TeamDid::Removed => tr!("cloud-team-ev-removed", who = who, whom = whom),
        TeamDid::Role => tr!("cloud-team-ev-role", who = who, whom = whom, role = e.role.map(role_text).unwrap_or_default().as_str()),
        TeamDid::Moved => tr!("cloud-team-ev-moved", who = who, name = nb),
        TeamDid::Given => tr!("cloud-team-ev-given", who = who, whom = whom, name = nb),
        TeamDid::Access => tr!("cloud-team-ev-access", who = who, name = nb),
        TeamDid::Shared => tr!("cloud-team-ev-shared", who = who, whom = whom, name = nb),
        TeamDid::Unshared => tr!("cloud-team-ev-unshared", who = who, whom = whom, name = nb),
        TeamDid::Deleted => tr!("cloud-team-ev-deleted", who = who, name = nb),
    }
}

impl Render for TeamPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(f) = self.focus.take() {
            // After the menu that asked has let go of the keys.
            window.defer(cx, move |window, cx| f.update(cx, |f, cx| f.focus(window, cx)));
        }
        let t = tokens(cx).clone();
        let col = div().w_full().flex().flex_col().gap(t.space_6);
        let body = match &self.state {
            Load::Waiting => col.child(div().flex().items_center().justify_center().h(px(160.)).child(Icon::new(IconName::LoaderCircle).size(t.icon_md).color(t.text_muted).spin(true))),
            Load::Failed(e) => col.child(
                EmptyState::new(IconName::CircleAlert, e.clone())
                    .action(Button::new("cteam-retry", tr!("common-retry")).icon(IconName::RefreshCw).on_click(cx.listener(|this, _, _, cx| this.load(cx)))),
            ),
            Load::Ready(s) => {
                let col = col.children(self.invitations(s, &t, cx)).children(self.chooser(s, &t, cx));
                match s.teams.get(self.at) {
                    None => col.child(self.none(&t, cx)),
                    Some(team) => {
                        // In the row that asks, if one does.
                        let error = self.error.clone().filter(|_| self.asking.is_none()).map(|e| error_line(e, &t));
                        col.child(self.head(team, &t, cx)).children(error).child(self.people(team, &t, cx)).child(self.notebooks(team, s, &t, cx)).children(self.activity(s, team, &t, cx))
                    }
                }
            }
        };
        let menu = self.render_menu(&t, cx);
        div().w_full().child(fade_in(body, "cteam-body", &t)).children(menu)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_role_of_ones_own_in_a_notebook_replaces_the_one_before() {
        let (a, b) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let people = with_role(&[], a, Some(Role::Editor));
        let people = with_role(&people, b, Some(Role::Reader));
        let people = with_role(&people, a, Some(Role::Reader));
        assert_eq!(people, vec![(b, Role::Reader), (a, Role::Reader)]);
        assert_eq!(with_role(&people, b, None), vec![(a, Role::Reader)]);
    }
}
