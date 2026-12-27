//! What a big notebook costs, one line per measure (`docs/RENDIMIENTO.md`).
//!
//!   cargo run -p folio-store --example big_bench -- --data <folder> [--pages 10000] [--blocks 20]
//!
//! Makes a notebook with invented content in `<folder>/notebooks` (once: the next runs use the same one, and
//! `folio --data-dir <folder>` opens it) and times what Folio asks of it. Never point it at a real data folder.

use std::path::PathBuf;
use std::time::Instant;

use anyhow::{Context, Result};
use folio_store::synth::{Rng, SynthSpec, generate_v1_vault};
use folio_store::{Store, StoreOptions, Synchronous, TaskFilter, notebooks};

const NAME: &str = "Big bench";

fn time<T>(label: &str, runs: usize, mut f: impl FnMut() -> Result<T>) -> Result<T> {
    let mut v = Vec::new();
    let mut last = None;
    for _ in 0..runs {
        let t0 = Instant::now();
        last = Some(f().with_context(|| label.to_string())?);
        v.push(t0.elapsed().as_secs_f64() * 1e3);
    }
    v.sort_by(f64::total_cmp);
    println!("{label:<44} median {:>9.1} ms   max {:>9.1} ms", v[v.len() / 2], v[v.len() - 1]);
    last.context("no runs")
}

fn main() -> Result<()> {
    let (mut data, mut pages, mut blocks) = (None, 10_000usize, 20usize);
    let mut args = std::env::args().skip(1);
    while let (Some(a), Some(v)) = (args.next(), args.next()) {
        match a.as_str() {
            "--data" => data = Some(PathBuf::from(v)),
            "--pages" => pages = v.parse()?,
            "--blocks" => blocks = v.parse()?,
            _ => anyhow::bail!("usage: big_bench --data <folder> [--pages N] [--blocks N]"),
        }
    }
    let data = data.context("--data is missing")?;
    let opts = || StoreOptions { synchronous: Synchronous::Normal, cache_kib: 16 * 1024, ..Default::default() };
    let db = match notebooks::list(&data).into_iter().find(|n| n.name == NAME) {
        Some(n) => n.db,
        None => {
            let tmp = tempfile::tempdir()?;
            generate_v1_vault(tmp.path(), SynthSpec { pages, blocks_per_page: blocks, seed: 7, big_page_blocks: 5000, extra_block_pct: 30, ..Default::default() })?;
            let n = notebooks::create(&data, NAME)?;
            let t0 = Instant::now();
            Store::create(&n.db, StoreOptions { synchronous: Synchronous::Off, ..Default::default() })?.import_v1(tmp.path())?;
            println!("{:<44} {:>16.1} s", "make it", t0.elapsed().as_secs_f64());
            n.db
        }
    };
    let mut s = time("open", 5, || Store::open(&db, opts()))?;
    let c = s.counts()?;
    println!("{} pages, {} blocks, {} MB", c.pages, c.blocks, std::fs::metadata(&db)?.len() / 1_000_000);
    let tree = time("the tree", 5, || s.page_tree())?;
    let big = tree.iter().map(|t| &t.meta.id).max_by_key(|id| s.load_blocks(id).map_or(0, |b| b.len())).context("no pages")?.clone();
    let n = time("load the biggest page", 5, || s.load_blocks(&big))?.len();
    println!("    -> {n} blocks");
    let mut rng = Rng(3);
    let mut some = || tree[rng.below(tree.len())].meta.id.clone();
    time("load a page", 50, || s.load_blocks(&some()))?;
    time("what links to a page", 20, || s.backlinks(&big, 50))?;
    for q in ["ba", "keli", "niño", "ba ke li", "bake li", "zzzzqq", "e"] {
        let r = time(&format!("search \"{q}\""), 5, || s.search(&folio_store::search::as_you_type(q), 50))?;
        println!("    -> {} hits", r.len());
    }
    time("recent pages", 5, || s.recent_pages(8))?;
    time("open tasks, all of them", 5, || s.tasks(TaskFilter::Open, "2026-12-25", None))?;
    time("the graph", 3, || s.graph(true))?;
    let first = s.load_blocks(&big)?[0].id.clone();
    let mut i = 0;
    time("save an edit in the biggest page", 50, || {
        i += 1;
        s.update_block_text(&big, &first, &format!("edited {i}"))
    })?;
    time("search index: check it", 1, || s.mend_search())?;
    time("read the whole file (is_sound)", 1, || s.is_sound())?;
    time("check everything (check_consistency)", 1, || s.check_consistency())?;
    Ok(())
}
