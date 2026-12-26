//! CRDT documents next to the SQLite tables (Folio Cloud C1b and C1c, `docs/PLAN_FOLIO_CLOUD.md` 4.3).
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
//! - `db:<block id>` and `canvas:<block id>` (C1c): a database or canvas block's JSON as CRDT
//!   structure (`ext.rs`, `json.rs`). The page document keeps the block's kind, place and soft
//!   delete, plus `ext` (the id) and `rev` (a mark of the document's version, so a block-level
//!   delete-vs-edit still sees the edit); its text entry stays empty.
//!
//! - `cal` and `prefs` (C3e): the own calendars, and each person's settings of the notebook (`rec.rs`).
//! - `q:<member>:…` (C3e): Quill's conversations and memory of each person, sealed for them (`own.rs`).
//! - Any other id is of a newer version of Folio: kept and passed on as it is, so that a snapshot made here
//!   does not lose it.
//!
//! **JSON blocks** (C1c). Block kinds whose text is JSON, and what each becomes:
//!
//! | Kind | Text holds | In the CRDT |
//! |---|---|---|
//! | paragraph, headings, lists, quote, callout, toggle | inline Markdown | rich text with marks (C1b) |
//! | `database` | properties, rows, views (with ids), activeViewId | own document `db:<id>` |
//! | `canvas` | nodes, edges, strokes, groups (with ids), viewport | own document `canvas:<id>` |
//! | `task` | title, description, subtasks, descriptionBlocks… | `json` map in the page (C1b read it as Markdown and broke `\"` and `[`: fixed) |
//! | `kanban` | board config, `columns` with ids | `json` map in the page |
//! | `drive` | `folders` and `entries` with ids | `json` map in the page |
//! | `column_list` | `{"v":2,"columns":[{"blocks":[…]}]}` | `json` map (columns by position, their blocks by id) |
//! | `template_button` | label and `blocks` with ids | `json` map in the page |
//! | `pageEmbed` | a few keys | `json` map (each key last-writer-wins) |
//! | `table` | `{"v":1,"cols","cells":[…]}`, or pipe text from old notebooks | `json` map (cells by position); pipe text stays text |
//! | code, equation, mermaid | source | plain Loro text (C1b) |
//! | `meeting_note` | transcript lines; metadata in `extra` | plain text + one entry per `extra` key (C1b) |
//! | bookmark, file, image, embed… | title; the rest in `extra` | as C1b |
//!
//! Mapping (`json.rs`): an object is a Loro map, one entry per key, compared and set only when it
//! differs (last writer wins per key, unknown keys included: they are kept as they come). Arrays
//! of objects with unique string ids that the shape lists as collections (rows, properties, views,
//! nodes, edges, strokes, groups, subtasks, columns, folders, entries, template blocks) become
//! `{items: id → map, order: movable list}`: concurrent adds both stay, reorders converge without
//! duplicates (the order list is reconciled with the fewest moves, `reconcile_list`). Other arrays
//! are movable lists by position: same length, element by element; otherwise replaced whole.
//! Strings are Loro text where people type (database cells of `text` properties, canvas node
//! text, task titles and descriptions, template and column block text): concurrent typing merges;
//! other strings (dates, selects, colors, urls) are scalars, last writer wins. Stroke points are
//! one opaque value (merging two drawings' points makes a third line nobody drew).
//! - Per device: canvas `viewportX/Y/Scale` and database `activeViewId` are never in the document;
//!   each device keeps its own in its row text (the app rewrites the camera on every change).
//! - Soft deletes: a removed row, property, view, node, edge… stays in `items` with a fingerprint
//!   of what the deleter saw; if it was changed elsewhere it comes back and a conflict of kind
//!   `item` is listed (`crdt_conflicts.block_id` = `<block>\u{1f}<path>`, e.g. `rows/<id>`), kept
//!   or deleted with `resolve_conflict` like a block. No new migration.
//! - A database never ends without properties or views (the app could not read it): if both sides
//!   delete the last ones, the one deleted last comes back. Edges whose node is gone are not
//!   written into the text (and group children lists drop gone nodes), so `CanvasData::parse`
//!   accepts the merge; they leave the document at the next local write.
//! - Text that does not parse as a JSON object (or holds numbers Loro cannot keep, keys starting
//!   with NUL) stays plain Loro text, exactly as before C1c.
//! - Local writes keep the editor's exact string; remote changes write the shape's canonical text
//!   with the key order of the row before (`order_like`).
//! - Speed: the parse of the last text written is kept for a few blocks (`fast.rs`); the next text
//!   is compared span by span and only the changed rows or nodes are parsed and synced.
//! - First write after C1b: a C1b page document holds these blocks' JSON as text; the first write
//!   builds the block's own document from the text before it (content-derived peer, so two
//!   devices converting the same text build the same genesis) and empties the page's text entry.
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
//! - Two values set at the same time in one field (a date, a priority, a cell…): one shows, both are
//!   listed until someone picks (`values.rs`, with the fields that count).
//! - Changing a block or page that waits as a conflict keeps it (it is the person's decision);
//!   deleting it again deletes it.
//! - Delete vs edit: deleting a block is soft (out of the order, map kept with a fingerprint of
//!   what the deleter saw). If the block's content differs from that fingerprint after a merge, it
//!   was edited where the deleter had not seen it: the view keeps it and a conflict is listed until
//!   [`crate::Store::resolve_conflict`] keeps or deletes it. Pages deleted for ever: the same, with
//!   the page's meta and the version of its document. The conflict is listed on the device that
//!   changed the page (the deleter no longer has it) until a person keeps or deletes it there.
//!   Documents dropped with their pages are remembered (`crdt_dropped`) so this device's own old
//!   changes in them, coming back from others, are not taken for a copied file, and so it never numbers
//!   new changes like old ones the document comes back without (`io::write_as`).
//! - A page moved into a trashed page goes to the trash with it (the trash stamp is inherited).
//! - An empty side never wipes a full one: before importing into a document that does not exist
//!   yet, it is built from the local rows; an import only removes what its operations delete.
//! - Roles: changes are refused (whole document payload, logged by id) when any of their authors is
//!   not an owner or editor; authors are known by the peer → member/device map (`crdt_peers`).
//!   Signatures come in C2.

