//! Deterministic synthetic v1 vault generator (for tests and the benchmark).

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use anyhow::Result;
use folio_core::{Block, PageMeta, blocks_to_jsonl, canonicalize_json_line, page_meta_to_canonical_json};
use serde_json::{Map, Value, json};

#[derive(Debug, Clone, Copy, Default)]
pub struct SynthSpec {
    pub pages: usize,
    pub blocks_per_page: usize,
    pub seed: u64,
    /// If > 0, page 0 has this many blocks instead.
    pub big_page_blocks: usize,
    /// Percent of the other pages that get one block more than `blocks_per_page`.
    pub extra_block_pct: usize,
    /// If > 0, pad `tree.json` with duplicate root entries up to about this many bytes
    /// (a stand-in for a bloated/corrupted tree file; folio-core keeps the first position).
    pub bloat_tree_json_bytes: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct SynthStats {
    pub pages: usize,
    pub blocks: usize,
    pub bytes: u64,
}

/// SplitMix64.
pub struct Rng(pub u64);

impl Rng {
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n.max(1) as u64) as usize
    }
    pub fn unit(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }
}

fn vocabulary(rng: &mut Rng) -> Vec<String> {
    const SYL: &[&str] = &[
        "ba", "ke", "li", "mo", "nu", "ra", "si", "to", "ve", "zu", "an", "el", "or", "um", "cha", "dre",
        "flo", "gri", "pha", "qui",
    ];
    let mut v: Vec<String> = Vec::new();
    for i in 0..6000 {
        let n = 2 + rng.below(3);
        let mut w = String::new();
        for _ in 0..n {
            w.push_str(SYL[rng.below(SYL.len())]);
        }
        if i % 25 == 0 {
            w = w.replacen('a', "á", 1).replacen('e', "é", 1).replacen('o', "ö", 1);
        }
        v.push(w);
    }
    for (i, w) in ["café", "niño", "über", "naïve", "résumé", "señor", "crème", "façade"].iter().enumerate() {
        v[i * 7] = w.to_string();
    }
    v
}

fn pick<'a>(rng: &mut Rng, vocab: &'a [String]) -> &'a str {
    // Zipf-ish: low indexes are much more frequent
    let u = rng.unit();
    &vocab[((vocab.len() as f64) * u * u * u) as usize]
}

fn sentence(rng: &mut Rng, vocab: &[String], min: usize, max: usize) -> String {
    let n = min + rng.below(max - min + 1);
    let mut s = String::new();
    for i in 0..n {
        if i > 0 {
            s.push(' ');
        }
        let w = pick(rng, vocab);
        match rng.below(40) {
            0 => s.push_str(&format!("**{w}**")),
            1 => s.push_str(&format!("`{w}`")),
            2 => s.push_str(&format!("{w},")),
            _ => s.push_str(w),
        }
    }
    s
}

fn page_id(rng: &mut Rng) -> String {
    let a = rng.next_u64();
    let b = rng.next_u64();
    format!(
        "{:08x}-{:04x}-4{:03x}-8{:03x}-{:012x}",
        (a >> 32) as u32,
        (a >> 16) as u16,
        (a & 0xfff) as u16,
        (b & 0xfff) as u16,
        b >> 16 & 0xffff_ffff_ffff
    )
}

fn dir_bytes(p: &Path) -> u64 {
    let mut t = 0;
    if let Ok(rd) = fs::read_dir(p) {
        for e in rd.flatten() {
            let path = e.path();
            if path.is_dir() {
                t += dir_bytes(&path);
            } else if let Ok(m) = e.metadata() {
                t += m.len();
            }
        }
    }
    t
}

/// Total size in bytes of all files below `p`.
pub fn tree_bytes(p: &Path) -> u64 {
    dir_bytes(p)
}

