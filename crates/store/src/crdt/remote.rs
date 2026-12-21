//! Changes between devices: export, import, materializing remote changes into the rows, and the
//! conflicts that need a person (C2's `folio-sync` will move these bytes; for now tests do).
//!
//! The bytes are an envelope: the sender (member, device, clock), the peer → member/device map
//! of the authors it knows, and one Loro update per document.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use anyhow::{Context, Result, anyhow, bail};
use loro::{ExportMode, LoroDoc, VersionVector};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

use super::ext;
use super::io::{self, BRow, Loaded, PRow};
use super::nb::{self, NbView};
use super::page::{self, DocBlock, PageView};
use crate::Store;
use crate::order;
use crate::roles::{Action, Role};
use crate::store::{extra_to_sql, log_op, now_ms};

const MAGIC: &[u8] = b"FOLIOCRDT1";
/// A remote clock may be at most this far ahead of ours; later values are clamped (and logged).
const MAX_CLOCK_AHEAD_MS: u64 = 10 * 60 * 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConflictKind {
    /// A block deleted on one device and edited on another.
    Block,
    /// A page deleted for ever on one device and changed on another.
    Page,
    /// An item of a block's JSON document (a database row, property or view, a canvas node, edge,
    /// stroke or group, a subtask…) deleted on one device and edited on another.
    Item,
}

/// Something deleted on one device and edited on another: kept in the view until a person decides.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CrdtConflict {
    pub id: i64,
    pub kind: ConflictKind,
    pub page_id: String,
    /// The block (`None` for a page).
    pub block_id: Option<String>,
    /// For an item: its path in the block's document (`rows/<id>`, `nodes/<id>`,
    /// `columns/0/blocks/<id>`…; `~1` stands for `/` and `~0` for `~` inside a key or id).
    pub item: Option<String>,
    pub detected_at: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resolution {
    /// Keep it (with the edits).
    Keep,
    /// Delete it after all.
    Delete,
}

/// What [`Store::crdt_import`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CrdtImportReport {
    /// Documents merged.
    pub docs: usize,
    /// Documents refused (an author without write rights, or this device's own peer id).
    pub rejected: Vec<String>,
    /// Rows of `pages` and `blocks` written, inserted or deleted.
    pub rows_changed: usize,
    /// Conflicts listed now (all of them, not only new ones).
    pub conflicts: usize,
    /// Changes kept waiting for earlier changes that have not arrived (Loro holds them until then;
    /// they are not stored: the sender must send them again).
    pub pending: bool,
    /// The sender's clock was too far ahead and was clamped.
    pub clock_clamped: bool,
    /// Pages whose rows changed (their `pages` row, or blocks inserted, changed, moved or deleted;
    /// a database or canvas document counts for the page of its block): what a view showing one of
    /// them has to read again. Pages deleted for ever are in it too.
    pub pages: BTreeSet<String>,
    /// The page tree changed (a page created, deleted, moved, renamed, re-iconed or trashed).
    pub tree: bool,
}

// ------------------------------------------------------------------ envelope

pub(super) struct Envelope {
    pub(super) member: String,
    pub(super) device: String,
    hlc: String,
    peers: Vec<(u64, String, String)>,
    docs: Vec<(String, Vec<u8>)>,
}

fn put(out: &mut Vec<u8>, b: &[u8]) {
    out.extend_from_slice(&(b.len() as u32).to_le_bytes());
    out.extend_from_slice(b);
}

impl Envelope {
    fn encode(&self) -> Vec<u8> {
        let mut o = MAGIC.to_vec();
        put(&mut o, self.member.as_bytes());
        put(&mut o, self.device.as_bytes());
        put(&mut o, self.hlc.as_bytes());
        o.extend_from_slice(&(self.peers.len() as u32).to_le_bytes());
        for (p, m, d) in &self.peers {
            o.extend_from_slice(&p.to_le_bytes());
            put(&mut o, m.as_bytes());
            put(&mut o, d.as_bytes());
        }
        o.extend_from_slice(&(self.docs.len() as u32).to_le_bytes());
        for (id, b) in &self.docs {
            put(&mut o, id.as_bytes());
            put(&mut o, b);
        }
        o
    }

    pub(super) fn decode(b: &[u8]) -> Result<Envelope> {
        struct R<'a>(&'a [u8]);
        impl<'a> R<'a> {
            fn take(&mut self, n: usize) -> Result<&'a [u8]> {
                if self.0.len() < n {
                    bail!("truncated CRDT envelope");
                }
                let (a, rest) = self.0.split_at(n);
                self.0 = rest;
                Ok(a)
            }
            fn u32(&mut self) -> Result<usize> {
                Ok(u32::from_le_bytes(self.take(4)?.try_into()?) as usize)
            }
            fn u64(&mut self) -> Result<u64> {
                Ok(u64::from_le_bytes(self.take(8)?.try_into()?))
            }
            fn bytes(&mut self) -> Result<Vec<u8>> {
                let n = self.u32()?;
                Ok(self.take(n)?.to_vec())
            }
            fn str(&mut self) -> Result<String> {
                Ok(String::from_utf8(self.bytes()?)?)
            }
        }
        let mut r = R(b);
        if r.take(MAGIC.len())? != MAGIC {
            bail!("not a Folio CRDT envelope");
        }
        let (member, device, hlc) = (r.str()?, r.str()?, r.str()?);
        let np = r.u32()?;
        let mut peers = Vec::with_capacity(np.min(4096));
        for _ in 0..np {
            peers.push((r.u64()?, r.str()?, r.str()?));
        }
        let nd = r.u32()?;
        let mut docs = Vec::with_capacity(nd.min(4096));
        for _ in 0..nd {
            docs.push((r.str()?, r.bytes()?));
        }
        Ok(Envelope { member, device, hlc, peers, docs })
    }
}

/// The member and device that sent an envelope (bytes of [`Store::crdt_export`]), without
/// importing it: the sync engine checks them against the device that signed the batch.
/// Who may have written the changes being imported.
#[derive(Clone, Copy, Debug)]
pub enum ImportAuth<'a> {
    /// Members whose role in this notebook lets them edit today.
    CurrentRoles,
    /// Exactly these members (ids as in the `members` table: account ids once synced).
    Writers(&'a std::collections::HashSet<String>),
}

