//! CRDT documents beside the tables (Folio Cloud C1b): local writes keep both in step, changes
//! merge between devices, conflicts wait for a person.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use folio_core::{Block, merge_spans, parse_inline};
use folio_store::schema::{self, MIGRATIONS};
use folio_store::{ConflictKind, KdfParams, Resolution, Role, Store, StoreOptions, Synchronous};
use proptest::prelude::*;
use tempfile::TempDir;

fn opts(device: &str) -> StoreOptions {
    StoreOptions { synchronous: Synchronous::Off, device: Some(device.into()), ..Default::default() }
}

fn para(id: &str, text: &str) -> Block {
    Block { id: id.into(), kind: "paragraph".into(), text: text.into(), depth: 0, checked: None, extra: Default::default() }
}

fn new_store(dir: &TempDir, name: &str) -> Store {
    Store::create(dir.path().join(format!("{name}.db")), opts(name)).unwrap()
}

/// Send everything `from` has to `to`.
fn send(from: &mut Store, to: &mut Store) {
    let bytes = from.crdt_export_all().unwrap();
    let rep = to.crdt_import(&bytes).unwrap();
    assert!(rep.rejected.is_empty(), "rejected: {:?}", rep.rejected);
}

fn sync(a: &mut Store, b: &mut Store) {
    send(a, b);
    send(b, a);
}

fn consistent(s: &Store) {
    let bad = s.check_crdt_consistency().unwrap();
    assert!(bad.is_empty(), "inconsistent: {bad:?}");
}

/// What a person sees: the page tree and every block, with text compared by its runs.
/// `extra` with its keys in order: a row that already says the same keeps the order it was written with.
fn sorted(extra: &serde_json::Map<String, serde_json::Value>) -> serde_json::Value {
    let mut v = serde_json::Value::Object(extra.clone());
    v.sort_all_objects();
    v
}

fn view(s: &Store) -> Vec<String> {
    let mut out = Vec::new();
    for e in s.page_tree().unwrap() {
        out.push(format!("page {} parent={:?} depth={} title={:?} emoji={:?} extra={:?}", e.meta.id, e.meta.parent_id.as_deref().filter(|p| !p.is_empty()), e.depth, e.meta.title, e.meta.emoji, sorted(&e.meta.extra)));
        for b in s.load_blocks(&e.meta.id).unwrap() {
            out.push(format!("  {} {} d{} {:?} {:?} {:?}", b.id, b.kind, b.depth, b.checked, merge_spans(&parse_inline(&b.text)), sorted(&b.extra)));
        }
    }
    out
}

fn texts(s: &Store, page: &str) -> Vec<String> {
    s.load_blocks(page).unwrap().into_iter().map(|b| b.text).collect()
}

fn ids(s: &Store, page: &str) -> Vec<String> {
    s.load_blocks(page).unwrap().into_iter().map(|b| b.id).collect()
}

/// Two devices with one page shared, holding `blocks`.
fn pair(dir: &TempDir, blocks: &[(&str, &str)]) -> (Store, Store, String) {
    let mut a = new_store(dir, "a");
    let mut b = new_store(dir, "b");
    let page = a.create_page(None, "Shared").unwrap().id;
    a.delete_block(&page, &format!("{page}_b0")).unwrap();
    for (id, t) in blocks {
        a.insert_block(&page, None, None, &para(id, t)).unwrap();
    }
    send(&mut a, &mut b);
    assert_eq!(view(&a), view(&b));
    (a, b, page)
}

#[test]
fn local_writes_build_documents_and_stay_consistent() {
    let dir = TempDir::new().unwrap();
    let mut s = new_store(&dir, "a");
    assert!(s.crdt_doc_ids().unwrap().is_empty(), "nothing is built before the first write");
    let p = s.create_page(None, "One").unwrap().id;
    let q = s.create_page(Some(&p), "Two").unwrap().id;
    s.insert_block(&p, None, None, &para("x", "plain **bold** and [link](https://e.com)")).unwrap();
    s.insert_block(&p, Some("x"), None, &para("y", "second")).unwrap();
    s.update_block_text(&p, "x", "plain **bold** and *more* [link](https://e.com) \\(x^2\\)").unwrap();
    s.move_block(&p, "y", None, Some("x")).unwrap();
    s.rename_page(&q, "Two!").unwrap();
    s.set_page_icon(&q, Some("📄")).unwrap();
    s.move_page(&q, None, Some(&p)).unwrap();
    s.delete_block(&p, "y").unwrap();
    s.trash_page(&q).unwrap();
    consistent(&s);
    let docs = s.crdt_doc_ids().unwrap();
    assert!(docs.contains(&"nb".to_string()) && docs.contains(&format!("page:{p}")), "{docs:?}");
    let (n, bytes) = s.crdt_outbox_stats().unwrap();
    assert!(n > 0 && bytes > 0);
}

#[test]
fn concurrent_edits_of_one_paragraph_merge_the_same_in_both_orders() {
    for a_first in [true, false] {
        let dir = TempDir::new().unwrap();
        let (mut a, mut b, page) = pair(&dir, &[("p", "hello world")]);
        a.update_block_text(&page, "p", "**hello** world!").unwrap();
        b.update_block_text(&page, "p", "hello brave *world*").unwrap();
        let from_a = a.crdt_export_all().unwrap();
        let from_b = b.crdt_export_all().unwrap();
        if a_first {
            b.crdt_import(&from_a).unwrap();
            a.crdt_import(&from_b).unwrap();
        } else {
            a.crdt_import(&from_b).unwrap();
            b.crdt_import(&from_a).unwrap();
        }
        assert_eq!(a.load_blocks(&page).unwrap(), b.load_blocks(&page).unwrap());
        assert_eq!(a.crdt_digest().unwrap(), b.crdt_digest().unwrap());
        // A's "!" typed at the end of "world" while B made "world" italic: italic grows over
        // text typed at its end, concurrent or not (Peritext), so the "!" is italic too.
        assert_eq!(texts(&a, &page), vec!["**hello** brave *world!*".to_string()]);
        consistent(&a);
        consistent(&b);
    }
}

#[test]
fn delete_versus_edit_becomes_a_conflict_resolved_either_way() {
    for how in [Resolution::Keep, Resolution::Delete] {
        let dir = TempDir::new().unwrap();
        let (mut a, mut b, page) = pair(&dir, &[("x", "keep me"), ("y", "doomed")]);
        a.delete_block(&page, "y").unwrap();
        b.update_block_text(&page, "y", "doomed, but edited").unwrap();
        sync(&mut a, &mut b);
        for s in [&a, &b] {
            assert_eq!(ids(s, &page), vec!["x", "y"], "the edited block is kept until someone decides");
            let c = s.crdt_conflicts().unwrap();
            assert_eq!(c.len(), 1);
            assert_eq!((c[0].kind, c[0].page_id.as_str(), c[0].block_id.as_deref()), (ConflictKind::Block, page.as_str(), Some("y")));
            consistent(s);
        }
        assert_eq!(texts(&a, &page)[1], "doomed, but edited");
        let id = a.crdt_conflicts().unwrap()[0].id;
        assert!(a.resolve_conflict(id, how).unwrap());
        sync(&mut a, &mut b);
        let want: Vec<&str> = if how == Resolution::Keep { vec!["x", "y"] } else { vec!["x"] };
        for s in [&a, &b] {
            assert_eq!(ids(s, &page), want);
            assert!(s.crdt_conflicts().unwrap().is_empty(), "settled on both devices");
            consistent(s);
        }
        assert_eq!(a.crdt_digest().unwrap(), b.crdt_digest().unwrap());
    }
}

