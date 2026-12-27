//! Sharing a notebook, as in the desktop (`crates/app/src/cloud/share.rs`; mockup `crates/ui/mockup/compartir/`): who is
//! in it, inviting, answering an invitation, and letting in whoever said yes. What happens underneath, in
//! `folio_sync::share`.

use std::collections::{BTreeMap, HashMap};

use folio_cloud_proto::presence::Here;
use folio_cloud_proto::wire::Role;
use folio_i18n::tr;
use folio_sync::Invitation;

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Part {
    Owner,
    Editor,
    Reader,
}

impl Part {
    fn of(r: Role) -> Part {
        match r {
            Role::Owner => Part::Owner,
            Role::Reader => Part::Reader,
            _ => Part::Editor,
        }
    }

    fn role(self) -> Role {
        if self == Part::Reader { Role::Reader } else { Role::Editor }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Person {
    pub account: String,
    pub name: String,
    pub email: Option<String>,
    pub part: Part,
    pub me: bool,
    /// To compare with the one that person sees.
    pub code: String,
}

/// An invitation somebody has not answered, or that is not finished.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Sent {
    pub id: String,
    /// `None`: for whoever has the link.
    pub email: Option<String>,
    pub part: Part,
    pub link: Option<String>,
    pub accepted: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Shared {
    /// The owner first.
    pub people: Vec<Person>,
    pub sent: Vec<Sent>,
    /// This person decides on it: it is theirs, or of a team they administrate.
    pub owned: bool,
    /// The team it is of, and the accounts in it: those are not taken out from here.
    pub team: Option<String>,
    pub mates: Vec<String>,
    /// People may show their calendars here.
    pub calendars: bool,
}

/// An invitation to this account.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Invited {
    pub id: String,
    /// The notebook's.
    pub name: String,
    pub who: String,
    pub email: String,
    pub part: Part,
    /// This person chooses a password of their own for it.
    pub password: bool,
    pub people: u32,
    /// They said yes; a device of the owner has to see it.
    pub waiting: bool,
    pub code: String,
}

/// Somebody else who has the open notebook open now.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Face {
    pub name: String,
    /// Which of the colours of people.
    pub color: u32,
    pub page: Option<String>,
    /// The block with their cursor, and where: bytes of its text.
    pub block: Option<String>,
    pub head: u32,
}

#[derive(Default)]
pub(crate) struct Sharing {
    /// One at a time: what another call would find half done.
    one: tokio::sync::Mutex<()>,
    invitations: Mutex<Vec<Invitation>>,
    /// To teams.
    pub(crate) crews: Mutex<Vec<folio_sync::TeamInvitation>>,
    /// Who is in the open notebook, in the order of their colours.
    pub(crate) people: Mutex<(Option<Uuid>, Vec<(Uuid, String)>)>,
    /// By device: whose it is and where.
    here: Mutex<HashMap<Uuid, (Uuid, Here)>>,
}

/// What to call somebody: the server knows no names, only addresses.
pub(crate) fn person(email: Option<&str>) -> String {
    let n = email.and_then(|e| e.split('@').next()).unwrap_or_default();
    let mut c = n.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_else(|| tr!("cloud-share-somebody"))
}

/// As they asked to be called, or by their address.
pub(crate) fn called(name: Option<&str>, email: Option<&str>) -> String {
    name.map_or_else(|| person(email), str::to_string)
}

fn invited(i: &Invitation) -> Invited {
    Invited {
        id: i.id.to_string(),
        name: i.name.clone(),
        who: person(Some(&i.from)),
        email: i.from.clone(),
        part: Part::of(i.role),
        password: i.own_password,
        people: i.members,
        waiting: i.waiting,
        code: i.fingerprint.clone(),
    }
}

pub(crate) fn uuid(s: &str) -> Res<Uuid> {
    s.parse().context("not an id")
}

impl Inner {
    fn awaited_file(&self) -> PathBuf {
        self.data.join("awaited.json")
    }

