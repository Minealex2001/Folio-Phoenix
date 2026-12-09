//! Order-key benchmark: 1,000 inserts at one spot in the middle of a 10,000-block page.
//!
//!   ./x.ps1 run -p folio-store --release --example order_bench
//!
//! Temp dir only. Patterns:
//!   same-spot-after  : always "right after block M" (M fixed; each new block lands before the previous one)
//!   same-spot-before : always "right before block M+1" (each new block lands after the previous one)
//!   enter-key        : always "right after the block I inserted last" (typing + Enter)

use std::time::Instant;

use anyhow::Result;
use folio_core::Block;
use folio_store::synth::{SynthSpec, generate_v1_vault};
use folio_store::{Store, StoreOptions};

fn blk(id: &str) -> Block {
    serde_json::from_value(serde_json::json!({"id": id, "type": "paragraph", "text": "x"})).unwrap()
}

fn main() -> Result<()> {
    let root = tempfile::tempdir()?;
    let repo = root.path().join("repo");
    generate_v1_vault(&repo, SynthSpec { pages: 1, blocks_per_page: 10_000, seed: 3, ..Default::default() })?;
    let base = root.path().join("base.folio");
    {
        let mut s = Store::create(&base, StoreOptions::default())?;
        s.import_v1(&repo)?;
        s.checkpoint()?;
    }
    for pattern in ["same-spot-after", "same-spot-before", "enter-key"] {
        let db = root.path().join(format!("{pattern}.folio"));
        std::fs::copy(&base, &db)?;
        let mut s = Store::open(&db, StoreOptions::default())?;
        let (page, n) = s.largest_page()?.unwrap();
        let blocks = s.load_blocks(&page)?;
        let mid = n as usize / 2;
        let (m, m1) = (blocks[mid].id.clone(), blocks[mid + 1].id.clone());
        let ops0 = s.counts()?.ops;
        let t = Instant::now();
        let mut last = m.clone();
        for i in 0..1000 {
            let b = blk(&format!("new-{pattern}-{i}"));
            match pattern {
                "same-spot-after" => s.insert_block_between(&page, Some(&m), Some(&m1), &b)?,
                "same-spot-before" => s.insert_block_between(&page, None, Some(&m1), &b)?,
                _ => s.insert_block_between(&page, Some(&last), Some(&m1), &b)?,
            };
            if pattern != "same-spot-after" {
                last = b.id.clone();
            }
        }
        let el = t.elapsed();
        let keys = s.block_keys(&page)?;
        let maxlen = keys.iter().map(String::len).max().unwrap();
        assert!(keys.windows(2).all(|w| w[0] < w[1]));
        let ops = s.counts()?.ops - ops0;
        let (rows, extra) = rows_info(&s, n as u64);
        println!(
            "{pattern:<17} 1000 inserts into {n}-block page: {:>8.1} ms total ({:.0} us/insert), rebalances {}, rows re-keyed {rows}{extra}, ops rows {ops}, max key len {maxlen}",
            el.as_secs_f64() * 1e3,
            el.as_secs_f64() * 1e6 / 1000.0,
            s.rebalances,
        );
    }
    Ok(())
}

#[allow(unused_variables)]
fn rows_info(s: &Store, page_blocks: u64) -> (u64, &'static str) {
    // old code: every rebalance renumbers the whole page in two passes
    (s.rows_rekeyed, " (local windows, two-pass writes)")
}
