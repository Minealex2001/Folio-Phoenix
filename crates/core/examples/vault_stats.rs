use folio_core::*;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Instant;

fn main() -> anyhow::Result<()> {
    let repos: Vec<PathBuf> = match std::env::args().nth(1) {
        Some(p) => vec![PathBuf::from(p)],
        None => default_vaults_dir().map(|d| discover_vaults(&d)).unwrap_or_default(),
    };
    for repo in repos {
        let t0 = Instant::now();
        let v = Vault::open(&repo)?;
        let t_tree = Instant::now();
        let pages = v.page_tree()?;
        let tree_ms = t_tree.elapsed().as_millis();
        let (mut blocks, mut ident, mut lines, mut max_blocks) = (0usize, 0usize, 0usize, 0usize);
        let mut per: BTreeMap<String, usize> = BTreeMap::new();
        let mut errors = 0;
        let max_depth = pages.iter().map(|p| p.depth).max().unwrap_or(0);
        for p in &pages {
            let bs = match v.load_blocks(&p.meta.id) {
                Ok(b) => b,
                Err(_) => {
                    errors += 1;
                    continue;
                }
            };
            max_blocks = max_blocks.max(bs.len());
            blocks += bs.len();
            for b in &bs {
                *per.entry(b.kind.clone()).or_default() += 1;
            }
            // compare against raw lines
            let path = repo
                .join("pages")
                .join(p.meta.id.chars().take(2).collect::<String>())
                .join(&p.meta.id)
                .join("blocks.jsonl");
            if let Ok(raw) = std::fs::read_to_string(path) {
                for (l, b) in raw.lines().filter(|l| !l.trim().is_empty()).zip(&bs) {
                    lines += 1;
                    if l == block_to_canonical_json(b) {
                        ident += 1;
                    }
                }
            }
        }
        let (entries, unique) = tree_json_counts(&repo);
        println!("vault: {}", repo.display());
        println!("  pages: {} (max depth {})  load errors: {}", pages.len(), max_depth, errors);
        println!("  tree.json child entries: {entries}, unique ids: {unique}");
        println!("  blocks: {blocks}  largest page: {max_blocks} blocks");
        println!("  per type: {per:?}");
        println!("  byte-identical round-trip: {ident}/{lines}");
        println!("  page_tree: {tree_ms} ms   total load: {} ms", t0.elapsed().as_millis());
    }
    Ok(())
}

fn tree_json_counts(repo: &std::path::Path) -> (usize, usize) {
    let Ok(s) = std::fs::read_to_string(repo.join("tree.json")) else { return (0, 0) };
    let Ok(serde_json::Value::Object(m)) = serde_json::from_str(&s) else { return (0, 0) };
    let mut set = std::collections::HashSet::new();
    let mut n = 0;
    for (_, v) in m {
        if let serde_json::Value::Array(a) = v {
            for x in a {
                if let serde_json::Value::String(s) = x {
                    n += 1;
                    set.insert(s);
                }
            }
        }
    }
    (n, set.len())
}
