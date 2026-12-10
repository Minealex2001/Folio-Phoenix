//! Attachments (migration 3), version history (migration 4), trash purge.

use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use folio_core::{Block, PageMeta, blocks_to_jsonl, page_meta_to_canonical_json};
use folio_store::{
    BlockChange, Retention, SnapshotReason, Store, StoreOptions, attachment_hash_from_path, auto_snapshot_due,
};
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

fn real_now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as i64
}

/// A page with exactly `n` blocks `b0..b{n-1}` (text `text {i}`), built in one transaction.
fn page_with(s: &mut Store, n: usize) -> String {
    page_with_prefix(s, n, "b")
}

fn page_with_prefix(s: &mut Store, n: usize, prefix: &str) -> String {
    let p = s.create_page(None, "history").unwrap();
    let keys = folio_store::order::spread(n.max(1));
    let id = p.id.clone();
    s.run_in_tx(|tx| {
        tx.execute("DELETE FROM blocks WHERE page_id = ?1", [&id])?;
        for i in 0..n {
            tx.execute(
                "INSERT INTO blocks(id, page_id, ord, kind, text, depth) VALUES (?1,?2,?3,'paragraph',?4,0)",
                rusqlite::params![format!("{prefix}{i}"), id, keys[i], format!("text {i}")],
            )?;
        }
        Ok(())
    })
    .unwrap();
    p.id
}

fn ids(s: &Store, page: &str) -> Vec<String> {
    s.load_blocks(page).unwrap().into_iter().map(|b| b.id).collect()
}

fn count_files(dir: &Path) -> usize {
    let mut n = 0;
    if let Ok(rd) = fs::read_dir(dir) {
        for e in rd.flatten() {
            if e.path().is_dir() {
                n += count_files(&e.path());
            } else {
                n += 1;
            }
        }
    }
    n
}

// ------------------------------------------------------------ attachments

#[test]
fn attachments_dedup_refs_read_verify() {
    let dir = TempDir::new().unwrap();
    let mut s = new_store(&dir);
    let page = page_with(&mut s, 2);

    let a = s.add_attachment_bytes(b"hello world", Some("Greeting.PNG"), None).unwrap();
    let b = s.add_attachment_bytes(b"hello world", Some("other-name.bin"), None).unwrap();
    assert_eq!(a.hash, b.hash);
    assert_eq!(b.original_name.as_deref(), Some("Greeting.PNG")); // first add wins
    assert_eq!((a.ext.as_str(), a.mime.as_str()), (".png", "image/png"));
    assert_eq!(s.list_attachments().unwrap().len(), 1);
    assert_eq!(count_files(&s.attachments_dir()), 1, "stored once");
    assert_eq!(a.hash.len(), 64);
    let on_disk = s.attachment_path(&a.hash).unwrap().unwrap();
    assert!(on_disk.ends_with(format!("{}/{}/{}", &a.hash[0..2], &a.hash[2..4], a.hash)));
    assert_eq!(s.read_attachment(&a.hash).unwrap(), b"hello world");
    assert_eq!(attachment_hash_from_path(&a.v1_relative_path()), Some(a.hash.clone()));

    // add from a file path (same content again: still one blob)
    let f = dir.path().join("copy.txt");
    fs::write(&f, b"hello world").unwrap();
    let c = s.add_attachment_file(&f).unwrap();
    assert_eq!(c.hash, a.hash);
    let f2 = dir.path().join("two.txt");
    fs::write(&f2, b"another").unwrap();
    let d = s.add_attachment_file(&f2).unwrap();
    assert_ne!(d.hash, a.hash);
    assert_eq!(d.original_name.as_deref(), Some("two.txt"));
    assert_eq!(count_files(&s.attachments_dir()), 2);
    assert!(!s.attachments_dir().join(".tmp").exists() || count_files(&s.attachments_dir().join(".tmp")) == 0);

    // references
    s.add_attachment_ref(&a.hash, &page, "b0").unwrap();
    s.add_attachment_ref(&a.hash, &page, "b0").unwrap(); // idempotent
    s.add_attachment_ref(&a.hash, &page, "b1").unwrap();
    assert_eq!(s.attachment_refs(&a.hash).unwrap().len(), 2);
    assert_eq!(s.page_attachment_refs(&page).unwrap().len(), 2);
    assert!(s.add_attachment_ref(&"0".repeat(64), &page, "b0").is_err());
    assert!(s.remove_attachment_ref(&a.hash, &page, "b1").unwrap());
    assert!(!s.remove_attachment_ref(&a.hash, &page, "b1").unwrap());
    assert_eq!(s.remove_block_attachment_refs(&page, "b0").unwrap(), 1);
    assert!(s.attachment_refs(&a.hash).unwrap().is_empty());

    // verify: clean, then corrupt one file and delete the other
    let r = s.verify_attachments().unwrap();
    assert!(r.is_ok() && r.checked == 2 && r.stray_files.is_empty(), "{r:?}");
    fs::write(s.attachment_path(&a.hash).unwrap().unwrap(), b"hello wurld!!").unwrap();
    fs::remove_file(s.attachment_path(&d.hash).unwrap().unwrap()).unwrap();
    let r = s.verify_attachments().unwrap();
    assert_eq!(r.corrupt, [a.hash.clone()]);
    assert_eq!(r.missing, [d.hash.clone()]);
    assert!(!r.is_ok());
    assert!(s.attachment_path(&d.hash).unwrap().is_none());
    // adding the content again heals the files
    s.add_attachment_bytes(b"hello world", None, None).unwrap();
    s.add_attachment_bytes(b"another", None, None).unwrap();
    assert!(s.verify_attachments().unwrap().is_ok());
    assert_consistent(&s);
}

