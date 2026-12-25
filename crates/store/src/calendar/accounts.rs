//! Calendar accounts (CalDAV, iCloud; later Microsoft, Google): the accounts, the sources linked to
//! them, applying a sync's changes, and the outbox of changes made here.
//!
//! Nothing here knows a provider: accounts carry a provider name and a JSON config (never a
//! secret: those go through the separate secrets API), sources carry the provider's calendar id
//! (`remote_id`) and opaque sync state.
//!
//! ## Item ids of one server object
//!
//! An object may be several items: `<id>` and `<id>#<suffix>` (a series and its overridden
//! occurrences). Removing `<id>` removes them all. See `folio_core::calendar::Change`.
//!
//! ## Outbox and conflicts
//!
//! A change made in Folio ([`Store::cal_local_change`]) is applied to the cached copy at once
//! (`sync = Pending`) and queued in `cal_outbox`, one row per item: a second change to the same
//! item before it is sent is folded into the first (create + edit = create with the new data;
//! edit + delete = delete; create + delete = nothing to send). The row keeps the ETag of the version
//! the user edited, so the server can refuse it if someone else changed it meanwhile.
//!
//! The owner's rule: **when an item changed both here and on the server, the server wins** and the
//! local change is kept aside so the screen can say «tu cambio no se guardó» and offer to apply it
//! again. Such a row stays in `cal_outbox` as a *conflict*: `attempts = -1`, `last_error =
//! 'conflict'`, its `op` still holding the rejected change. It is never sent; it ends with
//! [`Store::cal_conflict_reapply`] (queued again on top of the server's version) or
//! [`Store::cal_conflict_dismiss`]. While it exists the item's sync status is `Conflict`.
//!
//! A conflict is found either when sending (the server answers 412 → [`Store::cal_outbox_conflict`])
//! or when a sync brings a server version different from the one the queued change was based on
//! ([`Store::cal_apply_delta`]).

use crate::roles::Action;
use std::collections::{HashMap, HashSet};

use anyhow::Result;
use folio_core::calendar::{Account, AccountStatus, Change, Delta, ExternalItem, ItemData, ItemKind, Source, SyncState, SyncStatus, WriteOp, Written};
use rusqlite::{OptionalExtension, Transaction, params};

use super::{SOURCE_COLS, bounds, kind_str, source_from_row, sync_to_json};
use crate::store::{Store, now_ms};

const CONFLICT: &str = "conflict";

/// An account as stored.
#[derive(Clone, Debug, PartialEq)]
pub struct StoredAccount {
    pub account: Account,
    pub status: AccountStatus,
    pub last_error: Option<String>,
    pub sort: i64,
}

/// What links a source to an account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceLink {
    pub account_id: String,
    /// The provider's id of the calendar (`RemoteCalendar::id`).
    pub remote_id: String,
    pub sync_state: SyncState,
}

/// A queued change (or, in [`Store::cal_conflicts`], one the server refused).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutboxEntry {
    pub seq: i64,
    pub source_id: String,
    pub external_id: String,
    pub op: WriteOp,
    /// Failed attempts so far.
    pub attempts: u32,
    pub last_error: Option<String>,
    pub created_at: i64,
}

/// What [`Store::cal_apply_delta`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeltaApplied {
    pub upserted: usize,
    pub removed: usize,
    /// Outbox rows turned into conflicts (the server's version won).
    pub conflicts: Vec<i64>,
}

fn base_id(id: &str) -> &str {
    id.split_once('#').map_or(id, |(b, _)| b)
}

fn op_etag(op: &WriteOp) -> Option<&str> {
    match op {
        WriteOp::Update { etag, .. } | WriteOp::Delete { etag, .. } => etag.as_deref(),
        WriteOp::Create { .. } => None,
    }
}

fn op_json(op: &WriteOp) -> Result<String> {
    Ok(serde_json::to_string(op)?)
}

/// Delete an item and the items of the same object (`id#...`).
fn delete_object(tx: &Transaction, source_id: &str, id: &str) -> rusqlite::Result<usize> {
    tx.execute(
        "DELETE FROM cal_source_items WHERE source_id = ?1 AND (external_id = ?2 OR substr(external_id, 1, length(?2) + 1) = ?2 || '#')",
        params![source_id, id],
    )
}

fn put_item(tx: &Transaction, source_id: &str, it: &ExternalItem, etag: Option<&str>) -> Result<()> {
    let (first, last) = bounds(&it.data);
    tx.execute(
        "INSERT OR REPLACE INTO cal_source_items(source_id, external_id, kind, first_day, last_day, editable, sync, data, etag)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![source_id, it.external_id, kind_str(it.kind), first, last, it.editable as i64, sync_to_json(&it.sync), serde_json::to_string(&it.data)?, etag],
    )?;
    Ok(())
}

fn set_item_sync(tx: &Transaction, source_id: &str, id: &str, s: &SyncStatus) -> rusqlite::Result<usize> {
    tx.execute("UPDATE cal_source_items SET sync = ?3 WHERE source_id = ?1 AND external_id = ?2", params![source_id, id, sync_to_json(s)])
}

fn get_item(tx: &rusqlite::Connection, source_id: &str, id: &str) -> Result<Option<(ExternalItem, Option<String>)>> {
    let row = tx
        .query_row(
            "SELECT external_id, kind, editable, sync, data, etag FROM cal_source_items WHERE source_id = ?1 AND external_id = ?2",
            params![source_id, id],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?, r.get::<_, Option<String>>(5)?)),
        )
        .optional()?;
    Ok(row.and_then(|(external_id, kind, editable, sync, data, etag)| {
        let data: ItemData = serde_json::from_str(&data).ok()?;
        let kind = if kind == "task" { ItemKind::Task } else { ItemKind::Event };
        let sync = serde_json::from_str(&sync).unwrap_or(SyncStatus::Synced);
        Some((ExternalItem { external_id, kind, data, editable: editable != 0, sync }, etag))
    }))
}

