//! Write path: atomic page/meta/tree writes mirroring what the Flutter app
//! (`vault_payload_converters.dart`) puts on disk.
//!
//! Byte conventions (all UTF-8, LF):
//! * `blocks.jsonl`: one canonical JSON object per block, each line followed
//!   by `\n`; a page with no blocks has no file at all.
//! * `meta.json` / `tree.json`: one canonical JSON object, no trailing newline.
//! * Canonical = keys sorted (UTF-16 order), compact separators.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use web_time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use serde_json::{Map, Value};

use crate::{Block, PageMeta, Vault, block_to_canonical_json, sort_value, vault};

/// Returned (inside an `anyhow::Error`, downcastable) when a write is
/// attempted on a vault opened with [`Vault::open`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadOnlyVault;

impl std::fmt::Display for ReadOnlyVault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(
            "vault is read-only: it was opened with Vault::open; \
             use Vault::open_writable to allow saving",
        )
    }
}

impl std::error::Error for ReadOnlyVault {}

/// Outcome of a `tree.json` recomputation (see [`Vault::repair_tree`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeRepairReport {
    /// Child entries (ids across all lists) in the old `tree.json`.
    pub entries_before: usize,
    /// Child entries in the new `tree.json` (one per page that has a `meta.json`).
    pub entries_after: usize,
    /// Old entries not present in the new file (duplicates, unknown pages,
    /// wrong parent, self references, ...).
    pub removed: usize,
    /// New entries that the old file did not have (pages missing from it).
    pub added: usize,
    pub bytes_before: u64,
    pub bytes_after: u64,
    /// False when the recomputed file was byte-identical and nothing was written.
    pub rewritten: bool,
    /// The old `tree.json` was not valid JSON and was treated as empty.
    pub was_unreadable: bool,
}

// ---------------------------------------------------------------------------
// canonical encoders
// ---------------------------------------------------------------------------

/// The exact text of a page's `blocks.jsonl`: canonical lines each ended by
/// `\n`. Empty string for no blocks (Flutter deletes the file in that case).
pub fn blocks_to_jsonl(blocks: &[Block]) -> String {
    let mut out = String::new();
    for b in blocks {
        out.push_str(&block_to_canonical_json(b));
        out.push('\n');
    }
    out
}

/// The exact text of a page's `meta.json` as Flutter writes it: sorted keys,
/// no trailing newline; `emoji` omitted when empty, `parentId` omitted when
/// null, `trashedAt` omitted when not trashed; unknown fields preserved.
pub fn page_meta_to_canonical_json(meta: &PageMeta) -> String {
    let mut m = Map::new();
    m.insert("id".into(), Value::String(meta.id.clone()));
    m.insert("title".into(), Value::String(meta.title.clone()));
    if let Some(e) = &meta.emoji {
        if !e.is_empty() {
            m.insert("emoji".into(), Value::String(e.clone()));
        }
    }
    if let Some(p) = &meta.parent_id {
        m.insert("parentId".into(), Value::String(p.clone()));
    }
    if let Some(t) = &meta.trashed_at {
        if !t.is_null() {
            m.insert("trashedAt".into(), t.clone());
        }
    }
    for (k, v) in &meta.extra {
        m.entry(k.clone()).or_insert_with(|| v.clone());
    }
    serde_json::to_string(&sort_value(Value::Object(m))).expect("meta serializes")
}

// ---------------------------------------------------------------------------
// atomic file replacement
// ---------------------------------------------------------------------------

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Write `content` to a temp file next to `path` (flush + fsync), then rename
/// it over `path`. The temp file is removed on any failure, so no partial
/// file is ever left under the final name. The parent directory must exist.
pub(crate) fn write_atomic(path: &Path, content: &[u8]) -> Result<()> {
    let dir = path.parent().context("path has no parent directory")?;
    let name = path
        .file_name()
        .context("path has no file name")?
        .to_string_lossy();
    let tmp = dir.join(format!(
        "{name}.{}-{}.tmp",
        std::process::id(),
        TMP_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let res = (|| -> Result<()> {
        let mut f = fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        f.write_all(content)?;
        f.flush()?;
        f.sync_all()?;
        drop(f);
        replace_file(&tmp, path)?;
        Ok(())
    })();
    match res {
        Ok(()) => {
            sync_dir(dir);
            Ok(())
        }
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            Err(e).with_context(|| format!("writing {}", path.display()))
        }
    }
}

/// Rename over an existing file. On Windows the target can be briefly held
/// open by antivirus/indexers/another process (sharing violation or access
/// denied), so retry with backoff for ~1 s before giving up.
fn replace_file(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut delay = Duration::from_millis(2);
    let mut attempt = 0;
    loop {
        match fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(e) if cfg!(windows) && attempt < 12 && is_transient(&e) => {
                std::thread::sleep(delay);
                delay = (delay * 2).min(Duration::from_millis(150));
                attempt += 1;
            }
            Err(e) => return Err(e),
        }
    }
}

