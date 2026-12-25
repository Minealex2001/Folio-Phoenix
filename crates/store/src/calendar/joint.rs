//! The calendars people show to everybody in a shared notebook (Folio Cloud C7).
//!
//! The accounts and subscriptions of a person are theirs alone (`crdt/own.rs`). Whoever administrates the notebook may let
//! people show some to the others: each chooses which, and none is shown until then. A row of `cal_joint` per calendar shown
//! says whose it is and which file has its events; the row [`ALLOWED`] says that it may be done. They travel in the document of
//! the calendars (`crdt/rec.rs`), and the files as attachments of the notebook, for all to open.
//!
//! - Only when, where and what an event is: no notes, people, links or reminders, and no tasks.
//! - On the others' devices it is a source of provider [`CAL_JOINT`], read only. Its color and whether it is seen are of each one.
//! - What says whose a calendar is counts only if that person wrote it.
//! - Not allowed any more: every row goes, and nobody shows anything until they choose again.

use std::collections::HashSet;

use anyhow::{Context as _, Result, bail};
use folio_core::calendar::{ItemData, SyncStatus};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

use super::{EVENTS_MAX, bounds, delete_source, sync_to_json};
use crate::Store;
use crate::roles::Action;

/// The provider of what others show here: it is shown, never read.
pub const CAL_JOINT: &str = "joint";
/// The row that lets people show theirs.
pub(crate) const ALLOWED: &str = "*";
const VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct File {
    v: u32,
    source: String,
    events: Vec<(String, ItemData)>,
}

/// What a calendar shown has, as a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JointEvents {
    pub source: String,
    /// SHA-256 of what it says, in hex.
    pub digest: String,
    /// When it was read (ms).
    pub at: i64,
}

fn local_id(source: &str) -> String {
    format!("{CAL_JOINT}:{source}")
}

/// Is `id` a source of [`CAL_JOINT`]?
pub(crate) fn is_joint(id: &str) -> bool {
    id.strip_prefix(CAL_JOINT).is_some_and(|r| r.starts_with(':'))
}

pub(crate) fn allowed(conn: &Connection) -> Result<bool> {
    Ok(conn.prepare_cached("SELECT EXISTS (SELECT 1 FROM cal_joint WHERE id = ?1)")?.query_row([ALLOWED], |r| r.get(0))?)
}

