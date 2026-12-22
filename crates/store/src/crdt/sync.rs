//! What the sync engine (`folio-sync`, Folio Cloud C2) needs from the store: the outbox as
//! batches, acknowledging them, the members list the server holds, building the documents a bulk
//! import left unbuilt, and attachments.
//!
//! **Outbox.** `sync_outbox` keeps every local change (`io.rs`); a document is its snapshot plus
//! the entries after `crdt_docs.snapshot_seq`. The engine reads the entries after the last
//! acknowledged one (kv `local.sync.outbox_acked`) as one envelope ([`Store::sync_outbox_batch`]),
//! and after the server's ack calls [`Store::sync_outbox_acked`], which moves the mark and deletes
//! acknowledged entries the snapshot already holds (the others are still needed to load the
//! document). An entry merged by the outbox compaction gets a new seq and is sent again: the
//! receiver skips what it has.
//!
//! **Members.** In C2 the server's roster is the truth (C3 signs it): [`Store::sync_apply_roster`]
//! makes the `members` table say the same. A notebook made here before it went to the cloud has
//! the implicit owner `local`; the first roster renames it to this device's account (in
//! `crdt_peers` too, so this device's old changes are attributed to the account), and kv
//! `local.sync.member` remembers it: later handles opened with the default member act as the account.

use std::collections::HashSet;

use anyhow::{Result, bail};
use rusqlite::{OptionalExtension, TransactionBehavior, params};

use super::remote::{envelope, ext_ids};
use crate::Store;
use crate::roles::{Action, Role};
use crate::store::{KV_SYNC_MEMBER, LOCAL_MEMBER, log_op, now_ms};

/// kv key of the last outbox seq the server acknowledged (device-local).
pub(crate) const KV_OUTBOX_ACKED: &str = "local.sync.outbox_acked";

/// Local changes not yet acknowledged by the server.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OutboxPending {
    pub entries: usize,
    pub bytes: usize,
    /// When the oldest of them was written (ms since the epoch).
    pub oldest_ms: Option<i64>,
    /// The last outbox seq (0 if the outbox is empty).
    pub max_seq: i64,
}

/// Outbox entries as one envelope for [`Store::crdt_import`] on other devices.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutboxBatch {
    /// The last outbox seq in the envelope: pass it to [`Store::sync_outbox_acked`] after the ack.
    pub upto_seq: i64,
    pub entries: usize,
    /// Bytes of CRDT changes in it (before the envelope).
    pub change_bytes: usize,
    pub envelope: Vec<u8>,
}

/// One member as the server lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RosterEntry {
    pub member: String,
    pub role: Role,
}

impl Store {
    fn outbox_acked(&self) -> Result<i64> {
        Ok(self.kv_get(KV_OUTBOX_ACKED)?.and_then(|v| String::from_utf8(v).ok()).and_then(|s| s.parse().ok()).unwrap_or(0))
    }

