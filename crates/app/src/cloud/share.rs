//! Sharing a notebook (C7; mockup `crates/ui/mockup/compartir/`): what the window keeps of it, and what is done when
//! the server says an invitation changed. The dialogs are in `share_dialog.rs`; what happens underneath,
//! in `folio_sync::share`.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use folio_cloud_proto::Uuid;
use folio_cloud_proto::presence::Here;
use folio_cloud_proto::wire::Role;
use folio_i18n::tr;
use folio_sync::{CloudNotebook, Invitation, SharedWith};
use folio_ui::prelude::*;
use folio_ui::primitives::{Avatar, IconButton};
use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, Subscription, Task, div, px};
use web_time::{Duration, Instant};
use zeroize::Zeroizing;

use super::notebooks::NotebookUnlock;
use super::notebooks_dialog::name_of;
use super::share_dialog::{InviteDialog, InviteEnd, SharePanel, person_color};
use crate::app::FolioApp;
use crate::peers::Peer;
use crate::notebooks::NotebookInfo;

#[derive(Default)]
pub struct ShareUi {
    /// «Compartir», of the notebook it was opened for.
    panel: Option<Entity<SharePanel>>,
    invite: Option<(Entity<InviteDialog>, Subscription)>,
    /// To this account, not answered yet.
    invitations: Vec<Invitation>,
    /// The notice of the one that has just come: opening it is an answer.
    ready: Option<(Uuid, u64)>,
    /// The same, to a team.
    team_invitations: Vec<folio_sync::TeamInvitation>,
    /// The notice of each one on screen.
    notices: HashMap<Uuid, u64>,
    /// Said «Más tarde», or already told: not again until Folio opens again.
    told: HashSet<Uuid>,
    /// The password typed when accepting, for when the notebook can come.
    passwords: HashMap<Uuid, Zeroizing<String>>,
    /// Being brought.
    coming: HashMap<Uuid, Task<()>>,
    /// Open «Compartir» once the open notebook is in the cloud.
    when_synced: bool,
    task: Option<Task<()>>,
    /// Something changed while `task` was asking.
    again: bool,
    /// The notebook `people` and `here` are of, and what the server last said of it.
    of: Option<(Uuid, usize, Option<Role>)>,
    /// Who is in the open notebook.
    people: Vec<SharedWith>,
    people_task: Option<Task<()>>,
    role_task: Option<Task<()>>,
    /// Where the others are now, by device.
    here: HashMap<Uuid, There>,
    /// What was last said of this one.
    told_here: Option<Here>,
    names_task: Option<Task<()>>,
}

struct There {
    account: Uuid,
    here: Here,
    moved: Instant,
}

/// How long the name goes with a cursor that moved.
const NAMED: Duration = Duration::from_millis(2500);

impl ShareUi {
    pub(super) fn overlays(&self) -> Vec<AnyElement> {
        let mut out = Vec::new();
        out.extend(self.invite.as_ref().map(|(v, _)| v.clone().into_any_element()));
        out
    }
}

/// What to call somebody: as they asked, or by their address.
pub(super) fn called(name: Option<&str>, email: Option<&str>) -> String {
    name.map(str::to_string).or_else(|| email.map(person)).unwrap_or_else(|| tr!("cloud-share-somebody"))
}

/// By their address alone.
pub(super) fn person(email: &str) -> String {
    let n = email.split('@').next().unwrap_or(email);
    let mut c = n.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_else(|| tr!("cloud-share-somebody"))
}

/// The right panel's «Compartir».
pub const TAB_SHARE: usize = 2;

/// How long a notice of an invitation stays.
const NOTICE: Duration = Duration::from_secs(24 * 3600);

