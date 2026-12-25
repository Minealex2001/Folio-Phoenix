//! Folio Cloud end to end: the real `folio-cloud` binary on 127.0.0.1, devices made of a real
//! account, a `folio-store` notebook and the `folio-sync` engine, with the real notebook keys.

mod common;

use std::time::Duration;

use common::*;
use folio_cloud_proto::wire::{self, ClientMsg, Reject, Role, ServerMsg};
use folio_cloud_proto::{Kind, Uuid, seal};
use folio_core::calendar::{ItemData, OwnEvent, Wall, When};
use folio_core::canvas::{CanvasData, Node, NodeType};
use folio_core::database::{Database, Row};
use folio_sync::{SyncEvent, Transport as _};

const T: Duration = Duration::from_secs(60);

fn text_of(c: &Client, page: &str, id: &str) -> String {
    c.read(|s| s.load_blocks(page).unwrap().into_iter().find(|b| b.id == id).map(|b| b.text).unwrap_or_default())
}

fn row(id: &str, title: &str) -> Row {
    let mut r = Row::new(id);
    r.values.insert("p_title".into(), title.into());
    r
}

fn sample_db() -> Database {
    let mut d = Database::empty();
    d.rows = vec![row("r1", "first"), row("r2", "second")];
    d
}

fn node(id: &str, x: f64, text: &str) -> Node {
    let mut n = Node::new(id, NodeType::Text);
    n.x = x;
    n.text = text.into();
    n
}

fn sample_cv() -> CanvasData {
    let mut d = CanvasData::default();
    d.nodes = vec![node("n1", 0., "one"), node("n2", 300., "two")];
    d
}

fn edit_db(c: &Client, page: &str, f: impl FnOnce(&mut Database)) {
    let mut d = Database::parse(&text_of(c, page, "db")).unwrap();
    f(&mut d);
    c.edit(|s| s.update_block_text(page, "db", &d.encode()).unwrap());
}

fn edit_cv(c: &Client, page: &str, f: impl FnOnce(&mut CanvasData)) {
    let mut d = CanvasData::parse(&text_of(c, page, "cv")).unwrap();
    f(&mut d);
    c.edit(|s| s.update_block_text(page, "cv", &d.encode()).unwrap());
}

