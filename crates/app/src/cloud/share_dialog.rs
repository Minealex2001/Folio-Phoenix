//! «Compartir», in the right panel, and the invitations to this account (C7; mockups `crates/ui/mockup/compartir/` and
//! `sin-ventanas/`). What cannot be undone is asked in the row it is about.

use folio_cloud_proto::Uuid;
use folio_cloud_proto::wire::Role;
use folio_i18n::tr;
use folio_sync::{AccountError, Invitation, SharedWith, Sharing};
use folio_ui::forms::{SettingsGroup, StrengthMeter};
use folio_ui::motion::{Presence, fade_in};
use folio_ui::overlays::{Dialog, Menu, MenuItem, MenuSeparator, floating_presence};
use folio_ui::prelude::*;
use folio_ui::primitives::{Avatar, Button, Switch};
use folio_ui::surfaces::EmptyState;
use folio_ui::{Tokens, tokens};
use gpui::prelude::*;
use gpui::{AnyElement, App, ClickEvent, ClipboardItem, Context, Entity, EventEmitter, FocusHandle, FontWeight, Hsla, Pixels, Point, Render, SharedString, Subscription, Task, WeakEntity, Window, div, px};
use web_time::Duration;
use zeroize::Zeroizing;

use super::notebooks_dialog::{Load, tile};
use super::share::person;
use super::sync_dialog::{error_line, error_text, label, modal, space_label};
use super::Cloud;
use crate::app::FolioApp;
use crate::field::{FieldEvent, TextField};
use crate::strength::{requirements, strength};

/// The colour of the person in this place of the list: in the dialog, the faces above and the cursors.
pub(crate) fn person_color(i: usize, t: &Tokens) -> Hsla {
    let all = [t.violet, t.info, t.warning, t.accent, t.danger];
    all[i % all.len()]
}

/// `a1b2 c3d4 …`: easier to follow with a finger, or to say.
fn in_fours(s: &str) -> String {
    let c: Vec<char> = s.chars().collect();
    c.chunks(4).map(|c| c.iter().collect::<String>()).collect::<Vec<_>>().join(" ")
}

/// A code to compare by eye, or aloud.
pub(super) fn code(fingerprint: &str, t: &Tokens) -> AnyElement {
    div().font_family(t.mono.clone()).text_size(t.text_sm).text_color(t.text_strong).child(in_fours(fingerprint)).into_any_element()
}

fn role_text(r: Role) -> String {
    match r {
        Role::Owner => tr!("cloud-share-owner"),
        Role::Editor => tr!("cloud-share-edit"),
        Role::Reader => tr!("cloud-share-read"),
    }
}

pub(super) fn looks_like_mail(s: &str) -> bool {
    let s = s.trim();
    s.split_once('@').is_some_and(|(a, b)| !a.is_empty() && b.contains('.') && !b.starts_with('.') && !b.ends_with('.')) && !s.contains(char::is_whitespace)
}

/// What a menu is of.
#[derive(Clone, PartialEq, Eq)]
enum Of {
    /// The role of who is to be invited.
    New,
    Person(Uuid),
    Invite(Uuid),
}

/// What a row asks before doing it, or shows.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Asked {
    /// The code of this person, to compare.
    Code,
    Remove,
    /// Make them the owner.
    Give,
    Leave,
}

