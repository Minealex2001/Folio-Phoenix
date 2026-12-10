//! Plain vs encrypted notebook benchmark (synthetic data only, temp dir, deleted at the end).
//!
//!   ./x.ps1 run -p folio-store --release --example engine_bench -- plain
//!   ./x.ps1 run -p folio-store --release --example engine_bench -- encrypted
//!   ... -- plain --small        (20,000 blocks instead of 200,000; quick check)
//!
//! Workload: a notebook of ~200,000 blocks in 2,000 pages, one of them with 10,000 blocks.
//! Prints one machine-readable line per measurement: `RESULT <name> <value>`.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::Result;
use folio_store::synth::{SynthSpec, generate_v1_vault};
use folio_store::{SnapshotReason, Store, StoreOptions, Synchronous, file_sizes};

const PASSWORD: &str = "correct horse battery staple";

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1e3
}

fn median(mut v: Vec<Duration>) -> Duration {
    v.sort();
    v[v.len() / 2]
}

fn p99(mut v: Vec<Duration>) -> Duration {
    v.sort();
    v[((v.len() - 1) as f64 * 0.99) as usize]
}

fn res(name: &str, value: String) {
    println!("RESULT {name} = {value}");
}

fn opts() -> StoreOptions {
    StoreOptions { synchronous: Synchronous::Normal, ..Default::default() }
}

fn create(db: &Path, enc: bool) -> Result<Store> {
    if enc { Store::create_encrypted(db, opts(), PASSWORD) } else { Store::create(db, opts()) }
}

fn open(db: &Path, enc: bool) -> Result<Store> {
    if enc { Store::open_with_password(db, opts(), PASSWORD) } else { Store::open(db, opts()) }
}