#[test]
fn attachments_empty_and_unicode_names() {
    let dir = TempDir::new().unwrap();
    let mut s = new_store(&dir);
    let e = s.add_attachment_bytes(b"", Some("vacío ñ.PDF"), None).unwrap();
    assert_eq!((e.size, e.ext.as_str(), e.mime.as_str()), (0, ".pdf", "application/pdf"));
    assert_eq!(s.read_attachment(&e.hash).unwrap(), b"");
    assert!(s.add_attachment_file(&dir.path().join("does-not-exist")).is_err());
    assert!(s.attachment_path("../../etc/passwd").unwrap().is_none());
}

#[test]
fn attachments_gc_grace_and_refs() {
    let dir = TempDir::new().unwrap();
    let mut s = new_store(&dir);
    let page = page_with(&mut s, 1);
    let kept = s.add_attachment_bytes(b"kept", Some("k.txt"), None).unwrap();
    let lost = s.add_attachment_bytes(b"lost", Some("l.txt"), None).unwrap();
    s.add_attachment_ref(&kept.hash, &page, "b0").unwrap();
    let day = Duration::from_secs(86_400);
    let now = real_now_ms();

    // inside the grace period nothing goes
    let r = s.gc_attachments_at(now + 1000, day).unwrap();
    assert_eq!((r.removed, r.kept_in_grace), (0, 1));
    assert!(s.attachment_path(&lost.hash).unwrap().is_some());
    // after it, only the unreferenced one
    let blob = s.attachment_path(&lost.hash).unwrap().unwrap();
    let r = s.gc_attachments_at(now + 2 * 86_400_000, day).unwrap();
    assert_eq!((r.removed, r.freed_bytes), (1, 4));
    assert!(s.attachment_info(&lost.hash).unwrap().is_none());
    assert!(!blob.exists());
    assert!(!blob.parent().unwrap().exists(), "empty shard directories are removed");
    assert_eq!(s.read_attachment(&kept.hash).unwrap(), b"kept");
    // re-adding the content restarts the grace period (touched_at), even for an old row
    let kept2 = s.add_attachment_bytes(b"lost", None, None).unwrap();
    assert_eq!(kept2.hash, lost.hash);
    assert_eq!(s.gc_attachments_at(real_now_ms() + 1000, day).unwrap().removed, 0);
    // dropping the last reference makes the kept one collectable
    s.remove_attachment_ref(&kept.hash, &page, "b0").unwrap();
    assert_eq!(s.gc_attachments_at(now + 3 * 86_400_000, day).unwrap().removed, 2);
    assert_eq!(count_files(&s.attachments_dir()), 0);
    assert_consistent(&s);
}

