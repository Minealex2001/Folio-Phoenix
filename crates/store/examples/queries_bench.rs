//! Timings of the Home / Tasks queries on a synthetic 200,000-block notebook.
//!
//!   ./x.ps1 run -p folio-store --release --example queries_bench
//!   ... -- --pages 2000 --blocks 100 --edits 30000
//!
//! Builds a v1 vault with the synthetic generator, imports it into a temp
//! SQLite notebook, simulates edits (so the ops log has history) and prints
//! min / median / max of each query over several runs. Works only on temp files.

use std::time::{Duration, Instant};

use anyhow::Result;
use folio_store::queries::{days_from_civil, iso_date};
use folio_store::synth::{SynthSpec, generate_v1_vault};
use folio_store::{BlockPatch, Store, StoreOptions, Synchronous, TaskFilter};
use serde_json::{Map, json};

fn time<T>(label: &str, runs: usize, mut f: impl FnMut() -> T) -> T {
    let mut v: Vec<Duration> = Vec::new();
    let mut last = None;
    for _ in 0..runs {
        let t0 = Instant::now();
        last = Some(f());
        v.push(t0.elapsed());
    }
    v.sort();
    let ms = |d: Duration| d.as_secs_f64() * 1e3;
    println!("{label:<46} min {:>8.2} ms  median {:>8.2} ms  max {:>8.2} ms", ms(v[0]), ms(v[v.len() / 2]), ms(v[v.len() - 1]));
    last.unwrap()
}