#[test]
fn a_deletion_that_saw_everything_is_not_a_conflict() {
    let dir = TempDir::new().unwrap();
    let (mut a, mut b, page) = pair(&dir, &[("x", "one"), ("y", "two")]);
    b.update_block_text(&page, "y", "two, edited").unwrap();
    sync(&mut a, &mut b);
    a.delete_block(&page, "y").unwrap();
    b.move_block(&page, "x", Some("y"), None).unwrap();
    sync(&mut a, &mut b);
    for s in [&a, &b] {
        assert_eq!(ids(s, &page), vec!["x"]);
        assert!(s.crdt_conflicts().unwrap().is_empty());
        consistent(s);
    }
}

#[test]
fn concurrent_block_moves_converge() {
    let dir = TempDir::new().unwrap();
    let (mut a, mut b, page) = pair(&dir, &[("1", "a"), ("2", "b"), ("3", "c"), ("4", "d"), ("5", "e")]);
    a.move_block(&page, "1", Some("5"), None).unwrap();
    b.move_block(&page, "1", Some("3"), Some("4")).unwrap();
    b.move_block(&page, "5", None, Some("2")).unwrap();
    a.insert_block(&page, Some("2"), Some("3"), &para("6", "new on a")).unwrap();
    sync(&mut a, &mut b);
    assert_eq!(ids(&a, &page), ids(&b, &page));
    let got = ids(&a, &page);
    assert_eq!(got.len(), 6, "every block once: {got:?}");
    assert_eq!(a.crdt_digest().unwrap(), b.crdt_digest().unwrap());
    consistent(&a);
    consistent(&b);
}

#[test]
fn concurrent_page_moves_never_make_a_cycle() {
    let dir = TempDir::new().unwrap();
    let mut a = new_store(&dir, "a");
    let mut b = new_store(&dir, "b");
    let p = a.create_page(None, "P").unwrap().id;
    let q = a.create_page(None, "Q").unwrap().id;
    let r = a.create_page(None, "R").unwrap().id;
    send(&mut a, &mut b);
    a.move_page(&p, Some(&q), None).unwrap();
    b.move_page(&q, Some(&p), None).unwrap();
    b.move_page(&r, None, None).unwrap();
    sync(&mut a, &mut b);
    assert_eq!(view(&a), view(&b));
    let tree = a.page_tree().unwrap();
    assert_eq!(tree.len(), 3);
    let parent = |id: &str| tree.iter().find(|e| e.meta.id == id).unwrap().meta.parent_id.clone().filter(|x| !x.is_empty());
    assert!(!(parent(&p).as_deref() == Some(q.as_str()) && parent(&q).as_deref() == Some(p.as_str())), "no cycle");
    assert!(parent(&p).is_none() || parent(&q).is_none());
    assert_eq!(a.crdt_digest().unwrap(), b.crdt_digest().unwrap());
    consistent(&a);
    consistent(&b);
}

#[test]
fn a_page_moved_into_a_trashed_page_stays_in_the_trash() {
    let dir = TempDir::new().unwrap();
    let mut a = new_store(&dir, "a");
    let mut b = new_store(&dir, "b");
    let t = a.create_page(None, "Trash me").unwrap().id;
    let m = a.create_page(None, "Mover").unwrap().id;
    send(&mut a, &mut b);
    a.trash_page(&t).unwrap();
    b.move_page(&m, Some(&t), None).unwrap();
    sync(&mut a, &mut b);
    for s in [&a, &b] {
        let live: Vec<String> = s.page_tree().unwrap().into_iter().map(|e| e.meta.id).collect();
        assert!(!live.contains(&t) && !live.contains(&m), "{live:?}");
        consistent(s);
    }
    // Restoring the trashed page brings the mover back with it, on both devices.
    a.restore_trashed_page(&t).unwrap();
    sync(&mut a, &mut b);
    for s in [&a, &b] {
        let tree = s.page_tree().unwrap();
        assert_eq!(tree.iter().find(|e| e.meta.id == m).unwrap().meta.parent_id.as_deref(), Some(t.as_str()));
        consistent(s);
    }
}

#[test]
fn page_deleted_for_ever_versus_edit_is_a_conflict() {
    for how in [Resolution::Keep, Resolution::Delete] {
        let dir = TempDir::new().unwrap();
        let (mut a, mut b, page) = pair(&dir, &[("x", "text")]);
        a.trash_page(&page).unwrap();
        a.purge_trashed_page(&page).unwrap();
        b.update_block_text(&page, "x", "text edited elsewhere").unwrap();
        sync(&mut a, &mut b);
        // B keeps its page (it changed it after A's last view); A got it back from B's changes? No:
        // A deleted it; B lists the conflict.
        let c = b.crdt_conflicts().unwrap();
        assert_eq!(c.len(), 1, "{c:?}");
        assert_eq!(c[0].kind, ConflictKind::Page);
        assert_eq!(texts(&b, &page), vec!["text edited elsewhere".to_string()]);
        consistent(&b);
        consistent(&a);
        b.resolve_conflict(c[0].id, how).unwrap();
        sync(&mut a, &mut b);
        for s in [&a, &b] {
            let live: Vec<String> = s.page_tree().unwrap().into_iter().map(|e| e.meta.id).collect();
            assert_eq!(live.contains(&page), how == Resolution::Keep, "{how:?}");
            assert!(s.crdt_conflicts().unwrap().is_empty());
            consistent(s);
        }
        if how == Resolution::Keep {
            assert_eq!(texts(&a, &page), vec!["text edited elsewhere".to_string()]);
        }
    }
}

#[test]
fn a_purge_that_saw_everything_deletes_on_the_other_device() {
    let dir = TempDir::new().unwrap();
    let (mut a, mut b, page) = pair(&dir, &[("x", "text")]);
    a.trash_page(&page).unwrap();
    a.purge_trashed_page(&page).unwrap();
    send(&mut a, &mut b);
    assert!(b.page_tree().unwrap().is_empty());
    assert!(b.crdt_conflicts().unwrap().is_empty());
    consistent(&b);
}

