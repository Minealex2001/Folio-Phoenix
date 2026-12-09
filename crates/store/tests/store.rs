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
        if store.load_blocks(id).unwrap() != blocks {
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

/// 10,000 inserts at the same position, both worst-case directions, plus a
/// repeated "append" pattern. Order stays exact; key length stays bounded.
#[test]
fn order_10k_inserts_same_position_bounded_keys() {
    for dir_after in [true, false] {
        let dir = TempDir::new().unwrap();
        let mut s = new_store(&dir);
        let page = setup_page(&mut s); // b0, A, B
        let mut expected: Vec<String> = Vec::new();
        let n = 10_000;
        for i in 0..n {
            let id = format!("n{i}");
            if dir_after {
                // always "right after A": every new block lands before the previous one
                s.insert_block_between(&page, Some("A"), None, &blk(&id, "t")).unwrap();
                expected.insert(0, id);
            } else {
                // always "right before B": every new block lands after the previous one
                s.insert_block_between(&page, None, Some("B"), &blk(&id, "t")).unwrap();
                expected.push(id);
            }
        }
        let got = ids(&s, &page);
        assert_eq!(got.len(), n + 3);
        assert_eq!(got[2..2 + n], expected[..], "order wrong (after={dir_after})");
        let keys = s.block_keys(&page).unwrap();
        assert!(keys.windows(2).all(|w| w[0] < w[1]));
        let max_len = keys.iter().map(String::len).max().unwrap();
        let avg = keys.iter().map(String::len).sum::<usize>() as f64 / keys.len() as f64;
        println!(
            "10k inserts {}: max key len {max_len}, avg {avg:.1}, page renumberings {}",
            if dir_after { "after A" } else { "before B" },
            s.rebalances
        );
        assert!(max_len <= folio_store::order::MAX_KEY_LEN + 1);
        assert!(s.rebalances > 0);
        assert_consistent(&s);
    }
}

#[test]
fn order_random_inserts_match_model() {
    let dir = TempDir::new().unwrap();
    let mut s = new_store(&dir);
    let page = s.create_page(None, "rand").unwrap().id;
    let mut model: Vec<String> = vec![format!("{page}_b0")];
    let mut seed = 99u64;
    for i in 0..1500 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let pos = (seed >> 33) as usize % (model.len() + 1); // insert at index pos
        let id = format!("r{i}");
        let prev = (pos > 0).then(|| model[pos - 1].clone());
        let next = model.get(pos).cloned();
        s.insert_block_between(&page, prev.as_deref(), next.as_deref(), &blk(&id, "x")).unwrap();
        model.insert(pos, id);
        if i % 5 == 0 && model.len() > 3 {
            // also move something
            let from = (seed >> 20) as usize % model.len();
            let mv = model.remove(from);
            let to = (seed >> 40) as usize % (model.len() + 1);
            let prev = (to > 0).then(|| model[to - 1].clone());
            let next = model.get(to).cloned();
            s.move_block(&page, &mv, prev.as_deref(), next.as_deref()).unwrap();
            model.insert(to, mv);
        }
    }
    assert_eq!(ids(&s, &page), model);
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
    assert!(hits[0].snippet.contains('['));
    assert!(hits.iter().any(|h| h.block_id.as_deref() == Some("t1") && h.snippet.contains("[CAFÉ]")));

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

    // duplicate / empty ids get repaired, order and text kept
    let p2 = s.create_page(None, "dups").unwrap().id;
    let only = s.load_blocks(&p2).unwrap()[0].id.clone();
    s.insert_block_between(&p2, Some(&only), None, &blk(&only, "dup of first")).unwrap();
    s.insert_block_between(&p2, Some(&only), None, &blk("", "x")).unwrap();
    let mut blocks = s.load_blocks(&p2).unwrap();
    blocks[1].id.clear();
    // the store generated an id for the empty one; force an empty id directly
    s.run_in_tx(|tx| {
        tx.execute("UPDATE blocks SET id = '' WHERE page_id = ?1 AND text = 'x'", [&p2])?;
        Ok(())
    })
    .unwrap();
    let before: Vec<String> = s.load_blocks(&p2).unwrap().iter().map(|b| b.text.clone()).collect();
    assert_eq!(s.repair_block_ids(&p2).unwrap(), 2);
    let after = s.load_blocks(&p2).unwrap();
    assert_eq!(after.iter().map(|b| b.text.clone()).collect::<Vec<_>>(), before);
    let uniq: std::collections::HashSet<_> = after.iter().map(|b| b.id.clone()).collect();
    assert_eq!(uniq.len(), after.len());
    assert!(after.iter().all(|b| !b.id.is_empty()));
    assert_eq!(s.repair_block_ids(&p2).unwrap(), 0);

    assert_eq!(s.kv_get("k").unwrap(), None);
    s.kv_set("k", b"v").unwrap();
    assert_eq!(s.kv_get("k").unwrap().as_deref(), Some(&b"v"[..]));
    assert_consistent(&s);
}
