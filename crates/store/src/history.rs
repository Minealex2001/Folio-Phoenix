//! Page version history: snapshots, diff, restore, retention.
//!
//! # Storage shape (low write cost)
//!
//! A snapshot never copies a page block by block. The page's blocks (in order)
//! are serialised as canonical JSON lines and cut into *content-defined chunks*:
//! a chunk ends after a block whose line hash has its low 5 bits clear (about 32
//! blocks per chunk on average; at most 256 blocks or 64 KiB). Each chunk is
//! stored once in `history_chunks`, keyed by the SHA-256 of its bytes. The
//! snapshot row holds the page meta and a *manifest*: the concatenated
//! chunk hashes (32 bytes each, ~10 KB for a 10,000-block page). Editing a few
//! blocks changes one or two chunks (boundaries depend on content, so inserting
//! or deleting a block does not shift later chunks): a snapshot of a large page
//! with a small edit costs about one chunk plus one manifest of new data, and
//! no block is ever written twice. No compression: dedup already removes the
//! redundancy that matters, and per-chunk deflate of ~6 KB of JSON would only
//! add a dependency.
//!
//! What is snapshotted: title, emoji, parent id and extra meta fields of the
//! page, and its blocks (id, kind, text, depth, checked, extra). Restore puts
//! back title, emoji, extra and the blocks; it does not move the page in the
//! tree or change its trash state.
//!
//! # Policy
//!
//! [`auto_snapshot_due`] (pure) decides whether the page is due for an automatic
//! snapshot: it has been edited since the last one and the last one is at least
//! `interval` old. [`Store::maybe_auto_snapshot_at`] applies it (the caller
//! passes the clock). [`plan_prune`] (pure) decides what retention deletes.

use crate::roles::Action;
use std::collections::{HashMap, HashSet};
use std::time::Duration;

use anyhow::{Result, anyhow, bail};
use folio_core::{Block, block_to_canonical_json};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use crate::order::{self, MAX_KEY_LEN};
use crate::store::{BLOCK_COLS, Store, extra_from_sql, extra_to_sql, fresh_block_id, log_op, now_ms, row_to_block};

const CHUNK_MASK: u64 = 31;
const CHUNK_MAX_BLOCKS: usize = 256;
const CHUNK_MAX_BYTES: usize = 64 * 1024;
const DAY_MS: i64 = 86_400_000;

// ------------------------------------------------------------------ types

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapshotReason {
    /// Asked for by the user (may carry a label).
    Manual,
    /// Taken by the automatic policy.
    Auto,
    /// Taken right before a restore, so the restore can be undone.
    BeforeRestore,
    /// Taken right before Quill (or an MCP client) changed the page; the label says what it did.
    Quill,
}