pub(crate) mod ext;
pub(crate) mod fast;
pub(crate) mod io;
pub(crate) mod json;
pub(crate) mod nb;
pub(crate) mod own;
pub(crate) mod page;
pub(crate) mod rec;
pub(crate) mod remote;
mod sync;
pub(crate) mod text;
pub(crate) mod values;
mod check;

pub use remote::{ConflictKind, ConflictSide, ConflictValue, CrdtConflict, CrdtImportReport, ImportAuth, Resolution, crdt_envelope_parts, crdt_envelope_sender};
pub use sync::{KEY_MEETING_AUDIO, OutboxBatch, OutboxPending, RosterEntry};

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
    /// The key of what the notebook keeps of its person (`own.rs`); only the sync engine's handle has it.
    pub own: Option<own::Key>,
    /// The last parse of the JSON texts of a few blocks (see `fast.rs`).
    pub parsed: fast::ParseCache,
    /// How long the last write's CRDT part took (diagnostics, tests).
    pub last_flush: std::time::Duration,
    /// Where the last block was placed (page, position): the next one is usually right after it.
    place_hint: Option<(String, usize)>,
}

impl CrdtState {
    pub fn new(member: &str, device: &str) -> CrdtState {
        CrdtState { peer: io::device_peer(device), member: member.to_string(), device: device.to_string(), cache: Cache::default(), peer_recorded: false, own: None, parsed: fast::ParseCache::default(), last_flush: std::time::Duration::ZERO, place_hint: None }
    }

    pub(crate) fn install(&mut self, docs: Vec<Loaded>) {
        for l in docs {
            self.cache.put(l.id, l.generation, l.doc);
        }
    }

