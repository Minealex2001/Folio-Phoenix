use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use folio_core::{
    Block, PageMeta, Vault, blocks_to_jsonl, default_vaults_dir, discover_vaults, page_meta_to_canonical_json,
};
use folio_store::synth::{SynthSpec, generate_v1_vault};
use folio_store::{Store, StoreOptions, Synchronous};
use tempfile::TempDir;

fn new_store(dir: &TempDir) -> Store {
    Store::create(dir.path().join("nb.folio"), StoreOptions::default()).unwrap()
}

fn blk(id: &str, text: &str) -> Block {
    serde_json::from_value(serde_json::json!({"id": id, "type": "paragraph", "text": text})).unwrap()
}

fn assert_consistent(s: &Store) {
    let bad = s.check_consistency().unwrap();
    assert!(bad.is_empty(), "inconsistent: {bad:?}");
}

#[derive(Default, Debug)]
struct RoundTrip {
    pages: usize,
    blocks: usize,
    canonical_mismatch: Vec<String>,
    /// originals whose raw bytes differ from the canonical form (not a store problem)
    originals_not_canonical: usize,
    raw_mismatch: usize,
    load_failed: usize,
}

fn page_rel(id: &str) -> PathBuf {
    let p: String = if id.chars().count() >= 2 { id.chars().take(2).collect() } else { "xx".into() };
    Path::new("pages").join(p).join(id)
}

/// Import `src` into a store, export to `out`, compare per page.
fn round_trip(src: &Path, work: &Path) -> RoundTrip {
    let mut store = Store::create(work.join("rt.folio"), StoreOptions::default()).unwrap();
    let rep = store.import_v1(src).unwrap();
    assert_consistent(&store);
    let out = work.join("exported");
    store.export_v1(&out).unwrap();

    let v = Vault::open(src).unwrap();
    let mut rt = RoundTrip { pages: rep.pages, blocks: rep.blocks, load_failed: rep.pages_load_failed, ..Default::default() };
    let metas: HashMap<String, PageMeta> = v.all_page_metas().into_iter().map(|m| (m.id.clone(), m)).collect();
    assert_eq!(metas.len(), rep.pages);
    for (id, meta) in &metas {
        let rel = page_rel(id);
        // meta.json
        let want_meta = page_meta_to_canonical_json(meta);
        let got_meta = fs::read_to_string(out.join(&rel).join("meta.json")).unwrap();
        if want_meta != got_meta {
            rt.canonical_mismatch.push(format!("meta of page #{}", rt.canonical_mismatch.len()));
        }
        let orig_meta = fs::read(src.join(&rel).join("meta.json")).unwrap_or_default();
        if orig_meta != want_meta.as_bytes() {
            rt.originals_not_canonical += 1;
            if orig_meta != got_meta.as_bytes() {
                rt.raw_mismatch += 1;
            }
        }
        // blocks.jsonl
        let Ok(blocks) = v.load_blocks(id) else { continue };
        let want = blocks_to_jsonl(&blocks);
        let got = fs::read_to_string(out.join(&rel).join("blocks.jsonl")).unwrap_or_default();
        if want != got {
            rt.canonical_mismatch.push(format!("blocks of page #{}", rt.canonical_mismatch.len()));
        }
        let orig = fs::read(src.join(&rel).join("blocks.jsonl")).unwrap_or_default();
        if orig != want.as_bytes() {
            rt.originals_not_canonical += 1;
            if orig != got.as_bytes() {
                rt.raw_mismatch += 1;
            }
        }
        // the store itself returns the same blocks
        let mut from_store = store.load_blocks(id).unwrap();
        for b in &mut from_store {
            // ids replaced at import (empty / repeated in the v1 file) come back as the original
            if let Some(v1) = store.block_v1_id(id, &b.id).unwrap() {
                b.id = v1;
            }
        }
        if from_store != blocks {
            rt.canonical_mismatch.push(format!("store.load_blocks of page #{}", rt.canonical_mismatch.len()));
        }
    }
    // page tree: store, exported vault and source agree
    if let Ok(src_tree) = v.page_tree() {
        assert!(store.page_tree().unwrap() == src_tree, "store.page_tree != source page_tree");
        // (the canonical writer drops an empty emoji, so compare structure, not full metas)
        let shape = |t: Vec<folio_core::PageTreeEntry>| t.into_iter().map(|e| (e.meta.id, e.depth)).collect::<Vec<_>>();
        assert!(shape(Vault::open(&out).unwrap().page_tree().unwrap()) == shape(src_tree), "exported page_tree != source");
    }
    rt
}

// ------------------------------------------------------------------ basics

#[test]
fn bundled_sqlite_has_fts5() {
    let dir = TempDir::new().unwrap();
    let s = new_store(&dir);
    assert!(s.has_fts5().unwrap());
    println!("bundled SQLite {}", s.sqlite_version().unwrap());
    assert_eq!(s.schema_version().unwrap(), folio_store::schema::latest_version());
}

#[test]
fn reopen_is_idempotent_and_wal() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("a.folio");
    {
        let mut s = Store::create(&path, StoreOptions::default()).unwrap();
        s.create_page(None, "x").unwrap();
    }
    let s = Store::open(&path, StoreOptions { synchronous: Synchronous::Full, ..Default::default() }).unwrap();
    assert_eq!(s.counts().unwrap().pages, 1);
    let mode: String = s.conn_pragma("journal_mode");
    assert_eq!(mode, "wal");
}

trait PragmaExt {
    fn conn_pragma(&self, name: &str) -> String;
}
impl PragmaExt for Store {
    fn conn_pragma(&self, name: &str) -> String {
        let mut s = self.path().to_path_buf();
        let _ = &mut s;
        let c = rusqlite::Connection::open(self.path()).unwrap();
        c.query_row(&format!("PRAGMA {name}"), [], |r| r.get(0)).unwrap()
    }
}

// ------------------------------------------------------------- round trips

