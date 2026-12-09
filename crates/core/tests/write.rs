use folio_core::*;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn block(id: &str, text: &str) -> Block {
    serde_json::from_value(serde_json::json!({"id": id, "type": "paragraph", "text": text})).unwrap()
}

fn write_page(repo: &Path, id: &str, meta: &str) {
    let d = repo.join("pages").join(&id[..2]).join(id);
    fs::create_dir_all(&d).unwrap();
    fs::write(d.join("meta.json"), meta).unwrap();
}

fn blocks_path(repo: &Path, id: &str) -> PathBuf {
    repo.join("pages").join(&id[..2]).join(id).join("blocks.jsonl")
}

fn meta_path(repo: &Path, id: &str) -> PathBuf {
    repo.join("pages").join(&id[..2]).join(id).join("meta.json")
}

fn seq(v: &Vault) -> Vec<(String, u32)> {
    v.page_tree().unwrap().iter().map(|e| (e.meta.id.clone(), e.depth)).collect()
}

fn tree(repo: &Path) -> serde_json::Value {
    serde_json::from_slice(&fs::read(repo.join("tree.json")).unwrap()).unwrap()
}

fn list(v: &serde_json::Value, key: &str) -> Vec<String> {
    v[key].as_array().map(|a| a.iter().map(|x| x.as_str().unwrap().to_string()).collect()).unwrap_or_default()
}