/// A page deleted for ever on one device while another made a subpage in it: the subpage, kept, ends at
/// the top on both, and no row keeps pointing at the page that is gone.
/// Two devices that keep the same page after a conflict give it a node each. What hangs from the
/// one that does not count goes by the page's state all the same.
#[test]
fn a_page_kept_by_two_devices_shows_the_same_everywhere() {
    for _ in 0..8 {
        // Which node counts depends on random ids: several rounds see both.
        let dir = TempDir::new().unwrap();
        let mut s = [new_store(&dir, "a"), new_store(&dir, "b"), new_store(&dir, "c")];
        let p = s[0].create_page(None, "parent").unwrap().id;
        let bytes = s[0].crdt_export_all().unwrap();
        s[1].crdt_import(&bytes).unwrap();
        s[2].crdt_import(&bytes).unwrap();
        let c = s[2].create_page(Some(&p), "child").unwrap().id;
        s[2].insert_block(&p, None, None, &para("new", "new")).unwrap();
        s[1].trash_page(&p).unwrap();
        s[1].create_page(None, "other").unwrap();
        let from_b = s[1].crdt_export_all().unwrap();
        s[0].crdt_import(&from_b).unwrap();
        s[0].purge_trashed_page(&p).unwrap();
        let from_c = s[2].crdt_export_all().unwrap();
        s[1].crdt_import(&from_c).unwrap();
        for round in 0..3 {
            for _ in 0..2 {
                for (x, y) in [(0, 1), (0, 2), (1, 0), (1, 2), (2, 0), (2, 1)] {
                    let bytes = s[x].crdt_export_all().unwrap();
                    s[y].crdt_import(&bytes).unwrap();
                }
            }
            if round < 2 {
                for x in s.iter_mut() {
                    for k in x.crdt_conflicts().unwrap().into_iter().filter(|k| k.kind == ConflictKind::Page) {
                        x.resolve_conflict(k.id, Resolution::Keep).unwrap();
                    }
                }
            }
        }
        for x in &s {
            let bad = x.check_crdt_consistency().unwrap();
            assert!(bad.is_empty(), "{bad:?}");
            assert_eq!(view(x), view(&s[0]));
        }
        // And it can still be changed and moved.
        s[0].create_page(None, "last").unwrap();
        let _ = s[0].rename_page(&c, "renamed");
        let bad = s[0].check_crdt_consistency().unwrap();
        assert!(bad.is_empty(), "{bad:?}");
    }
}

/// A block in conflict that both devices move is put back in the order by each: it is there twice.
/// Moving it again must move the one that shows.
/// A page kept after a conflict whose parent went to the trash meanwhile stays out of the trash.
#[test]
fn a_page_kept_under_a_trashed_page_goes_to_the_top() {
    for by_editing in [true, false] {
        let dir = TempDir::new().unwrap();
        let (mut a, mut b) = (new_store(&dir, "a"), new_store(&dir, "b"));
        let p = a.create_page(None, "parent").unwrap().id;
        let c = a.create_page(Some(&p), "child").unwrap().id;
        b.crdt_import(&a.crdt_export_all().unwrap()).unwrap();
        a.trash_page(&c).unwrap();
        a.purge_trashed_page(&c).unwrap();
        a.trash_page(&p).unwrap();
        b.insert_block(&c, None, None, &para("new", "new")).unwrap();
        b.crdt_import(&a.crdt_export_all().unwrap()).unwrap();
        let k = b.crdt_conflicts().unwrap();
        assert_eq!(k.len(), 1);
        if by_editing {
            b.rename_page(&c, "kept").unwrap();
        } else {
            b.resolve_conflict(k[0].id, Resolution::Keep).unwrap();
        }
        a.crdt_import(&b.crdt_export_all().unwrap()).unwrap();
        for s in [&a, &b] {
            assert!(s.check_crdt_consistency().unwrap().is_empty(), "{:?}", s.check_crdt_consistency().unwrap());
            let e = s.page_tree().unwrap().into_iter().find(|e| e.meta.id == c).expect("the page is not in the trash");
            assert_eq!(e.meta.parent_id, None);
        }
    }
}

#[test]
fn a_block_put_back_by_two_devices_keeps_one_place() {
    let dir = TempDir::new().unwrap();
    let (mut a, mut b) = (new_store(&dir, "a"), new_store(&dir, "b"));
    let p = a.create_page(None, "start").unwrap().id;
    let mut prev: Option<String> = None;
    for id in ["one", "two", "three", "four"] {
        a.insert_block(&p, prev.as_deref(), None, &para(id, id)).unwrap();
        prev = Some(id.into());
    }
    b.crdt_import(&a.crdt_export_all().unwrap()).unwrap();
    let sync = |a: &mut Store, b: &mut Store| {
        let (x, y) = (a.crdt_export_all().unwrap(), b.crdt_export_all().unwrap());
        a.crdt_import(&y).unwrap();
        b.crdt_import(&x).unwrap();
    };
    a.delete_block(&p, "two").unwrap();
    b.update_block_text(&p, "two", "changed").unwrap();
    a.crdt_import(&b.crdt_export_all().unwrap()).unwrap(); // a conflict, out of the order in `a`
    a.move_block(&p, "two", None, Some("one")).unwrap();
    b.move_block(&p, "two", Some("four"), None).unwrap();
    a.crdt_import(&b.crdt_export_all().unwrap()).unwrap();
    a.move_block(&p, "two", Some("four"), None).unwrap();
    assert!(a.check_crdt_consistency().unwrap().is_empty(), "{:?}", a.check_crdt_consistency().unwrap());
    sync(&mut a, &mut b);
    assert!(b.check_crdt_consistency().unwrap().is_empty(), "{:?}", b.check_crdt_consistency().unwrap());
    assert_eq!(ids(&a, &p), ids(&b, &p));
}

#[test]
fn a_subpage_of_a_page_deleted_for_ever_ends_at_the_top_everywhere() {
    let dir = TempDir::new().unwrap();
    let (mut a, mut b, page) = pair(&dir, &[("x", "text")]);
    a.trash_page(&page).unwrap();
    a.purge_trashed_page(&page).unwrap();
    let child = b.create_page(Some(&page), "child").unwrap().id;
    sync(&mut a, &mut b);
    for s in [&mut a, &mut b] {
        for c in s.crdt_conflicts().unwrap() {
            s.resolve_conflict(c.id, Resolution::Keep).unwrap();
        }
    }
    sync(&mut a, &mut b);
    for s in [&a, &b] {
        let tree = s.page_tree().unwrap();
        let e = tree.iter().find(|e| e.meta.id == child).unwrap();
        assert_eq!(e.meta.parent_id.as_deref().filter(|p| !p.is_empty()), None);
        consistent(s);
    }
    assert_eq!(view(&a), view(&b));
}

