//! CRDT documents next to the SQLite tables (Folio Cloud C1b, `docs/PLAN_FOLIO_CLOUD.md` 4.3).
//!
//! The tables `pages` and `blocks` stay what everything reads (search, Quill, links, the app): they
//! are the materialized view. Beside them, Loro documents hold the same content as mergeable state,
//! so changes made on two devices can be combined later (C2 syncs them).
//!
//! **Documents** (table `crdt_docs`):
//! - `nb`: the tree of pages, with each page's title, icon, trash stamp and `extra` (`nb.rs`).
//! - `page:<id>`: one per page: the block order (movable list) and one map per block, its text as
//!   Loro rich text, inline formatting as marks, never as markup characters (`page.rs`, `text.rs`).
//!
//! **Lazy creation.** The migration only adds tables. A document is built from the rows the first
//! time its page (or the notebook) is written or exported. It is built from the rows as they were
//! *before* that write (triggers keep the earlier state of every touched row in `crdt_dirty_*`),
//! by a peer id derived from the content itself: two copies of one notebook build identical
//! documents, which Loro merges into one instead of duplicating every block. Bulk imports leave
//! their new pages to be built later (`io::forget_unbuilt`).
//!
//! **Keeping both in step.** Triggers on `pages` and `blocks` mark every touched row dirty. Each
//! write method commits through [`commit`]: it turns the dirty rows into CRDT changes in the same
//! transaction: block text becomes a character diff plus mark/unmark per key (`text::apply`), fields
//! and `extra` keys are set only when they differ, the order is fixed with the fewest moves
//! (`page::reconcile_order`), page moves become tree moves. If that fails, the write still commits,
//! the marks stay and the next write retries (and it is logged): a bug here never stops a person
//! from typing. Any path that writes SQL directly is caught by the same marks.
//!
//! **Peer ids.** A device writes with a peer id derived from its device id (`io::device_peer`). Two
//! handles of one notebook in one process share it, so a document is never kept in memory across
//! transactions unless its generation (`crdt_heads.gen`, bumped by every write) is unchanged:
//! otherwise it is reloaded inside the write transaction (writers are serialized by `BEGIN
//! IMMEDIATE`). A remote change carrying this device's own peer id is refused.
//!
//! **Outbox and compaction.** Each local write appends its Loro update to `sync_outbox` (for C2).
//! A document is its snapshot (`crdt_docs`) plus the outbox entries after `snapshot_seq`; what
//! changes on every write (current version, generation, tail size) lives in `crdt_heads`, so a
//! keystroke never rewrites the snapshot blob. The snapshot is rewritten after 1,000 entries, or
//! once they weigh 64 KiB and a quarter of the snapshot. Imported changes go straight into a new
//! snapshot. Entries already in a snapshot are merged into one when a document has more than
//! 2,000 (`io.rs`): the outbox stays bounded until C2 sends and trims it.
//!
//! **Conflicts** (`remote.rs`, table `crdt_conflicts`):
//! - Changing a block or page that waits as a conflict keeps it (it is the person's decision);
//!   deleting it again deletes it.
//! - Delete vs edit: deleting a block is soft (out of the order, map kept with a fingerprint of
//!   what the deleter saw). If the block's content differs from that fingerprint after a merge, it
//!   was edited where the deleter had not seen it: the view keeps it and a conflict is listed until
//!   [`crate::Store::resolve_conflict`] keeps or deletes it. Pages deleted for ever: the same, with
//!   the page's meta and the version of its document. The conflict is listed on the device that
//!   changed the page (the deleter no longer has it) until a person keeps or deletes it there.
//!   Documents dropped with their pages are remembered (`crdt_dropped`) so this device's own old
//!   changes in them, coming back from others, are not taken for a copied file.
//! - A page moved into a trashed page goes to the trash with it (the trash stamp is inherited).
//! - An empty side never wipes a full one: before importing into a document that does not exist
//!   yet, it is built from the local rows; an import only removes what its operations delete.
//! - Roles: changes are refused (whole document payload, logged by id) when any of their authors is
//!   not an owner or editor; authors are known by the peer → member/device map (`crdt_peers`).
//!   Signatures come in C2.

pub(crate) mod io;
pub(crate) mod nb;
pub(crate) mod page;
mod remote;
pub(crate) mod text;
mod check;

pub use remote::{ConflictKind, CrdtConflict, CrdtImportReport, Resolution};

use std::collections::HashSet;

use anyhow::Result;
use rusqlite::{Connection, Transaction};

use io::{Cache, Loaded};