impl FolioApp {
    /// «Compartir…» of the open notebook. One that is not in the cloud goes there first.
    pub(crate) fn cloud_share_open(&mut self, cx: &mut Context<Self>) {
        if self.is_locked() || self.in_memory || self.db.is_none() {
            return;
        }
        let Some(nb) = self.cloud.read(cx).open_notebook().and_then(|n| n.cloud).filter(|_| self.cloud.read(cx).account().is_some()) else {
            self.cloud_ui.share.when_synced = self.cloud.read(cx).account().is_some();
            self.cloud_sync_toggle(true, cx);
            return;
        };
        match &self.cloud_ui.share.panel {
            Some(p) if p.read(cx).nb == nb => p.update(cx, |p, cx| p.load(cx)),
            _ => {
                let (app, cloud, name) = (cx.weak_entity(), self.cloud.clone(), self.notebook_name.to_string());
                self.cloud_ui.share.panel = Some(cx.new(|cx| SharePanel::new(app, cloud, nb, name, cx)));
            }
        }
        self.set_panel_tab(TAB_SHARE, cx);
        if !self.panel.is_open() {
            self.set_panel(true, cx);
        }
        cx.notify();
    }

    /// There is somebody to share with: an account, and a notebook that is kept.
    pub(crate) fn can_share(&self, cx: &gpui::App) -> bool {
        self.db.is_some() && !self.in_memory && self.cloud.read(cx).account().is_some()
    }

    pub(crate) fn share_panel(&self) -> Option<Entity<SharePanel>> {
        self.cloud_ui.share.panel.clone()
    }

    /// Out of the right panel, that goes back to what it is for.
    pub(crate) fn cloud_share_close(&mut self, cx: &mut Context<Self>) {
        self.cloud_ui.share.panel = None;
        if self.panel_tab == TAB_SHARE {
            self.set_panel_tab(0, cx);
        }
    }

    /// The state of sync changed: go on with what waited for it.
    pub(super) fn cloud_share_follow(&mut self, cx: &mut Context<Self>) {
        self.cloud_people_follow(cx);
        if self.cloud_ui.share.when_synced && self.cloud.read(cx).syncs_open() && !self.sec.busy {
            self.cloud_ui.share.when_synced = false;
            self.cloud_share_open(cx);
        }
        self.cloud_share_notices(cx);
    }

    /// The window locks: nothing of a notebook stays on screen.
    pub(super) fn cloud_share_leave(&mut self, cx: &mut Context<Self>) {
        self.cloud_share_close(cx);
        self.talk_leave(cx);
        self.cloud_ui.share.invite = None;
        self.cloud_ui.share.when_synced = false;
        self.cloud_people_leave(cx);
        for id in std::mem::take(&mut self.cloud_ui.share.notices).into_values() {
            self.dismiss_toast(id, cx);
        }
    }

    /// Signed in or out.
    pub(super) fn cloud_share_account(&mut self, cx: &mut Context<Self>) {
        if self.cloud.read(cx).account().is_none() && !matches!(self.cloud.read(cx).session(), super::Session::Opening { .. }) {
            self.cloud_share_leave(cx);
            self.cloud_ui.share = ShareUi::default();
            self.publish_leave(cx);
        }
    }

