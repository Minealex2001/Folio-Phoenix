//! `Store`: one SQLite file per notebook, one writer connection.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, anyhow, bail};
use folio_core::{Block, PageMeta, PageTreeEntry, block_to_canonical_json};
use rusqlite::{Connection, OpenFlags, OptionalExtension, Transaction, TransactionBehavior, params};
use serde_json::{Map, Value};

use crate::order::{self, MAX_KEY_LEN};
use crate::schema;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Synchronous {
    Off,
    /// WAL: fsync only at checkpoints. A power cut may lose the last commits
    /// but never corrupts the file.
    Normal,
    /// WAL: fsync the log on every commit (durable).
    Full,
}

impl Synchronous {
    fn sql(self) -> &'static str {
        match self {
            Synchronous::Off => "OFF",
            Synchronous::Normal => "NORMAL",
            Synchronous::Full => "FULL",
        }
    }
}

#[derive(Clone, Debug)]
pub struct StoreOptions {
    pub synchronous: Synchronous,
    /// Written into every `ops` row.
    pub actor: String,
    /// SQLite page cache, KiB.
    pub cache_kib: i64,
}

impl Default for StoreOptions {
    fn default() -> Self {
        Self { synchronous: Synchronous::Normal, actor: "local".into(), cache_kib: 32 * 1024 }
    }
}

