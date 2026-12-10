//! Link index: encrypted notebooks, conversion, v1 import, history restore, reopen.

use folio_core::Block;
use folio_store::synth::{SynthSpec, generate_v1_vault};
use folio_store::{KdfParams, SnapshotReason, Store, StoreOptions, TargetState, folio_page_uri};
use serde_json::json;

const PW: &str = "correct horse battery staple";

fn blk(id: &str, kind: &str, text: &str) -> Block {
    serde_json::from_value(json!({"id": id, "type": kind, "text": text})).unwrap()
}

fn fill(s: &mut Store) -> (String, String) {
    let a = s.create_page(None, "Alpha").unwrap();
    let b = s.create_page(None, "Beta").unwrap();
    s.insert_block(&b.id, None, None, &blk("b1", "paragraph", &format!("go to [@Alpha]({}) now", folio_page_uri(&a.id)))).unwrap();
    s.insert_block(&b.id, Some("b1"), None, &blk("b2", "child_page", &a.id)).unwrap();
    s.insert_block(&b.id, Some("b2"), None, &blk("b3", "paragraph", "see https://example.com/x")).unwrap();
    (a.id, b.id)
}

fn check(s: &Store, a: &str, b: &str) {
    let g = s.backlinks(a, 10).unwrap();
    assert_eq!(g.len(), 1);
    assert_eq!(g[0].page_id, b);
    assert_eq!(g[0].links.len(), 2);
    assert_eq!(s.outgoing(b).unwrap().len(), 2);
    assert_eq!(s.external_urls(b).unwrap().len(), 1);
    assert_eq!(s.graph(false).unwrap().edges.len(), 1);
}

#[test]
fn works_on_an_encrypted_notebook_and_survives_conversion_both_ways() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("nb.folio");
    let mut s = Store::create_encrypted_with(&db, StoreOptions::default(), PW, KdfParams::insecure_fast_for_tests()).unwrap();
    assert!(s.is_encrypted());
    let (a, b) = fill(&mut s);
    check(&s, &a, &b);
    s.update_block_text(&b, "b1", "no link any more").unwrap();
    assert_eq!(s.backlinks(&a, 10).unwrap()[0].links.len(), 1);
    s.update_block_text(&b, "b1", &format!("[@Alpha]({})", folio_page_uri(&a))).unwrap();
    drop(s);
    // reopen with the password: the index is inside the encrypted file
    let s = Store::open_with_password(&db, StoreOptions::default(), PW).unwrap();
    check(&s, &a, &b);
    assert!(s.check_consistency().unwrap().is_empty());
    // encrypted -> plain
    let s = s.decrypt_notebook(PW).unwrap();
    check(&s, &a, &b);
    // plain -> encrypted again
    let s = s.encrypt_notebook_with(PW, KdfParams::insecure_fast_for_tests()).unwrap();
    check(&s, &a, &b);
    assert!(s.check_consistency().unwrap().is_empty());
}

#[test]
fn a_notebook_without_an_index_is_built_in_slices_and_matches_the_incremental_one() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("nb.db");
    let mut s = Store::create(&db, StoreOptions::default()).unwrap();
    let (a, b) = fill(&mut s);
    let before = (s.outgoing(&b).unwrap(), s.backlinks(&a, 10).unwrap());
    drop(s);
    // pretend an older build wrote the notebook: no link tables at all
    {
        let c = rusqlite::Connection::open(&db).unwrap();
        c.execute_batch("DROP TRIGGER links_ai; DROP TRIGGER links_au; DROP TRIGGER links_ad; DROP TABLE links; DROP TABLE link_urls; DROP TABLE link_dirty; DROP TABLE link_meta;")
            .unwrap();
    }
    let mut s = Store::open(&db, StoreOptions::default()).unwrap(); // lazy schema creation
    let st = s.link_index_status().unwrap();
    assert!(!st.built);
    assert_eq!((st.links, st.urls), (0, 0));
    assert!(s.backlinks(&a, 10).unwrap().is_empty());
    let mut cur = 0;
    while let Some(n) = s.links_build_step(cur, 2).unwrap() {
        cur = n;
    }
    assert!(s.link_index_status().unwrap().built);
    assert_eq!((s.outgoing(&b).unwrap(), s.backlinks(&a, 10).unwrap()), before);
}

#[test]
fn v1_import_then_build_then_edits() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    generate_v1_vault(&repo, SynthSpec { pages: 30, blocks_per_page: 20, seed: 3, ..Default::default() }).unwrap();
    let mut s = Store::create(dir.path().join("n.db"), StoreOptions::default()).unwrap();
    s.import_v1(&repo).unwrap();
    // put links into imported blocks with plain SQL (a v1 vault from the old app would have them)
    let tree = s.page_tree().unwrap();
    let (p0, p1) = (tree[0].meta.id.clone(), tree[1].meta.id.clone());
    let target = tree[2].meta.id.clone();
    let first0 = s.load_blocks(&p0).unwrap()[0].id.clone();
    let first1 = s.load_blocks(&p1).unwrap()[0].id.clone();
    s.run_in_tx(|tx| {
        tx.execute(
            "UPDATE blocks SET text = ?1 WHERE id = ?2",
            rusqlite::params![format!("x [@T]({}) y", folio_page_uri(&target)), first0],
        )?;
        tx.execute("UPDATE blocks SET kind = 'child_page', text = ?1 WHERE id = ?2", rusqlite::params![target, first1])?;
        Ok(())
    })
    .unwrap();
    assert!(!s.link_index_status().unwrap().built);
    s.rebuild_link_index(50).unwrap();
    let st = s.link_index_status().unwrap();
    assert!(st.built && st.dirty == 0 && st.links == 2, "{st:?}");
    let g = s.backlinks(&target, 10).unwrap();
    assert_eq!(g.len(), 2);
    // trash the target: both links become broken
    s.trash_page(&target).unwrap();
    let br = s.broken_links(None, 10).unwrap();
    assert_eq!(br.len(), 2);
    assert!(br.iter().all(|l| l.state == TargetState::Trashed));
    assert!(s.check_consistency().unwrap().is_empty());
}

#[test]
fn history_restore_keeps_the_index_in_step() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Store::create(dir.path().join("n.db"), StoreOptions::default()).unwrap();
    let (a, b) = fill(&mut s);
    let snap = s.create_snapshot(&b, SnapshotReason::Manual, Some("with links")).unwrap();
    s.update_block_text(&b, "b1", "plain").unwrap();
    s.delete_block(&b, "b2").unwrap();
    assert!(s.backlinks(&a, 10).unwrap().is_empty());
    s.restore_snapshot(snap.id).unwrap();
    assert_eq!(s.link_index_status().unwrap().dirty, 0);
    check(&s, &a, &b);
}
