//! Version history and attachments benchmark (same style as bench.rs).
//!
//!   ./x.ps1 run -p folio-store --release --example history_bench
//!
//! Works in a temp directory (FOLIO_BENCH_TMP overrides) that is deleted at the end.
//! Synthetic data only.

use std::fs::{self, File};
use std::io::Write;
use std::time::{Duration, Instant};

use anyhow::Result;
use folio_store::{Retention, SnapshotReason, Store, StoreOptions};

fn dur(d: Duration) -> String {
    let us = d.as_secs_f64() * 1e6;
    if us < 1000.0 {
        format!("{us:.0} us")
    } else if us < 1e6 {
        format!("{:.2} ms", us / 1e3)
    } else {
        format!("{:.2} s", us / 1e6)
    }
}

fn kb(b: u64) -> String {
    if b >= 1 << 20 { format!("{:.2} MB", b as f64 / 1048576.0) } else { format!("{:.1} KB", b as f64 / 1024.0) }
}

fn median(mut v: Vec<Duration>) -> Duration {
    v.sort();
    v[v.len() / 2]
}

fn make_page(s: &mut Store, n: usize) -> Result<String> {
    let p = s.create_page(None, "bench page")?;
    let keys = folio_store::order::spread(n);
    let id = p.id.clone();
    s.run_in_tx(|tx| {
        tx.execute("DELETE FROM blocks WHERE page_id = ?1", [&id])?;
        let mut ins = tx.prepare(
            "INSERT INTO blocks(id, page_id, ord, kind, text, depth) VALUES (?1,?2,?3,'paragraph',?4,0)",
        )?;
        let mut x = 0x9E3779B97F4A7C15u64;
        for i in 0..n {
            // ~60 chars of pseudo text per block
            let mut t = String::new();
            for _ in 0..8 {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                t.push_str(&format!("{:07x} ", x & 0xfffffff));
            }
            ins.execute(rusqlite::params![format!("b{i}"), id, keys[i], t])?;
        }
        Ok(())
    })?;
    Ok(p.id)
}

fn total(s: &Store) -> u64 {
    let (a, b, c) = s.file_sizes();
    a + b + c
}