    /// The notebooks this account said yes to and is not in yet, with the name the invitation gave them.
    fn awaited(&self) -> BTreeMap<Uuid, String> {
        std::fs::read(self.awaited_file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    fn await_notebook(&self, id: Uuid, name: Option<&str>) {
        let mut all = self.awaited();
        match name {
            Some(n) => all.insert(id, n.to_string()),
            None => all.remove(&id),
        };
        let r = serde_json::to_vec(&all).map_err(anyhow::Error::from).and_then(|b| Ok(std::fs::write(self.awaited_file(), b)?));
        if let Err(e) = r {
            folio_log::warn("phone: could not note a notebook that is to come", &[("error", folio_log::err(&e))]);
        }
    }

    /// Let in whoever said yes, see who invites, and name what this account was let into. What there is to say of it.
    pub(crate) async fn settle(&self) -> Res<Vec<String>> {
        let Some(a) = self.account() else { return Ok(Vec::new()) };
        let _one = self.sharing.one.lock().await;
        let mut said = Vec::new();
        let list = a.notebooks().await?;
        for nb in list.iter().filter(|n| n.owned) {
            let came = match a.settle_sharing(nb.id, None).await {
                Ok(s) => s.came,
                Err(e) => {
                    folio_log::warn("phone: could not finish the invitations of a notebook", &[("error", folio_log::err(&e))]);
                    continue;
                }
            };
            if came.is_empty() {
                continue;
            }
            let people = a.sharing(nb.id, None).await.map(|s| s.people).unwrap_or_default();
            let name = nb.name.clone().unwrap_or_else(|| tr!("data-notebooks-synced-name"));
            for who in came {
                let who = people.iter().find(|p| p.account == who).map_or_else(|| person(None), |p| called(p.name.as_deref(), p.email.as_deref()));
                said.push(tr!("cloud-share-came", who = who.as_str(), name = name.as_str()));
            }
        }
        if let Err(e) = a.settle_teams().await {
            folio_log::warn("phone: could not finish what waits in the teams", &[("error", folio_log::err(&e))]);
        }
        for (id, name) in self.awaited() {
            let Some(nb) = list.iter().find(|n| n.id == id) else { continue };
            if nb.name.is_none() {
                a.name_notebook(id, &name).await?;
            }
            self.await_notebook(id, None);
            said.push(tr!("mobile-share-ready", name = name.as_str()));
        }
        *lock(&self.sharing.invitations) = a.invitations().await?;
        *lock(&self.sharing.crews) = a.team_invitations().await?;
        Ok(said)
    }

    /// The server says an invitation changed.
    pub(crate) fn invites(self: &Arc<Self>) {
        let me = self.clone();
        self.rt.spawn(async move {
            match me.settle().await {
                Ok(said) => me.listener.invitations(said),
                Err(e) => folio_log::info("phone: could not read the invitations", &[("error", folio_log::err(&e))]),
            }
        });
    }

    /// What the server says of who is in the open notebook changed.
    pub(crate) async fn members(&self, notebook: Uuid) {
        let Some(a) = self.account() else { return };
        match a.sharing(notebook, None).await {
            Ok(s) => {
                if let Some(n) = lock(&self.open).clone().filter(|n| n.cloud() == Some(notebook)) {
                    if let Err(e) = n.write(|w| w.set_leads(s.owned)) {
                        folio_log::warn("phone: could not note who decides on the notebook", &[("error", folio_log::text(&format!("{e:?}")))]);
                    }
                }
                *lock(&self.sharing.people) = (Some(notebook), s.people.iter().map(|p| (p.account, called(p.name.as_deref(), p.email.as_deref()))).collect());
                self.listener.people();
            }
            Err(e) => folio_log::info("phone: could not read who is in the notebook", &[("error", folio_log::err(&e))]),
        }
    }

    pub(crate) fn presence(&self, account: Uuid, device: Uuid, here: Option<Here>) {
        if self.account().is_none_or(|a| a.account == account) {
            return;
        }
        let mut all = lock(&self.sharing.here);
        let was = all.get(&device).cloned();
        let now = here.map(|h| (account, h));
        match &now {
            Some(n) => all.insert(device, n.clone()),
            None => all.remove(&device),
        };
        drop(all);
        if was.is_some() != now.is_some() {
            self.listener.people();
        } else if was != now {
            self.listener.moved();
        }
    }

    /// Another notebook, or none.
    pub(crate) fn nobody_here(&self) {
        lock(&self.sharing.here).clear();
        *lock(&self.sharing.people) = Default::default();
    }

    pub(crate) fn shared_now(&self) -> Result<(Arc<Account>, Uuid, Arc<Notebook>)> {
        let a = self.account().ok_or_else(Problem::again)?;
        let n = lock(&self.open).clone().ok_or_else(Problem::again)?;
        // Its first way up may not have ended.
        let id = n.cloud().ok_or_else(|| Problem::Offline { text: tr!("mobile-share-not-up") })?;
        Ok((a, id, n))
    }

    fn invitation(&self, id: &str) -> Result<Invitation> {
        let id = uuid(id)?;
        Ok(lock(&self.sharing.invitations).iter().find(|i| i.id == id).cloned().ok_or(folio_sync::AccountError::InvitationGone).map_err(anyhow::Error::from)?)
    }
}

#[uniffi::export]
impl Folio {
    /// Who is in the open notebook, and who is invited.
    pub fn sharing(&self) -> Result<Shared> {
        let me = &self.0;
        let (a, nb, n) = me.shared_now()?;
        let (s, team) = me.rt.block_on(async {
            let s = a.sharing(nb, None).await?;
            let team = match s.team {
                Some(id) => a.teams().await?.into_iter().find(|t| t.id == id),
                None => None,
            };
            Ok::<_, anyhow::Error>((s, team))
        })?;
        Ok(Shared {
            calendars: n.read(|s| s.cal_joint_allowed())?,
            mates: team.iter().flat_map(|t| &t.people).map(|p| p.account.to_string()).collect(),
            team: team.map(|t| t.name),
            people: s
                .people
                .into_iter()
                .map(|p| Person { me: p.account == a.account, account: p.account.to_string(), name: called(p.name.as_deref(), p.email.as_deref()), email: p.email, part: Part::of(p.role), code: p.fingerprint })
                .collect(),
            sent: s.pending.into_iter().map(|p| Sent { id: p.id.to_string(), email: p.email, part: Part::of(p.role), link: p.link, accepted: p.accepted }).collect(),
            owned: s.owned,
        })
    }

    /// Invite `email`, or whoever has the link this returns.
    pub fn invite(&self, email: Option<String>, part: Part) -> Result<String> {
        let me = &self.0;
        let (a, nb, n) = me.shared_now()?;
        Ok(me.rt.block_on(a.invite(nb, &n.info().name, email.as_deref().map(str::trim), part.role()))?)
    }

    pub fn withdraw(&self, id: String) -> Result<()> {
        let me = &self.0;
        let (a, nb, _) = me.shared_now()?;
        Ok(me.rt.block_on(a.withdraw_invite(nb, uuid(&id)?))?)
    }

    /// Whether people may show their calendars in the open notebook. Only for who decides on it ([`Shared::owned`]).
    pub fn let_calendars(&self, on: bool) -> Result<()> {
        let (_, _, n) = self.0.shared_now()?;
        n.write(|s| {
            s.set_leads(true)?;
            s.cal_joint_allow(on)
        })
    }

    pub fn set_part(&self, account: String, part: Part) -> Result<()> {
        let me = &self.0;
        let (a, nb, _) = me.shared_now()?;
        Ok(me.rt.block_on(a.set_member_role(nb, None, uuid(&account)?, part.role()))?)
    }

    pub fn remove_person(&self, account: String) -> Result<()> {
        let me = &self.0;
        let (a, nb, _) = me.shared_now()?;
        me.rt.block_on(a.remove_member(nb, None, uuid(&account)?))?;
        Ok(())
    }

    /// It is theirs from now on.
    pub fn give_to(&self, account: String) -> Result<()> {
        let me = &self.0;
        let (a, nb, _) = me.shared_now()?;
        Ok(me.rt.block_on(a.transfer_ownership(nb, None, uuid(&account)?))?)
    }

    /// Out of the open notebook. Its copy stays here, of this phone alone until [`Folio::put_up`].
    pub fn leave_shared(&self) -> Result<()> {
        let me = &self.0;
        let (a, nb, n) = me.shared_now()?;
        me.rt.block_on(a.leave_notebook(nb))?;
        let engine = lock(&me.signed).as_ref().map(|s| s.engine.clone());
        n.stay_out();
        me.rt.block_on(async {
            if let Some(e) = &engine {
                n.let_go(e).await;
            }
            n.unlink(&a).await
        })?;
        me.nobody_here();
        me.listener.sync(me.look());
        me.listener.people();
        Ok(())
    }

    /// The open notebook is only of this phone because this person left it.
    pub fn stays_out(&self) -> bool {
        lock(&self.0.open).as_ref().is_some_and(|n| n.is_out())
    }

    /// Put the open notebook in the cloud as one of this account.
    pub fn put_up(&self) {
        if let Some(n) = lock(&self.0.open).clone() {
            n.come_in();
            n.sync();
        }
    }

    /// Somebody in the open notebook.
    pub fn name_of(&self, account: String) -> String {
        lock(&self.0.sharing.people).1.iter().find(|(a, _)| a.to_string() == account).map_or_else(|| person(None), |(_, n)| n.clone())
    }

    /// The code of this account, for others to compare.
    pub fn my_code(&self) -> Option<String> {
        self.0.account().map(|a| a.fingerprint())
    }

    /// Look again: what [`Listener::invitations`] would say.
    pub fn look_for_invitations(&self) {
        self.0.invites();
    }

    /// As they were when last read.
    pub fn invitations(&self) -> Vec<Invited> {
        lock(&self.0.sharing.invitations).iter().map(invited).collect()
    }

    /// The invitation of a link somebody sent.
    pub fn invitation_of(&self, link: String) -> Result<Invited> {
        let me = &self.0;
        let a = me.account().ok_or_else(Problem::again)?;
        let i = me.rt.block_on(a.invitation_of(link.trim()))?;
        let mut all = lock(&me.sharing.invitations);
        all.retain(|x| x.id != i.id);
        all.push(i.clone());
        Ok(invited(&i))
    }

    /// Yes. The notebook comes to the list once a device of its owner sees it.
    pub fn accept(&self, id: String, password: Option<String>) -> Result<()> {
        let me = &self.0;
        let a = me.account().ok_or_else(Problem::again)?;
        let i = me.invitation(&id)?;
        let password = password.map(Zeroizing::new);
        me.rt.block_on(a.accept(&i, password.as_ref().map(|p| p.as_bytes()), false))?;
        me.await_notebook(i.notebook, Some(&i.name));
        for x in lock(&me.sharing.invitations).iter_mut().filter(|x| x.id == i.id) {
            x.waiting = true;
        }
        me.invites();
        Ok(())
    }

    pub fn decline(&self, id: String) -> Result<()> {
        let me = &self.0;
        let a = me.account().ok_or_else(Problem::again)?;
        let i = me.invitation(&id)?;
        me.rt.block_on(a.decline(&i))?;
        me.await_notebook(i.notebook, None);
        lock(&me.sharing.invitations).retain(|x| x.id != i.id);
        Ok(())
    }

    /// Tell the others where this person is in the open notebook; `on` false: nowhere. `cursor`: in UTF-16 units of `text`.
    pub fn here(&self, on: bool, page: Option<String>, block: Option<String>, text: String, cursor: u32) {
        let me = &self.0;
        let Some(nb) = lock(&me.open).as_ref().and_then(|n| n.cloud()) else { return };
        if lock(&me.sharing.people).1.len() < 2 {
            return;
        }
        let at = text.char_indices().scan(0u32, |n, (i, c)| {
            let was = *n;
            *n += c.len_utf16() as u32;
            Some((was, i))
        });
        let at = at.into_iter().find(|(n, _)| *n >= cursor).map_or(text.len(), |(_, i)| i) as u32;
        let here = on.then(|| Here { page, block, anchor: at, head: at });
        if let Some(s) = &*lock(&me.signed) {
            s.engine.set_here(nb, here);
        }
    }

    /// The others who have the open notebook open now, once each.
    pub fn faces(&self) -> Vec<Face> {
        let people = lock(&self.0.sharing.people);
        let here = lock(&self.0.sharing.here);
        let mut out: Vec<Face> = Vec::new();
        for (i, (id, name)) in people.1.iter().enumerate() {
            if let Some((_, h)) = here.values().filter(|(a, _)| a == id).max_by_key(|(_, h)| (h.block.is_some(), h.page.is_some())) {
                out.push(Face { name: name.clone(), color: i as u32, page: h.page.clone(), block: h.block.clone(), head: h.head });
            }
        }
        out
    }
}