fn entry_from_row(r: &rusqlite::Row) -> rusqlite::Result<Option<OutboxEntry>> {
    let op: String = r.get(3)?;
    let Ok(op) = serde_json::from_str::<WriteOp>(&op) else { return Ok(None) };
    Ok(Some(OutboxEntry { seq: r.get(0)?, source_id: r.get(1)?, external_id: r.get(2)?, op, attempts: r.get::<_, i64>(4)?.max(0) as u32, last_error: r.get(5)?, created_at: r.get(6)? }))
}

const OUTBOX_COLS: &str = "seq, source_id, external_id, op, attempts, last_error, created_at";

fn pending_row(tx: &Transaction, source_id: &str, id: &str) -> Result<Option<OutboxEntry>> {
    let mut st = tx.prepare_cached(&format!("SELECT {OUTBOX_COLS} FROM cal_outbox WHERE source_id = ?1 AND external_id = ?2 AND attempts >= 0 ORDER BY seq LIMIT 1"))?;
    Ok(st.query_row(params![source_id, id], entry_from_row).optional()?.flatten())
}

fn park(tx: &Transaction, seq: i64) -> rusqlite::Result<usize> {
    tx.execute("UPDATE cal_outbox SET attempts = -1, last_error = ?2 WHERE seq = ?1", params![seq, CONFLICT])
}

/// Queue `op` (folded into a pending change of the same item) and apply it to the cache.
fn local_change(tx: &Transaction, source_id: &str, mut op: WriteOp) -> Result<Option<i64>> {
    let id = op.id().to_string();
    let cached = get_item(tx, source_id, &id)?;
    // The version the user edited: the cached ETag unless the caller knows better.
    if let WriteOp::Update { etag, .. } | WriteOp::Delete { etag, .. } = &mut op
        && etag.is_none()
    {
        *etag = cached.as_ref().and_then(|(_, e)| e.clone());
    }
    // the cache
    match &op {
        WriteOp::Create { data, .. } => {
            let it = ExternalItem { external_id: id.clone(), kind: ItemKind::Event, data: data.clone(), editable: true, sync: SyncStatus::Pending };
            put_item(tx, source_id, &it, None)?;
        }
        WriteOp::Update { data, .. } => {
            let (kind, etag) = cached.as_ref().map_or((ItemKind::Event, None), |(i, e)| (i.kind, e.clone()));
            let it = ExternalItem { external_id: id.clone(), kind, data: data.clone(), editable: true, sync: SyncStatus::Pending };
            put_item(tx, source_id, &it, etag.as_deref())?;
        }
        WriteOp::Delete { .. } => {
            delete_object(tx, source_id, &id)?;
        }
    }
    // the outbox
    // Folded in place (same row): a request already on its way for that row learns, when it
    // ends, that the row changed meanwhile (see `cal_outbox_done`).
    let now = now_ms();
    let existing = pending_row(tx, source_id, &id)?;
    let existing_seq = existing.as_ref().map(|p| p.seq);
    let folded = match existing {
        None => Some(op),
        Some(p) => {
            match (p.op, op) {
                (WriteOp::Create { id, .. }, WriteOp::Update { data, .. } | WriteOp::Create { data, .. }) => Some(WriteOp::Create { id, data }),
                (WriteOp::Create { .. }, WriteOp::Delete { .. }) => None,
                (WriteOp::Update { id, etag, .. } | WriteOp::Delete { id, etag, .. }, WriteOp::Update { data, scope, .. }) => Some(WriteOp::Update { id, etag, data, scope }),
                (WriteOp::Update { id, etag, .. } | WriteOp::Delete { id, etag, .. }, WriteOp::Delete { scope, .. }) => Some(WriteOp::Delete { id, etag, scope }),
                (WriteOp::Update { .. } | WriteOp::Delete { .. }, c @ WriteOp::Create { .. }) => Some(c),
            }
        }
    };
    let op = match (folded, existing_seq) {
        (None, Some(seq)) => {
            tx.execute("DELETE FROM cal_outbox WHERE seq = ?1", [seq])?;
            return Ok(None);
        }
        (Some(op), Some(seq)) => {
            tx.execute("UPDATE cal_outbox SET op = ?2, attempts = 0, last_error = NULL WHERE seq = ?1", params![seq, op_json(&op)?])?;
            return Ok(Some(seq));
        }
        (None, None) => return Ok(None),
        (Some(op), None) => op,
    };
    tx.execute(
        "INSERT INTO cal_outbox(source_id, external_id, op, attempts, last_error, created_at) VALUES (?1, ?2, ?3, 0, NULL, ?4)",
        params![source_id, id, op_json(&op)?, now],
    )?;
    Ok(Some(tx.last_insert_rowid()))
}

/// An account's rows, with its sources, their items and what was waiting to be sent.
pub(crate) fn delete_account(conn: &rusqlite::Connection, id: &str) -> Result<()> {
    conn.execute("DELETE FROM cal_outbox WHERE source_id IN (SELECT id FROM cal_sources WHERE account_id = ?1)", [id])?;
    conn.execute("DELETE FROM cal_source_items WHERE source_id IN (SELECT id FROM cal_sources WHERE account_id = ?1)", [id])?;
    conn.execute("DELETE FROM cal_shared WHERE source_id IN (SELECT id FROM cal_sources WHERE account_id = ?1)", [id])?;
    conn.execute("DELETE FROM cal_joint WHERE id IN (SELECT id FROM cal_sources WHERE account_id = ?1)", [id])?;
    conn.execute("DELETE FROM cal_sources WHERE account_id = ?1", [id])?;
    conn.execute("DELETE FROM cal_accounts WHERE id = ?1", [id])?;
    Ok(())
}

impl Store {
    // ------------------------------------------------------------ accounts