/// Two copies of a notebook from before C1b (same rows, two devices) build the same documents:
/// merging them does not duplicate anything, and an empty side never wipes a full one.
#[test]
fn copies_of_an_old_notebook_merge_without_duplicates() {
    let dir = TempDir::new().unwrap();
    let a_db = old_notebook(&dir, "a", 3);
    let b_db = dir.path().join("b.db");
    std::fs::copy(&a_db, &b_db).unwrap();
    let mut a = Store::open(&a_db, opts("dev-a")).unwrap();
    let mut b = Store::open(&b_db, opts("dev-b")).unwrap();
    assert_eq!(a.schema_version().unwrap(), schema::latest_version());
    assert!(a.crdt_doc_ids().unwrap().is_empty());
    a.update_block_text("p1", "b1", "edited on a").unwrap();
    b.update_block_text("p1", "b3", "edited on b").unwrap();
    // A fresh device with nothing.
    let mut c = new_store(&dir, "c");
    sync(&mut a, &mut b);
    send(&mut a, &mut c);
    for s in [&a, &b, &c] {
        assert_eq!(texts(s, "p1"), vec!["edited on a", "old 2", "edited on b"]);
        assert_eq!(s.page_tree().unwrap().len(), 1);
        consistent(s);
    }
    // C, which had nothing, sends back: A keeps everything.
    send(&mut c, &mut a);
    assert_eq!(texts(&a, "p1"), vec!["edited on a", "old 2", "edited on b"]);
}

/// A notebook file in format 11 with one page of `n` blocks.
fn old_notebook(dir: &TempDir, name: &str, n: usize) -> PathBuf {
    let db = dir.path().join(format!("{name}.db"));
    let mut c = rusqlite::Connection::open(&db).unwrap();
    let v11 = MIGRATIONS.iter().position(|m| m.name == "members_and_clock").unwrap() + 1;
    schema::migrate_with_for_tests(&mut c, &MIGRATIONS[..v11]).unwrap();
    c.execute("INSERT INTO pages(id, parent_id, sort_key, title, emoji, trashed_at, extra) VALUES ('p1', NULL, 'a0', 'Old', NULL, NULL, '{}')", []).unwrap();
    let keys = folio_store::order::spread(n);
    let tx = c.transaction().unwrap();
    for (i, k) in keys.iter().enumerate() {
        tx.execute(
            "INSERT INTO blocks(id, page_id, ord, kind, text, depth) VALUES (?1, 'p1', ?2, 'paragraph', ?3, 0)",
            rusqlite::params![format!("b{}", i + 1), k, format!("old {}", i + 1)],
        )
        .unwrap();
    }
    tx.commit().unwrap();
    assert_eq!(schema::stored_version(&c).unwrap(), 11);
    db
}

#[test]
fn format_11_notebook_migrates_and_builds_documents_on_first_write() {
    let dir = TempDir::new().unwrap();
    let db = old_notebook(&dir, "old", 4);
    let mut s = Store::open(&db, opts("dev")).unwrap();
    assert_eq!(s.schema_version().unwrap(), schema::latest_version());
    assert!(s.crdt_doc_ids().unwrap().is_empty());
    s.update_block_text("p1", "b2", "**new** text").unwrap();
    assert_eq!(s.crdt_doc_ids().unwrap(), vec!["page:p1".to_string()]);
    consistent(&s);
    s.rename_page("p1", "Renamed").unwrap();
    assert_eq!(s.crdt_doc_ids().unwrap(), vec!["nb".to_string(), "page:p1".to_string()]);
    consistent(&s);
    // Reopened, the documents load from the file.
    drop(s);
    let mut s = Store::open(&db, opts("dev")).unwrap();
    s.update_block_text("p1", "b3", "again").unwrap();
    consistent(&s);
}

#[test]
fn encrypted_notebooks_keep_documents_inside_the_encrypted_file() {
    let dir = TempDir::new().unwrap();
    let db = dir.path().join("enc.folio");
    let marker = "quokkazanzibar";
    {
        let mut s = Store::create_encrypted_with(&db, opts("e1"), "pw", KdfParams::insecure_fast_for_tests()).unwrap();
        let p = s.create_page(None, marker).unwrap().id;
        s.delete_block(&p, &format!("{p}_b0")).unwrap();
        s.insert_block(&p, None, None, &para("x", &format!("{marker} text"))).unwrap();
        consistent(&s);
        assert!(!s.crdt_doc_ids().unwrap().is_empty());
        let bytes = s.crdt_export_all().unwrap();
        let mut plain = new_store(&dir, "plain");
        plain.crdt_import(&bytes).unwrap();
        assert_eq!(texts(&plain, &p), vec![format!("{marker} text")]);
    }
    for entry in std::fs::read_dir(dir.path()).unwrap() {
        let path = entry.unwrap().path();
        if path.file_name().unwrap().to_string_lossy().starts_with("enc") {
            let bytes = std::fs::read(&path).unwrap();
            assert!(!bytes.windows(marker.len()).any(|w| w == marker.as_bytes()), "plain text in {path:?}");
        }
    }
    let mut s = Store::open_with_password(&db, opts("e1"), "pw").unwrap();
    let p = s.page_tree().unwrap()[0].meta.id.clone();
    s.update_block_text(&p, "x", "changed").unwrap();
    consistent(&s);
}

#[test]
fn two_handles_on_one_file_writing_in_turn_stay_consistent() {
    let dir = TempDir::new().unwrap();
    let db = dir.path().join("one.db");
    let mut h1 = Store::create(&db, opts("same")).unwrap();
    let page = h1.create_page(None, "P").unwrap().id;
    h1.insert_block(&page, None, None, &para("x", "start")).unwrap();
    let mut h2 = Store::open(&db, opts("same")).unwrap();
    for i in 0..20 {
        let (w, other) = if i % 2 == 0 { (&mut h1, "h1") } else { (&mut h2, "h2") };
        w.update_block_text(&page, "x", &format!("turn {i} by {other}")).unwrap();
        w.insert_block(&page, None, None, &para(&format!("n{i}"), &format!("added {i}"))).unwrap();
        if i % 5 == 4 {
            w.move_block(&page, "x", None, None).unwrap();
        }
    }
    consistent(&h1);
    consistent(&h2);
    let mut c = new_store(&dir, "c");
    send(&mut h2, &mut c);
    assert_eq!(h1.load_blocks(&page).unwrap(), c.load_blocks(&page).unwrap());
}