    /// An invitation this account made or received changed, or there is a connection again: let in whoever said yes to
    /// its notebooks, see who invites it, and bring what it was waiting for.
    pub(super) fn cloud_invites_changed(&mut self, cx: &mut Context<Self>) {
        if self.cloud_ui.share.task.is_some() {
            self.cloud_ui.share.again = true;
            return;
        }
        let data = self.cloud.read(cx).data_dir().to_path_buf();
        let t = self.cloud.update(cx, |c, cx| {
            c.with_account(
                |a| async move {
                    if let Err(e) = a.settle_teams().await {
                        crate::diag::warn("cloud: could not finish what waits in the teams", &[("error", crate::diag::err(&e))]);
                    }
                    let mut list = a.notebooks().await?;
                    // One a team gave to this person comes without a name of theirs: the one it has here.
                    if list.iter().any(|n| n.owned && n.name.is_none()) {
                        let here = super::notebooks::copies_in(&data);
                        for nb in list.iter_mut().filter(|n| n.owned && n.name.is_none()) {
                            let Some((_, copy)) = here.iter().find(|(id, _)| *id == nb.id) else { continue };
                            match a.name_notebook(nb.id, &copy.name).await {
                                Ok(()) => nb.name = Some(copy.name.clone()),
                                Err(e) => crate::diag::warn("cloud: a notebook stays without its name", &[("error", crate::diag::err(&e))]),
                            }
                        }
                    }
                    let mut came = Vec::new();
                    for nb in list.iter().filter(|n| n.owned) {
                        match a.settle_sharing(nb.id, None).await {
                            Ok(s) => came.extend(s.came.into_iter().map(|who| (nb.clone(), who))),
                            Err(e) => crate::diag::warn("cloud: could not finish the invitations of a notebook", &[("error", crate::diag::err(&e))]),
                        }
                    }
                    let mut names = Vec::new();
                    for (nb, who) in came {
                        let email = a.sharing(nb.id, None).await.ok().and_then(|s| s.people.into_iter().find(|p| p.account == who)?.email);
                        names.push((nb, email));
                    }
                    Ok((list, names, a.invitations().await?, a.team_invitations().await?))
                },
                cx,
            )
        });
        self.cloud_ui.share.task = Some(cx.spawn(async move |this, cx| {
            let r = t.await;
            this.update(cx, |this, cx| {
                this.cloud_ui.share.task = None;
                match r {
                    Ok((list, came, invitations, teams)) => {
                        this.cloud_ui.share.team_invitations = teams;
                        this.cloud_share_news(list, came, invitations, cx);
                    }
                    Err(e) => crate::diag::info("cloud: could not read the invitations", &[("error", crate::diag::err(&e))]),
                }
                if std::mem::take(&mut this.cloud_ui.share.again) {
                    this.cloud_invites_changed(cx);
                }
            })
            .ok();
        }));
    }

    fn cloud_share_news(&mut self, list: Vec<CloudNotebook>, came: Vec<(CloudNotebook, Option<String>)>, invitations: Vec<Invitation>, cx: &mut Context<Self>) {
        for (nb, who) in came {
            let who = who.as_deref().map(person).unwrap_or_else(|| tr!("cloud-share-somebody"));
            self.toast_info(tr!("cloud-share-came", who = who.as_str(), name = name_of(&nb).as_str()), cx);
        }
        self.cloud_ui.share.invitations = invitations;
        let awaited = self.cloud.read(cx).awaited().clone();
        for nb in list.into_iter() {
            if let Some(name) = awaited.get(&nb.id) {
                self.cloud_share_bring(CloudNotebook { name: Some(nb.name.clone().unwrap_or_else(|| name.clone())), ..nb }, cx);
            }
        }
        self.cloud_share_notices(cx);
        if let Some(d) = &self.cloud_ui.share.panel {
            d.update(cx, |d, cx| d.load(cx));
        }
    }

    /// A notebook this account was let into comes by itself.
    fn cloud_share_bring(&mut self, nb: CloudNotebook, cx: &mut Context<Self>) {
        if self.cloud_ui.share.coming.contains_key(&nb.id) {
            return;
        }
        let id = nb.id;
        let password = self.cloud_ui.share.passwords.remove(&id);
        if nb.own_password && password.is_none() {
            // Folio was closed meanwhile, and the password is kept nowhere: it is asked for.
            self.cloud.update(cx, |c, _| c.set_awaited(id, None));
            let open: crate::toasts::ToastFn = Rc::new(|this, cx| this.open_cloud_notebooks(cx));
            self.toast_until_pressed(tr!("cloud-share-ready", name = name_of(&nb).as_str()), IconName::BookOpen, tr!("common-open"), open, NOTICE, cx);
            self.cloud_share_done(id, cx);
            return;
        }
        let kept = password.clone();
        let t = self.cloud_join(nb.clone(), password.map(NotebookUnlock::Password), Arc::new(|_, _| {}), cx);
        let task = cx.spawn(async move |this, cx| {
            let r = t.await;
            this.update(cx, |this, cx| {
                this.cloud_ui.share.coming.remove(&id);
                match r {
                    Ok(info) => {
                        this.cloud.update(cx, |c, _| c.set_awaited(id, None));
                        this.cloud_share_done(id, cx);
                        this.cloud_share_here(&nb, info, cx);
                    }
                    Err(e) => {
                        // Again with the next connection, or by hand in «En Folio Cloud».
                        crate::diag::warn("cloud: could not bring a shared notebook", &[("error", crate::diag::err(&e))]);
                        if let Some(p) = kept {
                            this.cloud_ui.share.passwords.insert(id, p);
                        }
                    }
                }
            })
            .ok();
        });
        self.cloud_ui.share.coming.insert(id, task);
    }