pub struct SharePanel {
    app: WeakEntity<FolioApp>,
    cloud: Entity<Cloud>,
    pub(super) nb: Uuid,
    name: String,
    state: Load<Sharing>,
    /// The team it is of: its name, and who is in it. The rest come from outside.
    team: Option<(String, Vec<Uuid>)>,
    /// People may show their calendars here (`None`: not read yet).
    joint: Option<bool>,
    joint_task: Option<Task<()>>,
    /// Its editors may publish pages (`None`: not read yet, or the server does not know of it).
    publish: Option<bool>,
    f_mail: Entity<TextField>,
    role: Role,
    /// The row that asks: this person's, or the one at the foot (`Asked::Leave`).
    asking: Option<(Uuid, Asked)>,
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

impl SharePanel {
    pub fn new(app: WeakEntity<FolioApp>, cloud: Entity<Cloud>, nb: Uuid, name: String, cx: &mut Context<Self>) -> Self {
        let f_mail = cx.new(|cx| TextField::plain("cshare-mail", &tr!("cloud-share-mail"), cx).icon(IconName::Mail).max_chars(254));
        let subs = vec![
            cx.subscribe(&f_mail, |this, _, ev: &FieldEvent, cx| match ev {
                FieldEvent::Submit => this.invite(cx),
                FieldEvent::Escape => {}
                FieldEvent::Changed => {
                    this.error = None;
                    cx.notify();
                }
            }),
        ];
        let mut me = Self {
            app,
            cloud,
            nb,
            name,
            state: Load::Waiting,
            team: None,
            joint: None,
            joint_task: None,
            publish: None,
            f_mail,
            role: Role::Editor,
            asking: None,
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
        let nb = self.nb;
        let t = self.cloud.update(cx, |c, cx| {
            c.with_account(
                move |a| async move {
                    let s = a.sharing(nb, None).await?;
                    let team = match s.team {
                        Some(id) => a.teams().await?.into_iter().find(|t| t.id == id).map(|t| (t.name, t.people.into_iter().map(|p| p.account).collect())),
                        None => None,
                    };
                    let publish = if s.owned { a.pages().await.ok().map(|p| p.editors.contains(&nb)) } else { None };
                    Ok((s, team, publish))
                },
                cx,
            )
        });
        self.load_task = Some(cx.spawn(async move |this, cx| {
            let r = t.await;
            this.update(cx, |this, cx| {
                match r {
                    Ok((s, team, publish)) => {
                        this.publish = publish;
                        this.state = Load::Ready(s);
                        this.team = team;
                        this.set_joint(None, cx);
                    }
                    Err(e) => {
                        crate::diag::info("cloud: could not read who is in the notebook", &[("error", crate::diag::err(&e))]);
                        // What is on screen is better than nothing.
                        if this.state.ready().is_none() {
                            this.state = Load::Failed(error_text(&e));
                        }
                    }
                }
                cx.notify();
            })
            .ok();
        }));
    }

    fn ask(&mut self, who: Uuid, what: Asked, cx: &mut Context<Self>) {
        self.asking = Some((who, what));
        self.error = None;
        cx.notify();
    }

    /// Do it, read again who is in, and say if it failed.
    fn act<T: Send + 'static, F: Future<Output = anyhow::Result<T>> + Send + 'static>(
        &mut self,
        f: impl FnOnce(std::sync::Arc<folio_sync::Account>) -> F,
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
                        crate::diag::warn("cloud: sharing failed", &[("error", crate::diag::err(&e))]);
                        this.error = Some(error_text(&e).into());
                    }
                }
                this.load(cx);
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn invite(&mut self, cx: &mut Context<Self>) {
        let mail = self.f_mail.read(cx).value().trim().to_string();
        if !looks_like_mail(&mail) {
            return;
        }
        let (nb, name, role) = (self.nb, self.name.clone(), self.role);
        self.act(
            move |a| async move { a.invite(nb, &name, Some(&mail), role).await },
            |this, _, cx| {
                this.f_mail.update(cx, |f, cx| f.clear(cx));
            },
            cx,
        );
    }