/// A owns a published notebook with one page (a paragraph, a database, a canvas); B joins as editor.
async fn two_devices(srv: &Server) -> (Client, Client, Uuid, String) {
    let mut a = Client::signup(srv, "a@example.test", "a").await;
    let mut b = Client::signup(srv, "b@example.test", "b").await;
    a.create_local();
    let page = a.edit(|s| {
        let page = s.create_page(None, "Shared").unwrap().id;
        s.delete_block(&page, &format!("{page}_b0")).unwrap();
        s.insert_block(&page, None, None, &block("p1", "paragraph", "hello world")).unwrap();
        s.insert_block(&page, Some("p1"), None, &block("db", "database", &sample_db().encode())).unwrap();
        s.insert_block(&page, Some("db"), None, &block("cv", "canvas", &sample_cv().encode())).unwrap();
        page
    });
    let nb = a.publish().await;
    a.add_member(nb, &b, Role::Editor).await;
    b.join(nb).await;
    assert_eq!(text_of(&b, &page, "p1"), "hello world", "the joining device got the page from the snapshot");
    a.start(nb).await;
    b.start(nb).await;
    (a, b, nb, page)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_and_offline_edits_converge() {
    let srv = Server::start(&[]);
    let (a, b, nb, page) = two_devices(&srv).await;
    converge(&[&a, &b], nb, T).await;

    // Both edit at once: text, blocks, a database and a canvas, and B adds a page.
    a.edit(|s| s.update_block_text(&page, "p1", "hello brave world").unwrap());
    b.edit(|s| s.insert_block(&page, Some("p1"), None, &block("p2", "paragraph", "from b")).unwrap());
    edit_db(&a, &page, |d| d.rows[0].values.insert("p_title".into(), "first, by a".into()).map(|_| ()).unwrap_or(()));
    edit_db(&b, &page, |d| d.rows.push(row("r3", "third, by b")));
    edit_cv(&a, &page, |d| d.nodes[0].x = 42.);
    edit_cv(&b, &page, |d| d.nodes[1].text = "two, by b".into());
    let p_b = b.edit(|s| s.create_page(None, "B's page").unwrap().id);
    converge(&[&a, &b], nb, T).await;
    assert_eq!(text_of(&a, &page, "p1"), "hello brave world");
    assert_eq!(text_of(&a, &page, "p2"), "from b");
    let db = Database::parse(&text_of(&a, &page, "db")).unwrap();
    let ids: Vec<&str> = db.rows.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, ["r1", "r2", "r3"]);
    assert_eq!(db.rows[0].values.get("p_title").and_then(|v| v.as_str()), Some("first, by a"));
    let cv = CanvasData::parse(&text_of(&b, &page, "cv")).unwrap();
    assert_eq!((cv.nodes[0].x, cv.nodes[1].text.as_str()), (42., "two, by b"));
    assert!(a.read(|s| s.page_tree().unwrap().iter().any(|e| e.meta.id == p_b)));

    // B goes offline; both keep editing; A deletes the block B is editing (a conflict).
    b.engine().set_online(false);
    tokio::time::sleep(Duration::from_millis(200)).await;
    a.edit(|s| s.update_block_text(&page, "p1", "hello brave new world").unwrap());
    a.edit(|s| s.delete_block(&page, "p2").unwrap());
    edit_db(&a, &page, |d| d.rows.retain(|r| r.id != "r2"));
    b.edit(|s| s.update_block_text(&page, "p2", "from b, edited offline").unwrap());
    edit_cv(&b, &page, |d| d.nodes.push(node("n3", 600., "three, offline")));
    b.edit(|s| s.rename_page(&p_b, "B's page, renamed offline").unwrap());
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(text_of(&a, &page, "p2"), "", "nothing reached A while B was offline");
    b.engine().set_online(true);
    converge(&[&a, &b], nb, T).await;
    assert_eq!(text_of(&b, &page, "p1"), "hello brave new world");
    assert_eq!(text_of(&a, &page, "p2"), "from b, edited offline", "the edited block is kept until someone decides");
    for c in [&a, &b] {
        let conflicts = c.read(|s| s.crdt_conflicts().unwrap());
        assert_eq!(conflicts.len(), 1, "{}: the delete-versus-edit is a conflict on both devices", c.name);
        assert_eq!(conflicts[0].block_id.as_deref(), Some("p2"));
        assert!(c.read(|s| s.check_crdt_consistency().unwrap()).is_empty());
    }
    // Settled on one device, neither counts it any more.
    let counted = |c: &Client| c.engine().status().borrow().conflicts;
    wait_until(T, "both count the conflict", || counted(&a) == 1 && counted(&b) == 1).await;
    a.edit(|s| {
        let id = s.crdt_conflicts().unwrap()[0].id;
        assert!(s.resolve_conflict(id, folio_store::Resolution::Keep).unwrap());
    });
    wait_until(T, "neither counts it", || counted(&a) == 0 && counted(&b) == 0).await;
    let cv = CanvasData::parse(&text_of(&a, &page, "cv")).unwrap();
    assert_eq!(cv.nodes.len(), 3);
    let db = Database::parse(&text_of(&b, &page, "db")).unwrap();
    assert_eq!(db.rows.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["r1", "r3"]);
    for c in [a, b] {
        c.engine.unwrap().stop().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn reader_receives_but_cannot_push() {
    let srv = Server::start(&[]);
    let mut a = Client::signup(&srv, "owner@example.test", "a").await;
    let mut r = Client::signup(&srv, "reader@example.test", "r").await;
    a.create_local();
    let page = a.edit(|s| s.create_page(None, "Read me").unwrap().id);
    let nb = a.publish().await;
    a.add_member(nb, &r, Role::Reader).await;
    r.join(nb).await;
    a.start(nb).await;
    r.start(nb).await;
    let k = notebook_keys(&r, nb, 1).await;
    let keys = || k.clone();
    let hash = a.edit(|s| {
        s.insert_block(&page, None, None, &block("x", "paragraph", "for everyone")).unwrap();
        let info = s.add_attachment_bytes(b"picture", Some("p.png"), Some("image/png")).unwrap();
        s.insert_block(&page, Some("x"), None, &block("img", "image", &info.v1_relative_path())).unwrap();
        info.hash
    });
    converge(&[&a, &r], nb, T).await;
    wait_until(T, "the attachment on the reader's device", || r.read(|s| s.attachment_info(&hash).unwrap().is_some())).await;
    assert_eq!(text_of(&r, &page, "x"), "for everyone");
    assert!(r.edit(|s| s.update_block_text(&page, "x", "mine").is_err()), "the reader's own store refuses");

    // A reader's device pushing anyway (a modified client) is refused by the server.
    let ch = r.t.connect().await.unwrap();
    let (tx, mut rx) = (ch.tx, ch.rx);
    tx.send(ClientMsg::Hello { minor: wire::PROTO_MINOR, device: r.device.id(), session: r.session.clone(), subs: vec![] }).await.unwrap();
    assert!(matches!(rx.recv().await, Some(ServerMsg::Welcome { .. })));
    let counter = r.device.next_counter().unwrap();
    let sealed = seal::seal(Kind::Batch, &keys(), r.device.signer(), counter, &[], b"anything").unwrap();
    tx.send(ClientMsg::Push { notebook: nb, batch: sealed }).await.unwrap();
    match tokio::time::timeout(T, rx.recv()).await.unwrap() {
        Some(ServerMsg::Rejected { reason: Reject::ReadOnly, counter: c, .. }) => assert_eq!(c, counter),
        other => panic!("expected read_only, got {other:?}"),
    }
    // And a batch signed by another device than the session's.
    let other = folio_cloud_proto::SigningKeyPair::generate(Uuid::new_v4());
    let sealed = seal::seal(Kind::Batch, &keys(), &other, 1, &[], b"anything").unwrap();
    tx.send(ClientMsg::Push { notebook: nb, batch: sealed }).await.unwrap();
    match tokio::time::timeout(T, rx.recv()).await.unwrap() {
        Some(ServerMsg::Rejected { reason: Reject::WrongDevice, .. }) => {}
        other => panic!("expected wrong_device, got {other:?}"),
    }
    let head = a.t.batches_after(nb, 0).await.unwrap().head;
    assert_eq!(head, 1, "only A's batch is stored");
    for c in [a, r] {
        c.engine.unwrap().stop().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn attachment_round_trips() {
    let srv = Server::start(&[]);
    let (a, b, nb, page) = two_devices(&srv).await;
    converge(&[&a, &b], nb, T).await;
    // Content zstd cannot shrink (xorshift), so the sealed size shows the padding tier.
    let mut x = 0x2545_f491_4f6c_dd1du64;
    let content: Vec<u8> = (0..300_000)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x as u8
        })
        .collect();
    let mut events = b.engine.as_ref().unwrap().events();
    let hash = a.edit(|s| {
        let info = s.add_attachment_bytes(&content, Some("picture.png"), Some("image/png")).unwrap();
        let mut extra = serde_json::Map::new();
        extra.insert("src".into(), serde_json::Value::String(info.v1_relative_path()));
        s.insert_block(&page, Some("cv"), None, &folio_core::Block { id: "img".into(), kind: "image".into(), text: String::new(), depth: 0, checked: None, extra }).unwrap();
        info.hash
    });
    converge(&[&a, &b], nb, T).await;
    wait_until(T, "the attachment on B", || b.read(|s| s.attachment_info(&hash).unwrap().is_some())).await;
    assert_eq!(b.read(|s| s.read_attachment(&hash).unwrap()), content);
    // B's screens are told: the block came first and its picture was not there yet.
    let told = async { while events.recv().await.expect("engine running") != (SyncEvent::Attachments { notebook: nb }) {} };
    tokio::time::timeout(T, told).await.expect("the attachment's event");
    let info = b.read(|s| s.attachment_info(&hash).unwrap().unwrap());
    assert_eq!((info.original_name.as_deref(), info.mime.as_str()), (Some("picture.png"), "image/png"));
    // The server stores it padded and sealed: its size reveals only the 64 KiB tier.
    let blobs = srv.dir.path().join("blobs");
    let sizes: Vec<u64> = walk(&blobs).into_iter().filter_map(|p| std::fs::metadata(&p).ok().map(|m| m.len())).collect();
    // Padded to 5 × 64 KiB, plus the header, the tag and the signature.
    assert!(sizes.iter().any(|n| *n > 5 * 64 * 1024 && *n < 5 * 64 * 1024 + 1024), "a sealed blob in a 64 KiB tier: {sizes:?}");
    for c in [a, b] {
        c.engine.unwrap().stop().await;
    }
}

fn walk(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                out.extend(walk(&p));
            } else {
                out.push(p);
            }
        }
    }
    out
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn compaction_then_third_device_joins_and_late_device_resyncs() {
    let srv = Server::start(&["--snapshot-every", "5", "--retention-secs", "0", "--compact-every-secs", "1"]);
    let (a, b, nb, page) = two_devices(&srv).await;
    converge(&[&a, &b], nb, T).await;

    // B goes away; A writes enough batches for snapshots and compaction.
    b.engine().set_online(false);
    tokio::time::sleep(Duration::from_millis(200)).await;
    for i in 0..20 {
        a.edit(|s| s.update_block_text(&page, "p1", &format!("hello world {i}")).unwrap());
        tokio::time::sleep(Duration::from_millis(90)).await;
    }
    b.edit(|s| s.insert_block(&page, None, None, &block("late", "paragraph", "written by b while away")).unwrap());
    wait_until(T, "A's batches out", || a.read(|s| s.sync_outbox_pending().unwrap().entries) == 0).await;
    let t = a.t.clone();
    let mut compacted = 0;
    for _ in 0..200 {
        compacted = t.batches_after(nb, 0).await.unwrap().compacted_upto;
        if compacted > 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(compacted > 1, "the server compacted old batches (compacted_upto = {compacted})");

    // A third device joins from the snapshot plus the batches after it.
    let mut c = Client::signup(&srv, "c@example.test", "c").await;
    a.add_member(nb, &c, Role::Editor).await;
    c.join(nb).await;
    assert_eq!(text_of(&c, &page, "p1"), "hello world 19");
    c.start(nb).await;

    // B comes back with a cursor older than the server's history: it takes the snapshot.
    b.engine().set_online(true);
    converge(&[&a, &b, &c], nb, T).await;
    assert_eq!(text_of(&b, &page, "p1"), "hello world 19");
    assert_eq!(text_of(&c, &page, "late"), "written by b while away");

    // Three devices editing at once.
    a.edit(|s| s.insert_block(&page, None, None, &block("ta", "paragraph", "a")).unwrap());
    b.edit(|s| s.insert_block(&page, None, None, &block("tb", "paragraph", "b")).unwrap());
    c.edit(|s| s.insert_block(&page, None, None, &block("tc", "paragraph", "c")).unwrap());
    edit_db(&c, &page, |d| d.rows.push(row("rc", "by c")));
    edit_cv(&b, &page, |d| d.nodes[0].text = "one, by b".into());
    converge(&[&a, &b, &c], nb, T).await;
    for cl in [&a, &b, &c] {
        let ids: Vec<String> = cl.read(|s| s.load_blocks(&page).unwrap().into_iter().map(|b| b.id).collect());
        for want in ["ta", "tb", "tc", "late", "p1", "db", "cv"] {
            assert!(ids.iter().any(|i| i == want), "{}: {want} missing from {ids:?}", cl.name);
        }
    }
    for cl in [a, b, c] {
        cl.engine.unwrap().stop().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn engine_restart_resumes_from_its_cursor() {
    let srv = Server::start(&[]);
    let (a, mut b, nb, page) = two_devices(&srv).await;
    converge(&[&a, &b], nb, T).await;
    b.engine.take().unwrap().stop().await;
    a.edit(|s| s.update_block_text(&page, "p1", "while b was closed").unwrap());
    b.edit(|s| s.insert_block(&page, None, None, &block("closed", "paragraph", "b, closed")).unwrap());
    // B's process restarts: the store is opened again from disk, as the account's member (since
    // the roster was applied, `local` no longer exists in its members table).
    drop(b.store.take());
    let mut o = b.opts();
    o.member = b.account.to_string();
    let reopened = folio_store::Store::open(b.store_path(), o).unwrap();
    b.store = Some(std::sync::Arc::new(std::sync::Mutex::new(reopened)));
    b.start(nb).await;
    converge(&[&a, &b], nb, T).await;
    for c in [a, b] {
        c.engine.unwrap().stop().await;
    }
}

/// An attachment nobody uses goes from the server, and comes back if it is used again; one in use stays.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn unused_attachments_go_and_come_back() {
    let srv = Server::start(&["--unused-secs", "2", "--compact-every-secs", "1"]);
    let mut a = Client::signup(&srv, "ana@example.test", "a").await;
    a.cfg.used_every = Duration::from_millis(300);
    a.create_local();
    let page = a.edit(|s| s.create_page(None, "Page").unwrap().id);
    let picture = |s: &mut folio_store::Store, name: &str, content: &[u8]| {
        let h = s.add_attachment_bytes(content, Some("p.png"), Some("image/png")).unwrap().hash;
        s.insert_block(&page, None, None, &block(name, "image", &format!("attachments/{h}"))).unwrap();
        h
    };
    a.edit(|s| picture(s, "kept", b"kept"));
    let gone = a.edit(|s| picture(s, "gone", b"gone"));
    let nb = a.publish().await;
    a.start(nb).await;
    let keys = notebook_keys(&a, nb, 1).await;
    let id = |content: &[u8]| keys.blob_id(&<sha2::Sha256 as sha2::Digest>::digest(content).into());
    let (kept_id, gone_id) = (id(b"kept"), id(b"gone"));
    let has = |id: &str| srv.db().has_blob(nb, id).unwrap();
    let file = |id: &str| srv.dir.path().join(format!("blobs/blob/{nb}/{id}")).exists();
    wait_until(T, "both on the server", || has(&kept_id) && has(&gone_id)).await;
    let bytes = || srv.db().stored().unwrap().attachments;
    // Longer than the time an unused one is given.
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert!(has(&gone_id), "in use: it stays");
    let before = bytes();

    a.edit(|s| s.delete_block(&page, "gone").unwrap());
    wait_until(T, "the unused one to go", || !has(&gone_id) && !file(&gone_id)).await;
    assert!(has(&kept_id) && file(&kept_id));
    assert!(bytes() < before, "its space is given back");

    // Undone here: up again, and another device gets it.
    a.edit(|s| s.insert_block(&page, None, None, &block("back", "image", &format!("attachments/{gone}"))).unwrap());
    wait_until(T, "it is back", || has(&gone_id) && file(&gone_id)).await;
    let mut b = Client::another_device(&srv, &a, "b").await;
    b.join(nb).await;
    b.start(nb).await;
    wait_until(T, "the attachment on B", || b.read(|s| s.attachment_info(&gone).unwrap().is_some())).await;
}

/// Quill's vectors, made on one device, serve the others with the same model, and those of a page that changed go away.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn quills_index_is_made_once() {
    use folio_store::{QuillChunk, QuillDirty};
    const MODEL: &str = "embed_model";
    let srv = Server::start(&["--unused-secs", "2", "--compact-every-secs", "1"]);
    let mut a = Client::signup(&srv, "a@example.test", "a").await;
    a.cfg.used_every = Duration::from_millis(300);
    a.create_local();
    let pages: Vec<String> = (0..3).map(|i| a.edit(|s| s.create_page(None, &format!("Page {i}")).unwrap().id)).collect();
    // What the indexer does with each page: cut it in chunks.
    let index = |c: &Client, page: &str, texts: &[&str]| {
        let chunk = |t: &&str| QuillChunk { kind: "page".into(), page_id: Some(page.into()), text: t.to_string(), hash: format!("{page} {t}"), ..Default::default() };
        c.edit(|s| {
            let d = s.quill_dirty_batch(1000).unwrap().into_iter().find(|d| d.id == page).unwrap_or(QuillDirty { kind: "page".into(), id: page.into(), generation: 0 });
            s.quill_replace_source(&d, &texts.iter().map(chunk).collect::<Vec<_>>()).unwrap();
        });
    };
    let missing = |c: &Client, model: &str| c.read(|s| s.quill_chunks_missing_vectors(model, 100).unwrap()).into_iter().map(|r| r.id).collect::<Vec<_>>();
    let embed = |c: &Client| {
        let v: Vec<_> = missing(c, "m").into_iter().map(|id| (id, vec![0.25f32; 768])).collect();
        c.edit(|s| s.quill_put_vectors("m", 768, &v).unwrap())
    };
    let made = |c: &Client| c.read(|s| s.quill_stats(Some("m")).unwrap().vectorised);
    a.edit(|s| s.quill_meta_set(MODEL, "m").unwrap());
    for p in &pages {
        index(&a, p, &["one", "two"]);
    }
    assert_eq!(embed(&a), 6);
    let nb = a.publish().await;
    a.start(nb).await;
    let stored = |bytes: &str| srv.db().stored().map(|s| s.attachments).unwrap_or_else(|e| panic!("{bytes}: {e}"));
    wait_until(T, "the vectors of three pages, 4 KiB each", || (3 * 4096..4 * 4096).contains(&stored("three"))).await;

    // Another device: only cuts the pages. One with another model makes its own.
    let mut a2 = Client::another_device(&srv, &a, "a2").await;
    let mut a3 = Client::another_device(&srv, &a, "a3").await;
    for (c, model) in [(&mut a2, "m"), (&mut a3, "n")] {
        c.join(nb).await;
        c.edit(|s| {
            s.quill_meta_set(MODEL, model).unwrap();
            s.sync_index_new_model().unwrap();
        });
        for p in &pages {
            index(c, p, &["one", "two"]);
        }
        assert!(missing(c, model).is_empty(), "asked for first");
        c.start(nb).await;
    }
    wait_until(T, "the vectors on a2", || made(&a2) == 6).await;
    assert!(missing(&a2, "m").is_empty());
    wait_until(T, "a3 to make its own", || missing(&a3, "n").len() == 6).await;

    // A page changes: its vectors go up again, and the old ones are cleared in time. a2 finds nothing to ask for.
    index(&a, &pages[0], &["one", "three", "four"]);
    assert_eq!(embed(&a), 2);
    wait_until(T, "a fourth file", || stored("four") > 4 * 4096).await;
    index(&a2, &pages[0], &["one", "three", "four"]);
    assert_eq!(missing(&a2, "m").len(), 2);
    assert_eq!(embed(&a2), 2);
    wait_until(T, "three files again", || (3 * 4096..4 * 4096).contains(&stored("three again"))).await;
    for c in [a, a2, a3] {
        assert_eq!(c.read(|s| s.check_crdt_consistency().unwrap()), Vec::<String>::new());
        c.engine.unwrap().stop().await;
    }
}

/// Quill's conversations and memory go to the other devices of whoever has them, pictures too, and to nobody else.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn quill_is_each_persons_own() {
    use folio_store::{QUILL_MSG_DONE, QuillMemoryFilter, QuillNewMemory, QuillNewMessage};
    let srv = Server::start(&["--unused-secs", "2", "--compact-every-secs", "1"]);
    let mut a = Client::signup(&srv, "a@example.test", "a").await;
    let mut b = Client::signup(&srv, "b@example.test", "b").await;
    a.create_local();
    let ask = |c: &Client, conv: &str, q: &str, picture: Option<&str>| {
        c.edit(|s| {
            let mut m = QuillNewMessage { role: "user".into(), text: q.into(), status: QUILL_MSG_DONE.into(), ..Default::default() };
            if let Some(h) = picture {
                m.extra.insert("images".into(), serde_json::json!([{ "hash": h, "mime": "image/png" }]));
            }
            s.quill_append_message(conv, &m).unwrap();
        })
    };
    let remember = |c: &Client, t: &str| c.edit(|s| s.quill_memory_add(&QuillNewMemory { text: t.into(), source_kind: "manual".into(), ..Default::default() }).unwrap().id);
    let said = |c: &Client, conv: &str| c.read(|s| s.quill_messages(conv).unwrap().into_iter().map(|m| m.text).collect::<Vec<_>>());
    let knows = |c: &Client| c.read(|s| s.quill_memory_list(&QuillMemoryFilter::default()).unwrap().into_iter().map(|m| m.text).collect::<std::collections::BTreeSet<_>>());
    let set = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<std::collections::BTreeSet<_>>();
    // From before it was published.
    let conv = a.edit(|s| s.quill_create_conversation("Chat", "chat", None, &Default::default()).unwrap().id);
    let picture = a.edit(|s| s.quill_add_chat_image(&conv, b"picture", "image/png").unwrap().hash);
    ask(&a, &conv, "one", Some(&picture));
    remember(&a, "a's");
    let nb = a.publish().await;
    a.add_member(nb, &b, Role::Editor).await;
    b.join(nb).await;
    let mut a2 = Client::another_device(&srv, &a, "a2").await;
    a2.join(nb).await;
    assert_eq!(said(&a2, &conv), ["one"]);
    assert_eq!(knows(&a2), set(&["a's"]));
    // B's device tells the server all the time which attachments are used: a's picture is not taken for one nobody uses.
    b.cfg.used_every = Duration::from_millis(200);
    a.start(nb).await;
    b.start(nb).await;
    a2.start(nb).await;
    wait_until(T, "the picture", || a2.read(|s| s.attachment_info(&picture).unwrap().is_some())).await;

    let id = a.read(|s| s.sync_own_pictures().unwrap().remove(0).1);
    assert!(b.read(|s| s.sync_own_pictures().unwrap().is_empty() && s.attachment_info(&picture).unwrap().is_none()));
    let shared = notebook_keys(&a, nb, 1).await.blob_id(&<sha2::Sha256 as sha2::Digest>::digest(b"picture").into());
    assert!(srv.db().has_blob(nb, &id).unwrap() && !srv.db().has_blob(nb, &shared).unwrap(), "not where b could open it");
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert!(srv.db().has_blob(nb, &id).unwrap(), "still in use");

    // Live, and the app is told.
    let mut events = a.engine().events();
    ask(&a2, &conv, "two", None);
    remember(&a2, "a2's");
    remember(&b, "b's");
    wait_until(T, "both on a", || said(&a, &conv) == ["one", "two"] && knows(&a) == set(&["a's", "a2's"])).await;
    let (mut chat, mut mem) = (false, false);
    tokio::time::timeout(T, async {
        while !(chat && mem) {
            if let SyncEvent::Applied { chats, memory, .. } = events.recv().await.unwrap() {
                chat |= chats.contains(&conv);
                mem |= memory;
            }
        }
    })
    .await
    .expect("told of the conversation and of the memory");
    a.edit(|s| s.quill_delete_conversation(&conv).unwrap());
    wait_until(T, "deleted on a2", || said(&a2, &conv).is_empty()).await;
    wait_until(T, "its picture to go", || !srv.db().has_blob(nb, &id).unwrap()).await;
    converge(&[&a, &b, &a2], nb, T).await;
    assert_eq!(knows(&b), set(&["b's"]));
    assert!(b.read(|s| s.quill_list_conversations(None, 10).unwrap().is_empty()));
    for c in [&a, &b, &a2] {
        assert_eq!(c.read(|s| s.check_crdt_consistency().unwrap()), Vec::<String>::new());
    }
    for c in [a, b, a2] {
        c.engine.unwrap().stop().await;
    }
}

