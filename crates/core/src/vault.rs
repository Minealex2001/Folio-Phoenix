//! Disk access for vaults (read-only).

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::{Block, PageMeta, PageTreeEntry};

pub(crate) fn page_dir(repo: &Path, page_id: &str) -> Result<PathBuf> {
    if page_id.is_empty()
        || page_id == "."
        || page_id == ".."
        || page_id.contains(['/', '\\', '\0', ':'])
    {
        bail!("invalid page id");
    }
    let prefix: String = if page_id.chars().count() >= 2 {
        page_id.chars().take(2).collect()
    } else {
        "xx".to_string()
    };
    Ok(repo.join("pages").join(prefix).join(page_id))
}

pub(crate) fn display_name(repo: &Path) -> Option<String> {
    let bytes = fs::read(repo.join("vault").join("meta.json")).ok()?;
    let v: serde_json::Value = serde_json::from_slice(strip_bom(&bytes)).ok()?;
    let s = v.get("displayName")?.as_str()?.trim();
    (!s.is_empty()).then(|| s.to_string())
}

fn strip_bom(b: &[u8]) -> &[u8] {
    b.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(b)
}

pub(crate) fn load_blocks(repo: &Path, page_id: &str) -> Result<Vec<Block>> {
    let path = page_dir(repo, page_id)?.join("blocks.jsonl");
    let bytes = match fs::read(&path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
    };
    let text = std::str::from_utf8(strip_bom(&bytes))
        .with_context(|| format!("{} is not valid UTF-8", path.display()))?;
    let mut blocks = Vec::new();
    for (idx, line) in text.split('\n').enumerate() {
        let line = line.trim_end_matches('\r');
        if line.trim().is_empty() {
            continue;
        }
        let block: Block = serde_json::from_str(line)
            .with_context(|| format!("{}: line {}: malformed block", path.display(), idx + 1))?;
        blocks.push(block);
    }
    Ok(blocks)
}

pub(crate) fn read_meta(dir: &Path) -> Option<PageMeta> {
    let bytes = fs::read(dir.join("meta.json")).ok()?;
    let mut m: PageMeta = serde_json::from_slice(strip_bom(&bytes)).ok()?;
    if m.id.is_empty() {
        m.id = dir.file_name()?.to_string_lossy().into_owned();
    }
    Some(m)
}

pub(crate) fn read_all_metas(repo: &Path) -> Vec<PageMeta> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    let Ok(shards) = fs::read_dir(repo.join("pages")) else {
        return Vec::new();
    };
    for shard in shards.flatten() {
        if let Ok(pages) = fs::read_dir(shard.path()) {
            dirs.extend(pages.flatten().map(|e| e.path()).filter(|p| p.is_dir()));
        }
    }
    if dirs.is_empty() {
        return Vec::new();
    }
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .min(8);
    let chunk = dirs.len().div_ceil(threads).max(1);
    let mut metas: Vec<PageMeta> = Vec::with_capacity(dirs.len());
    std::thread::scope(|s| {
        let handles: Vec<_> = dirs
            .chunks(chunk)
            .map(|c| s.spawn(move || c.iter().filter_map(|d| read_meta(d)).collect::<Vec<_>>()))
            .collect();
        for h in handles {
            if let Ok(v) = h.join() {
                metas.extend(v);
            }
        }
    });
    metas
}

pub(crate) fn read_tree(repo: &Path) -> Result<HashMap<String, Vec<String>>> {
    let path = repo.join("tree.json");
    let bytes = match fs::read(&path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(HashMap::new()),
        Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
    };
    let v: serde_json::Value = serde_json::from_slice(strip_bom(&bytes))
        .with_context(|| format!("{} is not valid JSON", path.display()))?;
    let mut out = HashMap::new();
    if let serde_json::Value::Object(map) = v {
        for (k, children) in map {
            if let serde_json::Value::Array(arr) = children {
                let ids = arr
                    .into_iter()
                    .filter_map(|x| match x {
                        serde_json::Value::String(s) => Some(s),
                        _ => None,
                    })
                    .collect();
                out.insert(k, ids);
            }
        }
    }
    Ok(out)
}

