//! Import a v1 vault into a store and export a store back to v1 files.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use folio_core::{
    Block, PageMeta, Vault, block_to_canonical_json, canonicalize_json_line, page_meta_to_canonical_json,
};
use rusqlite::{TransactionBehavior, params};
use serde_json::{Map, Value};

use crate::order;
use crate::schema::{DROP_FTS_TRIGGERS, FTS_TRIGGERS};
use crate::store::{Store, extra_to_sql, fresh_block_id, log_op, now_ms};

#[derive(Debug, Clone)]
pub struct ImportReport {
    pub pages: usize,
    pub blocks: usize,
    /// Pages whose blocks.jsonl could not be parsed (imported without blocks).
    pub pages_load_failed: usize,
    /// Blocks whose v1 id was replaced by a fresh unique id because it is empty or
    /// repeats an earlier block's id (on the same page or on another page): the
    /// sum of the three counters below. The original id is kept (`v1_id`) and
    /// written back by `export_v1`.
    pub duplicate_or_empty_block_ids: usize,
    /// ... of which: empty (or missing / null) id.
    pub empty_block_ids: usize,
    /// ... of which: repeats an id used earlier on the same page.
    pub duplicate_block_ids_in_page: usize,
    /// ... of which: repeats an id used on a page imported earlier.
    pub duplicate_block_ids_across_pages: usize,
    /// `tree.json` was missing/unparseable, so sibling order fell back to id order.
    pub tree_json_unreadable: bool,
    pub elapsed: Duration,
}

#[derive(Debug, Clone)]
pub struct ExportReport {
    pub pages: usize,
    pub blocks: usize,
    pub elapsed: Duration,
}

fn strip_bom(b: &[u8]) -> &[u8] {
    b.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(b)
}

/// Same parse as folio-core's `read_tree` (first position of an id wins), but
/// tolerant: an unreadable file yields an empty order instead of an error.
fn read_tree_order(repo: &Path) -> (HashMap<String, HashMap<String, usize>>, bool) {
    let Ok(bytes) = fs::read(repo.join("tree.json")) else { return (HashMap::new(), false) };
    let Ok(Value::Object(map)) = serde_json::from_slice::<Value>(strip_bom(&bytes)) else {
        return (HashMap::new(), false);
    };
    let mut out = HashMap::new();
    for (k, v) in map {
        if let Value::Array(arr) = v {
            let mut pos: HashMap<String, usize> = HashMap::new();
            for (i, x) in arr.into_iter().enumerate() {
                if let Value::String(s) = x {
                    pos.entry(s).or_insert(i);
                }
            }
            out.insert(k, pos);
        }
    }
    (out, true)
}

/// Which sibling list a page belongs to (`""` = root); mirrors folio-core's
/// `tree_key` (a live page under a trashed or missing parent sits at the root).
fn group_key<'a>(m: &'a PageMeta, by_id: &HashMap<&str, &PageMeta>) -> &'a str {
    match m.parent_id.as_deref() {
        Some(p) if !p.is_empty() && p != m.id => match by_id.get(p) {
            Some(pm) if m.trashed_at.is_none() && pm.trashed_at.is_some() => "",
            Some(_) => p,
            None => "",
        },
        _ => "",
    }
}

/// Does `dir` (which exists) live on a case-insensitive file system?
fn fs_is_case_insensitive(dir: &Path) -> bool {
    let a = dir.join(".folio_case_probe");
    let b = dir.join(".FOLIO_CASE_PROBE");
    if fs::write(&a, b"").is_err() {
        return false;
    }
    let insensitive = b.exists();
    let _ = fs::remove_file(&a);
    insensitive
}

fn page_dir_rel(id: &str) -> Result<String> {
    if id.is_empty() || id == "." || id == ".." || id.contains(['/', '\\', '\0', ':']) {
        bail!("invalid page id");
    }
    let prefix: String =
        if id.chars().count() >= 2 { id.chars().take(2).collect() } else { "xx".to_string() };
    Ok(format!("pages/{prefix}/{id}"))
}