/// A subscription, a calendar account and a known voice reach the other computers of their person, and nobody else.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn accounts_and_voices_are_each_persons_own() {
    use folio_core::calendar::{Account, AccountStatus};
    use folio_store::{NameAs, NewMeetingVoice, VOICE_NEW};
    let srv = Server::start(&[]);
    let mut a = Client::signup(&srv, "a@example.test", "a").await;
    let mut b = Client::signup(&srv, "b@example.test", "b").await;
    a.create_local();
    let account = Account { id: "acc".into(), provider: "caldav".into(), display: "a@mail.test".into(), config: serde_json::json!({ "secret": "keyring" }) };
    a.edit(|s| {
        s.cal_put_account(&account, 0).unwrap();
        let v = NewMeetingVoice { speaker: "S1".into(), model: "m".into(), vector: vec![1.0, 0.0], speech_ms: 9_000, sample: None, state: VOICE_NEW.into(), voice_id: None };
        s.voices_record_meeting("meeting", "page", &[v]).unwrap();
    });
    let nb = a.publish().await;
    a.add_member(nb, &b, Role::Editor).await;
    b.join(nb).await;
    let mut a2 = Client::another_device(&srv, &a, "a2").await;
    a2.join(nb).await;
    for c in [&mut a, &mut b, &mut a2] {
        c.start(nb).await;
    }
    let accounts = |c: &Client| c.read(|s| s.cal_accounts().unwrap());
    let voices = |c: &Client| c.read(|s| s.voices_list().unwrap().into_iter().map(|v| v.name).collect::<Vec<_>>());
    wait_until(T, "the account", || accounts(&a2).len() == 1).await;
    assert_eq!((accounts(&a2)[0].status, accounts(&a2)[0].account.config.get("secret")), (AccountStatus::Reauth, None));
    let mut events = a.engine().events();
    a2.edit(|s| {
        s.voice_meeting_name("meeting", "S1", &NameAs::Name { name: "Marta".into(), remember: true }).unwrap();
        s.cal_delete_account("acc").unwrap();
    });
    wait_until(T, "both on a", || voices(&a) == ["Marta"] && accounts(&a).is_empty()).await;
    let (mut heard, mut gone) = (false, false);
    tokio::time::timeout(T, async {
        while !(heard && gone) {
            if let SyncEvent::Applied { voices, accounts_gone, calendar, .. } = events.recv().await.unwrap() {
                heard |= voices;
                gone |= calendar && accounts_gone.contains(&("acc".to_string(), "keyring".to_string()));
            }
        }
    })
    .await
    .expect("told of the voice and of the account");
    converge(&[&a, &b, &a2], nb, T).await;
    assert!(voices(&b).is_empty() && accounts(&b).is_empty());
    for c in [a, b, a2] {
        assert_eq!(c.read(|s| s.check_crdt_consistency().unwrap()), Vec::<String>::new());
        c.engine.unwrap().stop().await;
    }
}