pub fn crdt_envelope_sender(bytes: &[u8]) -> Result<(String, String)> {
    let e = Envelope::decode(bytes)?;
    Ok((e.member, e.device))
}

/// Peers with changes in a Loro update.
fn authors(bytes: &[u8]) -> Result<Vec<u64>> {
    let meta = LoroDoc::decode_import_blob_meta(bytes, true).map_err(|e| anyhow!("unreadable update: {e}"))?;
    let mut v: Vec<u64> = meta
        .partial_end_vv
        .iter()
        .filter(|(p, end)| **end > meta.partial_start_vv.get(p).copied().unwrap_or(0))
        .map(|(p, _)| *p)
        .collect();
    v.sort_unstable();
    Ok(v)
}

// ------------------------------------------------------------------ materializing

/// Rows of one page and the document's view of it, for the two passes of [`materialize_page`].
struct PagePlan {
    page: String,
    view: PageView,
}

/// Pass 1: delete the rows of blocks the document no longer shows.
fn delete_gone_blocks(conn: &Connection, plan: &PagePlan) -> Result<usize> {
    let keep: HashSet<&str> = plan.view.in_order.iter().chain(&plan.view.conflicts_out).map(|b| b.id.as_str()).collect();
    let mut n = 0;
    for r in io::block_rows(conn, &plan.page)? {
        if !keep.contains(r.id.as_str()) {
            n += conn.prepare_cached("DELETE FROM blocks WHERE page_id = ?1 AND id = ?2")?.execute(params![plan.page, r.id])?;
        }
    }
    Ok(n)
}

/// Keys between `lo` and `hi` for `n` new rows, or `None` if there is no room.
fn key_in(lo: Option<&str>, hi: Option<&str>) -> Option<String> {
    let ok = lo.is_none_or(order::is_valid_key) && hi.is_none_or(order::is_valid_key) && (lo.is_none() || hi.is_none() || lo < hi);
    if !ok {
        return None;
    }
    order::key_between(lo, hi).ok().filter(|k| k.len() <= order::MAX_KEY_LEN)
}

/// Order keys for `target` (ids in order) given the keys rows already have: rows whose keys are
/// already in the right relative order keep them; the others (moved or new) get keys between
/// their neighbours. If there is no room, every row gets a fresh key.
fn assign_keys(target: &[String], have: &HashMap<String, String>) -> Vec<String> {
    let keyed: Vec<(usize, &String)> = target.iter().enumerate().filter_map(|(i, id)| have.get(id).map(|k| (i, k))).collect();
    let mut sorted: Vec<&String> = keyed.iter().map(|(_, k)| *k).collect();
    sorted.sort();
    sorted.dedup();
    let rank: HashMap<&String, usize> = sorted.iter().enumerate().map(|(i, k)| (*k, i)).collect();
    let ranks: Vec<usize> = keyed.iter().map(|(_, k)| rank[k]).collect();
    let kept: HashSet<usize> = page::lis(&ranks).into_iter().map(|i| keyed[i].0).collect();
    let mut out: Vec<Option<String>> = target.iter().enumerate().map(|(i, id)| kept.contains(&i).then(|| have[id].clone())).collect();
    let mut i = 0;
    while i < out.len() {
        if out[i].is_some() {
            i += 1;
            continue;
        }
        let lo = if i == 0 { None } else { out[i - 1].clone() };
        let hi = out[i..].iter().flatten().next().cloned();
        match key_in(lo.as_deref(), hi.as_deref()) {
            Some(k) => out[i] = Some(k),
            None => return order::spread(target.len()),
        }
        i += 1;
    }
    out.into_iter().map(|k| k.expect("every key assigned")).collect()
}