fn main() -> Result<()> {
    let mut pages = 2000usize;
    let mut blocks = 100usize;
    let mut edits = 30_000usize;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let n = args.next().and_then(|v| v.parse().ok());
        match (a.as_str(), n) {
            ("--pages", Some(n)) => pages = n,
            ("--blocks", Some(n)) => blocks = n,
            ("--edits", Some(n)) => edits = n,
            _ => anyhow::bail!("usage: queries_bench [--pages N] [--blocks N] [--edits N]"),
        }
    }
    let dir = tempfile::tempdir_in(std::env::temp_dir())?;
    let repo = dir.path().join("repo");
    generate_v1_vault(&repo, SynthSpec { pages, blocks_per_page: blocks, seed: 11, ..Default::default() })?;
    let db = dir.path().join("n.db");
    let mut s = Store::create(&db, StoreOptions { synchronous: Synchronous::Off, ..Default::default() })?;
    let t0 = Instant::now();
    s.import_v1(&repo)?;
    let c = s.counts()?;
    println!("imported {} pages, {} blocks in {:.1} s", c.pages, c.blocks, t0.elapsed().as_secs_f64());

    // Edit history: random block texts, some checked todos, due dates on a few todos.
    let tree = s.page_tree()?;
    let mut rng = folio_store::synth::Rng(99);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis() as i64;
    let today = days_from_civil(2026, 12, 10);
    let t0 = Instant::now();
    let mut todos = Vec::new();
    for _ in 0..edits {
        let p = &tree[rng.below(tree.len())].meta.id;
        let bl = s.load_blocks(p)?;
        if bl.is_empty() {
            continue;
        }
        let b = &bl[rng.below(bl.len())];
        s.update_block_text(p, &b.id, "edited text")?;
        if b.kind == "todo" {
            todos.push((p.clone(), b.id.clone()));
        }
    }
    for (i, (p, b)) in todos.iter().enumerate().take(3000) {
        let mut extra = Map::new();
        extra.insert("dueDate".into(), json!(iso_date(today + (i as i64 % 21) - 7)));
        extra.insert("priority".into(), json!(["high", "medium", "low"][i % 3]));
        s.update_block_fields(p, b, &BlockPatch { extra: Some(extra), ..Default::default() })?;
    }
    // Spread the log over the last 60 days (ids stay in time order).
    let total = s.counts()?.ops;
    let step = 60 * 86_400_000 / total.max(1);
    let raw = rusqlite::Connection::open(&db)?;
    raw.execute("UPDATE ops SET ts = ?1 - (?2 - id) * ?3 WHERE id > 1", rusqlite::params![now, total, step])?;
    drop(raw);
    println!("simulated {} edits in {:.1} s; ops log: {} rows", edits, t0.elapsed().as_secs_f64(), total);
    drop(s);

    let s = Store::open(&db, StoreOptions { synchronous: Synchronous::Normal, ..Default::default() })?;
    let today_s = iso_date(today);
    let now_day = now / 86_400_000;
    let (y, m, _) = folio_store::queries::civil_from_days(now_day);
    let first = days_from_civil(y, m as i64, 1);
    println!("--- queries (warm, {} runs each) ---", 7);
    {
        let raw = rusqlite::Connection::open(&db)?;
        raw.pragma_update(None, "cache_size", -32768)?;
        time("floor: full scan of blocks, no match", 7, || raw.query_row("SELECT COUNT(*) FROM blocks WHERE kind = 'zzz'", [], |r| r.get::<_, i64>(0)).unwrap());
        time("floor: scan + read text, no match", 7, || raw.query_row("SELECT COUNT(*) FROM blocks WHERE kind = 'zzz' OR length(text) < 0", [], |r| r.get::<_, i64>(0)).unwrap());
    }
    let r = time("recent_pages(8)", 7, || s.recent_pages(8).unwrap());
    println!("    -> {} rows", r.len());
    let r = time("recent_pages(1000)", 7, || s.recent_pages(1000).unwrap());
    println!("    -> {} rows", r.len());
    let r = time("recent_activity(8)", 7, || s.recent_activity(8).unwrap());
    println!("    -> {} rows", r.len());
    let r = time("pages_edited_per_day(month)", 7, || s.pages_edited_per_day(first, 31, 3_600_000).unwrap());
    println!("    -> {} days with edits", r.len());
    time("count_pages_edited_between(today)", 7, || s.count_pages_edited_between(now_day * 86_400_000, (now_day + 1) * 86_400_000).unwrap());
    time("pages_edited_between(today, 20)", 7, || s.pages_edited_between(now_day * 86_400_000, (now_day + 1) * 86_400_000, 20).unwrap());
    let n = time("count_tasks(Open)", 7, || s.count_tasks(TaskFilter::Open, &today_s).unwrap());
    println!("    -> {n}");
    let n = time("count_tasks(All)", 7, || s.count_tasks(TaskFilter::All, &today_s).unwrap());
    println!("    -> {n}");
    let n = time("count_tasks(DueToday)  (reads the tasks)", 7, || s.count_tasks(TaskFilter::DueToday, &today_s).unwrap());
    println!("    -> {n}");
    let r = time("tasks(DueToday, limit 6)", 7, || s.tasks(TaskFilter::DueToday, &today_s, Some(6)).unwrap());
    println!("    -> {} rows", r.len());
    let r = time("tasks(Open, no limit)", 7, || s.tasks(TaskFilter::Open, &today_s, None).unwrap());
    println!("    -> {} rows", r.len());
    let r = time("tasks(All, no limit)", 7, || s.tasks(TaskFilter::All, &today_s, None).unwrap());
    println!("    -> {} rows", r.len());

    println!("--- same task queries with a partial index on blocks(kind) (not in the schema) ---");
    rusqlite::Connection::open(&db)?.execute_batch("CREATE INDEX blocks_task_kind ON blocks(kind) WHERE kind IN ('todo','task')")?;
    {
        let raw = rusqlite::Connection::open(&db)?;
        let mut st = raw.prepare("EXPLAIN QUERY PLAN SELECT b.id, b.page_id, p.title, b.kind, b.text, b.checked, b.extra FROM blocks b JOIN pages p ON p.id = b.page_id WHERE b.kind IN ('todo','task') AND p.trashed_at IS NULL ORDER BY b.seq")?;
        let rows: Vec<String> = st.query_map([], |r| r.get::<_, String>(3))?.collect::<Result<_, _>>()?;
        println!("plan: {rows:?}");
    }
    let n = time("count_tasks(Open) + index", 7, || s.count_tasks(TaskFilter::Open, &today_s).unwrap());
    println!("    -> {n}");
    let r = time("tasks(Open, no limit) + index", 7, || s.tasks(TaskFilter::Open, &today_s, None).unwrap());
    println!("    -> {} rows", r.len());
    println!("--- sparse tasks: 19 of 20 to-dos turned into paragraphs (about 0.5% of blocks), index dropped, then created ---");
    {
        let raw = rusqlite::Connection::open(&db)?;
        raw.execute_batch("DROP INDEX blocks_task_kind; UPDATE blocks SET kind = 'paragraph' WHERE kind = 'todo' AND seq % 20 <> 0;")?;
    }
    let n = time("count_tasks(Open), no index", 7, || s.count_tasks(TaskFilter::Open, &today_s).unwrap());
    println!("    -> {n}");
    let r = time("tasks(Open), no index", 7, || s.tasks(TaskFilter::Open, &today_s, None).unwrap());
    println!("    -> {} rows", r.len());
    rusqlite::Connection::open(&db)?.execute_batch("CREATE INDEX blocks_task_kind ON blocks(kind) WHERE kind IN ('todo','task')")?;
    let n = time("count_tasks(Open), with index", 7, || s.count_tasks(TaskFilter::Open, &today_s).unwrap());
    println!("    -> {n}");
    let r = time("tasks(Open), with index", 7, || s.tasks(TaskFilter::Open, &today_s, None).unwrap());
    println!("    -> {} rows", r.len());
    Ok(())
}
