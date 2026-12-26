//! Reading and writing CRDT documents, the outbox and the dirty marks in SQLite.

use std::collections::HashMap;

use anyhow::{Context, Result};
use loro::{ExportMode, LoroDoc, VersionVector};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use crate::store::{extra_from_sql, now_ms};

/// The snapshot of a document is rewritten (and the changes after it stop being replayed at load)
/// after this many local changes, or once the changes weigh `COMPACT_MIN_BYTES` and a quarter of the
/// snapshot: a big page is not rewritten every few keystrokes.
const COMPACT_CHANGES: i64 = 1000;
const COMPACT_MIN_BYTES: i64 = 64 * 1024;
/// Outbox entries of one document already folded into its snapshot are merged into one entry when
/// there are more than this many.
const OUTBOX_COALESCE: i64 = 2000;

/// First 8 bytes of SHA-256 of `parts`, as a Loro peer id (never `u64::MAX`, which Loro refuses).
pub(crate) fn h64(parts: &[&[u8]]) -> u64 {
    let mut h = Sha256::new();
    for p in parts {
        h.update((p.len() as u64).to_le_bytes());
        h.update(p);
    }
    let d = h.finalize();
    let v = u64::from_le_bytes(d[..8].try_into().expect("8 bytes"));
    if v == u64::MAX { v - 1 } else { v }
}

/// Short hex SHA-256 of a string (content fingerprints in the documents).
pub(crate) fn hash_hex(s: &str) -> String {
    let d = Sha256::digest(s.as_bytes());
    d[..12].iter().map(|b| format!("{b:02x}")).collect()
}

/// The Loro peer id of a device: derived from its id, so it is the same for every handle of the
/// notebook on that device (and different on a restored copy, which gets a new device id).
pub(crate) fn device_peer(device: &str) -> u64 {
    h64(&[b"folio-peer-1", device.as_bytes()])
}

/// A fresh, configured, empty document.
pub(crate) fn new_doc() -> LoroDoc {
    let d = LoroDoc::new();
    d.config_text_style(super::text::styles());
    d
}

/// Documents of this handle kept in memory between transactions. An entry is only used when its
/// generation equals `crdt_heads.gen` (every write bumps it), so another handle's write is never
/// missed.
#[derive(Default)]
pub(crate) struct Cache {
    docs: HashMap<String, (i64, LoroDoc)>,
}

impl Cache {
    pub fn take(&mut self, id: &str, generation: i64) -> Option<LoroDoc> {
        match self.docs.remove(id) {
            Some((g, d)) if g == generation => Some(d),
            _ => None,
        }
    }

    pub fn put(&mut self, id: String, generation: i64, doc: LoroDoc) {
        // A handful of documents: the notebook and the pages being edited.
        if self.docs.len() >= 16 {
            self.docs.clear();
        }
        self.docs.insert(id, (generation, doc));
    }

    pub fn clear(&mut self) {
        self.docs.clear();
    }
}

/// A document loaded for a write.
pub(crate) struct Loaded {
    pub id: String,
    pub doc: LoroDoc,
    /// Generation after the save (valid once saved).
    pub generation: i64,
    /// Not in `crdt_docs` yet (built from the rows in this transaction).
    pub new: bool,
    /// Version before this transaction's changes.
    pub vv_before: VersionVector,
}