impl SnapshotReason {
    pub fn as_str(self) -> &'static str {
        match self {
            SnapshotReason::Manual => "manual",
            SnapshotReason::Auto => "auto",
            SnapshotReason::BeforeRestore => "before_restore",
            SnapshotReason::Quill => "quill",
        }
    }
    pub(crate) fn parse(s: &str) -> Self {
        match s {
            "auto" => SnapshotReason::Auto,
            "before_restore" => SnapshotReason::BeforeRestore,
            "quill" => SnapshotReason::Quill,
            _ => SnapshotReason::Manual,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotInfo {
    pub id: i64,
    pub page_id: String,
    pub created_at_ms: i64,
    pub reason: SnapshotReason,
    pub label: Option<String>,
    /// Pinned snapshots are never deleted by retention.
    pub pinned: bool,
    pub n_blocks: usize,
    /// Page title at the time.
    pub title: String,
    /// Highest `ops.id` of the page when the snapshot was taken (for "edited since").
    pub op_mark: i64,
    /// The device it was taken on, if it was another one (`history_share.rs`). One that is only in the cloud has a
    /// negative `id`.
    pub origin: Option<String>,
}

/// Page meta kept in a snapshot.
#[derive(Debug, Clone, PartialEq)]
pub struct SnapshotMeta {
    pub title: String,
    pub emoji: Option<String>,
    pub parent_id: Option<String>,
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PageSnapshot {
    pub info: SnapshotInfo,
    pub meta: SnapshotMeta,
    pub blocks: Vec<Block>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum BlockChange {
    /// Only in the newer side; `index` is its position there.
    Added { index: usize, block: Block },
    /// Only in the older side; `index` is its position there.
    Removed { index: usize, block: Block },
    /// Same id, different content (`fields` names what differs: kind, text, depth, checked, extra).
    Changed { id: String, before: Block, after: Block, fields: Vec<&'static str> },
    /// Same id, not part of the longest common ordering (moved relative to the others).
    Moved { id: String, from: usize, to: usize },
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct PageDiff {
    /// Page meta fields that differ (title, emoji, parent_id, extra).
    pub meta_fields: Vec<&'static str>,
    pub changes: Vec<BlockChange>,
}

impl PageDiff {
    pub fn is_empty(&self) -> bool {
        self.meta_fields.is_empty() && self.changes.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreReport {
    /// The snapshot of the state before the restore (restore it to undo).
    pub before: SnapshotInfo,
    pub inserted: usize,
    pub updated: usize,
    pub deleted: usize,
    /// Blocks that got a new order key (moved relative to the others).
    pub rekeyed: usize,
    /// Snapshot blocks whose id is used by another page now and got a fresh id.
    pub ids_remapped: usize,
    pub meta_changed: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PruneReport {
    pub snapshots_deleted: usize,
    pub chunks_deleted: usize,
    pub bytes_freed: u64,
}

/// Retention rules (see [`plan_prune`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Retention {
    /// Keep every snapshot younger than this.
    pub keep_all_ms: i64,
    /// Older than `keep_all_ms` and younger than this: keep the newest snapshot of each UTC day.
    /// Older than this: delete.
    pub max_age_ms: i64,
    /// After thinning, keep at most this many unpinned snapshots per page (oldest go first).
    pub max_count: usize,
}

impl Default for Retention {
    fn default() -> Self {
        Self { keep_all_ms: DAY_MS, max_age_ms: 180 * DAY_MS, max_count: 200 }
    }
}

/// What [`plan_prune`] needs to know about a snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PruneItem {
    pub id: i64,
    pub ts_ms: i64,
    pub pinned: bool,
}

// ------------------------------------------------------------ pure policy

/// Automatic snapshot policy: due when the page was edited since its last
/// snapshot (`dirty`) and that snapshot is at least `interval_ms` old (or there
/// is none). Pure; the caller supplies the clock.
pub fn auto_snapshot_due(last_snapshot_ms: Option<i64>, dirty: bool, now_ms: i64, interval_ms: i64) -> bool {
    dirty && last_snapshot_ms.is_none_or(|t| now_ms.saturating_sub(t) >= interval_ms)
}

/// The ids retention deletes (ascending). Rules, in order:
/// pinned snapshots and the newest snapshot are always kept; younger than
/// `keep_all_ms`: kept; older than `max_age_ms`: deleted; in between: only the
/// newest of each UTC day stays; finally, if more than `max_count` unpinned
/// snapshots remain, the oldest are deleted. `items` are one page's snapshots.
pub fn plan_prune(items: &[PruneItem], now_ms: i64, r: &Retention) -> Vec<i64> {
    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_by(|&a, &b| (items[b].ts_ms, items[b].id).cmp(&(items[a].ts_ms, items[a].id))); // newest first
    let mut keep = vec![true; items.len()];
    let mut days_seen: HashSet<i64> = HashSet::new();
    for (rank, &i) in order.iter().enumerate() {
        let it = items[i];
        if it.pinned || rank == 0 {
            continue;
        }
        let age = now_ms.saturating_sub(it.ts_ms);
        if age < r.keep_all_ms {
            continue;
        }
        if age >= r.max_age_ms {
            keep[i] = false;
        } else if !days_seen.insert(it.ts_ms.div_euclid(DAY_MS)) {
            keep[i] = false;
        }
    }
    let kept_unpinned: Vec<usize> = order.iter().copied().filter(|&i| keep[i] && !items[i].pinned).collect();
    if kept_unpinned.len() > r.max_count {
        // never the newest overall, even with max_count == 0
        for &i in kept_unpinned.iter().skip(r.max_count.max(1)) {
            keep[i] = false;
        }
    }
    let mut out: Vec<i64> = (0..items.len()).filter(|&i| !keep[i]).map(|i| items[i].id).collect();
    out.sort_unstable();
    out
}

/// Block-level difference from `old` to `new` (identity = block id).
pub fn diff_blocks(old: &[Block], new: &[Block]) -> Vec<BlockChange> {
    let old_idx: HashMap<&str, usize> = old.iter().enumerate().map(|(i, b)| (b.id.as_str(), i)).collect();
    let new_idx: HashMap<&str, usize> = new.iter().enumerate().map(|(i, b)| (b.id.as_str(), i)).collect();
    let mut out = Vec::new();
    for (i, b) in old.iter().enumerate() {
        if !new_idx.contains_key(b.id.as_str()) {
            out.push(BlockChange::Removed { index: i, block: b.clone() });
        }
    }
    for (i, b) in new.iter().enumerate() {
        if !old_idx.contains_key(b.id.as_str()) {
            out.push(BlockChange::Added { index: i, block: b.clone() });
        }
    }
    // common ids in old order, with their new positions
    let mut common: Vec<(usize, usize)> = Vec::new(); // (old index, new index)
    for (i, b) in old.iter().enumerate() {
        if let Some(&j) = new_idx.get(b.id.as_str()) {
            common.push((i, j));
            let nb = &new[j];
            if b != nb {
                let mut fields = Vec::new();
                if b.kind != nb.kind {
                    fields.push("kind");
                }
                if b.text != nb.text {
                    fields.push("text");
                }
                if b.depth != nb.depth {
                    fields.push("depth");
                }
                if b.checked != nb.checked {
                    fields.push("checked");
                }
                if b.extra != nb.extra {
                    fields.push("extra");
                }
                out.push(BlockChange::Changed { id: b.id.clone(), before: b.clone(), after: nb.clone(), fields });
            }
        }
    }
    let seq: Vec<usize> = common.iter().map(|c| c.1).collect();
    let stay: HashSet<usize> = lis(&seq).into_iter().collect();
    for (k, &(i, j)) in common.iter().enumerate() {
        if !stay.contains(&k) {
            out.push(BlockChange::Moved { id: old[i].id.clone(), from: i, to: j });
        }
    }
    out
}

/// Positions (in `seq`) of one longest strictly increasing subsequence.
fn lis(seq: &[usize]) -> Vec<usize> {
    let mut tails: Vec<usize> = Vec::new(); // positions
    let mut prev: Vec<Option<usize>> = vec![None; seq.len()];
    for (i, &v) in seq.iter().enumerate() {
        let pos = tails.partition_point(|&t| seq[t] < v);
        if pos > 0 {
            prev[i] = Some(tails[pos - 1]);
        }
        if pos == tails.len() {
            tails.push(i);
        } else {
            tails[pos] = i;
        }
    }
    let mut out = Vec::with_capacity(tails.len());
    let mut cur = tails.last().copied();
    while let Some(c) = cur {
        out.push(c);
        cur = prev[c];
    }
    out.reverse();
    out
}

fn diff_meta(a: &SnapshotMeta, b: &SnapshotMeta) -> Vec<&'static str> {
    let mut v = Vec::new();
    if a.title != b.title {
        v.push("title");
    }
    if a.emoji != b.emoji {
        v.push("emoji");
    }
    if a.parent_id != b.parent_id {
        v.push("parent_id");
    }
    if a.extra != b.extra {
        v.push("extra");
    }
    v
}

// --------------------------------------------------------------- chunking

fn fnv(data: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in data {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    // fold the high bits down: the low bits of FNV-1a are the weak ones
    h ^ (h >> 32)
}

/// End indices (exclusive) of the chunks of `lines`.
fn chunk_ends(lines: &[String]) -> Vec<usize> {
    let mut ends = Vec::new();
    let (mut n, mut bytes) = (0usize, 0usize);
    for (i, l) in lines.iter().enumerate() {
        n += 1;
        bytes += l.len() + 1;
        if (fnv(l.as_bytes()) >> 7) & CHUNK_MASK == 0 || n >= CHUNK_MAX_BLOCKS || bytes >= CHUNK_MAX_BYTES {
            ends.push(i + 1);
            n = 0;
            bytes = 0;
        }
    }
    if lines.last().is_some() && ends.last() != Some(&lines.len()) {
        ends.push(lines.len());
    }
    ends
}

fn sha(data: &[u8]) -> Vec<u8> {
    Sha256::digest(data).to_vec()
}

fn meta_to_json(m: &SnapshotMeta) -> String {
    serde_json::json!({"title": m.title, "emoji": m.emoji, "parentId": m.parent_id, "extra": m.extra}).to_string()
}

pub(crate) fn meta_from_json(s: &str) -> Result<SnapshotMeta> {
    let v: Value = serde_json::from_str(s)?;
    Ok(SnapshotMeta {
        title: v["title"].as_str().unwrap_or("").to_string(),
        emoji: v["emoji"].as_str().map(str::to_string),
        parent_id: v["parentId"].as_str().map(str::to_string),
        extra: v["extra"].as_object().cloned().unwrap_or_default(),
    })
}

// ------------------------------------------------------- connection-level

fn current_meta(conn: &Connection, page_id: &str) -> Result<SnapshotMeta> {
    let row: Option<(String, Option<String>, Option<String>, String)> = conn
        .prepare_cached("SELECT title, emoji, parent_id, extra FROM pages WHERE id = ?1")?
        .query_row([page_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .optional()?;
    let (title, emoji, parent_id, extra) = row.ok_or_else(|| anyhow!("page does not exist"))?;
    Ok(SnapshotMeta { title, emoji, parent_id, extra: extra_from_sql(Some(extra))? })
}

fn load_blocks_in(conn: &Connection, page_id: &str) -> Result<Vec<Block>> {
    let mut st = conn.prepare_cached(&format!("SELECT {BLOCK_COLS} FROM blocks WHERE page_id = ?1 ORDER BY ord"))?;
    let mut q = st.query([page_id])?;
    let mut out = Vec::new();
    while let Some(r) = q.next()? {
        out.push(row_to_block(r)?);
    }
    Ok(out)
}

fn op_mark(conn: &Connection, page_id: &str) -> Result<i64> {
    Ok(conn.query_row(
        "SELECT COALESCE(MAX(id), 0) FROM ops WHERE page_id = ?1 AND kind NOT LIKE 'history.%'",
        [page_id],
        |r| r.get(0),
    )?)
}

const SNAP_COLS: &str = "id, page_id, created_at, reason, label, pinned, n_blocks, meta, op_mark, origin";

fn row_to_snapshot_info(r: &rusqlite::Row) -> rusqlite::Result<SnapshotInfo> {
    let meta: String = r.get(7)?;
    let title = serde_json::from_str::<Value>(&meta)
        .ok()
        .and_then(|v| v["title"].as_str().map(str::to_string))
        .unwrap_or_default();
    Ok(SnapshotInfo {
        id: r.get(0)?,
        page_id: r.get(1)?,
        created_at_ms: r.get(2)?,
        reason: SnapshotReason::parse(&r.get::<_, String>(3)?),
        label: r.get(4)?,
        pinned: r.get::<_, i64>(5)? != 0,
        n_blocks: r.get::<_, i64>(6)?.max(0) as usize,
        title,
        op_mark: r.get(8)?,
        origin: r.get(9)?,
    })
}

fn snapshot_info_in(conn: &Connection, id: i64) -> Result<Option<SnapshotInfo>> {
    Ok(conn
        .prepare_cached(&format!("SELECT {SNAP_COLS} FROM snapshots WHERE id = ?1"))?
        .query_row([id], row_to_snapshot_info)
        .optional()?)
}

fn latest_in(conn: &Connection, page_id: &str) -> Result<Option<(SnapshotInfo, Vec<u8>)>> {
    Ok(conn
        .prepare_cached(&format!(
            "SELECT {SNAP_COLS}, content_hash FROM snapshots WHERE page_id = ?1 AND origin IS NULL ORDER BY created_at DESC, id DESC LIMIT 1"
        ))?
        .query_row([page_id], |r| Ok((row_to_snapshot_info(r)?, r.get::<_, Vec<u8>>(10)?)))
        .optional()?)
}

/// Write a snapshot of the page's current state. With `skip_if_same`, returns
/// `None` (and refreshes the latest snapshot's `op_mark`) when the content equals
/// the latest snapshot's.
fn create_in(
    conn: &Connection,
    actor: &crate::store::OpActor,
    page_id: &str,
    reason: SnapshotReason,
    label: Option<&str>,
    now: i64,
    skip_if_same: bool,
) -> Result<Option<SnapshotInfo>> {
    let meta = current_meta(conn, page_id)?;
    let mark = op_mark(conn, page_id)?;
    let blocks = load_blocks_in(conn, page_id)?;
    let Some(id) = write_in(conn, page_id, reason, label, now, mark, &meta, &blocks, skip_if_same)? else { return Ok(None) };
    log_op(
        conn,
        actor,
        Some(page_id),
        None,
        "history.snapshot",
        Some(&serde_json::json!({"snapshot": id, "reason": reason.as_str(), "blocks": blocks.len()}).to_string()),
    )?;
    Ok(Some(snapshot_info_in(conn, id)?.expect("just inserted")))
}

/// The rows of a snapshot with this content. `None`: skipped, see [`create_in`].
#[allow(clippy::too_many_arguments)]
pub(crate) fn write_in(
    conn: &Connection,
    page_id: &str,
    reason: SnapshotReason,
    label: Option<&str>,
    now: i64,
    mark: i64,
    meta: &SnapshotMeta,
    blocks: &[Block],
    skip_if_same: bool,
) -> Result<Option<i64>> {
    let lines: Vec<String> = blocks.iter().map(block_to_canonical_json).collect();
    let ends = chunk_ends(&lines);
    let meta_json = meta_to_json(meta);
    let mut manifest: Vec<u8> = Vec::with_capacity(ends.len() * 32);
    let mut chunks: Vec<(Vec<u8>, usize, String)> = Vec::with_capacity(ends.len());
    let mut start = 0;
    for &end in &ends {
        let data = lines[start..end].join("\n");
        let h = sha(data.as_bytes());
        manifest.extend_from_slice(&h);
        chunks.push((h, end - start, data));
        start = end;
    }
    let mut hasher = Sha256::new();
    hasher.update(&manifest);
    hasher.update(meta_json.as_bytes());
    let content_hash = hasher.finalize().to_vec();
    if skip_if_same {
        if let Some((last, last_hash)) = latest_in(conn, page_id)? {
            if last_hash == content_hash {
                conn.prepare_cached("UPDATE snapshots SET op_mark = ?2 WHERE id = ?1")?.execute(params![last.id, mark])?;
                return Ok(None);
            }
        }
    }
    {
        let mut ins = conn.prepare_cached("INSERT OR IGNORE INTO history_chunks(hash, n_blocks, data) VALUES (?1,?2,?3)")?;
        for (h, n, data) in &chunks {
            ins.execute(params![h, *n as i64, data.as_bytes()])?;
        }
    }
    conn.prepare_cached(
        "INSERT INTO snapshots(page_id, created_at, reason, label, pinned, n_blocks, meta, manifest, content_hash, op_mark)
         VALUES (?1,?2,?3,?4,0,?5,?6,?7,?8,?9)",
    )?
    .execute(params![page_id, now, reason.as_str(), label, blocks.len() as i64, meta_json, manifest, content_hash, mark])?;
    Ok(Some(conn.last_insert_rowid()))
}

/// A snapshot's meta on the first line and a block on each of the others.
pub(crate) fn content_in(conn: &Connection, id: i64) -> Result<Option<Vec<u8>>> {
    // Read whole first: what is damaged here is not passed on.
    let Some(s) = load_in(conn, id)? else { return Ok(None) };
    let mut out = meta_to_json(&s.meta);
    for b in &s.blocks {
        out.push('\n');
        out.push_str(&block_to_canonical_json(b));
    }
    Ok(Some(out.into_bytes()))
}

fn load_in(conn: &Connection, id: i64) -> Result<Option<PageSnapshot>> {
    let row: Option<(SnapshotInfo, String, Vec<u8>)> = conn
        .prepare_cached(&format!("SELECT {SNAP_COLS}, manifest FROM snapshots WHERE id = ?1"))?
        .query_row([id], |r| Ok((row_to_snapshot_info(r)?, r.get::<_, String>(7)?, r.get::<_, Vec<u8>>(10)?)))
        .optional()?;
    let Some((info, meta_json, manifest)) = row else { return Ok(None) };
    if manifest.len() % 32 != 0 {
        bail!("snapshot {id}: manifest is damaged");
    }
    let mut blocks = Vec::with_capacity(info.n_blocks);
    let mut st = conn.prepare_cached("SELECT data FROM history_chunks WHERE hash = ?1")?;
    for h in manifest.chunks_exact(32) {
        let data: Vec<u8> = st
            .query_row([h], |r| r.get(0))
            .optional()?
            .ok_or_else(|| anyhow!("snapshot {id}: a chunk is missing"))?;
        if sha(&data) != h {
            bail!("snapshot {id}: a chunk does not match its hash (history is damaged)");
        }
        let text = std::str::from_utf8(&data).map_err(|_| anyhow!("snapshot {id}: chunk is not UTF-8"))?;
        for line in text.split('\n').filter(|l| !l.is_empty()) {
            blocks.push(serde_json::from_str::<Block>(line)?);
        }
    }
    if blocks.len() != info.n_blocks {
        bail!("snapshot {id}: has {} blocks, expected {}", blocks.len(), info.n_blocks);
    }
    Ok(Some(PageSnapshot { info, meta: meta_from_json(&meta_json)?, blocks }))
}

/// Delete chunks no snapshot references. Returns (chunks, bytes).
fn sweep_chunks(conn: &Connection) -> Result<(usize, u64)> {
    let mut live: HashSet<Vec<u8>> = HashSet::new();
    {
        let mut st = conn.prepare("SELECT manifest FROM snapshots")?;
        let mut q = st.query([])?;
        while let Some(r) = q.next()? {
            let m: Vec<u8> = r.get(0)?;
            for h in m.chunks_exact(32) {
                live.insert(h.to_vec());
            }
        }
    }
    let mut doomed: Vec<(Vec<u8>, i64)> = Vec::new();
    {
        let mut st = conn.prepare("SELECT hash, length(data) FROM history_chunks")?;
        let mut q = st.query([])?;
        while let Some(r) = q.next()? {
            let h: Vec<u8> = r.get(0)?;
            if !live.contains(&h) {
                doomed.push((h, r.get(1)?));
            }
        }
    }
    let mut del = conn.prepare_cached("DELETE FROM history_chunks WHERE hash = ?1")?;
    let mut bytes = 0u64;
    for (h, n) in &doomed {
        del.execute([h])?;
        bytes += (*n).max(0) as u64;
    }
    Ok((doomed.len(), bytes))
}

/// Remove every snapshot row of a page (call `sweep_unreferenced_chunks` afterwards).
pub(crate) fn purge_page_history(conn: &Connection, page_id: &str) -> Result<usize> {
    let n = conn.execute("DELETE FROM snapshots WHERE page_id = ?1", [page_id])?;
    Ok(n)
}

pub(crate) fn sweep_unreferenced_chunks(conn: &Connection) -> Result<(usize, u64)> {
    sweep_chunks(conn)
}

// -------------------------------------------------------------------- API

impl Store {
    /// Snapshot the page now, with an optional label.
    pub fn create_snapshot(&mut self, page_id: &str, reason: SnapshotReason, label: Option<&str>) -> Result<SnapshotInfo> {
        self.require(Action::Edit)?;
        self.create_snapshot_at(page_id, reason, label, now_ms())
    }

    /// [`Store::create_snapshot`] with the caller's clock.
    pub fn create_snapshot_at(
        &mut self,
        page_id: &str,
        reason: SnapshotReason,
        label: Option<&str>,
        now_ms: i64,
    ) -> Result<SnapshotInfo> {
        self.require(Action::Edit)?;
        let actor = self.actor.clone();
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let info = create_in(&tx, &actor, page_id, reason, label, now_ms, false)?.expect("not skipped");
        crate::crdt::commit(tx, &mut self.crdt)?;
        Ok(info)
    }

    /// Take an automatic snapshot if [`auto_snapshot_due`] says so (the page has
    /// operations newer than its last snapshot and that snapshot is at least
    /// `interval` old) and the content differs from the last snapshot.
    pub fn maybe_auto_snapshot_at(&mut self, page_id: &str, now_ms: i64, interval: Duration) -> Result<Option<SnapshotInfo>> {
        self.require(Action::Edit)?;
        let actor = self.actor.clone();
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let last = latest_in(&tx, page_id)?.map(|(i, _)| i);
        let dirty = match &last {
            None => true,
            Some(l) => tx
                .prepare_cached("SELECT 1 FROM ops WHERE page_id = ?1 AND id > ?2 AND kind NOT LIKE 'history.%' LIMIT 1")?
                .exists(params![page_id, l.op_mark])?,
        };
        let interval_ms = interval.as_millis().min(i64::MAX as u128) as i64;
        if !auto_snapshot_due(last.as_ref().map(|l| l.created_at_ms), dirty, now_ms, interval_ms) {
            return Ok(None);
        }
        let info = create_in(&tx, &actor, page_id, SnapshotReason::Auto, None, now_ms, true)?;
        crate::crdt::commit(tx, &mut self.crdt)?;
        Ok(info)
    }

    /// [`Store::maybe_auto_snapshot_at`] with the current time.
    pub fn maybe_auto_snapshot(&mut self, page_id: &str, interval: Duration) -> Result<Option<SnapshotInfo>> {
        self.require(Action::Edit)?;
        self.maybe_auto_snapshot_at(page_id, now_ms(), interval)
    }

    /// A page's snapshots, newest first, with those of other devices that are only in the cloud.
    pub fn list_snapshots(&self, page_id: &str) -> Result<Vec<SnapshotInfo>> {
        let mut st = self.conn.prepare_cached(&format!(
            "SELECT {SNAP_COLS} FROM snapshots WHERE page_id = ?1 ORDER BY created_at DESC, id DESC"
        ))?;
        let mut v: Vec<SnapshotInfo> = st.query_map([page_id], row_to_snapshot_info)?.collect::<rusqlite::Result<_>>()?;
        let there = crate::history_share::only_there(&self.conn, page_id)?;
        if !there.is_empty() {
            v.extend(there);
            v.sort_by_key(|s| std::cmp::Reverse((s.created_at_ms, s.id)));
        }
        Ok(v)
    }

    pub fn snapshot_info(&self, id: i64) -> Result<Option<SnapshotInfo>> {
        snapshot_info_in(&self.conn, id)
    }

    /// Meta and blocks of a snapshot (every chunk is checked against its hash).
    pub fn load_snapshot(&self, id: i64) -> Result<Option<PageSnapshot>> {
        load_in(&self.conn, id)
    }

    pub fn set_snapshot_pinned(&mut self, id: i64, pinned: bool) -> Result<bool> {
        self.require(Action::Edit)?;
        Ok(self.conn.execute("UPDATE snapshots SET pinned = ?2 WHERE id = ?1", params![id, pinned as i64])? > 0)
    }

    pub fn set_snapshot_label(&mut self, id: i64, label: Option<&str>) -> Result<bool> {
        self.require(Action::Edit)?;
        Ok(self.conn.execute("UPDATE snapshots SET label = ?2 WHERE id = ?1", params![id, label])? > 0)
    }

    /// Delete one snapshot (and the chunks nothing else uses).
    pub fn delete_snapshot(&mut self, id: i64) -> Result<bool> {
        self.require(Action::DeleteForever)?;
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let n = tx.execute("DELETE FROM snapshots WHERE id = ?1", [id])?;
        if n > 0 {
            sweep_chunks(&tx)?;
        }
        crate::crdt::commit(tx, &mut self.crdt)?;
        Ok(n > 0)
    }

    /// Difference between two snapshots of a page, `a` (older) to `b` (newer).
    pub fn diff_snapshots(&self, a: i64, b: i64) -> Result<PageDiff> {
        let sa = load_in(&self.conn, a)?.ok_or_else(|| anyhow!("snapshot {a} not found"))?;
        let sb = load_in(&self.conn, b)?.ok_or_else(|| anyhow!("snapshot {b} not found"))?;
        Ok(PageDiff { meta_fields: diff_meta(&sa.meta, &sb.meta), changes: diff_blocks(&sa.blocks, &sb.blocks) })
    }

    /// Difference from a snapshot to the page as it is now.
    pub fn diff_snapshot_to_current(&self, id: i64) -> Result<PageDiff> {
        let s = load_in(&self.conn, id)?.ok_or_else(|| anyhow!("snapshot {id} not found"))?;
        let meta = current_meta(&self.conn, &s.info.page_id)?;
        let blocks = load_blocks_in(&self.conn, &s.info.page_id)?;
        Ok(PageDiff { meta_fields: diff_meta(&s.meta, &meta), changes: diff_blocks(&s.blocks, &blocks) })
    }

    /// Put the page back to a snapshot, in one transaction. The current state is
    /// recorded as a `BeforeRestore` snapshot first (returned in the report), so
    /// the restore is undone by restoring that one.
    ///
    /// Blocks present now and in the snapshot keep their row (so v1 ids, row
    /// handles and attachment references survive); blocks only in the snapshot
    /// are inserted with their old id (a fresh id if another page uses it now);
    /// blocks only present now are deleted. Order keys: blocks that already are in
    /// the right relative order keep theirs; the others get keys spread between
    /// their neighbours (`order::spread_between`), or the whole page is re-spread
    /// if that would make keys longer than `MAX_KEY_LEN`.
    pub fn restore_snapshot(&mut self, id: i64) -> Result<RestoreReport> {
        self.require(Action::Edit)?;
        self.restore_snapshot_at(id, now_ms())
    }

    pub fn restore_snapshot_at(&mut self, id: i64, now: i64) -> Result<RestoreReport> {
        self.require(Action::Edit)?;
        let r = self.restore_snapshot_inner(id, now);
        match &r {
            Ok(x) => folio_log::info("history: version restored", &[("version", id.into()), ("inserted", x.inserted.into()), ("updated", x.updated.into()), ("deleted", x.deleted.into())]),
            Err(e) => folio_log::warn("history: could not restore version", &[("version", id.into()), ("sqlite", crate::store::sqlite_code(e)), ("error", folio_log::err(e))]),
        }
        r
    }

    fn restore_snapshot_inner(&mut self, id: i64, now: i64) -> Result<RestoreReport> {
        let actor = self.actor.clone();
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let snap = load_in(&tx, id)?.ok_or_else(|| anyhow!("snapshot {id} not found"))?;
        let page = snap.info.page_id.clone();
        let before = create_in(&tx, &actor, &page, SnapshotReason::BeforeRestore, Some("before restore"), now, false)?
            .expect("not skipped");
        let mut rep = RestoreReport {
            before,
            inserted: 0,
            updated: 0,
            deleted: 0,
            rekeyed: 0,
            ids_remapped: 0,
            meta_changed: false,
        };

        struct Cur {
            seq: i64,
            ord: String,
            block: Block,
        }
        let mut cur: Vec<Cur> = Vec::new();
        {
            let mut st = tx.prepare(&format!("SELECT seq, ord, {BLOCK_COLS} FROM blocks WHERE page_id = ?1 ORDER BY ord"))?;
            let mut q = st.query([&page])?;
            while let Some(r) = q.next()? {
                // columns: seq, ord, then BLOCK_COLS shifted by two
                let checked: Option<i64> = r.get(6)?;
                cur.push(Cur {
                    seq: r.get(0)?,
                    ord: r.get(1)?,
                    block: Block {
                        id: r.get(2)?,
                        kind: r.get(3)?,
                        text: r.get(4)?,
                        depth: r.get::<_, i64>(5)?.max(0) as u32,
                        checked: checked.map(|c| c != 0),
                        extra: extra_from_sql(r.get(7)?)?,
                    },
                });
            }
        }
        let cur_by_id: HashMap<&str, usize> = cur.iter().enumerate().map(|(i, c)| (c.block.id.as_str(), i)).collect();

        // what the page should hold: (block, index into `cur` if the row is kept)
        let mut want: Vec<(Block, Option<usize>)> = Vec::with_capacity(snap.blocks.len());
        let mut used = vec![false; cur.len()];
        for b in &snap.blocks {
            match cur_by_id.get(b.id.as_str()) {
                Some(&i) => {
                    used[i] = true;
                    want.push((b.clone(), Some(i)));
                }
                None => {
                    let mut nb = b.clone();
                    if tx.prepare_cached("SELECT 1 FROM blocks WHERE id = ?1")?.exists([&nb.id])? {
                        nb.id = fresh_block_id(&page);
                        rep.ids_remapped += 1;
                    }
                    want.push((nb, None));
                }
            }
        }

        // 1. delete blocks that are not in the snapshot
        {
            let mut del = tx.prepare_cached("DELETE FROM blocks WHERE seq = ?1")?;
            for (i, c) in cur.iter().enumerate() {
                if !used[i] {
                    del.execute([c.seq])?;
                    rep.deleted += 1;
                }
            }
        }

        // 2. which kept rows can keep their key: a longest increasing run of current positions
        let kept: Vec<(usize, usize)> = want.iter().enumerate().filter_map(|(w, (_, c))| c.map(|c| (w, c))).collect();
        let positions: Vec<usize> = kept.iter().map(|k| k.1).collect();
        let anchor_ws: HashSet<usize> = lis(&positions).into_iter().map(|p| kept[p].0).collect();

        // 3. keys for everything else
        let plan_partial = || -> Option<Vec<Option<String>>> {
            let mut keys: Vec<Option<String>> = vec![None; want.len()];
            let mut lo: Option<&str> = None;
            let mut run: Vec<usize> = Vec::new();
            let flush = |run: &mut Vec<usize>, lo: Option<&str>, hi: Option<&str>, keys: &mut Vec<Option<String>>| -> Option<()> {
                if run.is_empty() {
                    return Some(());
                }
                let ks = order::spread_between(lo, hi, run.len()).ok()?;
                if ks.iter().any(|k| k.len() > MAX_KEY_LEN) {
                    return None;
                }
                for (w, k) in run.drain(..).zip(ks) {
                    keys[w] = Some(k);
                }
                Some(())
            };
            for (w, (_, c)) in want.iter().enumerate() {
                if anchor_ws.contains(&w) {
                    let k = cur[c.expect("anchor is kept")].ord.as_str();
                    flush(&mut run, lo, Some(k), &mut keys)?;
                    lo = Some(k);
                } else {
                    run.push(w);
                }
            }
            flush(&mut run, lo, None, &mut keys)?;
            Some(keys)
        };
        let (keys, full): (Vec<Option<String>>, bool) = match plan_partial() {
            Some(k) => (k, false),
            None => (order::spread(want.len()).into_iter().map(Some).collect(), true),
        };

        // 4. get the rows that change key out of the way, then write keys / fields
        {
            let mut tmp = tx.prepare_cached("UPDATE blocks SET ord = '~' || seq WHERE seq = ?1")?;
            for (w, (_, c)) in want.iter().enumerate() {
                if let Some(c) = c {
                    if full || !anchor_ws.contains(&w) {
                        tmp.execute([cur[*c].seq])?;
                    }
                }
            }
        }
        {
            let mut set_ord = tx.prepare_cached("UPDATE blocks SET ord = ?1 WHERE seq = ?2")?;
            let mut set_text = tx.prepare_cached("UPDATE blocks SET text = ?1 WHERE seq = ?2")?;
            let mut set_rest = tx.prepare_cached("UPDATE blocks SET kind = ?1, depth = ?2, checked = ?3, extra = ?4 WHERE seq = ?5")?;
            let mut ins = tx.prepare_cached(
                "INSERT INTO blocks(id, page_id, ord, kind, text, depth, checked, extra) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            )?;
            for (w, (b, c)) in want.iter().enumerate() {
                match c {
                    Some(ci) => {
                        let old = &cur[*ci];
                        let mut changed = false;
                        if old.block.text != b.text {
                            set_text.execute(params![b.text, old.seq])?;
                            changed = true;
                        }
                        if old.block.kind != b.kind
                            || old.block.depth != b.depth
                            || old.block.checked != b.checked
                            || old.block.extra != b.extra
                        {
                            set_rest.execute(params![b.kind, b.depth as i64, b.checked.map(i64::from), extra_to_sql(&b.extra), old.seq])?;
                            changed = true;
                        }
                        if changed {
                            rep.updated += 1;
                        }
                        if full || !anchor_ws.contains(&w) {
                            set_ord.execute(params![keys[w].as_ref().expect("key planned"), old.seq])?;
                            rep.rekeyed += 1;
                        }
                    }
                    None => {
                        ins.execute(params![
                            b.id,
                            page,
                            keys[w].as_ref().expect("key planned"),
                            b.kind,
                            b.text,
                            b.depth as i64,
                            b.checked.map(i64::from),
                            extra_to_sql(&b.extra)
                        ])?;
                        rep.inserted += 1;
                    }
                }
            }
        }

        // 5. page meta (the title trigger keeps the FTS index in step)
        let now_meta = current_meta(&tx, &page)?;
        if now_meta.title != snap.meta.title {
            tx.execute("UPDATE pages SET title = ?1 WHERE id = ?2", params![snap.meta.title, page])?;
            rep.meta_changed = true;
        }
        if now_meta.emoji != snap.meta.emoji || now_meta.extra != snap.meta.extra {
            tx.execute(
                "UPDATE pages SET emoji = ?1, extra = ?2 WHERE id = ?3",
                params![snap.meta.emoji, serde_json::to_string(&snap.meta.extra)?, page],
            )?;
            rep.meta_changed = true;
        }
        log_op(
            &tx,
            &actor,
            Some(&page),
            None,
            "history.restore",
            Some(
                &serde_json::json!({
                    "snapshot": id, "before": rep.before.id, "inserted": rep.inserted, "updated": rep.updated,
                    "deleted": rep.deleted, "rekeyed": rep.rekeyed
                })
                .to_string(),
            ),
        )?;
        crate::links::process_dirty(&tx)?;
        crate::crdt::commit(tx, &mut self.crdt)?;
        Ok(rep)
    }

    /// [`Store::prune_snapshots_at`] with the current time.
    pub fn prune_snapshots(&mut self, page_id: Option<&str>, retention: &Retention) -> Result<PruneReport> {
        self.require(Action::DeleteForever)?;
        self.prune_snapshots_at(page_id, now_ms(), retention)
    }

    /// Apply [`plan_prune`] to one page (or every page with `None`), then drop
    /// the chunks nothing references. One transaction.
    pub fn prune_snapshots_at(&mut self, page_id: Option<&str>, now_ms: i64, retention: &Retention) -> Result<PruneReport> {
        self.require(Action::DeleteForever)?;
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let pages: Vec<String> = match page_id {
            Some(p) => vec![p.to_string()],
            None => {
                let mut st = tx.prepare("SELECT DISTINCT page_id FROM snapshots")?;
                st.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
            }
        };
        let mut rep = PruneReport::default();
        for p in &pages {
            // Those fetched from other devices apart: they take no place from the ones taken here.
            for cond in ["origin IS NULL", "origin IS NOT NULL"] {
                let items: Vec<PruneItem> = {
                    let mut st = tx.prepare_cached(&format!("SELECT id, created_at, pinned FROM snapshots WHERE page_id = ?1 AND {cond}"))?;
                    st.query_map([p], |r| Ok(PruneItem { id: r.get(0)?, ts_ms: r.get(1)?, pinned: r.get::<_, i64>(2)? != 0 }))?
                        .collect::<rusqlite::Result<_>>()?
                };
                // What only got too old stays in the cloud for as long as its plan says.
                let cut = now_ms.saturating_sub(retention.max_age_ms);
                for id in plan_prune(&items, now_ms, retention) {
                    tx.prepare_cached("UPDATE snapshots SET sent = 0 WHERE id = ?1 AND created_at <= ?2")?.execute(params![id, cut])?;
                    tx.execute("DELETE FROM snapshots WHERE id = ?1", [id])?;
                    rep.snapshots_deleted += 1;
                }
            }
        }
        if rep.snapshots_deleted > 0 {
            let (n, b) = sweep_chunks(&tx)?;
            rep.chunks_deleted = n;
            rep.bytes_freed = b;
        }
        crate::crdt::commit(tx, &mut self.crdt)?;
        Ok(rep)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn it(id: i64, ts: i64) -> PruneItem {
        PruneItem { id, ts_ms: ts, pinned: false }
    }

    #[test]
    fn auto_policy_is_pure() {
        let m = 60_000;
        assert!(auto_snapshot_due(None, true, 0, 10 * m));
        assert!(!auto_snapshot_due(None, false, 0, 10 * m)); // nothing edited
        assert!(!auto_snapshot_due(Some(0), true, 9 * m, 10 * m));
        assert!(auto_snapshot_due(Some(0), true, 10 * m, 10 * m));
        assert!(!auto_snapshot_due(Some(0), false, 99 * m, 10 * m));
        assert!(!auto_snapshot_due(Some(100 * m), true, 50 * m, 10 * m)); // clock went back
    }

    #[test]
    fn retention_plan() {
        let now = 1_000 * DAY_MS;
        let r = Retention { keep_all_ms: DAY_MS, max_age_ms: 30 * DAY_MS, max_count: 100 };
        let h = 3_600_000;
        let items = vec![
            it(1, now - 40 * DAY_MS),             // too old: deleted
            it(2, now - 10 * DAY_MS - 5 * h),     // day D-11 (older of two): deleted
            it(3, now - 10 * DAY_MS - 2 * h),     // same UTC day: newest of the day stays
            it(4, now - 5 * DAY_MS),              // alone in its day: kept
            it(5, now - 2 * h),                   // < 24 h: kept
            it(6, now - 3 * h),                   // < 24 h: kept (all kept)
            PruneItem { id: 7, ts_ms: now - 90 * DAY_MS, pinned: true }, // pinned: kept
        ];
        // items 2 and 3 are in the same day only if the day boundary agrees; make it explicit
        let day = |i: usize| items[i].ts_ms.div_euclid(DAY_MS);
        let expect_del_2 = day(1) == day(2);
        let mut want = vec![1];
        if expect_del_2 {
            want.push(2);
        }
        assert_eq!(plan_prune(&items, now, &r), want);

        // count cap removes the oldest unpinned, keeps pinned and newest
        let r2 = Retention { keep_all_ms: 100 * DAY_MS, max_age_ms: 200 * DAY_MS, max_count: 2 };
        let items2: Vec<PruneItem> = (0..6).map(|i| it(i, now - i * DAY_MS)).collect();
        assert_eq!(plan_prune(&items2, now, &r2), vec![2, 3, 4, 5]);
        // max_count = 0 still keeps the newest
        let r3 = Retention { max_count: 0, ..r2.clone() };
        assert_eq!(plan_prune(&items2, now, &r3), vec![1, 2, 3, 4, 5]);
        // the newest is kept even when it is older than max_age
        assert!(plan_prune(&[it(1, 0)], now, &r).is_empty());
        assert!(plan_prune(&[], now, &r).is_empty());
    }

    #[test]
    fn lis_and_diff() {
        assert_eq!(lis(&[3, 1, 2, 5, 4, 6]).len(), 4);
        assert!(lis(&[]).is_empty());
        let b = |id: &str, t: &str| -> Block {
            serde_json::from_value(serde_json::json!({"id": id, "type": "paragraph", "text": t})).unwrap()
        };
        let old = vec![b("a", "1"), b("b", "2"), b("c", "3"), b("d", "4")];
        let new = vec![b("a", "1"), b("c", "3"), b("d", "four"), b("b", "2"), b("e", "5")];
        let d = diff_blocks(&old, &new);
        assert!(d.iter().any(|c| matches!(c, BlockChange::Added { index: 4, block } if block.id == "e")));
        assert!(d.iter().any(|c| matches!(c, BlockChange::Changed { id, fields, .. } if id == "d" && fields == &["text"])));
        let moved: Vec<&str> = d.iter().filter_map(|c| if let BlockChange::Moved { id, .. } = c { Some(id.as_str()) } else { None }).collect();
        assert_eq!(moved, ["b"]);
        assert!(!d.iter().any(|c| matches!(c, BlockChange::Removed { .. })));
        assert!(diff_blocks(&old, &old).is_empty());
    }

    #[test]
    fn chunking_is_content_defined() {
        let lines: Vec<String> = (0..5000).map(|i| format!("{{\"id\":\"b{i}\",\"text\":\"line {i}\"}}")).collect();
        let ends = chunk_ends(&lines);
        assert_eq!(*ends.last().unwrap(), 5000);
        assert!(ends.len() > 30 && ends.len() < 400, "{}", ends.len());
        // inserting one line near the start leaves later chunks identical
        let mut l2 = lines.clone();
        l2.insert(10, "{\"id\":\"new\"}".into());
        let tail = |l: &[String], e: &[usize]| -> Vec<String> {
            let mut s = 0;
            let mut v = Vec::new();
            for &x in e {
                v.push(l[s..x].join("\n"));
                s = x;
            }
            v
        };
        let (a, b) = (tail(&lines, &ends), tail(&l2, &chunk_ends(&l2)));
        let same = a.iter().filter(|c| b.contains(c)).count();
        assert!(same + 3 >= a.len(), "{same} of {} chunks reused", a.len());
        assert!(chunk_ends(&[]).is_empty());
    }
}