    /// A new link each time: one is for one person.
    fn copy_new_link(&mut self, cx: &mut Context<Self>) {
        let (nb, name, role) = (self.nb, self.name.clone(), self.role);
        self.act(move |a| async move { a.invite(nb, &name, None, role).await }, |this, link, cx| this.copy(link, cx), cx);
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

    fn set_joint(&mut self, set: Option<bool>, cx: &mut Context<Self>) {
        let app = self.app.clone();
        self.joint_task = Some(cx.spawn(async move |this, cx| {
            let Ok(t) = app.update(cx, |a, cx| a.cloud_joint(set, cx)) else { return };
            let r = t.await;
            this.update(cx, |this, cx| {
                match r {
                    Ok(on) => this.joint = Some(on),
                    Err(e) => {
                        crate::diag::warn("cloud: the joint calendar could not be changed", &[("error", crate::diag::err(&e))]);
                        this.joint = this.joint.map(|j| if set.is_some() { !j } else { j });
                    }
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn in_team(&self, who: Uuid) -> bool {
        self.team.as_ref().is_some_and(|(_, people)| people.contains(&who))
    }

    fn see_team(&mut self, cx: &mut Context<Self>) {
        let app = self.app.clone();
        cx.defer(move |cx| {
            app.update(cx, |a, cx| a.open_team_settings(cx)).ok();
        });
    }

    fn set_role(&mut self, who: Uuid, role: Role, cx: &mut Context<Self>) {
        let nb = self.nb;
        self.act(move |a| async move { a.set_member_role(nb, None, who, role).await }, |_, (), _| {}, cx);
    }

    /// Yes to what a row asked.
    fn answer(&mut self, cx: &mut Context<Self>) {
        let Some((id, what)) = self.asking else { return };
        let nb = self.nb;
        let done = |this: &mut Self, _: &mut Context<Self>| this.asking = None;
        match what {
            Asked::Code => {
                self.asking = None;
                cx.notify();
            }
            Asked::Remove => self.act(move |a| async move { a.remove_member(nb, None, id).await.map(|_| ()) }, move |this, (), cx| done(this, cx), cx),
            Asked::Give => self.act(move |a| async move { a.transfer_ownership(nb, None, id).await }, move |this, (), cx| done(this, cx), cx),
            Asked::Leave => self.act(
                move |a| async move { a.leave_notebook(nb).await },
                move |this, (), cx| {
                    this.asking = None;
                    // It stays here as a notebook of its own.
                    let app = this.app.clone();
                    cx.defer(move |cx| {
                        app.update(cx, |a, cx| {
                            a.cloud_forget_deleted(nb, cx);
                            a.cloud_share_close(cx);
                        })
                        .ok();
                    });
                },
                cx,
            ),
        }
    }

    fn render_menu(&self, t: &Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (of, at) = self.menu.clone()?;
        let s = self.state.ready()?;
        let item = |label: String, icon: IconName| MenuItem::new(label).icon(icon);
        let mut menu = Menu::new().width(t.menu_width);
        let roles = |menu: Menu, now: Role, set: fn(&mut Self, &Of, Role, &mut Context<Self>), cx: &mut Context<Self>| {
            [(Role::Editor, IconName::Pencil), (Role::Reader, IconName::Eye)].into_iter().fold(menu, |m, (r, icon)| {
                let of = of.clone();
                m.entry(item(role_text(r), icon).checked(now == r).on_click(cx.listener(move |this, _, _, cx| {
                    this.close_menu(cx);
                    set(this, &of, r, cx);
                })))
            })
        };
        match &of {
            Of::New => {
                menu = roles(
                    menu,
                    self.role,
                    |this, _, r, cx| {
                        this.role = r;
                        cx.notify();
                    },
                    cx,
                );
            }
            Of::Person(id) => {
                let p = s.people.iter().find(|p| p.account == *id)?.clone();
                let inside = self.in_team(p.account);
                if s.owned && !inside {
                    menu = roles(
                        menu,
                        p.role,
                        |this, of, r, cx| {
                            if let Of::Person(id) = of {
                                this.set_role(*id, r, cx);
                            }
                        },
                        cx,
                    )
                    .entry(MenuSeparator);
                }
                let who = p.account;
                menu = menu.entry(item(tr!("cloud-share-check", name = name_of(&p).as_str()), IconName::ShieldCheck).on_click(cx.listener(move |this, _, _, cx| {
                    this.close_menu(cx);
                    this.ask(who, Asked::Code, cx);
                })));
                if inside {
                    // What they may do in it is the team's to say.
                    menu = menu.entry(item(tr!("cloud-team-see"), IconName::Users).on_click(cx.listener(|this, _, _, cx| {
                        this.close_menu(cx);
                        this.see_team(cx);
                    })));
                } else if s.owned {
                    // A team's notebook is given from the team's page.
                    if s.team.is_none() {
                        menu = menu.entry(item(tr!("cloud-share-give"), IconName::User).on_click(cx.listener(move |this, _, _, cx| {
                            this.close_menu(cx);
                            this.ask(who, Asked::Give, cx);
                        })));
                    }
                    menu = menu.entry(item(tr!("cloud-share-remove"), IconName::X).danger(true).on_click(cx.listener(move |this, _, _, cx| {
                        this.close_menu(cx);
                        this.ask(who, Asked::Remove, cx);
                    })));
                }
            }
            Of::Invite(id) => {
                let (nb, id) = (self.nb, *id);
                let p = s.pending.iter().find(|p| p.id == id)?;
                if let Some(link) = p.link.clone().filter(|_| !p.accepted) {
                    menu = menu.entry(item(tr!("cloud-share-link-again"), IconName::Link).on_click(cx.listener(move |this, _, _, cx| {
                        this.close_menu(cx);
                        this.copy(link.clone(), cx);
                    })));
                }
                menu = menu.entry(item(tr!("cloud-share-withdraw"), IconName::X).danger(true).on_click(cx.listener(move |this, _, _, cx| {
                    this.close_menu(cx);
                    this.act(move |a| async move { a.withdraw_invite(nb, id).await }, |_, (), _| {}, cx);
                })));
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

    fn row(&self, face: AnyElement, name: String, under: String, control: AnyElement, t: &Tokens) -> AnyElement {
        div()
            .flex()
            .items_center()
            .gap(t.space_3)
            .px(t.space_3)
            .py(t.space_2)
            .child(face)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().text_size(t.text_sm).font_weight(FontWeight::MEDIUM).text_color(t.text_strong).child(name))
                    .child(div().truncate().text_size(t.text_xs).text_color(t.text_muted).child(under)),
            )
            .child(div().flex_none().child(control))
            .into_any_element()
    }

    /// A row that asks: what would happen, and yes or no.
    fn question(&self, id: Uuid, what: Asked, title: String, sub: String, go: String, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let d = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(t.space_2)
            .p(t.space_3)
            .rounded(t.radius_lg)
            .bg(if what == Asked::Give { t.surface_sunken } else { t.danger_soft })
            .child(div().text_size(t.text_sm).font_weight(FontWeight::MEDIUM).text_color(t.text_strong).child(title))
            .child(div().text_size(t.text_xs).text_color(t.text_muted).child(sub))
            .children(self.error.clone().map(|e| error_line(e, t)))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(t.space_2)
                    .child(Button::new("cshare-no", tr!("common-cancel")).sm().disabled(self.busy).on_click(cx.listener(|this, _, _, cx| {
                        this.asking = None;
                        this.error = None;
                        cx.notify();
                    })))
                    .child(Button::new("cshare-yes", go).sm().map(|b| if what == Asked::Give { b.primary() } else { b.danger() }).busy(self.busy).disabled(self.busy).on_click(cx.listener(|this, _, _, cx| this.answer(cx)))),
            );
        fade_in(d, SharedString::from(format!("cshare-ask-{id}-{}", what as u8)), t).into_any_element()
    }

    /// What the row of this person asks now, if it does.
    fn asked_of(&self, p: &SharedWith, t: &Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        let what = self.asking.filter(|(id, _)| *id == p.account)?.1;
        let name = name_of(p);
        Some(match what {
            Asked::Code => fade_in(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(t.space_2)
                    .p(t.space_3)
                    .child(div().text_size(t.text_sm).font_weight(FontWeight::MEDIUM).text_color(t.text_strong).child(tr!("cloud-share-check-title", name = name.as_str())))
                    .child(div().p(t.space_2).rounded(t.radius_md).bg(t.surface_sunken).child(code(&p.fingerprint, t)))
                    .child(div().text_size(t.text_xs).text_color(t.text_muted).child(tr!("cloud-share-check-sub")))
                    .child(div().flex().justify_end().child(Button::new("cshare-seen", tr!("common-done")).sm().on_click(cx.listener(|this, _, _, cx| this.answer(cx))))),
                SharedString::from(format!("cshare-code-{}", p.account)),
                t,
            )
            .into_any_element(),
            Asked::Remove => self.question(p.account, what, tr!("cloud-share-remove-title", name = name.as_str()), tr!("cloud-share-remove-sub"), tr!("common-remove"), t, cx),
            Asked::Give => self.question(p.account, what, tr!("cloud-share-give-title", name = self.name.as_str(), who = name.as_str()), tr!("cloud-share-give-sub"), tr!("cloud-share-give-go"), t, cx),
            Asked::Leave => return None,
        })
    }

    fn list(&self, s: &Sharing, t: &Tokens, cx: &mut Context<Self>) -> SettingsGroup {
        let me = self.cloud.read(cx).account().map(|a| a.account);
        let mut g = SettingsGroup::new();
        for (i, p) in s.people.iter().enumerate() {
            if let Some(q) = self.asked_of(p, t, cx) {
                g = g.row(q);
                continue;
            }
            let mine = me == Some(p.account);
            let name = name_of(p);
            let face = Avatar::new(name.clone()).color(person_color(i, t)).into_any_element();
            let control = if mine || (!s.owned && p.role != Role::Owner) || (s.owned && p.role == Role::Owner) {
                div().px(t.space_2).text_size(t.text_sm).text_color(t.text_muted).child(role_text(p.role)).into_any_element()
            } else {
                self.pick(format!("cshare-p-{}", p.account), role_text(p.role), Of::Person(p.account), cx).into_any_element()
            };
            let shown = if mine { tr!("cloud-share-you", name = name.as_str()) } else { name };
            g = g.row(self.row(face, shown, p.email.clone().unwrap_or_default(), control, t));
        }
        for p in &s.pending {
            let control = self.pick(format!("cshare-i-{}", p.id), role_text(p.role), Of::Invite(p.id), cx).into_any_element();
            let under = if p.accepted { tr!("cloud-share-accepted") } else if p.email.is_none() { tr!("cloud-share-once") } else { tr!("cloud-share-sent") };
            g = g.row(self.row(tile(if p.email.is_some() { IconName::Mail } else { IconName::Link }, t), p.email.clone().unwrap_or_else(|| tr!("cloud-share-link-sent")), under, control, t));
        }
        g
    }

    fn body(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let owned = self.state.ready().is_some_and(|s| s.owned);
        let mut d = div().w_full().flex().flex_col().gap(t.space_3).child(div().text_size(t.text_sm).text_color(t.text_muted).child(match &self.team {
            Some((team, _)) => tr!("cloud-team-shares", name = self.name.as_str(), team = team.as_str()),
            None => tr!("cloud-share-title", name = self.name.as_str()),
        }));
        if owned {
            let ok = looks_like_mail(self.f_mail.read(cx).value());
            d = d.child(self.f_mail.clone()).child(
                div()
                    .flex()
                    .items_center()
                    .child(self.pick("cshare-role".into(), role_text(self.role), Of::New, cx))
                    .child(div().flex_1())
                    .child(Button::new("cshare-go", tr!("cloud-share-invite")).sm().primary().busy(self.busy && self.asking.is_none()).disabled(!ok || self.busy).on_click(cx.listener(|this, _, _, cx| this.invite(cx)))),
            );
        }
        let list = match &self.state {
            Load::Waiting => div()
                .flex()
                .items_center()
                .justify_center()
                .h(px(120.))
                .child(Icon::new(IconName::LoaderCircle).size(t.icon_md).color(t.text_muted).spin(true))
                .into_any_element(),
            Load::Failed(e) => EmptyState::new(IconName::CircleAlert, e.clone())
                .action(Button::new("cshare-retry", tr!("common-retry")).icon(IconName::RefreshCw).on_click(cx.listener(|this, _, _, cx| this.load(cx))))
                .into_any_element(),
            Load::Ready(s) => fade_in(div().w_full().child(self.list(s, t, cx)), "cshare-list", t).into_any_element(),
        };
        d = d.children(self.error.clone().filter(|_| self.asking.is_none()).map(|e| error_line(e, t))).child(list);
        if owned {
            let (icon, text) = if self.copied { (IconName::Check, tr!("cloud-share-link-copied")) } else { (IconName::Link, tr!("cloud-share-link")) };
            d = d.child(Button::new("cshare-link", text).outline().icon(icon).disabled(self.busy).on_click(cx.listener(|this, _, _, cx| this.copy_new_link(cx))));
        } else if self.state.ready().is_some_and(|s| s.team.is_none()) {
            d = d.child(if let Some((id, Asked::Leave)) = self.asking {
                let q = self.question(id, Asked::Leave, tr!("cloud-share-leave-title", name = self.name.as_str()), tr!("cloud-share-leave-sub"), tr!("cloud-share-leave-go"), t, cx);
                SettingsGroup::new().row(q).into_any_element()
            } else {
                let nb = self.nb;
                div().flex().child(Button::new("cshare-leave", tr!("cloud-share-leave")).ghost().icon(IconName::LogOut).on_click(cx.listener(move |this, _, _, cx| this.ask(nb, Asked::Leave, cx)))).into_any_element()
            });
        }
        if let Some(on) = self.joint.filter(|_| owned) {
            let this = cx.weak_entity();
            let switch = Switch::new("cshare-joint", on).on_change(move |v, _, cx| {
                this.update(cx, |this, cx| {
                    this.joint = Some(v);
                    this.set_joint(Some(v), cx);
                })
                .ok();
            });
            d = d.child(SettingsGroup::new().row(self.row(tile(IconName::Calendar, t), tr!("cal-joint-title"), tr!("cal-joint-about"), switch.into_any_element(), t)));
        }
        if let Some(on) = self.publish.filter(|_| owned && self.state.ready().is_some_and(|s| s.people.len() + s.pending.len() > 1)) {
            let (this, nb) = (cx.weak_entity(), self.nb);
            let switch = Switch::new("cshare-publish", on).disabled(self.busy).on_change(move |v, _, cx| {
                this.update(cx, |this, cx| {
                    this.publish = Some(v);
                    this.act(move |a| async move { a.let_editors_publish(nb, v).await }, |_, (), _| {}, cx);
                })
                .ok();
            });
            d = d.child(SettingsGroup::new().row(self.row(tile(IconName::Globe, t), tr!("cloud-pub-editors"), tr!("cloud-pub-editors-sub"), switch.into_any_element(), t)));
        }
        if self.state.ready().is_some_and(|s| s.team.is_some()) {
            d = d.child(div().flex().child(Button::new("cshare-team", tr!("cloud-team-see")).ghost().icon(IconName::Users).on_click(cx.listener(|this, _, _, cx| this.see_team(cx)))));
        }
        d.into_any_element()
    }
}

fn name_of(p: &SharedWith) -> String {
    p.email.as_deref().map(person).unwrap_or_else(|| tr!("cloud-share-somebody"))
}

impl Render for SharePanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        let body = self.body(&t, cx);
        let menu = self.render_menu(&t, cx);
        div().w_full().child(body).children(menu)
    }
}

// ---------------------------------------------------------------- an invitation

pub struct InviteEnd;

enum At {
    /// Its link is asked for.
    Link,
    Answer(Invitation),
    /// It said yes, and a device of the owner has to see it.
    Waiting(Invitation),
    /// Not an invitation: a page somebody published (`publish.rs`).
    Page(std::sync::Arc<folio_sync::Found>),
}

/// The link of a published page, and not of an invitation.
fn page_link(link: &str) -> bool {
    folio_sync::read_link(link).is_none() && folio_sync::read_team_link(link).is_none() && folio_cloud_proto::page::Link::parse(link).is_some()
}

pub struct InviteDialog {
    app: WeakEntity<FolioApp>,
    cloud: Entity<Cloud>,
    at: At,
    step: usize,
    presence: Presence,
    focus: FocusHandle,
    focus_request: bool,
    f_link: Entity<TextField>,
    f_pw: Entity<TextField>,
    f_rep: Entity<TextField>,
    busy: bool,
    error: Option<SharedString>,
    task: Option<Task<()>>,
    _subs: Vec<Subscription>,
}

impl EventEmitter<InviteEnd> for InviteDialog {}

impl InviteDialog {
    pub fn new(app: WeakEntity<FolioApp>, cloud: Entity<Cloud>, i: Option<Invitation>, cx: &mut Context<Self>) -> Self {
        let f_link = cx.new(|cx| TextField::plain("cinv-link", &tr!("cloud-share-paste-hint"), cx).icon(IconName::Link).max_chars(600));
        let f_pw = cx.new(|cx| TextField::secret("cinv-pw", &tr!("data-security-dlg-min-chars"), cx));
        let f_rep = cx.new(|cx| TextField::secret("cinv-rep", "", cx));
        let subs = [&f_link, &f_pw, &f_rep]
            .map(|f| {
                cx.subscribe(f, |this, _, ev: &FieldEvent, cx| match ev {
                    FieldEvent::Submit => this.go(cx),
                    FieldEvent::Escape => this.close(cx),
                    FieldEvent::Changed => {
                        this.error = None;
                        cx.notify();
                    }
                })
            })
            .into();
        let mut presence = Presence::new(false);
        presence.set(true, tokens(cx).motion_base, cx);
        Self {
            app,
            cloud,
            at: i.map_or(At::Link, At::Answer),
            step: 0,
            presence,
            focus: cx.focus_handle(),
            focus_request: true,
            f_link,
            f_pw,
            f_rep,
            busy: false,
            error: None,
            task: None,
            _subs: subs,
        }
    }

    #[cfg(target_family = "wasm")]
    pub(super) fn follow(&mut self, link: String, cx: &mut Context<Self>) {
        self.f_link.update(cx, |f, cx| f.set_value(&link, cx));
        self.go(cx);
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        if self.busy || !self.presence.is_open() {
            return;
        }
        for f in [&self.f_link, &self.f_pw, &self.f_rep] {
            f.update(cx, |f, cx| f.clear(cx));
        }
        let hold = tokens(cx).motion_base;
        self.presence.set(false, hold, cx);
        self.task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(hold + Duration::from_millis(40)).await;
            this.update(cx, |_, cx| cx.emit(InviteEnd)).ok();
        }));
        cx.notify();
    }

    /// The notebook it waits for is here.
    pub(super) fn arrived(&mut self, notebook: Uuid, cx: &mut Context<Self>) {
        if matches!(&self.at, At::Waiting(i) if i.notebook == notebook) {
            self.close(cx);
        }
    }

    fn set_at(&mut self, at: At, cx: &mut Context<Self>) {
        self.at = at;
        self.step += 1;
        self.error = None;
        self.focus_request = true;
        cx.notify();
    }

    fn ok(&self, cx: &App) -> bool {
        match &self.at {
            At::Link => {
                let link = self.f_link.read(cx).value();
                folio_sync::read_link(link).is_some() || folio_sync::read_team_link(link).is_some() || page_link(link)
            }
            At::Answer(i) => !i.own_password || requirements(self.f_pw.read(cx).value(), self.f_rep.read(cx).value()).ok(),
            At::Waiting(_) => true,
            At::Page(f) => f.manifest.copy.is_some() && self.where_to(cx).is_ok(),
        }
    }

    /// The notebook a page is copied to, or why not.
    fn where_to(&self, cx: &App) -> Result<String, String> {
        let Some(app) = self.app.upgrade() else { return Err(tr!("cloud-pub-dup-no-notebook")) };
        let a = app.read(cx);
        if a.db.is_none() || a.is_locked() {
            Err(tr!("cloud-pub-dup-no-notebook"))
        } else if a.page.read(cx).is_reader() {
            Err(tr!("cloud-pub-dup-read-only"))
        } else {
            Ok(a.notebook_name.to_string())
        }
    }

    fn copy_page(&mut self, f: std::sync::Arc<folio_sync::Found>, cx: &mut Context<Self>) {
        let t = self.cloud.update(cx, |c, cx| c.run(async move { f.copy(folio_interop::web::needs, std::sync::Arc::new(|_, _| {})).await }, cx));
        let app = self.app.clone();
        let t = cx.spawn(async move |_, cx| {
            let (copy, files) = t.await?;
            app.update(cx, |a, cx| a.cloud_adopt(copy, files, cx))?.await
        });
        self.wait_for(
            t,
            |this, (), cx| {
                this.busy = false;
                this.close(cx);
                let app = this.app.clone();
                cx.defer(move |cx| {
                    app.update(cx, |a, cx| a.toast_info(tr!("cloud-pub-dup-done"), cx)).ok();
                });
            },
            cx,
        );
    }

    fn run<T: Send + 'static, F: Future<Output = anyhow::Result<T>> + Send + 'static>(
        &mut self,
        f: impl FnOnce(std::sync::Arc<folio_sync::Account>) -> F,
        then: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let t = self.cloud.update(cx, |c, cx| c.with_account(f, cx));
        self.wait_for(t, then, cx);
    }

    fn wait_for<T: 'static>(&mut self, t: Task<anyhow::Result<T>>, then: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static, cx: &mut Context<Self>) {
        self.busy = true;
        self.error = None;
        self.task = Some(cx.spawn(async move |this, cx| {
            let r = t.await;
            this.update(cx, |this, cx| {
                this.busy = false;
                match r {
                    Ok(v) => then(this, v, cx),
                    Err(e) => {
                        crate::diag::warn("cloud: what a link brings failed", &[("error", crate::diag::err(&e))]);
                        this.error = Some(error_text(&e).into());
                    }
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn go(&mut self, cx: &mut Context<Self>) {
        if self.busy || !self.ok(cx) {
            return;
        }
        match &self.at {
            At::Link => {
                let link = self.f_link.read(cx).value().to_string();
                if page_link(&link) {
                    let server = self.cloud.read(cx).server().base().to_string();
                    let t = self.cloud.update(cx, |c, cx| c.run(async move { folio_sync::Found::look(&link, Some(&server)).await }, cx));
                    self.wait_for(t, |this, f, cx| this.set_at(At::Page(std::sync::Arc::new(f)), cx), cx);
                    return;
                }
                let team = folio_sync::read_team_link(&link).map(|(base, ..)| base);
                let same = folio_sync::read_link(&link).map(|(base, ..)| base).or(team.clone()) == self.cloud.read(cx).account().map(|a| a.base.clone());
                if !same {
                    self.error = Some(tr!("cloud-share-err-bad").into());
                    cx.notify();
                    return;
                }
                if team.is_some() {
                    self.run(
                        move |a| async move { a.accept_team(&a.team_invitation_of(&link).await?).await },
                        |this, (), cx| {
                            this.close(cx);
                            let app = this.app.clone();
                            cx.defer(move |cx| {
                                app.update(cx, |a, cx| a.open_team_settings(cx)).ok();
                            });
                        },
                        cx,
                    );
                    return;
                }
                self.run(move |a| async move { a.invitation_of(&link).await }, |this, i, cx| this.set_at(At::Answer(i), cx), cx);
            }
            At::Answer(i) => {
                let i = i.clone();
                let pw = i.own_password.then(|| Zeroizing::new(self.f_pw.read(cx).value().to_string()));
                let (i2, pw2) = (i.clone(), pw.clone());
                self.run(
                    move |a| async move { a.accept(&i, pw.as_ref().map(|p| p.as_bytes()), false).await.map(|_| ()) },
                    move |this, (), cx| {
                        for f in [&this.f_pw, &this.f_rep] {
                            f.update(cx, |f, cx| f.clear(cx));
                        }
                        let (app, i) = (this.app.clone(), i2.clone());
                        cx.defer(move |cx| {
                            app.update(cx, |a, cx| a.cloud_share_await(&i, pw2, cx)).ok();
                        });
                        this.set_at(At::Waiting(i2), cx);
                    },
                    cx,
                );
            }
            At::Waiting(_) => self.close(cx),
            At::Page(f) => {
                let f = f.clone();
                self.copy_page(f, cx);
            }
        }
    }

    fn decline(&mut self, cx: &mut Context<Self>) {
        let At::Answer(i) = &self.at else { return };
        let i = i.clone();
        self.run(move |a| async move { a.decline(&i).await }, |this, (), cx| this.close(cx), cx);
    }
}

impl Render for InviteDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.presence.mounted() {
            return div().into_any_element();
        }
        let t = tokens(cx).clone();
        if std::mem::take(&mut self.focus_request) {
            match &self.at {
                At::Link => self.f_link.update(cx, |f, cx| f.focus(window, cx)),
                At::Answer(i) if i.own_password => self.f_pw.update(cx, |f, cx| f.focus(window, cx)),
                _ => window.focus(&self.focus, cx),
            }
        }
        let error = self.error.clone().map(|e| error_line(e, &t));
        let ok = self.ok(cx) && !self.busy;
        let go = |text: String, cx: &mut Context<Self>| Button::new("cinv-go", text).primary().busy(self.busy).disabled(!ok).on_click(cx.listener(|this, _, _, cx| this.go(cx)));
        let d = match &self.at {
            At::Link => Dialog::new(tr!("cloud-share-paste-title"))
                .icon(IconName::Link, false)
                .child(self.f_link.clone())
                .children(error)
                .action(Button::new("cinv-no", tr!("common-cancel")).disabled(self.busy).on_click(cx.listener(|this, _, _, cx| this.close(cx))))
                .action(go(tr!("cloud-share-see"), cx)),
            At::Answer(i) => {
                let who = person(&i.from);
                let role = if i.role == Role::Reader { tr!("cloud-share-you-read") } else { tr!("cloud-share-you-edit") };
                let facts = format!("{} · {}", tr!("cloud-share-people", count = i.members as i64), space_label(i.bytes));
                let what = div()
                    .flex()
                    .items_center()
                    .gap(t.space_3)
                    .px(t.space_4)
                    .py(t.space_3)
                    .child(tile(IconName::BookOpen, &t))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(div().truncate().text_size(t.text_sm).font_weight(FontWeight::MEDIUM).text_color(t.text_strong).child(i.name.clone()))
                            .child(div().text_size(t.text_xs).text_color(t.text_muted).child(facts)),
                    );
                let mut d = Dialog::new(tr!("cloud-share-invited", who = who.as_str(), name = i.name.as_str()))
                    .icon(IconName::Mail, false)
                    .subtitle(format!("{} · {role}", i.from))
                    .child(SettingsGroup::new().row(what));
                if i.own_password {
                    let s = strength(self.f_pw.read(cx).value());
                    d = d
                        .child(label(tr!("cloud-share-password"), &t))
                        .child(self.f_pw.clone())
                        .child(StrengthMeter::new("cinv-meter", s.level(), s.label()))
                        .child(label(tr!("data-security-dlg-rep-pw"), &t))
                        .child(self.f_rep.clone())
                        .child(div().text_size(t.text_sm).text_color(t.text_muted).child(tr!("cloud-share-password-sub", who = who.as_str())));
                }
                d.children(error)
                    .action(Button::new("cinv-decline", tr!("cloud-share-decline")).ghost().disabled(self.busy).on_click(cx.listener(|this, _, _, cx| this.decline(cx))))
                    .action(Button::new("cinv-later", tr!("cloud-share-later")).disabled(self.busy).on_click(cx.listener(|this, _, _, cx| this.close(cx))))
                    .action(go(tr!("cloud-share-accept"), cx))
            }
            At::Waiting(i) => Dialog::new(tr!("cloud-share-waiting", who = person(&i.from).as_str()))
                .icon(IconName::Clock, false)
                .subtitle(tr!("cloud-share-waiting-sub", name = i.name.as_str()))
                .action(go(tr!("cloud-share-ok"), cx)),
            At::Page(f) => {
                let m = &f.manifest;
                let first = &m.pages[0];
                let mut facts = vec![tr!("cloud-pub-dup-pages", count = m.pages.len() as i64)];
                facts.extend(m.author.as_ref().map(|a| tr!("cloud-pub-by", who = a.as_str())));
                let title = format!("{}{}", first.emoji.as_ref().map(|e| format!("{e} ")).unwrap_or_default(), first.title);
                let d = Dialog::new(title).icon(IconName::FileText, false).subtitle(facts.join(" · "));
                let d = match self.where_to(cx) {
                    _ if m.copy.is_none() => d.child(error_line(tr!("cloud-pub-err-not-copied").into(), &t)),
                    Err(e) => d.child(error_line(e.into(), &t)),
                    Ok(name) => d.child(div().text_size(t.text_sm).text_color(t.text_muted).child(tr!("cloud-pub-dup-sub", name = name.as_str()))),
                };
                d.children(error)
                    .action(Button::new("cinv-no", tr!("common-cancel")).disabled(self.busy).on_click(cx.listener(|this, _, _, cx| this.close(cx))))
                    .action(go(tr!("cloud-pub-dup-go"), cx))
            }
        };
        let d = d.on_backdrop_click(cx.listener(|this, _, _, cx| this.close(cx))).leaving(!self.presence.is_open()).epoch(self.presence.epoch() * 64 + self.step);
        modal(d, &self.focus, cx.listener(|this, _: &(), _, cx| this.close(cx)))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_code_is_read_in_fours() {
        assert_eq!(super::in_fours("a2632c8f2a"), "a263 2c8f 2a");
        assert_eq!(super::in_fours(""), "");
    }

    #[test]
    fn an_address_is_known_by_its_look() {
        for (s, ok) in [("ana@example.com", true), (" ana@example.com ", true), ("ana", false), ("ana@", false), ("ana@example", false), ("a b@example.com", false), ("@example.com", false), ("ana@example.", false)] {
            assert_eq!(super::looks_like_mail(s), ok, "{s}");
        }
    }
}
