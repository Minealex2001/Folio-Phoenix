//! Roles in the core (issue #59): what each role may change, the single-owner rules, and the actor and
//! clock written into `ops`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use folio_core::Block;
use folio_store::schema::{self, MIGRATIONS};
use folio_store::{Action, BlockPatch, PermissionDenied, Role, Store, StoreOptions, Synchronous};
use serde_json::Map;
use tempfile::TempDir;

fn opts(member: &str) -> StoreOptions {
    StoreOptions { synchronous: Synchronous::Off, member: member.into(), ..Default::default() }
}

fn para(text: &str) -> Block {
    Block { id: String::new(), kind: "paragraph".into(), text: text.into(), depth: 0, checked: None, extra: Default::default() }
}

struct Fixture {
    _dir: TempDir,
    db: PathBuf,
    page: String,
    trashed: String,
    block: String,
    snapshot: i64,
    hash: String,
}

/// A notebook made by its owner (`local`) with content of every kind, an editor `e` and a reader `r`.
fn fixture() -> Fixture {
    let dir = TempDir::new().unwrap();
    let db = dir.path().join("nb.db");
    let mut s = Store::create(&db, opts("local")).unwrap();
    let page = s.create_page(None, "Page").unwrap().id;
    let block = s.insert_block(&page, None, None, &para("hello")).unwrap().id;
    let trashed = s.create_page(None, "Trashed").unwrap().id;
    s.trash_page(&trashed).unwrap();
    let snapshot = s.create_snapshot(&page, folio_store::SnapshotReason::Manual, None).unwrap().id;
    let hash = s.add_attachment_bytes(b"attachment", Some("a.txt"), None).unwrap().hash;
    s.add_attachment_ref(&hash, &page, &block).unwrap();
    s.cal_ensure_defaults().unwrap();
    s.kv_set("note", b"v").unwrap();
    s.add_member("e", Role::Editor, Some("Editor"), None).unwrap();
    s.add_member("r", Role::Reader, None, None).unwrap();
    drop(s);
    Fixture { _dir: dir, db, page, trashed, block, snapshot, hash }
}

/// Everything in the file except the clock and device id kept in `kv` (device state), as text.
fn fingerprint(db: &Path) -> String {
    let c = rusqlite::Connection::open(db).unwrap();
    let tables: Vec<String> = c
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    let mut out = String::new();
    for t in tables {
        let mut st = c.prepare(&format!("SELECT * FROM \"{t}\"")).unwrap();
        let n = st.column_count();
        let mut rows = st.query([]).unwrap();
        out.push_str(&t);
        out.push('\n');
        while let Some(r) = rows.next().unwrap() {
            let vals: Vec<String> = (0..n).map(|i| format!("{:?}", r.get_ref(i).unwrap())).collect();
            out.push_str(&vals.join("|"));
            out.push('\n');
        }
    }
    out
}

fn denied<T: std::fmt::Debug>(r: anyhow::Result<T>, action: Action, what: &str) {
    let e = r.expect_err(what);
    let pd = e.downcast_ref::<PermissionDenied>().unwrap_or_else(|| panic!("{what}: not a PermissionDenied: {e:#}"));
    assert_eq!(pd.action, action, "{what}");
}