fn odd_vault(repo: &Path) {
    // hand-made v1 vault with the awkward cases: unknown fields, non-canonical
    // key order, BOM, CRLF, numeric ids/text, float depth, empty emoji, parent
    // cycles, trashed parent, missing parent, page without blocks.
    let w = |id: &str, meta: &str, blocks: Option<&str>| {
        let d = repo.join("pages").join(&id[..2]).join(id);
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("meta.json"), meta).unwrap();
        if let Some(b) = blocks {
            fs::write(d.join("blocks.jsonl"), b).unwrap();
        }
    };
    w("aaroot", r#"{"title":"Root","id":"aaroot","emoji":"","customThing":{"z":1,"a":[1,2.5,null]}}"#,
      Some("\u{feff}{\"type\":\"paragraph\",\"id\":\"b1\",\"text\":\"Caf\u{e9} \\u00e9 \\\"q\\\" \u{1f600}\",\"depth\":1.0,\"future\":{\"k\":[1,2]}}\r\n{\"id\":7,\"type\":\"todo\",\"text\":42,\"checked\":true}\r\n\r\n{\"id\":\"b1\",\"type\":\"divider\"}\n"));
    w("bbchild", r#"{"id":"bbchild","title":"Child","parentId":"aaroot"}"#, Some("{\"id\":\"c1\",\"type\":\"h1\",\"text\":\"Hi\",\"checked\":false}\n"));
    w("ccempty", r#"{"id":"ccempty","title":"Empty page","parentId":"aaroot","trashedAt":"2026-02-03T04:05:06.789Z"}"#, None);
    w("ddorph", r#"{"id":"ddorph","title":"Orphan","parentId":"nonexistent"}"#, Some("{\"id\":\"d1\",\"type\":\"paragraph\",\"text\":\"\"}\n"));
    w("eecycl1", r#"{"id":"eecycl1","title":"Cycle A","parentId":"eecycl2"}"#, None);
    w("eecycl2", r#"{"id":"eecycl2","title":"Cycle B","parentId":"eecycl1"}"#, None);
    w("ffunder", r#"{"id":"ffunder","title":"Under trashed","parentId":"ccempty"}"#, None);
    w("ggself", r#"{"id":"ggself","title":"Self","parentId":"ggself","trashedAt":12}"#, None);
    fs::write(
        repo.join("tree.json"),
        r#"{"":["ddorph","aaroot","aaroot","zzunknown"],"aaroot":["ccempty","bbchild"],"ccempty":["ffunder"]}"#,
    )
    .unwrap();
    fs::create_dir_all(repo.join("vault")).unwrap();
    fs::write(repo.join("vault").join("meta.json"), "{ \"displayName\": \"Odd\" }").unwrap();
}

#[test]
fn round_trip_odd_vault() {
    let dir = TempDir::new().unwrap();
    let src = dir.path().join("src");
    odd_vault(&src);
    let rt = round_trip(&src, dir.path());
    println!("{rt:?}");
    assert!(rt.canonical_mismatch.is_empty(), "{rt:?}");
    assert_eq!(rt.pages, 8);
    assert_eq!(rt.load_failed, 0);
    // vault/meta.json is restored verbatim
    assert_eq!(
        fs::read_to_string(dir.path().join("exported/vault/meta.json")).unwrap(),
        "{ \"displayName\": \"Odd\" }"
    );
}

#[test]
fn round_trip_synthetic_byte_identical() {
    let dir = TempDir::new().unwrap();
    let src = dir.path().join("src");
    let st = generate_v1_vault(&src, SynthSpec { pages: 300, blocks_per_page: 25, seed: 7, ..Default::default() }).unwrap();
    assert_eq!(st.blocks, 7500);
    let rt = round_trip(&src, dir.path());
    println!("{rt:?}");
    assert!(rt.canonical_mismatch.is_empty(), "{rt:?}");
    // synthetic files are written canonically, so even the raw bytes must match
    assert_eq!(rt.originals_not_canonical, 0);
    assert_eq!(rt.raw_mismatch, 0);
    assert_eq!(rt.pages, 300);
}

/// Copies of the user's real vaults (read-only source, copied to temp first).
#[test]
#[ignore = "reads %APPDATA%/Folio vaults (copied to a temp dir); run with --ignored"]
fn round_trip_real_vaults() {
    let Some(vaults) = default_vaults_dir() else { panic!("no vaults dir") };
    let repos = discover_vaults(&vaults);
    assert!(!repos.is_empty());
    for (n, repo) in repos.iter().enumerate() {
        let dir = TempDir::new().unwrap();
        let copy = dir.path().join("copy");
        copy_dir(repo, &copy);
        let rt = round_trip(&copy, dir.path());
        {
            let st = Store::open(dir.path().join("rt.folio"), StoreOptions::default()).unwrap();
            println!(
                "real vault #{n}: block ids replaced at import (empty/dup): {}, unique index ok: {}",
                st.replaced_block_ids().unwrap(),
                st.check_consistency().unwrap().is_empty()
            );
        }
        println!(
            "real vault #{n}: pages={} blocks={} canonical_mismatch={} originals_not_canonical={} raw_mismatch={} load_failed={}",
            rt.pages, rt.blocks, rt.canonical_mismatch.len(), rt.originals_not_canonical, rt.raw_mismatch, rt.load_failed
        );
        assert!(rt.canonical_mismatch.is_empty(), "vault #{n}: {:?}", rt.canonical_mismatch);
    }
}

fn copy_dir(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).unwrap();
    for e in fs::read_dir(src).unwrap().flatten() {
        let to = dst.join(e.file_name());
        if e.path().is_dir() {
            copy_dir(&e.path(), &to);
        } else {
            fs::copy(e.path(), &to).unwrap();
        }
    }
}

// ----------------------------------------------------------------- ordering

fn setup_page(s: &mut Store) -> String {
    let p = s.create_page(None, "ordering").unwrap();
    // page has block "<id>_b0"; add A and B after it
    let b0 = format!("{}_b0", p.id);
    s.insert_block_between(&p.id, Some(&b0), None, &blk("A", "a")).unwrap();
    s.insert_block_between(&p.id, Some("A"), None, &blk("B", "b")).unwrap();
    p.id
}

fn ids(s: &Store, page: &str) -> Vec<String> {
    s.load_blocks(page).unwrap().into_iter().map(|b| b.id).collect()
}

#[test]
fn order_basic_insert_move_delete_and_history() {
    let dir = TempDir::new().unwrap();
    let mut s = new_store(&dir);
    let page = setup_page(&mut s);
    let b0 = format!("{page}_b0");
    assert_eq!(ids(&s, &page), [b0.as_str(), "A", "B"]);

    s.insert_block_between(&page, Some("A"), Some("B"), &blk("X", "x")).unwrap();
    s.insert_block_between(&page, None, Some(&b0), &blk("FIRST", "f")).unwrap();
    s.insert_block_between(&page, Some("B"), None, &blk("LAST", "l")).unwrap();
    assert_eq!(ids(&s, &page), ["FIRST", b0.as_str(), "A", "X", "B", "LAST"]);

    s.move_block(&page, "LAST", None, Some("FIRST")).unwrap();
    s.move_block(&page, "A", Some("B"), None).unwrap();
    assert_eq!(ids(&s, &page), ["LAST", "FIRST", b0.as_str(), "X", "B", "A"]);

    assert!(s.update_block_text(&page, "X", "new text").unwrap());
    assert!(!s.update_block_text(&page, "nope", "z").unwrap());
    assert!(s.delete_block(&page, "FIRST").unwrap());
    assert!(!s.delete_block(&page, "FIRST").unwrap());
    assert_eq!(ids(&s, &page), ["LAST", b0.as_str(), "X", "B", "A"]);
    assert_eq!(s.load_blocks(&page).unwrap()[2].text, "new text");
    assert!(s.move_block(&page, "X", Some("X"), None).is_err());
    assert_consistent(&s);

    let h = s.page_history(&page, 100).unwrap();
    let kinds: Vec<&str> = h.iter().map(|o| o.kind.as_str()).collect();
    assert_eq!(
        kinds,
        ["block.delete", "block.text", "block.move", "block.move", "block.insert", "block.insert", "block.insert", "block.insert", "block.insert", "page.create"]
    );
    assert!(h.windows(2).all(|w| w[0].id > w[1].id)); // newest first
    assert_eq!(s.page_history(&page, 3).unwrap().len(), 3);
    assert_eq!(h[0].actor, "local");
    assert!(h[1].payload.as_deref().unwrap().contains("new text"));
}

/// One block per call; returns (id of the new block, rows re-keyed by that call).
fn ins(s: &mut Store, page: &str, prev: Option<&str>, next: Option<&str>, id: &str) -> usize {
    let r = s.insert_block(page, prev, next, &blk(id, "t")).unwrap();
    assert_eq!(r.id, id);
    r.rows_rekeyed
}

struct Pattern {
    max_key_len: usize,
    avg_key_len: f64,
    rebalances: u64,
    rows_rekeyed: u64,
    max_rows_per_rebalance: usize,
    page_len: usize,
}

/// `n` inserts of one access pattern into the standard 3-block page (b0, A, B).
/// `expected_before` / `expected_after`: the model is a list; each pattern says where
/// the new id lands. Checks exact order and key ordering/length, returns statistics.
fn run_pattern(name: &str, n: usize, mut step: impl FnMut(&mut Store, &str, usize, &mut Vec<String>) -> usize) -> Pattern {
    let dir = TempDir::new().unwrap();
    let mut s = new_store(&dir);
    let page = setup_page(&mut s); // b0, A, B
    let mut model = ids(&s, &page);
    let mut max_rows = 0;
    for i in 0..n {
        max_rows = max_rows.max(step(&mut s, &page, i, &mut model));
    }
    assert_eq!(ids(&s, &page), model, "{name}: order wrong");
    let keys = s.block_keys(&page).unwrap();
    assert_eq!(keys.len(), n + 3);
    assert!(keys.windows(2).all(|w| w[0] < w[1]), "{name}: keys not strictly increasing");
    assert!(keys.iter().all(|k| folio_store::order::is_valid_key(k)));
    let max_key_len = keys.iter().map(String::len).max().unwrap();
    let avg_key_len = keys.iter().map(String::len).sum::<usize>() as f64 / keys.len() as f64;
    assert!(max_key_len <= folio_store::order::MAX_KEY_LEN, "{name}: key of {max_key_len} chars");
    assert_consistent(&s);
    let p = Pattern { max_key_len, avg_key_len, rebalances: s.rebalances, rows_rekeyed: s.rows_rekeyed, max_rows_per_rebalance: max_rows, page_len: keys.len() };
    println!(
        "{name:<28} n={n}: max key len {}, avg {:.1}, rebalances {}, rows re-keyed {} (max {} per rebalance)",
        p.max_key_len, p.avg_key_len, p.rebalances, p.rows_rekeyed, p.max_rows_per_rebalance
    );
    p
}

/// 10,000 inserts at the same spot, in every direction. Order stays exact; keys stay
/// short; no rebalance ever touches anything near a whole page.
#[test]
fn order_10k_sequential_patterns() {
    let n = 10_000;
    // "insert right after A", A fixed: each new block lands before the previous one
    let p = run_pattern("after fixed block", n, |s, page, i, m| {
        let id = format!("n{i}");
        let r = ins(s, page, Some("A"), None, &id);
        m.insert(2, id);
        r
    });
    assert!(p.max_key_len <= 12 && p.rebalances == 0, "descending run must not need rebalances");
    // "insert right before B", B fixed: each new block lands after the previous one
    let p = run_pattern("before fixed block", n, |s, page, i, m| {
        let id = format!("n{i}");
        let r = ins(s, page, None, Some("B"), &id);
        let at = m.len() - 1;
        m.insert(at, id);
        r
    });
    assert!(p.max_key_len <= 12 && p.rebalances == 0);
    // append: after the last block / at the end (both spellings)
    let p = run_pattern("append after last block", n, |s, page, i, m| {
        let id = format!("n{i}");
        let last = m.last().unwrap().clone();
        let r = ins(s, page, Some(&last), None, &id);
        m.push(id);
        r
    });
    assert!(p.max_key_len <= 12 && p.rebalances == 0);
    let p = run_pattern("append at end (None, None)", n, |s, page, i, m| {
        let id = format!("n{i}");
        let r = ins(s, page, None, None, &id);
        m.push(id);
        r
    });
    assert!(p.max_key_len <= 12 && p.rebalances == 0);
    // prepend before the first block
    let p = run_pattern("prepend before first block", n, |s, page, i, m| {
        let id = format!("n{i}");
        let first = m[0].clone();
        let r = ins(s, page, None, Some(&first), &id);
        m.insert(0, id);
        r
    });
    assert!(p.max_key_len <= 12 && p.rebalances == 0);
    // Enter-key typing in the middle: always after the block inserted last, B fixed after it
    let p = run_pattern("after previously inserted", n, |s, page, i, m| {
        let id = format!("n{i}");
        let prev = if i == 0 { "A".to_string() } else { format!("n{}", i - 1) };
        let r = ins(s, page, Some(&prev), Some("B"), &id);
        let at = m.iter().position(|x| *x == prev).unwrap() + 1;
        m.insert(at, id);
        r
    });
    assert!(p.max_key_len <= 12 && p.rebalances == 0);
    // mirror: always before the block inserted last, A fixed before it
    let p = run_pattern("before previously inserted", n, |s, page, i, m| {
        let id = format!("n{i}");
        let next = if i == 0 { "B".to_string() } else { format!("n{}", i - 1) };
        let r = ins(s, page, Some("A"), Some(&next), &id);
        let at = m.iter().position(|x| *x == next).unwrap();
        m.insert(at, id);
        r
    });
    assert!(p.max_key_len <= 12 && p.rebalances == 0);
}

/// The adversarial case no counter can help with: always split the gap between the two
/// most recent inserts, alternating sides. Keys must still stay bounded, and every
/// rebalance must be local.
#[test]
fn order_10k_zigzag_rebalances_are_local() {
    let n = 10_000;
    let mut gap: (String, String) = ("A".into(), "B".into());
    let mut flip = false;
    let p = run_pattern("zigzag (adversarial)", n, |s, page, i, m| {
        let id = format!("n{i}");
        let r = ins(s, page, Some(&gap.0), Some(&gap.1), &id);
        let at = m.iter().position(|x| *x == gap.1).unwrap();
        m.insert(at, id.clone());
        if flip {
            gap.0 = id;
        } else {
            gap.1 = id;
        }
        flip = !flip;
        r
    });
    assert!(p.rebalances > 0, "the adversarial pattern is expected to need local rebalances");
    // In this test every one of the 10,000 inserts piles into one gap, so by the end the
    // "hot spot" is most of the page; the window never exceeds half of it, and the average
    // cost stays a few rows per insert (a whole-page renumbering every ~250 inserts cost 10,000).
    assert!(p.max_rows_per_rebalance * 2 <= p.page_len, "{} rows in one rebalance", p.max_rows_per_rebalance);
    assert!(p.rows_rekeyed < 6 * n as u64, "amortised cost {} rows/insert", p.rows_rekeyed as f64 / n as f64);
}

/// A rebalance in the middle of a big page leaves every other block's key alone and is logged.
#[test]
fn rebalance_is_local_and_logged() {
    let dir = TempDir::new().unwrap();
    let mut s = new_store(&dir);
    let page = s.create_page(None, "big").unwrap().id;
    let b0 = format!("{page}_b0");
    let mut prev = b0.clone();
    for i in 0..3000 {
        let id = format!("k{i}");
        ins(&mut s, &page, Some(&prev), None, &id);
        prev = id;
    }
    let before = s.block_keys(&page).unwrap();
    let blocks = ids(&s, &page);
    let (lo, hi) = (blocks[1500].clone(), blocks[1501].clone());
    // zigzag in one gap until a rebalance happens
    let mut gap = (lo.clone(), hi.clone());
    let mut flip = false;
    let mut n = 0;
    while s.rebalances == 0 {
        let id = format!("z{n}");
        ins(&mut s, &page, Some(&gap.0), Some(&gap.1), &id);
        if flip { gap.0 = id } else { gap.1 = id }
        flip = !flip;
        n += 1;
        assert!(n < 2000, "no rebalance after {n} zigzag inserts");
    }
    let after = s.block_keys(&page).unwrap();
    let after_ids = ids(&s, &page);
    // blocks far from the hot spot keep their keys exactly
    let by_id_before: HashMap<&String, &String> = blocks.iter().zip(&before).collect();
    let mut changed = 0;
    for (id, key) in after_ids.iter().zip(&after) {
        if let Some(old) = by_id_before.get(id) {
            changed += usize::from(*old != key);
        }
    }
    assert!(s.rows_rekeyed as usize >= changed && (s.rows_rekeyed as usize) < 300, "re-keyed {}", s.rows_rekeyed);
    assert!(changed < 300, "{changed} old blocks changed keys");
    for (i, id) in blocks.iter().enumerate() {
        if i < 1400 || i > 1600 {
            let pos = after_ids.iter().position(|x| x == id).unwrap();
            assert_eq!(&after[pos], &before[i], "block {i} far from the hot spot was re-keyed");
        }
    }
    let h = s.page_history(&page, 1000).unwrap();
    let rb: Vec<_> = h.iter().filter(|o| o.kind == "page.rebalance").collect();
    assert_eq!(rb.len() as u64, s.rebalances);
    assert!(rb[0].payload.as_deref().unwrap().contains("\"blocks\""));
    assert_consistent(&s);
}

/// Random inserts and moves (with runs mixed in) against a model: 20,000 operations.
#[test]
fn order_random_ops_match_model() {
    let dir = TempDir::new().unwrap();
    let mut s = new_store(&dir);
    let page = s.create_page(None, "rand").unwrap().id;
    let mut model: Vec<String> = vec![format!("{page}_b0")];
    let mut seed = 99u64;
    let mut last_pos: Option<usize> = None;
    let mut max_rows = 0;
    for i in 0..20_000 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let r = (seed >> 33) as usize;
        // 40% right after the previous insert, 15% right before it, else anywhere (index = insert position)
        let pos = match (r % 100, last_pos) {
            (0..=39, Some(p)) => (p + 1).min(model.len()),
            (40..=54, Some(p)) => p.min(model.len()),
            _ => (seed >> 20) as usize % (model.len() + 1),
        };
        let id = format!("r{i}");
        let prev = (pos > 0).then(|| model[pos - 1].clone());
        let next = model.get(pos).cloned();
        max_rows = max_rows.max(ins(&mut s, &page, prev.as_deref(), next.as_deref(), &id));
        model.insert(pos, id);
        last_pos = Some(pos);
        if i % 5 == 0 && model.len() > 3 {
            let from = (seed >> 40) as usize % model.len();
            let mv = model.remove(from);
            let to = (seed >> 10) as usize % (model.len() + 1);
            let prev = (to > 0).then(|| model[to - 1].clone());
            let next = model.get(to).cloned();
            s.move_block(&page, &mv, prev.as_deref(), next.as_deref()).unwrap();
            model.insert(to, mv);
            last_pos = None;
        }
    }
    assert_eq!(ids(&s, &page), model);
    let keys = s.block_keys(&page).unwrap();
    assert!(keys.windows(2).all(|w| w[0] < w[1]));
    assert!(keys.iter().all(|k| k.len() <= folio_store::order::MAX_KEY_LEN));
    println!(
        "20k random ops: {} blocks, max key len {}, rebalances {}, rows re-keyed {}, max rows in one rebalance {max_rows}",
        keys.len(), keys.iter().map(String::len).max().unwrap(), s.rebalances, s.rows_rekeyed
    );
    assert!(max_rows < keys.len() / 10);
    assert_consistent(&s);
}

/// Jitter is deterministic under a seed and never breaks ordering.
#[test]
fn order_jitter_is_deterministic() {
    let run = |seed: Option<u64>| {
        let dir = TempDir::new().unwrap();
        let mut s = new_store(&dir);
        s.set_key_jitter(seed);
        let page = setup_page(&mut s);
        let mut model = ids(&s, &page);
        let mut x = 3u64;
        for i in 0..800 {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let pos = (x >> 33) as usize % (model.len() + 1);
            let prev = (pos > 0).then(|| model[pos - 1].clone());
            let next = model.get(pos).cloned();
            let id = format!("j{i}");
            ins(&mut s, &page, prev.as_deref(), next.as_deref(), &id);
            model.insert(pos, id);
        }
        assert_eq!(ids(&s, &page), model);
        s.block_keys(&page).unwrap()
    };
    assert_eq!(run(Some(7)), run(Some(7)));
    assert_ne!(run(Some(7)), run(Some(8)));
    assert_ne!(run(Some(7)), run(None));
}

// ------------------------------------------------------------------ search

fn blocks_of_hits(s: &Store, q: &str) -> Vec<String> {
    let mut v: Vec<String> = s.search(q, 50).unwrap().into_iter().filter_map(|h| h.block_id).collect();
    v.sort();
    v
}

#[test]
fn search_accents_case_trash_and_titles() {
    let dir = TempDir::new().unwrap();
    let mut s = new_store(&dir);
    let p1 = s.create_page(None, "Café del Mar").unwrap().id;
    let p2 = s.create_page(None, "Other").unwrap().id;
    let p3 = s.create_page(Some(&p2), "Child of other").unwrap().id;
    s.insert_block_between(&p1, None, None, &blk("t1", "Un résumé naïve sobre el CAFÉ de Bogotá")).unwrap();
    s.insert_block_between(&p1, None, None, &blk("t2", "senor y señor, ÜBER cool")).unwrap();
    s.insert_block_between(&p2, None, None, &blk("t3", "plain cafe without accent")).unwrap();
    s.insert_block_between(&p3, None, None, &blk("t4", "cafe inside child page")).unwrap();

    assert_eq!(blocks_of_hits(&s, "cafe"), ["t1", "t3", "t4"]);
    assert_eq!(blocks_of_hits(&s, "CAFÉ"), ["t1", "t3", "t4"]);
    assert_eq!(blocks_of_hits(&s, "resume naive"), ["t1"]);
    assert_eq!(blocks_of_hits(&s, "senor"), ["t2"]); // matches both señor and senor
    assert_eq!(blocks_of_hits(&s, "uber"), ["t2"]);
    assert_eq!(blocks_of_hits(&s, "\"plain cafe\""), ["t3"]);
    assert_eq!(blocks_of_hits(&s, "caf*"), ["t1", "t3", "t4"]);
    assert!(blocks_of_hits(&s, "nonexistentword").is_empty());
    assert!(blocks_of_hits(&s, "").is_empty());
    assert!(blocks_of_hits(&s, "\"unbalanced NEAR( AND").is_empty());
    assert_eq!(s.search_count("cafe").unwrap(), 3);

    // title hit comes first and has no block id
    let hits = s.search("cafe", 50).unwrap();
    assert_eq!(hits[0].page_id, p1);
    assert_eq!(hits[0].block_id, None);
    assert!(hits[0].snippet.contains(folio_store::search::HIT_START));
    assert!(hits.iter().any(|h| h.block_id.as_deref() == Some("t1") && h.snippet.contains("\u{E000}CAFÉ\u{E001}")));
    // the markers come off for display, leaving the ranges of the matched words
    let t1 = hits.iter().find(|h| h.block_id.as_deref() == Some("t1")).unwrap();
    let (plain, ranges) = folio_store::search::split_hits(&t1.snippet);
    assert!(!plain.contains(['\u{E000}', '\u{E001}']));
    assert!(ranges.iter().any(|r| &plain[r.clone()] == "CAFÉ"));
    assert_eq!(folio_store::search::split_hits("[link](x) \u{E000}hit\u{E001}"), ("[link](x) hit".to_string(), vec![10..13]));

    // edit is reflected
    s.update_block_text(&p2, "t3", "now about tea").unwrap();
    assert_eq!(blocks_of_hits(&s, "cafe"), ["t1", "t4"]);
    assert_eq!(blocks_of_hits(&s, "tea"), ["t3"]);

    // trashing a page excludes it and its subtree (children are trashed too)
    let trashed = s.trash_page(&p2).unwrap();
    assert_eq!(trashed.len(), 2);
    assert_eq!(blocks_of_hits(&s, "cafe"), ["t1"]);
    assert!(blocks_of_hits(&s, "tea").is_empty());
    assert_eq!(s.search("Other", 10).unwrap().len(), 0);
    assert!(s.trash_page(&p2).is_err());
    assert_consistent(&s);
}

#[test]
fn search_as_you_type_finds_titles_by_their_start() {
    let dir = TempDir::new().unwrap();
    let mut s = new_store(&dir);
    let f = s.create_folder(None, "Vacía").unwrap().id;
    let r = s.create_folder(None, "Recetas").unwrap().id;
    let typed = |q: &str| s.search(&folio_store::search::as_you_type(q), 10).unwrap().into_iter().map(|h| h.page_id).collect::<Vec<_>>();
    // A whole word was always found; the start of one only with the as-you-type query.
    assert!(s.search("Vac", 10).unwrap().is_empty());
    assert_eq!(typed("Vac"), [f.clone()]);
    assert_eq!(typed("vacia"), [f.clone()]);
    assert_eq!(typed("Recetas"), [r.clone()]);
    assert_eq!(typed("rece"), [r]);
}

#[test]
fn search_reads_canvas_text_not_its_json() {
    let dir = TempDir::new().unwrap();
    let mut s = new_store(&dir);
    let p = s.create_page(None, "Pizarra").unwrap().id;
    let canvas = r#"{"nodes":[{"id":"n1","type":"text","x":0.0,"y":0.0,"width":200.0,"height":120.0,"text":"Plan de lanzamiento\nsegunda fase","shapeType":"rectangle"},{"id":"n2","type":"folioBlock","x":0.0,"y":0.0,"width":200.0,"height":120.0,"shapeType":"rectangle","folioBlockType":"todo","folioBlockText":"Revisar presupuesto"}],"edges":[],"strokes":[],"viewportX":0.0,"viewportY":0.0,"viewportScale":1.0}"#;
    let b: Block = serde_json::from_value(serde_json::json!({"id": "cv", "type": "canvas", "text": canvas})).unwrap();
    s.insert_block_between(&p, None, None, &b).unwrap();
    s.insert_block_between(&p, None, None, &blk("t", "un rectangle de verdad")).unwrap();
    // The text of the nodes, also a word after a line break and an embedded block's text.
    assert_eq!(blocks_of_hits(&s, "lanzamiento"), ["cv"]);
    assert_eq!(blocks_of_hits(&s, "segunda"), ["cv"]);
    assert_eq!(blocks_of_hits(&s, "presupuesto"), ["cv"]);
    // Keys and enum names of the JSON are not text.
    assert_eq!(blocks_of_hits(&s, "rectangle"), ["t"]);
    assert!(blocks_of_hits(&s, "shapeType").is_empty());
    // A clean snippet with the word marked.
    let h = s.search("fase", 10).unwrap();
    assert_eq!(h.len(), 1);
    assert_eq!(h[0].snippet, "Plan de lanzamiento · segunda \u{E000}fase\u{E001} · Revisar presupuesto");
}

// ------------------------------------------------------------ crash safety

fn snapshot(s: &Store) -> (i64, i64, i64, Vec<String>) {
    let c = s.counts().unwrap();
    (c.pages, c.blocks, c.ops, s.search("keep", 100).unwrap().into_iter().map(|h| h.snippet).collect())
}

#[test]
fn failed_transaction_leaves_everything_consistent() {
    let dir = TempDir::new().unwrap();
    let mut s = new_store(&dir);
    let page = setup_page(&mut s);
    s.update_block_text(&page, "A", "keep this").unwrap();
    let before = snapshot(&s);
    let keys_before = s.block_keys(&page).unwrap();

    // 1. error returned after several writes in the same transaction
    let r: anyhow::Result<()> = s.run_in_tx(|tx| {
        tx.execute("INSERT INTO blocks(id,page_id,ord,kind,text) VALUES ('Z',?1,'zz','paragraph','keep zed')", [&page])?;
        tx.execute("UPDATE blocks SET text='keep changed' WHERE id='A'", [])?;
        tx.execute("INSERT INTO ops(ts,actor,page_id,kind) VALUES (1,'x',?1,'block.insert')", [&page])?;
        anyhow::bail!("boom")
    });
    assert!(r.is_err());
    assert_eq!(snapshot(&s), before);
    assert_consistent(&s);

    // 2. SQL constraint failure midway (duplicate order key), after valid writes
    let r: anyhow::Result<()> = s.run_in_tx(|tx| {
        tx.execute("INSERT INTO blocks(id,page_id,ord,kind,text) VALUES ('Y',?1,'yy','paragraph','keep why')", [&page])?;
        tx.execute("INSERT INTO blocks(id,page_id,ord,kind,text) VALUES ('Y2',?1,'yy','paragraph','dup key')", [&page])?;
        Ok(())
    });
    assert!(r.is_err());
    assert_eq!(snapshot(&s), before);

    // 3. foreign key failure (block for a page that does not exist)
    let r = s.insert_block_between("no-such-page", None, None, &blk("Q", "keep q"));
    assert!(r.is_err());
    assert_eq!(snapshot(&s), before);

    // 4. a public API call that fails after partially working
    assert!(s.move_block(&page, "A", Some("ghost"), None).is_err());
    assert!(s.insert_block_between(&page, Some("A"), Some("ghost"), &blk("W", "w")).is_err());
    assert_eq!(s.block_keys(&page).unwrap(), keys_before);
    assert_eq!(snapshot(&s), before);
    assert_consistent(&s);
}

#[test]
fn uncommitted_transaction_is_discarded_after_abrupt_close() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("crash.folio");
    let page;
    let before;
    {
        let mut s = Store::create(&path, StoreOptions::default()).unwrap();
        page = setup_page(&mut s);
        s.update_block_text(&page, "A", "keep this").unwrap();
        before = snapshot(&s);
        // Open a transaction, write a lot, and drop the connection without commit
        // (what a crash looks like to the next opener: WAL holds uncommitted frames).
        let r: anyhow::Result<()> = s.run_in_tx(|tx| {
            for i in 0..500 {
                tx.execute(
                    "INSERT INTO blocks(id,page_id,ord,kind,text) VALUES (?1,?2,?3,'paragraph','keep uncommitted')",
                    rusqlite::params![format!("u{i}"), page, format!("u{i:04}")],
                )?;
            }
            anyhow::bail!("simulated crash")
        });
        assert!(r.is_err());
    }
    let s = Store::open(&path, StoreOptions::default()).unwrap();
    assert_eq!(snapshot(&s), before);
    assert_consistent(&s);
}

#[test]
fn import_failure_rolls_back_completely() {
    let dir = TempDir::new().unwrap();
    let mut s = new_store(&dir);
    let src = dir.path().join("src");
    odd_vault(&src);
    // import into a non-empty store is refused before anything is written
    s.create_page(None, "existing").unwrap();
    let before = s.counts().unwrap();
    assert!(s.import_v1(&src).is_err());
    assert_eq!(s.counts().unwrap(), before);
    assert_consistent(&s);
}

#[test]
fn create_and_trash_pages_and_tree() {
    let dir = TempDir::new().unwrap();
    let mut s = new_store(&dir);
    let a = s.create_page(None, "A").unwrap();
    let b = s.create_page(None, "B").unwrap();
    let a1 = s.create_page(Some(&a.id), "A1").unwrap();
    let a2 = s.create_page(Some(&a.id), "A2").unwrap();
    let t: Vec<(String, u32)> = s.page_tree().unwrap().into_iter().map(|e| (e.meta.title, e.depth)).collect();
    assert_eq!(t, [("A".into(), 0), ("A1".into(), 1), ("A2".into(), 1), ("B".into(), 0)]);
    s.trash_page(&a1.id).unwrap();
    s.trash_page(&b.id).unwrap();
    let t: Vec<String> = s.page_tree().unwrap().into_iter().map(|e| e.meta.title).collect();
    assert_eq!(t, ["A", "A2"]);
    let _ = a2;
    assert_eq!(s.load_blocks(&a.id).unwrap().len(), 1);
    assert!(s.create_page(Some("missing"), "x").is_err());
}

#[test]
fn patch_rename_repair_and_kv() {
    use folio_store::BlockPatch;
    let dir = TempDir::new().unwrap();
    let mut s = new_store(&dir);
    let page = setup_page(&mut s);
    let first = s.load_blocks(&page).unwrap()[0].id.clone();
    // kind/depth/checked/extra only: text and FTS untouched
    let mut extra = serde_json::Map::new();
    extra.insert("color".into(), serde_json::json!("red"));
    let patch = BlockPatch {
        kind: Some("todo".into()),
        depth: Some(2),
        checked: Some(Some(true)),
        extra: Some(extra.clone()),
        ..Default::default()
    };
    assert!(s.update_block_fields(&page, &first, &patch).unwrap());
    let b = s.load_blocks(&page).unwrap()[0].clone();
    assert_eq!((b.kind.as_str(), b.depth, b.checked), ("todo", 2, Some(true)));
    assert_eq!(b.extra, extra);
    let clear = BlockPatch { checked: Some(None), extra: Some(serde_json::Map::new()), text: Some("zzfind".into()), ..Default::default() };
    assert!(s.update_block_fields(&page, &first, &clear).unwrap());
    let b = s.load_blocks(&page).unwrap()[0].clone();
    assert_eq!((b.checked, b.extra.len(), b.text.as_str()), (None, 0, "zzfind"));
    assert_eq!(s.search_count("zzfind").unwrap(), 1);
    assert!(!s.update_block_fields(&page, "nope", &patch).unwrap());
    assert!(!s.update_block_fields(&page, &first, &BlockPatch::default()).unwrap());

    assert!(s.rename_page(&page, "Quokka title").unwrap());
    assert!(!s.rename_page("missing", "x").unwrap());
    assert_eq!(s.search("quokka", 5).unwrap().len(), 1);

    // block ids are unique in the notebook: a repeated id is refused, an empty one is replaced
    let p2 = s.create_page(None, "dups").unwrap().id;
    let only = s.load_blocks(&p2).unwrap()[0].id.clone();
    assert!(s.insert_block_between(&p2, Some(&only), None, &blk(&only, "dup of first")).is_err());
    assert!(s.insert_block_between(&p2, Some(&only), None, &blk("A", "same id on another page")).is_err());
    let r = s.insert_block(&p2, Some(&only), None, &blk("", "x")).unwrap();
    assert!(!r.id.is_empty());
    assert_eq!(s.load_blocks(&p2).unwrap().len(), 2);
    // ... and an empty id cannot be forced in either
    assert!(s.run_in_tx(|tx| { tx.execute("UPDATE blocks SET id = '' WHERE page_id = ?1 AND text = 'x'", [&p2])?; Ok(()) }).is_err());
    assert!(s.run_in_tx(|tx| { tx.execute("INSERT INTO blocks(id,page_id,ord,kind,text) VALUES ('',?1,'zz','paragraph','')", [&p2])?; Ok(()) }).is_err());
    assert_eq!(s.repair_block_ids(&p2).unwrap(), 0);
    assert_eq!(s.load_blocks(&p2).unwrap().len(), 2);

    assert_eq!(s.kv_get("k").unwrap(), None);
    s.kv_set("k", b"v").unwrap();
    assert_eq!(s.kv_get("k").unwrap().as_deref(), Some(&b"v"[..]));
    assert_consistent(&s);
}

// -------------------------------------------------------------- block ids

fn write_page(repo: &Path, id: &str, blocks: &[Block]) {
    let meta = PageMeta { id: id.into(), title: format!("t{id}"), emoji: None, parent_id: None, trashed_at: None, extra: Default::default() };
    let d = repo.join(page_rel(id));
    fs::create_dir_all(&d).unwrap();
    fs::write(d.join("meta.json"), page_meta_to_canonical_json(&meta)).unwrap();
    fs::write(d.join("blocks.jsonl"), blocks_to_jsonl(blocks)).unwrap();
}

/// Duplicate ids inside a page, across pages, empty ids, ids differing only by case.
fn dup_vault(repo: &Path) {
    write_page(repo, "p1aa", &[blk("a", "1"), blk("a", "2"), blk("", "3"), blk("Ab", "4"), blk("ab", "5"), blk("x1", "6")]);
    write_page(repo, "p2bb", &[blk("a", "7"), blk("x1", "8"), blk("", "9"), blk("ok", "10"), blk("x1", "11")]);
}

#[test]
fn import_makes_block_ids_unique_and_exports_originals() {
    let dir = TempDir::new().unwrap();
    let src = dir.path().join("src");
    dup_vault(&src);
    let mut store = Store::create(dir.path().join("d.folio"), StoreOptions::default()).unwrap();
    let rep = store.import_v1(&src).unwrap();
    // empty: 2; same page: a (p1); other page: a, x1, x1 (p2; x1 is owned by p1)
    assert_eq!((rep.empty_block_ids, rep.duplicate_block_ids_in_page, rep.duplicate_block_ids_across_pages), (2, 1, 3));
    assert_eq!(rep.duplicate_or_empty_block_ids, 6);
    assert_eq!(store.replaced_block_ids().unwrap(), 6);
    let mut all = std::collections::HashSet::new();
    for p in ["p1aa", "p2bb"] {
        for b in store.load_blocks(p).unwrap() {
            assert!(!b.id.is_empty());
            assert!(all.insert(b.id), "duplicate id in the store");
        }
    }
    assert_eq!(all.len(), 11);
    // first user keeps the id; case-only differences are distinct ids and untouched
    let p1 = store.load_blocks("p1aa").unwrap();
    assert_eq!(p1[0].id, "a");
    assert_eq!((p1[3].id.as_str(), p1[4].id.as_str()), ("Ab", "ab"));
    assert_eq!(store.block_v1_id("p1aa", "Ab").unwrap(), None);
    assert_eq!(store.block_v1_id("p1aa", &p1[1].id).unwrap().as_deref(), Some("a"));
    assert_eq!(store.block_v1_id("p1aa", &p1[2].id).unwrap().as_deref(), Some(""));
    assert_consistent(&store);

    // mutations address exactly the one row
    let dup_id = p1[1].id.clone();
    assert!(store.update_block_text("p1aa", &dup_id, "changed").unwrap());
    let p1b = store.load_blocks("p1aa").unwrap();
    assert_eq!(p1b.iter().map(|b| b.text.as_str()).collect::<Vec<_>>(), ["1", "changed", "3", "4", "5", "6"]);
    assert_eq!(store.load_blocks("p2bb").unwrap()[0].text, "7");
    assert!(!store.update_block_text("p2bb", &dup_id, "wrong page").unwrap());
    let row = store.block_row("p1aa", &dup_id).unwrap().unwrap();
    assert_eq!(store.find_block(&dup_id).unwrap(), Some(("p1aa".to_string(), row)));
    assert!(store.update_block_text_row(row, "by row").unwrap());
    let patch = folio_store::BlockPatch { kind: Some("h1".into()), ..Default::default() };
    assert!(store.update_block_fields_row(row, &patch).unwrap());
    assert_eq!(store.load_blocks("p1aa").unwrap()[1].text, "by row");
    assert!(store.delete_block_row(row).unwrap());
    assert!(!store.delete_block_row(row).unwrap());
    assert_eq!(store.load_blocks("p1aa").unwrap().len(), 5);
    assert_eq!(store.load_blocks("p2bb").unwrap().len(), 5);
    // a block id used on another page cannot be inserted
    assert!(store.insert_block_between("p2bb", None, None, &blk("ok", "dup")).is_err());
    store.delete_block_row(store.block_row("p1aa", "a").unwrap().unwrap()).unwrap();
    // (re-import is refused, so rebuild the pristine store for the export check)
    let mut fresh = Store::create(dir.path().join("e.folio"), StoreOptions::default()).unwrap();
    fresh.import_v1(&src).unwrap();
    let out = dir.path().join("out");
    fresh.export_v1(&out).unwrap();
    for p in ["p1aa", "p2bb"] {
        let a = fs::read(src.join(page_rel(p)).join("blocks.jsonl")).unwrap();
        let b = fs::read(out.join(page_rel(p)).join("blocks.jsonl")).unwrap();
        assert_eq!(a, b, "{p}: exported bytes differ from the v1 original");
    }
}

#[test]
fn import_round_trip_helper_accepts_dup_vault() {
    let dir = TempDir::new().unwrap();
    let src = dir.path().join("src");
    dup_vault(&src);
    let rt = round_trip(&src, dir.path());
    assert!(rt.canonical_mismatch.is_empty() && rt.raw_mismatch == 0, "{rt:?}");
}

/// Page ids are case-sensitive in the store; exporting two that differ only by case
/// must never silently overwrite one with the other.
#[test]
fn export_refuses_case_colliding_page_ids_on_case_insensitive_fs() {
    let dir = TempDir::new().unwrap();
    let mut s = new_store(&dir);
    s.run_in_tx(|tx| {
        for (i, id) in ["PageX", "pagex"].iter().enumerate() {
            tx.execute(
                "INSERT INTO pages(id, sort_key, title) VALUES (?1, ?2, 't')",
                rusqlite::params![id, format!("a{}", i + 1)],
            )?;
        }
        Ok(())
    })
    .unwrap();
    assert!(s.run_in_tx(|tx| { tx.execute("INSERT INTO pages(id, sort_key, title) VALUES ('', 'zz', 't')", [])?; Ok(()) }).is_err());
    let probe = dir.path().join("Probe");
    fs::write(&probe, b"").unwrap();
    let insensitive = dir.path().join("probe").exists();
    let r = s.export_v1(&dir.path().join("out"));
    assert_eq!(r.is_err(), insensitive);
}

/// A database created by the previous schema version (v1: blocks.id not unique) containing
/// duplicate, empty and case-differing ids, old-style keys and history is migrated on open.
#[test]
fn migration_repairs_a_v1_schema_database() {
    use rusqlite::Connection;
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("old.folio");
    {
        let c = Connection::open(&path).unwrap();
        c.pragma_update(None, "journal_mode", "WAL").unwrap();
        c.execute_batch(folio_store::schema::MIGRATIONS[0].sql).unwrap();
        c.execute_batch(
            "CREATE TABLE schema_version (version INTEGER PRIMARY KEY, name TEXT NOT NULL, applied_at INTEGER NOT NULL);
             INSERT INTO schema_version VALUES (1, 'initial', 0);
             INSERT INTO pages(id, sort_key, title) VALUES ('P1','k','one'), ('P2','l','two');",
        )
        .unwrap();
        let long_key = "k".repeat(40) + "7";
        let rows: [(&str, &str, &str, &str); 9] = [
            ("dup", "P1", "V", "first dup"),
            ("dup", "P1", "k", "second dup"),
            ("", "P1", "m", "empty one"),
            ("", "P1", "n", "empty two"),
            ("Case", "P1", &long_key, "case upper"),
            ("case", "P1", "z1", "case lower"),
            ("dup", "P2", "V", "dup on other page"),
            ("solo", "P2", "k", "solo"),
            ("", "P2", "m", "empty p2"),
        ];
        for (id, page, ord, text) in rows {
            c.execute(
                "INSERT INTO blocks(id,page_id,ord,kind,text) VALUES (?1,?2,?3,'paragraph',?4)",
                rusqlite::params![id, page, ord, text],
            )
            .unwrap();
        }
        c.execute("INSERT INTO ops(ts,actor,page_id,kind) VALUES (1,'old','P1','page.create')", []).unwrap();
    }
    let mut s = Store::open(&path, StoreOptions::default()).unwrap();
    assert_eq!(s.schema_version().unwrap(), folio_store::schema::latest_version());
    assert_consistent(&s);
    assert_eq!(s.counts().unwrap().blocks, 9);
    assert_eq!(s.replaced_block_ids().unwrap(), 5); // dup x2, empty x3
    let p1 = s.load_blocks("P1").unwrap();
    assert_eq!(
        p1.iter().map(|b| b.text.as_str()).collect::<Vec<_>>(),
        ["first dup", "second dup", "case upper", "empty one", "empty two", "case lower"]
    );
    let mut seen = std::collections::HashSet::new();
    for p in ["P1", "P2"] {
        for b in s.load_blocks(p).unwrap() {
            assert!(!b.id.is_empty() && seen.insert(b.id.clone()));
        }
    }
    // lowest seq keeps a duplicated id; case-only differences are kept as they were
    assert_eq!(p1[0].id, "dup");
    assert_eq!(s.block_v1_id("P1", &p1[1].id).unwrap().as_deref(), Some("dup"));
    assert_eq!((p1[2].id.as_str(), p1[5].id.as_str()), ("Case", "case"));
    assert_eq!(s.load_blocks("P2").unwrap()[0].text, "dup on other page");
    assert_ne!(s.load_blocks("P2").unwrap()[0].id, "dup");
    assert!(s.page_history("P1", 10).unwrap().len() == 1);
    // the migration is logged
    let n: i64 = rusqlite::Connection::open(&path).unwrap()
        .query_row("SELECT COUNT(*) FROM ops WHERE kind = 'blocks.repair_ids'", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 1);
    // old keys keep working: append, prepend, insert next to the 41-char key
    let last = p1.last().unwrap().id.clone();
    ins(&mut s, "P1", Some(&last), None, "n-append");
    ins(&mut s, "P1", None, Some(&p1[0].id), "n-prepend");
    ins(&mut s, "P1", Some(&p1[1].id), Some(&p1[2].id), "n-mid");
    ins(&mut s, "P1", Some(&p1[2].id), Some(&p1[3].id), "n-mid2");
    let ids_now: Vec<String> = s.load_blocks("P1").unwrap().into_iter().map(|b| b.id).collect();
    assert_eq!(ids_now.first().unwrap(), "n-prepend");
    assert_eq!(ids_now.last().unwrap(), "n-append");
    let keys = s.block_keys("P1").unwrap();
    assert!(keys.windows(2).all(|w| w[0] < w[1]));
    // unique index is enforced from now on
    assert!(s.run_in_tx(|tx| { tx.execute("INSERT INTO blocks(id,page_id,ord,kind,text) VALUES ('solo','P1','zzz','p','')", [])?; Ok(()) }).is_err());
    drop(s);
    // reopening does not migrate again
    let s = Store::open(&path, StoreOptions::default()).unwrap();
    assert_eq!(s.replaced_block_ids().unwrap(), 5);
    assert_consistent(&s);
    // and v1 export writes the original ids back
    let out = dir.path().join("exp");
    s.export_v1(&out).unwrap();
    let text = fs::read_to_string(out.join(page_rel("P1")).join("blocks.jsonl")).unwrap();
    let exported: Vec<Block> = text.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    let orig: Vec<&str> = exported.iter().map(|b| b.id.as_str()).collect();
    assert_eq!(orig.iter().filter(|i| **i == "dup").count(), 2);
    assert_eq!(orig.iter().filter(|i| i.is_empty()).count(), 2);
}
