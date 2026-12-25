//! Members of a notebook and their roles (table `members`, format 11; docs/PLAN_FOLIO_CLOUD.md 4.4).
//!
//! Invariants kept here: exactly one active owner; the owner changes only through
//! [`Store::transfer_ownership`]; the owner can neither be removed nor leave; a removed member keeps
//! its row (`removed_at`) so the history still names it, and loses every write right.

use anyhow::{Result, bail};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

use crate::roles::{Action, Role};
use crate::store::{Store, log_op, now_ms};

/// One row of `members`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    pub member_id: String,
    pub role: Role,
    pub name: Option<String>,
    /// Public signing key of the member's account (none for `local`).
    pub sign_key: Option<Vec<u8>>,
    pub added_by: Option<String>,
    pub added_at: i64,
    /// When it was removed or left (`None`: active).
    pub removed_at: Option<i64>,
}

/// The active role of `member` (`None`: not in the table, removed, or an unknown role).
pub(crate) fn role_of(conn: &Connection, member: &str) -> Result<Option<Role>> {
    let r: Option<String> = conn
        .query_row("SELECT role FROM members WHERE member_id = ?1 AND removed_at IS NULL", [member], |r| r.get(0))
        .optional()?;
    Ok(r.as_deref().and_then(Role::parse))
}

fn member_from_row(r: &rusqlite::Row) -> rusqlite::Result<Member> {
    let role: String = r.get(1)?;
    Ok(Member {
        member_id: r.get(0)?,
        // An unknown role (a newer build) reads as the weakest one.
        role: Role::parse(&role).unwrap_or(Role::Reader),
        name: r.get(2)?,
        sign_key: r.get(3)?,
        added_by: r.get(4)?,
        added_at: r.get(5)?,
        removed_at: r.get(6)?,
    })
}

const MEMBER_COLS: &str = "member_id, role, name, sign_key, added_by, added_at, removed_at";

impl Store {
    /// Every member, active and removed, owner first then by when they were added.
    pub fn members(&self) -> Result<Vec<Member>> {
        let mut st = self.conn.prepare_cached(&format!(
            "SELECT {MEMBER_COLS} FROM members ORDER BY removed_at IS NOT NULL, role <> 'owner', added_at, member_id"
        ))?;
        let rows = st.query_map([], member_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// One member (active or removed).
    pub fn member(&self, member_id: &str) -> Result<Option<Member>> {
        Ok(self
            .conn
            .query_row(&format!("SELECT {MEMBER_COLS} FROM members WHERE member_id = ?1"), [member_id], member_from_row)
            .optional()?)
    }

    /// Add a member as editor or reader (an owner is made only by [`Store::transfer_ownership`]).
    /// A removed member can be added again.
    pub fn add_member(&mut self, member_id: &str, role: Role, name: Option<&str>, sign_key: Option<&[u8]>) -> Result<()> {
        self.require(Action::ManageMembers)?;
        if member_id.is_empty() {
            bail!("member id must not be empty");
        }
        if role == Role::Owner {
            bail!("a notebook has one owner: use transfer_ownership");
        }
        let actor = self.actor.clone();
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let existing: Option<Option<i64>> = tx
            .query_row("SELECT removed_at FROM members WHERE member_id = ?1", [member_id], |r| r.get(0))
            .optional()?;
        match existing {
            Some(None) => bail!("already a member"),
            Some(Some(_)) => {
                tx.execute(
                    "UPDATE members SET role = ?2, name = COALESCE(?3, name), sign_key = COALESCE(?4, sign_key), added_by = ?5, added_at = ?6, removed_at = NULL WHERE member_id = ?1",
                    params![member_id, role.as_str(), name, sign_key, actor.member, now_ms()],
                )?;
            }
            None => {
                tx.execute(
                    "INSERT INTO members(member_id, role, name, sign_key, added_by, added_at, removed_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL)",
                    params![member_id, role.as_str(), name, sign_key, actor.member, now_ms()],
                )?;
            }
        }
        log_op(&tx, &actor, None, None, "member.add", Some(&serde_json::json!({ "member": member_id, "role": role.as_str() }).to_string()))?;
        tx.commit()?;
        self.refresh_role()
    }

    /// Change an active member's role to editor or reader. The owner's role changes only by transferring.
    pub fn set_role(&mut self, member_id: &str, role: Role) -> Result<()> {
        self.require(Action::ManageMembers)?;
        if role == Role::Owner {
            bail!("a notebook has one owner: use transfer_ownership");
        }
        let actor = self.actor.clone();
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        match role_of(&tx, member_id)? {
            None => bail!("not an active member"),
            Some(Role::Owner) => bail!("the owner's role changes only by transferring ownership"),
            Some(_) => {}
        }
        tx.execute("UPDATE members SET role = ?2 WHERE member_id = ?1", params![member_id, role.as_str()])?;
        log_op(&tx, &actor, None, None, "member.role", Some(&serde_json::json!({ "member": member_id, "role": role.as_str() }).to_string()))?;
        tx.commit()?;
        self.refresh_role()
    }

    /// Remove an active member (not the owner). Its row stays, marked removed.
    pub fn remove_member(&mut self, member_id: &str) -> Result<()> {
        self.require(Action::ManageMembers)?;
        let actor = self.actor.clone();
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        match role_of(&tx, member_id)? {
            None => bail!("not an active member"),
            Some(Role::Owner) => bail!("the owner cannot be removed: transfer ownership first"),
            Some(_) => {}
        }
        tx.execute("UPDATE members SET removed_at = ?2 WHERE member_id = ?1", params![member_id, now_ms()])?;
        log_op(&tx, &actor, None, None, "member.remove", Some(&serde_json::json!({ "member": member_id }).to_string()))?;
        tx.commit()?;
        self.refresh_role()
    }

    /// This handle's member leaves the notebook (editors and readers; the owner transfers first).
    pub fn leave(&mut self) -> Result<()> {
        self.require(Action::Leave)?;
        let actor = self.actor.clone();
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute("UPDATE members SET removed_at = ?2 WHERE member_id = ?1 AND removed_at IS NULL", params![actor.member, now_ms()])?;
        log_op(&tx, &actor, None, None, "member.leave", None)?;
        tx.commit()?;
        self.refresh_role()
    }

    /// Make the active member `to` the owner; the current owner (this handle's member) becomes an editor.
    pub fn transfer_ownership(&mut self, to: &str) -> Result<()> {
        self.require(Action::ManageMembers)?;
        let actor = self.actor.clone();
        if to == actor.member {
            bail!("already the owner");
        }
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if role_of(&tx, to)?.is_none() {
            bail!("not an active member");
        }
        tx.execute("UPDATE members SET role = 'editor' WHERE role = 'owner' AND removed_at IS NULL", [])?;
        tx.execute("UPDATE members SET role = 'owner' WHERE member_id = ?1", [to])?;
        let owners: i64 = tx.query_row("SELECT COUNT(*) FROM members WHERE role = 'owner' AND removed_at IS NULL", [], |r| r.get(0))?;
        if owners != 1 {
            bail!("ownership transfer would leave {owners} owners");
        }
        log_op(&tx, &actor, None, None, "member.transfer", Some(&serde_json::json!({ "to": to }).to_string()))?;
        tx.commit()?;
        self.refresh_role()
    }
}