#[test]
fn changes_from_a_member_without_write_rights_are_refused() {
    let dir = TempDir::new().unwrap();
    // B's notebook knows "r" as a reader.
    let mut b = new_store(&dir, "b");
    b.add_member("r", Role::Reader, None, None).unwrap();
    // X: a notebook where "r" may edit (a stand-in for a device that claims to be "r").
    let x_db = dir.path().join("x.db");
    let mut x = Store::create(&x_db, opts("x")).unwrap();
    x.add_member("r", Role::Editor, None, None).unwrap();
    drop(x);
    let mut x = Store::open(&x_db, StoreOptions { member: "r".into(), ..opts("x") }).unwrap();
    let p = x.create_page(None, "From r").unwrap().id;
    x.insert_block(&p, None, None, &para("z", "sneaky")).unwrap();
    let rep = b.crdt_import(&x.crdt_export_all().unwrap()).unwrap();
    assert!(!rep.rejected.is_empty());
    assert!(b.page_tree().unwrap().is_empty());
    // A reader may still receive changes.
    let mut a = new_store(&dir, "a");
    let q = a.create_page(None, "From the owner").unwrap().id;
    let r_db = dir.path().join("b.db");
    drop(b);
    let mut b_as_reader = Store::open(&r_db, StoreOptions { member: "r".into(), ..opts("b") }).unwrap();
    let rep = b_as_reader.crdt_import(&a.crdt_export_all().unwrap()).unwrap();
    assert!(rep.rejected.is_empty());
    assert!(b_as_reader.page_tree().unwrap().iter().any(|e| e.meta.id == q));
}

#[test]
fn remote_clock_far_ahead_is_clamped() {
    let dir = TempDir::new().unwrap();
    let mut a = new_store(&dir, "a");
    let mut b = new_store(&dir, "b");
    a.create_page(None, "P").unwrap();
    // Push A's clock an hour ahead.
    let ahead = folio_store::HlcStamp { hlc: folio_store::Hlc::new(folio_store::hlc::wall_now() + 3_600_000, 0), device: "z".into() };
    a.hlc_observe(&ahead).unwrap();
    a.rename_page(&a.page_tree().unwrap()[0].meta.id.clone(), "Q").unwrap();
    let rep = b.crdt_import(&a.crdt_export_all().unwrap()).unwrap();
    assert!(rep.clock_clamped);
    let now = b.hlc_now().unwrap();
    assert!(now.hlc.wall_ms < folio_store::hlc::wall_now() + 11 * 60 * 1000);
}

#[test]
fn history_restore_and_bulk_import_keep_documents_in_step() {
    let dir = TempDir::new().unwrap();
    let mut s = new_store(&dir, "a");
    let p = s.create_page(None, "P").unwrap().id;
    s.insert_block(&p, None, None, &para("x", "v1")).unwrap();
    let snap = s.create_snapshot(&p, folio_store::SnapshotReason::Manual, None).unwrap().id;
    s.update_block_text(&p, "x", "v2").unwrap();
    s.insert_block(&p, None, None, &para("y", "later")).unwrap();
    s.restore_snapshot(snap).unwrap();
    consistent(&s);
    let mut b = new_store(&dir, "b");
    send(&mut s, &mut b);
    assert_eq!(view(&s), view(&b));
}

#[test]
fn incremental_export_since_a_version() {
    let dir = TempDir::new().unwrap();
    let (mut a, mut b, page) = pair(&dir, &[("x", "one")]);
    let doc = format!("page:{page}");
    let v = b.crdt_version(&doc).unwrap().unwrap();
    a.update_block_text(&page, "x", "one two").unwrap();
    let delta = a.crdt_export(&doc, Some(&v)).unwrap();
    let full = a.crdt_export(&doc, None).unwrap();
    assert!(delta.len() < full.len());
    b.crdt_import(&delta).unwrap();
    assert_eq!(texts(&b, &page), vec!["one two".to_string()]);
    consistent(&b);
}

/// One keystroke on a 5,000-block page, and the first write that builds its document.
#[test]
fn performance_of_a_keystroke_on_a_large_page() {
    let dir = TempDir::new().unwrap();
    let db = old_notebook(&dir, "big", 5000);
    let mut s = Store::open(&db, opts("dev")).unwrap();
    let t = Instant::now();
    s.update_block_text("p1", "b2500", "first").unwrap();
    let first = t.elapsed();
    let (n0, bytes0) = s.crdt_outbox_stats().unwrap();
    let mut text = String::from("first");
    let keys = 300;
    let t = Instant::now();
    let mut worst = Duration::ZERO;
    for i in 0..keys {
        text.push(if i % 7 == 0 { ' ' } else { 'a' });
        let k = Instant::now();
        s.update_block_text("p1", "b2500", &text).unwrap();
        worst = worst.max(k.elapsed());
    }
    let per = t.elapsed() / keys;
    let (n1, bytes1) = s.crdt_outbox_stats().unwrap();
    eprintln!(
        "perf: first write (builds a 5000-block document) {:?}; keystroke avg {:?}, worst {:?}; outbox {} entries, {} bytes after {} keystrokes ({} bytes/keystroke incl. compaction)",
        first,
        per,
        worst,
        n1 - n0,
        bytes1 - bytes0,
        keys,
        (bytes1 - bytes0) / keys as i64
    );
    consistent(&s);
    assert!(per < Duration::from_millis(16), "keystroke took {per:?}");
}

// ------------------------------------------------------------------ random convergence

#[derive(Clone, Debug)]
enum Op {
    Insert { page: u8, at: u8, text: u8 },
    Edit { page: u8, block: u8, text: u8 },
    Delete { page: u8, block: u8 },
    Move { page: u8, block: u8, at: u8 },
    NewPage { parent: Option<u8> },
    MovePage { page: u8, parent: Option<u8> },
    Trash { page: u8 },
    Restore { page: u8 },
    Rename { page: u8, title: u8 },
    Fields { page: u8, block: u8, kind: u8 },
    Purge { page: u8 },
    Due { page: u8, block: u8, v: u8 },
    Prop { page: u8, prop: u8, v: u8 },
    DropProp { page: u8, prop: u8 },
}

#[derive(Clone, Debug)]
enum Step {
    Do(u8, Op),
    Sync(u8, u8),
}

const TEXTS: &[&str] = &["", "plain", "**bold** text", "*it* and `code`", "a [link](https://x.y) here", "~~gone~~ __u__", "==mark== \\(x\\)", "mixed **b *bi*** end"];

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        4 => (any::<u8>(), any::<u8>(), any::<u8>()).prop_map(|(page, at, text)| Op::Insert { page, at, text }),
        4 => (any::<u8>(), any::<u8>(), any::<u8>()).prop_map(|(page, block, text)| Op::Edit { page, block, text }),
        2 => (any::<u8>(), any::<u8>()).prop_map(|(page, block)| Op::Delete { page, block }),
        2 => (any::<u8>(), any::<u8>(), any::<u8>()).prop_map(|(page, block, at)| Op::Move { page, block, at }),
        1 => proptest::option::of(any::<u8>()).prop_map(|parent| Op::NewPage { parent }),
        1 => (any::<u8>(), proptest::option::of(any::<u8>())).prop_map(|(page, parent)| Op::MovePage { page, parent }),
        1 => any::<u8>().prop_map(|page| Op::Trash { page }),
        1 => any::<u8>().prop_map(|page| Op::Restore { page }),
        1 => (any::<u8>(), any::<u8>()).prop_map(|(page, title)| Op::Rename { page, title }),
        2 => (any::<u8>(), any::<u8>(), any::<u8>()).prop_map(|(page, block, kind)| Op::Fields { page, block, kind }),
        1 => any::<u8>().prop_map(|page| Op::Purge { page }),
        2 => (any::<u8>(), any::<u8>(), any::<u8>()).prop_map(|(page, block, v)| Op::Due { page, block, v }),
        3 => (any::<u8>(), any::<u8>(), any::<u8>()).prop_map(|(page, prop, v)| Op::Prop { page, prop, v }),
        1 => (any::<u8>(), any::<u8>()).prop_map(|(page, prop)| Op::DropProp { page, prop }),
    ]
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        5 => (0u8..3, op()).prop_map(|(s, o)| Step::Do(s, o)),
        1 => (0u8..3, 0u8..3).prop_map(|(a, b)| Step::Sync(a, b)),
    ]
}