pub struct Store {
    pub(crate) conn: Connection,
    pub(crate) path: PathBuf,
    pub(crate) actor: String,
    /// Number of whole-page key renumberings performed by this handle.
    pub rebalances: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inserted {
    /// The page's keys had to be renumbered (key exceeded `MAX_KEY_LEN`).
    pub rebalanced: bool,
}

/// Columns of a block to change (`None` = leave as is). `checked: Some(None)`
/// clears the flag.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BlockPatch {
    pub text: Option<String>,
    pub kind: Option<String>,
    pub depth: Option<u32>,
    pub checked: Option<Option<bool>>,
    pub extra: Option<Map<String, Value>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpRecord {
    pub id: i64,
    pub ts_ms: i64,
    pub actor: String,
    pub page_id: Option<String>,
    pub block_id: Option<String>,
    pub kind: String,
    pub payload: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Counts {
    pub pages: i64,
    pub blocks: i64,
    pub ops: i64,
}

pub(crate) fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// `DateTime.toUtc().toIso8601String()` as Dart prints it (ms precision).
pub(crate) fn iso8601_now() -> String {
    let d = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let secs = d.as_secs() as i64;
    let ms = d.subsec_millis();
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{ms:03}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

pub(crate) fn log_op(
    conn: &Connection,
    actor: &str,
    page: Option<&str>,
    block: Option<&str>,
    kind: &str,
    payload: Option<&str>,
) -> Result<()> {
    conn.prepare_cached(
        "INSERT INTO ops(ts, actor, page_id, block_id, kind, payload) VALUES (?1,?2,?3,?4,?5,?6)",
    )?
    .execute(params![now_ms(), actor, page, block, kind, payload])?;
    Ok(())
}

pub(crate) fn extra_to_sql(m: &Map<String, Value>) -> Option<String> {
    (!m.is_empty()).then(|| serde_json::to_string(m).expect("map serializes"))
}

fn extra_from_sql(s: Option<String>) -> Result<Map<String, Value>> {
    match s {
        None => Ok(Map::new()),
        Some(s) => match serde_json::from_str::<Value>(&s)? {
            Value::Object(m) => Ok(m),
            _ => bail!("extra column is not a JSON object"),
        },
    }
}

fn row_to_block(r: &rusqlite::Row) -> Result<Block> {
    let checked: Option<i64> = r.get(4)?;
    Ok(Block {
        id: r.get(0)?,
        kind: r.get(1)?,
        text: r.get(2)?,
        depth: r.get::<_, i64>(3)?.max(0) as u32,
        checked: checked.map(|c| c != 0),
        extra: extra_from_sql(r.get(5)?)?,
    })
}

const BLOCK_COLS: &str = "id, kind, text, depth, checked, extra";

impl Store {
    // ------------------------------------------------------------ open/create

    pub fn create(path: impl AsRef<Path>, opts: StoreOptions) -> Result<Self> {
        let path = path.as_ref();
        if path.exists() {
            bail!("{} already exists", path.display());
        }
        Self::open_inner(path, opts, true)
    }

    pub fn open(path: impl AsRef<Path>, opts: StoreOptions) -> Result<Self> {
        let path = path.as_ref();
        if !path.is_file() {
            bail!("{} does not exist", path.display());
        }
        Self::open_inner(path, opts, false)
    }

    pub fn open_or_create(path: impl AsRef<Path>, opts: StoreOptions) -> Result<Self> {
        Self::open_inner(path.as_ref(), opts, true)
    }

    fn open_inner(path: &Path, opts: StoreOptions, create: bool) -> Result<Self> {
        let mut flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        if create {
            flags |= OpenFlags::SQLITE_OPEN_CREATE;
        }
        let mut conn = Connection::open_with_flags(path, flags)
            .with_context(|| format!("opening {}", path.display()))?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        let mode: String = conn.pragma_update_and_check(None, "journal_mode", "WAL", |r| r.get(0))?;
        if !mode.eq_ignore_ascii_case("wal") {
            bail!("could not enable WAL (got {mode})");
        }
        conn.pragma_update(None, "synchronous", opts.synchronous.sql())?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.pragma_update(None, "temp_store", "MEMORY")?;
        conn.pragma_update(None, "cache_size", -opts.cache_kib)?;
        conn.pragma_update(None, "wal_autocheckpoint", 1000)?;
        schema::migrate(&mut conn)?;
        Ok(Self { conn, path: path.to_path_buf(), actor: opts.actor, rebalances: 0 })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn set_synchronous(&self, s: Synchronous) -> Result<()> {
        self.conn.pragma_update(None, "synchronous", s.sql())?;
        Ok(())
    }

    pub fn set_actor(&mut self, actor: impl Into<String>) {
        self.actor = actor.into();
    }

    /// Fold the WAL into the main file and truncate it.
    pub fn checkpoint(&self) -> Result<()> {
        self.conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
        Ok(())
    }

    /// Bytes of (main file, -wal, -shm).
    pub fn file_sizes(&self) -> (u64, u64, u64) {
        file_sizes(&self.path)
    }

    pub fn sqlite_version(&self) -> Result<String> {
        Ok(self.conn.query_row("SELECT sqlite_version()", [], |r| r.get(0))?)
    }

    pub fn has_fts5(&self) -> Result<bool> {
        let n: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM pragma_compile_options WHERE compile_options = 'ENABLE_FTS5'",
            [],
            |r| r.get(0),
        )?;
        Ok(n > 0)
    }

    pub fn schema_version(&self) -> Result<i64> {
        Ok(self.conn.query_row("SELECT MAX(version) FROM schema_version", [], |r| r.get(0))?)
    }

    pub fn counts(&self) -> Result<Counts> {
        let c = |t: &str| -> rusqlite::Result<i64> {
            self.conn.query_row(&format!("SELECT COUNT(*) FROM {t}"), [], |r| r.get(0))
        };
        Ok(Counts { pages: c("pages")?, blocks: c("blocks")?, ops: c("ops")? })
    }

    /// On-disk bytes used by the named tables/indexes (via `dbstat`), if available.
    pub fn object_bytes(&self, names: &[&str]) -> Option<i64> {
        let mut total = 0;
        for n in names {
            let v: Option<i64> = self
                .conn
                .query_row("SELECT SUM(pgsize) FROM dbstat WHERE name = ?1", [n], |r| r.get(0))
                .ok()?;
            total += v.unwrap_or(0);
        }
        Some(total)
    }

    /// Cross-checks: SQLite integrity, FTS indexes against their content
    /// tables, orphan blocks, duplicate order keys. Returns problems found.
    pub fn check_consistency(&self) -> Result<Vec<String>> {
        let mut bad = Vec::new();
        let ic: String = self.conn.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
        if ic != "ok" {
            bad.push(format!("integrity_check: {ic}"));
        }
        for t in ["blocks_fts", "pages_fts"] {
            let r = self
                .conn
                .execute(&format!("INSERT INTO {t}({t}, rank) VALUES('integrity-check', 1)"), []);
            if let Err(e) = r {
                bad.push(format!("{t} integrity-check: {e}"));
            }
        }
        let orphans: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM blocks b LEFT JOIN pages p ON p.id = b.page_id WHERE p.id IS NULL",
            [],
            |r| r.get(0),
        )?;
        if orphans > 0 {
            bad.push(format!("{orphans} orphan blocks"));
        }
        let fk: i64 =
            self.conn.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| r.get(0))?;
        if fk > 0 {
            bad.push(format!("{fk} foreign key violations"));
        }
        Ok(bad)
    }

    /// Run `f` inside one IMMEDIATE transaction; commit on Ok, roll back on Err.
    /// (Used by tests to inject failures halfway through a change.)
    #[doc(hidden)]
    pub fn run_in_tx<T>(&mut self, f: impl FnOnce(&Transaction) -> Result<T>) -> Result<T> {
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let v = f(&tx)?;
        tx.commit()?;
        Ok(v)
    }

    // ------------------------------------------------------------------ pages

    /// Non-trashed pages, depth-first in sibling order; same semantics as
    /// `folio_core::Vault::page_tree` (parent = `parent_id` if it is a live
    /// page, else root; cycle members appended by id).
    pub fn page_tree(&self) -> Result<Vec<PageTreeEntry>> {
        struct Row {
            meta: Option<PageMeta>, // None = trashed
            parent: Option<String>,
        }
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, parent_id, title, emoji, trashed_at, extra FROM pages ORDER BY sort_key, id",
        )?;
        let mut rows: Vec<Row> = Vec::new();
        let mut index: HashMap<String, usize> = HashMap::new();
        let mut q = stmt.query([])?;
        while let Some(r) = q.next()? {
            let id: String = r.get(0)?;
            let parent: Option<String> = r.get(1)?;
            let trashed: Option<String> = r.get(4)?;
            let meta = if trashed.is_none() {
                Some(PageMeta {
                    id: id.clone(),
                    title: r.get(2)?,
                    emoji: r.get(3)?,
                    parent_id: parent.clone(),
                    trashed_at: None,
                    extra: extra_from_sql(r.get(5)?)?,
                })
            } else {
                None
            };
            index.insert(id, rows.len());
            rows.push(Row { meta, parent });
        }
        let ids: Vec<&str> = {
            let mut v = vec![""; rows.len()];
            for (id, &i) in &index {
                v[i] = id.as_str();
            }
            v
        };
        let live = |i: usize| rows[i].meta.is_some();
        let mut children: Vec<Vec<usize>> = vec![Vec::new(); rows.len()];
        let mut roots: Vec<usize> = Vec::new();
        for i in 0..rows.len() {
            if !live(i) {
                continue;
            }
            let parent = rows[i].parent.as_deref().filter(|p| !p.is_empty() && *p != ids[i]);
            match parent.and_then(|p| index.get(p).copied()).filter(|&pi| live(pi)) {
                Some(pi) => children[pi].push(i),
                None => roots.push(i),
            }
        }
        let mut out: Vec<(usize, u32)> = Vec::with_capacity(rows.len());
        let mut visited = vec![false; rows.len()];
        let walk = |roots: &[usize], out: &mut Vec<(usize, u32)>, visited: &mut Vec<bool>| {
            let mut stack: Vec<(usize, u32)> = roots.iter().rev().map(|&c| (c, 0)).collect();
            while let Some((i, d)) = stack.pop() {
                if std::mem::replace(&mut visited[i], true) {
                    continue;
                }
                out.push((i, d));
                for &k in children[i].iter().rev() {
                    stack.push((k, d + 1));
                }
            }
        };
        walk(&roots, &mut out, &mut visited);
        let mut rest: Vec<usize> = (0..rows.len()).filter(|&i| live(i) && !visited[i]).collect();
        rest.sort_unstable_by(|&a, &b| ids[a].cmp(ids[b]));
        for i in rest {
            if !visited[i] {
                walk(&[i], &mut out, &mut visited);
            }
        }
        Ok(out
            .into_iter()
            .map(|(i, depth)| PageTreeEntry { meta: rows[i].meta.clone().expect("live"), depth })
            .collect())
    }