/// A repo with two live roots `aa-1`, `bb-2` (so trashing one is allowed).
fn repo_two_roots() -> (tempfile::TempDir, Vault) {
    let t = tempfile::tempdir().unwrap();
    let r = t.path();
    write_page(r, "aa-1", r#"{"id":"aa-1","title":"One"}"#);
    write_page(r, "bb-2", r#"{"id":"bb-2","title":"Two"}"#);
    fs::write(r.join("tree.json"), r#"{"":["bb-2","aa-1"]}"#).unwrap();
    let v = Vault::open_writable(r).unwrap();
    (t, v)
}

// ---------------------------------------------------------------- read-only

#[test]
fn read_only_vault_refuses_every_write() {
    let (t, _) = repo_two_roots();
    let v = Vault::open(t.path()).unwrap();
    assert!(!v.is_writable());
    let before = fs::read(meta_path(t.path(), "aa-1")).unwrap();
    let meta = v.load_meta("aa-1").unwrap().unwrap();
    let errs = [
        v.save_blocks("aa-1", &[block("x", "y")]).unwrap_err(),
        v.save_page_meta(&meta).unwrap_err(),
        v.create_page(None, "n").unwrap_err(),
        v.trash_page("aa-1").unwrap_err(),
        v.move_page("aa-1", Some("bb-2"), 0).unwrap_err(),
        v.repair_tree().unwrap_err(),
    ];
    for e in errs {
        assert!(e.downcast_ref::<ReadOnlyVault>().is_some(), "{e:#}");
        assert!(format!("{e}").contains("read-only"));
    }
    assert!(SaveQueue::new(v.clone()).is_err());
    assert_eq!(fs::read(meta_path(t.path(), "aa-1")).unwrap(), before);
    assert!(!blocks_path(t.path(), "aa-1").exists());
    assert_eq!(fs::read_to_string(t.path().join("tree.json")).unwrap(), r#"{"":["bb-2","aa-1"]}"#);
    assert!(Vault::open_writable(t.path()).unwrap().is_writable());
}

// ---------------------------------------------------------------- blocks/meta

#[test]
fn save_blocks_bytes_and_extra_survive() {
    let (t, v) = repo_two_roots();
    let src = r#"{"depth":2,"id":"aa-1_b0","text":"héllo 😀","type":"paragraph","zzz":{"b":1,"a":[1.5,null]}}"#;
    let b: Block = serde_json::from_str(src).unwrap();
    v.save_blocks("aa-1", &[b, block("aa-1_b1", "")]).unwrap();
    let got = fs::read_to_string(blocks_path(t.path(), "aa-1")).unwrap();
    assert_eq!(
        got,
        format!("{}\n{}\n", r#"{"depth":2,"id":"aa-1_b0","text":"héllo 😀","type":"paragraph","zzz":{"a":[1.5,null],"b":1}}"#,
            r#"{"id":"aa-1_b1","text":"","type":"paragraph"}"#)
    );
    let back = v.load_blocks("aa-1").unwrap();
    assert!(back[0].extra.contains_key("zzz"));
    // empty -> file removed, no error when already absent
    v.save_blocks("aa-1", &[]).unwrap();
    assert!(!blocks_path(t.path(), "aa-1").exists());
    v.save_blocks("aa-1", &[]).unwrap();
    // no stray temp files
    let names: Vec<_> = fs::read_dir(blocks_path(t.path(), "aa-1").parent().unwrap())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, vec!["meta.json"]);
}

#[test]
fn meta_encoding_matches_flutter() {
    let (t, v) = repo_two_roots();
    let original = r#"{"collabRoomId":"r","emoji":"📄","id":"aa-1","isFolder":true,"parentId":"bb-2","properties":[{"id":"p","type":"text"}],"tags":["x","y"],"title":"Tést \"q\"\n","trashedAt":"2024-01-01T00:00:00.123456Z"}"#;
    fs::write(meta_path(t.path(), "aa-1"), original).unwrap();
    let m = v.load_meta("aa-1").unwrap().unwrap();
    v.save_page_meta(&m).unwrap();
    assert_eq!(fs::read_to_string(meta_path(t.path(), "aa-1")).unwrap(), original);

    // nulls/empty emoji are omitted, no trailing newline
    let mut m = v.load_meta("bb-2").unwrap().unwrap();
    m.emoji = Some(String::new());
    m.parent_id = None;
    v.save_page_meta(&m).unwrap();
    assert_eq!(fs::read_to_string(meta_path(t.path(), "bb-2")).unwrap(), r#"{"id":"bb-2","title":"Two"}"#);
    assert_eq!(page_meta_to_canonical_json(&m), r#"{"id":"bb-2","title":"Two"}"#);
}

// ---------------------------------------------------------------- atomicity

#[test]
fn failed_write_leaves_no_partial_file() {
    let (t, v) = repo_two_roots();
    v.save_blocks("aa-1", &[block("aa-1_b0", "old")]).unwrap();
    let dir = blocks_path(t.path(), "aa-1").parent().unwrap().to_path_buf();
    fs::remove_dir_all(&dir).unwrap();
    assert!(v.save_blocks("aa-1", &[block("aa-1_b0", "new")]).is_err());
    assert!(v.save_blocks("aa-1", &[]).is_err());
    let meta = PageMeta {
        id: "aa-1".into(),
        title: "t".into(),
        emoji: None,
        parent_id: None,
        trashed_at: None,
        extra: Default::default(),
    };
    assert!(v.save_page_meta(&meta).is_err());
    assert!(!dir.exists(), "failed write must not recreate the directory");

    // a rename failure (target is a directory) cleans up its temp file
    let (t, v) = repo_two_roots();
    let target = blocks_path(t.path(), "aa-1");
    fs::create_dir_all(&target).unwrap();
    assert!(v.save_blocks("aa-1", &[block("aa-1_b0", "x")]).is_err());
    let names: Vec<_> = fs::read_dir(target.parent().unwrap())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(names.iter().all(|n| !n.ends_with(".tmp")), "{names:?}");
}

#[test]
fn replace_keeps_old_content_until_rename() {
    let (_t, v) = repo_two_roots();
    for i in 0..20 {
        v.save_blocks("aa-1", &[block("aa-1_b0", &format!("v{i}"))]).unwrap();
    }
    assert_eq!(v.load_blocks("aa-1").unwrap()[0].text, "v19");
}

// ---------------------------------------------------------------- create / trash / move

#[test]
fn create_page_writes_files_and_tree() {
    let (t, v) = repo_two_roots();
    let a = v.create_page(None, "New A").unwrap();
    let b = v.create_page(Some("aa-1"), "New B").unwrap();
    let c = v.create_page(Some("aa-1"), "New C").unwrap();
    // uuid v4 shaped id
    assert_eq!(a.id.len(), 36);
    assert_eq!(a.id.as_bytes()[14], b'4');
    let meta = fs::read_to_string(meta_path(t.path(), &b.id)).unwrap();
    assert_eq!(meta, format!(r#"{{"id":"{}","parentId":"aa-1","title":"New B"}}"#, b.id));
    assert_eq!(
        fs::read_to_string(blocks_path(t.path(), &b.id)).unwrap(),
        format!("{{\"id\":\"{}_b0\",\"text\":\"\",\"type\":\"paragraph\"}}\n", b.id)
    );
    let tr = tree(t.path());
    assert_eq!(list(&tr, ""), vec!["bb-2".to_string(), "aa-1".into(), a.id.clone()]);
    assert_eq!(list(&tr, "aa-1"), vec![b.id.clone(), c.id.clone()]);
    let s = seq(&v);
    assert_eq!(s.len(), 5);
    assert!(s.contains(&(b.id.clone(), 1)));
    assert!(v.create_page(Some("nope"), "x").is_err());
}

#[test]
fn trash_page_subtree_and_guard() {
    let (t, v) = repo_two_roots();
    let kid = v.create_page(Some("aa-1"), "kid").unwrap();
    let ids = v.trash_page("aa-1").unwrap();
    assert_eq!(ids, vec!["aa-1".to_string(), kid.id.clone()]);
    let m = v.load_meta("aa-1").unwrap().unwrap();
    let ts = m.trashed_at.unwrap();
    let ts = ts.as_str().unwrap();
    // Dart toIso8601String shape: 2024-01-01T00:00:00.000Z or with micros
    assert!(ts.len() == 24 || ts.len() == 27, "{ts}");
    assert!(ts.ends_with('Z') && ts.as_bytes()[10] == b'T');
    assert_eq!(v.load_meta(&kid.id).unwrap().unwrap().trashed_at.unwrap().as_str().unwrap(), ts);
    assert_eq!(seq(&v), vec![("bb-2".to_string(), 0)]);
    // tree.json keeps trashed pages under their parent, like Flutter
    let tr = tree(t.path());
    assert_eq!(list(&tr, ""), vec!["bb-2".to_string(), "aa-1".into()]);
    assert_eq!(list(&tr, "aa-1"), vec![kid.id.clone()]);
    // last live page cannot be trashed; trashed page cannot be trashed again
    assert!(v.trash_page("bb-2").is_err());
    assert!(v.trash_page("aa-1").is_err());
    assert!(v.trash_page("missing").is_err());
}

#[test]
fn move_page_reorders_and_rejects_cycles() {
    let (t, v) = repo_two_roots();
    let a = v.create_page(Some("aa-1"), "a").unwrap();
    let b = v.create_page(Some("aa-1"), "b").unwrap();
    v.move_page(&b.id, Some("aa-1"), 0).unwrap();
    assert_eq!(list(&tree(t.path()), "aa-1"), vec![b.id.clone(), a.id.clone()]);
    v.move_page(&a.id, Some("bb-2"), 5).unwrap();
    let tr = tree(t.path());
    assert_eq!(list(&tr, "aa-1"), vec![b.id.clone()]);
    assert_eq!(list(&tr, "bb-2"), vec![a.id.clone()]);
    assert_eq!(v.load_meta(&a.id).unwrap().unwrap().parent_id.as_deref(), Some("bb-2"));
    v.move_page(&a.id, None, 0).unwrap();
    assert_eq!(list(&tree(t.path()), ""), vec![a.id.clone(), "bb-2".into(), "aa-1".into()]);
    assert_eq!(v.load_meta(&a.id).unwrap().unwrap().parent_id, None);
    assert_eq!(
        fs::read_to_string(meta_path(t.path(), &a.id)).unwrap(),
        format!(r#"{{"id":"{}","title":"a"}}"#, a.id)
    );
    assert!(v.move_page("aa-1", Some("aa-1"), 0).is_err());
    assert!(v.move_page("aa-1", Some(&b.id), 0).is_err());
    assert!(v.move_page("zz", None, 0).is_err());
    assert!(v.move_page("aa-1", Some("zz"), 0).is_err());
}

#[test]
fn repair_tree_cleans_duplicates_and_unknowns() {
    let t = tempfile::tempdir().unwrap();
    let r = t.path();
    write_page(r, "p-a", r#"{"id":"p-a","title":"A"}"#);
    write_page(r, "p-b", r#"{"id":"p-b","parentId":"p-a","title":"B"}"#);
    write_page(r, "p-c", r#"{"id":"p-c","parentId":"p-a","title":"C"}"#);
    write_page(r, "p-t", r#"{"id":"p-t","title":"T","trashedAt":"2024-01-01T00:00:00.000Z"}"#);
    write_page(r, "p-n", r#"{"id":"p-n","title":"N"}"#);
    fs::write(
        r.join("tree.json"),
        r#"{"":["p-n","p-a","p-a","ghost","p-b"],"p-a":["p-c","p-c","p-a","p-b","p-n"],"ghost":["p-t"]}"#,
    )
    .unwrap();
    let v = Vault::open_writable(r).unwrap();
    let before = seq(&v);
    let rep = v.repair_tree().unwrap();
    assert_eq!(seq(&v), before);
    assert_eq!(rep.entries_before, 11);
    assert_eq!(rep.entries_after, 5);
    assert_eq!(rep.removed, 11 - 4); // p-n, p-a(1st), p-c, p-b kept
    assert_eq!(rep.added, 1); // p-t at root
    assert!(rep.rewritten && !rep.was_unreadable);
    assert_eq!(
        fs::read_to_string(r.join("tree.json")).unwrap(),
        r#"{"":["p-n","p-a","p-t"],"p-a":["p-c","p-b"]}"#
    );
    // idempotent: second run writes nothing
    let rep = v.repair_tree().unwrap();
    assert!(!rep.rewritten && rep.removed == 0 && rep.added == 0);
    // garbage tree.json is rebuilt
    fs::write(r.join("tree.json"), "{not json").unwrap();
    let rep = v.repair_tree().unwrap();
    assert!(rep.was_unreadable);
    assert_eq!(seq(&v).len(), before.len());
    assert_eq!(tree(r)[""].as_array().unwrap().len(), 3);
}

// ---------------------------------------------------------------- SaveQueue

fn fast(ms: u64) -> SaveQueueOptions {
    SaveQueueOptions { debounce: Duration::from_millis(ms), ..Default::default() }
}

#[test]
fn queue_coalesces_and_flushes() {
    let (t, v) = repo_two_roots();
    let q = SaveQueue::with_options(v.clone(), fast(150)).unwrap();
    for i in 0..50 {
        q.schedule("aa-1", vec![block("aa-1_b0", &format!("v{i}"))]);
    }
    q.schedule("bb-2", vec![block("bb-2_b0", "other")]);
    // nothing written before the debounce elapses
    assert!(!blocks_path(t.path(), "aa-1").exists());
    q.flush().unwrap();
    assert_eq!(v.load_blocks("aa-1").unwrap()[0].text, "v49");
    assert_eq!(v.load_blocks("bb-2").unwrap()[0].text, "other");
    assert_eq!(q.write_count(), 2, "50 schedules of one page coalesce into one write");
    // flush with nothing pending is a no-op
    q.flush().unwrap();
    assert_eq!(q.write_count(), 2);
}

#[test]
fn queue_debounces_in_background() {
    let (t, v) = repo_two_roots();
    let q = SaveQueue::with_options(v, fast(80)).unwrap();
    let start = Instant::now();
    q.schedule("aa-1", vec![block("aa-1_b0", "x")]);
    assert!(start.elapsed() < Duration::from_millis(50), "schedule must not block");
    let deadline = Instant::now() + Duration::from_secs(5);
    while !blocks_path(t.path(), "aa-1").exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(blocks_path(t.path(), "aa-1").exists());
    assert!(start.elapsed() >= Duration::from_millis(70));
}

#[test]
fn queue_max_delay_caps_continuous_rescheduling() {
    let (t, v) = repo_two_roots();
    let q = SaveQueue::with_options(
        v,
        SaveQueueOptions {
            debounce: Duration::from_millis(300),
            max_delay: Duration::from_millis(400),
            on_error: None,
        },
    )
    .unwrap();
    let start = Instant::now();
    let mut i = 0;
    while start.elapsed() < Duration::from_millis(1200) && !blocks_path(t.path(), "aa-1").exists() {
        q.schedule("aa-1", vec![block("aa-1_b0", &format!("{i}"))]);
        i += 1;
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(blocks_path(t.path(), "aa-1").exists(), "never saved while typing continuously");
}

#[test]
fn queue_reports_errors_channel_and_callback() {
    let (t, v) = repo_two_roots();
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let s2 = seen.clone();
    let q = SaveQueue::with_options(
        v,
        SaveQueueOptions {
            debounce: Duration::from_millis(20),
            on_error: Some(Arc::new(move |e| s2.lock().unwrap().push(e.page_id.clone()))),
            ..Default::default()
        },
    )
    .unwrap();
    q.schedule("aa-1", vec![block("aa-1_b0", "ok")]);
    q.schedule("gone-page", vec![block("g_b0", "x")]); // no such page dir
    q.schedule("../evil", vec![block("e", "x")]); // invalid id
    let r = q.flush();
    assert!(r.is_err());
    let mut ids: Vec<String> = q.errors().try_iter().map(|e| e.page_id).collect();
    ids.sort();
    assert_eq!(ids, vec!["../evil".to_string(), "gone-page".into()]);
    let mut cb = seen.lock().unwrap().clone();
    cb.sort();
    assert_eq!(cb, ids);
    assert!(blocks_path(t.path(), "aa-1").exists(), "good page still saved");
    // later flushes succeed again
    q.schedule("bb-2", vec![block("bb-2_b0", "fine")]);
    q.flush().unwrap();
}

#[test]
fn queue_flushes_on_drop() {
    let (t, v) = repo_two_roots();
    {
        let q = SaveQueue::with_options(v, fast(60_000)).unwrap();
        q.schedule("aa-1", vec![block("aa-1_b0", "last")]);
        assert!(!blocks_path(t.path(), "aa-1").exists());
    }
    let v = Vault::open(t.path()).unwrap();
    assert_eq!(v.load_blocks("aa-1").unwrap()[0].text, "last");
}

// ---------------------------------------------------------------- real vaults (ignored)

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for e in fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let dest = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &dest);
        } else {
            fs::copy(e.path(), dest).unwrap();
        }
    }
}

/// Copy only tree.json, pages/, vault/ of a real repo into a temp dir.
fn copy_repo(src: &Path) -> tempfile::TempDir {
    let t = tempfile::tempdir().unwrap();
    let _ = fs::copy(src.join("tree.json"), t.path().join("tree.json"));
    for d in ["pages", "vault"] {
        if src.join(d).is_dir() {
            copy_dir(&src.join(d), &t.path().join(d));
        }
    }
    t
}

fn real_repos() -> Vec<PathBuf> {
    default_vaults_dir().map(|d| discover_vaults(&d)).unwrap_or_default()
}

#[test]
#[ignore = "reads %APPDATA%/Folio vaults (copies to temp)"]
fn real_vaults_roundtrip_byte_identical() {
    let repos = real_repos();
    assert!(!repos.is_empty(), "no vaults found");
    for (n, repo) in repos.iter().enumerate() {
        let t = copy_repo(repo);
        let v = Vault::open_writable(t.path()).unwrap();
        let metas = v.all_page_metas();
        let (mut meta_ok, mut blocks_ok, mut blocks_total, mut blocks_absent) = (0, 0, 0, 0);
        let (mut meta_bad, mut blocks_bad) = (Vec::new(), Vec::new());
        for m in &metas {
            let mp = meta_path(t.path(), &m.id);
            let orig_meta = fs::read(&mp).unwrap();
            v.save_page_meta(m).unwrap();
            if fs::read(&mp).unwrap() == orig_meta {
                meta_ok += 1;
            } else {
                meta_bad.push(diff_note(&orig_meta, &fs::read(&mp).unwrap()));
            }
            let bp = blocks_path(t.path(), &m.id);
            let orig_blocks = fs::read(&bp).ok();
            let blocks = v.load_blocks(&m.id).unwrap();
            blocks_total += 1;
            if orig_blocks.is_none() {
                blocks_absent += 1;
            }
            v.save_blocks(&m.id, &blocks).unwrap();
            let after = fs::read(&bp).ok();
            if after == orig_blocks {
                blocks_ok += 1;
            } else {
                blocks_bad.push(diff_note(
                    orig_blocks.as_deref().unwrap_or(b""),
                    after.as_deref().unwrap_or(b""),
                ));
            }
        }
        // tree.json: recompute on the healthy copy and compare
        let orig_tree = fs::read(t.path().join("tree.json")).unwrap();
        let seq_before = seq(&v);
        let rep = v.repair_tree().unwrap();
        assert_eq!(seq(&v), seq_before, "page_tree changed by repair");
        assert!(!v.repair_tree().unwrap().rewritten, "repair must be idempotent");
        assert_eq!(rep.entries_after, metas.len());
        let tree_same = fs::read(t.path().join("tree.json")).unwrap() == orig_tree;
        println!(
            "vault#{n}: pages={} meta {}/{} identical | blocks.jsonl {}/{} identical ({} pages without file) | tree.json identical={} (before={}B entries={}, after={}B entries={}, removed={}, added={})",
            metas.len(), meta_ok, metas.len(), blocks_ok, blocks_total, blocks_absent,
            tree_same, rep.bytes_before, rep.entries_before, rep.bytes_after, rep.entries_after, rep.removed, rep.added
        );
        for b in meta_bad.iter().take(5) {
            println!("  meta diff: {b}");
        }
        for b in blocks_bad.iter().take(5) {
            println!("  blocks diff: {b}");
        }
        if v.display_name().as_deref() != Some("StressTest") {
            assert_eq!(meta_ok, metas.len(), "meta mismatches");
            assert_eq!(blocks_ok, blocks_total, "blocks mismatches");
        }
    }
}

/// Describes a byte difference without revealing note text.
fn diff_note(a: &[u8], b: &[u8]) -> String {
    let i = a.iter().zip(b).position(|(x, y)| x != y).unwrap_or(a.len().min(b.len()));
    let cls = |s: &[u8]| s.get(i).map(|c| if c.is_ascii_alphanumeric() { 'a' } else { *c as char }.to_string());
    format!("len {} -> {}, first diff at byte {} ({:?} vs {:?})", a.len(), b.len(), i, cls(a), cls(b))
}

#[test]
#[ignore = "reads %APPDATA%/Folio vaults (copies to temp)"]
fn real_stresstest_repair() {
    let repos = real_repos();
    let repo = repos
        .iter()
        .find(|r| Vault::open(r).unwrap().display_name().as_deref() == Some("StressTest"))
        .expect("no StressTest vault");
    let t = copy_repo(repo);
    let v = Vault::open_writable(t.path()).unwrap();
    let before = seq(&v);
    let metas = v.all_page_metas();
    let ids: HashSet<_> = metas.iter().map(|m| m.id.clone()).collect();
    let size_before = fs::metadata(t.path().join("tree.json")).unwrap().len();
    let t0 = Instant::now();
    let rep = v.repair_tree().unwrap();
    let took = t0.elapsed();
    let size_after = fs::metadata(t.path().join("tree.json")).unwrap().len();
    let after = seq(&v);
    assert_eq!(before, after, "page_tree changed");
    let tr = tree(t.path());
    let mut all: Vec<String> = Vec::new();
    for (_, v) in tr.as_object().unwrap() {
        for x in v.as_array().unwrap() {
            all.push(x.as_str().unwrap().to_string());
        }
    }
    let uniq: HashSet<_> = all.iter().cloned().collect();
    assert_eq!(all.len(), uniq.len(), "duplicate entries");
    assert_eq!(uniq, ids, "tree must list exactly the pages that have a meta.json");
    assert_eq!(rep.entries_after, ids.len());
    // every page has exactly one parent that is a key or the root
    println!(
        "StressTest repair: pages={} live_in_page_tree={} entries {} -> {} (removed {}, added {}), size {} -> {} bytes, repair took {:?}",
        ids.len(), before.len(), rep.entries_before, rep.entries_after, rep.removed, rep.added, size_before, size_after, took
    );
    // second run is a no-op
    assert!(!v.repair_tree().unwrap().rewritten);
}