fn pick<T: Clone>(v: &[T], i: u8) -> Option<T> {
    (!v.is_empty()).then(|| v[i as usize % v.len()].clone())
}

fn set_due(s: &mut Store, page: &str, block: &str, due: Option<&str>) {
    let mut extra = s.load_blocks(page).unwrap().into_iter().find(|b| b.id == block).unwrap().extra;
    match due {
        Some(d) => {
            extra.insert("dueDate".into(), d.into());
        }
        None => {
            extra.shift_remove("dueDate");
        }
    }
    s.update_block_fields(page, block, &folio_store::BlockPatch { extra: Some(extra), ..Default::default() }).unwrap();
}

fn due(s: &Store, page: &str, block: &str) -> Option<String> {
    s.load_blocks(page).unwrap().into_iter().find(|b| b.id == block)?.extra.get("dueDate")?.as_str().map(String::from)
}

/// Set property `id` of a page (added if it is not there: `tx` is of type text, the others select), or
/// remove it.
fn set_prop(s: &mut Store, page: &str, id: &str, value: Option<&str>) {
    let mut list = s.page_meta(page).unwrap().unwrap().extra.get("properties").and_then(|v| v.as_array().cloned()).unwrap_or_default();
    let at = list.iter().position(|p| p["id"] == id);
    match (at, value) {
        (Some(i), Some(v)) => list[i]["value"] = v.into(),
        (Some(i), None) => {
            list.remove(i);
        }
        (None, Some(v)) => list.push(serde_json::json!({"id": id, "name": id, "type": if id == "tx" { "text" } else { "select" }, "value": v})),
        (None, None) => {}
    }
    s.set_page_field(page, "properties", (!list.is_empty()).then(|| list.into())).unwrap();
}

fn prop(s: &Store, page: &str, id: &str) -> Option<String> {
    let m = s.page_meta(page).unwrap()?;
    m.extra.get("properties")?.as_array()?.iter().find(|p| p["id"] == id)?.get("value")?.as_str().map(String::from)
}

/// Everything a device lists, without what depends on which device it is.
type Listed = (String, String, Option<String>, Option<String>, Option<String>, Vec<(String, Vec<String>, bool)>);

fn listed(s: &Store) -> Vec<Listed> {
    let mut v: Vec<Listed> = s
        .crdt_conflicts()
        .unwrap()
        .into_iter()
        .map(|c| {
            let values = c.values.iter().map(|x| (x.value.to_string(), x.by.iter().map(|b| b.device.clone()).collect(), x.shown)).collect();
            (format!("{:?}", c.kind), c.page_id, c.block_id, c.item, c.field, values)
        })
        .collect();
    v.sort();
    v
}

/// Settle everything a device lists: each value conflict with its value number `n` (modulo).
fn settle(s: &mut Store, n: usize) {
    for c in s.crdt_conflicts().unwrap() {
        if c.kind == ConflictKind::Value {
            s.resolve_value_conflict(c.id, &c.values[n % c.values.len()].value).unwrap();
        } else {
            s.resolve_conflict(c.id, if n % 2 == 0 { Resolution::Keep } else { Resolution::Delete }).unwrap();
        }
    }
}

#[test]
fn a_date_set_to_two_days_at_once_is_asked_and_settled_everywhere() {
    let dir = TempDir::new().unwrap();
    let (mut a, mut b, page) = pair(&dir, &[("x", "one"), ("y", "two")]);
    set_due(&mut a, &page, "x", Some("2026-12-23"));
    set_due(&mut b, &page, "x", Some("2026-12-27"));
    set_due(&mut a, &page, "y", Some("2026-12-24"));
    set_due(&mut b, &page, "y", Some("2026-12-24"));
    sync(&mut a, &mut b);
    assert_eq!(due(&a, &page, "x"), due(&b, &page, "x"), "one value shows meanwhile");
    assert_eq!(listed(&a), listed(&b));
    for s in [&a, &b] {
        consistent(s);
        let c = s.crdt_conflicts().unwrap();
        assert_eq!(c.len(), 1, "the same day on both sides is not a conflict: {c:?}");
        let c = &c[0];
        assert_eq!((c.kind, c.block_id.as_deref(), c.item.as_deref(), c.field.as_deref()), (ConflictKind::Value, Some("x"), None, Some("dueDate")));
        let me = if std::ptr::eq(s, &a) { "a" } else { "b" };
        assert_eq!(c.values.len(), 2);
        assert_eq!(c.values.iter().filter(|v| v.shown).count(), 1);
        for v in &c.values {
            assert_eq!(v.here, v.by[0].device == me);
            assert_eq!(v.value, if v.by[0].device == "a" { "2026-12-23" } else { "2026-12-27" });
        }
        assert_ne!(c.other.as_ref().unwrap().device, me);
    }
    // The one that does not show is chosen.
    let c = a.crdt_conflicts().unwrap().remove(0);
    let pick = c.values.iter().find(|v| !v.shown).unwrap().value.clone();
    assert!(!a.resolve_value_conflict(c.id, &serde_json::json!("2030-01-01")).unwrap(), "not one of the two");
    assert!(a.resolve_value_conflict(c.id, &pick).unwrap());
    assert!(!a.resolve_value_conflict(c.id, &pick).unwrap(), "already settled");
    assert_eq!(due(&a, &page, "x").as_deref(), pick.as_str());
    sync(&mut a, &mut b);
    for s in [&a, &b] {
        assert!(s.crdt_conflicts().unwrap().is_empty());
        assert_eq!(due(s, &page, "x").as_deref(), pick.as_str());
        consistent(s);
    }
    assert_eq!(a.crdt_digest().unwrap(), b.crdt_digest().unwrap());
}

