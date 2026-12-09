//! v1 (folio-core, files) vs v2 (folio-store, SQLite) benchmark.
//!
//!   ./x.ps1 run -p folio-store --release --example bench
//!   ... -- --only synth|replica|real      (default: all available)
//!
//! Works ONLY on temp copies. The real vault named "StressTest" (if present
//! under %APPDATA%/Folio/folio_vaults) is copied read-only into a temp dir;
//! nothing from real data (titles, text, snippets, query words) is printed,
//! only counts, lengths and timings.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use anyhow::Result;
use folio_core::{Block, PageMeta, Vault, default_vaults_dir, discover_vaults};
use folio_store::synth::{SynthSpec, generate_v1_vault, tree_bytes};
use folio_store::{Store, StoreOptions, Synchronous, file_sizes};

// ------------------------------------------------------------------ helpers

fn copy_dir(src: &Path, dst: &Path) -> Result<()> {
    fs::create_dir_all(dst)?;
    for e in fs::read_dir(src)?.flatten() {
        let to = dst.join(e.file_name());
        if e.path().is_dir() {
            copy_dir(&e.path(), &to)?;
        } else {
            fs::copy(e.path(), &to)?;
        }
    }
    Ok(())
}

fn rm_db(p: &Path) {
    for s in ["", "-wal", "-shm"] {
        let mut q = p.as_os_str().to_owned();
        q.push(s);
        let _ = fs::remove_file(PathBuf::from(q));
    }
}

fn total((a, b, c): (u64, u64, u64)) -> u64 {
    a + b + c
}

fn mb(b: u64) -> String {
    if b >= 1 << 20 {
        format!("{:.1} MB", b as f64 / 1048576.0)
    } else {
        format!("{:.1} KB", b as f64 / 1024.0)
    }
}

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

fn trip(v: &[Duration]) -> String {
    if v.is_empty() {
        return "-".into();
    }
    let mut s = v.to_vec();
    s.sort();
    format!("{} / {} / {}", dur(s[0]), dur(s[s.len() / 2]), dur(s[s.len() - 1]))
}

fn pct(v: &[Duration], p: f64) -> Duration {
    let mut s = v.to_vec();
    s.sort();
    s[(((s.len() - 1) as f64) * p).round() as usize]
}

fn timed<T>(f: impl FnOnce() -> T) -> (Duration, T) {
    let t = Instant::now();
    let v = f();
    (t.elapsed(), v)
}

/// `f` returns the duration of the part it wants measured.
fn bench(warm: usize, iters: usize, mut f: impl FnMut(usize) -> Duration) -> Vec<Duration> {
    for i in 0..warm {
        f(i);
    }
    (0..iters).map(|i| f(warm + i)).collect()
}

struct Table {
    rows: Vec<[String; 4]>,
}

impl Table {
    fn new() -> Self {
        Self { rows: vec![["test (min / median / max)".into(), "v1 files".into(), "v2 sqlite NORMAL".into(), "v2 sqlite FULL".into()]] }
    }
    fn row(&mut self, name: &str, a: String, b: String, c: String) {
        self.rows.push([name.into(), a, b, c]);
    }
    fn print(&self) {
        let w: Vec<usize> = (0..4).map(|i| self.rows.iter().map(|r| r[i].chars().count()).max().unwrap()).collect();
        for (n, r) in self.rows.iter().enumerate() {
            let line: Vec<String> = (0..4).map(|i| format!("{:<width$}", r[i], width = w[i])).collect();
            println!("| {} |", line.join(" | "));
            if n == 0 {
                let sep: Vec<String> = w.iter().map(|&x| "-".repeat(x)).collect();
                println!("|-{}-|", sep.join("-|-"));
            }
        }
    }
}

fn page_dir(repo: &Path, id: &str) -> PathBuf {
    let p: String = if id.chars().count() >= 2 { id.chars().take(2).collect() } else { "xx".into() };
    repo.join("pages").join(p).join(id)
}

fn opts(s: Synchronous) -> StoreOptions {
    StoreOptions { synchronous: s, ..Default::default() }
}

// ------------------------------------------------------------ query choice

