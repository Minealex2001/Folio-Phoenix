//! Calendar storage: own calendars and events, subscriptions to external sources (by provider
//! name and a JSON config, never by "ICS"), and the cached items of each source.
//!
//! Everything lives in the notebook database (so it is inside the encrypted file for an
//! encrypted notebook). Items are stored as JSON (`folio_core::calendar::ItemData`) with two
//! indexed day columns (`first_day`, `last_day`; a UTC-day bucket widened by a day, `last_day`
//! NULL for recurring items) so a month is read without scanning everything.
//!
//! Writes go through the app's writer thread (`run_job`); reads use any connection.

use crate::roles::Action;
use anyhow::Result;
use folio_core::calendar::{Calendar, ExternalItem, ItemData, ItemKind, OwnEvent, Source, SyncStatus};
use rusqlite::{OptionalExtension, Row, TransactionBehavior, params};

use crate::store::{Store, now_ms};

mod accounts;
mod joint;
mod shared;
pub(crate) use accounts::delete_account;
pub(crate) use joint::{ALLOWED as JOINT_ALLOWED, is_joint, settle as settle_joint};
pub use joint::{CAL_JOINT, JointEvents};
pub use accounts::{DeltaApplied, OutboxEntry, SourceLink, StoredAccount};

pub use shared::{CAL_SYSTEM_FAR, EVENTS_MAX, SharedEvents};
pub(crate) use shared::{MAY_SHARE, SHARE};
use crate::crdt::rec::KV_SEEDED as SEEDED_KEY;

/// Write the row of an own event.
pub(crate) fn write_event(conn: &rusqlite::Connection, id: &str, calendar: &str, data: &ItemData) -> Result<()> {
    let (first, last) = bounds(data);
    conn.prepare_cached(
        "INSERT INTO cal_events(id, calendar_id, first_day, last_day, data, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(id) DO UPDATE SET calendar_id = ?2, first_day = ?3, last_day = ?4, data = ?5, updated_at = ?6",
    )?
    .execute(params![id, calendar, first, last, serde_json::to_string(data)?, now_ms()])?;
    Ok(())
}

fn bounds(d: &ItemData) -> (i64, Option<i64>) {
    let first = d.start.rough_day() - 1;
    let last = if d.rrule.is_some() { None } else { Some(d.end.map_or(d.start, |e| e).rough_day().max(d.start.rough_day()) + 1) };
    (first, last)
}

fn kind_str(k: ItemKind) -> &'static str {
    match k {
        ItemKind::Event => "event",
        ItemKind::Task => "task",
    }
}

fn sync_to_json(s: &SyncStatus) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"Synced\"".into())
}

fn calendar_from_row(r: &Row) -> rusqlite::Result<Calendar> {
    Ok(Calendar { id: r.get(0)?, name: r.get(1)?, color: r.get(2)?, visible: r.get::<_, i64>(3)? != 0, sort: r.get(4)? })
}

fn source_from_row(r: &Row) -> rusqlite::Result<Source> {
    let config: String = r.get(3)?;
    Ok(Source {
        id: r.get(0)?,
        provider: r.get(1)?,
        name: r.get(2)?,
        config: serde_json::from_str(&config).unwrap_or(serde_json::Value::Null),
        color: r.get(4)?,
        visible: r.get::<_, i64>(5)? != 0,
        interval_min: r.get::<_, i64>(6)?.max(0) as u32,
        last_attempt_ms: r.get(7)?,
        last_ok_ms: r.get(8)?,
        last_error: r.get(9)?,
        sort: r.get(10)?,
    })
}

const SOURCE_COLS: &str = "id, provider, name, config, color, visible, interval_min, last_attempt_ms, last_ok_ms, last_error, sort";

/// A source's rows: itself, its items and what was waiting to be sent.
pub(crate) fn delete_source(conn: &rusqlite::Connection, id: &str) -> Result<()> {
    conn.execute("DELETE FROM cal_outbox WHERE source_id = ?1", [id])?;
    conn.execute("DELETE FROM cal_source_items WHERE source_id = ?1", [id])?;
    conn.execute("DELETE FROM cal_shared WHERE source_id = ?1", [id])?;
    conn.execute("DELETE FROM cal_joint WHERE id = ?1", [id])?;
    conn.execute("DELETE FROM cal_sources WHERE id = ?1", [id])?;
    Ok(())
}

