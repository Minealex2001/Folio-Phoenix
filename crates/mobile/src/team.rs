//! The teams of the account, as in the desktop (`crates/app/src/cloud/team_ui.rs`; mockup `crates/ui/mockup/equipos/`):
//! making one, who is in it, inviting, answering an invitation, its notebooks and who enters them, and what happened in it.
//! What happens underneath, in `folio_sync::team`.

use folio_i18n::tr;
use folio_sync::team::{Access, Team, TeamDid, TeamEvent};
use folio_cloud_proto::wire::Role;
use folio_sync::{Account, TeamInvitation, TeamRole};

use super::share::{called, person, uuid};
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Duty {
    Admin,
    Editor,
    Reader,
}

impl Duty {
    fn of(r: TeamRole) -> Duty {
        match r {
            TeamRole::Admin => Duty::Admin,
            TeamRole::Editor => Duty::Editor,
            _ => Duty::Reader,
        }
    }

    fn role(self) -> TeamRole {
        match self {
            Duty::Admin => TeamRole::Admin,
            Duty::Editor => TeamRole::Editor,
            Duty::Reader => TeamRole::Reader,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Mate {
    pub account: String,
    pub name: String,
    pub email: Option<String>,
    pub duty: Duty,
    pub me: bool,
    pub code: String,
}

/// An invitation to the team nobody has answered, or that is not finished.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct CrewSent {
    pub id: String,
    pub email: Option<String>,
    pub duty: Duty,
    pub link: Option<String>,
    pub accepted: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct CrewBook {
    pub id: String,
    pub name: String,
    /// This person chooses a password of their own for it before entering ([`Folio::choose_crew_password`]).
    pub password: bool,
    /// They chose it: somebody who administrates has to open Folio.
    pub waiting: bool,
    /// Who of the team enters it.
    pub enter: Enter,
    /// Those with a role of their own in it.
    pub own: Vec<CrewOwn>,
    pub locked: bool,
    pub bytes: u64,
}

/// Who of the team enters one of its notebooks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Enter {
    Everybody,
    /// Everybody, to read.
    Readers,
    /// Only who is chosen.
    Chosen,
}

impl Enter {
    fn of(a: Access) -> Enter {
        match a {
            Access::Team => Enter::Everybody,
            Access::TeamRead => Enter::Readers,
            Access::Listed => Enter::Chosen,
        }
    }

    fn access(self) -> Access {
        match self {
            Enter::Everybody => Access::Team,
            Enter::Readers => Access::TeamRead,
            Enter::Chosen => Access::Listed,
        }
    }
}

/// Somebody of the team in one of its notebooks.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct CrewOwn {
    pub account: String,
    pub writes: bool,
}

/// Something that happened in the team, already said.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct CrewEvent {
    pub at_ms: i64,
    pub text: String,
    pub who: String,
}

/// A notebook of this person's that could be the team's.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct CrewCould {
    pub id: String,
    pub name: String,
    pub locked: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Crew {
    pub id: String,
    pub name: String,
    pub icon: String,
    /// This person administrates it.
    pub leads: bool,
    pub people: Vec<Mate>,
    pub sent: Vec<CrewSent>,
    pub books: Vec<CrewBook>,
    pub used: u64,
    pub room: u64,
    /// The space each one who edits adds.
    pub each: u64,
    pub editors: u32,
    /// How many may edit, if the plan says.
    pub seats: Option<u32>,
    /// This person may give it notebooks.
    pub gives: bool,
}

fn event_text(e: &TeamEvent) -> String {
    let who = person(e.who.as_deref());
    let whom = person(e.whom.as_deref());
    let (who, whom) = (who.as_str(), whom.as_str());
    let nb = e.notebook_name.clone().unwrap_or_else(|| tr!("cloud-set-list-unnamed"));
    let nb = nb.as_str();
    match e.what {
        TeamDid::Created => tr!("cloud-team-ev-created", who = who),
        TeamDid::Renamed => tr!("cloud-team-ev-renamed", who = who),
        TeamDid::Came => tr!("cloud-team-ev-came", who = if e.whom.is_some() { whom } else { who }),
        TeamDid::Left => tr!("cloud-team-ev-left", who = who),
        TeamDid::Removed => tr!("cloud-team-ev-removed", who = who, whom = whom),
        TeamDid::Role => {
            let role = match e.role {
                Some(TeamRole::Admin) => tr!("cloud-team-admin"),
                Some(TeamRole::Editor) => tr!("cloud-team-editor"),
                Some(TeamRole::Reader) => tr!("cloud-team-reader"),
                None => String::new(),
            };
            tr!("cloud-team-ev-role", who = who, whom = whom, role = role.as_str())
        }
        TeamDid::Moved => tr!("cloud-team-ev-moved", who = who, name = nb),
        TeamDid::Given => tr!("cloud-team-ev-given", who = who, whom = whom, name = nb),
        TeamDid::Access => tr!("cloud-team-ev-access", who = who, name = nb),
        TeamDid::Shared => tr!("cloud-team-ev-shared", who = who, whom = whom, name = nb),
        TeamDid::Unshared => tr!("cloud-team-ev-unshared", who = who, whom = whom, name = nb),
        TeamDid::Deleted => tr!("cloud-team-ev-deleted", who = who, name = nb),
    }
}