    fn cloud_share_here(&mut self, nb: &CloudNotebook, info: NotebookInfo, cx: &mut Context<Self>) {
        // The name the invitation gave it is now the one this account keeps, for its other devices.
        let (id, name) = (nb.id, name_of(nb));
        self.cloud.update(cx, |c, cx| c.with_account(move |a| async move { a.name_notebook(id, &name).await }, cx)).detach();
        let open: crate::toasts::ToastFn = Rc::new(move |this, cx| this.switch_notebook(&info.id, cx));
        let toast = self.toast_until_pressed(tr!("cloud-share-ready", name = name_of(nb).as_str()), IconName::BookOpen, tr!("common-open"), open, NOTICE, cx);
        self.cloud_ui.share.ready = Some((id, toast));
        cx.notify();
    }

    /// «Esperando a…» of this notebook leaves.
    fn cloud_share_done(&mut self, notebook: Uuid, cx: &mut Context<Self>) {
        if let Some((d, _)) = &self.cloud_ui.share.invite {
            d.update(cx, |d, cx| d.arrived(notebook, cx));
        }
    }

    // ------------------------------------------------------------ who is in the open notebook

    /// Nobody is seen any more, and nobody sees this one.
    fn cloud_people_leave(&mut self, cx: &mut Context<Self>) {
        let ui = &mut self.cloud_ui.share;
        if let (Some((nb, ..)), Some(_)) = (ui.of.take(), ui.told_here.take()) {
            self.cloud.read(cx).set_here(nb, None);
        }
        let ui = &mut self.cloud_ui.share;
        ui.people.clear();
        ui.here.clear();
        (ui.people_task, ui.role_task, ui.names_task) = (None, None, None);
        self.page.update(cx, |p, cx| {
            p.set_peers(HashMap::new(), cx);
            p.set_reader(false, cx);
        });
    }

    /// What the server says of the open notebook changed: who is in it, and what this person may do.
    fn cloud_people_follow(&mut self, cx: &mut Context<Self>) {
        let now = self.cloud.read(cx).open_status().map(|(id, s)| (id, s.map_or(0, |s| s.members), s.and_then(|s| s.role)));
        if let Some((_, toast)) = self.cloud_ui.share.ready.take_if(|r| now.is_some_and(|n| n.0 == r.0)) {
            self.dismiss_toast(toast, cx);
        }
        let was = self.cloud_ui.share.of;
        if now == was {
            return;
        }
        if now.map(|n| n.0) != was.map(|n| n.0) {
            self.cloud_people_leave(cx);
        }
        self.cloud_ui.share.of = now;
        let Some((nb, members, _)) = now else { return };
        // The writer has its own idea of what it may do: it reads it again. (With no connection the notebook knows.)
        if let Some(w) = self.writer.clone() {
            let rx = w.run_job_now("role", |s| {
                s.refresh_role()?;
                Ok(s.role())
            });
            self.cloud_ui.share.role_task = Some(cx.spawn(async move |this, cx| {
                let role = cx.background_spawn(async move { rx.recv_timeout(Duration::from_secs(20)) }).await;
                this.update(cx, |this, cx| {
                    if let Ok(Ok(role)) = role {
                        this.page.update(cx, |p, cx| p.set_reader(role == Some(folio_store::Role::Reader), cx));
                        cx.notify();
                    }
                })
                .ok();
            }));
        }
        if members < 2 {
            self.cloud_ui.share.people.clear();
            cx.notify();
            return;
        }
        let t = self.cloud.update(cx, |c, cx| c.with_account(move |a| async move { a.sharing(nb, None).await }, cx));
        self.cloud_ui.share.people_task = Some(cx.spawn(async move |this, cx| {
            let r = t.await;
            this.update(cx, |this, cx| match r {
                Ok(s) => {
                    this.cloud_ui.share.people = s.people;
                    // (what the notebook lets this person do beyond its role)
                    if let Some(w) = this.writer.clone() {
                        let owned = s.owned;
                        cx.background_spawn(async move {
                            if let Ok(Err(e)) = w.run_job_now("leads", move |s| s.set_leads(owned)).recv_timeout(Duration::from_secs(20)) {
                                crate::diag::warn("cloud: could not note who decides on the notebook", &[("error", crate::diag::text(&e))]);
                            }
                        })
                        .detach();
                    }
                    if let Some(c) = this.screens.calendar.clone() {
                        let names = this.cloud_people_names();
                        c.update(cx, |c, cx| c.set_people(names, cx));
                    }
                    this.talk_people(cx);
                    this.cloud_here(cx);
                    this.cloud_peers(cx);
                    cx.notify();
                }
                Err(e) => crate::diag::info("cloud: could not read who is in the notebook", &[("error", crate::diag::err(&e))]),
            })
            .ok();
        }));
    }