impl Store {
    /// Import a whole v1 vault into this (empty) store in ONE transaction. The
    /// source is opened read-only through folio-core. FTS triggers are dropped
    /// for the load and the index is rebuilt in a single pass at the end.
    pub fn import_v1(&mut self, repo: &Path) -> Result<ImportReport> {
        let t0 = Instant::now();
        let existing: i64 = self.conn.query_row("SELECT COUNT(*) FROM pages", [], |r| r.get(0))?;
        if existing > 0 {
            bail!("import_v1 needs an empty store");
        }
        let vault = Vault::open(repo)?;
        let mut metas = vault.all_page_metas();
        metas.sort_by(|a, b| a.id.cmp(&b.id));
        let (tree, tree_ok) = read_tree_order(repo);

        // sibling keys: group by tree_key, order by (position in tree.json, id)
        let by_id: HashMap<&str, &PageMeta> = metas.iter().map(|m| (m.id.as_str(), m)).collect();
        let sort_keys = assign_sort_keys(&metas, &by_id, &tree);
        let actor = self.actor.clone();
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute_batch(DROP_FTS_TRIGGERS)?;

        let mut blocks_total = 0usize;
        let mut failed = 0usize;
        let (mut n_empty, mut n_dup_page, mut n_dup_other) = (0usize, 0usize, 0usize);
        {
            let mut ins_page = tx.prepare(
                "INSERT INTO pages(id, parent_id, sort_key, title, emoji, trashed_at, extra)
                 VALUES (?1,?2,?3,?4,?5,?6,?7)",
            )?;
            for (m, key) in metas.iter().zip(&sort_keys) {
                let trashed = m.trashed_at.as_ref().map(|v| v.to_string());
                let extra = serde_json::to_string(&m.extra)?;
                ins_page.execute(params![m.id, m.parent_id, key, m.title, m.emoji, trashed, extra])?;
            }
            let mut ins_block = tx.prepare(
                "INSERT INTO blocks(id, page_id, ord, kind, text, depth, checked, extra, v1_id)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            )?;
            // every id handed out so far -> index of the page that owns it
            let mut owner: HashMap<String, usize> = HashMap::new();
            let ts = now_ms();
            let mut ins_op = tx.prepare(
                "INSERT INTO ops(ts, actor, page_id, block_id, kind, payload) VALUES (?1,?2,?3,NULL,'page.import',?4)",
            )?;
            for (page_no, m) in metas.iter().enumerate() {
                let blocks = match vault.load_blocks(&m.id) {
                    Ok(b) => b,
                    Err(_) => {
                        failed += 1;
                        Vec::new()
                    }
                };
                let keys = order::spread(blocks.len());
                for (b, k) in blocks.iter().zip(&keys) {
                    // ids must be unique in the notebook: keep the first user of an id,
                    // give every later duplicate (and every empty id) a fresh one and
                    // remember the original for export
                    let replaced = if b.id.is_empty() {
                        n_empty += 1;
                        true
                    } else if let Some(&first) = owner.get(&b.id) {
                        if first == page_no {
                            n_dup_page += 1;
                        } else {
                            n_dup_other += 1;
                        }
                        true
                    } else {
                        false
                    };
                    let id = if replaced {
                        let mut id = fresh_block_id(&m.id);
                        while owner.contains_key(&id) {
                            id = fresh_block_id(&m.id);
                        }
                        id
                    } else {
                        b.id.clone()
                    };
                    owner.insert(id.clone(), page_no);
                    ins_block.execute(params![
                        id,
                        m.id,
                        k,
                        b.kind,
                        b.text,
                        b.depth as i64,
                        b.checked.map(i64::from),
                        extra_to_sql(&b.extra),
                        replaced.then_some(b.id.as_str())
                    ])?;
                }
                blocks_total += blocks.len();
                ins_op.execute(params![ts, actor, m.id, format!("{{\"blocks\":{}}}", blocks.len())])?;
            }
        }
        if let Ok(bytes) = fs::read(repo.join("vault").join("meta.json")) {
            tx.execute("INSERT OR REPLACE INTO kv(key, value) VALUES ('vault_meta_json', ?1)", [bytes])?;
        }
        tx.execute("INSERT INTO pages_fts(pages_fts) VALUES('rebuild')", [])?;
        tx.execute("INSERT INTO blocks_fts(blocks_fts) VALUES('rebuild')", [])?;
        tx.execute_batch(FTS_TRIGGERS)?;
        log_op(&tx, &actor, None, None, "vault.import", Some(&serde_json::json!({"pages": metas.len(), "blocks": blocks_total, "ids_replaced": n_empty + n_dup_page + n_dup_other}).to_string()))?;
        tx.commit()?;
        // v1 attachments (`<vault>/attachments`): best effort, the pages are already committed.
        // The summary (or the error) is kept in kv `v1_attachment_import`; the call can be repeated.
        let summary = match self.import_v1_attachments(repo) {
            Ok(r) if r.files == 0 && r.missing_files == 0 => None,
            Ok(r) => Some(format!("{r:?}")),
            Err(e) => Some(format!("error: {e:#}")),
        };
        if let Some(sm) = summary {
            let _ = self.kv_set("v1_attachment_import", sm.as_bytes());
        }
        Ok(ImportReport {
            pages: metas.len(),
            blocks: blocks_total,
            pages_load_failed: failed,
            duplicate_or_empty_block_ids: n_empty + n_dup_page + n_dup_other,
            empty_block_ids: n_empty,
            duplicate_block_ids_in_page: n_dup_page,
            duplicate_block_ids_across_pages: n_dup_other,
            tree_json_unreadable: !tree_ok,
            elapsed: t0.elapsed(),
        })
    }

    /// Write the store as a v1 vault under `dest_repo` (created if needed):
    /// `tree.json`, `vault/meta.json` (if imported), and per page `meta.json`
    /// and `blocks.jsonl` produced by folio-core's canonical serializers.
    pub fn export_v1(&self, dest_repo: &Path) -> Result<ExportReport> {
        let t0 = Instant::now();
        fs::create_dir_all(dest_repo)?;
        let mut metas: Vec<PageMeta> = Vec::new();
        {
            let mut st = self.conn.prepare(
                "SELECT id, parent_id, title, emoji, trashed_at, extra FROM pages ORDER BY sort_key, id",
            )?;
            let mut q = st.query([])?;
            while let Some(r) = q.next()? {
                let trashed: Option<String> = r.get(4)?;
                let extra: String = r.get(5)?;
                metas.push(PageMeta {
                    id: r.get(0)?,
                    parent_id: r.get(1)?,
                    title: r.get(2)?,
                    emoji: r.get(3)?,
                    trashed_at: trashed.map(|t| serde_json::from_str(&t)).transpose()?,
                    extra: match serde_json::from_str::<Value>(&extra)? {
                        Value::Object(m) => m,
                        _ => Map::new(),
                    },
                });
            }
        }
        // Page ids are case-sensitive in the store, but a v1 page is a directory named
        // after its id: on a case-insensitive file system two ids that differ only by
        // case would write into the same directory and silently overwrite each other.
        if fs_is_case_insensitive(dest_repo) {
            let mut dirs: HashSet<String> = HashSet::with_capacity(metas.len());
            for m in &metas {
                if !dirs.insert(page_dir_rel(&m.id)?.to_lowercase()) {
                    bail!(
                        "two pages have ids that differ only by letter case; the destination file system                          is case-insensitive, so they cannot both be exported as v1 page directories"
                    );
                }
            }
        }
        let by_id: HashMap<&str, &PageMeta> = metas.iter().map(|m| (m.id.as_str(), m)).collect();
        let mut tree: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for m in &metas {
            tree.entry(group_key(m, &by_id).to_string()).or_default().push(m.id.clone());
        }
        let tree_json = canonicalize_json_line(&serde_json::to_string(&tree)?)?;
        fs::write(dest_repo.join("tree.json"), tree_json)?;
        if let Some(bytes) = self
            .conn
            .query_row("SELECT value FROM kv WHERE key = 'vault_meta_json'", [], |r| r.get::<_, Vec<u8>>(0))
            .ok()
        {
            fs::create_dir_all(dest_repo.join("vault"))?;
            fs::write(dest_repo.join("vault").join("meta.json"), bytes)?;
        }

        let mut blocks_total = 0usize;
        let mut st = self.conn.prepare(
            "SELECT COALESCE(v1_id, id), kind, text, depth, checked, extra FROM blocks WHERE page_id = ?1 ORDER BY ord",
        )?;
        for m in &metas {
            let dir = dest_repo.join(page_dir_rel(&m.id)?);
            fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
            fs::write(dir.join("meta.json"), page_meta_to_canonical_json(m))?;
            let mut out = String::new();
            let mut q = st.query([&m.id])?;
            while let Some(r) = q.next()? {
                let checked: Option<i64> = r.get(4)?;
                let extra: Option<String> = r.get(5)?;
                let b = Block {
                    id: r.get(0)?,
                    kind: r.get(1)?,
                    text: r.get(2)?,
                    depth: r.get::<_, i64>(3)?.max(0) as u32,
                    checked: checked.map(|c| c != 0),
                    extra: match extra {
                        Some(s) => match serde_json::from_str::<Value>(&s)? {
                            Value::Object(m) => m,
                            _ => Map::new(),
                        },
                        None => Map::new(),
                    },
                };
                out.push_str(&block_to_canonical_json(&b));
                out.push('\n');
                blocks_total += 1;
            }
            if !out.is_empty() {
                fs::write(dir.join("blocks.jsonl"), out)?;
            }
        }
        self.export_v1_attachments(dest_repo)?;
        Ok(ExportReport { pages: metas.len(), blocks: blocks_total, elapsed: t0.elapsed() })
    }
}

/// Fractional keys for every page, ordered within its sibling group by
/// (position in tree.json, id).
fn assign_sort_keys(
    metas: &[PageMeta],
    by_id: &HashMap<&str, &PageMeta>,
    tree: &HashMap<String, HashMap<String, usize>>,
) -> Vec<String> {
    let mut groups: HashMap<&str, Vec<usize>> = HashMap::new();
    for (i, m) in metas.iter().enumerate() {
        groups.entry(group_key(m, by_id)).or_default().push(i);
    }
    let mut keys = vec![String::new(); metas.len()];
    for (g, mut members) in groups {
        let pos = tree.get(g);
        members.sort_by(|&a, &b| {
            let pa = pos.and_then(|p| p.get(&metas[a].id)).copied().unwrap_or(usize::MAX);
            let pb = pos.and_then(|p| p.get(&metas[b].id)).copied().unwrap_or(usize::MAX);
            pa.cmp(&pb).then_with(|| metas[a].id.cmp(&metas[b].id))
        });
        for (i, k) in members.iter().zip(order::spread(members.len())) {
            keys[*i] = k;
        }
    }
    keys
}