fn is_transient(e: &std::io::Error) -> bool {
    // 5 = ACCESS_DENIED, 32 = SHARING_VIOLATION, 33 = LOCK_VIOLATION
    e.kind() == std::io::ErrorKind::PermissionDenied || matches!(e.raw_os_error(), Some(5 | 32 | 33))
}

#[cfg(unix)]
fn sync_dir(dir: &Path) {
    if let Ok(d) = fs::File::open(dir) {
        let _ = d.sync_all();
    }
}

#[cfg(not(unix))]
fn sync_dir(_dir: &Path) {}

// ---------------------------------------------------------------------------
// time
// ---------------------------------------------------------------------------

/// `DateTime.toUtc().toIso8601String()` as Dart prints it: milliseconds, plus
/// three more digits only when the microseconds are non-zero.
fn iso8601_utc(t: SystemTime) -> String {
    let d = t.duration_since(UNIX_EPOCH).unwrap_or_default();
    let secs = d.as_secs() as i64;
    let micros = d.subsec_micros();
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // civil-from-days (Howard Hinnant)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let frac = if micros % 1000 == 0 {
        format!("{:03}", micros / 1000)
    } else {
        format!("{micros:06}")
    };
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{frac}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

// ---------------------------------------------------------------------------
// tree.json
// ---------------------------------------------------------------------------