/// Pass 2: insert, move and update the rows so they show what the document holds. Returns rows changed.
fn upsert_blocks(conn: &Connection, plan: &PagePlan) -> Result<usize> {
    let rows = io::block_rows(conn, &plan.page)?;
    let by_id: HashMap<&str, &BRow> = rows.iter().map(|r| (r.id.as_str(), r)).collect();
    let mut target: Vec<&DocBlock> = plan.view.in_order.iter().collect();
    // Blocks in conflict outside the order: after the block that was before them when they were
    // deleted (at the top if none, at the end if that block is gone), the same on every device.
    for b in &plan.view.conflicts_out {
        let at = match b.prev.as_deref() {
            None => 0,
            Some(p) => target.iter().position(|x| x.id == p).map_or(target.len(), |i| i + 1),
        };
        target.insert(at, b);
    }
    let ids: Vec<String> = target.iter().map(|b| b.id.clone()).collect();
    let have: HashMap<String, String> = rows.iter().map(|r| (r.id.clone(), r.ord.clone())).collect();
    let keys = assign_keys(&ids, &have);
    let mut n = 0;
    // Rows whose key changes: out of the way first (the (page, ord) index is unique).
    for (b, k) in target.iter().zip(&keys) {
        if let Some(r) = by_id.get(b.id.as_str()) {
            if r.ord != *k {
                conn.prepare_cached("UPDATE blocks SET ord = '~' || seq WHERE page_id = ?1 AND id = ?2")?.execute(params![plan.page, b.id])?;
            }
        }
    }
    for (b, k) in target.iter().zip(&keys) {
        match by_id.get(b.id.as_str()) {
            Some(r) => {
                let mut changed = false;
                if r.ord != *k {
                    conn.prepare_cached("UPDATE blocks SET ord = ?3 WHERE page_id = ?1 AND id = ?2")?.execute(params![plan.page, b.id, k])?;
                    changed = true;
                }
                if r.kind != b.kind || r.depth != b.depth || r.checked != b.checked || r.extra != b.extra {
                    conn.prepare_cached("UPDATE blocks SET kind = ?3, depth = ?4, checked = ?5, extra = ?6 WHERE page_id = ?1 AND id = ?2")?
                        .execute(params![plan.page, b.id, b.kind, b.depth as i64, b.checked.map(i64::from), extra_to_sql(&b.extra)])?;
                    changed = true;
                }
                if !page::text_matches(&r.text, b) {
                    conn.prepare_cached("UPDATE blocks SET text = ?3 WHERE page_id = ?1 AND id = ?2")?.execute(params![plan.page, b.id, b.text_with(Some(&r.text))])?;
                    changed = true;
                }
                n += usize::from(changed);
            }
            None => {
                let elsewhere: Option<String> =
                    conn.prepare_cached("SELECT page_id FROM blocks WHERE id = ?1")?.query_row([&b.id], |r| r.get(0)).optional()?;
                if elsewhere.is_some() {
                    folio_log::warn("crdt: remote block id already used on another page; not shown", &[("page", folio_log::text(&plan.page)), ("block", folio_log::text(&b.id))]);
                    continue;
                }
                conn.prepare_cached("INSERT INTO blocks(id, page_id, ord, kind, text, depth, checked, extra) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)")?
                    .execute(params![b.id, plan.page, k, b.kind, b.text(), b.depth as i64, b.checked.map(i64::from), extra_to_sql(&b.extra)])?;
                n += 1;
            }
        }
    }
    // The conflict list of this page follows the document.
    let ids = plan.view.conflict_ids();
    let keep: HashSet<&str> = ids.iter().map(String::as_str).collect();
    let listed: Vec<String> = conn
        .prepare_cached("SELECT block_id FROM crdt_conflicts WHERE kind = 'block' AND page_id = ?1")?
        .query_map([&plan.page], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for l in listed {
        if !keep.contains(l.as_str()) {
            conn.prepare_cached("DELETE FROM crdt_conflicts WHERE kind = 'block' AND page_id = ?1 AND block_id = ?2")?.execute(params![plan.page, l])?;
        }
    }
    for id in ids {
        conn.prepare_cached("INSERT OR IGNORE INTO crdt_conflicts(kind, page_id, block_id, detected_at) VALUES ('block', ?1, ?2, ?3)")?
            .execute(params![plan.page, id, now_ms()])?;
    }
    sync_item_conflicts(conn, &plan.page, &target)?;
    Ok(n)
}

/// The item conflicts listed for a page follow what its blocks' documents say (blocks whose own
/// document is not here keep what is listed).
fn sync_item_conflicts(conn: &Connection, page: &str, blocks: &[&DocBlock]) -> Result<()> {
    let mut want: HashSet<String> = HashSet::new();
    let mut unknown: HashSet<&str> = HashSet::new();
    for b in blocks {
        if b.json.is_none() && b.ext.is_some() {
            unknown.insert(b.id.as_str());
        }
        for p in &b.items {
            want.insert(super::item_key(&b.id, p));
        }
    }
    let listed: Vec<String> = conn
        .prepare_cached("SELECT block_id FROM crdt_conflicts WHERE kind = 'item' AND page_id = ?1")?
        .query_map([page], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for l in &listed {
        let block = l.split('\u{1f}').next().unwrap_or("");
        if !want.contains(l) && !unknown.contains(block) {
            conn.prepare_cached("DELETE FROM crdt_conflicts WHERE kind = 'item' AND page_id = ?1 AND block_id = ?2")?.execute(params![page, l])?;
        }
    }
    for k in want {
        conn.prepare_cached("INSERT OR IGNORE INTO crdt_conflicts(kind, page_id, block_id, detected_at) VALUES ('item', ?1, ?2, ?3)")?
            .execute(params![page, k, now_ms()])?;
    }
    Ok(())
}

/// Read the own documents of the blocks of `view` that have one (from `done`, else the file).
fn fill_ext(conn: &Connection, st: &mut super::CrdtState, done: &mut Vec<Loaded>, view: &mut PageView) -> Result<()> {
    for b in view.in_order.iter_mut().chain(view.conflicts_out.iter_mut()) {
        let Some(id) = b.ext.clone() else { continue };
        if let Some(l) = done.iter().find(|l| l.id == id) {
            b.fill_ext(&l.doc);
            continue;
        }
        if let Some(l) = io::load(conn, &mut st.cache, &id, st.peer)? {
            b.fill_ext(&l.doc);
            done.push(l);
        }
    }
    Ok(())
}

/// Delete a page's rows for ever (a remote purge with nothing to save).
fn purge_page_rows(conn: &Connection, id: &str) -> Result<()> {
    for b in io::block_ids(conn, id)? {
        super::drop_block_docs(conn, &b)?;
    }
    conn.prepare_cached("DELETE FROM blocks WHERE page_id = ?1")?.execute([id])?;
    conn.prepare_cached("DELETE FROM attachment_refs WHERE page_id = ?1")?.execute([id])?;
    if crate::history::purge_page_history(conn, id)? > 0 {
        crate::history::sweep_unreferenced_chunks(conn)?;
    }
    conn.prepare_cached("DELETE FROM pages WHERE id = ?1")?.execute([id])?;
    conn.prepare_cached("DELETE FROM crdt_conflicts WHERE page_id = ?1")?.execute([id])?;
    io::drop_doc(conn, &page::doc_id(id))?;
    Ok(())
}

fn norm_parent(r: &PRow, exists: &dyn Fn(&str) -> bool) -> Option<String> {
    r.parent.clone().filter(|p| !p.is_empty() && *p != r.id && exists(p))
}

/// Did a remote purge of `page` see everything this device has of it?
fn purge_saw_all(conn: &Connection, doc: &LoroDoc, page: &str) -> Result<bool> {
    let Some(t) = nb::node_of(doc, page) else { return Ok(false) };
    let Some(m) = nb::meta(doc, t) else { return Ok(false) };
    let get = |k: &str| match m.get(k) {
        Some(loro::ValueOrContainer::Value(v)) => v,
        _ => loro::LoroValue::Null,
    };
    // Deleted only because an ancestor was (moved into a page deleted elsewhere): nobody chose it.
    if !matches!(get("purged"), loro::LoroValue::String(_)) {
        return Ok(false);
    }
    let seen = match get("seen") {
        loro::LoroValue::String(s) => s.to_string(),
        _ => return Ok(false),
    };
    if seen != nb::meta_fingerprint(&m) {
        return Ok(false);
    }
    let seen_doc = match get("seen_doc") {
        loro::LoroValue::Binary(b) => VersionVector::decode(&b).unwrap_or_default(),
        _ => VersionVector::default(),
    };
    let local = io::stored_version(conn, &page::doc_id(page))?.unwrap_or_default();
    Ok(seen_doc.includes_vv(&local))
}

/// Bring the `pages` rows in line with the notebook document after an import. `before`: pages
/// live in the document before the import. Returns (rows changed, pages created); the ids of the
/// pages whose rows changed go into `touched`.
fn materialize_nb(conn: &Connection, doc: &LoroDoc, before: &HashSet<String>, touched: &mut BTreeSet<String>) -> Result<(usize, Vec<String>)> {
    let view = NbView::read(doc);
    let alive = view.ids();
    let rows = io::page_rows(conn)?;
    let in_conflict: HashSet<String> = conn
        .prepare_cached("SELECT page_id FROM crdt_conflicts WHERE kind = 'page'")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut n = 0;
    for r in &rows {
        if alive.contains(&r.id) || in_conflict.contains(&r.id) {
            continue;
        }
        if !before.contains(&r.id) {
            folio_log::debug("crdt: page row without a live node left as is", &[("page", folio_log::text(&r.id))]);
            continue;
        }
        if purge_saw_all(conn, doc, &r.id)? {
            purge_page_rows(conn, &r.id)?;
            touched.insert(r.id.clone());
            n += 1;
        } else {
            conn.prepare_cached("INSERT OR IGNORE INTO crdt_conflicts(kind, page_id, block_id, detected_at) VALUES ('page', ?1, '', ?2)")?
                .execute(params![r.id, now_ms()])?;
            folio_log::info("crdt: page deleted elsewhere but changed here; kept as a conflict", &[("page", folio_log::text(&r.id))]);
        }
    }
    let rows = io::page_rows(conn)?;
    let by_id: HashMap<&str, &PRow> = rows.iter().map(|r| (r.id.as_str(), r)).collect();
    // Sort keys per sibling group, in the tree's order.
    let mut keys: HashMap<String, String> = HashMap::new();
    for kids in view.children.values() {
        let have: HashMap<String, String> = kids.iter().filter_map(|k| by_id.get(k.as_str()).map(|r| (k.clone(), format!("{}\u{0}{}", r.sort_key, r.id)))).collect();
        // Keys compare as (sort_key, id); `assign_keys` sees them joined, and new keys come from the
        // plain sort keys around them.
        let plain: HashMap<String, String> = kids.iter().filter_map(|k| by_id.get(k.as_str()).map(|r| (k.clone(), r.sort_key.clone()))).collect();
        let ranked = assign_sort_keys(kids, &have, &plain);
        for (k, v) in kids.iter().zip(ranked) {
            keys.insert(k.clone(), v);
        }
    }
    let mut created = Vec::new();
    for p in &view.pages {
        let key = keys.get(&p.id).cloned().unwrap_or_else(|| "a0".into());
        let extra = serde_json::to_string(&p.extra)?;
        match by_id.get(p.id.as_str()) {
            None => {
                conn.prepare_cached("INSERT INTO pages(id, parent_id, sort_key, title, emoji, trashed_at, extra) VALUES (?1,?2,?3,?4,?5,?6,?7)")?
                    .execute(params![p.id, p.parent, key, p.title, p.emoji, p.trashed, extra])?;
                created.push(p.id.clone());
                touched.insert(p.id.clone());
                n += 1;
            }
            Some(r) => {
                let parent = norm_parent(r, &|x| by_id.contains_key(x));
                let mut changed = false;
                if parent != p.parent {
                    conn.prepare_cached("UPDATE pages SET parent_id = ?2 WHERE id = ?1")?.execute(params![p.id, p.parent])?;
                    changed = true;
                }
                if r.sort_key != key {
                    conn.prepare_cached("UPDATE pages SET sort_key = ?2 WHERE id = ?1")?.execute(params![p.id, key])?;
                    changed = true;
                }
                if r.title != p.title {
                    conn.prepare_cached("UPDATE pages SET title = ?2 WHERE id = ?1")?.execute(params![p.id, p.title])?;
                    changed = true;
                }
                if r.emoji != p.emoji || r.trashed != p.trashed || r.extra != p.extra {
                    conn.prepare_cached("UPDATE pages SET emoji = ?2, trashed_at = ?3, extra = ?4 WHERE id = ?1")?
                        .execute(params![p.id, p.emoji, p.trashed, extra])?;
                    changed = true;
                }
                if changed {
                    touched.insert(p.id.clone());
                }
                n += usize::from(changed);
            }
        }
    }
    Ok((n, created))
}

/// [`assign_keys`] for sibling pages: `have` holds the comparable (sort_key, id) of existing rows,
/// `plain` their sort keys. Kept rows keep their sort key.
fn assign_sort_keys(kids: &[String], have: &HashMap<String, String>, plain: &HashMap<String, String>) -> Vec<String> {
    let keyed: Vec<(usize, &String)> = kids.iter().enumerate().filter_map(|(i, id)| have.get(id).map(|k| (i, k))).collect();
    let mut sorted: Vec<&String> = keyed.iter().map(|(_, k)| *k).collect();
    sorted.sort();
    let rank: HashMap<&String, usize> = sorted.iter().enumerate().map(|(i, k)| (*k, i)).collect();
    let ranks: Vec<usize> = keyed.iter().map(|(_, k)| rank[k]).collect();
    let kept: HashSet<usize> = page::lis(&ranks).into_iter().map(|i| keyed[i].0).collect();
    let mut out: Vec<Option<String>> = kids.iter().enumerate().map(|(i, id)| kept.contains(&i).then(|| plain[id].clone())).collect();
    for i in 0..out.len() {
        if out[i].is_some() {
            continue;
        }
        let lo = if i == 0 { None } else { out[i - 1].clone() };
        let hi = out[i..].iter().flatten().next().cloned();
        match key_in(lo.as_deref(), hi.as_deref()) {
            Some(k) => out[i] = Some(k),
            None => return order::spread(kids.len()),
        }
    }
    out.into_iter().map(|k| k.expect("assigned")).collect()
}

// ------------------------------------------------------------------ Store API

/// The envelope of `docs`, sent by `member` on `device`.
pub(super) fn envelope(conn: &Connection, member: &str, device: &str, docs: Vec<(String, Vec<u8>)>) -> Result<Vec<u8>> {
        let mut peers: Vec<(u64, String, String)> = Vec::new();
        let wanted: HashSet<u64> = docs.iter().flat_map(|(_, b)| authors(b).unwrap_or_default()).collect();
        for (p, m, d) in io::all_peers(conn)? {
            if wanted.contains(&p) {
                peers.push((p, m, d));
            }
        }
        // Authors this device does not know (genesis builds) are attributed to the sender.
        let known: HashSet<u64> = peers.iter().map(|p| p.0).collect();
        for p in wanted {
            if !known.contains(&p) {
                peers.push((p, member.to_string(), device.to_string()));
            }
        }
        peers.sort();
        let hlc = crate::hlc::load(conn)?.encode();
        Ok(Envelope { member: member.to_string(), device: device.to_string(), hlc, peers, docs }.encode())
}

impl Store {

    /// Changes of one document (`"nb"` or `"page:<id>"`) since version `since` (all of them if
    /// `None`), as bytes for [`Store::crdt_import`] on another device. Builds the document from
    /// the rows if it does not exist yet.
    pub fn crdt_export(&mut self, doc_id: &str, since: Option<&[u8]>) -> Result<Vec<u8>> {
        self.require(Action::Read)?;
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut done = super::flush(&tx, &mut self.crdt)?;
        let l = match done.iter().position(|l| l.id == doc_id) {
            Some(i) => done.remove(i),
            None => super::ensure(&tx, &mut self.crdt, doc_id)?.ok_or_else(|| anyhow!("no such page"))?,
        };
        let from = match since {
            Some(v) => VersionVector::decode(v).context("reading the version")?,
            None => VersionVector::default(),
        };
        let bytes = l.doc.export(ExportMode::updates(&from))?;
        let mut docs = vec![(doc_id.to_string(), bytes)];
        // A page brings the own documents of its blocks, whole.
        if doc_id.starts_with("page:") {
            for id in ext_ids(&l.doc) {
                let e = match done.iter().position(|x| x.id == id) {
                    Some(i) => Some(done.remove(i)),
                    None => super::ensure(&tx, &mut self.crdt, &id)?,
                };
                if let Some(e) = e {
                    docs.push((id, e.doc.export(ExportMode::all_updates())?));
                    done.push(e);
                }
            }
        }
        let env = envelope(&tx, &self.actor.member, &self.actor.device, docs)?;
        done.push(l);
        tx.commit()?;
        self.crdt.install(done);
        Ok(env)
    }

    /// Every document of the notebook, whole (the notebook and every page, built if needed).
    pub fn crdt_export_all(&mut self) -> Result<Vec<u8>> {
        self.require(Action::Read)?;
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut done = super::flush(&tx, &mut self.crdt)?;
        let mut ids: Vec<String> = vec![nb::DOC.to_string()];
        let pages: Vec<String> = tx.prepare("SELECT id FROM pages ORDER BY id")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        ids.extend(pages.iter().map(|p| page::doc_id(p)));
        let mut docs = Vec::new();
        for id in ids {
            let l = match done.iter().position(|l| l.id == id) {
                Some(i) => done.remove(i),
                None => match super::ensure(&tx, &mut self.crdt, &id)? {
                    Some(l) => l,
                    None => continue,
                },
            };
            let more = if id.starts_with("page:") { ext_ids(&l.doc) } else { Vec::new() };
            docs.push((id, l.doc.export(ExportMode::all_updates())?));
            done.push(l);
            for eid in more {
                let e = match done.iter().position(|x| x.id == eid) {
                    Some(i) => Some(done.remove(i)),
                    None => super::ensure(&tx, &mut self.crdt, &eid)?,
                };
                if let Some(e) = e {
                    docs.push((eid, e.doc.export(ExportMode::all_updates())?));
                    done.push(e);
                }
            }
        }
        let env = envelope(&tx, &self.actor.member, &self.actor.device, docs)?;
        tx.commit()?;
        self.crdt.install(done);
        Ok(env)
    }

    /// The stored version of a document (to ask another device for what came after it).
    pub fn crdt_version(&self, doc_id: &str) -> Result<Option<Vec<u8>>> {
        Ok(io::stored_version(&self.conn, doc_id)?.map(|v| v.encode()))
    }

    /// Ids of the documents built so far.
    pub fn crdt_doc_ids(&self) -> Result<Vec<String>> {
        let v = self.conn.prepare("SELECT doc_id FROM crdt_docs ORDER BY doc_id")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// How long the CRDT part of the last write took (diagnostics, tests).
    #[doc(hidden)]
    pub fn crdt_last_flush(&self) -> std::time::Duration {
        self.crdt.last_flush
    }

    /// Entries and bytes in the outbox (diagnostics, tests).
    #[doc(hidden)]
    pub fn crdt_outbox_stats(&self) -> Result<(i64, i64)> {
        Ok(self.conn.query_row("SELECT COUNT(*), COALESCE(SUM(length(change)), 0) FROM sync_outbox", [], |r| Ok((r.get(0)?, r.get(1)?)))?)
    }

    /// Merge changes from another device (bytes from [`Store::crdt_export`]): the documents take
    /// them, and the rows of the pages and blocks they touch follow (search, links and Quill follow
    /// the rows). Every member may receive changes (a reader too); changes written by someone who
    /// may not edit are refused.
    pub fn crdt_import(&mut self, bytes: &[u8]) -> Result<CrdtImportReport> {
        self.require(Action::Read)?;
        self.crdt_import_with(bytes, ImportAuth::CurrentRoles)
    }

    /// [`Store::crdt_import`] with the writers decided by the caller: the sync engine passes the
    /// accounts that could write in the batch's key epoch (from the signed roster), so a member
    /// removed later keeps the changes it made while it could write, and nothing after.
    pub fn crdt_import_with(&mut self, bytes: &[u8], auth: ImportAuth<'_>) -> Result<CrdtImportReport> {
        self.require(Action::Read)?;
        let t0 = std::time::Instant::now();
        let env = Envelope::decode(bytes)?;
        let mut rep = CrdtImportReport::default();
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        // Local changes first, so they are CRDT changes before anything merges with them.
        let mut done = super::flush(&tx, &mut self.crdt)?;
        let st = &mut self.crdt;
        st.record_peer(&tx)?;
        // The sender's clock, capped.
        if let Ok(remote) = crate::Hlc::decode(&env.hlc) {
            let limit = crate::hlc::wall_now() + MAX_CLOCK_AHEAD_MS;
            let capped = if remote.wall_ms > limit {
                rep.clock_clamped = true;
                folio_log::warn("crdt: remote clock too far ahead; clamped", &[("device", folio_log::text(&env.device)), ("ahead_ms", (remote.wall_ms - crate::hlc::wall_now()).into())]);
                crate::Hlc::new(limit, 0)
            } else {
                remote
            };
            crate::hlc::observe(&tx, capped)?;
        }
        // Who wrote what: the peers we know keep their member; new ones are taken from the envelope.
        let mut claimed: HashMap<u64, (String, String)> = HashMap::new();
        for (p, m, d) in &env.peers {
            claimed.insert(*p, (m.clone(), d.clone()));
        }
        let may_write = |conn: &Connection, peer: u64| -> Result<bool> {
            let member = match io::peer_member(conn, peer)? {
                Some((m, _)) => m,
                None => match claimed.get(&peer) {
                    Some((m, _)) => m.clone(),
                    None => return Ok(false),
                },
            };
            Ok(match auth {
                ImportAuth::CurrentRoles => matches!(crate::members::role_of(conn, &member)?, Some(Role::Owner | Role::Editor)),
                ImportAuth::Writers(w) => w.contains(&member),
            })
        };
        let mut docs: Vec<&(String, Vec<u8>)> = env.docs.iter().collect();
        docs.sort_by_key(|(id, _)| (id != nb::DOC, id.clone()));
        let mut plans: Vec<PagePlan> = Vec::new();
        let mut nb_created: Vec<String> = Vec::new();
        let mut ext_pages: Vec<String> = Vec::new();
        for (id, b) in docs {
            if id != nb::DOC && !id.starts_with("page:") && ext::parse_id(id).is_none() {
                rep.rejected.push(id.clone());
                continue;
            }
            let who = match authors(b) {
                Ok(v) => v,
                Err(e) => {
                    folio_log::warn("crdt: unreadable remote update refused", &[("doc", folio_log::text(id)), ("error", folio_log::err(&e))]);
                    rep.rejected.push(id.clone());
                    continue;
                }
            };
            let mut ok = true;
            for p in &who {
                if *p == st.peer {
                    // Our own peer id in someone else's changes, beyond what we ever had: a copied
                    // notebook file writing as us. (A document we dropped, a page deleted for ever
                    // here, may come back with our old changes: that is fine.)
                    let had = |v: Option<VersionVector>| v.and_then(|v| v.get(p).copied()).unwrap_or(0);
                    let mine = had(io::stored_version(&tx, id)?).max(had(io::dropped_version(&tx, id)?));
                    let meta = LoroDoc::decode_import_blob_meta(b, false).ok();
                    let theirs = meta.and_then(|m| m.partial_end_vv.get(p).copied()).unwrap_or(0);
                    if theirs > mine {
                        folio_log::error("crdt: remote changes carry this device's peer id; refused", &[("doc", folio_log::text(id)), ("peer", folio_log::text(format!("{p:x}")))]);
                        ok = false;
                    }
                    continue;
                }
                if !may_write(&tx, *p)? {
                    folio_log::warn("crdt: remote changes by a member without write rights refused", &[("doc", folio_log::text(id)), ("peer", folio_log::text(format!("{p:x}")))]);
                    ok = false;
                }
            }
            if !ok {
                rep.rejected.push(id.clone());
                continue;
            }
            for p in &who {
                if let Some((m, d)) = claimed.get(p) {
                    if *p != st.peer {
                        io::record_peer(&tx, *p, m, d)?;
                    }
                }
            }
            if let Some(pid) = id.strip_prefix("page:") {
                if io::page_row(&tx, pid)?.is_none() {
                    // A page deleted for ever: its document is not kept (its page is gone, or
                    // waits as a conflict on the device that changed it, which keeps the document).
                    let nb_doc = match done.iter().find(|l| l.id == nb::DOC) {
                        Some(l) => Some(l.doc.fork()),
                        None => io::load_plain(&tx, nb::DOC)?,
                    };
                    let deleted = nb_doc.is_some_and(|d| nb::node_of(&d, pid).is_some_and(|t| !nb::alive(&d, t)));
                    if deleted {
                        folio_log::debug("crdt: document of a page deleted for ever ignored", &[("doc", folio_log::text(id))]);
                        continue;
                    }
                }
            }
            let mut l = match done.iter().position(|l| &l.id == id) {
                Some(i) => done.remove(i),
                None => match super::ensure(&tx, st, id)? {
                    Some(l) => l,
                    None => {
                        // A page this device does not have yet: keep the document; its rows come
                        // when the notebook document brings the page.
                        let doc = io::new_doc();
                        doc.set_peer_id(st.peer)?;
                        Loaded { id: id.clone(), doc, generation: 0, new: true, vv_before: VersionVector::default() }
                    }
                },
            };
            if l.new {
                io::save_local(&tx, &mut l)?;
            }
            let before = if id == nb::DOC { NbView::read(&l.doc).ids() } else { HashSet::new() };
            let status = l.doc.import(b).with_context(|| format!("importing {id}"))?;
            rep.pending |= status.pending.is_some();
            io::save_remote(&tx, &mut l)?;
            rep.docs += 1;
            if id == nb::DOC {
                let (n, created) = materialize_nb(&tx, &l.doc, &before, &mut rep.pages)?;
                rep.rows_changed += n;
                rep.tree |= n > 0;
                nb_created = created;
            } else if let Some(pid) = id.strip_prefix("page:") {
                if io::page_row(&tx, pid)?.is_some() {
                    plans.push(PagePlan { page: pid.to_string(), view: PageView::read(&l.doc) });
                }
            } else if let Some((_, block)) = ext::parse_id(id) {
                let page: Option<String> = tx.prepare_cached("SELECT page_id FROM blocks WHERE id = ?1")?.query_row([block], |r| r.get(0)).optional()?;
                if let Some(p) = page {
                    ext_pages.push(p);
                }
            }
            done.push(l);
        }
        // Pages whose blocks' own documents changed (their page document may not have).
        for pid in ext_pages {
            if plans.iter().any(|p| p.page == pid) {
                continue;
            }
            let id = page::doc_id(&pid);
            let view = match done.iter().find(|l| l.id == id) {
                Some(l) => Some(PageView::read(&l.doc)),
                None => io::load(&tx, &mut st.cache, &id, st.peer)?.map(|l| {
                    let v = PageView::read(&l.doc);
                    done.push(l);
                    v
                }),
            };
            if let Some(view) = view {
                plans.push(PagePlan { page: pid, view });
            }
        }
        // Pages the notebook document just brought: their blocks, if their documents are here.
        for pid in nb_created {
            if plans.iter().any(|p| p.page == pid) {
                continue;
            }
            let id = page::doc_id(&pid);
            let doc = match done.iter().find(|l| l.id == id) {
                Some(l) => Some(PageView::read(&l.doc)),
                None => io::load(&tx, &mut st.cache, &id, st.peer)?.map(|l| {
                    let v = PageView::read(&l.doc);
                    done.push(l);
                    v
                }),
            };
            if let Some(view) = doc {
                plans.push(PagePlan { page: pid, view });
            }
        }
        for p in &mut plans {
            fill_ext(&tx, st, &mut done, &mut p.view)?;
        }
        for p in &plans {
            let n = delete_gone_blocks(&tx, p)?;
            if n > 0 {
                rep.pages.insert(p.page.clone());
            }
            rep.rows_changed += n;
        }
        for p in &plans {
            let n = upsert_blocks(&tx, p)?;
            if n > 0 {
                rep.pages.insert(p.page.clone());
            }
            rep.rows_changed += n;
            log_op(&tx, &self.actor, Some(&p.page), None, "sync.import", Some(&serde_json::json!({ "device": env.device }).to_string()))?;
        }
        crate::links::process_dirty(&tx)?;
        // The rows just written are the documents' own content, not local changes.
        io::clear_all_dirty(&tx)?;
        rep.conflicts = tx.query_row("SELECT COUNT(*) FROM crdt_conflicts", [], |r| r.get::<_, i64>(0))? as usize;
        tx.commit()?;
        self.crdt.install(done);
        folio_log::info(
            "crdt: changes imported",
            &[
                ("docs", rep.docs.into()),
                ("rejected", rep.rejected.len().into()),
                ("rows", rep.rows_changed.into()),
                ("conflicts", rep.conflicts.into()),
                ("bytes", bytes.len().into()),
                ("ms", folio_log::since(t0)),
            ],
        );
        Ok(rep)
    }

    /// Things deleted on one device and edited on another, waiting for a person.
    pub fn crdt_conflicts(&self) -> Result<Vec<CrdtConflict>> {
        let v = self
            .conn
            .prepare("SELECT id, kind, page_id, block_id, detected_at FROM crdt_conflicts ORDER BY id")?
            .query_map([], |r| {
                let kind: String = r.get(1)?;
                let block: String = r.get(3)?;
                let (kind, block, item) = match kind.as_str() {
                    "page" => (ConflictKind::Page, None, None),
                    "item" => {
                        let (b, i) = block.split_once('\u{1f}').unwrap_or((block.as_str(), ""));
                        (ConflictKind::Item, Some(b.to_string()), Some(i.to_string()))
                    }
                    _ => (ConflictKind::Block, (!block.is_empty()).then_some(block), None),
                };
                Ok(CrdtConflict { id: r.get(0)?, kind, page_id: r.get(2)?, block_id: block, item, detected_at: r.get(4)? })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// Settle a conflict: keep the block or page (with its edits), or delete it after all. The
    /// decision is a CRDT change like any other, so the other devices settle too. Returns false if
    /// there is no such conflict.
    pub fn resolve_conflict(&mut self, id: i64, how: Resolution) -> Result<bool> {
        self.require(Action::Edit)?;
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let row: Option<(String, String, String)> = tx
            .query_row("SELECT kind, page_id, block_id FROM crdt_conflicts WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .optional()?;
        let Some((kind, pid, bid)) = row else { return Ok(false) };
        let mut done = super::flush(&tx, &mut self.crdt)?;
        let st = &mut self.crdt;
        tx.execute("DELETE FROM crdt_conflicts WHERE id = ?1", [id])?;
        if kind == "item" {
            let (bid, path) = bid.split_once('\u{1f}').map(|(a, b)| (a.to_string(), b.to_string())).unwrap_or((bid.clone(), String::new()));
            resolve_item(&tx, st, &mut done, &pid, &bid, &path, how == Resolution::Keep)?;
            log_op(&tx, &self.actor, Some(&pid), Some(&bid), "block.resolve_item", Some(&serde_json::json!({ "keep": how == Resolution::Keep }).to_string()))?;
        } else if kind == "page" {
            match how {
                Resolution::Keep => {
                    let mut l = match done.iter().position(|l| l.id == nb::DOC) {
                        Some(i) => done.remove(i),
                        None => super::ensure(&tx, st, nb::DOC)?.ok_or_else(|| anyhow!("no notebook document"))?,
                    };
                    if let Some(r) = io::page_row(&tx, &pid)? {
                        nb::recreate(&l.doc, &r)?;
                    }
                    io::save_local(&tx, &mut l)?;
                    done.push(l);
                }
                Resolution::Delete => {
                    purge_page_rows(&tx, &pid)?;
                    log_op(&tx, &self.actor, Some(&pid), None, "page.purge", Some("{\"conflict\":true}"))?;
                }
            }
        } else {
            let did = page::doc_id(&pid);
            let mut l = match done.iter().position(|l| l.id == did) {
                Some(i) => done.remove(i),
                None => super::ensure(&tx, st, &did)?.ok_or_else(|| anyhow!("no such page"))?,
            };
            match (how, page::block_map(&l.doc, &bid)) {
                (Resolution::Keep, Some(m)) => {
                    page::undelete(&m)?;
                    let in_order: HashSet<String> = page::order_ids(&l.doc).into_iter().collect();
                    let target: Vec<String> = io::block_ids(&tx, &pid)?.into_iter().filter(|x| in_order.contains(x) || *x == bid).collect();
                    page::reconcile_order(&l.doc, &target)?;
                }
                (Resolution::Delete, Some(_)) => {
                    page::soft_delete(&l.doc, &bid, &crate::hlc::tick(&tx)?.encode())?;
                    tx.execute("DELETE FROM blocks WHERE page_id = ?1 AND id = ?2", params![pid, bid])?;
                    log_op(&tx, &self.actor, Some(&pid), Some(&bid), "block.delete", Some("{\"conflict\":true}"))?;
                }
                (_, None) => {}
            }
            io::save_local(&tx, &mut l)?;
            done.push(l);
        }
        // The rows changed above are already in the documents.
        io::clear_all_dirty(&tx)?;
        tx.commit()?;
        self.crdt.install(done);
        Ok(true)
    }

    /// Fingerprint of every document's state (its version and its content, marks included): two
    /// notebooks that converged give the same map. For tests.
    #[doc(hidden)]
    pub fn crdt_digest(&self) -> Result<BTreeMap<String, String>> {
        let mut out = BTreeMap::new();
        for id in self.crdt_doc_ids()? {
            let Some(doc) = io::load_plain(&self.conn, &id)? else { continue };
            let mut vv: Vec<(u64, i32)> = doc.oplog_vv().iter().map(|(p, c)| (*p, *c)).collect();
            vv.sort();
            let body = if let Some((shape, _)) = ext::parse_id(&id) {
                serde_json::to_string(&super::json::read_root(&doc.get_map("root"), shape).value)?
            } else if id == nb::DOC {
                let v = NbView::read(&doc);
                format!("{:?}", v.pages.iter().map(|p| (&p.id, &p.parent, &p.title, &p.emoji, &p.trashed, serde_json::to_string(&p.extra).unwrap_or_default())).collect::<Vec<_>>())
            } else {
                let v = PageView::read(&doc);
                format!(
                    "{:?}",
                    v.in_order
                        .iter()
                        .chain(&v.conflicts_out)
                        .map(|b| (&b.id, &b.kind, b.depth, b.checked, &b.content, serde_json::to_string(&b.extra).unwrap_or_default(), &b.deleted, serde_json::to_string(&b.json).unwrap_or_default(), &b.ext, &b.items))
                        .collect::<Vec<_>>()
                )
            };
            out.insert(id, format!("{vv:?}|{}", io::hash_hex(&body)));
        }
        Ok(out)
    }
}

/// Ids of the own documents of a page document's blocks (live ones and those in conflict).
pub(super) fn ext_ids(doc: &LoroDoc) -> Vec<String> {
    let v = PageView::read(doc);
    v.in_order.iter().chain(&v.conflicts_out).filter_map(|b| b.ext.clone()).collect()
}

/// Settle an item conflict of block `bid` on page `pid` (see `json::resolve`), then write the block's
/// text from its document.
fn resolve_item(conn: &Connection, st: &mut super::CrdtState, done: &mut Vec<Loaded>, pid: &str, bid: &str, path: &str, keep: bool) -> Result<()> {
    let did = page::doc_id(pid);
    let mut l = match done.iter().position(|l| l.id == did) {
        Some(i) => done.remove(i),
        None => super::ensure(conn, st, &did)?.ok_or_else(|| anyhow!("no such page"))?,
    };
    let Some(m) = page::block_map(&l.doc, bid) else {
        done.push(l);
        return Ok(());
    };
    let hlc = crate::hlc::tick(conn)?.encode();
    let b = DocBlock::read(bid, &m);
    if let Some(eid) = b.ext.clone() {
        let mut e = match done.iter().position(|x| x.id == eid) {
            Some(i) => done.remove(i),
            None => super::ensure(conn, st, &eid)?.ok_or_else(|| anyhow!("no such block document"))?,
        };
        if super::json::resolve(&e.doc.get_map("root"), path, keep, &hlc)? {
            e.doc.commit();
            m.insert("rev", ext::version_mark(&e.doc.oplog_vv()))?;
        }
        io::save_local(conn, &mut e)?;
        done.push(e);
    } else if let Some(loro::ValueOrContainer::Container(loro::Container::Map(jm))) = m.get("json") {
        super::json::resolve(&jm, path, keep, &hlc)?;
    }
    io::save_local(conn, &mut l)?;
    // The row shows the document again.
    let mut b = DocBlock::read(bid, &m);
    if let Some(eid) = b.ext.clone() {
        if let Some(e) = done.iter().find(|x| x.id == eid) {
            b.fill_ext(&e.doc);
        }
    }
    if let Some(r) = io::block_row(conn, pid, bid)? {
        if !page::text_matches(&r.text, &b) {
            conn.prepare_cached("UPDATE blocks SET text = ?3 WHERE page_id = ?1 AND id = ?2")?.execute(params![pid, bid, b.text_with(Some(&r.text))])?;
        }
    }
    let shown: Vec<&DocBlock> = vec![&b];
    // Only this block's entries: the others of the page are not touched.
    let listed: Vec<String> = conn
        .prepare_cached("SELECT block_id FROM crdt_conflicts WHERE kind = 'item' AND page_id = ?1 AND substr(block_id, 1, length(?2) + 1) = ?2 || char(31)")?
        .query_map(params![pid, bid], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let want: HashSet<String> = shown.iter().flat_map(|b| b.items.iter().map(|p| super::item_key(&b.id, p))).collect();
    for k in listed {
        if !want.contains(&k) {
            conn.prepare_cached("DELETE FROM crdt_conflicts WHERE kind = 'item' AND page_id = ?1 AND block_id = ?2")?.execute(params![pid, k])?;
        }
    }
    done.push(l);
    Ok(())
}