#[test]
fn setting_the_field_again_or_two_choices_at_once_settle_it() {
    for twice in [false, true] {
        let dir = TempDir::new().unwrap();
        let (mut a, mut b, page) = pair(&dir, &[("x", "one")]);
        set_due(&mut a, &page, "x", Some("2026-12-23"));
        set_due(&mut b, &page, "x", None);
        set_due(&mut b, &page, "x", Some("2026-12-27"));
        sync(&mut a, &mut b);
        if twice {
            settle(&mut a, 0);
            settle(&mut b, 1);
        } else {
            set_due(&mut a, &page, "x", None);
            assert!(a.crdt_conflicts().unwrap().is_empty(), "settled here at once");
        }
        sync(&mut a, &mut b);
        for s in [&a, &b] {
            assert!(s.crdt_conflicts().unwrap().is_empty());
            consistent(s);
        }
        assert_eq!(due(&a, &page, "x"), due(&b, &page, "x"));
        assert_eq!(due(&a, &page, "x").is_some(), twice);
    }
}

#[test]
fn a_value_removed_on_one_side_and_changed_on_the_other_is_asked() {
    let dir = TempDir::new().unwrap();
    let (mut a, mut b, page) = pair(&dir, &[("x", "one")]);
    set_due(&mut a, &page, "x", Some("2026-12-20"));
    sync(&mut a, &mut b);
    set_due(&mut a, &page, "x", None);
    set_due(&mut b, &page, "x", Some("2026-12-27"));
    sync(&mut a, &mut b);
    let c = b.crdt_conflicts().unwrap().remove(0);
    assert!(c.values.iter().any(|v| v.value.is_null() && !v.here));
    b.resolve_value_conflict(c.id, &serde_json::Value::Null).unwrap();
    sync(&mut a, &mut b);
    assert_eq!((due(&a, &page, "x"), due(&b, &page, "x")), (None, None));
    assert!(a.crdt_conflicts().unwrap().is_empty() && b.crdt_conflicts().unwrap().is_empty());
}

#[test]
fn page_properties_set_at_once_do_not_undo_each_other() {
    let dir = TempDir::new().unwrap();
    let (mut a, mut b, page) = pair(&dir, &[("x", "one")]);
    for p in ["pa", "pb", "tx"] {
        set_prop(&mut a, &page, p, Some("start"));
    }
    sync(&mut a, &mut b);
    // Two different properties: both stay. A text: both letters. The same one: asked.
    set_prop(&mut a, &page, "pa", Some("A"));
    set_prop(&mut b, &page, "pb", Some("B"));
    set_prop(&mut a, &page, "tx", Some("start!"));
    set_prop(&mut b, &page, "tx", Some("re-start"));
    sync(&mut a, &mut b);
    for s in [&a, &b] {
        assert_eq!((prop(s, &page, "pa").as_deref(), prop(s, &page, "pb").as_deref(), prop(s, &page, "tx").as_deref()), (Some("A"), Some("B"), Some("re-start!")));
        assert!(s.crdt_conflicts().unwrap().is_empty(), "{:?}", s.crdt_conflicts().unwrap());
        consistent(s);
    }
    set_prop(&mut a, &page, "pa", Some("A2"));
    set_prop(&mut b, &page, "pa", Some("B2"));
    sync(&mut a, &mut b);
    let c = b.crdt_conflicts().unwrap();
    assert_eq!(c.len(), 1);
    assert_eq!((c[0].kind, c[0].block_id.as_deref(), c[0].field.as_deref()), (ConflictKind::Value, None, Some("pa")));
    b.resolve_value_conflict(c[0].id, &serde_json::json!("A2")).unwrap();
    sync(&mut a, &mut b);
    for s in [&a, &b] {
        assert_eq!(prop(s, &page, "pa").as_deref(), Some("A2"));
        assert!(s.crdt_conflicts().unwrap().is_empty());
        consistent(s);
    }
    assert_eq!(a.crdt_digest().unwrap(), b.crdt_digest().unwrap());
}

#[test]
fn conflicts_say_who_is_on_the_other_side() {
    let dir = TempDir::new().unwrap();
    let (mut a, mut b, page) = pair(&dir, &[("x", "one"), ("y", "two")]);
    assert!(a.set_device_name("Portátil").unwrap());
    assert!(!a.set_device_name("Portátil").unwrap());
    a.delete_block(&page, "y").unwrap();
    b.update_block_text(&page, "y", "two, edited").unwrap();
    sync(&mut a, &mut b);
    for s in [&a, &b] {
        let other = s.crdt_conflicts().unwrap()[0].other.clone().unwrap();
        assert_eq!((other.device.as_str(), other.name.as_deref()), ("a", Some("Portátil")));
        consistent(s);
    }
}

fn apply(s: &mut Store, op: &Op, n: &mut usize) {
    let live: Vec<String> = s.page_tree().unwrap().into_iter().map(|e| e.meta.id).collect();
    let trashed: Vec<String> = s.list_trashed_pages().unwrap().into_iter().map(|t| t.id).collect();
    match op {
        Op::Insert { page, at, text } => {
            let Some(p) = pick(&live, *page) else { return };
            let ids = ids(s, &p);
            let prev = pick(&ids, *at);
            *n += 1;
            let id = format!("{}-{n}", s.path().file_stem().unwrap().to_string_lossy());
            s.insert_block(&p, prev.as_deref(), None, &para(&id, TEXTS[*text as usize % TEXTS.len()])).unwrap();
        }
        Op::Edit { page, block, text } => {
            let Some(p) = pick(&live, *page) else { return };
            let Some(b) = pick(&ids(s, &p), *block) else { return };
            let old = s.load_blocks(&p).unwrap().into_iter().find(|x| x.id == b).unwrap().text;
            let t = TEXTS[*text as usize % TEXTS.len()];
            let new = if text % 2 == 0 { format!("{old}{t}") } else { t.to_string() };
            s.update_block_text(&p, &b, &new).unwrap();
        }
        Op::Delete { page, block } => {
            let Some(p) = pick(&live, *page) else { return };
            let Some(b) = pick(&ids(s, &p), *block) else { return };
            s.delete_block(&p, &b).unwrap();
        }
        Op::Move { page, block, at } => {
            let Some(p) = pick(&live, *page) else { return };
            let ids = ids(s, &p);
            let Some(b) = pick(&ids, *block) else { return };
            let Some(prev) = pick(&ids, *at) else { return };
            if prev != b {
                s.move_block(&p, &b, Some(&prev), None).unwrap();
            }
        }
        Op::NewPage { parent } => {
            let par = parent.and_then(|i| pick(&live, i));
            s.create_page(par.as_deref(), "new").unwrap();
        }
        Op::MovePage { page, parent } => {
            let Some(p) = pick(&live, *page) else { return };
            let par = parent.and_then(|i| pick(&live, i));
            let _ = s.move_page(&p, par.as_deref(), None); // refuses cycles locally
        }
        Op::Trash { page } => {
            let Some(p) = pick(&live, *page) else { return };
            s.trash_page(&p).unwrap();
        }
        Op::Restore { page } => {
            let Some(p) = pick(&trashed, *page) else { return };
            s.restore_trashed_page(&p).unwrap();
        }
        Op::Rename { page, title } => {
            let Some(p) = pick(&live, *page) else { return };
            s.rename_page(&p, &format!("t{title}")).unwrap();
        }
        Op::Fields { page, block, kind } => {
            let Some(p) = pick(&live, *page) else { return };
            let Some(b) = pick(&ids(s, &p), *block) else { return };
            const KINDS: &[&str] = &["paragraph", "h1", "todo", "code", "quote", "bullet"];
            let k = KINDS[*kind as usize % KINDS.len()];
            let mut extra = serde_json::Map::new();
            if kind % 3 == 0 {
                extra.insert("color".into(), serde_json::json!(format!("c{}", kind % 5)));
            }
            let patch = folio_store::BlockPatch {
                kind: Some(k.into()),
                depth: Some(u32::from(kind % 3)),
                checked: Some((k == "todo").then_some(kind % 2 == 0)),
                extra: Some(extra),
                ..Default::default()
            };
            s.update_block_fields(&p, &b, &patch).unwrap();
        }
        Op::Due { page, block, v } => {
            let Some(p) = pick(&live, *page) else { return };
            let Some(b) = pick(&ids(s, &p), *block) else { return };
            set_due(s, &p, &b, (v % 4 > 0).then(|| format!("2026-12-2{}", v % 4)).as_deref());
        }
        Op::Prop { page, prop, v } => {
            let Some(p) = pick(&live, *page) else { return };
            let id = ["pa", "pb", "tx"][*prop as usize % 3];
            set_prop(s, &p, id, Some(["A", "B", "C"][*v as usize % 3]));
            if prop % 5 == 0 {
                s.set_page_field(&p, "tags", Some(serde_json::json!([format!("t{}", v % 3)]))).unwrap();
            }
        }
        Op::DropProp { page, prop } => {
            let Some(p) = pick(&live, *page) else { return };
            set_prop(s, &p, ["pa", "pb", "tx"][*prop as usize % 3], None);
        }
        Op::Purge { page } => {
            let Some(p) = pick(&trashed, *page) else { return };
            s.purge_trashed_page(&p).unwrap();
        }
    }
}