fn crew(a: &Account, t: Team) -> Crew {
    Crew {
        id: t.id.to_string(),
        name: t.name,
        icon: t.icon,
        leads: t.role == TeamRole::Admin,
        gives: t.role != TeamRole::Reader,
        people: t
            .people
            .into_iter()
            .map(|p| Mate { me: p.account == a.account, account: p.account.to_string(), name: called(p.name.as_deref(), p.email.as_deref()), email: p.email, duty: Duty::of(p.role), code: p.fingerprint })
            .collect(),
        sent: t.pending.into_iter().map(|p| CrewSent { id: p.id.to_string(), email: p.email, duty: Duty::of(p.role), link: p.link, accepted: p.accepted }).collect(),
        books: t
            .notebooks
            .into_iter()
            .map(|n| CrewBook {
                id: n.id.to_string(),
                name: n.name.unwrap_or_else(|| tr!("data-notebooks-synced-name")),
                password: n.needs_password,
                waiting: n.waiting,
                enter: Enter::of(n.access),
                own: n.people.iter().map(|(who, r)| CrewOwn { account: who.to_string(), writes: *r != Role::Reader }).collect(),
                locked: n.own_password,
                bytes: n.bytes,
            })
            .collect(),
        used: t.used_bytes,
        room: t.quota_bytes,
        each: t.per_person,
        editors: t.editors,
        seats: t.seats,
    }
}

/// What needs the password of the account, proven less than ten minutes ago.
async fn proven<T>(a: &Account, password: Option<String>, what: impl std::future::Future<Output = anyhow::Result<T>>) -> anyhow::Result<T> {
    if let Some(p) = password.map(Zeroizing::new) {
        a.confirm_password(p.as_bytes()).await?;
    }
    what.await
}

/// An invitation to a team.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct CrewInvited {
    pub id: String,
    pub name: String,
    pub icon: String,
    pub who: String,
    pub email: String,
    pub duty: Duty,
    pub people: u32,
    pub books: u32,
    pub waiting: bool,
}

fn invited(i: &TeamInvitation) -> CrewInvited {
    CrewInvited {
        id: i.id.to_string(),
        name: i.name.clone(),
        icon: i.icon.clone(),
        who: person(Some(&i.from)),
        email: i.from.clone(),
        duty: Duty::of(i.role),
        people: i.members,
        books: i.notebooks,
        waiting: i.waiting,
    }
}

impl Inner {
    fn crews(&self) -> Result<Arc<Account>> {
        self.account().ok_or_else(Problem::again)
    }

    fn crew_invitation(&self, id: &str) -> Result<TeamInvitation> {
        let id = uuid(id)?;
        Ok(lock(&self.sharing.crews).iter().find(|i| i.id == id).cloned().ok_or(folio_sync::AccountError::InvitationGone).map_err(anyhow::Error::from)?)
    }
}

/// Whether `link` invites to a team, and not to a notebook ([`Folio::invitation_of`]).
#[uniffi::export]
pub fn is_crew_link(link: String) -> bool {
    folio_sync::read_team_link(link.trim()).is_some()
}

#[uniffi::export]
impl Folio {
    pub fn crews(&self) -> Result<Vec<Crew>> {
        let me = &self.0;
        let a = me.crews()?;
        Ok(me.rt.block_on(a.teams())?.into_iter().map(|t| crew(&a, t)).collect())
    }

    /// Its id.
    pub fn make_crew(&self, name: String, icon: String) -> Result<String> {
        let me = &self.0;
        Ok(me.rt.block_on(me.crews()?.create_team(name.trim(), &icon))?.to_string())
    }

    pub fn rename_crew(&self, crew: String, name: String, icon: String) -> Result<()> {
        let me = &self.0;
        Ok(me.rt.block_on(me.crews()?.rename_team(uuid(&crew)?, name.trim(), &icon))?)
    }

    /// Only when it has no notebooks left.
    pub fn dissolve_crew(&self, crew: String) -> Result<()> {
        let me = &self.0;
        Ok(me.rt.block_on(me.crews()?.dissolve_team(uuid(&crew)?))?)
    }

    /// What happened in it, the last first. Only for who administrates it.
    pub fn crew_events(&self, crew: String) -> Result<Vec<CrewEvent>> {
        let me = &self.0;
        let all = me.rt.block_on(me.crews()?.team_activity(uuid(&crew)?))?;
        Ok(all.iter().map(|e| CrewEvent { at_ms: e.at_ms, text: event_text(e), who: person(e.who.as_deref()) }).collect())
    }