/// The own calendars reach everyone; the settings of the notebook, only the devices of whoever set them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn calendars_and_settings() {
    let srv = Server::start(&[]);
    let mut a = Client::signup(&srv, "a@example.test", "a").await;
    let mut b = Client::signup(&srv, "b@example.test", "b").await;
    a.create_local();
    let ev = |title: &str, day: i64| {
        let at = |min| When::Floating(Wall::new(day, min));
        OwnEvent { id: "e1".into(), calendar_id: "cal_personal".into(), data: ItemData::new(title, at(600), Some(at(660))) }
    };
    let set = |c: &Client, v: serde_json::Value| c.edit(|s| s.kv_set("settings.notebook", v.to_string().as_bytes()).unwrap());
    let setting = |c: &Client, k: &str| c.read(|s| s.kv_get("settings.notebook").unwrap().map_or(serde_json::Value::Null, |v| serde_json::from_slice::<serde_json::Value>(&v).unwrap()[k].clone()));
    let title = |c: &Client| c.read(|s| s.cal_get_event("e1").unwrap().map(|e| e.data.title));
    a.edit(|s| {
        s.cal_ensure_defaults().unwrap();
        s.cal_delete_calendar("cal_trabajo").unwrap();
        s.cal_put_event(&ev("Dentist", 100)).unwrap();
    });
    set(&a, serde_json::json!({ "autoLockMinutes": 5, "extEnabled": ["only here"] }));
    let nb = a.publish().await;
    a.add_member(nb, &b, Role::Editor).await;
    b.join(nb).await;
    let mut a2 = Client::another_device(&srv, &a, "a2").await;
    a2.join(nb).await;
    // All there on joining.
    for c in [&b, &a2] {
        assert_eq!(title(c).as_deref(), Some("Dentist"));
        assert_eq!(c.read(|s| s.cal_calendars().unwrap().len()), 1);
    }
    a.start(nb).await;
    b.start(nb).await;
    a2.start(nb).await;
    wait_until(T, "the settings on the other computer", || setting(&a2, "autoLockMinutes") == 5).await;
    assert!(setting(&a2, "extEnabled").is_null() && setting(&b, "autoLockMinutes").is_null());

    // Live, and the app is told what to read again.
    let mut events = a.engine().events();
    b.edit(|s| s.cal_put_event(&ev("Dentist, moved", 101)).unwrap());
    set(&a2, serde_json::json!({ "autoLockMinutes": 10 }));
    wait_until(T, "both changes", || title(&a).as_deref() == Some("Dentist, moved") && setting(&a, "autoLockMinutes") == 10).await;
    assert_eq!(setting(&a, "extEnabled"), serde_json::json!(["only here"]));
    let (mut cal, mut prefs) = (false, false);
    tokio::time::timeout(T, async {
        while !(cal && prefs) {
            if let SyncEvent::Applied { calendar, settings, .. } = events.recv().await.unwrap() {
                cal |= calendar;
                prefs |= settings;
            }
        }
    })
    .await
    .expect("told of the calendar and of the settings");

    // As a notebook updated from the format before: it reads the history again.
    a2.engine.take().unwrap().stop().await;
    a2.edit(|s| {
        s.kv_delete("local.sync.cursor").unwrap();
        s.kv_delete("local.sync.counters").unwrap();
    });
    a.edit(|s| assert!(s.cal_delete_event("e1").unwrap()));
    a2.start(nb).await;
    converge(&[&a, &b, &a2], nb, T).await;
    for c in [&a, &b, &a2] {
        assert_eq!(title(c), None);
        assert_eq!(c.read(|s| s.check_crdt_consistency().unwrap()), Vec::<String>::new());
    }
    assert_eq!(setting(&a2, "autoLockMinutes"), 10);
    for c in [a, b, a2] {
        c.engine.unwrap().stop().await;
    }
}