    /// The people of the open notebook, by account.
    pub(crate) fn cloud_people_names(&self) -> HashMap<String, String> {
        self.cloud_ui.share.people.iter().filter(|p| p.name.is_some() || p.email.is_some()).map(|p| (p.account.to_string(), called(p.name.as_deref(), p.email.as_deref()))).collect()
    }

    pub(super) fn cloud_people(&self) -> Vec<SharedWith> {
        self.cloud_ui.share.people.clone()
    }

    /// Whether people may show their calendars in the open notebook, or that they may.
    pub(super) fn cloud_joint(&mut self, set: Option<bool>, cx: &mut Context<Self>) -> Task<anyhow::Result<bool>> {
        let Some(w) = self.writer.clone() else { return Task::ready(Err(anyhow::anyhow!("no notebook is open"))) };
        let t = cx.background_spawn(async move {
            let rx = w.run_job_now("joint calendars", move |s| {
                if let Some(on) = set {
                    // (only offered to who decides on the notebook, as the server's signed lists say)
                    s.set_leads(true)?;
                    s.cal_joint_allow(on)?;
                }
                s.cal_joint_allowed()
            });
            rx.recv_timeout(Duration::from_secs(20)).map_err(|_| anyhow::anyhow!("the notebook did not answer"))?.map_err(anyhow::Error::msg)
        });
        cx.spawn(async move |this, cx| {
            let r = t.await;
            this.update(cx, |this, cx| {
                if let Some(c) = this.screens.calendar.clone().filter(|_| set.is_some()) {
                    c.update(cx, |c, cx| c.reload(cx));
                }
            })
            .ok();
            r
        })
    }

    /// The open notebook is somebody else's to change: say so instead of doing it.
    pub(crate) fn cloud_read_only(&mut self, cx: &mut Context<Self>) -> bool {
        let on = self.page.read(cx).is_reader();
        if on {
            self.toast_info(tr!("cloud-share-read-only"), cx);
        }
        on
    }

    /// Tell the others where this person is, if it changed.
    pub(crate) fn cloud_here(&mut self, cx: &mut Context<Self>) {
        let ui = &self.cloud_ui.share;
        let Some((nb, ..)) = ui.of.filter(|_| ui.people.len() > 1 && !self.is_locked()) else { return };
        let page = self.page.read(cx);
        let shown = matches!(self.screens.main, crate::screens::MainView::Page);
        let caret = page.caret(cx).filter(|_| shown);
        let here = Here {
            page: page.page_id().filter(|_| shown).map(str::to_string),
            anchor: caret.as_ref().map_or(0, |c| c.1 as u32),
            head: caret.as_ref().map_or(0, |c| c.2 as u32),
            block: caret.map(|c| c.0),
        };
        if ui.told_here.as_ref() != Some(&here) {
            self.cloud.read(cx).set_here(nb, Some(here.clone()));
            self.cloud_ui.share.told_here = Some(here);
        }
        self.cloud_peers(cx);
    }