    pub(crate) fn record_peer(&mut self, conn: &Connection) -> Result<()> {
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
    let done = if io::has_dirty(&tx)? || own::pending(&tx, st)? { flush_guarded(&mut tx, st) } else { Vec::new() };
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
    let t0 = web_time::Instant::now();
    let sp = match tx.savepoint() {
        Ok(sp) => sp,
        Err(e) => {
            folio_log::error("crdt: could not open a savepoint; changes stay pending", &[("error", folio_log::text(format!("{e}")))]);
            return Vec::new();
        }
    };
    let res = flush(&sp, st);
    st.last_flush = t0.elapsed();
    match res {
        Ok(v) => match sp.commit() {
            Ok(()) => {
                if t0.elapsed() >= std::time::Duration::from_millis(50) {
                    folio_log::debug("crdt: slow flush", &[("docs", v.len().into()), ("ms", folio_log::since(t0))]);
                }
                v
            }
            Err(e) => {
                st.cache.clear();
                st.parsed.clear();
                folio_log::error("crdt: could not save the documents; changes stay pending", &[("error", folio_log::text(format!("{e}")))]);
                Vec::new()
            }
        },
        Err(e) => {
            st.cache.clear();
            st.parsed.clear();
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
    io::write_as(conn, &id, &doc, st.peer)?;
    let vv_before = doc.oplog_vv();
    Ok(Loaded { id, doc, generation: 0, new: true, vv_before })
}

fn load_or_build_nb(conn: &Connection, st: &mut CrdtState, dirty: &[io::DirtyPage]) -> Result<Loaded> {
    if let Some(l) = io::load(conn, &mut st.cache, nb::DOC, st.peer)? {
        return Ok(l);
    }
    let rows = nb::rows_before(conn, dirty)?;
    let doc = nb::genesis(&rows)?;
    io::write_as(conn, nb::DOC, &doc, st.peer)?;
    let vv_before = doc.oplog_vv();
    Ok(Loaded { id: nb::DOC.to_string(), doc, generation: 0, new: true, vv_before })
}

/// Turn every dirty row into CRDT changes and save them. Returns the documents written (for the
/// handle's cache, once the transaction commits).
pub(crate) fn flush(conn: &Connection, st: &mut CrdtState) -> Result<Vec<Loaded>> {
    let mut done = Vec::new();
    let own = own::pending(conn, st)?;
    if !own && !io::has_dirty(conn)? {
        return Ok(done);
    }
    st.record_peer(conn)?;
    if own {
        own::flush(conn, st, &mut done)?;
    }
    if rec::has_dirty(conn)? {
        rec::flush(conn, st, &mut done)?;
    }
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
            } else if has_disputes(conn, &d.id, "")? {
                let left = nb::node_of(&l.doc, &d.id).and_then(|t| nb::meta(&l.doc, t)).map(|m| nb::disputes(&m)).unwrap_or_default();
                list_disputes(conn, &d.id, "", &left)?;
            }
        }
        io::save_local(conn, &mut l)?;
        io::clear_dirty_pages(conn)?;
        done.push(l);
    }
    for pid in io::dirty_block_pages(conn)? {
        if io::page_row(conn, &pid)?.is_none() {
            // The page is gone for ever: its document goes too, and those of its blocks.
            for d in io::dirty_blocks(conn, &pid)? {
                drop_block_docs(conn, &d.id)?;
            }
            io::drop_doc(conn, &page::doc_id(&pid))?;
            conn.prepare_cached("DELETE FROM crdt_conflicts WHERE page_id = ?1")?.execute([&pid])?;
            io::clear_dirty_blocks(conn, &pid)?;
            continue;
        }
        let dirty = io::dirty_blocks(conn, &pid)?;
        let mut l = load_or_build_page(conn, st, &pid, &dirty)?;
        let mut sink = ext::ExtSink::new(conn, st.peer, &mut st.cache);
        flush_page(&l.doc, conn, &pid, &dirty, &mut hlc, &mut st.place_hint, &mut sink, &mut st.parsed)?;
        let ext_docs = sink.save()?;
        io::save_local(conn, &mut l)?;
        io::clear_dirty_blocks(conn, &pid)?;
        done.push(l);
        done.extend(ext_docs);
    }
    Ok(done)
}

/// Forget the own documents a block may have (its page was deleted for ever).
pub(crate) fn drop_block_docs(conn: &Connection, block: &str) -> Result<()> {
    for shape in [json::Shape::Database, json::Shape::Canvas] {
        if let Some(id) = ext::doc_id(shape, block) {
            io::drop_doc(conn, &id)?;
        }
    }
    Ok(())
}