/// `meta.parentId` decides the hierarchy; `tree.json` only orders siblings.
pub(crate) fn page_tree(repo: &Path) -> Result<Vec<PageTreeEntry>> {
    let tree = read_tree(repo)?;
    let mut metas: HashMap<String, PageMeta> = HashMap::new();
    for m in read_all_metas(repo) {
        metas.entry(m.id.clone()).or_insert(m);
    }
    let live = |id: &str| metas.get(id).is_some_and(|m| m.trashed_at.is_none());

    // children by effective parent ("" = root)
    let mut children: HashMap<&str, Vec<&str>> = HashMap::new();
    for (id, m) in &metas {
        if m.trashed_at.is_some() {
            continue;
        }
        let parent = match m.parent_id.as_deref() {
            Some(p) if !p.is_empty() && p != id && live(p) => p,
            _ => "",
        };
        children.entry(parent).or_default().push(id.as_str());
    }
    for (parent, kids) in children.iter_mut() {
        let mut pos: HashMap<&str, usize> = HashMap::new();
        if let Some(list) = tree.get(*parent) {
            for (i, id) in list.iter().enumerate() {
                pos.entry(id.as_str()).or_insert(i);
            }
        }
        kids.sort_by(|a, b| {
            let pa = pos.get(a).copied().unwrap_or(usize::MAX);
            let pb = pos.get(b).copied().unwrap_or(usize::MAX);
            pa.cmp(&pb).then_with(|| a.cmp(b))
        });
    }

    let mut out: Vec<PageTreeEntry> = Vec::with_capacity(metas.len());
    let mut visited: HashSet<&str> = HashSet::with_capacity(metas.len());

    fn walk<'a>(
        metas: &'a HashMap<String, PageMeta>,
        children: &HashMap<&'a str, Vec<&'a str>>,
        roots: &[&'a str],
        out: &mut Vec<PageTreeEntry>,
        visited: &mut HashSet<&'a str>,
    ) {
        let mut stack: Vec<(&'a str, u32)> = roots.iter().rev().map(|c| (*c, 0u32)).collect();
        while let Some((id, depth)) = stack.pop() {
            if !visited.insert(id) {
                continue;
            }
            out.push(PageTreeEntry {
                meta: metas[id].clone(),
                depth,
            });
            if let Some(kids) = children.get(id) {
                for k in kids.iter().rev() {
                    stack.push((k, depth + 1));
                }
            }
        }
    }

    if let Some(roots) = children.get("") {
        walk(&metas, &children, roots, &mut out, &mut visited);
    }
    // Pages unreachable from the root are members of parent cycles.
    let mut rest: Vec<&str> = metas
        .iter()
        .filter(|(id, m)| m.trashed_at.is_none() && !visited.contains(id.as_str()))
        .map(|(id, _)| id.as_str())
        .collect();
    rest.sort_unstable();
    for id in rest {
        if !visited.contains(id) {
            walk(&metas, &children, &[id], &mut out, &mut visited);
        }
    }
    Ok(out)
}

pub(crate) fn discover(vaults_dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = fs::read_dir(vaults_dir) else {
        return Vec::new();
    };
    let mut v: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path().join("repo"))
        .filter(|r| r.join("tree.json").is_file())
        .collect();
    v.sort();
    v
}

pub(crate) fn default_dir() -> Option<PathBuf> {
    let base = if cfg!(windows) {
        PathBuf::from(std::env::var_os("APPDATA")?)
    } else if cfg!(target_os = "macos") {
        PathBuf::from(std::env::var_os("HOME")?).join("Library/Application Support")
    } else {
        match std::env::var_os("XDG_DATA_HOME") {
            Some(x) if !x.is_empty() => PathBuf::from(x),
            _ => PathBuf::from(std::env::var_os("HOME")?).join(".local/share"),
        }
    };
    let p = base.join("Folio").join("folio_vaults");
    p.is_dir().then_some(p)
}