/// The CRDT side of one `Store` handle.
pub(crate) struct CrdtState {
    pub peer: u64,
    pub member: String,
    pub device: String,
    pub cache: Cache,
    peer_recorded: bool,
    /// Where the last block was placed (page, position): the next one is usually right after it.
    place_hint: Option<(String, usize)>,
}

impl CrdtState {
    pub fn new(member: &str, device: &str) -> CrdtState {
        CrdtState { peer: io::device_peer(device), member: member.to_string(), device: device.to_string(), cache: Cache::default(), peer_recorded: false, place_hint: None }
    }

    fn install(&mut self, docs: Vec<Loaded>) {
        for l in docs {
            self.cache.put(l.id, l.generation, l.doc);
        }
    }

    fn record_peer(&mut self, conn: &Connection) -> Result<()> {
        if !self.peer_recorded {
            io::record_peer(conn, self.peer, &self.member, &self.device)?;
            self.peer_recorded = true;
        }
        Ok(())
    }
}

/// Commit a writing transaction, turning its dirty rows into CRDT changes first (see the module
/// comment). The CRDT part runs in a savepoint: if it fails, it is undone and logged, and the rows
/// stay dirty for the next write.
pub(crate) fn commit(tx: Transaction<'_>, st: &mut CrdtState) -> Result<()> {
    let mut tx = tx;
    let done = if io::has_dirty(&tx)? { flush_guarded(&mut tx, st) } else { Vec::new() };
    tx.commit()?;
    st.install(done);
    Ok(())
}

/// [`commit`] for bulk imports: the pages they created get their documents later.
pub(crate) fn commit_bulk(tx: Transaction<'_>, st: &mut CrdtState) -> Result<()> {
    io::forget_unbuilt(&tx)?;
    commit(tx, st)
}

fn flush_guarded(tx: &mut Transaction<'_>, st: &mut CrdtState) -> Vec<Loaded> {
    let t0 = std::time::Instant::now();
    let sp = match tx.savepoint() {
        Ok(sp) => sp,
        Err(e) => {
            folio_log::error("crdt: could not open a savepoint; changes stay pending", &[("error", folio_log::text(format!("{e}")))]);
            return Vec::new();
        }
    };
    match flush(&sp, st) {
        Ok(v) => match sp.commit() {
            Ok(()) => {
                if t0.elapsed() >= std::time::Duration::from_millis(50) {
                    folio_log::debug("crdt: slow flush", &[("docs", v.len().into()), ("ms", folio_log::since(t0))]);
                }
                v
            }
            Err(e) => {
                st.cache.clear();
                folio_log::error("crdt: could not save the documents; changes stay pending", &[("error", folio_log::text(format!("{e}")))]);
                Vec::new()
            }
        },
        Err(e) => {
            st.cache.clear();
            folio_log::error("crdt: could not turn the rows into CRDT changes; they stay pending", &[("error", folio_log::err(&e))]);
            Vec::new() // dropping `sp` rolls the savepoint back
        }
    }
}

/// Load a document for a write, or build it from the rows (before this transaction's changes).
fn load_or_build_page(conn: &Connection, st: &mut CrdtState, page: &str, dirty: &[io::DirtyBlock]) -> Result<Loaded> {
    let id = page::doc_id(page);
    if let Some(l) = io::load(conn, &mut st.cache, &id, st.peer)? {
        return Ok(l);
    }
    let rows = page::rows_before(conn, page, dirty)?;
    let doc = page::genesis(page, &rows)?;
    doc.set_peer_id(st.peer)?;
    let vv_before = doc.oplog_vv();
    Ok(Loaded { id, doc, generation: 0, new: true, vv_before })
}

fn load_or_build_nb(conn: &Connection, st: &mut CrdtState, dirty: &[io::DirtyPage]) -> Result<Loaded> {
    if let Some(l) = io::load(conn, &mut st.cache, nb::DOC, st.peer)? {
        return Ok(l);
    }
    let rows = nb::rows_before(conn, dirty)?;
    let doc = nb::genesis(&rows)?;
    doc.set_peer_id(st.peer)?;
    let vv_before = doc.oplog_vv();
    Ok(Loaded { id: nb::DOC.to_string(), doc, generation: 0, new: true, vv_before })
}