#[test]
fn a_reader_changes_nothing() {
    let f = fixture();
    let mut s = Store::open(&f.db, opts("r")).unwrap();
    assert_eq!(s.role(), Some(Role::Reader));
    let before = fingerprint(&f.db);
    let counts = s.counts().unwrap();
    let (p, b) = (f.page.as_str(), f.block.as_str());
    let patch = BlockPatch { text: Some("x".into()), ..Default::default() };
    use Action::{DeleteForever as D, Edit as E, ManageMembers as M, ManageNotebookSettings as S};

    // store.rs
    denied(s.create_page(None, "x"), E, "create_page");
    denied(s.trash_page(p), E, "trash_page");
    denied(s.update_block_text(p, b, "x"), E, "update_block_text");
    denied(s.update_block_text_row(1, "x"), E, "update_block_text_row");
    denied(s.update_block_fields(p, b, &patch), E, "update_block_fields");
    denied(s.update_block_fields_row(1, &patch), E, "update_block_fields_row");
    denied(s.rename_page(p, "x"), E, "rename_page");
    denied(s.move_page(p, None, None), E, "move_page");
    denied(s.set_page_icon(p, Some("x")), E, "set_page_icon");
    denied(s.insert_block_between(p, None, None, &para("x")), E, "insert_block_between");
    denied(s.insert_block(p, None, None, &para("x")), E, "insert_block");
    denied(s.delete_block(p, b), E, "delete_block");
    denied(s.delete_block_row(1), E, "delete_block_row");
    denied(s.move_block(p, b, None, None), E, "move_block");
    denied(s.kv_set("note", b"w"), E, "kv_set");
    denied(s.kv_set("settings.notebook", b"{}"), S, "kv_set settings");
    denied(s.run_in_tx(|_| Ok(())), E, "run_in_tx");
    // bulk.rs, pagemeta.rs, sections.rs, links.rs
    denied(s.insert_pages(&[], &|| false), E, "insert_pages");
    denied(s.set_page_field(p, "status", None), E, "set_page_field");
    denied(s.create_folder(None, "x"), E, "create_folder");
    denied(s.dissolve_folder(p), E, "dissolve_folder");
    denied(s.create_section("x"), E, "create_section");
    denied(s.ensure_sections("x"), E, "ensure_sections");
    denied(s.delete_section(p, None), E, "delete_section");
    denied(s.link_unlinked_mention(b, p), E, "link_unlinked_mention");
    // attachments.rs
    denied(s.add_attachment_bytes(b"x", None, None), E, "add_attachment_bytes");
    denied(s.add_attachment_file(&f.db), E, "add_attachment_file");
    denied(s.add_attachment_ref(&f.hash, p, "other"), E, "add_attachment_ref");
    denied(s.remove_attachment_ref(&f.hash, p, b), E, "remove_attachment_ref");
    denied(s.remove_block_attachment_refs(p, b), E, "remove_block_attachment_refs");
    denied(s.gc_attachments(Duration::ZERO), D, "gc_attachments");
    denied(s.import_v1_attachments(Path::new("nowhere")), E, "import_v1_attachments");
    // trash.rs, trashops.rs
    denied(s.purge_trash(Duration::ZERO), D, "purge_trash");
    denied(s.restore_trashed_page(&f.trashed), E, "restore_trashed_page");
    denied(s.purge_trashed_page(&f.trashed), D, "purge_trashed_page");
    denied(s.empty_trash(), D, "empty_trash");
    // history.rs
    denied(s.create_snapshot(p, folio_store::SnapshotReason::Manual, None), E, "create_snapshot");
    denied(s.maybe_auto_snapshot(p, Duration::ZERO), E, "maybe_auto_snapshot");
    denied(s.set_snapshot_pinned(f.snapshot, true), E, "set_snapshot_pinned");
    denied(s.set_snapshot_label(f.snapshot, Some("x")), E, "set_snapshot_label");
    denied(s.restore_snapshot(f.snapshot), E, "restore_snapshot");
    denied(s.delete_snapshot(f.snapshot), D, "delete_snapshot");
    denied(s.prune_snapshots(None, &folio_store::Retention::default()), D, "prune_snapshots");
    // calendar.rs, calendar/accounts.rs
    denied(s.cal_delete_calendar("cal_personal"), E, "cal_delete_calendar");
    denied(s.cal_delete_event("ev"), E, "cal_delete_event");
    denied(s.cal_delete_source("src"), S, "cal_delete_source");
    denied(s.cal_set_source_status("src", 1, None, None), S, "cal_set_source_status");
    denied(s.cal_replace_items("src", &[]), S, "cal_replace_items");
    denied(s.cal_delete_account("acct"), S, "cal_delete_account");
    denied(s.cal_reset_sync_state("src"), S, "cal_reset_sync_state");
    denied(s.cal_conflict_dismiss(1), E, "cal_conflict_dismiss");
    denied(s.cal_conflict_reapply(1, "x"), E, "cal_conflict_reapply");
    // voices.rs (writing &self methods too)
    denied(s.voices_rename(1, "x"), E, "voices_rename");
    denied(s.voices_delete_meeting("m"), E, "voices_delete_meeting");
    denied(s.voices_audio_gone("m"), E, "voices_audio_gone");
    denied(s.voice_meeting_relabel("m", "a", "b"), E, "voice_meeting_relabel");
    denied(s.voices_forget(1), E, "voices_forget");
    denied(s.voices_forget_all(), E, "voices_forget_all");
    denied(s.voices_record_meeting("m", p, &[]), E, "voices_record_meeting");
    // secrets.rs, v1io.rs, members.rs
    denied(s.secret_put("acct/1", b"x"), S, "secret_put");
    denied(s.secret_delete("acct/1"), S, "secret_delete");
    denied(s.import_v1(Path::new("nowhere")), E, "import_v1");
    denied(s.add_member("x", Role::Reader, None, None), M, "add_member");
    denied(s.set_role("e", Role::Reader), M, "set_role");
    denied(s.remove_member("e"), M, "remove_member");
    denied(s.transfer_ownership("r"), M, "transfer_ownership");

    assert_eq!(s.counts().unwrap(), counts);
    assert_eq!(fingerprint(&f.db), before, "a refused call wrote something");

    // Reading works, and so does what is always allowed: Quill, the derived indexes, this device's state.
    assert_eq!(s.page_tree().unwrap().len(), 1);
    assert_eq!(s.kv_get("note").unwrap().as_deref(), Some(&b"v"[..]));
    s.cal_ensure_defaults().unwrap(); // already done: nothing to change, no refusal
    let c = s.quill_create_conversation("q", "chat", Some(p), &Map::new()).unwrap();
    s.quill_add_chat_image(&c.id, b"\x89PNG", "image/png").unwrap();
    s.quill_mark_all_dirty().unwrap();
    s.links_sync().unwrap();
    s.kv_set("local.something", b"1").unwrap();
    s.kv_set("ui.tree_expanded", b"[]").unwrap();
    s.hlc_now().unwrap();
    assert_eq!(s.counts().unwrap().pages, counts.pages);
}