#[test]
fn attachments_gc_sweeps_stray_files() {
    let dir = TempDir::new().unwrap();
    let mut s = new_store(&dir);
    let a = s.add_attachment_bytes(b"x", None, None).unwrap();
    let tmp = s.attachments_dir().join(".tmp");
    fs::create_dir_all(&tmp).unwrap();
    fs::write(tmp.join("leftover"), b"half a file").unwrap();
    let stray_hash = "ab".repeat(32);
    let stray = s.attachments_dir().join("ab").join("ab").join(&stray_hash);
    fs::create_dir_all(stray.parent().unwrap()).unwrap();
    fs::write(&stray, b"no row").unwrap();
    let v = s.verify_attachments().unwrap();
    assert_eq!(v.stray_files.len(), 2);
    assert!(v.is_ok());
    // young files stay, old ones go
    let r = s.gc_attachments_at(real_now_ms(), Duration::from_secs(3600)).unwrap();
    assert_eq!(r.stray_files_removed, 0);
    let r = s.gc_attachments_at(real_now_ms() + 2 * 3_600_000, Duration::from_secs(3600)).unwrap();
    assert_eq!(r.stray_files_removed, 2);
    assert_eq!(r.removed, 1); // `a` is unreferenced too
    assert!(s.attachment_info(&a.hash).unwrap().is_none());
}

fn write_page(repo: &Path, id: &str, blocks: &[Block]) {
    let meta = PageMeta { id: id.into(), title: format!("t{id}"), emoji: None, parent_id: None, trashed_at: None, extra: Default::default() };
    let d = repo.join("pages").join(&id[..2]).join(id);
    fs::create_dir_all(&d).unwrap();
    fs::write(d.join("meta.json"), page_meta_to_canonical_json(&meta)).unwrap();
    fs::write(d.join("blocks.jsonl"), blocks_to_jsonl(blocks)).unwrap();
}

/// `<vault>/repo` + `<vault>/attachments`, the layout the old app writes.
fn vault_with_attachments(vault: &Path) -> std::path::PathBuf {
    let repo = vault.join("repo");
    write_page(
        &repo,
        "p1aa",
        &[blk("i1", "attachments/uuid-1.png"), blk("i2", "attachments/dup-of-1.png"), blk("i3", "attachments/missing.png"), blk("t", "plain")],
    );
    write_page(&repo, "p2bb", &[blk("i4", "attachments/doc.pdf")]);
    let att = vault.join("attachments");
    fs::create_dir_all(&att).unwrap();
    fs::write(att.join("uuid-1.png"), b"PNG-BYTES-1").unwrap();
    fs::write(att.join("dup-of-1.png"), b"PNG-BYTES-1").unwrap();
    fs::write(att.join("doc.pdf"), b"%PDF fake").unwrap();
    fs::write(att.join("orphan.txt"), b"nobody uses me").unwrap();
    repo
}

#[test]
fn v1_attachments_import_and_export_round_trip() {
    let dir = TempDir::new().unwrap();
    let vault = dir.path().join("vault");
    let repo = vault_with_attachments(&vault);
    let mut s = new_store(&dir);
    s.import_v1(&repo).unwrap();
    assert_consistent(&s);

    // 4 files, 3 distinct contents
    let all = s.list_attachments().unwrap();
    assert_eq!(all.len(), 3);
    let png = all.iter().find(|a| a.size == 11).unwrap();
    assert_eq!(s.read_attachment(&png.hash).unwrap(), b"PNG-BYTES-1");
    // blocks i1 and i2 both refer to the same blob; i4 to the pdf; the missing one to nothing
    let refs = s.attachment_refs(&png.hash).unwrap();
    assert_eq!(refs.iter().map(|r| r.block_id.as_str()).collect::<Vec<_>>(), ["i1", "i2"]);
    let pdf = all.iter().find(|a| a.ext == ".pdf").unwrap();
    assert_eq!(s.attachment_refs(&pdf.hash).unwrap()[0].page_id, "p2bb");
    // the orphan is pinned at vault level, so GC leaves it alone
    let orphan = all.iter().find(|a| a.ext == ".txt").unwrap();
    assert_eq!(s.attachment_refs(&orphan.hash).unwrap()[0].page_id, "");
    let far = real_now_ms() + 365 * 86_400_000;
    assert_eq!(s.gc_attachments_at(far, Duration::from_secs(3600)).unwrap().removed, 0);
    assert!(s.verify_attachments().unwrap().is_ok());
    // running it again changes nothing
    let again = s.import_v1_attachments(&repo).unwrap();
    assert_eq!((again.files, again.new_blobs, again.refs_added, again.missing_files), (4, 0, 0, 1));
    assert_eq!(s.list_attachments().unwrap().len(), 3);

    // export: pages byte-identical to a plain export, attachments under their v1 names
    let out_vault = dir.path().join("out");
    let out_repo = out_vault.join("repo");
    s.export_v1(&out_repo).unwrap();
    let att = out_vault.join("attachments");
    assert_eq!(fs::read(att.join("uuid-1.png")).unwrap(), b"PNG-BYTES-1");
    assert_eq!(fs::read(att.join("dup-of-1.png")).unwrap(), b"PNG-BYTES-1");
    assert_eq!(fs::read(att.join("doc.pdf")).unwrap(), b"%PDF fake");
    assert_eq!(fs::read(att.join("orphan.txt")).unwrap(), b"nobody uses me");
    for p in ["p1aa", "p2bb"] {
        let rel = Path::new("pages").join(&p[..2]).join(p).join("blocks.jsonl");
        assert_eq!(fs::read(repo.join(&rel)).unwrap(), fs::read(out_repo.join(&rel)).unwrap());
    }
    // and that export imports again with the same attachments
    let mut s2 = Store::create(dir.path().join("second.folio"), StoreOptions::default()).unwrap();
    s2.import_v1(&out_repo).unwrap();
    let h1: HashSet<String> = s.list_attachments().unwrap().into_iter().map(|a| a.hash).collect();
    let h2: HashSet<String> = s2.list_attachments().unwrap().into_iter().map(|a| a.hash).collect();
    assert_eq!(h1, h2);
}