fn total_dir(p: &Path) -> u64 {
    let mut t = 0;
    if let Ok(rd) = fs::read_dir(p) {
        for e in rd.flatten() {
            let m = e.metadata().unwrap();
            t += if m.is_dir() { total_dir(&e.path()) } else { m.len() };
        }
    }
    t
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let enc = args.iter().any(|a| a == "encrypted");
    let small = args.iter().any(|a| a == "--small");
    let root = tempfile::tempdir()?;
    let repo = root.path().join("repo");
    let (pages, per, big) = if small { (200, 95, 1_000) } else { (2000, 95, 10_000) };
    generate_v1_vault(&repo, SynthSpec { pages, blocks_per_page: per, big_page_blocks: big, seed: 11, ..Default::default() })?;
    let db = root.path().join("nb.folio");
    println!("mode: {}{}", if enc { "encrypted" } else { "plain" }, if small { " (small)" } else { "" });

    // create + import
    let t = Instant::now();
    let mut s = create(&db, enc)?;
    res("create_ms", format!("{:.1}", ms(t.elapsed())));
    let t = Instant::now();
    let rep = s.import_v1(&repo)?;
    res("import_ms", format!("{:.0}", ms(t.elapsed())));
    let c = s.counts()?;
    println!("pages {} blocks {} (imported {})", c.pages, c.blocks, rep.pages);
    let t = Instant::now();
    s.checkpoint()?;
    res("checkpoint_ms", format!("{:.0}", ms(t.elapsed())));
    drop(s);
    let (m, w, h) = file_sizes(&db);
    res("db_file_bytes", format!("{}", m + w + h));

    // open (median of 7)
    let opens: Vec<Duration> = (0..7)
        .map(|_| {
            let t = Instant::now();
            let s = open(&db, enc).unwrap();
            let e = t.elapsed();
            drop(s);
            e
        })
        .collect();
    res("open_median_ms", format!("{:.1}", ms(median(opens))));

    let mut s = open(&db, enc)?;
    let (big_page, n) = s.largest_page()?.unwrap();
    // page tree + page load
    let t = Instant::now();
    let tree = s.page_tree()?;
    res("page_tree_ms", format!("{:.1} ({} entries)", ms(t.elapsed()), tree.len()));
    let loads: Vec<Duration> = (0..5)
        .map(|_| {
            let t = Instant::now();
            let b = s.load_blocks(&big_page).unwrap();
            assert_eq!(b.len() as i64, n);
            t.elapsed()
        })
        .collect();
    res("load_big_page_median_ms", format!("{:.1} ({n} blocks)", ms(median(loads))));
    let small_page = tree.iter().find(|e| e.meta.id != big_page).unwrap().meta.id.clone();
    let loads: Vec<Duration> = (0..30)
        .map(|_| {
            let t = Instant::now();
            s.load_blocks(&small_page).unwrap();
            t.elapsed()
        })
        .collect();
    res("load_small_page_median_ms", format!("{:.2}", ms(median(loads))));

    // per-edit write
    let blocks = s.load_blocks(&big_page)?;
    let mut lat = Vec::new();
    for i in 0..1000 {
        let b = &blocks[(i * 7) % blocks.len()];
        let t = Instant::now();
        s.update_block_text(&big_page, &b.id, &format!("{} edit {i}", b.text))?;
        lat.push(t.elapsed());
    }
    res("edit_median_us", format!("{:.0}", median(lat.clone()).as_secs_f64() * 1e6));
    res("edit_p99_us", format!("{:.0}", p99(lat).as_secs_f64() * 1e6));

    // search
    let word = {
        let w: Vec<&str> = blocks[100].text.split_whitespace().collect();
        w.first().map(|x| x.trim_matches(|c: char| !c.is_alphanumeric()).to_string()).unwrap_or_default()
    };
    let word = if word.is_empty() { "ba".to_string() } else { word };
    let q: Vec<Duration> = (0..9)
        .map(|_| {
            let t = Instant::now();
            s.search(&word, 50).unwrap();
            t.elapsed()
        })
        .collect();
    res("search_median_ms", format!("{:.2}", ms(median(q))));

    // snapshot of the 10k page
    let t = Instant::now();
    s.create_snapshot(&big_page, SnapshotReason::Manual, None)?;
    res("snapshot_first_ms", format!("{:.1}", ms(t.elapsed())));
    s.update_block_text(&big_page, &blocks[5].id, "changed once more")?;
    let t = Instant::now();
    s.create_snapshot(&big_page, SnapshotReason::Manual, None)?;
    res("snapshot_second_ms", format!("{:.1}", ms(t.elapsed())));

    // 100 MB attachment
    let att = root.path().join("big.bin");
    {
        let mut f = File::create(&att)?;
        let mut x = 0x1234_5678_9abc_def0u64;
        let mut buf = vec![0u8; 1 << 20];
        for _ in 0..100 {
            for c in buf.chunks_mut(8) {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                let b = x.to_le_bytes();
                c.copy_from_slice(&b[..c.len()]);
            }
            f.write_all(&buf)?;
        }
    }
    let t = Instant::now();
    let info = s.add_attachment_file(&att)?;
    res("attach_add_100mb_ms", format!("{:.0}", ms(t.elapsed())));
    let t = Instant::now();
    let mut r = s.open_attachment_reader(&info.hash)?;
    let mut total = 0u64;
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = r.read(&mut buf)?;
        if n == 0 {
            break;
        }
        total += n as u64;
    }
    assert_eq!(total, info.size);
    res("attach_read_100mb_ms", format!("{:.0}", ms(t.elapsed())));
    let t = Instant::now();
    let v = s.verify_attachments()?;
    assert!(v.is_ok());
    res("attach_verify_100mb_ms", format!("{:.0}", ms(t.elapsed())));
    res("attach_dir_bytes", format!("{}", total_dir(&s.attachments_dir())));

    s.checkpoint()?;
    drop(s);
    let (m, w, h) = file_sizes(&db);
    res("db_file_bytes_after", format!("{}", m + w + h));
    drop(File::open(&db)?);

    // in-place conversion of the whole notebook (plain mode only): `... -- plain convert`
    if !enc && args.iter().any(|a| a == "convert") {
        let s = Store::open(&db, opts())?;
        let t = Instant::now();
        let s = s.encrypt_notebook(PASSWORD)?;
        res("convert_encrypt_ms", format!("{:.0}", ms(t.elapsed())));
        let t = Instant::now();
        let s = s.decrypt_notebook(PASSWORD)?;
        res("convert_decrypt_ms", format!("{:.0}", ms(t.elapsed())));
        assert!(s.verify_attachments()?.is_ok());
    }
    Ok(())
}