    /// Local changes waiting for the server.
    pub fn sync_outbox_pending(&self) -> Result<OutboxPending> {
        self.require(Action::Read)?;
        let acked = self.outbox_acked()?;
        let (entries, bytes, oldest): (i64, i64, Option<i64>) = self.conn.query_row(
            "SELECT COUNT(*), COALESCE(SUM(length(change)), 0), MIN(created_at) FROM sync_outbox WHERE seq > ?1",
            [acked],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        let max_seq: i64 = self.conn.query_row("SELECT COALESCE(MAX(seq), 0) FROM sync_outbox", [], |r| r.get(0))?;
        Ok(OutboxPending { entries: entries as usize, bytes: bytes as usize, oldest_ms: oldest, max_seq })
    }

    /// The unacknowledged outbox entries, oldest first, as one envelope of at most about
    /// `max_bytes` of changes (always at least one entry, however big). `None`: nothing to send.
    pub fn sync_outbox_batch(&self, max_bytes: usize) -> Result<Option<OutboxBatch>> {
        self.require(Action::Read)?;
        let acked = self.outbox_acked()?;
        let mut st = self.conn.prepare("SELECT seq, doc_id, change FROM sync_outbox WHERE seq > ?1 ORDER BY seq")?;
        let mut rows = st.query([acked])?;
        let mut docs: Vec<(String, Vec<u8>)> = Vec::new();
        let (mut upto, mut bytes) = (0i64, 0usize);
        while let Some(r) = rows.next()? {
            let change: Vec<u8> = r.get(2)?;
            if !docs.is_empty() && bytes + change.len() > max_bytes {
                break;
            }
            upto = r.get(0)?;
            bytes += change.len();
            docs.push((r.get(1)?, change));
        }
        if docs.is_empty() {
            return Ok(None);
        }
        let entries = docs.len();
        let env = envelope(&self.conn, &self.actor.member, &self.actor.device, docs)?;
        Ok(Some(OutboxBatch { upto_seq: upto, entries, change_bytes: bytes, envelope: env }))
    }

    /// Take the notebook out of the cloud: this copy belongs to whoever has it, alone, as if it had never been
    /// published (whatever its role there was). In one transaction: the other members leave, the authorship
    /// of every change goes to the local owner (a notebook published again would be refused by the devices
    /// that join it if it had changes of someone who is not a member) and what the engine remembers
    /// (`local.sync.*`) goes. Conflicts waiting for a person stay: both versions are here, and settling them needs no
    /// server. The other handles of the file must be opened again.
    pub fn sync_unlink(&mut self) -> Result<()> {
        self.require(Action::LocalDevice)?;
        let me = self.actor.member.clone();
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if me != LOCAL_MEMBER {
            tx.execute("DELETE FROM members WHERE member_id <> ?1", [me.as_str()])?;
            let n = tx.execute("UPDATE members SET member_id = ?1, role = 'owner', sign_key = NULL, added_by = NULL, removed_at = NULL", [LOCAL_MEMBER])?;
            if n == 0 {
                tx.execute("INSERT INTO members(member_id, role, added_at) VALUES (?1, 'owner', ?2)", params![LOCAL_MEMBER, now_ms()])?;
            }
            tx.execute("UPDATE crdt_peers SET member = ?1", [LOCAL_MEMBER])?;
        }
        tx.execute("DELETE FROM kv WHERE key LIKE 'local.sync.%'", [])?;
        tx.commit()?;
        self.actor.member = LOCAL_MEMBER.into();
        self.refresh_role()?;
        Ok(())
    }

    /// The server stored the outbox entries up to `upto_seq`: move the mark and delete the ones the
    /// documents' snapshots already hold.
    pub fn sync_outbox_acked(&mut self, upto_seq: i64) -> Result<()> {
        self.require(Action::LocalDevice)?;
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let acked: i64 = tx
            .query_row("SELECT value FROM kv WHERE key = ?1", [KV_OUTBOX_ACKED], |r| r.get::<_, Vec<u8>>(0))
            .optional()?
            .and_then(|v| String::from_utf8(v).ok())
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        if upto_seq > acked {
            tx.execute("INSERT OR REPLACE INTO kv(key, value) VALUES (?1, ?2)", params![KV_OUTBOX_ACKED, upto_seq.to_string().into_bytes()])?;
        }
        let mark = upto_seq.max(acked);
        let n = tx.execute(
            "DELETE FROM sync_outbox WHERE seq <= ?1
               AND seq <= COALESCE((SELECT snapshot_seq FROM crdt_docs d WHERE d.doc_id = sync_outbox.doc_id), 0)",
            [mark],
        )?;
        tx.commit()?;
        folio_log::debug("sync: outbox acknowledged", &[("upto", mark.into()), ("trimmed", n.into())]);
        Ok(())
    }

    /// Build the documents of pages that have none yet (bulk imports leave them for later), so
    /// their content reaches the outbox and the other devices. Returns how many were built.
    pub fn sync_build_missing(&mut self) -> Result<usize> {
        self.require(Action::Read)?;
        let missing: Vec<String> = self
            .conn
            .prepare("SELECT p.id FROM pages p WHERE NOT EXISTS (SELECT 1 FROM crdt_docs d WHERE d.doc_id = 'page:' || p.id) ORDER BY p.id")?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let nb_missing: bool = self.conn.query_row("SELECT NOT EXISTS (SELECT 1 FROM crdt_docs WHERE doc_id = 'nb')", [], |r| r.get(0))?;
        if missing.is_empty() && !nb_missing {
            return Ok(0);
        }
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut done = super::flush(&tx, &mut self.crdt)?;
        let mut built = 0;
        let mut ids: Vec<String> = Vec::new();
        if nb_missing {
            ids.push(super::nb::DOC.to_string());
        }
        ids.extend(missing.iter().map(|p| super::page::doc_id(p)));
        for id in ids {
            if done.iter().any(|l| l.id == id) {
                continue;
            }
            let Some(l) = super::ensure(&tx, &mut self.crdt, &id)? else { continue };
            built += 1;
            let more = if id.starts_with("page:") { ext_ids(&l.doc) } else { Vec::new() };
            done.push(l);
            for eid in more {
                if done.iter().any(|x| x.id == eid) {
                    continue;
                }
                if let Some(e) = super::ensure(&tx, &mut self.crdt, &eid)? {
                    done.push(e);
                }
            }
        }
        tx.commit()?;
        self.crdt.install(done);
        if built > 0 {
            folio_log::info("sync: documents built for unbuilt pages", &[("docs", built.into())]);
        }
        Ok(built)
    }

    /// The whole notebook as one envelope (every document, built if needed) and the outbox seq it
    /// covers: the first snapshot of a notebook going to the cloud, and later snapshots.
    pub fn sync_snapshot(&mut self) -> Result<(Vec<u8>, i64)> {
        self.require(Action::Read)?;
        let env = self.crdt_export_all()?;
        let max_seq: i64 = self.conn.query_row("SELECT COALESCE(MAX(seq), 0) FROM sync_outbox", [], |r| r.get(0))?;
        Ok((env, max_seq))
    }

    /// Make the members table say what the notebook's roster says (the sync engine checks the owner's
    /// signature first, `folio_cloud_proto::roster`). `me`: this device's account. Returns whether anything
    /// changed. A roster without exactly one owner is refused.
    pub fn sync_apply_roster(&mut self, me: &str, roster: &[RosterEntry]) -> Result<bool> {
        self.require(Action::LocalDevice)?;
        if me.is_empty() || roster.iter().any(|e| e.member.is_empty() || e.member == LOCAL_MEMBER) {
            bail!("roster member ids must be account ids");
        }
        if roster.iter().filter(|e| e.role == Role::Owner).count() != 1 {
            bail!("a roster has exactly one owner");
        }
        let wanted: HashSet<&str> = roster.iter().map(|e| e.member.as_str()).collect();
        if wanted.len() != roster.len() {
            bail!("a member is listed twice in the roster");
        }
        let actor = self.actor.clone();
        let now = now_ms();
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let before: Vec<(String, String, Option<i64>)> = tx
            .prepare("SELECT member_id, role, removed_at FROM members ORDER BY member_id")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let has_me = before.iter().any(|(m, _, _)| m == me);
        let local_active = before.iter().any(|(m, _, r)| m == LOCAL_MEMBER && r.is_none());
        let mut renamed = false;
        if !has_me && local_active {
            tx.execute("UPDATE members SET member_id = ?1 WHERE member_id = ?2", params![me, LOCAL_MEMBER])?;
            tx.execute("UPDATE crdt_peers SET member = ?1 WHERE member = ?2", params![me, LOCAL_MEMBER])?;
            renamed = true;
        }
        // Everyone not listed is removed first, so the owner can move without two owners at once.
        let listed: Vec<String> = roster.iter().map(|e| e.member.clone()).collect();
        let active: Vec<String> = tx
            .prepare("SELECT member_id FROM members WHERE removed_at IS NULL")?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        for m in active.iter().filter(|m| !listed.contains(m)) {
            tx.execute("UPDATE members SET removed_at = ?2 WHERE member_id = ?1", params![m, now])?;
        }
        for e in roster.iter().filter(|e| e.role != Role::Owner).chain(roster.iter().filter(|e| e.role == Role::Owner)) {
            tx.execute(
                "INSERT INTO members(member_id, role, name, sign_key, added_by, added_at, removed_at) VALUES (?1, ?2, NULL, NULL, 'cloud', ?3, NULL)
                 ON CONFLICT(member_id) DO UPDATE SET role = excluded.role, removed_at = NULL",
                params![e.member, e.role.as_str(), now],
            )?;
        }
        let owners: i64 = tx.query_row("SELECT COUNT(*) FROM members WHERE role = 'owner' AND removed_at IS NULL", [], |r| r.get(0))?;
        if owners != 1 {
            bail!("the roster would leave {owners} owners");
        }
        let after: Vec<(String, String, Option<i64>)> = tx
            .prepare("SELECT member_id, role, removed_at FROM members ORDER BY member_id")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let changed = renamed
            || before.len() != after.len()
            || before.iter().zip(&after).any(|(a, b)| a.0 != b.0 || a.1 != b.1 || a.2.is_some() != b.2.is_some());
        if changed {
            log_op(&tx, &actor, None, None, "member.sync", Some(&serde_json::json!({ "members": roster.len(), "renamed_local": renamed }).to_string()))?;
        }
        // This handle now acts as the account: so does every later handle opened with the default
        // member (`Store::open*`, `KV_SYNC_MEMBER`).
        if actor.member == me || (renamed && actor.member == LOCAL_MEMBER) {
            tx.execute("INSERT OR REPLACE INTO kv(key, value) VALUES (?1, ?2)", params![KV_SYNC_MEMBER, me.as_bytes()])?;
        }
        tx.commit()?;
        if renamed && self.actor.member == LOCAL_MEMBER {
            self.actor.member = me.to_string();
            self.crdt.member = me.to_string();
        }
        self.refresh_role()?;
        Ok(changed)
    }

    /// Hashes of the attachments the notebook's blocks and pages point at (`attachments/<sha256>…`
    /// in a block's text or in any string of a block's or page's `extra`).
    pub fn sync_attachments_referenced(&self) -> Result<Vec<String>> {
        self.require(Action::Read)?;
        fn walk(v: &serde_json::Value, out: &mut HashSet<String>) {
            match v {
                serde_json::Value::String(s) => {
                    if let Some(h) = crate::attachment_hash_from_path(s) {
                        out.insert(h);
                    }
                }
                serde_json::Value::Array(a) => a.iter().for_each(|x| walk(x, out)),
                serde_json::Value::Object(m) => m.values().for_each(|x| walk(x, out)),
                _ => {}
            }
        }
        let mut out = HashSet::new();
        let mut st = self.conn.prepare("SELECT text, extra FROM blocks UNION ALL SELECT '', extra FROM pages")?;
        let mut rows = st.query([])?;
        while let Some(r) = rows.next()? {
            let text: String = r.get(0)?;
            if let Some(h) = crate::attachment_hash_from_path(&text) {
                out.insert(h);
            }
            if let Some(extra) = r.get::<_, Option<String>>(1)? {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&extra) {
                    walk(&v, &mut out);
                }
            }
        }
        let mut v: Vec<String> = out.into_iter().collect();
        v.sort();
        Ok(v)
    }