/// Write a v1 vault (canonical files, as the Flutter app writes them) to `repo`.
pub fn generate_v1_vault(repo: &Path, spec: SynthSpec) -> Result<SynthStats> {
    let mut rng = Rng(spec.seed);
    let vocab = vocabulary(&mut rng);
    fs::create_dir_all(repo.join("vault"))?;
    fs::write(repo.join("vault").join("meta.json"), r#"{"displayName":"Synthetic"}"#)?;

    let ids: Vec<String> = (0..spec.pages).map(|_| page_id(&mut rng)).collect();
    let roots = (spec.pages / 50).max(1);
    let mut tree: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut blocks_total = 0usize;

    for (i, id) in ids.iter().enumerate() {
        let parent = (i >= roots).then(|| ids[rng.below(i)].clone());
        let mut extra = Map::new();
        extra.insert("createdAt".into(), json!(format!("2025-{:02}-{:02}T10:00:00.000Z", 1 + i % 12, 1 + i % 28)));
        let meta = PageMeta {
            id: id.clone(),
            title: sentence(&mut rng, &vocab, 1, 5),
            emoji: (i % 5 == 0).then(|| "📝".to_string()),
            parent_id: parent.clone(),
            trashed_at: (i % 100 == 99).then(|| Value::String("2026-01-01T00:00:00.000Z".into())),
            extra,
        };
        tree.entry(parent.unwrap_or_default()).or_default().push(id.clone());

        let n_blocks = if i == 0 && spec.big_page_blocks > 0 {
            spec.big_page_blocks
        } else {
            spec.blocks_per_page + usize::from(rng.below(100) < spec.extra_block_pct)
        };
        let mut blocks = Vec::with_capacity(n_blocks);
        for b in 0..n_blocks {
            let r = rng.below(100);
            let (kind, text, checked, depth) = match r {
                0..=59 => ("paragraph", sentence(&mut rng, &vocab, 4, 30), None, 0),
                60..=64 => ("h2", sentence(&mut rng, &vocab, 2, 6), None, 0),
                65..=79 => ("bullet", sentence(&mut rng, &vocab, 3, 14), None, rng.below(3) as u32),
                80..=89 => ("todo", sentence(&mut rng, &vocab, 3, 10), Some(rng.below(2) == 0), 0),
                90..=93 => ("code", sentence(&mut rng, &vocab, 6, 24), None, 0),
                94..=96 => ("quote", sentence(&mut rng, &vocab, 5, 20), None, 0),
                _ => ("divider", String::new(), None, 0),
            };
            let mut extra = Map::new();
            if rng.below(10) == 0 {
                extra.insert("color".into(), json!("blue"));
                extra.insert("collapsed".into(), json!(false));
            }
            blocks.push(Block { id: format!("{id}_b{b}"), kind: kind.into(), text, depth, checked, extra });
        }
        blocks_total += blocks.len();
        let dir = repo.join("pages").join(&id[..2]).join(id);
        fs::create_dir_all(&dir)?;
        fs::write(dir.join("meta.json"), page_meta_to_canonical_json(&meta))?;
        if !blocks.is_empty() {
            fs::write(dir.join("blocks.jsonl"), blocks_to_jsonl(&blocks))?;
        }
    }
    let mut tree_json = canonicalize_json_line(&serde_json::to_string(&tree)?)?;
    if spec.bloat_tree_json_bytes > tree_json.len() && !ids.is_empty() {
        // append duplicates to the root list: ..."ids"] -> ..."ids","dup","dup",...]
        let mut extra = String::new();
        let mut i = 0;
        while tree_json.len() + extra.len() < spec.bloat_tree_json_bytes {
            extra.push_str(&format!(",\"{}\"", ids[i % ids.len()]));
            i += 1;
        }
        let root_list_end = tree_json.find("\"\":[").and_then(|p| tree_json[p..].find(']')).map(|q| tree_json.find("\"\":[").unwrap() + q);
        if let Some(e) = root_list_end {
            tree_json.insert_str(e, &extra);
        }
    }
    fs::write(repo.join("tree.json"), tree_json)?;
    Ok(SynthStats { pages: spec.pages, blocks: blocks_total, bytes: dir_bytes(repo) })
}
