//! A page's versions between the devices of a notebook (Folio Cloud, C4). Each device sends the versions it takes;
//! the others list them (`cloud_versions`) and fetch one only when someone looks at it, and then it is a version
//! like any other (`snapshots`, with `origin`: the device it was taken on).
//!
//! What this device's history loses (thinned, deleted, the page deleted for good) it also takes back from the
//! cloud, but for what only got too old here: how long the cloud keeps versions is the plan's, not this file's.

use anyhow::{Result, anyhow, bail};
use folio_core::Block;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use uuid::Uuid;

use crate::history::{self, SnapshotInfo, SnapshotReason};
use crate::roles::Action;
use crate::store::Store;

/// Where the list of the server's versions was left, and for how many days its owner's plan keeps them.
const KV_CURSOR: &str = "local.sync.versions";
pub const KV_VERSION_DAYS: &str = "local.sync.version_days";

/// What a version in the cloud is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloudVersion {
    pub uid: String,
    pub page: String,
    pub at_ms: i64,
    pub reason: String,
    pub label: Option<String>,
    pub blocks: usize,
    pub title: String,
    pub device: String,
}

/// A change of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CloudVersionChange {
    There(CloudVersion),
    /// `again`: the notebook's keys changed, and whoever took it sends it again.
    Gone { uid: String, again: bool },
}

/// This copy of the notebook is no longer the one that sent them.
pub(crate) fn forget(conn: &Connection) -> Result<()> {
    conn.execute_batch("UPDATE snapshots SET sent = 0, uid = NULL WHERE origin IS NULL; DELETE FROM cloud_versions; DELETE FROM cloud_drops;")?;
    Ok(())
}