/// Turn every dirty row into CRDT changes and save them. Returns the documents written (for the
/// handle's cache, once the transaction commits).
pub(crate) fn flush(conn: &Connection, st: &mut CrdtState) -> Result<Vec<Loaded>> {
    let mut done = Vec::new();
    if !io::has_dirty(conn)? {
        return Ok(done);
    }
    st.record_peer(conn)?;
    let mut hlc = || -> Result<String> { Ok(crate::hlc::tick(conn)?.encode()) };
    // The notebook first: a page deleted for ever records the version of its document.
    let dpages = io::dirty_pages(conn)?;
    if !dpages.is_empty() {
        let mut l = load_or_build_nb(conn, st, &dpages)?;
        let seen_doc = |page: &str| -> Result<Vec<u8>> {
            if let Some(v) = io::stored_version(conn, &page::doc_id(page))? {
                return Ok(v.encode());
            }
            // Never built here: the version its rows would build (what another device builds from
            // the same rows), so the deletion counts as having seen them.
            let dirty = io::dirty_blocks(conn, page)?;
            let rows = page::rows_before(conn, page, &dirty)?;
            Ok(page::genesis(page, &rows)?.oplog_vv().encode())
        };
        nb::reconcile(&l.doc, conn, &dpages, &mut hlc, &seen_doc)?;
        for d in &dpages {
            if io::page_row(conn, &d.id)?.is_none() {
                // Deleted for ever (even with no blocks left to mark it): its document goes too.
                conn.prepare_cached("DELETE FROM crdt_conflicts WHERE page_id = ?1")?.execute([&d.id])?;
                io::drop_doc(conn, &page::doc_id(&d.id))?;
            }
        }
        io::save_local(conn, &mut l)?;
        io::clear_dirty_pages(conn)?;
        done.push(l);
    }
    for pid in io::dirty_block_pages(conn)? {
        if io::page_row(conn, &pid)?.is_none() {
            // The page is gone for ever: its document goes too.
            io::drop_doc(conn, &page::doc_id(&pid))?;
            conn.prepare_cached("DELETE FROM crdt_conflicts WHERE page_id = ?1")?.execute([&pid])?;
            io::clear_dirty_blocks(conn, &pid)?;
            continue;
        }
        let dirty = io::dirty_blocks(conn, &pid)?;
        let mut l = load_or_build_page(conn, st, &pid, &dirty)?;
        flush_page(&l.doc, conn, &pid, &dirty, &mut hlc, &mut st.place_hint)?;
        io::save_local(conn, &mut l)?;
        io::clear_dirty_blocks(conn, &pid)?;
        done.push(l);
    }
    Ok(done)
}

/// Apply the touched rows of one page to its document.
fn flush_page(
    doc: &loro::LoroDoc,
    conn: &Connection,
    pid: &str,
    dirty: &[io::DirtyBlock],
    hlc: &mut dyn FnMut() -> Result<String>,
    hint: &mut Option<(String, usize)>,
) -> Result<()> {
    let mut added: HashSet<String> = HashSet::new();
    // Rows whose place may have changed: (ord, id).
    let mut placed: Vec<(String, String)> = Vec::new();
    for d in dirty {
        match io::block_row(conn, pid, &d.id)? {
            Some(r) => {
                let mut add = page::write_block(doc, &r)?;
                if let Some(m) = page::block_map(doc, &r.id) {
                    let b = page::DocBlock::read(&r.id, &m);
                    if b.deleted.is_some() && b.state(false) == page::State::Gone {
                        // Deleted, yet the row is here: back after a deletion (history restore,
                        // undo), or a block in conflict edited back to what the deleter saw.
                        page::undelete(&m)?;
                        conn.prepare_cached("DELETE FROM crdt_conflicts WHERE kind = 'block' AND page_id = ?1 AND block_id = ?2")?
                            .execute(rusqlite::params![pid, r.id])?;
                        add = true;
                    }
                }
                if add {
                    added.insert(r.id.clone());
                }
                if add || d.before.as_ref().is_none_or(|b| b.ord != r.ord) {
                    placed.push((r.ord.clone(), r.id.clone()));
                }
            }
            None => {
                if let Some(m) = page::block_map(doc, &d.id) {
                    let b = page::DocBlock::read(&d.id, &m);
                    // Live (or in conflict: deleting it again settles the conflict).
                    if b.deleted.is_none() || b.state(false) == page::State::Conflict {
                        page::soft_delete(doc, &d.id, &hlc()?)?;
                        conn.prepare_cached("DELETE FROM crdt_conflicts WHERE kind = 'block' AND page_id = ?1 AND block_id = ?2")?
                            .execute(rusqlite::params![pid, d.id])?;
                    }
                }
            }
        }
    }
    if placed.is_empty() {
        return Ok(());
    }
    placed.sort();
    if placed.len() <= 32 && place_few(doc, conn, pid, &placed, &added, hint)? {
        return Ok(());
    }
    let in_order: HashSet<String> = page::order_ids(doc).into_iter().collect();
    let target: Vec<String> = io::block_ids(conn, pid)?.into_iter().filter(|id| in_order.contains(id) || added.contains(id)).collect();
    page::reconcile_order(doc, &target)
}