/// The devices do `steps`, exchange everything, settle what is asked and end with the same.
fn converge(steps: &[Step]) -> Result<(), proptest::test_runner::TestCaseError> {
    let dir = TempDir::new().unwrap();
    let mut s: Vec<Store> = (0..3).map(|i| new_store(&dir, &format!("s{i}"))).collect();
    let p = s[0].create_page(None, "start").unwrap().id;
    s[0].insert_block(&p, None, None, &para("seed", "seed **text**")).unwrap();
    let bytes = s[0].crdt_export_all().unwrap();
    s[1].crdt_import(&bytes).unwrap();
    s[2].crdt_import(&bytes).unwrap();
    let mut n = 0;
    for st in steps {
        match st {
            Step::Do(i, o) => apply(&mut s[*i as usize], o, &mut n),
            Step::Sync(a, b) if a != b => {
                let bytes = s[*a as usize].crdt_export_all().unwrap();
                let rep = s[*b as usize].crdt_import(&bytes).unwrap();
                prop_assert!(rep.rejected.is_empty());
            }
            Step::Sync(..) => {}
        }
        for x in &s {
            let bad = x.check_crdt_consistency().unwrap();
            prop_assert!(bad.is_empty(), "after {:?}: {:?}", st, bad);
        }
    }
    // Everyone gets everything. A page deleted for ever on one device and changed on another
    // waits on the device that changed it (the other one no longer has it) until a person
    // decides: here they keep it, and everyone gets everything again.
    let exchange = |s: &mut Vec<Store>| {
        for _ in 0..2 {
            for a in 0..3 {
                for b in 0..3 {
                    if a != b {
                        let bytes = s[a].crdt_export_all().unwrap();
                        let rep = s[b].crdt_import(&bytes).unwrap();
                        assert!(rep.rejected.is_empty(), "rejected {:?}", rep.rejected);
                    }
                }
            }
        }
    };
    exchange(&mut s);
    for _ in 0..3 {
        let mut any = false;
        for x in s.iter_mut() {
            for c in x.crdt_conflicts().unwrap() {
                if c.kind == ConflictKind::Page {
                    x.resolve_conflict(c.id, Resolution::Keep).unwrap();
                    any = true;
                }
            }
        }
        if !any {
            break;
        }
        exchange(&mut s);
    }
    let v0 = view(&s[0]);
    for x in &s[1..] {
        prop_assert_eq!(&view(x), &v0);
    }
    let d0 = s[0].crdt_digest().unwrap();
    for x in &s {
        prop_assert_eq!(&x.crdt_digest().unwrap(), &d0);
        let bad = x.check_crdt_consistency().unwrap();
        prop_assert!(bad.is_empty(), "{:?}", bad);
        prop_assert_eq!(listed(x), listed(&s[0]));
    }
    // Two people settle everything at once, each their way: nothing left to ask but what one of the two
    // changed under the other's deletion, and that is settled then.
    settle(&mut s[0], 0);
    settle(&mut s[1], 1);
    exchange(&mut s);
    for x in &s {
        prop_assert!(!x.crdt_conflicts().unwrap().iter().any(|c| c.kind == ConflictKind::Value), "{:?}", listed(x));
    }
    for _ in 0..4 {
        settle(&mut s[2], 0);
        exchange(&mut s);
    }
    for x in &s {
        prop_assert!(x.crdt_conflicts().unwrap().is_empty(), "{:?}", listed(x));
        prop_assert_eq!(&view(x), &view(&s[0]));
        prop_assert_eq!(&x.crdt_digest().unwrap(), &s[0].crdt_digest().unwrap());
        let bad = x.check_crdt_consistency().unwrap();
        prop_assert!(bad.is_empty(), "{:?}", bad);
    }
    Ok(())
}

/// Found by `three_devices_converge`: a page deleted for ever on one device and written on another, which keeps it.
#[test]
fn a_page_deleted_for_ever_and_kept_by_another_goes_on() {
    use Step::{Do, Sync};
    let insert = || Op::Insert { page: 0, at: 0, text: 0 };
    converge(&[
        Do(2, Op::Fields { page: 0, block: 0, kind: 0 }),
        Sync(2, 1),
        Do(2, Op::Trash { page: 0 }),
        Do(2, Op::Purge { page: 0 }),
        Do(0, insert()),
        Sync(2, 0),
        Do(0, Op::Prop { page: 0, prop: 0, v: 0 }),
        Sync(0, 2),
        Do(2, insert()),
    ])
    .unwrap();
}

proptest! {
    #![proptest_config(ProptestConfig { cases: std::env::var("FOLIO_CRDT_CASES").ok().and_then(|v| v.parse().ok()).unwrap_or(64), max_shrink_iters: 400, .. ProptestConfig::default() })]
    #[test]
    fn three_devices_converge(steps in proptest::collection::vec(step(), 1..60)) {
        converge(&steps)?;
    }
}