/// The versions of a page that are only in the cloud. Their `id` is negative: [`Store::cloud_version_of`].
pub(crate) fn only_there(conn: &Connection, page: &str) -> Result<Vec<SnapshotInfo>> {
    let mut st = conn.prepare_cached(
        "SELECT -v.n, v.page_id, v.at, v.reason, v.label, v.blocks, v.title, v.device FROM cloud_versions v
         WHERE v.page_id = ?1 AND NOT EXISTS (SELECT 1 FROM snapshots s WHERE s.uid = v.uid)",
    )?;
    let v = st
        .query_map([page], |r| {
            Ok(SnapshotInfo {
                id: r.get(0)?,
                page_id: r.get(1)?,
                created_at_ms: r.get(2)?,
                reason: SnapshotReason::parse(&r.get::<_, String>(3)?),
                label: r.get(4)?,
                pinned: false,
                n_blocks: r.get::<_, i64>(5)?.max(0) as usize,
                title: r.get(6)?,
                op_mark: 0,
                origin: Some(r.get(7)?),
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(v)
}

impl Store {
    /// The cloud's id of a version that is not here (a negative [`SnapshotInfo::id`]).
    pub fn cloud_version_of(&self, id: i64) -> Result<Option<String>> {
        Ok(self.conn.query_row("SELECT uid FROM cloud_versions WHERE n = ?1", [id.checked_neg().unwrap_or(0)], |r| r.get(0)).optional()?)
    }

    pub fn sync_versions_cursor(&self) -> Result<u64> {
        Ok(self.kv_get(KV_CURSOR)?.and_then(|v| String::from_utf8(v).ok()?.parse().ok()).unwrap_or(0))
    }

    /// The versions taken here since `since_ms` that the server does not have, newest first.
    pub fn sync_versions_unsent(&mut self, since_ms: i64, max: usize) -> Result<Vec<(i64, CloudVersion)>> {
        self.require(Action::LocalDevice)?;
        let ids: Vec<(i64, Option<String>)> = {
            let mut st = self.conn.prepare_cached("SELECT id, uid FROM snapshots WHERE sent = 0 AND origin IS NULL AND created_at >= ?1 ORDER BY created_at DESC, id DESC LIMIT ?2")?;
            st.query_map(params![since_ms, max as i64], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
        };
        let mut out = Vec::with_capacity(ids.len());
        for (id, uid) in ids {
            let uid = match uid {
                Some(u) => u,
                None => {
                    let u = Uuid::new_v4().to_string();
                    self.conn.execute("UPDATE snapshots SET uid = ?2 WHERE id = ?1", params![id, u])?;
                    u
                }
            };
            let Some(i) = self.snapshot_info(id)? else { continue };
            out.push((
                id,
                CloudVersion {
                    uid,
                    page: i.page_id,
                    at_ms: i.created_at_ms,
                    reason: i.reason.as_str().into(),
                    label: i.label,
                    blocks: i.n_blocks,
                    title: i.title,
                    device: String::new(),
                },
            ));
        }
        Ok(out)
    }

    /// What the cloud keeps of a version: its page's meta on the first line, a block on each of the others.
    pub fn sync_version_content(&self, id: i64) -> Result<Option<Vec<u8>>> {
        history::content_in(&self.conn, id)
    }

    pub fn sync_version_sent(&mut self, id: i64) -> Result<()> {
        self.require(Action::LocalDevice)?;
        self.conn.execute("UPDATE snapshots SET sent = 1 WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Versions sent from here that this history no longer has.
    pub fn sync_versions_to_drop(&self, max: usize) -> Result<Vec<String>> {
        let mut st = self.conn.prepare_cached("SELECT uid FROM cloud_drops LIMIT ?1")?;
        Ok(st.query_map([max as i64], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
    }

    pub fn sync_versions_dropped(&mut self, uids: &[String]) -> Result<()> {
        self.require(Action::LocalDevice)?;
        let tx = self.conn.transaction()?;
        for u in uids {
            tx.prepare_cached("DELETE FROM cloud_drops WHERE uid = ?1")?.execute([u])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Take the changes of the server's list, up to `cursor`. `from_scratch`: they are the whole list.
    pub fn sync_versions_apply(&mut self, changes: &[CloudVersionChange], cursor: u64, days: u32, from_scratch: bool) -> Result<()> {
        self.require(Action::LocalDevice)?;
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if from_scratch {
            tx.execute("DELETE FROM cloud_versions", [])?;
        }
        for c in changes {
            match c {
                CloudVersionChange::There(v) => {
                    tx.prepare_cached(
                        "INSERT INTO cloud_versions(uid, page_id, at, reason, label, blocks, title, device) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                         ON CONFLICT(uid) DO UPDATE SET page_id = excluded.page_id, at = excluded.at, title = excluded.title, device = excluded.device",
                    )?
                    .execute(params![v.uid, v.page, v.at_ms, v.reason, v.label, v.blocks as i64, v.title, v.device])?;
                    // One of this device, sent by an earlier try whose answer was lost.
                    tx.prepare_cached("UPDATE snapshots SET sent = 1 WHERE uid = ?1 AND origin IS NULL")?.execute([&v.uid])?;
                }
                CloudVersionChange::Gone { uid, again } => {
                    tx.prepare_cached("DELETE FROM cloud_versions WHERE uid = ?1")?.execute([uid])?;
                    if *again {
                        tx.prepare_cached("UPDATE snapshots SET sent = 0 WHERE uid = ?1 AND origin IS NULL")?.execute([uid])?;
                    }
                }
            }
        }
        let cut = crate::store::now_ms() - i64::from(days) * 86_400_000;
        tx.execute("DELETE FROM cloud_versions WHERE at < ?1", [cut])?;
        for (k, v) in [(KV_CURSOR, cursor.to_string()), (KV_VERSION_DAYS, days.to_string())] {
            tx.execute("INSERT INTO kv(key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value", params![k, v.as_bytes()])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// The server no longer has it.
    pub fn sync_version_missing(&mut self, uid: &str) -> Result<()> {
        self.require(Action::LocalDevice)?;
        self.conn.execute("DELETE FROM cloud_versions WHERE uid = ?1", [uid])?;
        Ok(())
    }

    /// Keep a version fetched from the cloud among the page's. Its id here.
    pub fn sync_version_put(&mut self, uid: &str, content: &[u8]) -> Result<i64> {
        self.require(Action::LocalDevice)?;
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if let Some(id) = tx.query_row("SELECT id FROM snapshots WHERE uid = ?1", [uid], |r| r.get(0)).optional()? {
            return Ok(id);
        }
        let (page, at, reason, label, device): (String, i64, String, Option<String>, String) = tx
            .query_row("SELECT page_id, at, reason, label, device FROM cloud_versions WHERE uid = ?1", [uid], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))
            .optional()?
            .ok_or_else(|| anyhow!("the version is no longer in the cloud"))?;
        let text = std::str::from_utf8(content)?;
        let (meta, rest) = text.split_once('\n').unwrap_or((text, ""));
        let meta = history::meta_from_json(meta)?;
        let blocks = rest.split('\n').filter(|l| !l.is_empty()).map(serde_json::from_str::<Block>).collect::<Result<Vec<_>, _>>()?;
        let mut ids = std::collections::HashSet::new();
        if blocks.iter().any(|b| b.id.is_empty() || !ids.insert(b.id.as_str())) {
            bail!("a version with two blocks of the same id");
        }
        let id = history::write_in(&tx, &page, SnapshotReason::parse(&reason), label.as_deref(), at, 0, &meta, &blocks, false)?.expect("not skipped");
        tx.execute("UPDATE snapshots SET uid = ?2, origin = ?3, sent = 1 WHERE id = ?1", params![id, uid, device])?;
        tx.commit()?;
        Ok(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Retention, StoreOptions, Synchronous};

    fn store(d: &tempfile::TempDir, n: &str) -> Store {
        Store::create(d.path().join(n), StoreOptions { synchronous: Synchronous::Off, ..Default::default() }).unwrap()
    }

    fn hand_over(a: &mut Store, b: &mut Store, cursor: u64) -> Vec<String> {
        let mut uids = Vec::new();
        for (id, mut v) in a.sync_versions_unsent(0, 100).unwrap() {
            a.sync_version_sent(id).unwrap();
            v.device = "Laptop".into();
            uids.push(v.uid.clone());
            b.sync_versions_apply(&[CloudVersionChange::There(v)], cursor, 30, false).unwrap();
        }
        uids
    }

    #[test]
    fn a_version_of_another_device_is_listed_fetched_and_restored() {
        let d = tempfile::tempdir().unwrap();
        let (mut a, mut b) = (store(&d, "a"), store(&d, "b"));
        let page = a.create_page(None, "Plan").unwrap().id;
        let b0 = format!("{page}_b0");
        a.update_block_text(&page, &b0, "first").unwrap();
        b.crdt_import(&a.crdt_export_all().unwrap()).unwrap();
        let s = a.create_snapshot(&page, SnapshotReason::Manual, Some("good")).unwrap();
        let uid = hand_over(&mut a, &mut b, 3).remove(0);
        assert!(a.sync_versions_unsent(0, 100).unwrap().is_empty());
        assert_eq!(b.sync_versions_cursor().unwrap(), 3);

        let l = b.list_snapshots(&page).unwrap();
        assert_eq!((l.len(), l[0].origin.as_deref(), l[0].label.as_deref(), l[0].created_at_ms), (1, Some("Laptop"), Some("good"), s.created_at_ms));
        assert!(l[0].id < 0 && b.load_snapshot(l[0].id).unwrap().is_none());
        assert_eq!(b.cloud_version_of(l[0].id).unwrap().as_deref(), Some(uid.as_str()));

        b.update_block_text(&page, &b0, "second").unwrap();
        let content = a.sync_version_content(s.id).unwrap().unwrap();
        let id = b.sync_version_put(&uid, &content).unwrap();
        assert_eq!(b.sync_version_put(&uid, &content).unwrap(), id, "twice is once");
        let l = b.list_snapshots(&page).unwrap();
        assert_eq!((l.len(), l[0].id, l[0].origin.as_deref()), (1, id, Some("Laptop")));
        b.restore_snapshot(id).unwrap();
        assert_eq!(b.load_blocks(&page).unwrap()[0].text, "first");
        // Not one of its own: it is not sent, and deleting it here takes nothing from the cloud.
        assert!(b.sync_versions_unsent(0, 100).unwrap().iter().all(|(i, _)| *i != id));
        b.delete_snapshot(id).unwrap();
        assert!(b.sync_versions_to_drop(10).unwrap().is_empty());
        assert_eq!(b.list_snapshots(&page).unwrap().iter().filter(|s| s.origin.is_some()).count(), 1, "still in the cloud");
        b.sync_versions_apply(&[CloudVersionChange::Gone { uid, again: false }], 4, 30, false).unwrap();
        assert!(b.list_snapshots(&page).unwrap().iter().all(|s| s.origin.is_none()));
        assert!(b.sync_version_put("nothing", &content).is_err());
    }

    #[test]
    fn what_the_history_loses_leaves_the_cloud_but_for_its_age() {
        let d = tempfile::tempdir().unwrap();
        let (mut a, mut b) = (store(&d, "a"), store(&d, "b"));
        let page = a.create_page(None, "P").unwrap().id;
        let day = 86_400_000;
        let now = 400 * day;
        let old = a.create_snapshot_at(&page, SnapshotReason::Auto, None, now - 200 * day).unwrap();
        let mut ids = vec![old.id];
        for h in [1, 2, 3] {
            ids.push(a.create_snapshot_at(&page, SnapshotReason::Auto, None, now - 3 * day + h).unwrap().id);
        }
        a.create_snapshot_at(&page, SnapshotReason::Manual, None, now).unwrap();
        hand_over(&mut a, &mut b, 1);
        a.prune_snapshots_at(Some(&page), now, &Retention::default()).unwrap();
        // Two of the same day went; the one of 200 days ago went only from here.
        assert_eq!(a.sync_versions_to_drop(10).unwrap().len(), 2);
        let gone = a.sync_versions_to_drop(10).unwrap();
        a.sync_versions_dropped(&gone).unwrap();
        assert!(a.sync_versions_to_drop(10).unwrap().is_empty());

        // New keys: what was sent goes again, unless its owner emptied the history.
        let uid = a.sync_versions_unsent(0, 10).unwrap();
        assert!(uid.is_empty());
        let mine: String = a.conn.query_row("SELECT uid FROM snapshots ORDER BY id DESC LIMIT 1", [], |r| r.get(0)).unwrap();
        a.sync_versions_apply(&[CloudVersionChange::Gone { uid: mine.clone(), again: false }], 2, 30, false).unwrap();
        assert!(a.sync_versions_unsent(0, 10).unwrap().is_empty());
        a.sync_versions_apply(&[CloudVersionChange::Gone { uid: mine.clone(), again: true }], 3, 30, false).unwrap();
        assert_eq!(a.sync_versions_unsent(0, 10).unwrap()[0].1.uid, mine);
        a.sync_unlink().unwrap();
        assert!(a.sync_versions_unsent(0, 10).unwrap().iter().all(|(_, v)| v.uid != mine));
    }
}