#[test]
fn export_without_attachments_writes_no_attachment_dir_and_canonical_names_for_new_ones() {
    let dir = TempDir::new().unwrap();
    let mut s = new_store(&dir);
    let page = page_with(&mut s, 1);
    s.export_v1(&dir.path().join("plain")).unwrap();
    assert!(!dir.path().join("plain").join("attachments").exists());
    // an attachment added through the API and referenced exports as attachments/<hash><ext>
    let a = s.add_attachment_bytes(b"img", Some("pic.jpg"), None).unwrap();
    s.add_attachment_ref(&a.hash, &page, "b0").unwrap();
    let unref = s.add_attachment_bytes(b"not used", Some("x.txt"), None).unwrap();
    s.export_v1(&dir.path().join("e").join("repo")).unwrap();
    let names: Vec<String> = fs::read_dir(dir.path().join("e").join("attachments"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, [format!("{}.jpg", a.hash)]);
    let _ = unref;
    // a missing blob is an error, not a silent hole
    fs::remove_file(s.attachment_path(&a.hash).unwrap().unwrap()).unwrap();
    assert!(s.export_v1(&dir.path().join("e2").join("repo")).is_err());
}

// ---------------------------------------------------------------- history

#[test]
fn snapshot_round_trip_list_and_dedup() {
    let dir = TempDir::new().unwrap();
    let mut s = new_store(&dir);
    let page = page_with(&mut s, 3000);
    s.set_actor("tester");
    let s1 = s.create_snapshot_at(&page, SnapshotReason::Manual, Some("first"), 1_000).unwrap();
    assert_eq!((s1.n_blocks, s1.label.as_deref(), s1.reason), (3000, Some("first"), SnapshotReason::Manual));
    let loaded = s.load_snapshot(s1.id).unwrap().unwrap();
    assert_eq!(loaded.blocks, s.load_blocks(&page).unwrap());
    assert_eq!(loaded.meta.title, "history");

    let chunk_bytes = |s: &Store| s.object_bytes(&["history_chunks"]).unwrap();
    let before = chunk_bytes(&s);
    // identical content again: no new chunk data
    let s2 = s.create_snapshot_at(&page, SnapshotReason::Manual, None, 2_000).unwrap();
    s.checkpoint().unwrap();
    assert_eq!(chunk_bytes(&s), before);
    // one small edit: a chunk or two, far from the whole page
    s.update_block_text(&page, "b1500", "edited").unwrap();
    let s3 = s.create_snapshot_at(&page, SnapshotReason::Manual, None, 3_000).unwrap();
    let grown = chunk_bytes(&s) - before;
    assert!(grown < before / 10, "grew {grown} of {before}");
    assert_eq!(s.load_snapshot(s3.id).unwrap().unwrap().blocks[1500].text, "edited");
    assert_eq!(s.load_snapshot(s2.id).unwrap().unwrap().blocks[1500].text, "text 1500");

    let listed = s.list_snapshots(&page).unwrap();
    assert_eq!(listed.iter().map(|i| i.id).collect::<Vec<_>>(), [s3.id, s2.id, s1.id]); // newest first
    assert!(s.load_snapshot(9999).unwrap().is_none());
    assert!(s.create_snapshot(&"missing".to_string(), SnapshotReason::Manual, None).is_err());
    let kinds: Vec<String> = s.page_history(&page, 50).unwrap().into_iter().map(|o| o.kind).collect();
    assert!(kinds.iter().filter(|k| *k == "history.snapshot").count() == 3);
    assert_consistent(&s);
}

#[test]
fn damaged_chunk_is_detected() {
    let dir = TempDir::new().unwrap();
    let mut s = new_store(&dir);
    let page = page_with(&mut s, 50);
    let snap = s.create_snapshot(&page, SnapshotReason::Manual, None).unwrap();
    s.run_in_tx(|tx| {
        tx.execute("UPDATE history_chunks SET data = x'41'", [])?;
        Ok(())
    })
    .unwrap();
    assert!(s.load_snapshot(snap.id).is_err());
}

#[test]
fn diff_snapshots_and_current() {
    let dir = TempDir::new().unwrap();
    let mut s = new_store(&dir);
    let page = page_with(&mut s, 6); // b0..b5
    let a = s.create_snapshot(&page, SnapshotReason::Manual, None).unwrap();
    s.update_block_text(&page, "b1", "changed").unwrap();
    s.delete_block(&page, "b2").unwrap();
    s.insert_block_between(&page, Some("b5"), None, &blk("new", "n")).unwrap();
    s.move_block(&page, "b0", Some("b4"), Some("b5")).unwrap();
    s.rename_page(&page, "renamed").unwrap();
    let b = s.create_snapshot(&page, SnapshotReason::Manual, None).unwrap();

    for d in [s.diff_snapshots(a.id, b.id).unwrap(), s.diff_snapshot_to_current(a.id).unwrap()] {
        assert_eq!(d.meta_fields, ["title"]);
        let mut kinds: Vec<String> = d
            .changes
            .iter()
            .map(|c| match c {
                BlockChange::Added { block, .. } => format!("added {}", block.id),
                BlockChange::Removed { block, .. } => format!("removed {}", block.id),
                BlockChange::Changed { id, fields, .. } => format!("changed {id} {fields:?}"),
                BlockChange::Moved { id, .. } => format!("moved {id}"),
            })
            .collect();
        kinds.sort();
        assert_eq!(kinds, ["added new", "changed b1 [\"text\"]", "moved b0", "removed b2"]);
    }
    assert!(s.diff_snapshots(a.id, a.id).unwrap().is_empty());
    assert!(s.diff_snapshot_to_current(b.id).unwrap().is_empty());
    assert!(s.diff_snapshots(a.id, 999).is_err());
}

#[test]
fn restore_is_undoable_and_keeps_rules() {
    let dir = TempDir::new().unwrap();
    let mut s = new_store(&dir);
    let page = page_with(&mut s, 8); // b0..b7
    let other = s.create_page(None, "other").unwrap().id;
    let snap = s.create_snapshot(&page, SnapshotReason::Manual, Some("good")).unwrap();
    let original = s.load_blocks(&page).unwrap();
    let rows_before: Vec<_> = original.iter().map(|b| s.block_row(&page, &b.id).unwrap().unwrap()).collect();

    // wreck the page: edit, delete, add, move, rename
    s.update_block_text(&page, "b0", "wrecked").unwrap();
    s.delete_block(&page, "b3").unwrap();
    s.delete_block(&page, "b4").unwrap();
    s.insert_block_between(&page, Some("b1"), Some("b2"), &blk("extra1", "x")).unwrap();
    s.move_block(&page, "b7", None, Some("b0")).unwrap();
    s.move_block(&page, "b1", Some("b6"), None).unwrap();
    s.rename_page(&page, "wrecked title").unwrap();
    // b3's id now belongs to another page (a moved-away block), so restore must not reuse it
    s.insert_block_between(&other, None, None, &blk("b3", "squatter")).unwrap();
    let wrecked = s.load_blocks(&page).unwrap();

    let rep = s.restore_snapshot(snap.id).unwrap();
    assert_eq!(rep.before.reason, SnapshotReason::BeforeRestore);
    assert_eq!(rep.ids_remapped, 1);
    assert_eq!((rep.inserted, rep.deleted), (2, 1)); // b3, b4 back (new rows); extra1 gone
    assert!(rep.meta_changed);
    let now = s.load_blocks(&page).unwrap();
    // same content in the same order (b3 under a fresh id)
    assert_eq!(now.len(), original.len());
    for (n, o) in now.iter().zip(&original) {
        assert_eq!((&n.text, &n.kind, n.depth), (&o.text, &o.kind, o.depth));
        if o.id != "b3" {
            assert_eq!(n.id, o.id);
        } else {
            assert_ne!(n.id, "b3");
        }
    }
    assert_eq!(s.load_blocks(&other).unwrap().iter().find(|b| b.id == "b3").unwrap().text, "squatter"); // untouched
    // rows that were kept keep their row handle
    for (i, b) in original.iter().enumerate() {
        if !["b3", "b4"].contains(&b.id.as_str()) {
            assert_eq!(s.block_row(&page, &b.id).unwrap(), Some(rows_before[i]));
        }
    }
    // order keys are valid and strictly increasing; ids unique across the notebook
    let keys = s.block_keys(&page).unwrap();
    assert!(keys.windows(2).all(|w| w[0] < w[1]) && keys.iter().all(|k| folio_store::order::is_valid_key(k)));
    assert_eq!(s.page_tree().unwrap().iter().find(|e| e.meta.id == page).unwrap().meta.title, "history");
    assert_consistent(&s);
    // FTS follows
    assert!(s.search("wrecked", 10).unwrap().is_empty());

    // undo: restore the before-restore snapshot
    s.restore_snapshot(rep.before.id).unwrap();
    let back = s.load_blocks(&page).unwrap();
    let strip = |v: &[Block]| v.iter().map(|b| (b.text.clone(), b.kind.clone())).collect::<Vec<_>>();
    assert_eq!(strip(&back), strip(&wrecked));
    assert_eq!(s.list_snapshots(&page).unwrap().len(), 3); // good, before restore, before undo
    assert_consistent(&s);
}

#[test]
fn restore_keeps_v1_ids_and_handles_a_big_reorder() {
    let dir = TempDir::new().unwrap();
    let mut s = new_store(&dir);
    let page = page_with(&mut s, 600);
    let snap = s.create_snapshot(&page, SnapshotReason::Manual, None).unwrap();
    let original: Vec<String> = ids(&s, &page);
    // reverse the page: every block moves
    let mut ord = original.clone();
    ord.reverse();
    s.run_in_tx(|tx| {
        let keys = folio_store::order::spread(ord.len());
        for (i, id) in ord.iter().enumerate() {
            tx.execute("UPDATE blocks SET ord = '~' || seq WHERE id = ?1", [id])?;
            let _ = i;
        }
        for (i, id) in ord.iter().enumerate() {
            tx.execute("UPDATE blocks SET ord = ?1 WHERE id = ?2", rusqlite::params![keys[i], id])?;
        }
        tx.execute("UPDATE blocks SET v1_id = 'legacy' WHERE id = 'b10'", [])?;
        Ok(())
    })
    .unwrap();
    assert_ne!(ids(&s, &page), original);
    let rep = s.restore_snapshot(snap.id).unwrap();
    assert_eq!(ids(&s, &page), original);
    assert!(rep.rekeyed > 0 && rep.rekeyed < 600, "only the blocks off the longest run get new keys: {}", rep.rekeyed);
    assert_eq!(s.block_v1_id(&page, "b10").unwrap().as_deref(), Some("legacy"));
    let keys = s.block_keys(&page).unwrap();
    assert!(keys.windows(2).all(|w| w[0] < w[1]));
    assert_consistent(&s);
}

#[test]
fn restore_after_hammering_one_spot_still_has_short_keys() {
    let dir = TempDir::new().unwrap();
    let mut s = new_store(&dir);
    let page = page_with(&mut s, 5);
    let snap = s.create_snapshot(&page, SnapshotReason::Manual, None).unwrap();
    for i in 0..200 {
        s.insert_block_between(&page, Some("b1"), Some("b2"), &blk(&format!("h{i}"), "h")).unwrap();
    }
    s.restore_snapshot(snap.id).unwrap();
    assert_eq!(ids(&s, &page), ["b0", "b1", "b2", "b3", "b4"]);
    assert!(s.block_keys(&page).unwrap().iter().all(|k| k.len() <= folio_store::order::MAX_KEY_LEN));
    assert_consistent(&s);
}

#[test]
fn auto_snapshot_policy_on_the_store() {
    let dir = TempDir::new().unwrap();
    let mut s = new_store(&dir);
    let page = page_with(&mut s, 5);
    let ten = Duration::from_secs(600);
    let t0 = 1_000_000_000i64;
    // first call: no snapshot yet -> taken
    let a = s.maybe_auto_snapshot_at(&page, t0, ten).unwrap().unwrap();
    assert_eq!(a.reason, SnapshotReason::Auto);
    // nothing edited since: never due, however late
    assert!(s.maybe_auto_snapshot_at(&page, t0 + 86_400_000, ten).unwrap().is_none());
    // edited, but too soon
    s.update_block_text(&page, "b0", "x").unwrap();
    assert!(s.maybe_auto_snapshot_at(&page, t0 + 599_000, ten).unwrap().is_none());
    // edited and old enough
    let b = s.maybe_auto_snapshot_at(&page, t0 + 600_000, ten).unwrap().unwrap();
    assert_eq!(s.load_snapshot(b.id).unwrap().unwrap().blocks[0].text, "x");
    // edit then edit back: dirty, but identical content -> no new snapshot, and no longer dirty
    s.update_block_text(&page, "b0", "y").unwrap();
    s.update_block_text(&page, "b0", "x").unwrap();
    assert!(s.maybe_auto_snapshot_at(&page, t0 + 2_000_000, ten).unwrap().is_none());
    assert_eq!(s.list_snapshots(&page).unwrap().len(), 2);
    // taking a snapshot or restoring is not an "edit"
    s.create_snapshot_at(&page, SnapshotReason::Manual, None, t0 + 3_000_000).unwrap();
    assert!(s.maybe_auto_snapshot_at(&page, t0 + 9_000_000, ten).unwrap().is_none());
    assert!(auto_snapshot_due(None, true, 0, 1));
}

#[test]
fn prune_applies_retention_and_frees_chunks() {
    let dir = TempDir::new().unwrap();
    let mut s = new_store(&dir);
    let page = page_with(&mut s, 400);
    let day = 86_400_000i64;
    let now = 100 * day;
    let mut made = Vec::new();
    // 40 snapshots, one every 6 h, each with a different edit; oldest 10 days ago
    for i in 0..40 {
        s.update_block_text(&page, &format!("b{}", i * 7), &format!("edit {i}")).unwrap();
        let ts = now - (39 - i) * (day / 4);
        made.push(s.create_snapshot_at(&page, SnapshotReason::Auto, None, ts).unwrap());
    }
    s.set_snapshot_pinned(made[0].id, true).unwrap();
    let chunks_before = s.object_bytes(&["history_chunks"]).unwrap();
    let rep = s.prune_snapshots_at(Some(&page), now, &Retention { keep_all_ms: day, max_age_ms: 365 * day, max_count: 100 }).unwrap();
    let left = s.list_snapshots(&page).unwrap();
    // last 24 h (4-5 snapshots) kept; older days thinned to one per UTC day; the pinned oldest kept
    assert_eq!(rep.snapshots_deleted, 40 - left.len());
    assert!(left.len() < 20 && left.len() >= 8, "{}", left.len());
    assert!(left.iter().any(|i| i.id == made[0].id));
    assert!(left.iter().any(|i| i.id == made[39].id));
    let days: Vec<i64> = left.iter().filter(|i| now - i.created_at_ms >= day && !i.pinned).map(|i| i.created_at_ms.div_euclid(day)).collect();
    assert_eq!(days.len(), days.iter().collect::<HashSet<_>>().len(), "one per day");
    assert!(rep.chunks_deleted > 0 && rep.bytes_freed > 0);
    let _ = chunks_before;
    // everything that is left still loads (no chunk was swept from under a live snapshot)
    for i in &left {
        assert_eq!(s.load_snapshot(i.id).unwrap().unwrap().blocks.len(), 400);
    }
    // count cap across all pages
    let r = s.prune_snapshots_at(None, now, &Retention { keep_all_ms: 365 * day, max_age_ms: 400 * day, max_count: 3 }).unwrap();
    assert_eq!(s.list_snapshots(&page).unwrap().len(), 3 + 1); // + pinned
    assert!(r.snapshots_deleted > 0);
    assert!(s.delete_snapshot(s.list_snapshots(&page).unwrap()[0].id).unwrap());
    assert_consistent(&s);
}

// ------------------------------------------------------------------ trash

#[test]
fn purge_trash_after_retention() {
    let dir = TempDir::new().unwrap();
    let mut s = new_store(&dir);
    let old = page_with(&mut s, 20);
    let child = s.create_page(Some(&old), "child").unwrap().id;
    let live = page_with_prefix(&mut s, 5, "l");
    let att = s.add_attachment_bytes(b"pinned by old page", Some("a.txt"), None).unwrap();
    s.add_attachment_ref(&att.hash, &old, "b0").unwrap();
    s.create_snapshot(&old, SnapshotReason::Manual, None).unwrap();
    s.trash_page(&old).unwrap(); // trashes the child as well
    let thirty = Duration::from_secs(30 * 86_400);
    let now = real_now_ms();

    // 29 days later: still there
    let r = s.purge_trash_at(now + 29 * 86_400_000, thirty).unwrap();
    assert_eq!(r.pages, 0);
    assert_eq!(s.counts().unwrap().pages, 3);
    // 31 days later: both trashed pages go, live page stays
    let r = s.purge_trash_at(now + 31 * 86_400_000, thirty).unwrap();
    assert_eq!((r.pages, r.blocks, r.snapshots), (2, 21, 1));
    let c = s.counts().unwrap();
    assert_eq!((c.pages, c.blocks), (1, 5));
    assert!(s.load_blocks(&child).unwrap().is_empty());
    assert!(s.list_snapshots(&old).unwrap().is_empty());
    assert!(s.page_attachment_refs(&old).unwrap().is_empty());
    assert_eq!(s.object_bytes(&["history_chunks"]).is_some(), true);
    assert_eq!(s.load_blocks(&live).unwrap().len(), 5);
    assert!(s.search("text", 10).unwrap().iter().all(|h| h.page_id == live)); // FTS cleaned
    // the attachment is now unreferenced and GC can free it
    assert_eq!(s.gc_attachments_at(now + 40 * 86_400_000, Duration::from_secs(3600)).unwrap().removed, 1);
    assert_consistent(&s);
    // real-clock variant: nothing is 30 days old
    s.trash_page(&live).unwrap();
    assert_eq!(s.purge_trash(thirty).unwrap().pages, 0);
    assert_eq!(s.purge_trash(Duration::ZERO).unwrap().pages, 1);
}

// -------------------------------------------------------------- migration

#[test]
fn version_2_database_is_upgraded_in_place() {
    use rusqlite::Connection;
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("v2.folio");
    {
        let c = Connection::open(&path).unwrap();
        c.pragma_update(None, "journal_mode", "WAL").unwrap();
        c.execute_batch(
            "CREATE TABLE schema_version (version INTEGER PRIMARY KEY, name TEXT NOT NULL, applied_at INTEGER NOT NULL);",
        )
        .unwrap();
        c.execute_batch(folio_store::schema::MIGRATIONS[0].sql).unwrap();
        c.execute_batch(folio_store::schema::MIGRATIONS[1].sql).unwrap();
        c.execute_batch("INSERT INTO schema_version VALUES (1,'initial',0),(2,'unique_block_ids',0);").unwrap();
        c.execute_batch(
            "INSERT INTO pages(id, sort_key, title) VALUES ('P1','k','one');
             INSERT INTO blocks(id,page_id,ord,kind,text) VALUES ('a','P1','k','paragraph','hello'),('b','P1','m','paragraph','world');",
        )
        .unwrap();
        let v: i64 = c.query_row("SELECT MAX(version) FROM schema_version", [], |r| r.get(0)).unwrap();
        assert_eq!(v, 2);
    }
    let mut s = Store::open(&path, StoreOptions::default()).unwrap();
    assert_eq!(s.schema_version().unwrap(), folio_store::schema::latest_version());
    assert_eq!(s.schema_version().unwrap(), folio_store::schema::latest_version());
    assert_consistent(&s);
    // old data intact
    assert_eq!(s.load_blocks("P1").unwrap().iter().map(|b| b.text.as_str()).collect::<Vec<_>>(), ["hello", "world"]);
    // the new features work on it
    let a = s.add_attachment_bytes(b"x", Some("x.txt"), None).unwrap();
    s.add_attachment_ref(&a.hash, "P1", "a").unwrap();
    let snap = s.create_snapshot("P1", SnapshotReason::Manual, None).unwrap();
    s.update_block_text("P1", "a", "changed").unwrap();
    s.restore_snapshot(snap.id).unwrap();
    assert_eq!(s.load_blocks("P1").unwrap()[0].text, "hello");
    drop(s);
    // reopening does not migrate again and an older build's refusal logic is unchanged
    let s = Store::open(&path, StoreOptions::default()).unwrap();
    assert_eq!(s.schema_version().unwrap(), folio_store::schema::latest_version());
    assert_eq!(s.list_snapshots("P1").unwrap().len(), 2);
}