fn main() -> Result<()> {
    let base = std::env::var_os("FOLIO_BENCH_TMP").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let root = tempfile::Builder::new().prefix("folio-hist-bench-").tempdir_in(&base)?;
    println!("history / attachments benchmark; temp dir: {}", root.path().display());

    // ------------------------------------------------------------ history
    let mut s = Store::create(root.path().join("h.folio"), StoreOptions::default())?;
    let n = 10_000;
    let page = make_page(&mut s, n)?;
    s.checkpoint()?;
    let base_size = total(&s);
    let page_bytes: u64 = s.load_blocks(&page)?.iter().map(|b| b.text.len() as u64 + 60).sum();
    println!("\npage: {n} blocks, ~{} of block data, database {} \n", kb(page_bytes), kb(base_size));

    let t = Instant::now();
    let first = s.create_snapshot(&page, SnapshotReason::Manual, None)?;
    let t_first = t.elapsed();
    let mut same = Vec::new();
    for _ in 0..5 {
        let t = Instant::now();
        s.create_snapshot(&page, SnapshotReason::Manual, None)?;
        same.push(t.elapsed());
    }
    let mut edit = Vec::new();
    for i in 0..10 {
        s.update_block_text(&page, &format!("b{}", 100 + i * 900), "edited")?;
        let t = Instant::now();
        s.create_snapshot(&page, SnapshotReason::Auto, None)?;
        edit.push(t.elapsed());
    }
    println!("snapshot of the {n}-block page");
    println!("  first (all chunks new):                 {}", dur(t_first));
    println!("  unchanged page (all chunks exist):      median {}", dur(median(same)));
    println!("  after one block edit (1 new chunk):     median {}", dur(median(edit)));
    let t = Instant::now();
    let snap = s.load_snapshot(first.id)?.unwrap();
    println!("  load_snapshot ({} blocks, hash-checked): {}", snap.blocks.len(), dur(t.elapsed()));
    let t = Instant::now();
    let d = s.diff_snapshot_to_current(first.id)?;
    println!("  diff snapshot vs current ({} changes):    {}", d.changes.len(), dur(t.elapsed()));
    let t = Instant::now();
    let r = s.restore_snapshot(first.id)?;
    println!(
        "  restore (inserted {} updated {} deleted {} rekeyed {}): {}",
        r.inserted, r.updated, r.deleted, r.rekeyed, dur(t.elapsed())
    );
    let t = Instant::now();
    s.load_blocks(&page)?;
    println!("  (for scale) load_blocks of the page:     {}", dur(t.elapsed()));

    // 100 snapshots with small edits in between, in a fresh database
    drop(s);
    let mut s = Store::create(root.path().join("h100.folio"), StoreOptions::default())?;
    let page = make_page(&mut s, n)?;
    s.checkpoint()?;
    let empty = total(&s);
    let mut lens = Vec::new();
    s.create_snapshot(&page, SnapshotReason::Manual, None)?;
    s.checkpoint()?;
    let after_first = total(&s);
    for i in 0..99usize {
        // 3 edits, 1 insert, 1 delete per round, spread over the page
        for k in 0..3 {
            s.update_block_text(&page, &format!("b{}", (i * 97 + k * 3001) % n), &format!("round {i} edit {k}"))?;
        }
        let ins = s.insert_block(&page, Some(&format!("b{}", (i * 53) % n)), None, &folio_core::Block {
            id: format!("n{i}"),
            kind: "paragraph".into(),
            text: format!("inserted in round {i}"),
            depth: 0,
            checked: None,
            extra: Default::default(),
        });
        let _ = ins?;
        s.delete_block(&page, &format!("b{}", (i * 31 + 5) % n))?;
        s.create_snapshot(&page, SnapshotReason::Auto, None)?;
        if i % 20 == 0 {
            s.checkpoint()?;
        }
        lens.push(0);
    }
    s.checkpoint()?;
    let end = total(&s);
    let history_bytes = s.object_bytes(&["history_chunks", "snapshots"]).unwrap_or(0) as i64;
    // the page edits themselves (ops log, blocks) also grow the file: measure it without snapshots
    println!("\n100 snapshots of the {n}-block page with 5 small edits between them");
    println!("  database before any snapshot:           {}", kb(empty));
    println!("  after snapshot #1 (the full page):      {}  (+{})", kb(after_first), kb(after_first - empty));
    println!("  after snapshot #100:                    {}  (+{} for 99 more, {} per snapshot)", kb(end), kb(end - after_first), kb((end - after_first) / 99));
    println!("  history tables (dbstat, incl. index):   {}", kb(history_bytes as u64));
    let t = Instant::now();
    let rep = s.prune_snapshots(Some(&page), &Retention { keep_all_ms: 0, max_age_ms: i64::MAX / 4, max_count: 10 })?;
    println!("  prune to 10 snapshots: deleted {} snapshots / {} chunks in {}", rep.snapshots_deleted, rep.chunks_deleted, dur(t.elapsed()));
    drop(s);

    // -------------------------------------------------------- attachments
    let mut s = Store::create(root.path().join("a.folio"), StoreOptions::default())?;
    let big = root.path().join("big.bin");
    {
        let mut f = File::create(&big)?;
        let mut x = 0x2545F4914F6CDD1Du64;
        let mut buf = vec![0u8; 1 << 20];
        for _ in 0..100 {
            for c in buf.chunks_mut(8) {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                c.copy_from_slice(&x.to_le_bytes()[..c.len()]);
            }
            f.write_all(&buf)?;
        }
        f.sync_all()?;
    }
    let size = fs::metadata(&big)?.len();
    println!("\nattachment of {} (generated in the temp dir)", kb(size));
    let t = Instant::now();
    let a = s.add_attachment_file(&big)?;
    let e = t.elapsed();
    println!("  add (stream, hash, fsync, rename):      {}  ({:.0} MB/s)", dur(e), size as f64 / 1048576.0 / e.as_secs_f64());
    let t = Instant::now();
    let b = s.add_attachment_file(&big)?;
    println!("  add the same file again (dedup):        {}  (same hash: {})", dur(t.elapsed()), a.hash == b.hash);
    let t = Instant::now();
    let v = s.verify_attachments()?;
    println!("  verify (re-hash {}):                 {}  ok={}", kb(v.bytes_hashed), dur(t.elapsed()), v.is_ok());
    let blobs = fs::read_dir(s.attachments_dir())?.count();
    println!("  files on disk besides shards: {}; blob stored once: {}", blobs.saturating_sub(1), s.list_attachments()?.len() == 1);
    let t = Instant::now();
    let small: Vec<Duration> = (0..200)
        .map(|i| {
            let t = Instant::now();
            s.add_attachment_bytes(format!("small attachment number {i}").as_bytes(), Some("s.txt"), None).unwrap();
            t.elapsed()
        })
        .collect();
    println!("  add a small (<100 B) attachment:        median {} ({} total for 200)", dur(median(small)), dur(t.elapsed()));
    drop(s);
    fs::remove_file(&big)?;
    println!("\ncleaning up {}", root.path().display());
    Ok(())
}