/// Words / phrase chosen by frequency. Only lengths and hit counts get printed.
fn choose_queries(db: &Path) -> Result<(String, String, String)> {
    let conn = rusqlite::Connection::open_with_flags(db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let mut st = conn.prepare("SELECT text FROM blocks b JOIN pages p ON p.id = b.page_id WHERE p.trashed_at IS NULL")?;
    let mut df: HashMap<String, u32> = HashMap::new();
    let mut bg: HashMap<(String, String), u32> = HashMap::new();
    let mut q = st.query([])?;
    while let Some(r) = q.next()? {
        let text: String = r.get(0)?;
        let toks: Vec<Option<String>> = text
            .split_whitespace()
            .map(|t| (t.chars().count() >= 4 && t.chars().all(char::is_alphabetic)).then(|| t.to_lowercase()))
            .collect();
        let mut seen: HashSet<&str> = HashSet::new();
        for t in toks.iter().flatten() {
            if seen.insert(t.as_str()) {
                *df.entry(t.clone()).or_default() += 1;
            }
        }
        for w in toks.windows(2) {
            if let [Some(a), Some(b)] = w {
                *bg.entry((a.clone(), b.clone())).or_default() += 1;
            }
        }
    }
    let common = df.iter().max_by(|a, b| a.1.cmp(b.1).then_with(|| b.0.cmp(a.0))).map(|x| x.0.clone()).unwrap_or_default();
    let rare = df
        .iter()
        .filter(|(_, c)| **c >= 2)
        .min_by(|a, b| (*a.1 as i64 - 3).abs().cmp(&(*b.1 as i64 - 3).abs()).then_with(|| a.0.cmp(b.0)))
        .map(|x| x.0.clone())
        .unwrap_or_else(|| common.clone());
    let phrase = bg
        .iter()
        .max_by(|a, b| a.1.cmp(b.1).then_with(|| b.0.cmp(a.0)))
        .map(|((a, b), _)| format!("{a} {b}"))
        .unwrap_or_else(|| common.clone());
    Ok((common, rare, phrase))
}

// ------------------------------------------------------------- the dataset

fn run_dataset(label: &str, repo: &Path, work: &Path, exe: &Path) -> Result<()> {
    println!("\n==================== {label} ====================");
    let v1_bytes = tree_bytes(repo);
    let tree_json_bytes = fs::metadata(repo.join("tree.json")).map(|m| m.len()).unwrap_or(0);
    let mut t = Table::new();

    // ---- 1. import
    let n_imp = if v1_bytes > 100 << 20 { 3 } else { 5 };
    let mut imp = Vec::new();
    let mut report = None;
    let base = work.join("base.folio");
    let mut sizes_before_ckpt = (0, 0, 0);
    let mut ckpt_time = Duration::ZERO;
    for k in 0..=n_imp {
        let db = work.join(format!("imp{k}.folio"));
        let (d, r) = timed(|| -> Result<_> {
            let mut s = Store::create(&db, opts(Synchronous::Normal))?;
            let rep = s.import_v1(repo)?;
            Ok((rep, s))
        });
        let (rep, s) = r?;
        if k > 0 {
            imp.push(d);
        }
        if k == n_imp {
            sizes_before_ckpt = s.file_sizes();
            report = Some(rep);
            ckpt_time = timed(|| s.checkpoint().unwrap()).0;
            drop(s);
            rm_db(&base);
            fs::rename(&db, &base)?;
            rm_db(&db);
        } else {
            drop(s);
            rm_db(&db);
        }
    }    let rep = report.unwrap();
    println!(
        "dataset: {} pages, {} blocks (import: {} pages failed to load, {} empty/duplicate block ids, tree.json {}); v1 size on disk {} (tree.json {})",
        rep.pages, rep.blocks, rep.pages_load_failed, rep.duplicate_or_empty_block_ids,
        if rep.tree_json_unreadable { "UNREADABLE" } else { "ok" },
        mb(v1_bytes), mb(tree_json_bytes)
    );
    t.row("1 import v1 -> v2 (create+import)", "-".into(), trip(&imp), "-".into());
    let (page_id, page_blocks) = {
        let s = Store::open(&base, opts(Synchronous::Normal))?;
        s.largest_page()?.unwrap()
    };
    let base_size = fs::metadata(&base)?.len();
    {
        let s = Store::open(&base, opts(Synchronous::Normal))?;
        let by = |n: &[&str]| s.object_bytes(n).map(|b| mb(b as u64)).unwrap_or("n/a".into());
        println!(
            "v2 size: {} right after import incl. WAL (main {} + wal {} + shm {}); {} after checkpoint = {:.2}x v1",
            mb(total(sizes_before_ckpt)), mb(sizes_before_ckpt.0), mb(sizes_before_ckpt.1), mb(sizes_before_ckpt.2),
            mb(base_size), base_size as f64 / v1_bytes as f64
        );
        println!("checkpoint(TRUNCATE) after import took {}", dur(ckpt_time));
        println!(
            "v2 breakdown: blocks+indexes {}, fts(blocks) {}, fts(pages) {}, pages+indexes {}, ops+index {}",
            by(&["blocks", "blocks_page_ord", "blocks_page_id", "sqlite_autoindex_blocks_1"]),
            by(&["blocks_fts_data", "blocks_fts_idx", "blocks_fts_docsize", "blocks_fts_config"]),
            by(&["pages_fts_data", "pages_fts_idx", "pages_fts_docsize", "pages_fts_config"]),
            by(&["pages", "pages_parent", "sqlite_autoindex_pages_1"]),
            by(&["ops", "ops_page"]),
        );
        println!("largest page: {page_blocks} blocks");
    }

    // ---- 2. open + tree
    let v1_tree = bench(2, 10, |_| {
        timed(|| {
            let v = Vault::open(repo).unwrap();
            let _ = v.page_tree().map(|t| t.len());
        })
        .0
    });
    let v1_tree_ok = Vault::open(repo)?.page_tree();
    let v2_open_tree = bench(2, 10, |_| {
        timed(|| {
            let s = Store::open(&base, opts(Synchronous::Normal)).unwrap();
            s.page_tree().unwrap().len()
        })
        .0
    });
    let v2_open_only = bench(2, 10, |_| timed(|| Store::open(&base, opts(Synchronous::Normal)).unwrap()).0);
    let s = Store::open(&base, opts(Synchronous::Normal))?;
    let v2_tree = bench(2, 10, |_| timed(|| s.page_tree().unwrap()).0);
    let tree_same = match &v1_tree_ok {
        Ok(a) => {
            let b = s.page_tree()?;
            format!("v2 tree == v1 tree: {}", a.len() == b.len() && a.iter().zip(&b).all(|(x, y)| x.meta.id == y.meta.id && x.depth == y.depth))
        }
        Err(_) => "v1 page_tree() returned an error".to_string(),
    };
    println!("{tree_same} ({} live pages in v1)", v1_tree_ok.as_ref().map(|t| t.len()).unwrap_or(0));
    t.row("2 open + page tree", trip(&v1_tree), trip(&v2_open_tree), "(same)".into());
    t.row("  of which: open store only", "-".into(), trip(&v2_open_only), "".into());
    t.row("  of which: page tree only (warm conn)", "-".into(), trip(&v2_tree), "".into());

    // ---- 3. load largest page
    let v1v = Vault::open(repo)?;
    let v1_load = bench(3, 30, |_| timed(|| v1v.load_blocks(&page_id).unwrap().len()).0);
    let v2_load = bench(3, 30, |_| timed(|| s.load_blocks(&page_id).unwrap().len()).0);
    let blocks0: Vec<Block> = s.load_blocks(&page_id)?;
    println!("largest page identical in v1 and v2: {}", v1v.load_blocks(&page_id)? == blocks0);
    t.row("3 load largest page", trip(&v1_load), trip(&v2_load), "(same)".into());
    drop(s);

    // v1 writable copy for write benchmarks
    let v1w_repo = work.join("v1w");
    copy_dir(repo, &v1w_repo)?;
    let v1w = Vault::open_writable(&v1w_repo)?;
    let n = blocks0.len();
    let target = n / 2;
    let target_id = blocks0[target].id.clone();
    let base_text = blocks0[target].text.clone();

    // ---- 4. one-block edit
    let mut b1 = blocks0.clone();
    let v1_edit = bench(3, 30, |i| {
        b1[target].text = format!("{base_text} edit{i}");
        timed(|| v1w.save_blocks(&page_id, &b1).unwrap()).0
    });
    let mut edit = [Vec::new(), Vec::new()];
    for (k, sync) in [Synchronous::Normal, Synchronous::Full].into_iter().enumerate() {
        let db = work.join(format!("edit{k}.folio"));
        rm_db(&db);
        fs::copy(&base, &db)?;
        let mut s = Store::open(&db, opts(sync))?;
        edit[k] = bench(20, 300, |i| {
            timed(|| s.update_block_text(&page_id, &target_id, &format!("{base_text} edit{i}")).unwrap()).0
        });
        drop(s);
        rm_db(&db);
    }
    t.row("4 save edit of ONE block (v1: whole page)", trip(&v1_edit), trip(&edit[0]), trip(&edit[1]));

    // ---- 5. insert one block mid-page
    let mut ins = [Vec::new(), Vec::new()];
    let v1_ins = bench(3, 30, |i| {
        let mut b = blocks0.clone();
        let mut nb = b[target].clone();
        nb.id = format!("new{i}");
        b.insert(target + 1, nb);
        timed(|| v1w.save_blocks(&page_id, &b).unwrap()).0
    });
    for (k, sync) in [Synchronous::Normal, Synchronous::Full].into_iter().enumerate() {
        let db = work.join(format!("ins{k}.folio"));
        rm_db(&db);
        fs::copy(&base, &db)?;
        let mut s = Store::open(&db, opts(sync))?;
        ins[k] = bench(10, 100, |i| {
            let j = (target + i) % (n - 1);
            let mut nb = blocks0[j].clone();
            nb.id = format!("new{i}_{k}");
            timed(|| s.insert_block_between(&page_id, Some(&blocks0[j].id), Some(&blocks0[j + 1].id), &nb).unwrap()).0
        });
        println!("  insert mid-page ({sync:?}): {} key renumberings in {} inserts", s.rebalances, 110);
        drop(s);
        rm_db(&db);
    }
    t.row("5 insert 1 block mid-page", trip(&v1_ins), trip(&ins[0]), trip(&ins[1]));

    // ---- 6. 1,000 consecutive edits (typing, one save per pause)
    let typing: String = (0..1000).map(|i| (b'a' + (i % 26) as u8) as char).collect();
    // v1 (reset the page to base first, then measure directory growth)
    v1w.save_blocks(&page_id, &blocks0)?;
    let v1_before = tree_bytes(&v1w_repo);
    let mut b1 = blocks0.clone();
    let mut v1_lat = Vec::new();
    let (v1_total, _) = timed(|| {
        for i in 0..1000 {
            b1[target].text = format!("{base_text}{}", &typing[..=i]);
            v1_lat.push(timed(|| v1w.save_blocks(&page_id, &b1).unwrap()).0);
        }
    });
    let v1_after = tree_bytes(&v1w_repo);
    let mut tot = [Duration::ZERO; 2];
    let mut lat: [Vec<Duration>; 2] = [Vec::new(), Vec::new()];
    let mut growth = Vec::new();
    for (k, sync) in [Synchronous::Normal, Synchronous::Full].into_iter().enumerate() {
        let db = work.join(format!("typing{k}.folio"));
        rm_db(&db);
        fs::copy(&base, &db)?;
        let mut s = Store::open(&db, opts(sync))?;
        let sz0 = total(s.file_sizes());
        let ops0 = s.object_bytes(&["ops", "ops_page"]);
        let fts0 = s.object_bytes(&["blocks_fts_data", "blocks_fts_idx", "blocks_fts_docsize"]);
        let c0 = s.counts()?;
        let mut peak_wal = 0;
        let (d, _) = timed(|| {
            for i in 0..1000 {
                lat[k].push(timed(|| s.update_block_text(&page_id, &target_id, &format!("{base_text}{}", &typing[..=i])).unwrap()).0);
                if i % 50 == 0 {
                    peak_wal = peak_wal.max(file_sizes(&db).1);
                }
            }
        });
        tot[k] = d;
        let sz1 = total(s.file_sizes());
        let ops1 = s.object_bytes(&["ops", "ops_page"]);
        let fts1 = s.object_bytes(&["blocks_fts_data", "blocks_fts_idx", "blocks_fts_docsize"]);
        let c1 = s.counts()?;
        s.checkpoint()?;
        let sz2 = total(s.file_sizes());
        let ops2 = s.object_bytes(&["ops", "ops_page"]);
        let fts2 = s.object_bytes(&["blocks_fts_data", "blocks_fts_idx", "blocks_fts_docsize"]);
        let _ = (ops1, fts1);
        let nops = (c1.ops - c0.ops).max(1);
        let delta = |a: Option<i64>, b: Option<i64>| a.zip(b).map(|(a, b)| b - a);
        growth.push(format!(
            "  v2 {sync:?}: files {} -> {} after 1000 edits (peak WAL sampled {}) -> {} after checkpoint (+{}); ops rows +{} = {} per op (ops table+index), FTS index {:+} B per edit",
            mb(sz0), mb(sz1), mb(peak_wal), mb(sz2), mb(sz2.saturating_sub(sz0)), nops,
            delta(ops0, ops2).map(|b| format!("{:.0} B", b as f64 / nops as f64)).unwrap_or("n/a".into()),
            delta(fts0, fts2).map(|b| b / nops).unwrap_or(0)
        ));
        drop(s);
        rm_db(&db);
    }
    t.row("6a 1000 edits: total time", dur(v1_total), dur(tot[0]), dur(tot[1]));
    t.row("6b   per-edit latency", trip(&v1_lat), trip(&lat[0]), trip(&lat[1]));
    t.row(
        "6c   per-edit p99",
        dur(pct(&v1_lat, 0.99)),
        dur(pct(&lat[0], 0.99)),
        dur(pct(&lat[1], 0.99)),
    );
    println!(
        "typing growth: v1 directory {} -> {} ({:+} B; page rewritten in place, edited text grew by {} chars)",
        mb(v1_before), mb(v1_after), v1_after as i64 - v1_before as i64, typing.len()
    );
    for g in growth {
        println!("{g}");
    }

    // ---- 7. search
    let (common, rare, phrase) = choose_queries(&base)?;
    let metas: Vec<PageMeta> = Vault::open(repo)?.all_page_metas().into_iter().filter(|m| m.trashed_at.is_none()).collect();
    let v1v = Vault::open(repo)?;
    let s = Store::open(&base, opts(Synchronous::Normal))?;
    println!("search queries (by frequency; lengths only): common={} rare={} phrase={} chars", common.chars().count(), rare.chars().count(), phrase.chars().count());
    for (name, needle, fts) in [
        ("common word", common.clone(), common.clone()),
        ("rare word", rare.clone(), rare.clone()),
        ("two-word phrase", phrase.clone(), format!("\"{phrase}\"")),
    ] {
        let lc = needle.to_lowercase();
        let parse_scan = bench(1, 3, |_| {
            timed(|| {
                let mut hits = 0usize;
                for m in &metas {
                    for b in v1v.load_blocks(&m.id).unwrap_or_default() {
                        hits += b.text.to_lowercase().contains(&lc) as usize;
                    }
                }
                hits
            })
            .0
        });
        let raw_scan = bench(1, 3, |_| {
            timed(|| {
                let mut hits = 0usize;
                for m in &metas {
                    if let Ok(bytes) = fs::read(page_dir(repo, &m.id).join("blocks.jsonl")) {
                        hits += String::from_utf8_lossy(&bytes).to_lowercase().lines().filter(|l| l.contains(&lc)).count();
                    }
                }
                hits
            })
            .0
        });
        let scan_hits = metas.iter().map(|m| v1v.load_blocks(&m.id).unwrap_or_default().iter().filter(|b| b.text.to_lowercase().contains(&lc)).count()).sum::<usize>();
        let fts_t = bench(3, 30, |_| timed(|| s.search(&fts, 20).unwrap().len()).0);
        let fts_hits = s.search_count(&fts)?;
        t.row(
            &format!("7 search {name} ({scan_hits} scan / {fts_hits} fts hits)"),
            trip(&parse_scan),
            trip(&fts_t),
            "(same)".into(),
        );
        t.row("    v1 baseline: raw file scan, no JSON parse", trip(&raw_scan), "".into(), "".into());
    }    drop(s);

    // ---- 8. cold start (fresh process; OS file cache stays warm)
    let mut v1c = Vec::new();
    let mut v2c = Vec::new();
    let mut v2_in = Vec::new();
    let mut v1_in = Vec::new();
    for _ in 0..3 {
        let (d, o) = timed(|| Command::new(exe).arg("--cold-v1").arg(repo).output().unwrap());
        v1c.push(d);
        v1_in.push(parse_cold(&o.stdout));
        let (d, o) = timed(|| Command::new(exe).arg("--cold-v2").arg(&base).output().unwrap());
        v2c.push(d);
        v2_in.push(parse_cold(&o.stdout));
    }
    let v1_in: Vec<Duration> = v1_in;
    let v2_in: Vec<Duration> = v2_in;
    t.row("8 cold start, in-process (open + tree)", trip(&v1_in), trip(&v2_in), "(same)".into());
    t.row("8 cold start, wall incl. process spawn", trip(&v1c), trip(&v2c), "(same)".into());

    println!();
    t.print();
    Ok(())
}

fn parse_cold(stdout: &[u8]) -> Duration {
    let s = String::from_utf8_lossy(stdout);
    let us: u64 = s.split_whitespace().nth(1).and_then(|x| x.parse().ok()).unwrap_or(0);
    Duration::from_micros(us)
}

// --------------------------------------------------------------------- main

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("--cold-v2") => {
            let t0 = Instant::now();
            let s = Store::open(&args[2], opts(Synchronous::Normal))?;
            let t1 = t0.elapsed();
            let n = s.page_tree()?.len();
            println!("COLD {} {n} {}", t0.elapsed().as_micros(), t1.as_micros());
            return Ok(());
        }
        Some("--cold-v1") => {
            let t0 = Instant::now();
            let v = Vault::open(&args[2])?;
            let n = v.page_tree().map(|t| t.len()).unwrap_or(0);
            println!("COLD {} {n}", t0.elapsed().as_micros());
            return Ok(());
        }
        _ => {}
    }
    let only = args.iter().position(|a| a == "--only").and_then(|i| args.get(i + 1)).cloned();
    let want = |n: &str| only.as_deref().is_none_or(|o| o == n);

    let base_tmp = std::env::var_os("FOLIO_BENCH_TMP").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let root = tempfile::Builder::new().prefix("folio-bench-").tempdir_in(&base_tmp)?;
    let exe = std::env::current_exe()?;
    println!("folio-store benchmark; temp dir: {}", root.path().display());
    {
        let s = Store::create(root.path().join("probe.folio"), StoreOptions::default())?;
        println!("SQLite {} (bundled), FTS5 enabled: {}", s.sqlite_version()?, s.has_fts5()?);
    }

    // real "StressTest" vault (read-only source, copied to temp)
    if want("real") {
        let found = default_vaults_dir().and_then(|d| {
            discover_vaults(&d).into_iter().find(|r| Vault::open(r).ok().and_then(|v| v.display_name()).as_deref() == Some("StressTest"))
        });
        match found {
            Some(repo) => {
                let dst = root.path().join("real").join("repo");
                copy_dir(&repo, &dst)?;
                let w = root.path().join("real").join("work");
                fs::create_dir_all(&w)?;
                run_dataset("real vault \"StressTest\" (temp copy)", &dst, &w, &exe)?;
            }
            None => println!("\nreal vault named \"StressTest\" NOT FOUND under %APPDATA%/Folio/folio_vaults: skipped"),
        }
    }
    if want("replica") {
        let repo = root.path().join("replica").join("repo");
        let st = generate_v1_vault(
            &repo,
            SynthSpec { pages: 1069, blocks_per_page: 1, seed: 1069, big_page_blocks: 8101, extra_block_pct: 15, bloat_tree_json_bytes: 13 << 20 },
        )?;
        println!("\ngenerated StressTest-shaped synthetic vault: {} pages, {} blocks, {}", st.pages, st.blocks, mb(st.bytes));
        let w = root.path().join("replica").join("work");
        fs::create_dir_all(&w)?;
        run_dataset("StressTest replica (synthetic: 1069 pages, one 8101-block page, 13 MB tree.json with duplicate entries)", &repo, &w, &exe)?;
    }
    if want("synth") {
        let repo = root.path().join("synth").join("repo");
        let (d, st) = timed(|| generate_v1_vault(&repo, SynthSpec { pages: 5000, blocks_per_page: 40, seed: 5000, ..Default::default() }));
        let st = st?;
        println!("\ngenerated synthetic vault in {}: {} pages, {} blocks, {}", dur(d), st.pages, st.blocks, mb(st.bytes));
        let w = root.path().join("synth").join("work");
        fs::create_dir_all(&w)?;
        run_dataset("synthetic large (5000 pages x 40 blocks)", &repo, &w, &exe)?;
    }
    Ok(())
}