/// The recording of a meeting stays where it was made until the person says so for the notebook. Then it goes in
/// parts, each no bigger than what the server takes, another device puts them together, and they leave the server
/// with it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn recordings_go_when_asked_and_in_parts() {
    let srv = Server::start(&["--max-blob-bytes", "200000", "--unused-secs", "2", "--compact-every-secs", "1"]);
    let mut a = Client::signup(&srv, "ana@example.test", "a").await;
    let mut b = Client::another_device(&srv, &a, "b").await;
    for c in [&mut a, &mut b] {
        c.cfg.part_bytes = 100_000;
        c.cfg.used_every = Duration::from_millis(300);
    }
    a.create_local();
    let page = a.edit(|s| s.create_page(None, "Page").unwrap().id);
    // What zstd cannot shrink.
    let mut x = 0x2545_f491_4f6c_dd1du64;
    let sound: Vec<u8> = (0..450_000)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x as u8
        })
        .collect();
    let hash = a.edit(|s| {
        let info = s.add_attachment_bytes(&sound, Some("m.wav"), Some("audio/wav")).unwrap();
        let mut m = block("m", "meeting_note", "Speaker 1: hello");
        m.extra.insert("url".into(), info.v1_relative_path().into());
        s.insert_block(&page, None, None, &m).unwrap();
        info.hash
    });
    let nb = a.publish().await;
    a.start(nb).await;
    b.join(nb).await;
    b.start(nb).await;
    converge(&[&a, &b], nb, T).await;
    let keys = notebook_keys(&a, nb, 1).await;
    let id = keys.blob_id(&<sha2::Sha256 as sha2::Digest>::digest(&sound).into());
    let has = |id: &str| srv.db().has_blob(nb, id).unwrap();
    let part = |n: u64| folio_cloud_proto::keys::blob_part(&id, n);
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(!has(&id) && !has(&part(0)), "not asked");
    assert!(b.read(|s| s.attachment_info(&hash).unwrap().is_none()));

    let ask = |on: bool| serde_json::json!({ "meetingAudio": on }).to_string();
    a.edit(|s| s.kv_set("settings.notebook", ask(true).as_bytes()).unwrap());
    wait_until(T, "the recording on B", || b.read(|s| s.attachment_info(&hash).unwrap().is_some())).await;
    assert_eq!(b.read(|s| s.read_attachment(&hash).unwrap()), sound);
    let info = b.read(|s| s.attachment_info(&hash).unwrap().unwrap());
    assert_eq!((info.original_name.as_deref(), info.mime.as_str()), (Some("m.wav"), "audio/wav"));
    assert!(has(&id) && (0..5).all(|n| has(&part(n))) && !has(&part(5)));
    // In use: they stay longer than an unused one would.
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert!(has(&id) && (0..5).all(|n| has(&part(n))));

    // Turned off, a new one does not go; the meeting deleted, neither the object nor its parts are left.
    a.edit(|s| s.kv_set("settings.notebook", ask(false).as_bytes()).unwrap());
    let second = a.edit(|s| {
        let info = s.add_attachment_bytes(b"another recording", Some("n.wav"), Some("audio/wav")).unwrap();
        let mut m = block("n", "meeting_note", "");
        m.extra.insert("url".into(), info.v1_relative_path().into());
        s.insert_block(&page, None, None, &m).unwrap();
        s.delete_block(&page, "m").unwrap();
        info.hash
    });
    wait_until(T, "all of it to go", || !has(&id) && (0..5).all(|n| !has(&part(n)))).await;
    converge(&[&a, &b], nb, T).await;
    assert!(b.read(|s| s.attachment_info(&second).unwrap().is_none()));
    for c in [a, b] {
        c.engine.unwrap().stop().await;
    }
}