#[test]
fn an_editor_edits_but_does_not_manage() {
    let f = fixture();
    let mut s = Store::open(&f.db, opts("e")).unwrap();
    assert_eq!(s.role(), Some(Role::Editor));
    let p = s.create_page(None, "by editor").unwrap().id;
    s.insert_block(&p, None, None, &para("x")).unwrap();
    s.update_block_text(&f.page, &f.block, "edited").unwrap();
    s.kv_set("note", b"w").unwrap();
    s.empty_trash().unwrap();
    s.delete_snapshot(f.snapshot).unwrap();
    s.cal_delete_calendar("cal_personal").unwrap();

    denied(s.add_member("x", Role::Reader, None, None), Action::ManageMembers, "add_member");
    denied(s.set_role("r", Role::Editor), Action::ManageMembers, "set_role");
    denied(s.remove_member("r"), Action::ManageMembers, "remove_member");
    denied(s.transfer_ownership("e"), Action::ManageMembers, "transfer_ownership");
    denied(s.secret_put("acct/1", b"x"), Action::ManageNotebookSettings, "secret_put");
    denied(s.kv_set("settings.notebook", b"{}"), Action::ManageNotebookSettings, "kv_set settings");
    denied(s.cal_delete_account("acct"), Action::ManageNotebookSettings, "cal_delete_account");
    denied(s.cal_delete_source("src"), Action::ManageNotebookSettings, "cal_delete_source");

    // The ops rows name the member and the device.
    let ops = s.ops_since(0).unwrap();
    let last = ops.last().unwrap();
    assert_eq!(last.member.as_deref(), Some("e"));
    assert_eq!(last.device.as_deref(), Some(s.actor().device.as_str()));
}