/// Load document `id` as it is in the file (snapshot + the local changes after it), with this
/// device's peer id. `None`: no such document yet.
pub(crate) fn load(conn: &Connection, cache: &mut Cache, id: &str, peer: u64) -> Result<Option<Loaded>> {
    let generation: Option<i64> =
        conn.prepare_cached("SELECT gen FROM crdt_heads WHERE doc_id = ?1")?.query_row([id], |r| r.get(0)).optional()?;
    let Some(generation) = generation else { return Ok(None) };
    let doc = match cache.take(id, generation) {
        Some(d) => d,
        None => {
            let (snapshot, snapshot_seq): (Vec<u8>, i64) = conn
                .prepare_cached("SELECT snapshot, snapshot_seq FROM crdt_docs WHERE doc_id = ?1")?
                .query_row([id], |r| Ok((r.get(0)?, r.get(1)?)))?;
            let d = new_doc();
            d.import(&snapshot).with_context(|| format!("crdt: reading snapshot of {id}"))?;
            let tail: Vec<Vec<u8>> = conn
                .prepare_cached("SELECT change FROM sync_outbox WHERE doc_id = ?1 AND seq > ?2 ORDER BY seq")?
                .query_map(params![id, snapshot_seq], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            if !tail.is_empty() {
                d.import_batch(&tail).with_context(|| format!("crdt: replaying changes of {id}"))?;
            }
            d
        }
    };
    write_as(conn, id, &doc, peer)?;
    let vv_before = doc.oplog_vv();
    Ok(Some(Loaded { id: id.to_string(), doc, generation, new: false, vv_before }))
}

/// Load a document without a handle's cache, read-only (checks).
pub(crate) fn load_plain(conn: &Connection, id: &str) -> Result<Option<LoroDoc>> {
    let mut c = Cache::default();
    Ok(load(conn, &mut c, id, 1)?.map(|l| l.doc))
}

/// Save the local changes made to `l` in this transaction: one outbox entry with them, the new
/// version, and, when enough changes piled up on the snapshot, a new snapshot. Returns the bytes
/// appended to the outbox (0: nothing changed).
pub(crate) fn save_local(conn: &Connection, l: &mut Loaded) -> Result<usize> {
    l.doc.commit();
    let now = now_ms();
    let vv = l.doc.oplog_vv();
    if l.new {
        let snapshot = l.doc.export(ExportMode::Snapshot)?;
        // An empty document (one about to receive a remote import) has nothing to send: no
        // outbox entry, or a read-only member would keep one it can never push (C2).
        let (n, seq) = if l.doc.len_ops() == 0 {
            let seq: i64 = conn.prepare_cached("SELECT COALESCE(MAX(seq), 0) FROM sync_outbox")?.query_row([], |r| r.get(0))?;
            (0, seq)
        } else {
            let all = l.doc.export(ExportMode::all_updates())?;
            let n = all.len();
            conn.prepare_cached("INSERT INTO sync_outbox(doc_id, change, created_at) VALUES (?1, ?2, ?3)")?
                .execute(params![l.id, all, now])?;
            (n, conn.last_insert_rowid())
        };
        let v = vv.encode();
        conn.prepare_cached("INSERT INTO crdt_docs(doc_id, snapshot, version, updated_at, snapshot_seq) VALUES (?1, ?2, ?3, ?4, ?5)")?
            .execute(params![l.id, snapshot, v, now, seq])?;
        conn.prepare_cached("INSERT INTO crdt_heads(doc_id, version, gen, tail_count, tail_bytes, snapshot_bytes, updated_at) VALUES (?1, ?2, 1, 0, 0, ?3, ?4)")?
            .execute(params![l.id, v, snapshot.len() as i64, now])?;
        l.generation = 1;
        l.new = false;
        l.vv_before = vv;
        return Ok(n);
    }
    if vv == l.vv_before {
        return Ok(0);
    }
    let change = l.doc.export(ExportMode::updates(&l.vv_before))?;
    let n = change.len();
    conn.prepare_cached("INSERT INTO sync_outbox(doc_id, change, created_at) VALUES (?1, ?2, ?3)")?
        .execute(params![l.id, change, now])?;
    let (count, bytes, snap): (i64, i64, i64) = conn
        .prepare_cached(
            "UPDATE crdt_heads SET version = ?2, updated_at = ?3, gen = gen + 1, tail_count = tail_count + 1,
               tail_bytes = tail_bytes + ?4 WHERE doc_id = ?1 RETURNING tail_count, tail_bytes, snapshot_bytes",
        )?
        .query_row(params![l.id, vv.encode(), now, n as i64], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    l.generation += 1;
    l.vv_before = vv;
    if count >= COMPACT_CHANGES || (bytes >= COMPACT_MIN_BYTES && bytes * 4 >= snap) {
        compact(conn, l)?;
    }
    Ok(n)
}

/// Save a document after importing remote changes: they are not local, so they go to the snapshot,
/// not the outbox. `snapshot`: the one of the document with them.
pub(crate) fn save_remote(conn: &Connection, l: &mut Loaded, snapshot: Vec<u8>) -> Result<()> {
    l.doc.commit();
    if l.new {
        // Built from the rows just now: its genesis is local (outbox), the imported part is in the snapshot.
        save_local(conn, l)?;
    }
    compact_with(conn, l, snapshot)
}

/// Write a new snapshot of `l` (everything in the outbox so far is in it), and merge old outbox
/// entries of the document when there are many.
fn compact(conn: &Connection, l: &mut Loaded) -> Result<()> {
    let snapshot = l.doc.export(ExportMode::Snapshot)?;
    compact_with(conn, l, snapshot)
}

fn compact_with(conn: &Connection, l: &mut Loaded, snapshot: Vec<u8>) -> Result<()> {
    let vv = l.doc.oplog_vv();
    let max_seq: i64 = conn
        .prepare_cached("SELECT COALESCE(MAX(seq), 0) FROM sync_outbox WHERE doc_id = ?1")?
        .query_row([&l.id], |r| r.get(0))?;
    let v = vv.encode();
    let now = now_ms();
    conn.prepare_cached("UPDATE crdt_docs SET snapshot = ?2, version = ?3, updated_at = ?4, snapshot_seq = ?5 WHERE doc_id = ?1")?
        .execute(params![l.id, snapshot, v, now, max_seq])?;
    let n: i64 = conn
        .prepare_cached("UPDATE crdt_heads SET version = ?2, updated_at = ?3, gen = gen + 1, tail_count = 0, tail_bytes = 0, snapshot_bytes = ?4 WHERE doc_id = ?1 RETURNING gen")?
        .query_row(params![l.id, v, now, snapshot.len() as i64], |r| r.get(0))?;
    l.generation = n;
    coalesce_outbox(conn, l, max_seq)
}

/// The outbox is only for a future sync (C2): nothing reads it yet. To keep it bounded, once a
/// document has more than `OUTBOX_COALESCE` entries, they are replaced by one: the changes since the
/// version the first of them started from (it may also carry changes received from others; a
/// receiver skips what it already has).
fn coalesce_outbox(conn: &Connection, l: &mut Loaded, max_seq: i64) -> Result<()> {
    let count: i64 = conn
        .prepare_cached("SELECT COUNT(*) FROM sync_outbox WHERE doc_id = ?1 AND seq <= ?2")?
        .query_row(params![l.id, max_seq], |r| r.get(0))?;
    if count <= OUTBOX_COALESCE {
        return Ok(());
    }
    let first: Vec<u8> = conn
        .prepare_cached("SELECT change FROM sync_outbox WHERE doc_id = ?1 ORDER BY seq LIMIT 1")?
        .query_row([&l.id], |r| r.get(0))?;
    let from = LoroDoc::decode_import_blob_meta(&first, false).map(|m| m.partial_start_vv).unwrap_or_default();
    let merged = l.doc.export(ExportMode::updates(&from))?;
    conn.prepare_cached("DELETE FROM sync_outbox WHERE doc_id = ?1 AND seq <= ?2")?.execute(params![l.id, max_seq])?;
    conn.prepare_cached("INSERT INTO sync_outbox(doc_id, change, created_at) VALUES (?1, ?2, ?3)")?
        .execute(params![l.id, merged, now_ms()])?;
    let seq = conn.last_insert_rowid();
    conn.prepare_cached("UPDATE crdt_docs SET snapshot_seq = ?2 WHERE doc_id = ?1")?.execute(params![l.id, seq])?;
    folio_log::debug("crdt: outbox entries merged", &[("doc", folio_log::text(&l.id)), ("entries", count.into()), ("bytes", merged.len().into())]);
    Ok(())
}

/// Forget a document (its page was deleted for ever).
pub(crate) fn drop_doc(conn: &Connection, id: &str) -> Result<()> {
    if let Some(v) = stored_version(conn, id)? {
        let mut all = dropped_version(conn, id)?.unwrap_or_default();
        all.merge(&v);
        conn.prepare_cached("INSERT OR REPLACE INTO crdt_dropped(doc_id, version) VALUES (?1, ?2)")?.execute(params![id, all.encode()])?;
    }
    conn.prepare_cached("DELETE FROM crdt_docs WHERE doc_id = ?1")?.execute([id])?;
    conn.prepare_cached("DELETE FROM crdt_heads WHERE doc_id = ?1")?.execute([id])?;
    conn.prepare_cached("DELETE FROM sync_outbox WHERE doc_id = ?1")?.execute([id])?;
    Ok(())
}

/// The peer id this device (`peer`) writes document `id` with. A document dropped here may come back from a device that
/// never had all we wrote in it: going on from what it brings would use again the operation numbers of what is missing,
/// for other operations, and whoever has the old ones could no longer merge ours. Then it is written with another peer id.
pub(crate) fn write_as(conn: &Connection, id: &str, doc: &LoroDoc, peer: u64) -> Result<()> {
    let has = doc.oplog_vv();
    let mut p = peer;
    if let Some(dropped) = dropped_version(conn, id)? {
        let had = |v: &VersionVector, p: u64| v.get(&p).copied().unwrap_or(0);
        for n in 1u64.. {
            if had(&has, p) >= had(&dropped, p) {
                break;
            }
            p = peer_after(id, peer, n);
        }
        if p != peer {
            if let Some((member, device)) = peer_member(conn, peer)? {
                record_peer(conn, p, &member, &device)?;
            }
        }
    }
    doc.set_peer_id(p)?;
    Ok(())
}

/// The peer ids this device (`peer`) may have written document `id` with ([`write_as`]).
pub(crate) fn own_peers(conn: &Connection, id: &str, peer: u64) -> Result<Vec<u64>> {
    let mut out = vec![peer];
    if let Some(dropped) = dropped_version(conn, id)? {
        while out.last().is_some_and(|p| dropped.get(p).is_some_and(|n| *n > 0)) {
            out.push(peer_after(id, peer, out.len() as u64));
        }
    }
    Ok(out)
}

fn peer_after(id: &str, peer: u64, n: u64) -> u64 {
    h64(&[b"folio-peer-again-1", id.as_bytes(), &peer.to_le_bytes(), &n.to_le_bytes()])
}

/// The version a dropped document had (see `crdt_dropped`).
pub(crate) fn dropped_version(conn: &Connection, id: &str) -> Result<Option<VersionVector>> {
    let v: Option<Vec<u8>> =
        conn.prepare_cached("SELECT version FROM crdt_dropped WHERE doc_id = ?1")?.query_row([id], |r| r.get(0)).optional()?;
    Ok(match v {
        Some(b) => Some(VersionVector::decode(&b)?),
        None => None,
    })
}

/// The stored version vector of a document.
pub(crate) fn stored_version(conn: &Connection, id: &str) -> Result<Option<VersionVector>> {
    let v: Option<Vec<u8>> =
        conn.prepare_cached("SELECT version FROM crdt_heads WHERE doc_id = ?1")?.query_row([id], |r| r.get(0)).optional()?;
    Ok(match v {
        Some(b) => Some(VersionVector::decode(&b)?),
        None => None,
    })
}

// ------------------------------------------------------------------ rows

/// A `blocks` row as the CRDT layer sees it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct BRow {
    pub id: String,
    pub ord: String,
    pub kind: String,
    pub text: String,
    pub depth: u32,
    pub checked: Option<bool>,
    pub extra: Map<String, Value>,
}

/// A `pages` row as the CRDT layer sees it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PRow {
    pub id: String,
    pub parent: Option<String>,
    pub sort_key: String,
    pub title: String,
    pub emoji: Option<String>,
    pub trashed: Option<String>,
    pub extra: Map<String, Value>,
}