/// A big attachment that was cut short goes on where it was, on both ends.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_big_attachment_goes_on_after_a_restart() {
    let srv = Server::start(&["--max-blob-bytes", "200000"]);
    let mut a = Client::signup(&srv, "ana@example.test", "a").await;
    a.cfg.part_bytes = 1000;
    a.create_local();
    let page = a.edit(|s| s.create_page(None, "Page").unwrap().id);
    let content: Vec<u8> = (0..300_000u32).map(|i| (i / 7) as u8).collect();
    let hash = a.edit(|s| {
        let h = s.add_attachment_bytes(&content, Some("p.bin"), None).unwrap().hash;
        s.insert_block(&page, None, None, &block("f", "file", &format!("attachments/{h}"))).unwrap();
        h
    });
    let nb = a.publish().await;
    a.start(nb).await;
    let keys = notebook_keys(&a, nb, 1).await;
    let id = keys.blob_id(&<sha2::Sha256 as sha2::Digest>::digest(&content).into());
    let part = |n: u64| folio_cloud_proto::keys::blob_part(&id, n);
    let has = |id: &str| srv.db().has_blob(nb, id).unwrap();
    wait_until(T, "some parts", || has(&part(3))).await;
    a.engine.take().unwrap().stop().await;
    assert!(!has(&id), "it did not finish");
    let n = a.read(|s| s.kv_get(&format!("local.sync.parts.{hash}")).unwrap()).expect("how far it went");
    assert!(String::from_utf8(n).unwrap().starts_with("1 1000 "));
    a.start(nb).await;
    wait_until(T, "all of it", || has(&id)).await;

    let mut b = Client::another_device(&srv, &a, "b").await;
    b.join(nb).await;
    b.start(nb).await;
    wait_until(T, "some parts on B", || b.read(|s| s.sync_has_part(&hash, 2).unwrap())).await;
    b.engine.take().unwrap().stop().await;
    assert!(b.read(|s| s.attachment_info(&hash).unwrap().is_none()), "it did not finish");
    b.start(nb).await;
    wait_until(T, "the attachment on B", || b.read(|s| s.attachment_info(&hash).unwrap().is_some())).await;
    assert_eq!(b.read(|s| s.read_attachment(&hash).unwrap()), content);
}