    pub(super) fn cloud_presence(&mut self, notebook: Uuid, account: Uuid, device: Uuid, here: Option<Here>, cx: &mut Context<Self>) {
        if self.cloud_ui.share.of.map(|o| o.0) != Some(notebook) || self.cloud.read(cx).account().is_none_or(|a| a.account == account) {
            return;
        }
        let all = &mut self.cloud_ui.share.here;
        match here {
            None => {
                all.remove(&device);
            }
            Some(here) => {
                // Said again, without moving, every few seconds.
                if all.get(&device).is_none_or(|t| t.here != here) {
                    all.insert(device, There { account, here, moved: Instant::now() });
                }
            }
        }
        self.cloud_peers(cx);
        cx.notify();
    }

    /// The cursors of the page on screen.
    fn cloud_peers(&mut self, cx: &mut Context<Self>) {
        let t = folio_ui::tokens(cx).clone();
        let Some(page) = self.page.read(cx).page_id().map(str::to_string) else { return };
        let ui = &self.cloud_ui.share;
        let mut out: HashMap<String, Vec<Peer>> = HashMap::new();
        let mut wake: Option<Duration> = None;
        for th in ui.here.values().filter(|th| th.here.page.as_ref() == Some(&page)) {
            let (Some(block), Some(i)) = (th.here.block.clone(), ui.people.iter().position(|p| p.account == th.account)) else { continue };
            let left = NAMED.checked_sub(th.moved.elapsed()).filter(|d| !d.is_zero());
            wake = [wake, left].into_iter().flatten().min();
            out.entry(block).or_default().push(Peer {
                name: ui.people[i].email.as_deref().map(person).unwrap_or_else(|| tr!("cloud-share-somebody")).into(),
                color: person_color(i, &t),
                head: th.here.head as usize,
                named: left.is_some(),
            });
        }
        for l in out.values_mut() {
            l.sort_by(|a, b| (a.head, &a.name).cmp(&(b.head, &b.name)));
        }
        self.page.update(cx, |p, cx| p.set_peers(out, cx));
        self.cloud_ui.share.names_task = wake.map(|d| {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(d + Duration::from_millis(20)).await;
                this.update(cx, |this, cx| this.cloud_peers(cx)).ok();
            })
        });
    }

    /// In the strip of tabs: «Solo lectura», and the faces of who has the notebook open now.
    pub(crate) fn cloud_share_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = folio_ui::tokens(cx).clone();
        let ui = &self.cloud_ui.share;
        if ui.people.len() < 2 {
            return None;
        }
        let mut there: Vec<usize> = ui.here.values().filter_map(|h| ui.people.iter().position(|p| p.account == h.account)).collect();
        there.sort_unstable();
        there.dedup();
        let name = |i: usize| ui.people[i].email.as_deref().map(person).unwrap_or_else(|| tr!("cloud-share-somebody"));
        let names: Vec<String> = there.iter().map(|&i| name(i)).collect();
        let reader = self.page.read(cx).is_reader().then(|| {
            div()
                .flex_none()
                .px(t.space_2)
                .rounded(t.radius_full)
                .bg(t.surface_hover)
                .text_size(t.text_xs)
                .text_color(t.text_muted)
                .child(tr!("cloud-share-read"))
        });
        let faces = if there.is_empty() {
            IconButton::new("share-bar", IconName::Users).sm().tooltip(tr!("cloud-share-menu")).on_click(cx.listener(|this, _, _, cx| this.cloud_share_open(cx))).into_any_element()
        } else {
            let more = there.len().saturating_sub(4);
            folio_ui::tap("share-bar")
                .flex()
                .flex_none()
                .items_center()
                .cursor_pointer()
                .children(there.iter().take(4).enumerate().map(|(n, &i)| {
                    let a = Avatar::new(name(i)).size(ControlSize::Sm).color(person_color(i, &t)).ring(t.bg_chrome);
                    div().when(n > 0, |d| d.ml(px(-6.))).child(a)
                }))
                .when(more > 0, |d| d.child(div().pl(t.space_1).text_size(t.text_xs).text_color(t.text_muted).child(format!("+{more}"))))
                .tooltip(folio_ui::primitives::Tooltip::text(names.join(", ")))
                .on_click(cx.listener(|this, _, _, cx| this.cloud_share_open(cx)))
                .into_any_element()
        };
        Some(div().flex().flex_none().items_center().gap(t.space_2).children(reader).child(faces).into_any_element())
    }

    /// One notice for each invitation without an answer. Not over the lock: it says the name of a notebook.
    fn cloud_share_notices(&mut self, cx: &mut Context<Self>) {
        if self.toasts_covered() {
            return;
        }
        let ui = &self.cloud_ui.share;
        let open: HashMap<Uuid, Invitation> = ui.invitations.iter().filter(|i| !i.waiting).map(|i| (i.id, i.clone())).collect();
        let teams: Vec<(Uuid, String)> = ui.team_invitations.iter().filter(|i| !i.waiting).map(|i| (i.id, tr!("cloud-team-invited", who = person(&i.from).as_str(), name = i.name.as_str()))).collect();
        let gone: Vec<Uuid> = ui.notices.keys().filter(|id| !open.contains_key(id) && !teams.iter().any(|(t, _)| t == *id)).copied().collect();
        for id in gone {
            if let Some(t) = self.cloud_ui.share.notices.remove(&id) {
                self.dismiss_toast(t, cx);
            }
        }
        for (id, i) in open {
            if !self.cloud_ui.share.told.insert(id) {
                continue;
            }
            let text = tr!("cloud-share-invited", who = person(&i.from).as_str(), name = i.name.as_str());
            let see: crate::toasts::ToastFn = Rc::new(move |this, cx| this.cloud_invitation_open(Some(i.clone()), cx));
            let t = self.toast_sticky(text, IconName::Mail, tr!("cloud-share-see"), see, NOTICE, cx);
            self.cloud_ui.share.notices.insert(id, t);
        }
        for (id, text) in teams {
            if !self.cloud_ui.share.told.insert(id) {
                continue;
            }
            // Answered in its page, that nothing covers.
            let see: crate::toasts::ToastFn = Rc::new(move |this, cx| {
                if let Some(t) = this.cloud_ui.share.notices.remove(&id) {
                    this.dismiss_toast(t, cx);
                }
                this.open_team_settings(cx)
            });
            let t = self.toast_sticky(text, IconName::Users, tr!("cloud-share-see"), see, NOTICE, cx);
            self.cloud_ui.share.notices.insert(id, t);
        }
    }

    /// An invitation, to answer it; `None`: asks for its link.
    pub(crate) fn cloud_invitation_open(&mut self, i: Option<Invitation>, cx: &mut Context<Self>) {
        if self.cloud_ui.share.invite.is_some() {
            return;
        }
        if let Some(t) = i.as_ref().and_then(|i| self.cloud_ui.share.notices.remove(&i.id)) {
            self.dismiss_toast(t, cx);
        }
        let (app, cloud) = (cx.weak_entity(), self.cloud.clone());
        let v = cx.new(|cx| InviteDialog::new(app, cloud, i, cx));
        let sub = cx.subscribe(&v, |this, _, _: &InviteEnd, cx| {
            this.cloud_ui.share.invite = None;
            cx.notify();
        });
        self.cloud_ui.share.invite = Some((v, sub));
        cx.notify();
    }

    /// The link of a published page that came from outside: it is shown, to take a copy.
    #[cfg(target_family = "wasm")]
    pub(crate) fn cloud_page_open(&mut self, link: String, cx: &mut Context<Self>) {
        self.cloud_invitation_open(None, cx);
        if let Some((v, _)) = &self.cloud_ui.share.invite {
            v.clone().update(cx, |v, cx| v.follow(link, cx));
        }
    }

    /// It said yes: the notebook comes once its owner's Folio sees it.
    pub(super) fn cloud_share_await(&mut self, i: &Invitation, password: Option<Zeroizing<String>>, cx: &mut Context<Self>) {
        self.cloud_ui.share.invitations.retain(|x| x.id != i.id);
        if let Some(p) = password {
            self.cloud_ui.share.passwords.insert(i.notebook, p);
        }
        self.cloud.update(cx, |c, _| c.set_awaited(i.notebook, Some(i.name.clone())));
        // It may already be in.
        self.cloud_invites_changed(cx);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn somebody_is_called_by_their_address() {
        assert_eq!(super::person("ana@example.com"), "Ana");
        assert_eq!(super::person("érica.b@example.com"), "Érica.b");
        assert_eq!(super::person(""), "Alguien");
    }
}