    /// Create a page like folio-core's `create_page`: UUID id, one empty
    /// paragraph `<id>_b0`, appended last.
    pub fn create_page(&mut self, parent: Option<&str>, title: &str) -> Result<PageMeta> {
        let actor = self.actor.clone();
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if let Some(p) = parent {
            let n: i64 = tx.query_row("SELECT COUNT(*) FROM pages WHERE id = ?1", [p], |r| r.get(0))?;
            if n == 0 {
                bail!("parent page does not exist");
            }
        }
        let id = uuid::Uuid::new_v4().to_string();
        let last: Option<String> = tx.query_row("SELECT MAX(sort_key) FROM pages", [], |r| r.get(0))?;
        let key = order::key_between(last.as_deref(), None)?;
        tx.prepare_cached(
            "INSERT INTO pages(id, parent_id, sort_key, title, emoji, trashed_at, extra)
             VALUES (?1, ?2, ?3, ?4, NULL, NULL, '{}')",
        )?
        .execute(params![id, parent, key, title])?;
        tx.prepare_cached(
            "INSERT INTO blocks(id, page_id, ord, kind, text, depth, checked, extra)
             VALUES (?1, ?2, ?3, 'paragraph', '', 0, NULL, NULL)",
        )?
        .execute(params![format!("{id}_b0"), id, order::spread(1).remove(0)])?;
        log_op(&tx, &actor, Some(&id), None, "page.create", Some(&serde_json::json!({"title": title, "parent": parent}).to_string()))?;
        tx.commit()?;
        Ok(PageMeta {
            id,
            title: title.to_string(),
            emoji: None,
            parent_id: parent.map(String::from),
            trashed_at: None,
            extra: Map::new(),
        })
    }