/// What one computer reads of a calendar, the others of its person show, though they cannot read it; nobody else does.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_calendar_read_on_one_device_is_seen_on_the_others() {
    use folio_core::calendar::{ExternalItem, ItemData, ItemKind, Source, SyncStatus, When};
    const HOUR: i64 = 3_600_000;
    let srv = Server::start(&["--unused-secs", "2", "--compact-every-secs", "1"]);
    let mut a = Client::signup(&srv, "a@example.test", "a").await;
    let mut b = Client::signup(&srv, "b@example.test", "b").await;
    a.create_local();
    let source = |id: &str, provider: &str| Source {
        id: id.into(),
        provider: provider.into(),
        name: id.into(),
        config: serde_json::json!({}),
        color: "info".into(),
        visible: true,
        interval_min: 15,
        last_attempt_ms: None,
        last_ok_ms: None,
        last_error: None,
        sort: 0,
    };
    let read = |c: &Client, id: &str, titles: &[&str], at: i64| {
        let items: Vec<_> = titles
            .iter()
            .map(|t| {
                let data = ItemData::new(*t, When::Date(20_000), None);
                ExternalItem { external_id: format!("uid-{t}"), kind: ItemKind::Event, data, editable: false, sync: SyncStatus::Synced }
            })
            .collect();
        c.edit(|s| {
            s.cal_replace_items(id, &items).unwrap();
            s.cal_set_source_status(id, at, Some(at), None).unwrap();
        })
    };
    let shows = |c: &Client, id: &str| {
        c.read(|s| {
            let mut v: Vec<_> = s.cal_source_items_all().unwrap().into_iter().filter(|(s, _)| s == id).map(|(_, i)| i.data.title).collect();
            v.sort();
            (v, s.cal_sources().unwrap().into_iter().find(|s| s.id == id).and_then(|s| s.last_ok_ms))
        })
    };
    let is = |c: &Client, titles: &[&str], at: i64| shows(c, "work") == (titles.iter().map(|t| t.to_string()).collect(), Some(at));
    a.edit(|s| {
        s.cal_put_source(&source("work", "ics")).unwrap();
        s.cal_put_source(&source("mac", "system")).unwrap();
    });
    read(&a, "work", &["dentist", "gym"], 10 * HOUR);
    read(&a, "mac", &["of this computer"], 10 * HOUR);
    let nb = a.publish().await;
    a.add_member(nb, &b, Role::Editor).await;
    b.join(nb).await;
    let mut a2 = Client::another_device(&srv, &a, "a2").await;
    a2.join(nb).await;
    // Their server clears what nobody uses all the time, as told by every device.
    for c in [&mut a, &mut b, &mut a2] {
        c.cfg.used_every = Duration::from_millis(200);
        c.start(nb).await;
    }
    wait_until(T, "the events", || is(&a2, &["dentist", "gym"], 10 * HOUR)).await;
    assert_eq!(shows(&b, "work"), (vec![], None));
    assert_eq!(shows(&a2, "mac"), (vec![], None));
    let file = |c: &Client| c.read(|s| s.sync_events_used().unwrap()).into_iter().map(|e| e.1).next();
    let first = file(&a).unwrap();
    assert_eq!(file(&a2), Some(first.clone()));
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert!(srv.db().has_blob(nb, &first).unwrap(), "still in use");

    // Something changed, minutes later: it goes on, the app there is told, and the old file goes away.
    let mut events = a2.engine().events();
    read(&a, "work", &["dentist", "lunch"], 10 * HOUR + 60_000);
    wait_until(T, "the change", || is(&a2, &["dentist", "lunch"], 10 * HOUR + 60_000)).await;
    tokio::time::timeout(T, async { while !matches!(events.recv().await.unwrap(), SyncEvent::Applied { calendar: true, .. }) {} }).await.expect("told");
    wait_until(T, "the first file to go", || !srv.db().has_blob(nb, &first).unwrap()).await;
    // Read again with nothing new: only the time, once an hour.
    let second = file(&a);
    read(&a, "work", &["dentist", "lunch"], 10 * HOUR + 120_000);
    read(&a, "work", &["dentist", "lunch"], 12 * HOUR);
    wait_until(T, "the time", || is(&a2, &["dentist", "lunch"], 12 * HOUR)).await;
    assert_eq!(file(&a2), second);

    // The other computer can read it now: its own counts, and reaches the first when that one is long behind.
    read(&a2, "work", &["dentist"], 12 * HOUR + 60_000);
    wait_until(T, "a2's in the document", || file(&a2) != second).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(is(&a, &["dentist", "lunch"], 12 * HOUR), "what was read here just now stays");
    read(&a2, "work", &["dentist"], 14 * HOUR);
    wait_until(T, "the later one", || is(&a, &["dentist"], 14 * HOUR)).await;

    // The calendars of the system are seen there only while the person wants.
    a.edit(|s| {
        s.cal_put_account(&folio_core::calendar::Account { id: "sys".into(), provider: "system".into(), display: "The system's".into(), config: serde_json::json!({}) }, 1).unwrap();
        s.cal_put_account_source(&source("trips", "system"), "sys", "x").unwrap();
    });
    read(&a, "trips", &["train"], 14 * HOUR);
    tokio::time::sleep(Duration::from_secs(1)).await;
    let there = |c: &Client| c.read(|s| s.cal_sources().unwrap().iter().any(|s| s.id == "trips"));
    assert!(!there(&a2));
    for _ in 0..2 {
        a.edit(|s| s.cal_account_share("sys", true).unwrap());
        wait_until(T, "the system's events", || shows(&a2, "trips") == (vec!["train".to_string()], Some(14 * HOUR))).await;
        a.edit(|s| s.cal_account_share("sys", false).unwrap());
        wait_until(T, "the system's calendar to go", || !there(&a2)).await;
    }
    assert_eq!(shows(&a, "trips"), (vec!["train".to_string()], Some(14 * HOUR)));

    a.edit(|s| s.cal_delete_source("work").unwrap());
    wait_until(T, "deleted", || shows(&a2, "work") == (vec![], None)).await;
    converge(&[&a, &b, &a2], nb, T).await;
    for c in [&a, &b, &a2] {
        assert_eq!(c.read(|s| s.check_crdt_consistency().unwrap()), Vec::<String>::new());
    }
    for c in [a, b, a2] {
        c.engine.unwrap().stop().await;
    }
}

