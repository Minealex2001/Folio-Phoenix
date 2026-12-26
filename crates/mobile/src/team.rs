//! The teams of the account, as in the desktop (`crates/app/src/cloud/team_ui.rs`; mockup `crates/ui/mockup/equipos/`):
//! who is in each, inviting, answering an invitation and leaving. Making one, and putting notebooks in it, is done in a
//! computer. What happens underneath, in `folio_sync::team`.

use folio_i18n::tr;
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
        Ok(me
            .rt
            .block_on(a.teams())?
            .into_iter()
            .map(|t| Crew {
                id: t.id.to_string(),
                name: t.name,
                icon: t.icon,
                leads: t.role == TeamRole::Admin,
                people: t
                    .people
                    .into_iter()
                    .map(|p| Mate { me: p.account == a.account, account: p.account.to_string(), name: called(p.name.as_deref(), p.email.as_deref()), email: p.email, duty: Duty::of(p.role), code: p.fingerprint })
                    .collect(),
                sent: t.pending.into_iter().map(|p| CrewSent { id: p.id.to_string(), email: p.email, duty: Duty::of(p.role), link: p.link, accepted: p.accepted }).collect(),
                books: t
                    .notebooks
                    .into_iter()
                    .map(|n| CrewBook { id: n.id.to_string(), name: n.name.unwrap_or_else(|| tr!("data-notebooks-synced-name")), password: n.needs_password, waiting: n.waiting })
                    .collect(),
                used: t.used_bytes,
                room: t.quota_bytes,
            })
            .collect())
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