/// Make the sources of [`CAL_JOINT`] those that others show now. Whether anything changed.
pub(crate) fn settle(conn: &Connection, me: &str) -> Result<bool> {
    let shown: Vec<(String, String, String, String)> = if allowed(conn)? {
        conn.prepare_cached(
            "SELECT j.id, j.member, j.name, j.color FROM cal_joint j JOIN members m ON m.member_id = j.member AND m.removed_at IS NULL
              WHERE j.id <> ?1 AND j.member <> ?2 ORDER BY j.id",
        )?
        .query_map([ALLOWED, me], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<rusqlite::Result<_>>()?
    } else {
        Vec::new()
    };
    let there: Vec<(String, String, String)> = conn
        .prepare_cached("SELECT id, name, COALESCE(json_extract(config, '$.by'), '') FROM cal_sources WHERE provider = ?1")?
        .query_map([CAL_JOINT], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let keep: HashSet<String> = shown.iter().map(|s| local_id(&s.0)).collect();
    let mut changed = false;
    for (id, ..) in there.iter().filter(|t| !keep.contains(&t.0)) {
        delete_source(conn, id)?;
        changed = true;
    }
    for (source, member, name, color) in shown {
        let id = local_id(&source);
        match there.iter().find(|t| t.0 == id) {
            Some(t) if t.1 == name && t.2 == member => continue,
            Some(_) => {
                conn.execute("UPDATE cal_sources SET name = ?2, config = json_set(config, '$.by', ?3) WHERE id = ?1", params![id, name, member])?;
            }
            None => {
                conn.execute(
                    "INSERT INTO cal_sources(id, provider, name, config, color, visible, interval_min, sort, created_at) VALUES (?1, ?2, ?3, json_object('by', ?4), ?5, 1, 0, 1000000, ?6)",
                    params![id, CAL_JOINT, name, member, color, crate::store::now_ms()],
                )?;
            }
        }
        changed = true;
    }
    Ok(changed)
}

impl Store {
    /// Whether people may show their calendars here.
    pub fn cal_joint_allowed(&self) -> Result<bool> {
        allowed(&self.conn)
    }

    /// Let people show their calendars to the others, or stop: then nobody shows any.
    pub fn cal_joint_allow(&mut self, on: bool) -> Result<()> {
        self.require(Action::ManageNotebookSettings)?;
        let me = self.actor.member.clone();
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if on {
            tx.execute("INSERT INTO cal_joint(id, member, name, color, digest, at) VALUES (?1, ?2, '', '', '', 0) ON CONFLICT DO NOTHING", [ALLOWED, &me])?;
        } else {
            tx.execute("DELETE FROM cal_joint", [])?;
            tx.execute("UPDATE cal_sources SET config = json_remove(config, '$.joint') WHERE json_extract(config, '$.joint') = 1", [])?;
        }
        settle(&tx, &me)?;
        crate::crdt::commit(tx, &mut self.crdt)
    }

    /// The calendars this person shows here.
    pub fn cal_joint_mine(&self) -> Result<HashSet<String>> {
        let mut st = self.conn.prepare_cached("SELECT id FROM cal_sources WHERE provider <> ?1 AND json_extract(config, '$.joint') = 1")?;
        let v = st.query_map([CAL_JOINT], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// Show one of this person's calendars to the others, or stop.
    pub fn cal_joint_show(&mut self, source: &str, on: bool) -> Result<()> {
        self.require(Action::OwnCalendars)?;
        self.require(Action::Edit)?;
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if on {
            if !allowed(&tx)? {
                bail!("nobody may show calendars in this notebook");
            }
            tx.execute("UPDATE cal_sources SET config = json_set(config, '$.joint', json('true')) WHERE id = ?1 AND provider <> ?2", [source, CAL_JOINT])?;
        } else {
            tx.execute("UPDATE cal_sources SET config = json_remove(config, '$.joint') WHERE id = ?1", [source])?;
            tx.execute("DELETE FROM cal_joint WHERE id = ?1", [source])?;
        }
        crate::crdt::commit(tx, &mut self.crdt)
    }

    /// Before each turn: what others show is here, and what is no longer allowed is not chosen any more.
    pub fn sync_joint_settle(&mut self) -> Result<bool> {
        self.require(Action::DerivedIndex)?;
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let changed = settle(&tx, &self.actor.member)?;
        if !allowed(&tx)? {
            tx.execute("UPDATE cal_sources SET config = json_remove(config, '$.joint') WHERE json_extract(config, '$.joint') = 1", [])?;
        }
        tx.commit()?;
        Ok(changed)
    }

    /// The next calendar of this person to send, with what its file says. `skip`: those that failed a moment ago.
    pub fn sync_joint_send(&mut self, skip: &HashSet<String>) -> Result<Option<(JointEvents, Vec<u8>)>> {
        self.require(Action::DerivedIndex)?;
        if !self.may(Action::Edit) || !allowed(&self.conn)? {
            return Ok(None);
        }
        let rows: Vec<(String, i64, String, Option<(String, String)>)> = self
            .conn
            .prepare_cached(
                "SELECT s.id, s.last_ok_ms, s.name, j.digest, j.name FROM cal_sources s LEFT JOIN cal_joint j ON j.id = s.id
                  WHERE s.provider <> ?1 AND json_extract(s.config, '$.joint') = 1 AND s.last_ok_ms IS NOT NULL
                    AND (j.id IS NULL OR j.digest = '' OR s.last_ok_ms > COALESCE(j.seen, j.at) OR j.name <> s.name)
                  ORDER BY s.id",
            )?
            .query_map([CAL_JOINT], |r| {
                let had = r.get::<_, Option<String>>(3)?.map(|d| Ok::<_, rusqlite::Error>((d, r.get(4)?))).transpose()?;
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, had))
            })?
            .collect::<rusqlite::Result<_>>()?;
        for (source, at, name, had) in rows.into_iter().filter(|r| !skip.contains(&r.0)) {
            let mut events = Vec::new();
            {
                let mut st = self.conn.prepare_cached("SELECT external_id, data FROM cal_source_items WHERE source_id = ?1 AND kind = 'event' ORDER BY external_id")?;
                let mut rows = st.query([&source])?;
                while let Some(r) = rows.next()? {
                    let Ok(d) = serde_json::from_str::<ItemData>(&r.get::<_, String>(1)?) else { continue };
                    events.push((r.get(0)?, ItemData { notes: String::new(), url: None, alarms: Vec::new(), attendees: Vec::new(), raw: None, ..d }));
                }
            }
            let content = serde_json::to_vec(&File { v: VERSION, source: source.clone(), events })?;
            let digest = super::shared::digest(&content);
            let same = had.as_ref().is_some_and(|h| h.0 == digest);
            if content.len() > EVENTS_MAX {
                folio_log::warn("calendar: too big to show to others", &[("source", folio_log::text(&source)), ("bytes", content.len().into())]);
                continue;
            }
            if !same {
                return Ok(Some((JointEvents { source, digest, at }, content)));
            }
            // The same events: nothing to tell unless its name changed.
            self.conn.execute("UPDATE cal_joint SET seen = ?2 WHERE id = ?1", params![source, at])?;
            if had.is_some_and(|h| h.1 != name) {
                let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
                tx.execute("UPDATE cal_joint SET name = ?2 WHERE id = ?1", [&source, &name])?;
                crate::crdt::commit(tx, &mut self.crdt)?;
            }
        }
        Ok(None)
    }

    /// The server has the file: the others may know.
    pub fn sync_joint_sent(&mut self, e: &JointEvents) -> Result<()> {
        self.require(Action::Edit)?;
        let me = self.actor.member.clone();
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        // (not if it is no longer shown, or allowed)
        if allowed(&tx)? {
            tx.execute(
                "INSERT INTO cal_joint(id, member, name, color, digest, at) SELECT id, ?2, name, color, ?3, ?4 FROM cal_sources WHERE id = ?1 AND json_extract(config, '$.joint') = 1
                 ON CONFLICT(id) DO UPDATE SET member = ?2, name = excluded.name, color = excluded.color, digest = ?3, at = ?4",
                params![e.source, me, e.digest, e.at],
            )?;
        }
        crate::crdt::commit(tx, &mut self.crdt)
    }

    /// The next calendar of somebody else that has something new.
    pub fn sync_joint_want(&self, skip: &HashSet<String>) -> Result<Option<JointEvents>> {
        self.require(Action::Read)?;
        let mut st = self.conn.prepare_cached(
            "SELECT j.id, j.digest, j.at FROM cal_joint j JOIN cal_sources s ON s.id = ?1 || ':' || j.id
              WHERE j.digest <> '' AND json_extract(s.config, '$.digest') IS NOT j.digest ORDER BY j.id",
        )?;
        let rows = st.query_map([CAL_JOINT], |r| Ok(JointEvents { source: r.get(0)?, digest: r.get(1)?, at: r.get(2)? }))?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows.into_iter().find(|e| !skip.contains(&e.source)))
    }

    /// Show what the file of `e` says.
    pub fn sync_joint_take(&mut self, e: &JointEvents, content: &[u8]) -> Result<()> {
        self.require(Action::DerivedIndex)?;
        if super::shared::digest(content) != e.digest {
            bail!("not the file that was named");
        }
        let f: File = serde_json::from_slice(content).context("the file of a calendar")?;
        if f.v != VERSION || f.source != e.source {
            bail!("the file of another calendar or version");
        }
        let id = local_id(&e.source);
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let there: Option<i64> = tx.query_row("SELECT 1 FROM cal_sources WHERE id = ?1", [&id], |r| r.get(0)).optional()?;
        if there.is_none() {
            return Ok(());
        }
        let keep: HashSet<&str> = f.events.iter().map(|e| e.0.as_str()).collect();
        let had: Vec<(String, String)> =
            tx.prepare_cached("SELECT external_id, data FROM cal_source_items WHERE source_id = ?1")?.query_map([&id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        for (x, _) in had.iter().filter(|h| !keep.contains(h.0.as_str())) {
            tx.prepare_cached("DELETE FROM cal_source_items WHERE source_id = ?1 AND external_id = ?2")?.execute([&id, x])?;
        }
        let had: std::collections::HashMap<String, String> = had.into_iter().collect();
        for (x, d) in &f.events {
            if !crate::crdt::rec::sane_item(d) {
                continue;
            }
            // Only what changed: Quill reads each of them again.
            let data = serde_json::to_string(d)?;
            if had.get(x) == Some(&data) {
                continue;
            }
            let (first, last) = bounds(d);
            tx.prepare_cached(
                "INSERT OR REPLACE INTO cal_source_items(source_id, external_id, kind, first_day, last_day, editable, sync, data) VALUES (?1, ?2, 'event', ?3, ?4, 0, ?5, ?6)",
            )?
            .execute(params![id, x, first, last, sync_to_json(&SyncStatus::Synced), data])?;
        }
        tx.execute("UPDATE cal_sources SET last_ok_ms = ?2, config = json_set(config, '$.digest', ?3) WHERE id = ?1", params![id, e.at, e.digest])?;
        tx.commit()?;
        Ok(())
    }

    /// The files of the calendars shown: all of them are in use, whoever sent them.
    pub fn sync_joint_used(&self) -> Result<Vec<JointEvents>> {
        self.require(Action::Read)?;
        let mut st = self.conn.prepare_cached("SELECT id, digest, at FROM cal_joint WHERE digest <> ''")?;
        let v = st.query_map([], |r| Ok(JointEvents { source: r.get(0)?, digest: r.get(1)?, at: r.get(2)? }))?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// The server no longer has them: those of this person go again.
    pub fn sync_joint_gone(&mut self, sources: &[String]) -> Result<()> {
        self.require(Action::Edit)?;
        let me = self.actor.member.clone();
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        for s in sources {
            tx.execute("UPDATE cal_joint SET digest = '' WHERE id = ?1 AND member = ?2", [s, &me])?;
        }
        crate::crdt::commit(tx, &mut self.crdt)
    }
}