/// The `block_id` column of an item conflict: the block and the item's path, joined by U+001F.
pub(crate) fn item_key(block: &str, path: &str) -> String {
    format!("{block}\u{1f}{path}")
}

/// Forget the item conflicts listed for a block (it was deleted).
pub(crate) fn clear_item_conflicts(conn: &Connection, page: &str, block: &str) -> Result<()> {
    conn.prepare_cached("DELETE FROM crdt_conflicts WHERE kind IN ('item', 'value') AND page_id = ?1 AND substr(block_id, 1, length(?2) + 1) = ?2 || char(31)")?
        .execute(rusqlite::params![page, block])?;
    Ok(())
}

/// The `block_id` column of a conflict between values: the block (empty for the page itself), the
/// place in its document and the field.
fn dispute_key(block: &str, d: &values::Dispute) -> String {
    format!("{block}\u{1f}{}\u{1f}{}", d.at, d.reg)
}

/// Are conflicts between values listed for `block` of `page` (empty: for the page itself)?
fn has_disputes(conn: &Connection, page: &str, block: &str) -> Result<bool> {
    Ok(conn
        .prepare_cached("SELECT 1 FROM crdt_conflicts WHERE kind = 'value' AND page_id = ?1 AND block_id >= ?2 || char(31) AND block_id < ?2 || char(32)")?
        .exists(rusqlite::params![page, block])?)
}

