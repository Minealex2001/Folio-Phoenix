//! Aggregate facts about a notebook database (for checking persistence):
//! `cargo run -p folio-store --example nbinfo -- <notebook.db> [--blocks N]`
//! Prints counts, the largest page's block count and a hash of its content,
//! consistency problems, and (with --blocks N) a compact line per first N blocks.
use std::hash::{Hash, Hasher};

use folio_store::{Store, StoreOptions};

fn main() {
    let mut args = std::env::args().skip(1);
    let db = args.next().expect("usage: nbinfo <notebook.db> [--blocks N]");
    let mut show = 0usize;
    while let Some(a) = args.next() {
        if a == "--blocks" {
            show = args.next().and_then(|v| v.parse().ok()).unwrap_or(0);
        }
    }
    let s = Store::open(&db, StoreOptions::default()).expect("open");
    let c = s.counts().unwrap();
    println!("pages={} blocks={} ops={}", c.pages, c.blocks, c.ops);
    println!("consistency_problems={}", s.check_consistency().unwrap().len());
    if let Some((id, n)) = s.largest_page().unwrap() {
        let blocks = s.load_blocks(&id).unwrap();
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for b in &blocks {
            (&b.id, &b.kind, &b.text, b.depth, b.checked).hash(&mut h);
        }
        let ids: std::collections::HashSet<_> = blocks.iter().map(|b| &b.id).collect();
        println!("largest_page_blocks={n} unique_ids={} content_hash={:016x}", ids.len(), h.finish());
        for (i, b) in blocks.iter().take(show).enumerate() {
            let t: String = b.text.chars().take(28).collect();
            println!("  [{i}] {} depth={} len={} {:?}", b.kind, b.depth, b.text.len(), t);
        }
    }
    let ops = s.page_history(&s.largest_page().unwrap().map(|p| p.0).unwrap_or_default(), 100000).unwrap();
    let mut kinds: std::collections::BTreeMap<String, usize> = Default::default();
    for o in ops {
        *kinds.entry(o.kind).or_default() += 1;
    }
    println!("largest_page_ops={kinds:?}");
}