    /// Keep an attachment that arrived from another device (its block already points at it). Not
    /// an edit: a reader's device keeps the attachments it is shown too.
    pub fn sync_put_attachment(&mut self, bytes: &[u8], original_name: Option<&str>, mime: Option<&str>) -> Result<crate::AttachmentInfo> {
        self.require(Action::LocalDevice)?;
        self.add_attachment_bytes_unchecked(bytes, original_name, mime)
    }
}

#[cfg(test)]
mod tests {
    use crate::roles::Role;
    use crate::{RosterEntry, Store, StoreOptions, Synchronous};
    use folio_core::Block;

    fn store(dir: &tempfile::TempDir, name: &str, member: &str) -> Store {
        let o = StoreOptions { synchronous: Synchronous::Off, device: Some(name.into()), member: member.into(), ..Default::default() };
        Store::create(dir.path().join(format!("{name}.db")), o).unwrap()
    }

    fn roster(v: &[(&str, Role)]) -> Vec<RosterEntry> {
        v.iter().map(|(m, r)| RosterEntry { member: m.to_string(), role: *r }).collect()
    }

    #[test]
    fn outbox_batches_ack_and_trim() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = store(&dir, "a", crate::LOCAL_MEMBER);
        let page = a.create_page(None, "P").unwrap().id;
        a.update_block_text(&page, &format!("{page}_b0"), "hello").unwrap();
        let p = a.sync_outbox_pending().unwrap();
        assert!(p.entries >= 2, "{p:?}");
        let b1 = a.sync_outbox_batch(1 << 20).unwrap().unwrap();
        assert_eq!(b1.entries, p.entries);
        // Small limit: one entry at a time.
        let one = a.sync_outbox_batch(1).unwrap().unwrap();
        assert_eq!(one.entries, 1);
        // Another store takes the envelope as any export.
        let mut b = store(&dir, "b", crate::LOCAL_MEMBER);
        let rep = b.crdt_import(&b1.envelope).unwrap();
        assert!(rep.rejected.is_empty());
        assert!(rep.tree, "a new page is a tree change");
        assert_eq!(rep.pages.iter().cloned().collect::<Vec<_>>(), vec![page.clone()]);
        assert_eq!(b.load_blocks(&page).unwrap()[0].text, "hello");
        assert_eq!(crate::crdt_envelope_sender(&b1.envelope).unwrap(), (crate::LOCAL_MEMBER.to_string(), "a".to_string()));
        a.sync_outbox_acked(b1.upto_seq).unwrap();
        assert_eq!(a.sync_outbox_pending().unwrap().entries, 0);
        assert!(a.sync_outbox_batch(1 << 20).unwrap().is_none());
        // The document still loads (entries the snapshot does not hold were kept) and edits go on.
        a.update_block_text(&page, &format!("{page}_b0"), "hello world").unwrap();
        let b2 = a.sync_outbox_batch(1 << 20).unwrap().unwrap();
        assert_eq!(b2.entries, 1);
        let rep = b.crdt_import(&b2.envelope).unwrap();
        assert_eq!(b.load_blocks(&page).unwrap()[0].text, "hello world");
        assert!(!rep.tree, "typing is not a tree change");
        assert!(rep.pages.contains(&page));
        // The same changes again: nothing to read again.
        let rep = b.crdt_import(&b2.envelope).unwrap();
        assert!(rep.pages.is_empty() && !rep.tree, "{rep:?}");
        assert!(a.check_crdt_consistency().unwrap().is_empty());
    }

    #[test]
    fn roster_renames_local_and_follows_the_server() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = store(&dir, "a", crate::LOCAL_MEMBER);
        a.create_page(None, "P").unwrap();
        assert!(a.sync_apply_roster("acc-a", &roster(&[("acc-a", Role::Owner), ("acc-b", Role::Editor), ("acc-r", Role::Reader)])).unwrap());
        assert_eq!(a.actor().member, "acc-a");
        assert_eq!(a.role(), Some(Role::Owner));
        assert!(a.member(crate::LOCAL_MEMBER).unwrap().is_none());
        assert_eq!(a.member("acc-r").unwrap().unwrap().role, Role::Reader);
        // The same roster again changes nothing.
        assert!(!a.sync_apply_roster("acc-a", &roster(&[("acc-a", Role::Owner), ("acc-b", Role::Editor), ("acc-r", Role::Reader)])).unwrap());
        // A member dropped, another promoted; ownership moves.
        a.sync_apply_roster("acc-a", &roster(&[("acc-a", Role::Editor), ("acc-b", Role::Owner)])).unwrap();
        assert_eq!(a.role(), Some(Role::Editor));
        assert!(a.member("acc-r").unwrap().unwrap().removed_at.is_some());
        // Refused: no owner, two owners, the local id.
        assert!(a.sync_apply_roster("acc-a", &roster(&[("acc-a", Role::Editor)])).is_err());
        assert!(a.sync_apply_roster("acc-a", &roster(&[("acc-a", Role::Owner), ("acc-b", Role::Owner)])).is_err());
        assert!(a.sync_apply_roster("acc-a", &roster(&[("local", Role::Owner)])).is_err());
        // A fresh store opened as a reader account: it may not edit.
        let mut r = store(&dir, "r", "acc-r");
        r.sync_apply_roster("acc-r", &roster(&[("acc-a", Role::Owner), ("acc-r", Role::Reader)])).unwrap();
        assert_eq!(r.role(), Some(Role::Reader));
        assert!(r.create_page(None, "no").is_err());
    }

    /// After the first roster, a handle opened with the default member acts as the account (the app
    /// opens its writer and readers that way); a restored copy keeps acting as it but loses the link.
    #[test]
    fn published_notebook_reopens_as_the_account() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("p.db");
        let opts = || StoreOptions { synchronous: Synchronous::Off, ..Default::default() };
        let mut a = Store::create(&path, opts()).unwrap();
        a.create_page(None, "P").unwrap();
        assert_eq!(a.kv_get(crate::KV_SYNC_MEMBER).unwrap(), None);
        a.sync_apply_roster("acc-a", &roster(&[("acc-a", Role::Owner)])).unwrap();
        a.kv_set("local.sync.notebook", b"nb-1").unwrap();
        a.kv_set("local.sync.cursor", b"7").unwrap();
        assert_eq!(a.kv_get(crate::KV_SYNC_MEMBER).unwrap().as_deref(), Some(&b"acc-a"[..]));
        let device = a.actor().device;
        drop(a);
        let mut b = Store::open(&path, opts()).unwrap();
        assert_eq!(b.actor().member, "acc-a");
        assert_eq!(b.actor().device, device, "one device id per file");
        assert_eq!(b.role(), Some(Role::Owner));
        b.create_page(None, "still editable").unwrap();
        // Another explicit member is not overridden.
        drop(b);
        let r = Store::open(&path, StoreOptions { member: "acc-r".into(), ..opts() }).unwrap();
        assert_eq!(r.actor().member, "acc-r");
        assert_eq!(r.role(), None);
        drop(r);
        // A restore (the marker `backup.rs` leaves): new device, no cloud link, same member.
        std::fs::File::create(crate::store::new_device_marker(&path)).unwrap();
        let c = Store::open(&path, opts()).unwrap();
        assert_ne!(c.actor().device, device);
        assert_eq!(c.kv_get("local.sync.notebook").unwrap(), None);
        assert_eq!(c.kv_get("local.sync.cursor").unwrap(), None);
        assert_eq!(c.actor().member, "acc-a");
        assert_eq!(c.role(), Some(Role::Owner));
    }

    /// Unlinked, the copy is its holder's alone: even a reader's, with every change theirs, conflicts still to
    /// settle and nothing left of the link.
    #[test]
    fn unlinking_makes_the_notebook_local_again() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = store(&dir, "a", crate::LOCAL_MEMBER);
        let page = a.create_page(None, "P").unwrap().id;
        let b0 = format!("{page}_b0");
        a.sync_apply_roster("acc-a", &roster(&[("acc-a", Role::Owner), ("acc-b", Role::Editor)])).unwrap();
        let mut b = store(&dir, "b", "acc-b");
        b.sync_apply_roster("acc-b", &roster(&[("acc-a", Role::Owner), ("acc-b", Role::Editor)])).unwrap();
        b.crdt_import(&a.crdt_export_all().unwrap()).unwrap();
        a.delete_block(&page, &b0).unwrap();
        b.update_block_text(&page, &b0, "still here").unwrap();
        b.crdt_import(&a.crdt_export_all().unwrap()).unwrap();
        assert_eq!(b.crdt_conflicts().unwrap().len(), 1);
        b.sync_apply_roster("acc-b", &roster(&[("acc-a", Role::Owner), ("acc-b", Role::Reader)])).unwrap();
        b.kv_set("local.sync.notebook", b"nb-1").unwrap();
        assert!(b.create_page(None, "no").is_err());

        b.sync_unlink().unwrap();
        assert_eq!(b.actor().member, crate::LOCAL_MEMBER);
        assert_eq!(b.role(), Some(Role::Owner));
        assert!(b.member("acc-a").unwrap().is_none() && b.member("acc-b").unwrap().is_none());
        assert_eq!(b.kv_get("local.sync.notebook").unwrap(), None);
        assert_eq!(b.kv_get(crate::KV_SYNC_MEMBER).unwrap(), None);
        let others: i64 = b.conn.query_row("SELECT COUNT(*) FROM crdt_peers WHERE member <> 'local'", [], |r| r.get(0)).unwrap();
        assert_eq!(others, 0);
        let c = b.crdt_conflicts().unwrap();
        assert!(b.resolve_conflict(c[0].id, crate::Resolution::Keep).unwrap());
        assert_eq!(b.load_blocks(&page).unwrap()[0].text, "still here");
        assert!(b.check_crdt_consistency().unwrap().is_empty());
        // Again, and on a notebook that never was in the cloud: nothing happens.
        b.sync_unlink().unwrap();
        assert_eq!(b.role(), Some(Role::Owner));
        // Published again by someone else.
        assert!(b.sync_apply_roster("acc-c", &roster(&[("acc-c", Role::Owner)])).unwrap());
        assert_eq!(b.actor().member, "acc-c");
    }

    /// A handle acting as another member than the roster's `me` leaves the mark alone.
    #[test]
    fn roster_mark_only_for_this_handles_member() {
        let dir = tempfile::tempdir().unwrap();
        let mut r = store(&dir, "r", "acc-r");
        r.sync_apply_roster("acc-x", &roster(&[("acc-a", Role::Owner), ("acc-r", Role::Reader)])).unwrap();
        assert_eq!(r.kv_get(crate::KV_SYNC_MEMBER).unwrap(), None);
    }

    #[test]
    fn unbuilt_pages_are_built_for_sync() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = store(&dir, "a", crate::LOCAL_MEMBER);
        a.create_page(None, "first").unwrap();
        let pages = vec![crate::NewPage {
            id: "bulk1".into(),
            parent: None,
            title: "Bulk".into(),
            emoji: None,
            extra: Default::default(),
            blocks: vec![Block { id: "bb1".into(), kind: "paragraph".into(), text: "imported".into(), depth: 0, checked: None, extra: Default::default() }],
            attachment_refs: Vec::new(),
        }];
        a.insert_pages(&pages, &|| false).unwrap();
        assert!(!a.crdt_doc_ids().unwrap().contains(&"page:bulk1".to_string()));
        assert_eq!(a.sync_build_missing().unwrap(), 1);
        assert!(a.crdt_doc_ids().unwrap().contains(&"page:bulk1".to_string()));
        assert_eq!(a.sync_build_missing().unwrap(), 0);
        let mut b = store(&dir, "b", crate::LOCAL_MEMBER);
        b.crdt_import(&a.sync_outbox_batch(1 << 24).unwrap().unwrap().envelope).unwrap();
        assert_eq!(b.load_blocks("bulk1").unwrap()[0].text, "imported");
    }

    #[test]
    fn referenced_attachments_and_put() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = store(&dir, "a", crate::LOCAL_MEMBER);
        let page = a.create_page(None, "P").unwrap().id;
        let info = a.add_attachment_bytes(b"picture", Some("p.png"), None).unwrap();
        let mut extra = serde_json::Map::new();
        extra.insert("src".into(), serde_json::Value::String(info.v1_relative_path()));
        a.insert_block(&page, None, None, &Block { id: "img".into(), kind: "image".into(), text: String::new(), depth: 0, checked: None, extra }).unwrap();
        assert_eq!(a.sync_attachments_referenced().unwrap(), vec![info.hash.clone()]);
        let mut r = store(&dir, "r", "acc-r");
        r.sync_apply_roster("acc-r", &roster(&[("acc-a", Role::Owner), ("acc-r", Role::Reader)])).unwrap();
        let got = r.sync_put_attachment(b"picture", Some("p.png"), None).unwrap();
        assert_eq!(got.hash, info.hash);
    }
}