fn brow(r: &rusqlite::Row, at: usize) -> Result<BRow> {
    let checked: Option<i64> = r.get(at + 5)?;
    Ok(BRow {
        id: r.get(at)?,
        ord: r.get(at + 1)?,
        kind: r.get(at + 2)?,
        text: r.get(at + 3)?,
        depth: r.get::<_, i64>(at + 4)?.max(0) as u32,
        checked: checked.map(|c| c != 0),
        extra: extra_from_sql(r.get(at + 6)?)?,
    })
}

pub(crate) fn prow(r: &rusqlite::Row) -> Result<PRow> {
    let extra: Option<String> = r.get(6)?;
    Ok(PRow {
        id: r.get(0)?,
        parent: r.get(1)?,
        sort_key: r.get(2)?,
        title: r.get(3)?,
        emoji: r.get(4)?,
        trashed: r.get(5)?,
        extra: extra_from_sql(extra.filter(|s| !s.trim().is_empty()))?,
    })
}

pub(crate) const PAGE_COLS: &str = "id, parent_id, sort_key, title, emoji, trashed_at, extra";

/// A page's block rows, in order.
pub(crate) fn block_rows(conn: &Connection, page: &str) -> Result<Vec<BRow>> {
    let mut st = conn.prepare_cached("SELECT id, ord, kind, text, depth, checked, extra FROM blocks WHERE page_id = ?1 ORDER BY ord")?;
    let mut q = st.query([page])?;
    let mut out = Vec::new();
    while let Some(r) = q.next()? {
        out.push(brow(r, 0)?);
    }
    Ok(out)
}