#[test]
fn one_owner_always() {
    let f = fixture();
    let mut s = Store::open(&f.db, opts("local")).unwrap();
    assert_eq!(s.role(), Some(Role::Owner));
    // No second owner, no demoting or removing the owner, the owner does not leave.
    assert!(s.add_member("x", Role::Owner, None, None).is_err());
    assert!(s.set_role("r", Role::Owner).is_err());
    assert!(s.set_role("local", Role::Editor).is_err());
    assert!(s.remove_member("local").is_err());
    denied(s.leave(), Action::Leave, "owner leaves");
    assert!(s.add_member("e", Role::Reader, None, None).is_err(), "already a member");
    assert!(s.transfer_ownership("nobody").is_err());
    assert!(s.transfer_ownership("local").is_err());
    let owners = |s: &Store| s.members().unwrap().iter().filter(|m| m.role == Role::Owner && m.removed_at.is_none()).count();
    assert_eq!(owners(&s), 1);

    // Roles change.
    s.set_role("r", Role::Editor).unwrap();
    assert_eq!(s.member("r").unwrap().unwrap().role, Role::Editor);
    s.set_role("r", Role::Reader).unwrap();

    // Transfer: e becomes the owner, local an editor (this handle sees it at once).
    s.transfer_ownership("e").unwrap();
    assert_eq!(owners(&s), 1);
    assert_eq!(s.role(), Some(Role::Editor));
    assert_eq!(s.member("e").unwrap().unwrap().role, Role::Owner);
    denied(s.add_member("x", Role::Reader, None, None), Action::ManageMembers, "former owner");
    s.create_page(None, "still edits").unwrap();
    drop(s);

    let mut e = Store::open(&f.db, opts("e")).unwrap();
    assert_eq!(e.role(), Some(Role::Owner));
    e.add_member("x", Role::Reader, None, None).unwrap();
    assert!(e.remove_member("e").is_err());
    let kinds: Vec<String> = e.ops_since(0).unwrap().into_iter().map(|o| o.kind).filter(|k| k.starts_with("member.")).collect();
    assert_eq!(kinds, ["member.add", "member.add", "member.role", "member.role", "member.transfer", "member.add"]);
}

#[test]
fn leaving_and_removed_members_lose_their_rights() {
    let f = fixture();
    // A reader leaves.
    let mut r = Store::open(&f.db, opts("r")).unwrap();
    r.leave().unwrap();
    assert_eq!(r.role(), None);
    denied(r.leave(), Action::Leave, "leave twice");
    denied(r.create_page(None, "x"), Action::Edit, "after leaving");
    assert!(r.page_tree().is_ok());
    drop(r);

    // The owner removes the editor; the editor's next open has no rights.
    let mut o = Store::open(&f.db, opts("local")).unwrap();
    o.remove_member("e").unwrap();
    assert!(o.remove_member("e").is_err(), "already removed");
    assert!(o.member("e").unwrap().unwrap().removed_at.is_some());
    drop(o);
    let mut e = Store::open(&f.db, opts("e")).unwrap();
    assert_eq!(e.role(), None);
    denied(e.create_page(None, "x"), Action::Edit, "removed editor");
    drop(e);

    // A stranger has no rights either; re-adding a removed member works.
    let mut x = Store::open(&f.db, opts("stranger")).unwrap();
    assert_eq!(x.role(), None);
    denied(x.insert_block(&f.page, None, None, &para("x")), Action::Edit, "stranger");
    drop(x);
    let mut o = Store::open(&f.db, opts("local")).unwrap();
    o.add_member("e", Role::Reader, None, None).unwrap();
    drop(o);
    assert_eq!(Store::open(&f.db, opts("e")).unwrap().role(), Some(Role::Reader));
}

#[test]
fn device_id_is_kept_per_file_and_can_be_given() {
    let dir = TempDir::new().unwrap();
    let a = dir.path().join("a.db");
    let b = dir.path().join("b.db");
    let da = Store::create(&a, opts("local")).unwrap().actor().device;
    assert!(!da.is_empty());
    assert_eq!(Store::open(&a, opts("local")).unwrap().actor().device, da);
    assert_ne!(Store::create(&b, opts("local")).unwrap().actor().device, da);
    let given = StoreOptions { device: Some("dev-1".into()), ..opts("local") };
    let mut s = Store::open(&a, given).unwrap();
    assert_eq!(s.actor().device, "dev-1");
    assert_eq!(s.actor().member, "local");
    s.create_page(None, "x").unwrap();
    assert_eq!(s.ops_since(0).unwrap().last().unwrap().device.as_deref(), Some("dev-1"));
}