    /// Every account, in list order.
    pub fn cal_accounts(&self) -> Result<Vec<StoredAccount>> {
        let mut st = self.conn.prepare_cached("SELECT id, provider, display, config, status, last_error, sort FROM cal_accounts ORDER BY sort, created_at, id")?;
        let rows = st.query_map([], |r| {
            let config: String = r.get(3)?;
            Ok(StoredAccount {
                account: Account { id: r.get(0)?, provider: r.get(1)?, display: r.get(2)?, config: serde_json::from_str(&config).unwrap_or(serde_json::Value::Null) },
                status: AccountStatus::parse(&r.get::<_, String>(4)?),
                last_error: r.get(5)?,
                sort: r.get(6)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// One account.
    pub fn cal_account(&self, id: &str) -> Result<Option<StoredAccount>> {
        Ok(self.cal_accounts()?.into_iter().find(|a| a.account.id == id))
    }

    /// Create or update an account (provider, display, config, order; not its status).
    pub fn cal_put_account(&mut self, a: &Account, sort: i64) -> Result<()> {
        self.require(Action::OwnCalendars)?;
        self.conn.execute(
            "INSERT INTO cal_accounts(id, provider, display, config, status, sort, created_at) VALUES (?1, ?2, ?3, ?4, 'ok', ?5, ?6)
             ON CONFLICT(id) DO UPDATE SET provider = ?2, display = ?3, config = ?4, sort = ?5",
            params![a.id, a.provider, a.display, a.config.to_string(), sort, now_ms()],
        )?;
        Ok(())
    }

    /// Record how the account stands (`Reauth`: sign in again; the error, if any).
    pub fn cal_set_account_status(&mut self, id: &str, status: AccountStatus, error: Option<&str>) -> Result<()> {
        self.require(Action::OwnCalendars)?;
        self.conn.execute("UPDATE cal_accounts SET status = ?2, last_error = ?3 WHERE id = ?1", params![id, status.as_str(), error])?;
        Ok(())
    }

    /// Remove an account with its sources, their cached items and their outbox (pending changes and
    /// conflicts), in one transaction. The secret is the caller's to delete (secrets API).
    pub fn cal_delete_account(&mut self, id: &str) -> Result<()> {
        self.require(Action::OwnCalendars)?;
        let tx = self.conn.transaction()?;
        delete_account(&tx, id)?;
        tx.commit()?;
        Ok(())
    }

    // ------------------------------------------------------------ sources of an account

    /// Create or update a source that is one calendar of an account. Its sync state is kept when
    /// the source already exists with the same `remote_id`, reset otherwise.
    pub fn cal_put_account_source(&mut self, s: &Source, account_id: &str, remote_id: &str) -> Result<()> {
        self.require(Action::OwnCalendars)?;
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO cal_sources(id, provider, name, config, color, visible, interval_min, sort, created_at, account_id, remote_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
             ON CONFLICT(id) DO UPDATE SET provider = ?2, name = ?3, config = ?4, color = ?5, visible = ?6, interval_min = ?7, sort = ?8,
               sync_state = CASE WHEN remote_id IS ?11 AND account_id IS ?10 THEN sync_state ELSE NULL END,
               account_id = ?10, remote_id = ?11",
            params![s.id, s.provider, s.name, s.config.to_string(), s.color, s.visible as i64, s.interval_min, s.sort, now_ms(), account_id, remote_id],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// The account link of a source (`None` for a plain subscription such as ICS).
    pub fn cal_source_link(&self, source_id: &str) -> Result<Option<SourceLink>> {
        let row = self
            .conn
            .query_row("SELECT account_id, remote_id, sync_state FROM cal_sources WHERE id = ?1", [source_id], |r| {
                Ok((r.get::<_, Option<String>>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, Option<String>>(2)?))
            })
            .optional()?;
        Ok(match row {
            Some((Some(account_id), Some(remote_id), st)) => Some(SourceLink { account_id, remote_id, sync_state: SyncState(st) }),
            _ => None,
        })
    }

    /// The sources (calendars) of an account, in list order.
    pub fn cal_account_sources(&self, account_id: &str) -> Result<Vec<(Source, SourceLink)>> {
        let mut st = self.conn.prepare_cached(&format!(
            "SELECT {SOURCE_COLS}, account_id, remote_id, sync_state FROM cal_sources WHERE account_id = ?1 ORDER BY sort, created_at, id"
        ))?;
        let rows = st.query_map([account_id], |r| {
            Ok((source_from_row(r)?, SourceLink { account_id: r.get(11)?, remote_id: r.get::<_, Option<String>>(12)?.unwrap_or_default(), sync_state: SyncState(r.get(13)?) }))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Forget a source's sync state (the next sync is a full one).
    pub fn cal_reset_sync_state(&mut self, source_id: &str) -> Result<()> {
        self.require(Action::OwnCalendars)?;
        self.conn.execute("UPDATE cal_sources SET sync_state = NULL WHERE id = ?1", [source_id])?;
        Ok(())
    }

    /// One cached item of a source and its ETag.
    pub fn cal_source_item(&self, source_id: &str, external_id: &str) -> Result<Option<(ExternalItem, Option<String>)>> {
        get_item(&self.conn, source_id, external_id)
    }

    // ------------------------------------------------------------ sync

    /// Apply a sync's changes and store its new state, in one transaction (so a crash cannot keep
    /// the new token without the changes, or the reverse).
    ///
    /// Queued local changes: an item with a pending change is left as it is here when the server
    /// still has the version the change was based on (same ETag); when the server's version is
    /// different, or the item is gone from the server, the server wins: its version is stored and
    /// the pending change becomes a conflict (kept, not sent). A pending delete of an item the
    /// server also deleted is simply done. Items waiting to be created are never removed by a full
    /// sync.
    pub fn cal_apply_delta(&mut self, source_id: &str, delta: &Delta) -> Result<DeltaApplied> {
        self.require(Action::OwnCalendars)?;
        let tx = self.conn.transaction()?;
        let mut out = DeltaApplied::default();
        let pending: HashMap<String, OutboxEntry> = {
            let mut st = tx.prepare_cached(&format!("SELECT {OUTBOX_COLS} FROM cal_outbox WHERE source_id = ?1 AND attempts >= 0 ORDER BY seq"))?;
            let rows = st.query_map([source_id], entry_from_row)?;
            let mut m = HashMap::new();
            for e in rows.collect::<rusqlite::Result<Vec<_>>>()?.into_iter().flatten() {
                m.entry(e.external_id.clone()).or_insert(e);
            }
            m
        };
        let parked: HashSet<String> = {
            let mut st = tx.prepare_cached("SELECT external_id FROM cal_outbox WHERE source_id = ?1 AND attempts < 0")?;
            st.query_map([source_id], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<_>>()?
        };
        // Objects (base ids) the delta brings, with the ETag of their main item.
        let mut upserted_objects: HashMap<String, Option<String>> = HashMap::new();
        for c in &delta.changes {
            if let Change::Upsert { item, etag } = c {
                let e = upserted_objects.entry(base_id(&item.external_id).to_string()).or_insert(None);
                if item.external_id == base_id(&item.external_id) || e.is_none() {
                    *e = etag.clone();
                }
            }
        }
        // Objects with a queued change the server's version does not override.
        let mut keep_local: HashSet<String> = HashSet::new();
        // Objects whose queued change just became a conflict.
        let mut conflicted: HashSet<String> = HashSet::new();
        let mut conflict = |tx: &Transaction, e: &OutboxEntry, out: &mut DeltaApplied| -> Result<()> {
            park(tx, e.seq)?;
            out.conflicts.push(e.seq);
            conflicted.insert(e.external_id.clone());
            Ok(())
        };
        for (id, e) in &pending {
            if matches!(e.op, WriteOp::Create { .. }) {
                keep_local.insert(id.clone());
                continue;
            }
            match upserted_objects.get(id.as_str()) {
                Some(server_etag) => {
                    if server_etag.is_some() && server_etag.as_deref() == op_etag(&e.op) {
                        keep_local.insert(id.clone());
                    } else {
                        conflict(&tx, e, &mut out)?;
                    }
                }
                None => {
                    let removed = delta.changes.iter().any(|c| matches!(c, Change::Remove { external_id } if external_id == id));
                    if removed || delta.full {
                        if matches!(e.op, WriteOp::Delete { .. }) {
                            tx.execute("DELETE FROM cal_outbox WHERE seq = ?1", [e.seq])?;
                        } else {
                            conflict(&tx, e, &mut out)?;
                        }
                    } else {
                        keep_local.insert(id.clone());
                    }
                }
            }
        }
        if delta.full {
            // Everything not in the delta goes, except what is kept locally.
            let ids: Vec<String> = {
                let mut st = tx.prepare_cached("SELECT external_id FROM cal_source_items WHERE source_id = ?1")?;
                st.query_map([source_id], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<_>>()?
            };
            for id in ids {
                let b = base_id(&id);
                if !upserted_objects.contains_key(b) && !keep_local.contains(b) {
                    out.removed += tx.execute("DELETE FROM cal_source_items WHERE source_id = ?1 AND external_id = ?2", params![source_id, id])?;
                }
            }
        }
        for c in &delta.changes {
            match c {
                Change::Remove { external_id } => {
                    if keep_local.contains(base_id(external_id)) {
                        continue;
                    }
                    let n = delete_object(&tx, source_id, external_id)?;
                    if !upserted_objects.contains_key(external_id.as_str()) {
                        out.removed += n;
                    }
                }
                Change::Upsert { item, etag } => {
                    let b = base_id(&item.external_id);
                    if keep_local.contains(b) {
                        continue;
                    }
                    let mut it = item.clone();
                    if parked.contains(b) || conflicted.contains(b) {
                        it.sync = SyncStatus::Conflict;
                    }
                    put_item(&tx, source_id, &it, etag.as_deref())?;
                    out.upserted += 1;
                }
            }
        }
        tx.execute("UPDATE cal_sources SET sync_state = ?2 WHERE id = ?1", params![source_id, delta.next.0])?;
        tx.commit()?;
        Ok(out)
    }

    // ------------------------------------------------------------ outbox

    /// A change made in Folio to an item of an account's calendar: applied to the cached copy now
    /// (`Pending`) and queued for the server, folded into an earlier queued change of the same
    /// item. An `Update`/`Delete` without an ETag gets the cached one. Returns the outbox row, or
    /// `None` when nothing is left to send (created and deleted before being sent).
    pub fn cal_local_change(&mut self, source_id: &str, op: WriteOp) -> Result<Option<i64>> {
        self.require(Action::Edit)?;
        let tx = self.conn.transaction()?;
        let seq = local_change(&tx, source_id, op)?;
        tx.commit()?;
        Ok(seq)
    }

    /// Changes waiting to be sent (oldest first), of one source or of all.
    pub fn cal_outbox(&self, source_id: Option<&str>) -> Result<Vec<OutboxEntry>> {
        self.outbox_where("attempts >= 0", source_id)
    }

    /// Changes the server refused because it had a newer version (oldest first).
    pub fn cal_conflicts(&self, source_id: Option<&str>) -> Result<Vec<OutboxEntry>> {
        self.outbox_where("attempts < 0", source_id)
    }

    fn outbox_where(&self, cond: &str, source_id: Option<&str>) -> Result<Vec<OutboxEntry>> {
        let mut st = self.conn.prepare_cached(&format!("SELECT {OUTBOX_COLS} FROM cal_outbox WHERE {cond} AND (?1 IS NULL OR source_id = ?1) ORDER BY seq"))?;
        let rows = st.query_map([source_id], entry_from_row)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?.into_iter().flatten().collect())
    }

    /// The server accepted `sent`. The cached item gets the server's id (a create may be renamed)
    /// and ETag and is `Synced`. If the item was changed again while `sent` was on its way, the row
    /// stays with the newer change, now based on what the server accepted.
    pub fn cal_outbox_done(&mut self, sent: &OutboxEntry, w: &Written) -> Result<()> {
        self.require(Action::OwnCalendars)?;
        let tx = self.conn.transaction()?;
        let now: Option<OutboxEntry> = {
            let mut st = tx.prepare_cached(&format!("SELECT {OUTBOX_COLS} FROM cal_outbox WHERE seq = ?1"))?;
            st.query_row([sent.seq], entry_from_row).optional()?.flatten()
        };
        let old_id = sent.external_id.as_str();
        let new_id = w.external_id.as_str();
        let changed_meanwhile = now.as_ref().is_some_and(|n| n.op != sent.op);
        if !matches!(sent.op, WriteOp::Delete { .. }) {
            if old_id != new_id {
                tx.execute("DELETE FROM cal_source_items WHERE source_id = ?1 AND external_id = ?2", params![sent.source_id, new_id])?;
                tx.execute("UPDATE cal_source_items SET external_id = ?3 WHERE source_id = ?1 AND external_id = ?2", params![sent.source_id, old_id, new_id])?;
            }
            let sync = if changed_meanwhile { SyncStatus::Pending } else { w.sync.clone() };
            tx.execute(
                "UPDATE cal_source_items SET etag = ?3, sync = ?4 WHERE source_id = ?1 AND external_id = ?2",
                params![sent.source_id, new_id, w.etag, sync_to_json(&sync)],
            )?;
        }
        match now {
            Some(n) if changed_meanwhile => {
                // The newer change now applies to what the server has.
                let next = match n.op {
                    WriteOp::Create { data, .. } | WriteOp::Update { data, .. } => {
                        WriteOp::Update { id: new_id.to_string(), etag: w.etag.clone(), data, scope: folio_core::calendar::SeriesScope::All }
                    }
                    WriteOp::Delete { scope, .. } => WriteOp::Delete { id: new_id.to_string(), etag: w.etag.clone(), scope },
                };
                tx.execute(
                    "UPDATE cal_outbox SET external_id = ?2, op = ?3, attempts = 0, last_error = NULL WHERE seq = ?1",
                    params![sent.seq, new_id, op_json(&next)?],
                )?;
            }
            Some(_) => {
                tx.execute("DELETE FROM cal_outbox WHERE seq = ?1", [sent.seq])?;
            }
            // Created on the server but deleted here while the request was on its way: delete it
            // there too.
            None if matches!(sent.op, WriteOp::Create { .. }) => {
                tx.execute("DELETE FROM cal_source_items WHERE source_id = ?1 AND external_id = ?2", params![sent.source_id, new_id])?;
                let del = WriteOp::Delete { id: new_id.to_string(), etag: w.etag.clone(), scope: folio_core::calendar::SeriesScope::All };
                tx.execute(
                    "INSERT INTO cal_outbox(source_id, external_id, op, attempts, last_error, created_at) VALUES (?1, ?2, ?3, 0, NULL, ?4)",
                    params![sent.source_id, new_id, op_json(&del)?, now_ms()],
                )?;
            }
            None => {}
        }
        tx.commit()?;
        Ok(())
    }

    /// Sending failed (no network, server error): count the attempt, keep the row, mark the item.
    pub fn cal_outbox_failed(&mut self, sent: &OutboxEntry, error: &str) -> Result<()> {
        self.require(Action::OwnCalendars)?;
        let tx = self.conn.transaction()?;
        tx.execute("UPDATE cal_outbox SET attempts = attempts + 1, last_error = ?2 WHERE seq = ?1 AND attempts >= 0", params![sent.seq, error])?;
        set_item_sync(&tx, &sent.source_id, &sent.external_id, &SyncStatus::Failed(error.to_string()))?;
        tx.commit()?;
        Ok(())
    }

    /// The server refused `sent` because its version changed (`FetchErrorKind::Conflict`): the
    /// change is kept aside as a conflict; the next sync stores the server's version.
    pub fn cal_outbox_conflict(&mut self, sent: &OutboxEntry) -> Result<()> {
        self.require(Action::OwnCalendars)?;
        let tx = self.conn.transaction()?;
        park(&tx, sent.seq)?;
        set_item_sync(&tx, &sent.source_id, &sent.external_id, &SyncStatus::Conflict)?;
        // A forced full look at that item: its cached ETag is no longer the server's.
        tx.execute("UPDATE cal_source_items SET etag = NULL WHERE source_id = ?1 AND external_id = ?2", params![sent.source_id, sent.external_id])?;
        tx.commit()?;
        Ok(())
    }

    /// Forget a conflict: the server's version stays.
    pub fn cal_conflict_dismiss(&mut self, seq: i64) -> Result<()> {
        self.require(Action::Edit)?;
        let tx = self.conn.transaction()?;
        let row: Option<(String, String)> = tx
            .query_row("SELECT source_id, external_id FROM cal_outbox WHERE seq = ?1 AND attempts < 0", [seq], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        if let Some((s, id)) = row {
            tx.execute("DELETE FROM cal_outbox WHERE seq = ?1", [seq])?;
            set_item_sync(&tx, &s, &id, &SyncStatus::Synced)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Apply a refused change again, on top of the server's current version: queued as a new
    /// change (an edit of the server's copy; a create if the server deleted the item, with
    /// `new_id` as its id). Returns the new outbox row.
    pub fn cal_conflict_reapply(&mut self, seq: i64, new_id: &str) -> Result<Option<i64>> {
        self.require(Action::Edit)?;
        let tx = self.conn.transaction()?;
        let row: Option<OutboxEntry> = {
            let mut st = tx.prepare_cached(&format!("SELECT {OUTBOX_COLS} FROM cal_outbox WHERE seq = ?1 AND attempts < 0"))?;
            st.query_row([seq], entry_from_row).optional()?.flatten()
        };
        let Some(e) = row else { return Ok(None) };
        tx.execute("DELETE FROM cal_outbox WHERE seq = ?1", [seq])?;
        let server = get_item(&tx, &e.source_id, &e.external_id)?;
        let op = match (e.op, server) {
            (WriteOp::Create { mut data, .. } | WriteOp::Update { mut data, .. }, Some((item, etag))) => {
                // Edit the server's copy so nothing else of it is lost; the user's fields win.
                data.raw = item.data.raw;
                Some(WriteOp::Update { id: e.external_id.clone(), etag, data, scope: folio_core::calendar::SeriesScope::All })
            }
            (WriteOp::Create { mut data, .. } | WriteOp::Update { mut data, .. }, None) => {
                data.raw = None;
                Some(WriteOp::Create { id: new_id.to_string(), data })
            }
            (WriteOp::Delete { scope, .. }, Some((_, etag))) => Some(WriteOp::Delete { id: e.external_id.clone(), etag, scope }),
            (WriteOp::Delete { .. }, None) => None,
        };
        let seq = match op {
            Some(op) => local_change(&tx, &e.source_id, op)?,
            None => None,
        };
        tx.commit()?;
        Ok(seq)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::StoreOptions;
    use folio_core::calendar::{SeriesScope, Wall, When};

    fn store() -> (tempfile::TempDir, Store) {
        let d = tempfile::tempdir().unwrap();
        let s = Store::create(d.path().join("n.db"), StoreOptions::default()).unwrap();
        (d, s)
    }

    fn account(id: &str) -> Account {
        Account { id: id.into(), provider: "caldav".into(), display: "ana@example.org".into(), config: serde_json::json!({"url": "https://dav.example.org", "home": "https://dav.example.org/cal/"}) }
    }

    fn source(id: &str) -> Source {
        Source {
            id: id.into(),
            provider: "caldav".into(),
            name: "Personal".into(),
            config: serde_json::json!({}),
            color: "info".into(),
            visible: true,
            interval_min: 15,
            last_attempt_ms: None,
            last_ok_ms: None,
            last_error: None,
            sort: 0,
        }
    }

    fn item(id: &str, title: &str, day: i64) -> ExternalItem {
        ExternalItem {
            external_id: id.into(),
            kind: ItemKind::Event,
            data: ItemData::new(title, When::Floating(Wall::new(day, 600)), Some(When::Floating(Wall::new(day, 660)))),
            editable: true,
            sync: SyncStatus::Synced,
        }
    }

    fn up(id: &str, title: &str, etag: &str) -> Change {
        Change::Upsert { item: item(id, title, 100), etag: Some(etag.into()) }
    }

    fn delta(changes: Vec<Change>, token: &str, full: bool) -> Delta {
        Delta { changes, next: SyncState(Some(token.into())), full, warnings: vec![] }
    }

    fn setup() -> (tempfile::TempDir, Store) {
        let (d, mut s) = store();
        s.cal_put_account(&account("a1"), 0).unwrap();
        s.cal_put_account_source(&source("s1"), "a1", "https://dav.example.org/cal/personal/").unwrap();
        (d, s)
    }

    fn titles(s: &Store) -> Vec<(String, String, SyncStatus)> {
        let mut v: Vec<_> = s.cal_source_items_between(0, 1000).unwrap().into_iter().map(|(_, i)| (i.external_id, i.data.title, i.sync)).collect();
        v.sort_by(|a, b| a.0.cmp(&b.0));
        v
    }

    #[test]
    fn accounts_and_linked_sources() {
        let (_d, mut s) = setup();
        let accs = s.cal_accounts().unwrap();
        assert_eq!(accs.len(), 1);
        assert_eq!((accs[0].account.display.as_str(), accs[0].status), ("ana@example.org", AccountStatus::Ok));
        s.cal_set_account_status("a1", AccountStatus::Reauth, Some("contraseña revocada")).unwrap();
        let a = s.cal_account("a1").unwrap().unwrap();
        assert_eq!((a.status, a.last_error.as_deref()), (AccountStatus::Reauth, Some("contraseña revocada")));
        let link = s.cal_source_link("s1").unwrap().unwrap();
        assert_eq!((link.account_id.as_str(), link.remote_id.as_str(), link.sync_state.clone()), ("a1", "https://dav.example.org/cal/personal/", SyncState(None)));
        // the source is an ordinary source for the screen
        assert_eq!(s.cal_sources().unwrap().len(), 1);
        // a sync state survives re-saving the source settings, not a change of calendar
        s.cal_apply_delta("s1", &delta(vec![], "t1", true)).unwrap();
        let mut src = source("s1");
        src.visible = false;
        s.cal_put_account_source(&src, "a1", "https://dav.example.org/cal/personal/").unwrap();
        assert_eq!(s.cal_source_link("s1").unwrap().unwrap().sync_state, SyncState(Some("t1".into())));
        s.cal_put_source(&src).unwrap(); // the plain ICS path does not drop the link either
        assert_eq!(s.cal_account_sources("a1").unwrap()[0].1.sync_state, SyncState(Some("t1".into())));
        assert!(!s.cal_account_sources("a1").unwrap()[0].0.visible);
        s.cal_put_account_source(&src, "a1", "https://dav.example.org/cal/other/").unwrap();
        assert_eq!(s.cal_source_link("s1").unwrap().unwrap().sync_state, SyncState(None));
        // an ICS source has no link
        let mut ics = source("ics");
        ics.provider = "ics".into();
        s.cal_put_source(&ics).unwrap();
        assert!(s.cal_source_link("ics").unwrap().is_none());
    }

    #[test]
    fn deltas_full_and_incremental_with_objects() {
        let (_d, mut s) = setup();
        let r = s.cal_apply_delta("s1", &delta(vec![up("/a.ics", "A", "1"), up("/b.ics", "B", "1"), up("/b.ics#i5", "B moved", "1")], "t1", true)).unwrap();
        assert_eq!(r.upserted, 3);
        assert_eq!(s.cal_source_item("s1", "/a.ics").unwrap().unwrap().1.as_deref(), Some("1"));
        // incremental: b replaced (its override is gone), a removed
        let d = delta(vec![Change::Remove { external_id: "/a.ics".into() }, Change::Remove { external_id: "/b.ics".into() }, up("/b.ics", "B2", "2")], "t2", false);
        let r = s.cal_apply_delta("s1", &d).unwrap();
        assert_eq!((r.upserted, r.removed), (1, 1));
        assert_eq!(titles(&s), vec![("/b.ics".into(), "B2".into(), SyncStatus::Synced)]);
        assert_eq!(s.cal_source_link("s1").unwrap().unwrap().sync_state, SyncState(Some("t2".into())));
        // a full sync drops what is not in it
        s.cal_apply_delta("s1", &delta(vec![up("/c.ics", "C", "1")], "t3", true)).unwrap();
        assert_eq!(titles(&s).into_iter().map(|t| t.0).collect::<Vec<_>>(), vec!["/c.ics"]);
    }

    #[test]
    fn local_changes_fold_and_finish() {
        let (_d, mut s) = setup();
        s.cal_apply_delta("s1", &delta(vec![up("/a.ics", "A", "e1")], "t1", true)).unwrap();
        // create + edit = one create with the new data
        let mut d = item("x", "Nuevo", 101).data;
        s.cal_local_change("s1", WriteOp::Create { id: "new-1".into(), data: d.clone() }).unwrap();
        d.title = "Nuevo bis".into();
        s.cal_local_change("s1", WriteOp::Update { id: "new-1".into(), etag: None, data: d.clone(), scope: SeriesScope::All }).unwrap();
        // edit a: the cached ETag is used
        let mut a = s.cal_source_item("s1", "/a.ics").unwrap().unwrap().0.data;
        a.title = "A mía".into();
        s.cal_local_change("s1", WriteOp::Update { id: "/a.ics".into(), etag: None, data: a.clone(), scope: SeriesScope::All }).unwrap();
        let q = s.cal_outbox(Some("s1")).unwrap();
        assert_eq!(q.len(), 2);
        assert!(matches!(&q[0].op, WriteOp::Create { id, data } if id == "new-1" && data.title == "Nuevo bis"));
        assert!(matches!(&q[1].op, WriteOp::Update { etag: Some(e), .. } if e == "e1"));
        assert_eq!(titles(&s), vec![("/a.ics".into(), "A mía".into(), SyncStatus::Pending), ("new-1".into(), "Nuevo bis".into(), SyncStatus::Pending)]);
        // a sync with the same server version leaves the local copies alone; a full one keeps the pending create
        s.cal_apply_delta("s1", &delta(vec![Change::Remove { external_id: "/a.ics".into() }, up("/a.ics", "A", "e1")], "t2", true)).unwrap();
        assert_eq!(titles(&s).len(), 2);
        assert_eq!(titles(&s)[0].1, "A mía");
        // sent: the create is renamed to the server's path
        s.cal_outbox_done(&q[0], &Written { external_id: "/new-1.ics".into(), etag: Some("n1".into()), sync: SyncStatus::Synced }).unwrap();
        assert_eq!(s.cal_source_item("s1", "/new-1.ics").unwrap().unwrap().1.as_deref(), Some("n1"));
        assert!(s.cal_source_item("s1", "new-1").unwrap().is_none());
        // failure counts attempts and marks the item
        s.cal_outbox_failed(&q[1], "sin red").unwrap();
        let q2 = s.cal_outbox(None).unwrap();
        assert_eq!((q2.len(), q2[0].attempts, q2[0].last_error.as_deref()), (1, 1, Some("sin red")));
        assert_eq!(s.cal_source_item("s1", "/a.ics").unwrap().unwrap().0.sync, SyncStatus::Failed("sin red".into()));
        // an edit while the request was on its way survives the answer
        let mut a2 = a.clone();
        a2.title = "A mía 2".into();
        s.cal_local_change("s1", WriteOp::Update { id: "/a.ics".into(), etag: None, data: a2, scope: SeriesScope::All }).unwrap();
        s.cal_outbox_done(&q2[0], &Written { external_id: "/a.ics".into(), etag: Some("e2".into()), sync: SyncStatus::Synced }).unwrap();
        let q3 = s.cal_outbox(None).unwrap();
        assert_eq!(q3.len(), 1);
        assert!(matches!(&q3[0].op, WriteOp::Update { etag: Some(e), data, .. } if e == "e2" && data.title == "A mía 2"));
        s.cal_outbox_done(&q3[0], &Written { external_id: "/a.ics".into(), etag: Some("e3".into()), sync: SyncStatus::Synced }).unwrap();
        assert!(s.cal_outbox(None).unwrap().is_empty());
        assert_eq!(s.cal_source_item("s1", "/a.ics").unwrap().unwrap().0.sync, SyncStatus::Synced);
        // create + delete before sending: nothing to send
        s.cal_local_change("s1", WriteOp::Create { id: "tmp".into(), data: d.clone() }).unwrap();
        assert_eq!(s.cal_local_change("s1", WriteOp::Delete { id: "tmp".into(), etag: None, scope: SeriesScope::All }).unwrap(), None);
        assert!(s.cal_outbox(None).unwrap().is_empty());
        assert!(s.cal_source_item("s1", "tmp").unwrap().is_none());
        // ... but if the create was already on its way, the server's copy is deleted afterwards
        s.cal_local_change("s1", WriteOp::Create { id: "tmp2".into(), data: d.clone() }).unwrap();
        let sent = s.cal_outbox(None).unwrap()[0].clone();
        s.cal_local_change("s1", WriteOp::Delete { id: "tmp2".into(), etag: None, scope: SeriesScope::All }).unwrap();
        s.cal_outbox_done(&sent, &Written { external_id: "/tmp2.ics".into(), etag: Some("t1".into()), sync: SyncStatus::Synced }).unwrap();
        let q = s.cal_outbox(None).unwrap();
        assert!(matches!(&q[..], [OutboxEntry { op: WriteOp::Delete { id, etag: Some(e), .. }, .. }] if id == "/tmp2.ics" && e == "t1"));
        assert!(s.cal_source_item("s1", "/tmp2.ics").unwrap().is_none());
    }

    #[test]
    fn server_wins_and_the_local_change_is_kept_aside() {
        let (_d, mut s) = setup();
        s.cal_apply_delta("s1", &delta(vec![up("/a.ics", "A", "e1"), up("/b.ics", "B", "e1"), up("/c.ics", "C", "e1")], "t1", true)).unwrap();
        let edit = |s: &mut Store, id: &str, t: &str| {
            let mut d = s.cal_source_item("s1", id).unwrap().unwrap().0.data;
            d.title = t.into();
            s.cal_local_change("s1", WriteOp::Update { id: id.into(), etag: None, data: d, scope: SeriesScope::All }).unwrap();
        };
        edit(&mut s, "/a.ics", "A mía");
        edit(&mut s, "/b.ics", "B mía");
        s.cal_local_change("s1", WriteOp::Delete { id: "/c.ics".into(), etag: None, scope: SeriesScope::All }).unwrap();
        // 1. a sync brings another version of a, and b was deleted on the server, c too
        let d = delta(
            vec![Change::Remove { external_id: "/a.ics".into() }, up("/a.ics", "A servidor", "e2"), Change::Remove { external_id: "/b.ics".into() }, Change::Remove { external_id: "/c.ics".into() }],
            "t2",
            false,
        );
        let r = s.cal_apply_delta("s1", &d).unwrap();
        assert_eq!(r.conflicts.len(), 2);
        assert_eq!(titles(&s), vec![("/a.ics".into(), "A servidor".into(), SyncStatus::Conflict)]);
        assert!(s.cal_outbox(None).unwrap().is_empty(), "the delete of c is done, the rest is parked");
        let cs = s.cal_conflicts(Some("s1")).unwrap();
        assert_eq!(cs.len(), 2);
        let ca = cs.iter().find(|c| c.external_id == "/a.ics").unwrap();
        assert!(matches!(&ca.op, WriteOp::Update { data, .. } if data.title == "A mía"), "the local version is kept");
        // re-apply a: an edit of the server's copy with its ETag
        let seq = s.cal_conflict_reapply(ca.seq, "unused").unwrap().unwrap();
        let q = s.cal_outbox(None).unwrap();
        assert_eq!(q[0].seq, seq);
        assert!(matches!(&q[0].op, WriteOp::Update { etag: Some(e), data, .. } if e == "e2" && data.title == "A mía"));
        assert_eq!(titles(&s)[0], ("/a.ics".into(), "A mía".into(), SyncStatus::Pending));
        // re-apply b (deleted on the server): created again under a new id
        let cb = s.cal_conflicts(None).unwrap()[0].clone();
        s.cal_conflict_reapply(cb.seq, "b-again").unwrap().unwrap();
        assert!(s.cal_outbox(None).unwrap().iter().any(|e| matches!(&e.op, WriteOp::Create { id, data } if id == "b-again" && data.title == "B mía" && data.raw.is_none())));
        assert!(s.cal_conflicts(None).unwrap().is_empty());

        // 2. a 412 when sending: parked, and the next sync stores the server's version as a conflict
        let qa = s.cal_outbox(None).unwrap().into_iter().find(|e| e.external_id == "/a.ics").unwrap();
        s.cal_outbox_conflict(&qa).unwrap();
        assert_eq!(s.cal_source_item("s1", "/a.ics").unwrap().unwrap().0.sync, SyncStatus::Conflict);
        s.cal_apply_delta("s1", &delta(vec![Change::Remove { external_id: "/a.ics".into() }, up("/a.ics", "A servidor 3", "e3")], "t3", false)).unwrap();
        let (it, etag) = s.cal_source_item("s1", "/a.ics").unwrap().unwrap();
        assert_eq!((it.data.title.as_str(), it.sync, etag.as_deref()), ("A servidor 3", SyncStatus::Conflict, Some("e3")));
        let c = s.cal_conflicts(None).unwrap()[0].clone();
        s.cal_conflict_dismiss(c.seq).unwrap();
        assert!(s.cal_conflicts(None).unwrap().is_empty());
        assert_eq!(s.cal_source_item("s1", "/a.ics").unwrap().unwrap().0.sync, SyncStatus::Synced);
    }

    #[test]
    fn deleting_an_account_takes_everything_with_it() {
        let (_d, mut s) = setup();
        s.cal_put_account_source(&source("s2"), "a1", "https://dav.example.org/cal/work/").unwrap();
        s.cal_put_account(&account("a2"), 1).unwrap();
        s.cal_put_account_source(&source("s3"), "a2", "https://dav.example.org/cal/x/").unwrap();
        for src in ["s1", "s2", "s3"] {
            s.cal_apply_delta(src, &delta(vec![up("/a.ics", "A", "1")], "t", true)).unwrap();
            s.cal_local_change(src, WriteOp::Create { id: "n".into(), data: item("n", "N", 5).data }).unwrap();
        }
        let q = s.cal_outbox(Some("s1")).unwrap();
        s.cal_outbox_conflict(&q[0]).unwrap();
        s.cal_delete_account("a1").unwrap();
        assert_eq!(s.cal_accounts().unwrap().len(), 1);
        assert_eq!(s.cal_sources().unwrap().iter().map(|x| x.id.as_str()).collect::<Vec<_>>(), vec!["s3"]);
        assert!(s.cal_source_items_between(0, 1000).unwrap().iter().all(|(src, _)| src == "s3"));
        assert!(s.cal_outbox(None).unwrap().iter().all(|e| e.source_id == "s3"));
        assert!(s.cal_conflicts(None).unwrap().is_empty());
    }
}