/// The calendars people show to the others of a notebook: only once it is allowed, only those chosen, and without what is
/// of their person alone.
#[tokio::test(flavor = "multi_thread")]
async fn calendars_shown_to_the_others() {
    use folio_core::calendar::{ExternalItem, ItemData, ItemKind, Source, SyncStatus, When};
    let srv = Server::start(&["--unused-secs", "2", "--compact-every-secs", "1"]);
    let mut a = Client::signup(&srv, "a@example.test", "a").await;
    let mut b = Client::signup(&srv, "b@example.test", "b").await;
    a.create_local();
    let source = |id: &str| Source {
        id: id.into(),
        provider: "ics".into(),
        name: format!("Cal {id}"),
        config: serde_json::json!({ "url": "https://example.com/private" }),
        color: "info".into(),
        visible: true,
        interval_min: 15,
        last_attempt_ms: None,
        last_ok_ms: None,
        last_error: None,
        sort: 0,
    };
    let read = |c: &Client, id: &str, titles: &[&str], at: i64| {
        let items: Vec<ExternalItem> = titles
            .iter()
            .map(|t| {
                let mut data = ItemData::new(*t, When::Date(20_000), None);
                (data.notes, data.attendees, data.alarms) = ("only mine".into(), vec!["Somebody".into()], vec![5]);
                ExternalItem { external_id: format!("uid-{t}"), kind: ItemKind::Event, data, editable: true, sync: SyncStatus::Synced }
            })
            .collect();
        c.edit(|s| {
            s.cal_replace_items(id, &items).unwrap();
            s.cal_set_source_status(id, at, Some(at), None).unwrap();
        })
    };
    // What `c` sees of the others: calendar, event.
    let sees = |c: &Client| {
        c.read(|s| {
            let of: Vec<Source> = s.cal_sources().unwrap().into_iter().filter(|s| s.provider == folio_store::CAL_JOINT).collect();
            let mut v: Vec<(String, String)> = s
                .cal_source_items_all()
                .unwrap()
                .into_iter()
                .filter_map(|(id, i)| {
                    assert!(id != "joint:home", "a calendar nobody shows");
                    let c = of.iter().find(|s| s.id == id)?;
                    assert!(!i.editable && i.data.notes.is_empty() && i.data.attendees.is_empty() && i.data.alarms.is_empty());
                    Some((c.name.clone(), i.data.title))
                })
                .collect();
            v.sort();
            (of.len(), v)
        })
    };
    let one = |cal: &str, titles: &[&str]| (1, titles.iter().map(|t| (cal.to_string(), t.to_string())).collect::<Vec<_>>());
    a.edit(|s| {
        s.cal_put_source(&source("work")).unwrap();
        s.cal_put_source(&source("home")).unwrap();
    });
    read(&a, "work", &["review"], 1000);
    read(&a, "home", &["dentist"], 1000);
    let nb = a.publish().await;
    a.add_member(nb, &b, Role::Editor).await;
    b.join(nb).await;
    for c in [&mut a, &mut b] {
        c.cfg.used_every = Duration::from_millis(200);
        c.start(nb).await;
    }
    // Not allowed at first: whoever edits has none of theirs here, nor lets anybody.
    b.edit(|s| {
        assert!(s.cal_put_source(&source("bea")).is_err() && s.cal_joint_allow(true).is_err());
    });
    assert!(a.edit(|s| s.cal_joint_show("work", true).is_err()));
    a.edit(|s| {
        s.cal_joint_allow(true).unwrap();
        s.cal_joint_show("work", true).unwrap();
    });
    wait_until(T, "what a shows", || sees(&b) == one("Cal work", &["review"])).await;
    b.edit(|s| {
        s.cal_put_source(&source("bea")).unwrap();
        s.cal_joint_show("bea", true).unwrap();
    });
    read(&b, "bea", &["trip"], 1000);
    wait_until(T, "what b shows", || sees(&a) == one("Cal bea", &["trip"])).await;
    // It is hidden on this device alone, and goes on.
    b.edit(|s| {
        let mut c = s.cal_sources().unwrap().into_iter().find(|s| s.provider == folio_store::CAL_JOINT).unwrap();
        c.visible = false;
        s.cal_put_source(&c).unwrap();
    });
    read(&a, "work", &["lunch", "review"], 2000);
    wait_until(T, "the change", || sees(&b) == one("Cal work", &["lunch", "review"])).await;
    assert!(b.read(|s| s.cal_sources().unwrap().iter().any(|s| s.provider == folio_store::CAL_JOINT && !s.visible)));
    // The server deletes what nobody uses: these are in use.
    tokio::time::sleep(Duration::from_secs(3)).await;
    let mut c = Client::another_device(&srv, &b, "b2").await;
    c.join(nb).await;
    c.start(nb).await;
    wait_until(T, "a new device", || sees(&c) == one("Cal work", &["lunch", "review"])).await;

    a.edit(|s| s.cal_joint_show("work", false).unwrap());
    wait_until(T, "not shown any more", || sees(&b).0 == 0).await;
    // Whoever is removed takes theirs, and what is no longer allowed goes from everywhere.
    a.edit(|s| s.cal_joint_allow(false).unwrap());
    wait_until(T, "nobody shows any", || sees(&a).0 == 0 && b.read(|s| s.cal_joint_mine().unwrap().is_empty())).await;
    a.edit(|s| s.cal_joint_allow(true).unwrap());
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!((sees(&a).0, sees(&b).0), (0, 0), "until they choose again");
}