impl Store {
    // ------------------------------------------------------------ calendars

    /// The notebook's own calendars, in list order.
    pub fn cal_calendars(&self) -> Result<Vec<Calendar>> {
        let mut st = self.conn.prepare_cached("SELECT id, name, color, visible, sort FROM cal_calendars ORDER BY sort, created_at, id")?;
        let rows = st.query_map([], calendar_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// First use: create "Personal" and "Trabajo" once (never again, even if the user deletes them).
    pub fn cal_ensure_defaults(&mut self) -> Result<()> {
        if self.kv_get(SEEDED_KEY)?.is_some() {
            return Ok(());
        }
        self.require(Action::Edit)?;
        let tx = self.conn.transaction()?;
        let now = now_ms();
        for (i, (id, name, color)) in [("cal_personal", "Personal", "info"), ("cal_trabajo", "Trabajo", "warning")].into_iter().enumerate() {
            tx.execute(
                "INSERT OR IGNORE INTO cal_calendars(id, name, color, visible, sort, created_at) VALUES (?1, ?2, ?3, 1, ?4, ?5)",
                params![id, name, color, i as i64, now],
            )?;
        }
        tx.execute("INSERT OR REPLACE INTO kv(key, value) VALUES (?1, ?2)", params![SEEDED_KEY, b"1".as_slice()])?;
        crate::crdt::commit(tx, &mut self.crdt)
    }

    /// Create or update a calendar.
    pub fn cal_put_calendar(&mut self, c: &Calendar) -> Result<()> {
        self.require(Action::Edit)?;
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(
            "INSERT INTO cal_calendars(id, name, color, visible, sort, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(id) DO UPDATE SET name = ?2, color = ?3, visible = ?4, sort = ?5",
            params![c.id, c.name, c.color, c.visible as i64, c.sort, now_ms()],
        )?;
        crate::crdt::commit(tx, &mut self.crdt)
    }

    /// Delete a calendar and every event in it.
    pub fn cal_delete_calendar(&mut self, id: &str) -> Result<()> {
        self.require(Action::Edit)?;
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM cal_events WHERE calendar_id = ?1", [id])?;
        tx.execute("DELETE FROM cal_calendars WHERE id = ?1", [id])?;
        crate::crdt::commit(tx, &mut self.crdt)
    }

    // ------------------------------------------------------------ own events

    /// Create or update an own event.
    pub fn cal_put_event(&mut self, e: &OwnEvent) -> Result<()> {
        self.require(Action::Edit)?;
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        write_event(&tx, &e.id, &e.calendar_id, &e.data)?;
        crate::crdt::commit(tx, &mut self.crdt)
    }

    /// Delete an own event; true if it existed.
    pub fn cal_delete_event(&mut self, id: &str) -> Result<bool> {
        self.require(Action::Edit)?;
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let there = tx.execute("DELETE FROM cal_events WHERE id = ?1", [id])? > 0;
        crate::crdt::commit(tx, &mut self.crdt)?;
        Ok(there)
    }

    /// One own event.
    pub fn cal_get_event(&self, id: &str) -> Result<Option<OwnEvent>> {
        let row = self
            .conn
            .query_row("SELECT id, calendar_id, data FROM cal_events WHERE id = ?1", [id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))
            .optional()?;
        Ok(row.and_then(|(id, calendar_id, data)| Some(OwnEvent { id, calendar_id, data: serde_json::from_str(&data).ok()? })))
    }

    fn events_where(&self, sql: &str, args: &[&dyn rusqlite::ToSql]) -> Result<Vec<OwnEvent>> {
        let mut st = self.conn.prepare_cached(sql)?;
        let mut q = st.query(args)?;
        let mut out = Vec::new();
        while let Some(r) = q.next()? {
            let data: String = r.get(2)?;
            // An unreadable row (written by a newer version) is skipped, not fatal.
            if let Ok(d) = serde_json::from_str::<ItemData>(&data) {
                out.push(OwnEvent { id: r.get(0)?, calendar_id: r.get(1)?, data: d });
            }
        }
        Ok(out)
    }

    /// Own events that may touch the days `[from_day, to_day)` (UTC-day buckets: the caller
    /// still filters precisely with `folio_core::calendar::expand`).
    pub fn cal_events_between(&self, from_day: i64, to_day: i64) -> Result<Vec<OwnEvent>> {
        self.events_where(
            "SELECT id, calendar_id, data FROM cal_events WHERE first_day < ?1 AND (last_day IS NULL OR last_day >= ?2) ORDER BY first_day, id",
            &[&to_day, &from_day],
        )
    }

    /// Every own event (for export).
    pub fn cal_all_events(&self) -> Result<Vec<OwnEvent>> {
        self.events_where("SELECT id, calendar_id, data FROM cal_events ORDER BY first_day, id", &[])
    }

    // ------------------------------------------------------------ sources

    /// The subscriptions, in list order.
    pub fn cal_sources(&self) -> Result<Vec<Source>> {
        let mut st = self.conn.prepare_cached(&format!("SELECT {SOURCE_COLS} FROM cal_sources ORDER BY sort, created_at, id"))?;
        let rows = st.query_map([], source_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Create or update a subscription's settings (not its fetch status).
    pub fn cal_put_source(&mut self, s: &Source) -> Result<()> {
        if s.provider == CAL_JOINT {
            // (its color and whether it is seen, on this device)
            self.require(Action::LocalDevice)?;
        } else {
            self.require(Action::OwnCalendars)?;
        }
        self.conn.execute(
            "INSERT INTO cal_sources(id, provider, name, config, color, visible, interval_min, sort, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(id) DO UPDATE SET provider = ?2, name = ?3, config = ?4, color = ?5, visible = ?6, interval_min = ?7, sort = ?8",
            params![s.id, s.provider, s.name, s.config.to_string(), s.color, s.visible as i64, s.interval_min, s.sort, now_ms()],
        )?;
        Ok(())
    }

    /// Delete a subscription, its cached items and its queued changes.
    pub fn cal_delete_source(&mut self, id: &str) -> Result<()> {
        self.require(Action::OwnCalendars)?;
        let tx = self.conn.transaction()?;
        delete_source(&tx, id)?;
        tx.commit()?;
        Ok(())
    }

    /// Record the outcome of a fetch attempt: on success `ok_ms` is the new age of the copy and the
    /// error is cleared; on failure the copy (and its age) stay as they were.
    pub fn cal_set_source_status(&mut self, id: &str, attempt_ms: i64, ok_ms: Option<i64>, error: Option<&str>) -> Result<()> {
        self.require(Action::OwnCalendars)?;
        self.conn.execute(
            "UPDATE cal_sources SET last_attempt_ms = ?2, last_ok_ms = COALESCE(?3, last_ok_ms), last_error = ?4 WHERE id = ?1",
            params![id, attempt_ms, ok_ms, error],
        )?;
        Ok(())
    }

    /// Replace the cached items of a source by a fresh fetch, in one transaction.
    pub fn cal_replace_items(&mut self, source_id: &str, items: &[ExternalItem]) -> Result<()> {
        self.require(Action::OwnCalendars)?;
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM cal_source_items WHERE source_id = ?1", [source_id])?;
        {
            let mut ins = tx.prepare_cached(
                "INSERT OR REPLACE INTO cal_source_items(source_id, external_id, kind, first_day, last_day, editable, sync, data)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            )?;
            for it in items {
                let (first, last) = bounds(&it.data);
                ins.execute(params![
                    source_id,
                    it.external_id,
                    kind_str(it.kind),
                    first,
                    last,
                    it.editable as i64,
                    sync_to_json(&it.sync),
                    serde_json::to_string(&it.data)?
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Cached items (of every source) that may touch `[from_day, to_day)`, with their source id.
    pub fn cal_source_items_between(&self, from_day: i64, to_day: i64) -> Result<Vec<(String, ExternalItem)>> {
        let mut st = self.conn.prepare_cached(
            "SELECT source_id, external_id, kind, editable, sync, data FROM cal_source_items
              WHERE first_day < ?1 AND (last_day IS NULL OR last_day >= ?2)",
        )?;
        let mut q = st.query(params![to_day, from_day])?;
        let mut out = Vec::new();
        while let Some(r) = q.next()? {
            let data: String = r.get(5)?;
            let Ok(data) = serde_json::from_str::<ItemData>(&data) else { continue };
            let kind = if r.get::<_, String>(2)? == "task" { ItemKind::Task } else { ItemKind::Event };
            let sync = serde_json::from_str::<SyncStatus>(&r.get::<_, String>(4)?).unwrap_or(SyncStatus::Synced);
            out.push((r.get(0)?, ExternalItem { external_id: r.get(1)?, kind, data, editable: r.get::<_, i64>(3)? != 0, sync }));
        }
        Ok(out)
    }

    /// Every cached item of every source, with its source id (for the search by title).
    pub fn cal_source_items_all(&self) -> Result<Vec<(String, ExternalItem)>> {
        let mut st = self.conn.prepare_cached("SELECT source_id, external_id, kind, editable, sync, data FROM cal_source_items")?;
        let mut q = st.query([])?;
        let mut out = Vec::new();
        while let Some(r) = q.next()? {
            let data: String = r.get(5)?;
            let Ok(data) = serde_json::from_str::<ItemData>(&data) else { continue };
            let kind = if r.get::<_, String>(2)? == "task" { ItemKind::Task } else { ItemKind::Event };
            let sync = serde_json::from_str::<SyncStatus>(&r.get::<_, String>(4)?).unwrap_or(SyncStatus::Synced);
            out.push((r.get(0)?, ExternalItem { external_id: r.get(1)?, kind, data, editable: r.get::<_, i64>(3)? != 0, sync }));
        }
        Ok(out)
    }

    /// Number of cached items per source (for the list: "23 eventos").
    pub fn cal_source_item_counts(&self) -> Result<Vec<(String, i64)>> {
        let mut st = self.conn.prepare_cached("SELECT source_id, COUNT(*) FROM cal_source_items GROUP BY source_id")?;
        let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::StoreOptions;
    use folio_core::calendar::{Wall, When};

    fn store() -> (tempfile::TempDir, Store) {
        let d = tempfile::tempdir().unwrap();
        let s = Store::create(d.path().join("n.db"), StoreOptions::default()).unwrap();
        (d, s)
    }

    fn ev(id: &str, cal: &str, day: i64) -> OwnEvent {
        OwnEvent {
            id: id.into(),
            calendar_id: cal.into(),
            data: ItemData::new("Cita", When::Floating(Wall::new(day, 600)), Some(When::Floating(Wall::new(day, 660)))),
        }
    }

    fn source(id: &str) -> Source {
        Source {
            id: id.into(),
            provider: "ics".into(),
            name: "Fac".into(),
            config: serde_json::json!({"url": "https://a.org/x.ics"}),
            color: "success".into(),
            visible: true,
            interval_min: 60,
            last_attempt_ms: None,
            last_ok_ms: None,
            last_error: None,
            sort: 0,
        }
    }

    #[test]
    fn defaults_are_seeded_once() {
        let (_d, mut s) = store();
        assert!(s.cal_calendars().unwrap().is_empty());
        s.cal_ensure_defaults().unwrap();
        let c = s.cal_calendars().unwrap();
        assert_eq!(c.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), vec!["Personal", "Trabajo"]);
        s.cal_delete_calendar("cal_personal").unwrap();
        s.cal_ensure_defaults().unwrap(); // does not bring it back
        assert_eq!(s.cal_calendars().unwrap().len(), 1);
    }

    #[test]
    fn events_round_trip_and_range_filter() {
        let (_d, mut s) = store();
        s.cal_ensure_defaults().unwrap();
        s.cal_put_event(&ev("a", "cal_personal", 100)).unwrap();
        s.cal_put_event(&ev("b", "cal_trabajo", 200)).unwrap();
        let mut rec = ev("r", "cal_personal", 50);
        rec.data.rrule = Some("FREQ=WEEKLY".into());
        s.cal_put_event(&rec).unwrap();
        let ids = |v: Vec<OwnEvent>| v.into_iter().map(|e| e.id).collect::<Vec<_>>();
        assert_eq!(ids(s.cal_events_between(95, 105).unwrap()), vec!["r", "a"]);
        assert_eq!(ids(s.cal_events_between(150, 160).unwrap()), vec!["r"]);
        assert_eq!(ids(s.cal_events_between(0, 10).unwrap()), Vec::<String>::new());
        assert_eq!(s.cal_get_event("a").unwrap().unwrap(), ev("a", "cal_personal", 100));
        // update in place
        let mut a = ev("a", "cal_trabajo", 101);
        a.data.title = "Movida".into();
        s.cal_put_event(&a).unwrap();
        assert_eq!(s.cal_get_event("a").unwrap().unwrap().data.title, "Movida");
        assert_eq!(s.cal_all_events().unwrap().len(), 3);
        assert!(s.cal_delete_event("a").unwrap());
        assert!(!s.cal_delete_event("a").unwrap());
        // deleting a calendar removes its events
        s.cal_delete_calendar("cal_trabajo").unwrap();
        assert_eq!(ids(s.cal_all_events().unwrap()), vec!["r"]);
    }

    #[test]
    fn multi_day_all_day_item_is_found_on_its_last_day() {
        let (_d, mut s) = store();
        s.cal_put_event(&OwnEvent { id: "x".into(), calendar_id: "c".into(), data: ItemData::new("v", When::Date(100), Some(When::Date(110))) }).unwrap();
        assert_eq!(s.cal_events_between(108, 109).unwrap().len(), 1);
        assert_eq!(s.cal_events_between(112, 120).unwrap().len(), 0);
    }

    #[test]
    fn source_cache_survives_a_failed_refresh_and_goes_with_the_source() {
        let (_d, mut s) = store();
        s.cal_put_source(&source("s1")).unwrap();
        let item = |id: &str, day: i64| ExternalItem {
            external_id: id.into(),
            kind: ItemKind::Event,
            data: ItemData::new("Clase", When::Instant(day * 86_400_000 + 3_600_000), None),
            editable: false,
            sync: SyncStatus::Synced,
        };
        s.cal_replace_items("s1", &[item("e1", 100), item("e2", 101)]).unwrap();
        s.cal_set_source_status("s1", 1000, Some(1000), None).unwrap();
        // a later failed attempt keeps the copy, its age, and records the error
        s.cal_set_source_status("s1", 2000, None, Some("Error 404")).unwrap();
        let src = &s.cal_sources().unwrap()[0];
        assert_eq!((src.last_attempt_ms, src.last_ok_ms, src.last_error.as_deref()), (Some(2000), Some(1000), Some("Error 404")));
        assert_eq!(s.cal_source_items_between(99, 103).unwrap().len(), 2);
        assert_eq!(s.cal_source_item_counts().unwrap(), vec![("s1".to_string(), 2)]);
        // a fresh fetch replaces the old items
        s.cal_replace_items("s1", &[item("e3", 100)]).unwrap();
        let got = s.cal_source_items_between(99, 103).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!((got[0].0.as_str(), got[0].1.external_id.as_str(), got[0].1.editable), ("s1", "e3", false));
        s.cal_delete_source("s1").unwrap();
        assert!(s.cal_sources().unwrap().is_empty());
        assert!(s.cal_source_items_between(0, 1000).unwrap().is_empty());
    }

    #[test]
    fn sync_status_and_kind_are_stored_for_any_provider() {
        let (_d, mut s) = store();
        let mut src = source("j1");
        src.provider = "jira".into();
        src.config = serde_json::json!({"site": "x"});
        s.cal_put_source(&src).unwrap();
        let it = ExternalItem {
            external_id: "PROJ-12".into(),
            kind: ItemKind::Task,
            data: ItemData::new("Arreglar", When::Date(100), None),
            editable: true,
            sync: SyncStatus::Failed("sin red".into()),
        };
        s.cal_replace_items("j1", std::slice::from_ref(&it)).unwrap();
        let got = s.cal_source_items_between(99, 101).unwrap();
        assert_eq!(got[0].1, it);
        assert_eq!(s.cal_sources().unwrap()[0].provider, "jira");
    }
}
