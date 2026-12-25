//! What each calendar of an account or a subscription brought, between the devices of its person (Folio Cloud C5d).
//!
//! Reading a calendar needs its password, or an address a browser is not let into. So the device that reads one shares
//! what it read: a file on the server with its items, sealed for its person ([`Store::sync_seal_own`]), and in their
//! document of calendars (`crdt/own.rs`) which file it is and when the calendar was read. The others show that until
//! they read it themselves: the web never does.
//!
//! - The file's id comes from what it says, so two computers that read the same calendar make one file.
//! - It goes before the document names it, and only when something changed. The time, once an hour ([`AGE_MS`]).
//! - What a device read by itself is only replaced by something read an hour later: it has no way in any more, or it
//!   was off. Then its next read is a whole one (`sync_state`).
//! - With changes waiting to be sent, or in conflict, a calendar is neither shared nor replaced.
//! - The calendars of the operating system stay on their computer unless the person shares them
//!   ([`Store::cal_account_share`]).

use std::collections::{BTreeMap, HashSet};

use anyhow::{Context as _, Result, bail};
use rusqlite::{params};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::Store;
use crate::calendar::{bounds, kind_str, sync_to_json};
use crate::crdt::own;
use crate::roles::Action;
use folio_core::calendar::{ItemData, ItemKind, SyncStatus};

/// How much later something shared must have been read to take the place of what was read here, and how often the
/// time of a calendar that does not change is told.
const AGE_MS: i64 = 3_600_000;
/// More than this is not shared.
pub const EVENTS_MAX: usize = 24 << 20;
const VERSION: u32 = 1;
/// In the config of the system's account: its calendars are seen on the person's other devices.
pub(crate) const SHARE: &str = "share";
/// Whether the calendar `s` may leave this computer.
pub(crate) const MAY_SHARE: &str = "(s.provider NOT IN ('system', 'joint') OR EXISTS (SELECT 1 FROM cal_accounts a WHERE a.id = s.account_id AND json_extract(a.config, '$.share') = 1))";
/// The provider of the system's calendars of another computer: they are shown, never read.
pub const CAL_SYSTEM_FAR: &str = "system-far";

#[derive(Serialize, Deserialize)]
struct File {
    v: u32,
    source: String,
    items: Vec<Item>,
}

/// An item, with its JSON as it is kept.
#[derive(Serialize, Deserialize, PartialEq)]
struct Item {
    id: String,
    task: bool,
    editable: bool,
    etag: Option<String>,
    data: String,
}

/// What a calendar brought, as a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SharedEvents {
    pub source: String,
    pub digest: String,
    /// Its id on the server.
    pub file: String,
    /// When it was read (ms).
    pub at: i64,
}

pub(super) fn digest(b: &[u8]) -> String {
    Sha256::digest(b).iter().map(|b| format!("{b:02x}")).collect()
}

impl Store {
    /// Show the calendars of this computer's system on the person's other devices, or stop: then they go from there.
    pub fn cal_account_share(&mut self, account: &str, on: bool) -> Result<()> {
        self.require(Action::OwnCalendars)?;
        let tx = self.conn.transaction()?;
        tx.execute("UPDATE cal_accounts SET config = json_set(config, '$.share', json(?2)) WHERE id = ?1", params![account, if on { "true" } else { "false" }])?;
        // Its calendars go, or are taken back, with it.
        tx.execute("INSERT INTO crdt_dirty_own SELECT 'c', 'source', id FROM cal_sources WHERE account_id = ?1 ON CONFLICT DO NOTHING", [account])?;
        if !on {
            tx.execute("DELETE FROM cal_shared WHERE source_id IN (SELECT id FROM cal_sources WHERE account_id = ?1)", [account])?;
        }
        tx.commit()?;
        Ok(())
    }