/// A page's block ids, in order.
pub(crate) fn block_ids(conn: &Connection, page: &str) -> Result<Vec<String>> {
    let v = conn
        .prepare_cached("SELECT id FROM blocks WHERE page_id = ?1 ORDER BY ord")?
        .query_map([page], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(v)
}

pub(crate) fn block_row(conn: &Connection, page: &str, id: &str) -> Result<Option<BRow>> {
    let mut st = conn.prepare_cached("SELECT id, ord, kind, text, depth, checked, extra FROM blocks WHERE page_id = ?1 AND id = ?2")?;
    let mut q = st.query(params![page, id])?;
    Ok(match q.next()? {
        Some(r) => Some(brow(r, 0)?),
        None => None,
    })
}

pub(crate) fn page_rows(conn: &Connection) -> Result<Vec<PRow>> {
    let mut st = conn.prepare_cached(&format!("SELECT {PAGE_COLS} FROM pages ORDER BY sort_key, id"))?;
    let mut q = st.query([])?;
    let mut out = Vec::new();
    while let Some(r) = q.next()? {
        out.push(prow(r)?);
    }
    Ok(out)
}

pub(crate) fn page_row(conn: &Connection, id: &str) -> Result<Option<PRow>> {
    let mut st = conn.prepare_cached(&format!("SELECT {PAGE_COLS} FROM pages WHERE id = ?1"))?;
    let mut q = st.query([id])?;
    Ok(match q.next()? {
        Some(r) => Some(prow(r)?),
        None => None,
    })
}

// ------------------------------------------------------------------ dirty marks

/// One block touched since the last flush: its row as it was before (`None`: it did not exist).
pub(crate) struct DirtyBlock {
    pub id: String,
    pub before: Option<BRow>,
}

pub(crate) struct DirtyPage {
    pub id: String,
    pub before: Option<PRow>,
}

pub(crate) fn has_dirty(conn: &Connection) -> Result<bool> {
    Ok(conn
        .prepare_cached("SELECT EXISTS(SELECT 1 FROM crdt_dirty_blocks) OR EXISTS(SELECT 1 FROM crdt_dirty_pages) OR EXISTS(SELECT 1 FROM crdt_dirty_recs)")?
        .query_row([], |r| r.get(0))?)
}

pub(crate) fn dirty_block_pages(conn: &Connection) -> Result<Vec<String>> {
    let v = conn
        .prepare_cached("SELECT DISTINCT page_id FROM crdt_dirty_blocks ORDER BY page_id")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(v)
}

pub(crate) fn dirty_blocks(conn: &Connection, page: &str) -> Result<Vec<DirtyBlock>> {
    let mut st = conn.prepare_cached(
        "SELECT block_id, existed, ord, kind, text, depth, checked, extra FROM crdt_dirty_blocks WHERE page_id = ?1 ORDER BY block_id",
    )?;
    let mut q = st.query([page])?;
    let mut out = Vec::new();
    while let Some(r) = q.next()? {
        let id: String = r.get(0)?;
        let existed: i64 = r.get(1)?;
        let before = if existed != 0 {
            let checked: Option<i64> = r.get(6)?;
            Some(BRow {
                id: id.clone(),
                ord: r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                kind: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
                text: r.get::<_, Option<String>>(4)?.unwrap_or_default(),
                depth: r.get::<_, Option<i64>>(5)?.unwrap_or(0).max(0) as u32,
                checked: checked.map(|c| c != 0),
                extra: extra_from_sql(r.get(7)?)?,
            })
        } else {
            None
        };
        out.push(DirtyBlock { id, before });
    }
    Ok(out)
}

pub(crate) fn dirty_pages(conn: &Connection) -> Result<Vec<DirtyPage>> {
    let mut st = conn.prepare_cached(
        "SELECT page_id, existed, parent_id, sort_key, title, emoji, trashed_at, extra FROM crdt_dirty_pages ORDER BY page_id",
    )?;
    let mut q = st.query([])?;
    let mut out = Vec::new();
    while let Some(r) = q.next()? {
        let id: String = r.get(0)?;
        let existed: i64 = r.get(1)?;
        let before = if existed != 0 {
            let extra: Option<String> = r.get(7)?;
            Some(PRow {
                id: id.clone(),
                parent: r.get(2)?,
                sort_key: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
                title: r.get::<_, Option<String>>(4)?.unwrap_or_default(),
                emoji: r.get(5)?,
                trashed: r.get(6)?,
                extra: extra_from_sql(extra.filter(|s| !s.trim().is_empty()))?,
            })
        } else {
            None
        };
        out.push(DirtyPage { id, before });
    }
    Ok(out)
}

pub(crate) fn clear_dirty_blocks(conn: &Connection, page: &str) -> Result<()> {
    conn.prepare_cached("DELETE FROM crdt_dirty_blocks WHERE page_id = ?1")?.execute([page])?;
    Ok(())
}

pub(crate) fn clear_dirty_pages(conn: &Connection) -> Result<()> {
    conn.prepare_cached("DELETE FROM crdt_dirty_pages")?.execute([])?;
    Ok(())
}

pub(crate) fn clear_all_dirty(conn: &Connection) -> Result<()> {
    conn.execute_batch("DELETE FROM crdt_dirty_blocks; DELETE FROM crdt_dirty_pages; DELETE FROM crdt_dirty_recs;")?;
    Ok(())
}

/// Bulk imports: the pages they created get their documents later, from their rows, the first
/// time they are written or exported (building thousands of documents in the import would be
/// slow). Forget the dirty marks of every document that does not exist yet.
pub(crate) fn forget_unbuilt(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "DELETE FROM crdt_dirty_blocks WHERE NOT EXISTS (SELECT 1 FROM crdt_docs d WHERE d.doc_id = 'page:' || crdt_dirty_blocks.page_id);
         DELETE FROM crdt_dirty_pages WHERE NOT EXISTS (SELECT 1 FROM crdt_docs d WHERE d.doc_id = 'nb');",
    )?;
    Ok(())
}

// ------------------------------------------------------------------ peers

/// Remember which member and device a peer id writes for.
pub(crate) fn record_peer(conn: &Connection, peer: u64, member: &str, device: &str) -> Result<()> {
    conn.prepare_cached("INSERT OR IGNORE INTO crdt_peers(peer, member, device, added_at) VALUES (?1, ?2, ?3, ?4)")?
        .execute(params![peer as i64, member, device, now_ms()])?;
    Ok(())
}

pub(crate) fn peer_member(conn: &Connection, peer: u64) -> Result<Option<(String, String)>> {
    Ok(conn
        .prepare_cached("SELECT member, device FROM crdt_peers WHERE peer = ?1")?
        .query_row([peer as i64], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?)
}

pub(crate) fn all_peers(conn: &Connection) -> Result<Vec<(u64, String, String)>> {
    let v = conn
        .prepare_cached("SELECT peer, member, device FROM crdt_peers ORDER BY peer")?
        .query_map([], |r| Ok((r.get::<_, i64>(0)? as u64, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(v)
}