/// Position of `id` in the order list, looked for around `hint` first (the order matches the rows,
/// so a row's rank among the rows is nearly its position), then everywhere.
fn find_in_order(list: &loro::LoroMovableList, id: &str, hint: usize) -> Option<usize> {
    find_near(list, id, hint, 48).or_else(|| list.to_vec().iter().position(|v| matches!(v, loro::LoroValue::String(s) if s.as_str() == id)))
}

fn find_near(list: &loro::LoroMovableList, id: &str, hint: usize, radius: usize) -> Option<usize> {
    let len = list.len();
    let is = |i: usize| matches!(list.get(i), Some(loro::ValueOrContainer::Value(loro::LoroValue::String(s))) if s.as_str() == id);
    for r in 0..=radius {
        if hint + r < len && is(hint + r) {
            return Some(hint + r);
        }
        if r > 0 && r <= hint && hint - r < len && is(hint - r) {
            return Some(hint - r);
        }
    }
    None
}

/// Put a few moved or new blocks after the row before them, without reading the whole page (the
/// rest of the order already matches the rows: every earlier write left them in step). Returns
/// false to fall back to the full comparison (a predecessor not found).
fn place_few(
    doc: &loro::LoroDoc,
    conn: &Connection,
    pid: &str,
    placed: &[(String, String)],
    added: &HashSet<String>,
    hint: &mut Option<(String, usize)>,
) -> Result<bool> {
    let list = page::order(doc);
    let mut rank = conn.prepare_cached("SELECT COUNT(*) FROM blocks WHERE page_id = ?1 AND ord < ?2")?;
    let mut before = conn.prepare_cached("SELECT id FROM blocks WHERE page_id = ?1 AND ord < ?2 ORDER BY ord DESC LIMIT 9")?;
    for (ord, id) in placed {
        // The nearest earlier row that is in the order (or joins it now).
        let cands: Vec<String> = before.query_map(rusqlite::params![pid, ord], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        let mut dest = None;
        // Typing Enter: the row before is the block placed last.
        if let (Some(c), Some((hp, h))) = (cands.first(), hint.as_ref()) {
            if hp == pid {
                dest = find_near(&list, c, *h, 2).map(|i| i + 1);
            }
        }
        let r = if dest.is_some() {
            0
        } else {
            let r: i64 = rank.query_row(rusqlite::params![pid, ord], |r| r.get(0))?;
            r as usize
        };
        for (k, c) in cands.iter().enumerate() {
            if dest.is_some() {
                break;
            }
            if let Some(i) = find_in_order(&list, c, r.saturating_sub(k + 1)) {
                dest = Some(i + 1);
                break;
            }
            if added.contains(c) {
                return Ok(false); // placed in ord order, so this cannot happen; be safe
            }
        }
        let dest = match dest {
            Some(d) => d,
            None if cands.len() < 9 => 0,
            None => return Ok(false),
        };
        let at = if added.contains(id) { None } else { find_in_order(&list, id, dest) };
        match at {
            Some(j) => {
                let to = if j < dest { dest - 1 } else { dest };
                if j != to {
                    list.mov(j, to)?;
                }
            }
            None => {
                list.insert(dest, id.as_str())?;
            }
        }
        let now_at = match at {
            Some(j) if j < dest => dest - 1,
            _ => dest,
        };
        *hint = Some((pid.to_string(), now_at));
    }
    Ok(true)
}

/// Load a document, building it from the current rows if it does not exist (saved at once, so
/// its genesis is a local change). `None`: a page document whose page does not exist.
pub(crate) fn ensure(conn: &Connection, st: &mut CrdtState, id: &str) -> Result<Option<Loaded>> {
    if let Some(l) = io::load(conn, &mut st.cache, id, st.peer)? {
        return Ok(Some(l));
    }
    let doc = if id == nb::DOC {
        nb::genesis(&io::page_rows(conn)?)?
    } else {
        let Some(pid) = id.strip_prefix("page:") else { anyhow::bail!("unknown document id") };
        if io::page_row(conn, pid)?.is_none() {
            return Ok(None);
        }
        page::genesis(pid, &io::block_rows(conn, pid)?)?
    };
    st.record_peer(conn)?;
    doc.set_peer_id(st.peer)?;
    let vv_before = doc.oplog_vv();
    let mut l = Loaded { id: id.to_string(), doc, generation: 0, new: true, vv_before };
    io::save_local(conn, &mut l)?;
    Ok(Some(l))
}