    /// Trash a page and its live subtree (same `trashedAt` for all). Returns
    /// the ids trashed, the requested page first.
    pub fn trash_page(&mut self, page_id: &str) -> Result<Vec<String>> {
        let actor = self.actor.clone();
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let state: Option<Option<String>> = tx
            .query_row("SELECT trashed_at FROM pages WHERE id = ?1", [page_id], |r| r.get(0))
            .optional()?;
        match state {
            None => bail!("page does not exist"),
            Some(Some(_)) => bail!("page is already in the trash"),
            Some(None) => {}
        }
        let mut ids: Vec<String> = {
            let mut st = tx.prepare(
                "WITH RECURSIVE sub(id) AS (
                   SELECT ?1
                   UNION
                   SELECT p.id FROM pages p JOIN sub ON p.parent_id = sub.id WHERE p.trashed_at IS NULL)
                 SELECT id FROM sub",
            )?;
            st.query_map([page_id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
        };
        if let Some(pos) = ids.iter().position(|i| i == page_id) {
            ids.swap(0, pos);
        }
        let stamp = Value::String(iso8601_now()).to_string();
        for id in &ids {
            tx.prepare_cached("UPDATE pages SET trashed_at = ?1 WHERE id = ?2")?.execute(params![stamp, id])?;
            log_op(&tx, &actor, Some(id), None, "page.trash", Some(&stamp))?;
        }
        tx.commit()?;
        Ok(ids)
    }

    // ----------------------------------------------------------------- blocks

    /// A page's blocks in order.
    pub fn load_blocks(&self, page_id: &str) -> Result<Vec<Block>> {
        let mut st = self.conn.prepare_cached(&format!(
            "SELECT {BLOCK_COLS} FROM blocks WHERE page_id = ?1 ORDER BY ord"
        ))?;
        let mut q = st.query([page_id])?;
        let mut out = Vec::new();
        while let Some(r) = q.next()? {
            out.push(row_to_block(r)?);
        }
        Ok(out)
    }

    /// Order keys of a page, in order (diagnostics / tests).
    pub fn block_keys(&self, page_id: &str) -> Result<Vec<String>> {
        let mut st = self.conn.prepare_cached("SELECT ord FROM blocks WHERE page_id = ?1 ORDER BY ord")?;
        let v = st.query_map([page_id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// The page with the most blocks: (page id, block count).
    pub fn largest_page(&self) -> Result<Option<(String, i64)>> {
        Ok(self
            .conn
            .query_row(
                "SELECT page_id, COUNT(*) c FROM blocks GROUP BY page_id ORDER BY c DESC, page_id LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?)
    }

    /// Replace one block's text. One-row transaction: row + FTS (trigger) + op.
    /// Returns false if the block does not exist.
    pub fn update_block_text(&mut self, page_id: &str, block_id: &str, text: &str) -> Result<bool> {
        let actor = self.actor.clone();
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let n = tx
            .prepare_cached("UPDATE blocks SET text = ?1 WHERE page_id = ?2 AND id = ?3")?
            .execute(params![text, page_id, block_id])?;
        if n == 0 {
            return Ok(false);
        }
        log_op(&tx, &actor, Some(page_id), Some(block_id), "block.text", Some(&serde_json::json!({ "text": text }).to_string()))?;
        tx.commit()?;
        Ok(true)
    }

    /// Change only the columns set in `patch` of one block (`text`, `kind`,
    /// `depth`, `checked`, `extra`). One-row transaction. The FTS trigger only
    /// fires when `text` is part of the patch. Returns false if the block does
    /// not exist (or the patch is empty).
    pub fn update_block_fields(&mut self, page_id: &str, block_id: &str, patch: &BlockPatch) -> Result<bool> {
        use rusqlite::types::Value as Sql;
        let mut sets: Vec<&str> = Vec::new();
        let mut vals: Vec<Sql> = Vec::new();
        if let Some(t) = &patch.text {
            sets.push("text = ?");
            vals.push(Sql::Text(t.clone()));
        }
        if let Some(k) = &patch.kind {
            sets.push("kind = ?");
            vals.push(Sql::Text(k.clone()));
        }
        if let Some(d) = patch.depth {
            sets.push("depth = ?");
            vals.push(Sql::Integer(d as i64));
        }
        if let Some(c) = patch.checked {
            sets.push("checked = ?");
            vals.push(c.map_or(Sql::Null, |b| Sql::Integer(i64::from(b))));
        }
        if let Some(e) = &patch.extra {
            sets.push("extra = ?");
            vals.push(extra_to_sql(e).map_or(Sql::Null, Sql::Text));
        }
        if sets.is_empty() {
            return Ok(false);
        }
        let actor = self.actor.clone();
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let sql = format!(
            "UPDATE blocks SET {} WHERE seq = (SELECT seq FROM blocks WHERE page_id = ? AND id = ? ORDER BY ord LIMIT 1)",
            sets.join(", ")
        );
        vals.push(Sql::Text(page_id.to_string()));
        vals.push(Sql::Text(block_id.to_string()));
        let n = tx.prepare_cached(&sql)?.execute(rusqlite::params_from_iter(vals))?;
        if n == 0 {
            return Ok(false);
        }
        let payload = serde_json::json!({
            "text": patch.text, "kind": patch.kind, "depth": patch.depth,
            "checked": patch.checked, "extra": patch.extra,
        })
        .to_string();
        log_op(&tx, &actor, Some(page_id), Some(block_id), "block.update", Some(&payload))?;
        tx.commit()?;
        Ok(true)
    }

    /// Change a page's title (the FTS trigger keeps the title index in sync).
    pub fn rename_page(&mut self, page_id: &str, title: &str) -> Result<bool> {
        let actor = self.actor.clone();
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let n = tx
            .prepare_cached("UPDATE pages SET title = ?1 WHERE id = ?2")?
            .execute(params![title, page_id])?;
        if n == 0 {
            return Ok(false);
        }
        log_op(&tx, &actor, Some(page_id), None, "page.rename", Some(&serde_json::json!({ "title": title }).to_string()))?;
        tx.commit()?;
        Ok(true)
    }

    /// Give every block of the page with an empty id, or an id that repeats an
    /// earlier block's, a fresh unique id (v1 data may contain such blocks, and
    /// every id-addressed edit needs unambiguous ids). Returns how many changed.
    pub fn repair_block_ids(&mut self, page_id: &str) -> Result<usize> {
        let actor = self.actor.clone();
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let rows: Vec<(i64, String)> = {
            let mut st = tx.prepare_cached("SELECT seq, id FROM blocks WHERE page_id = ?1 ORDER BY ord")?;
            st.query_map([page_id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
        };
        let mut seen = std::collections::HashSet::with_capacity(rows.len());
        let mut fixed = 0usize;
        for (seq, id) in rows {
            if id.is_empty() || !seen.insert(id) {
                let new_id = format!("{page_id}_{}", uuid::Uuid::new_v4());
                tx.prepare_cached("UPDATE blocks SET id = ?1 WHERE seq = ?2")?.execute(params![new_id, seq])?;
                seen.insert(new_id);
                fixed += 1;
            }
        }
        if fixed > 0 {
            log_op(&tx, &actor, Some(page_id), None, "page.repair_ids", Some(&serde_json::json!({ "blocks": fixed }).to_string()))?;
            tx.commit()?;
        }
        Ok(fixed)
    }

    /// Small key/value area (`kv` table).
    pub fn kv_get(&self, key: &str) -> Result<Option<Vec<u8>>> {
        Ok(self
            .conn
            .query_row("SELECT value FROM kv WHERE key = ?1", [key], |r| r.get::<_, Vec<u8>>(0))
            .optional()?)
    }

    pub fn kv_set(&mut self, key: &str, value: &[u8]) -> Result<()> {
        self.conn.execute("INSERT OR REPLACE INTO kv(key, value) VALUES (?1, ?2)", params![key, value])?;
        Ok(())
    }

    /// Insert `block` between `prev` and `next` (block ids). `prev = None`: directly
    /// before `next`; `next = None`: directly after `prev`; both `None`: at the end.
    pub fn insert_block_between(
        &mut self,
        page_id: &str,
        prev: Option<&str>,
        next: Option<&str>,
        block: &Block,
    ) -> Result<Inserted> {
        let actor = self.actor.clone();
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (lo, hi) = neighbors(&tx, page_id, prev, next, None)?;
        let key = order::key_between(lo.as_deref(), hi.as_deref())?;
        let id = if block.id.is_empty() {
            format!("{page_id}_b{}", uuid::Uuid::new_v4().simple())
        } else {
            block.id.clone()
        };
        tx.prepare_cached(
            "INSERT INTO blocks(id, page_id, ord, kind, text, depth, checked, extra)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
        )?
        .execute(params![
            id,
            page_id,
            key,
            block.kind,
            block.text,
            block.depth as i64,
            block.checked.map(i64::from),
            extra_to_sql(&block.extra)
        ])?;
        log_op(&tx, &actor, Some(page_id), Some(&id), "block.insert", Some(&block_to_canonical_json(block)))?;
        let rebalanced = key.len() > MAX_KEY_LEN;
        if rebalanced {
            rebalance_page(&tx, &actor, page_id)?;
        }
        tx.commit()?;
        self.rebalances += u64::from(rebalanced);
        Ok(Inserted { rebalanced })
    }

    pub fn delete_block(&mut self, page_id: &str, block_id: &str) -> Result<bool> {
        let actor = self.actor.clone();
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let old: Option<Block> = {
            let mut st = tx.prepare_cached(&format!(
                "SELECT {BLOCK_COLS} FROM blocks WHERE page_id = ?1 AND id = ?2 ORDER BY ord LIMIT 1"
            ))?;
            let mut q = st.query(params![page_id, block_id])?;
            match q.next()? {
                Some(r) => Some(row_to_block(r)?),
                None => None,
            }
        };
        let Some(old) = old else { return Ok(false) };
        tx.prepare_cached("DELETE FROM blocks WHERE page_id = ?1 AND id = ?2")?
            .execute(params![page_id, block_id])?;
        // the payload keeps the deleted block, so history can restore it
        log_op(&tx, &actor, Some(page_id), Some(block_id), "block.delete", Some(&block_to_canonical_json(&old)))?;
        tx.commit()?;
        Ok(true)
    }

    /// Move a block between `prev` and `next` (same conventions as `insert_block_between`).
    pub fn move_block(
        &mut self,
        page_id: &str,
        block_id: &str,
        prev: Option<&str>,
        next: Option<&str>,
    ) -> Result<Inserted> {
        let actor = self.actor.clone();
        if prev == Some(block_id) || next == Some(block_id) {
            bail!("cannot move a block relative to itself");
        }
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (seq, _) = block_ord(&tx, page_id, block_id)?;
        let (lo, hi) = neighbors(&tx, page_id, prev, next, Some(seq))?;
        let key = order::key_between(lo.as_deref(), hi.as_deref())?;
        tx.prepare_cached("UPDATE blocks SET ord = ?1 WHERE seq = ?2")?.execute(params![key, seq])?;
        log_op(&tx, &actor, Some(page_id), Some(block_id), "block.move", Some(&serde_json::json!({"after": prev, "before": next}).to_string()))?;
        let rebalanced = key.len() > MAX_KEY_LEN;
        if rebalanced {
            rebalance_page(&tx, &actor, page_id)?;
        }
        tx.commit()?;
        self.rebalances += u64::from(rebalanced);
        Ok(Inserted { rebalanced })
    }

    // ---------------------------------------------------------------- history

    /// Operations touching a page, newest first.
    pub fn page_history(&self, page_id: &str, limit: usize) -> Result<Vec<OpRecord>> {
        let mut st = self.conn.prepare_cached(
            "SELECT id, ts, actor, page_id, block_id, kind, payload FROM ops
             WHERE page_id = ?1 ORDER BY id DESC LIMIT ?2",
        )?;
        let v = st
            .query_map(params![page_id, limit as i64], |r| {
                Ok(OpRecord {
                    id: r.get(0)?,
                    ts_ms: r.get(1)?,
                    actor: r.get(2)?,
                    page_id: r.get(3)?,
                    block_id: r.get(4)?,
                    kind: r.get(5)?,
                    payload: r.get(6)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }
}

pub fn file_sizes(db: &Path) -> (u64, u64, u64) {
    let len = |suffix: &str| {
        let mut p = db.as_os_str().to_owned();
        p.push(suffix);
        std::fs::metadata(PathBuf::from(p)).map(|m| m.len()).unwrap_or(0)
    };
    (len(""), len("-wal"), len("-shm"))
}

fn block_ord(tx: &Connection, page: &str, id: &str) -> Result<(i64, String)> {
    tx.prepare_cached("SELECT seq, ord FROM blocks WHERE page_id = ?1 AND id = ?2 ORDER BY ord LIMIT 1")?
        .query_row(params![page, id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?
        .ok_or_else(|| anyhow!("block not found"))
}

/// Order keys of the two blocks that bound the new position.
fn neighbors(
    tx: &Connection,
    page: &str,
    prev: Option<&str>,
    next: Option<&str>,
    exclude_seq: Option<i64>,
) -> Result<(Option<String>, Option<String>)> {
    let ex = exclude_seq.unwrap_or(-1);
    let one = |sql: &str, p: &[&dyn rusqlite::ToSql]| -> Result<Option<String>> {
        Ok(tx.prepare_cached(sql)?.query_row(p, |r| r.get(0)).optional()?)
    };
    Ok(match (prev, next) {
        (Some(p), Some(n)) => {
            // `next` may no longer be adjacent to `prev`: bound by the true successor
            let lo = block_ord(tx, page, p)?.1;
            let hi = block_ord(tx, page, n)?.1;
            let succ = one(
                "SELECT ord FROM blocks WHERE page_id = ?1 AND ord > ?2 AND seq != ?3 ORDER BY ord LIMIT 1",
                &[&page, &lo, &ex],
            )?;
            let hi = match succ {
                Some(s) if s < hi => s,
                _ => hi,
            };
            (Some(lo), Some(hi))
        }
        (Some(p), None) => {
            let lo = block_ord(tx, page, p)?.1;
            let hi = one(
                "SELECT ord FROM blocks WHERE page_id = ?1 AND ord > ?2 AND seq != ?3 ORDER BY ord LIMIT 1",
                &[&page, &lo, &ex],
            )?;
            (Some(lo), hi)
        }
        (None, Some(n)) => {
            let hi = block_ord(tx, page, n)?.1;
            let lo = one(
                "SELECT ord FROM blocks WHERE page_id = ?1 AND ord < ?2 AND seq != ?3 ORDER BY ord DESC LIMIT 1",
                &[&page, &hi, &ex],
            )?;
            (lo, Some(hi))
        }
        (None, None) => {
            let lo = one(
                "SELECT ord FROM blocks WHERE page_id = ?1 AND seq != ?2 ORDER BY ord DESC LIMIT 1",
                &[&page, &ex],
            )?;
            (lo, None)
        }
    })
}

/// Renumber every block of a page with evenly spaced short keys. Two passes
/// because the unique index is checked row by row.
fn rebalance_page(tx: &Connection, actor: &str, page: &str) -> Result<()> {
    let seqs: Vec<i64> = {
        let mut st = tx.prepare_cached("SELECT seq FROM blocks WHERE page_id = ?1 ORDER BY ord")?;
        st.query_map([page], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
    };
    tx.prepare_cached("UPDATE blocks SET ord = '~' || seq WHERE page_id = ?1")?.execute([page])?;
    let keys = order::spread(seqs.len());
    let mut up = tx.prepare_cached("UPDATE blocks SET ord = ?1 WHERE seq = ?2")?;
    for (seq, key) in seqs.iter().zip(&keys) {
        up.execute(params![key, seq])?;
    }
    log_op(tx, actor, Some(page), None, "page.rebalance", Some(&serde_json::json!({"blocks": seqs.len()}).to_string()))?;
    Ok(())
}