#[test]
fn ops_get_an_increasing_clock_across_reopen() {
    let dir = TempDir::new().unwrap();
    let db = dir.path().join("nb.db");
    let mut s = Store::create(&db, opts("local")).unwrap();
    let p = s.create_page(None, "x").unwrap().id;
    for i in 0..20 {
        s.insert_block(&p, None, None, &para(&i.to_string())).unwrap();
    }
    // A remote clock far ahead: every later local value comes after it.
    let remote = folio_store::HlcStamp { hlc: folio_store::Hlc::new(folio_store::hlc::wall_now() + 3_600_000, 9), device: "zz".into() };
    s.hlc_observe(&remote).unwrap();
    drop(s);
    let mut s = Store::open(&db, opts("local")).unwrap();
    s.rename_page(&p, "y").unwrap();
    let ops = s.ops_since(0).unwrap();
    let hlcs: Vec<String> = ops.iter().filter_map(|o| o.hlc.clone()).collect();
    assert_eq!(hlcs.len(), ops.len(), "every op has a clock");
    assert!(hlcs.windows(2).all(|w| w[0] < w[1]), "strictly increasing");
    assert!(folio_store::Hlc::decode(hlcs.last().unwrap()).unwrap() > remote.hlc);
    assert!(ops.iter().all(|o| o.member.as_deref() == Some("local") && o.actor == "local"));
}

#[test]
fn a_notebook_of_the_previous_format_migrates_and_keeps_its_data() {
    let dir = TempDir::new().unwrap();
    let db = dir.path().join("old.db");
    {
        let mut c = rusqlite::Connection::open(&db).unwrap();
        schema::migrate_with_for_tests(&mut c, &MIGRATIONS[..MIGRATIONS.len() - 1]).unwrap();
        c.execute_batch(
            "INSERT INTO pages(id, parent_id, sort_key, title, emoji, trashed_at, extra) VALUES ('p1', NULL, 'a0', 'Old page', NULL, NULL, '{}');
             INSERT INTO blocks(id, page_id, ord, kind, text, depth) VALUES ('b1', 'p1', 'a0', 'paragraph', 'old text', 0);
             INSERT INTO ops(ts, actor, page_id, kind) VALUES (1, 'folio-app', 'p1', 'page.create');
             INSERT INTO kv(key, value) VALUES ('note', x'7631');",
        )
        .unwrap();
    }
    assert_eq!(schema::stored_version(&rusqlite::Connection::open(&db).unwrap()).unwrap(), schema::latest_version() - 1);
    let mut s = Store::open(&db, opts("local")).unwrap();
    assert_eq!(s.schema_version().unwrap(), schema::latest_version());
    assert_eq!(s.role(), Some(Role::Owner));
    let tree = s.page_tree().unwrap();
    assert_eq!(tree.len(), 1);
    assert_eq!(tree[0].meta.title, "Old page");
    assert_eq!(s.load_blocks("p1").unwrap()[0].text, "old text");
    assert_eq!(s.kv_get("note").unwrap().as_deref(), Some(&b"v1"[..]));
    let members = s.members().unwrap();
    assert_eq!(members.len(), 1);
    assert_eq!((members[0].member_id.as_str(), members[0].role), ("local", Role::Owner));
    // The old op keeps NULLs; a new one has member, device and clock.
    s.rename_page("p1", "Renamed").unwrap();
    let ops = s.ops_since(0).unwrap();
    assert_eq!(ops.len(), 2);
    assert_eq!((ops[0].member.as_deref(), ops[0].device.as_deref(), ops[0].hlc.as_deref()), (None, None, None));
    assert!(ops[1].member.is_some() && ops[1].device.is_some() && ops[1].hlc.is_some());
}

#[test]
fn encrypted_notebooks_check_roles_too() {
    let dir = TempDir::new().unwrap();
    let db = dir.path().join("enc.db");
    let mut s = Store::create_encrypted_with(&db, opts("local"), "pw pw pw pw", folio_store::KdfParams::insecure_fast_for_tests()).unwrap();
    s.add_member("r", Role::Reader, None, None).unwrap();
    s.create_page(None, "x").unwrap();
    drop(s);
    let mut r = Store::open_with_password(&db, opts("r"), "pw pw pw pw").unwrap();
    assert_eq!(r.role(), Some(Role::Reader));
    denied(r.create_page(None, "y"), Action::Edit, "encrypted reader");
    // This file's own password is device state: a reader may change it.
    r.change_password_with("pw pw pw pw", "other pw pw", folio_store::KdfParams::insecure_fast_for_tests()).unwrap();
    assert_eq!(r.page_tree().unwrap().len(), 1);
}