    fn shared_items(&self, source: &str) -> Result<Vec<Item>> {
        let mut st = self.conn.prepare_cached("SELECT external_id, kind, editable, etag, data FROM cal_source_items WHERE source_id = ?1 ORDER BY external_id")?;
        let rows = st.query_map([source], |r| Ok(Item { id: r.get(0)?, task: r.get::<_, String>(1)? == "task", editable: r.get::<_, i64>(2)? != 0, etag: r.get(3)?, data: r.get(4)? }))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The next calendar to share, with what the file says. `skip`: those that failed a moment ago.
    pub fn sync_events_send(&mut self, skip: &HashSet<String>) -> Result<Option<(SharedEvents, Vec<u8>)>> {
        self.require(Action::DerivedIndex)?;
        if !own::has_key(&self.crdt) {
            return Ok(None);
        }
        #[allow(clippy::type_complexity)]
        let rows: Vec<(String, i64, Option<String>, Option<i64>, Option<String>, Option<i64>, Option<i64>)> = self
            .conn
            .prepare_cached(&format!(
                "SELECT s.id, s.last_ok_ms, c.digest, c.at, c.sent, c.took, c.seen FROM cal_sources s LEFT JOIN cal_shared c ON c.source_id = s.id
                  WHERE {MAY_SHARE} AND s.last_ok_ms IS NOT NULL AND NOT EXISTS (SELECT 1 FROM cal_outbox o WHERE o.source_id = s.id)
                  ORDER BY s.id",
            ))?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)))?
            .collect::<rusqlite::Result<_>>()?;
        for (source, ok, says, at, sent, took, seen) in rows {
            // Nothing read since it was last looked at.
            if skip.contains(&source) || (seen == Some(ok) && sent.is_some()) {
                continue;
            }
            let content = serde_json::to_vec(&File { v: VERSION, source: source.clone(), items: self.shared_items(&source)? })?;
            let d = digest(&content);
            let same = says.as_deref() == Some(&d);
            // What is here was already told, and another computer reads it some other way: do not take turns at it.
            let told = sent.as_deref() == Some(&d);
            let mine = took != Some(ok) && at.is_none_or(|at| ok - at > if told { AGE_MS } else { 0 });
            if content.len() <= EVENTS_MAX && (!told || !same) && (same || mine) {
                let file = own::events_file(&self.crdt, &d)?;
                // The time goes on only if it was read here.
                let at = if mine { ok } else { at.unwrap_or(ok) };
                return Ok(Some((SharedEvents { source, digest: d, file, at }, content)));
            }
            if content.len() > EVENTS_MAX {
                folio_log::warn("calendar: too big to share between devices", &[("source", folio_log::text(&source)), ("bytes", content.len().into())]);
            }
            self.conn.execute(
                "INSERT INTO cal_shared(source_id, sent, seen) VALUES (?1, '', ?2)
                 ON CONFLICT(source_id) DO UPDATE SET seen = ?2, sent = COALESCE(sent, '')",
                params![source, ok],
            )?;
            if same && mine {
                self.conn.execute("UPDATE cal_shared SET at = ?2 WHERE source_id = ?1", params![source, ok])?;
            }
        }
        Ok(None)
    }

    /// The server has the file: the document says so from now on.
    pub fn sync_events_sent(&mut self, e: &SharedEvents) -> Result<()> {
        self.require(Action::DerivedIndex)?;
        // `seen`: not if the calendar was read again meanwhile.
        self.conn.execute(
            // (nor if it is gone, or no longer shared)
            &format!(
                "INSERT INTO cal_shared(source_id, digest, at, sent, seen) SELECT ?1, ?2, ?3, ?2, ?3 WHERE EXISTS (SELECT 1 FROM cal_sources s WHERE s.id = ?1 AND {MAY_SHARE})
                 ON CONFLICT(source_id) DO UPDATE SET digest = ?2, at = ?3, sent = ?2, seen = ?3"
            ),
            params![e.source, e.digest, e.at],
        )?;
        Ok(())
    }

    /// The next calendar another device read later than this one. `bool`: what it brought is what is here, so there is
    /// nothing to fetch.
    pub fn sync_events_want(&self, skip: &HashSet<String>) -> Result<Option<(SharedEvents, bool)>> {
        self.require(Action::Read)?;
        if !own::has_key(&self.crdt) {
            return Ok(None);
        }
        let mut st = self.conn.prepare_cached(
            "SELECT s.id, c.digest, c.at, COALESCE(c.took = s.last_ok_ms AND c.sent = c.digest, 0) FROM cal_shared c JOIN cal_sources s ON s.id = c.source_id
              WHERE c.digest IS NOT NULL AND c.at IS NOT NULL AND s.provider <> 'system'
                AND (s.last_ok_ms IS NULL OR (c.took = s.last_ok_ms AND (c.at > c.took OR c.digest IS NOT c.sent)) OR c.at >= s.last_ok_ms + ?1)
                AND NOT EXISTS (SELECT 1 FROM cal_outbox o WHERE o.source_id = s.id)
              ORDER BY s.id",
        )?;
        let rows: Vec<(String, String, i64, bool)> = st.query_map([AGE_MS], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<rusqlite::Result<_>>()?;
        match rows.into_iter().find(|r| !skip.contains(&r.0)) {
            Some((source, digest, at, have)) => {
                let file = own::events_file(&self.crdt, &digest)?;
                Ok(Some((SharedEvents { source, digest, file, at }, have)))
            }
            None => Ok(None),
        }
    }

    /// Show what another device read. `content`: the file, open; `None`: what is here already says the same.
    pub fn sync_events_take(&mut self, e: &SharedEvents, content: Option<&[u8]>) -> Result<()> {
        self.require(Action::DerivedIndex)?;
        let mut new: Option<BTreeMap<String, Item>> = None;
        if let Some(c) = content {
            if digest(c) != e.digest {
                bail!("not the file the document names");
            }
            let f: File = serde_json::from_slice(c).context("a calendar's file")?;
            if f.v != VERSION || f.source != e.source {
                bail!("the file of another calendar or version");
            }
            new = Some(f.items.into_iter().map(|i| (i.id.clone(), i)).collect());
        }
        let old: BTreeMap<String, Item> = if new.is_some() { self.shared_items(&e.source)?.into_iter().map(|i| (i.id.clone(), i)).collect() } else { BTreeMap::new() };
        let tx = self.conn.transaction()?;
        // Changed here while it came: it is looked at again.
        let waiting: bool = tx.query_row("SELECT EXISTS (SELECT 1 FROM cal_outbox WHERE source_id = ?1) OR NOT EXISTS (SELECT 1 FROM cal_sources WHERE id = ?1)", [&e.source], |r| r.get(0))?;
        if waiting {
            return Ok(());
        }
        if let Some(new) = &new {
            for id in old.keys().filter(|id| !new.contains_key(*id)) {
                tx.prepare_cached("DELETE FROM cal_source_items WHERE source_id = ?1 AND external_id = ?2")?.execute(params![e.source, id])?;
            }
            // Only what changed: Quill reads each of them again.
            for i in new.values().filter(|i| old.get(&i.id) != Some(i)) {
                let data: ItemData = serde_json::from_str(&i.data).context("an item")?;
                let (first, last) = bounds(&data);
                let kind = kind_str(if i.task { ItemKind::Task } else { ItemKind::Event });
                tx.prepare_cached(
                    "INSERT INTO cal_source_items(source_id, external_id, kind, first_day, last_day, editable, sync, data, etag) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                     ON CONFLICT(source_id, external_id) DO UPDATE SET kind = ?3, first_day = ?4, last_day = ?5, editable = ?6, sync = ?7, data = ?8, etag = ?9",
                )?
                .execute(params![e.source, i.id, kind, first, last, i.editable as i64, sync_to_json(&SyncStatus::Synced), i.data, i.etag])?;
            }
        }
        tx.execute("UPDATE cal_sources SET last_ok_ms = ?2, sync_state = NULL WHERE id = ?1", params![e.source, e.at])?;
        tx.execute("UPDATE cal_shared SET took = ?2, sent = ?3, seen = ?2 WHERE source_id = ?1", params![e.source, e.at, e.digest])?;
        tx.commit()?;
        Ok(())
    }

    /// The files this device sent or took, with their calendars.
    pub fn sync_events_used(&self) -> Result<Vec<(String, String)>> {
        self.require(Action::Read)?;
        if !own::has_key(&self.crdt) {
            return Ok(Vec::new());
        }
        let mut st = self.conn.prepare_cached("SELECT source_id, sent FROM cal_shared WHERE sent = digest")?;
        let rows: Vec<(String, String)> = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        rows.into_iter().map(|(s, d)| Ok((s, own::events_file(&self.crdt, &d)?))).collect()
    }

    /// The server no longer has them: they go again.
    pub fn sync_events_gone(&mut self, sources: &[String]) -> Result<()> {
        self.require(Action::DerivedIndex)?;
        for s in sources {
            self.conn.execute("UPDATE cal_shared SET sent = NULL WHERE source_id = ?1", [s])?;
        }
        Ok(())
    }
}