enum TreeEdit<'a> {
    None,
    /// Put `id` last among its siblings.
    Append(&'a str),
    /// Put `id` at `index` among the live siblings of its (already updated) parent.
    Move { id: &'a str, index: usize },
}

fn metas_by_id(repo: &Path) -> HashMap<String, PageMeta> {
    let mut metas = HashMap::new();
    for m in vault::read_all_metas(repo) {
        metas.entry(m.id.clone()).or_insert(m);
    }
    metas
}

/// Which `tree.json` list a page belongs to. Mirrors how `page_tree`
/// resolves the hierarchy: a live page under a trashed or missing parent is
/// listed at the root.
fn tree_key<'a>(id: &str, m: &'a PageMeta, metas: &'a HashMap<String, PageMeta>) -> &'a str {
    match m.parent_id.as_deref() {
        Some(p) if !p.is_empty() && p != id => match metas.get(p) {
            Some(pm) if m.trashed_at.is_none() && pm.trashed_at.is_some() => "",
            Some(_) => p,
            None => "",
        },
        _ => "",
    }
}

fn build_tree(
    metas: &HashMap<String, PageMeta>,
    old: &HashMap<String, Vec<String>>,
) -> BTreeMap<String, Vec<String>> {
    let mut groups: HashMap<&str, Vec<&str>> = HashMap::new();
    for (id, m) in metas {
        groups.entry(tree_key(id, m, metas)).or_default().push(id);
    }
    let mut out = BTreeMap::new();
    for (key, mut kids) in groups {
        let mut pos: HashMap<&str, usize> = HashMap::new();
        if let Some(list) = old.get(key) {
            for (i, id) in list.iter().enumerate() {
                pos.entry(id.as_str()).or_insert(i);
            }
        }
        kids.sort_by(|a, b| {
            let pa = pos.get(a).copied().unwrap_or(usize::MAX);
            let pb = pos.get(b).copied().unwrap_or(usize::MAX);
            pa.cmp(&pb).then_with(|| a.cmp(b))
        });
        out.insert(key.to_string(), kids.into_iter().map(String::from).collect());
    }
    out
}

fn tree_to_json(tree: &BTreeMap<String, Vec<String>>) -> String {
    let m: Map<String, Value> = tree
        .iter()
        .map(|(k, v)| (k.clone(), Value::Array(v.iter().cloned().map(Value::String).collect())))
        .collect();
    serde_json::to_string(&sort_value(Value::Object(m))).expect("tree serializes")
}

/// Recompute `tree.json` from the pages on disk and write it if it changed.
fn update_tree(repo: &Path, metas: &HashMap<String, PageMeta>, edit: TreeEdit) -> Result<TreeRepairReport> {
    let path = repo.join("tree.json");
    let bytes_before = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    let (old, was_unreadable) = match vault::read_tree(repo) {
        Ok(t) => (t, false),
        Err(_) => (HashMap::new(), true),
    };
    let entries_before: usize = old.values().map(Vec::len).sum();
    let mut tree = build_tree(metas, &old);

    match edit {
        TreeEdit::None => {}
        TreeEdit::Append(id) => {
            for list in tree.values_mut() {
                list.retain(|x| x != id);
            }
            if let Some(m) = metas.get(id) {
                tree.entry(tree_key(id, m, metas).to_string()).or_default().push(id.to_string());
            }
        }
        TreeEdit::Move { id, index } => {
            for list in tree.values_mut() {
                list.retain(|x| x != id);
            }
            if let Some(m) = metas.get(id) {
                let list = tree.entry(tree_key(id, m, metas).to_string()).or_default();
                let live = |s: &str| metas.get(s).is_some_and(|m| m.trashed_at.is_none());
                let mut seen = 0;
                let mut at = list.len();
                for (i, s) in list.iter().enumerate() {
                    if live(s) {
                        if seen == index {
                            at = i;
                            break;
                        }
                        seen += 1;
                    }
                }
                list.insert(at, id.to_string());
            }
        }
    }
    tree.retain(|_, v| !v.is_empty());

    let old_pairs: HashSet<(&str, &str)> = old
        .iter()
        .flat_map(|(k, v)| v.iter().map(move |i| (k.as_str(), i.as_str())))
        .collect();
    let entries_after: usize = tree.values().map(Vec::len).sum();
    let kept = tree
        .iter()
        .flat_map(|(k, v)| v.iter().map(move |i| (k.as_str(), i.as_str())))
        .filter(|p| old_pairs.contains(p))
        .count();

    let json = tree_to_json(&tree);
    let existing = fs::read(&path).ok();
    let rewritten = existing.as_deref() != Some(json.as_bytes());
    if rewritten {
        write_atomic(&path, json.as_bytes())?;
    }
    Ok(TreeRepairReport {
        entries_before,
        entries_after,
        removed: entries_before - kept,
        added: entries_after - kept,
        bytes_before,
        bytes_after: json.len() as u64,
        rewritten,
        was_unreadable,
    })
}

// ---------------------------------------------------------------------------
// Vault write API
// ---------------------------------------------------------------------------

impl Vault {
    /// Like [`Vault::open`] but the handle may write (save blocks/meta,
    /// create, move, trash, repair). Writes go only to files inside
    /// `repo_dir`.
    pub fn open_writable(repo_dir: impl AsRef<Path>) -> Result<Self> {
        let mut v = Self::open(repo_dir)?;
        v.writable = true;
        Ok(v)
    }

    /// Whether this handle was opened with [`Vault::open_writable`].
    pub fn is_writable(&self) -> bool {
        self.writable
    }

    fn ensure_writable(&self) -> Result<()> {
        if self.writable { Ok(()) } else { Err(ReadOnlyVault.into()) }
    }

    /// `meta.json` of one page (trashed pages included); `None` if the page
    /// does not exist or its meta cannot be parsed.
    pub fn load_meta(&self, page_id: &str) -> Result<Option<PageMeta>> {
        let dir = vault::page_dir(&self.repo_dir, page_id)?;
        Ok(vault::read_meta(&dir))
    }

    /// Every page that has a readable `meta.json`, trashed ones included, in
    /// no particular order.
    pub fn all_page_metas(&self) -> Vec<PageMeta> {
        metas_by_id(&self.repo_dir).into_values().collect()
    }

    /// Atomically write `pages/<id[0:2]>/<id>/blocks.jsonl` (canonical JSON,
    /// one block per line, each line LF-terminated). An empty slice removes
    /// the file, like Flutter. The page directory must already exist. Cost is
    /// proportional to this page only.
    pub fn save_blocks(&self, page_id: &str, blocks: &[Block]) -> Result<()> {
        self.ensure_writable()?;
        let dir = vault::page_dir(&self.repo_dir, page_id)?;
        if !dir.is_dir() {
            bail!("page directory {} does not exist", dir.display());
        }
        let path = dir.join("blocks.jsonl");
        if blocks.is_empty() {
            return match fs::remove_file(&path) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(e).with_context(|| format!("removing {}", path.display())),
            };
        }
        write_atomic(&path, blocks_to_jsonl(blocks).as_bytes())
    }

    /// Atomically write a page's `meta.json` (see [`page_meta_to_canonical_json`]).
    /// Does not touch `tree.json`; use [`Vault::move_page`] to change the parent.
    /// The page directory must already exist.
    pub fn save_page_meta(&self, meta: &PageMeta) -> Result<()> {
        self.ensure_writable()?;
        let dir = vault::page_dir(&self.repo_dir, &meta.id)?;
        if !dir.is_dir() {
            bail!("page directory {} does not exist", dir.display());
        }
        write_atomic(&dir.join("meta.json"), page_meta_to_canonical_json(meta).as_bytes())
    }

    /// Create a page like Flutter's `addPage`: random UUID v4 id, `meta.json`
    /// (id, title, optional parentId) and a `blocks.jsonl` with one empty
    /// paragraph block `<id>_b0`; it is appended last under `parent` in
    /// `tree.json`. Fails if `parent` does not exist.
    pub fn create_page(&self, parent: Option<&str>, title: &str) -> Result<PageMeta> {
        self.ensure_writable()?;
        let metas = metas_by_id(&self.repo_dir);
        if let Some(p) = parent {
            if !metas.contains_key(p) {
                bail!("parent page does not exist");
            }
        }
        let id = uuid::Uuid::new_v4().to_string();
        let dir = vault::page_dir(&self.repo_dir, &id)?;
        fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
        let meta = PageMeta {
            id: id.clone(),
            title: title.to_string(),
            emoji: None,
            parent_id: parent.map(String::from),
            trashed_at: None,
            extra: Map::new(),
        };
        self.save_page_meta(&meta)?;
        let first: Block = serde_json::from_value(serde_json::json!({
            "id": format!("{id}_b0"), "type": "paragraph", "text": ""
        }))?;
        self.save_blocks(&id, &[first])?;
        let mut metas = metas;
        metas.insert(id.clone(), meta.clone());
        update_tree(&self.repo_dir, &metas, TreeEdit::Append(&id))?;
        Ok(meta)
    }

    /// Move a page and its whole live subtree to the trash like Flutter's
    /// `movePageToTrash`: every page gets the same `trashedAt` (UTC ISO-8601
    /// string). Refuses to trash the last remaining live pages. Returns the ids
    /// trashed, the requested page first.
    pub fn trash_page(&self, page_id: &str) -> Result<Vec<String>> {
        self.ensure_writable()?;
        let mut metas = metas_by_id(&self.repo_dir);
        match metas.get(page_id) {
            None => bail!("page does not exist"),
            Some(m) if m.trashed_at.is_some() => bail!("page is already in the trash"),
            _ => {}
        }
        let mut kids: HashMap<&str, Vec<&str>> = HashMap::new();
        for (id, m) in &metas {
            if m.trashed_at.is_none() {
                if let Some(p) = m.parent_id.as_deref() {
                    kids.entry(p).or_default().push(id);
                }
            }
        }
        let mut subtree: Vec<String> = Vec::new();
        let mut seen: HashSet<&str> = HashSet::new();
        let mut stack = vec![page_id];
        while let Some(id) = stack.pop() {
            if !seen.insert(id) {
                continue;
            }
            subtree.push(id.to_string());
            if let Some(k) = kids.get(id) {
                let mut k = k.clone();
                k.sort_unstable();
                stack.extend(k.into_iter().rev());
            }
        }
        let live = metas.values().filter(|m| m.trashed_at.is_none()).count();
        if live <= subtree.len() {
            bail!("refusing to trash the last live page(s) of the vault");
        }
        let now = Value::String(iso8601_utc(SystemTime::now()));
        for id in &subtree {
            let m = metas.get_mut(id).expect("subtree id exists");
            m.trashed_at = Some(now.clone());
            self.save_page_meta(m)?;
        }
        update_tree(&self.repo_dir, &metas, TreeEdit::None)?;
        Ok(subtree)
    }

    /// Re-parent a page (`new_parent` `None` = root) and place it at `index`
    /// among the live children of the new parent (clamped). Rejects moving a
    /// page under itself or one of its descendants.
    pub fn move_page(&self, page_id: &str, new_parent: Option<&str>, index: usize) -> Result<()> {
        self.ensure_writable()?;
        let mut metas = metas_by_id(&self.repo_dir);
        if !metas.contains_key(page_id) {
            bail!("page does not exist");
        }
        if let Some(np) = new_parent {
            if np == page_id {
                bail!("cannot move a page under itself");
            }
            if !metas.contains_key(np) {
                bail!("new parent does not exist");
            }
            let mut seen = HashSet::new();
            let mut cur = Some(np);
            while let Some(c) = cur {
                if c == page_id {
                    bail!("cannot move a page under its own descendant");
                }
                if !seen.insert(c) {
                    break;
                }
                cur = metas.get(c).and_then(|m| m.parent_id.as_deref());
            }
        }
        let m = metas.get_mut(page_id).expect("checked above");
        m.parent_id = new_parent.map(String::from);
        let snapshot = m.clone();
        self.save_page_meta(&snapshot)?;
        update_tree(&self.repo_dir, &metas, TreeEdit::Move { id: page_id, index })?;
        Ok(())
    }

    /// Recompute `tree.json` from the page metas: each page with a readable
    /// `meta.json` appears exactly once, under the parent resolved as
    /// [`Vault::page_tree`] does, ordered by the old file where it knew the
    /// page (then by id). Duplicates, unknown ids and wrong-parent entries are
    /// dropped. A file that already is canonical is not rewritten.
    pub fn repair_tree(&self) -> Result<TreeRepairReport> {
        self.ensure_writable()?;
        let metas = metas_by_id(&self.repo_dir);
        update_tree(&self.repo_dir, &metas, TreeEdit::None)
    }
}