    /// The notebooks of this person that could be a team's.
    pub fn crew_could(&self) -> Result<Vec<CrewCould>> {
        let me = &self.0;
        let all = me.rt.block_on(me.crews()?.notebooks())?;
        Ok(all.into_iter().filter(|n| n.owned).map(|n| CrewCould { id: n.id.to_string(), name: n.name.unwrap_or_else(|| tr!("data-notebooks-synced-name")), locked: n.own_password }).collect())
    }

    /// The team's from now on. Without `password`, [`Problem::Confirm`] says when it is needed.
    pub fn bring_to_crew(&self, crew: String, book: String, name: String, password: Option<String>) -> Result<()> {
        let me = &self.0;
        let (a, nb, crew) = (me.crews()?, uuid(&book)?, uuid(&crew)?);
        me.rt.block_on(proven(&a, password, a.move_to_team(nb, None, crew, &name, Access::Team, &[])))?;
        me.invites();
        Ok(())
    }

    /// To somebody who is in it. As [`Folio::bring_to_crew`] with the password.
    pub fn give_from_crew(&self, crew: String, book: String, account: String, password: Option<String>) -> Result<()> {
        let me = &self.0;
        let (a, nb, crew, to) = (me.crews()?, uuid(&book)?, uuid(&crew)?, uuid(&account)?);
        me.rt.block_on(proven(&a, password, a.give_from_team(crew, nb, to)))?;
        me.invites();
        Ok(())
    }

    /// Who enters a notebook of the team, and who with a role of their own.
    pub fn crew_enter(&self, crew: String, book: String, enter: Enter, own: Vec<CrewOwn>) -> Result<()> {
        let me = &self.0;
        let a = me.crews()?;
        let mut people = own.iter().map(|o| Ok((uuid(&o.account)?, if o.writes { Role::Editor } else { Role::Reader }))).collect::<Result<Vec<_>>>()?;
        // Who says so stays in.
        if enter == Enter::Chosen && !people.iter().any(|(who, _)| *who == a.account) {
            people.push((a.account, Role::Editor));
        }
        Ok(me.rt.block_on(a.set_access(uuid(&crew)?, uuid(&book)?, enter.access(), &people))?)
    }

    /// Invite `email`, or whoever has the link this returns.
    pub fn invite_to_crew(&self, crew: String, email: Option<String>, duty: Duty) -> Result<String> {
        let me = &self.0;
        Ok(me.rt.block_on(me.crews()?.invite_to_team(uuid(&crew)?, email.as_deref().map(str::trim), duty.role()))?)
    }

    pub fn withdraw_from_crew(&self, crew: String, id: String) -> Result<()> {
        let me = &self.0;
        Ok(me.rt.block_on(me.crews()?.withdraw_team_invite(uuid(&crew)?, uuid(&id)?))?)
    }

    pub fn set_duty(&self, crew: String, account: String, duty: Duty) -> Result<()> {
        let me = &self.0;
        Ok(me.rt.block_on(me.crews()?.set_team_role(uuid(&crew)?, uuid(&account)?, duty.role()))?)
    }

    /// Out of the team and of all its notebooks.
    pub fn remove_from_crew(&self, crew: String, account: String) -> Result<()> {
        let me = &self.0;
        Ok(me.rt.block_on(me.crews()?.remove_from_team(uuid(&crew)?, uuid(&account)?))?)
    }

    pub fn leave_crew(&self, crew: String) -> Result<()> {
        let me = &self.0;
        Ok(me.rt.block_on(me.crews()?.leave_team(uuid(&crew)?))?)
    }

    pub fn choose_crew_password(&self, book: String, password: String) -> Result<()> {
        let me = &self.0;
        let password = Zeroizing::new(password);
        me.rt.block_on(me.crews()?.choose_team_password(uuid(&book)?, password.as_bytes(), false))?;
        me.invites();
        Ok(())
    }

    /// As they were when last read.
    pub fn crew_invitations(&self) -> Vec<CrewInvited> {
        lock(&self.0.sharing.crews).iter().map(invited).collect()
    }

    /// The invitation of a link somebody sent ([`is_crew_link`]).
    pub fn crew_invitation_of(&self, link: String) -> Result<CrewInvited> {
        let me = &self.0;
        let i = me.rt.block_on(me.crews()?.team_invitation_of(link.trim()))?;
        let mut all = lock(&me.sharing.crews);
        all.retain(|x| x.id != i.id);
        all.push(i.clone());
        Ok(invited(&i))
    }

    pub fn answer_crew(&self, id: String, yes: bool) -> Result<()> {
        let me = &self.0;
        let a = me.crews()?;
        let i = me.crew_invitation(&id)?;
        me.rt.block_on(async { if yes { a.accept_team(&i).await } else { a.decline_team(&i).await } })?;
        let mut all = lock(&me.sharing.crews);
        if yes {
            all.iter_mut().filter(|x| x.id == i.id).for_each(|x| x.waiting = true);
        } else {
            all.retain(|x| x.id != i.id);
        }
        drop(all);
        me.invites();
        Ok(())
    }
}