/// Make the conflicts between values listed for `block` of `page` (empty: for the page itself) be
/// `want`. Returns whether the list changed.
fn list_disputes(conn: &Connection, page: &str, block: &str, want: &[values::Dispute]) -> Result<bool> {
    if want.is_empty() && !has_disputes(conn, page, block)? {
        return Ok(false);
    }
    let listed: Vec<String> = conn
        .prepare_cached("SELECT block_id FROM crdt_conflicts WHERE kind = 'value' AND page_id = ?1 AND block_id >= ?2 || char(31) AND block_id < ?2 || char(32)")?
        .query_map(rusqlite::params![page, block], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut n = 0;
    let keys: Vec<String> = want.iter().map(|d| dispute_key(block, d)).collect();
    for k in listed.iter().filter(|k| !keys.contains(k)) {
        n += conn.prepare_cached("DELETE FROM crdt_conflicts WHERE kind = 'value' AND page_id = ?1 AND block_id = ?2")?.execute(rusqlite::params![page, k])?;
    }
    for (k, d) in keys.iter().zip(want) {
        n += conn
            .prepare_cached(
                "INSERT INTO crdt_conflicts(kind, page_id, block_id, detected_at, data) VALUES ('value', ?1, ?2, ?3, ?4)
                 ON CONFLICT(kind, page_id, block_id) DO UPDATE SET data = excluded.data WHERE data IS NOT excluded.data",
            )?
            .execute(rusqlite::params![page, k, crate::store::now_ms(), serde_json::to_string(d)?])?;
    }
    Ok(n > 0)
}

/// Apply the touched rows of one page to its document.
fn flush_page(
    doc: &loro::LoroDoc,
    conn: &Connection,
    pid: &str,
    dirty: &[io::DirtyBlock],
    hlc: &mut dyn FnMut() -> Result<String>,
    hint: &mut Option<(String, usize)>,
    sink: &mut ext::ExtSink,
    parsed: &mut fast::ParseCache,
) -> Result<()> {
    let mut added: HashSet<String> = HashSet::new();
    // Rows whose place may have changed: (ord, id).
    let mut placed: Vec<(String, String)> = Vec::new();
    for d in dirty {
        match io::block_row(conn, pid, &d.id)? {
            Some(r) => {
                let w = page::write_block(doc, &r, Some(&mut *sink), &mut *hlc, d.before.as_ref().map(|b| b.text.as_str()), parsed)?;
                for path in &w.settled {
                    conn.prepare_cached("DELETE FROM crdt_conflicts WHERE kind = 'item' AND page_id = ?1 AND block_id = ?2")?
                        .execute(rusqlite::params![pid, item_key(&r.id, path)])?;
                }
                let mut add = w.created;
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
                if add || w.revived || has_disputes(conn, pid, &r.id)? {
                    // Written again, or back with what it had: what is left to ask follows.
                    if let Some(m) = page::block_map(doc, &r.id) {
                        let mut b = page::DocBlock::read(&r.id, &m);
                        if let Some(id) = b.ext.clone() {
                            if let Some((shape, _)) = ext::parse_id(&id) {
                                let (i, _) = sink.get(&id, shape, None)?;
                                b.fill_ext(&sink.docs[i].doc);
                            }
                        }
                        list_disputes(conn, pid, &r.id, &b.disputes)?;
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
                        clear_item_conflicts(conn, pid, &d.id)?;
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
/// false to fall back to the full comparison (a predecessor not found, or an order that is not one
/// entry per row).
fn place_few(
    doc: &loro::LoroDoc,
    conn: &Connection,
    pid: &str,
    placed: &[(String, String)],
    added: &HashSet<String>,
    hint: &mut Option<(String, usize)>,
) -> Result<bool> {
    let list = page::order(doc);
    // Two devices that put the same block back leave it twice in the order. Only the first counts, and
    // looking near a position may find the other. Without conflicts, one entry per row means there is
    // none; anything else is for the full comparison, which removes them.
    let conflicts: bool = conn.prepare_cached("SELECT 1 FROM crdt_conflicts WHERE kind = 'block' AND page_id = ?1")?.exists([pid])?;
    let rows: i64 = conn.prepare_cached("SELECT COUNT(*) FROM blocks WHERE page_id = ?1")?.query_row([pid], |r| r.get(0))?;
    if conflicts || (list.len() + added.len()) as i64 != rows {
        return Ok(false);
    }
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
/// its genesis is a local change). `None`: a page document whose page does not exist, or nothing to build.
pub(crate) fn ensure(conn: &Connection, st: &mut CrdtState, id: &str) -> Result<Option<Loaded>> {
    if let Some(l) = io::load(conn, &mut st.cache, id, st.peer)? {
        return Ok(Some(l));
    }
    if ext::parse_id(id).is_some() {
        st.record_peer(conn)?;
        return ext::ensure(conn, &mut st.cache, st.peer, id);
    }
    if rec::is(id) {
        return rec::ensure(conn, st, id);
    }
    let doc = if id == nb::DOC {
        nb::genesis(&io::page_rows(conn)?)?
    } else {
        let Some(pid) = id.strip_prefix("page:") else { return Ok(None) };
        if io::page_row(conn, pid)?.is_none() {
            return Ok(None);
        }
        page::genesis(pid, &io::block_rows(conn, pid)?)?
    };
    st.record_peer(conn)?;
    io::write_as(conn, id, &doc, st.peer)?;
    let vv_before = doc.oplog_vv();
    let mut l = Loaded { id: id.to_string(), doc, generation: 0, new: true, vv_before };
    io::save_local(conn, &mut l)?;
    Ok(Some(l))
}

#[cfg(test)]
mod c1b_tests {
    //! A notebook whose page documents were made by C1b (the JSON of a database, a canvas or a
    //! task held as plain text in the page document) turns into the C1c layout on the first write
    //! of each block, on every device, without changing what the blocks say.

    use loro::{LoroText, LoroValue};
    use serde_json::{Value, json};

    use super::{io, page};
    use crate::{Store, StoreOptions, Synchronous};
    use folio_core::Block;

    fn store(dir: &tempfile::TempDir, name: &str) -> Store {
        let o = StoreOptions { synchronous: Synchronous::Off, device: Some(name.into()), ..Default::default() };
        Store::create(dir.path().join(format!("{name}.db")), o).unwrap()
    }

    fn block(id: &str, kind: &str, text: &str) -> Block {
        Block { id: id.into(), kind: kind.into(), text: text.into(), depth: 0, checked: None, extra: Default::default() }
    }

    fn text(s: &Store, page: &str, id: &str) -> String {
        s.load_blocks(page).unwrap().into_iter().find(|b| b.id == id).unwrap().text
    }

    /// Rewrite the page document of `s` as C1b left it: every JSON block's text as plain text in
    /// the page document, no document of its own.
    fn make_c1b(s: &mut Store, page: &str) {
        let conn = &s.conn;
        let mut l = io::load(conn, &mut io::Cache::default(), &page::doc_id(page), 7).unwrap().unwrap();
        for r in io::block_rows(conn, page).unwrap() {
            let Some(m) = page::block_map(&l.doc, &r.id) else { continue };
            if !matches!(m.get("ext"), Some(_)) && !matches!(m.get("json"), Some(_)) {
                continue;
            }
            for k in ["ext", "rev", "json"] {
                if m.get(k).is_some() {
                    m.delete(k).unwrap();
                }
            }
            m.insert("rich", LoroValue::Bool(false)).unwrap();
            let t = match page::text_of(&m) {
                Some(t) => t,
                None => m.insert_container("text", LoroText::new()).unwrap(),
            };
            t.insert(0, &r.text).unwrap();
            for id in [format!("db:{}", r.id), format!("canvas:{}", r.id)] {
                conn.execute("DELETE FROM crdt_docs WHERE doc_id = ?1", [&id]).unwrap();
                conn.execute("DELETE FROM crdt_heads WHERE doc_id = ?1", [&id]).unwrap();
            }
        }
        io::save_local(conn, &mut l).unwrap();
        s.crdt.cache.clear();
        s.crdt.parsed.clear();
    }

    #[test]
    fn c1b_json_blocks_convert_on_first_write_on_both_devices() {
        let dir = tempfile::TempDir::new().unwrap();
        let mut a = store(&dir, "a");
        let mut b = store(&dir, "b");
        let pid = a.create_page(None, "P").unwrap().id;
        let mut db = folio_core::database::Database::empty();
        db.rows = vec![folio_core::database::Row::new("r1"), folio_core::database::Row::new("r2")];
        let db_text = db.encode();
        let task = r#"{"v":4,"title":"say \"hi\" [now]","status":"todo"}"#;
        a.insert_block(&pid, None, None, &block("db", "database", &db_text)).unwrap();
        a.insert_block(&pid, Some("db"), None, &block("tk", "task", task)).unwrap();
        make_c1b(&mut a, &pid);
        assert!(a.check_crdt_consistency().unwrap().is_empty());
        assert!(!a.crdt_doc_ids().unwrap().iter().any(|d| d.starts_with("db:")));
        b.crdt_import(&a.crdt_export_all().unwrap()).unwrap();
        assert_eq!(text(&b, &pid, "db"), db_text, "the C1b text arrives as it was");
        assert_eq!(text(&b, &pid, "tk"), task);
        // Both devices write a different cell of the old block.
        let mut da = db.clone();
        da.rows[0].values.insert("p_title".into(), json!("from a"));
        a.update_block_text(&pid, "db", &da.encode()).unwrap();
        let mut dbb = db.clone();
        dbb.rows[1].values.insert("p_title".into(), json!("from b"));
        b.update_block_text(&pid, "db", &dbb.encode()).unwrap();
        let mut tb: Value = serde_json::from_str(task).unwrap();
        tb["status"] = json!("done");
        b.update_block_text(&pid, "tk", &tb.to_string()).unwrap();
        assert!(a.crdt_doc_ids().unwrap().contains(&"db:db".to_string()));
        for _ in 0..2 {
            b.crdt_import(&a.crdt_export_all().unwrap()).unwrap();
            a.crdt_import(&b.crdt_export_all().unwrap()).unwrap();
        }
        for s in [&a, &b] {
            let d = folio_core::database::Database::parse(&text(s, &pid, "db")).unwrap();
            assert_eq!(d.rows.len(), 2);
            assert_eq!(d.row("r1").unwrap().values.get("p_title"), Some(&json!("from a")));
            assert_eq!(d.row("r2").unwrap().values.get("p_title"), Some(&json!("from b")));
            let t: Value = serde_json::from_str(&text(s, &pid, "tk")).unwrap();
            assert_eq!(t["title"], json!("say \"hi\" [now]"));
            assert_eq!(t["status"], json!("done"));
            assert!(s.check_crdt_consistency().unwrap().is_empty(), "{:?}", s.check_crdt_consistency().unwrap());
        }
        assert_eq!(a.crdt_digest().unwrap(), b.crdt_digest().unwrap());
    }
}
