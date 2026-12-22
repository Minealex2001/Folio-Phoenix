//! Databases, canvases and other JSON blocks as CRDT structure (Folio Cloud C1c): rows, cells,
//! nodes and fields merge between devices; the text written back always parses.

use std::time::{Duration, Instant};

use folio_core::Block;
use folio_core::canvas::{CanvasData, Edge, EdgeStyle, Node, NodeType};
use folio_core::database::{Database, PropType, Property, Row};
use folio_store::{ConflictKind, Resolution, Store, StoreOptions, Synchronous};
use proptest::prelude::*;
use serde_json::{Value, json};
use tempfile::TempDir;

fn opts(device: &str) -> StoreOptions {
    StoreOptions { synchronous: Synchronous::Off, device: Some(device.into()), ..Default::default() }
}

fn new_store(dir: &TempDir, name: &str) -> Store {
    Store::create(dir.path().join(format!("{name}.db")), opts(name)).unwrap()
}

fn block(id: &str, kind: &str, text: &str) -> Block {
    Block { id: id.into(), kind: kind.into(), text: text.into(), depth: 0, checked: None, extra: Default::default() }
}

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

fn text_of(s: &Store, page: &str, id: &str) -> String {
    s.load_blocks(page).unwrap().into_iter().find(|b| b.id == id).map(|b| b.text).unwrap_or_default()
}

/// A block's JSON without the keys each device keeps for itself.
fn value_of(s: &Store, page: &str, id: &str) -> Value {
    let mut v: Value = serde_json::from_str(&text_of(s, page, id)).unwrap();
    if let Some(o) = v.as_object_mut() {
        for k in ["viewportX", "viewportY", "viewportScale", "activeViewId"] {
            o.shift_remove(k);
        }
    }
    v
}

fn db_of(s: &Store, page: &str, id: &str) -> Database {
    Database::parse(&text_of(s, page, id)).expect("a database the app reads")
}

fn edit_db(s: &mut Store, page: &str, id: &str, f: impl FnOnce(&mut Database)) {
    let mut d = db_of(s, page, id);
    f(&mut d);
    s.update_block_text(page, id, &d.encode()).unwrap();
}

fn cv_of(s: &Store, page: &str, id: &str) -> CanvasData {
    CanvasData::parse(&text_of(s, page, id)).expect("a canvas the app reads")
}

fn edit_cv(s: &mut Store, page: &str, id: &str, f: impl FnOnce(&mut CanvasData)) {
    let mut d = cv_of(s, page, id);
    f(&mut d);
    s.update_block_text(page, id, &d.encode()).unwrap();
}

fn row(id: &str, title: &str) -> Row {
    let mut r = Row::new(id);
    r.values.insert("p_title".into(), title.into());
    r
}

fn sample_db() -> Database {
    let mut d = Database::empty();
    d.rows = vec![row("r1", "hello"), row("r2", "second")];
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
    d.nodes = vec![node("n1", 0., "one"), node("n2", 300., "two"), node("n3", 600., "three")];
    d.edges = vec![Edge::new("e12", "n1", "n2", EdgeStyle::Arrow), Edge::new("e23", "n2", "n3", EdgeStyle::Arrow)];
    d
}

/// Two devices sharing one page with the given blocks.
fn pair(dir: &TempDir, blocks: &[Block]) -> (Store, Store, String) {
    let mut a = new_store(dir, "a");
    let mut b = new_store(dir, "b");
    let page = a.create_page(None, "Shared").unwrap().id;
    a.delete_block(&page, &format!("{page}_b0")).unwrap();
    for bl in blocks {
        a.insert_block(&page, None, None, bl).unwrap();
    }
    send(&mut a, &mut b);
    for bl in blocks {
        let (x, y) = (text_of(&a, &page, &bl.id), text_of(&b, &page, &bl.id));
        match (serde_json::from_str::<Value>(&x), serde_json::from_str::<Value>(&y)) {
            (Ok(_), Ok(_)) => assert_eq!(value_of(&a, &page, &bl.id), value_of(&b, &page, &bl.id)),
            _ => assert_eq!(x, y),
        }
    }
    (a, b, page)
}

fn row_ids(d: &Database) -> Vec<String> {
    d.rows.iter().map(|r| r.id.clone()).collect()
}

fn title(d: &Database, r: &str) -> String {
    d.row(r).and_then(|r| r.values.get("p_title")).and_then(Value::as_str).unwrap_or("").to_string()
}

fn converged(a: &Store, b: &Store, page: &str, ids: &[&str]) {
    for id in ids {
        assert_eq!(value_of(a, page, id), value_of(b, page, id), "block {id}");
    }
    assert_eq!(a.crdt_digest().unwrap(), b.crdt_digest().unwrap());
    consistent(a);
    consistent(b);
}

#[test]
fn a_database_gets_its_own_document_and_the_page_keeps_no_copy() {
    let dir = TempDir::new().unwrap();
    let (a, _b, _page) = pair(&dir, &[block("db", "database", &sample_db().encode()), block("cv", "canvas", &sample_cv().encode())]);
    let ids = a.crdt_doc_ids().unwrap();
    assert!(ids.contains(&"db:db".to_string()) && ids.contains(&"canvas:cv".to_string()), "{ids:?}");
    consistent(&a);
}

#[test]
fn concurrent_rows_and_cells_merge() {
    let dir = TempDir::new().unwrap();
    let (mut a, mut b, page) = pair(&dir, &[block("db", "database", &sample_db().encode())]);
    // Rows added on both devices.
    edit_db(&mut a, &page, "db", |d| d.rows.push(row("ra", "from a")));
    edit_db(&mut b, &page, "db", |d| d.rows.push(row("rb", "from b")));
    // Different cells of one row.
    edit_db(&mut a, &page, "db", |d| {
        d.rows[0].values.insert("p_status".into(), json!("Hecho"));
    });
    edit_db(&mut b, &page, "db", |d| {
        d.rows[0].values.insert("p_date".into(), json!("2026-12-20"));
    });
    // Typing in the same text cell.
    edit_db(&mut a, &page, "db", |d| {
        d.rows[0].values.insert("p_title".into(), json!("hello world"));
    });
    edit_db(&mut b, &page, "db", |d| {
        d.rows[0].values.insert("p_title".into(), json!("oh hello"));
    });
    sync(&mut a, &mut b);
    converged(&a, &b, &page, &["db"]);
    let d = db_of(&a, &page, "db");
    let ids = row_ids(&d);
    assert!(ids.contains(&"ra".to_string()) && ids.contains(&"rb".to_string()) && ids.len() == 4, "{ids:?}");
    let r1 = d.row("r1").unwrap();
    assert_eq!(r1.values.get("p_status"), Some(&json!("Hecho")));
    assert_eq!(r1.values.get("p_date"), Some(&json!("2026-12-20")));
    assert_eq!(title(&d, "r1"), "oh hello world", "concurrent typing in one cell merges");
}

#[test]
fn the_same_cell_gets_the_same_winner_on_both_devices() {
    for a_first in [true, false] {
        let dir = TempDir::new().unwrap();
        let (mut a, mut b, page) = pair(&dir, &[block("db", "database", &sample_db().encode())]);
        edit_db(&mut a, &page, "db", |d| {
            d.rows[1].values.insert("p_status".into(), json!("En curso"));
        });
        edit_db(&mut b, &page, "db", |d| {
            d.rows[1].values.insert("p_status".into(), json!("Hecho"));
        });
        let (xa, xb) = (a.crdt_export_all().unwrap(), b.crdt_export_all().unwrap());
        if a_first {
            b.crdt_import(&xa).unwrap();
            a.crdt_import(&xb).unwrap();
        } else {
            a.crdt_import(&xb).unwrap();
            b.crdt_import(&xa).unwrap();
        }
        converged(&a, &b, &page, &["db"]);
        let v = db_of(&a, &page, "db").row("r2").unwrap().values.get("p_status").cloned().unwrap();
        assert!(v == json!("En curso") || v == json!("Hecho"));
    }
}

#[test]
fn concurrent_reorders_of_rows_and_columns_lose_nothing() {
    let dir = TempDir::new().unwrap();
    let mut d0 = sample_db();
    d0.rows.push(row("r3", "third"));
    d0.rows.push(row("r4", "fourth"));
    let (mut a, mut b, page) = pair(&dir, &[block("db", "database", &d0.encode())]);
    edit_db(&mut a, &page, "db", |d| {
        let r = d.rows.remove(3);
        d.rows.insert(0, r);
        let p = d.properties.remove(2);
        d.properties.insert(0, p);
    });
    edit_db(&mut b, &page, "db", |d| {
        let r = d.rows.remove(0);
        d.rows.push(r);
        d.properties.swap(1, 2);
    });
    sync(&mut a, &mut b);
    converged(&a, &b, &page, &["db"]);
    let d = db_of(&a, &page, "db");
    let mut ids = row_ids(&d);
    assert_eq!(ids.len(), 4, "{ids:?}");
    ids.sort();
    assert_eq!(ids, vec!["r1", "r2", "r3", "r4"]);
    let mut props: Vec<String> = d.properties.iter().map(|p| p.id.clone()).collect();
    assert_eq!(props.len(), 3);
    props.sort();
    assert_eq!(props, vec!["p_date", "p_status", "p_title"]);
}

#[test]
fn a_row_deleted_while_edited_elsewhere_is_a_conflict_resolved_either_way() {
    for how in [Resolution::Keep, Resolution::Delete] {
        let dir = TempDir::new().unwrap();
        let (mut a, mut b, page) = pair(&dir, &[block("db", "database", &sample_db().encode())]);
        edit_db(&mut a, &page, "db", |d| d.rows.retain(|r| r.id != "r2"));
        edit_db(&mut b, &page, "db", |d| {
            d.rows[1].values.insert("p_title".into(), json!("second, edited"));
        });
        sync(&mut a, &mut b);
        for s in [&a, &b] {
            let d = db_of(s, &page, "db");
            assert_eq!(row_ids(&d), vec!["r1", "r2"], "kept until someone decides");
            assert_eq!(title(&d, "r2"), "second, edited");
            let c = s.crdt_conflicts().unwrap();
            assert_eq!(c.len(), 1, "{c:?}");
            assert_eq!((c[0].kind, c[0].block_id.as_deref(), c[0].item.as_deref()), (ConflictKind::Item, Some("db"), Some("rows/r2")));
            consistent(s);
        }
        // Editing another row on A leaves the conflict waiting.
        edit_db(&mut a, &page, "db", |d| {
            d.rows[0].values.insert("p_status".into(), json!("Hecho"));
        });
        assert_eq!(a.crdt_conflicts().unwrap().len(), 1);
        let id = a.crdt_conflicts().unwrap()[0].id;
        assert!(a.resolve_conflict(id, how).unwrap());
        sync(&mut a, &mut b);
        let want: Vec<&str> = if how == Resolution::Keep { vec!["r1", "r2"] } else { vec!["r1"] };
        for s in [&a, &b] {
            assert_eq!(row_ids(&db_of(s, &page, "db")), want);
            assert!(s.crdt_conflicts().unwrap().is_empty(), "settled on both devices");
        }
        converged(&a, &b, &page, &["db"]);
    }
}

#[test]
fn deleting_the_last_columns_concurrently_leaves_a_database_the_app_reads() {
    let dir = TempDir::new().unwrap();
    let mut d0 = sample_db();
    d0.properties.truncate(2);
    let (mut a, mut b, page) = pair(&dir, &[block("db", "database", &d0.encode())]);
    edit_db(&mut a, &page, "db", |d| d.properties.retain(|p| p.id != "p_title"));
    edit_db(&mut b, &page, "db", |d| d.properties.retain(|p| p.id != "p_status"));
    sync(&mut a, &mut b);
    converged(&a, &b, &page, &["db"]);
    assert_eq!(db_of(&a, &page, "db").properties.len(), 1, "the column deleted last comes back");
}

#[test]
fn canvas_move_and_text_edit_of_one_node_merge() {
    let dir = TempDir::new().unwrap();
    let (mut a, mut b, page) = pair(&dir, &[block("cv", "canvas", &sample_cv().encode())]);
    edit_cv(&mut a, &page, "cv", |d| {
        d.nodes[1].x = 999.;
        d.viewport_x = 50.;
    });
    edit_cv(&mut b, &page, "cv", |d| {
        d.nodes[1].text = "two, edited".into();
        d.viewport_x = -80.;
    });
    sync(&mut a, &mut b);
    converged(&a, &b, &page, &["cv"]);
    let (ca, cb) = (cv_of(&a, &page, "cv"), cv_of(&b, &page, "cv"));
    let n = ca.node("n2").unwrap();
    assert_eq!((n.x, n.text.as_str()), (999., "two, edited"));
    // The camera is each device's own.
    assert_eq!((ca.viewport_x, cb.viewport_x), (50., -80.));
}

#[test]
fn canvas_node_deleted_while_edited_is_a_conflict_and_dangling_edges_are_not_shown() {
    for how in [Resolution::Keep, Resolution::Delete] {
        let dir = TempDir::new().unwrap();
        let (mut a, mut b, page) = pair(&dir, &[block("cv", "canvas", &sample_cv().encode())]);
        // A deletes n3 (and its edge, as the app does); B edits n3 and links n1 to n3.
        edit_cv(&mut a, &page, "cv", |d| {
            d.nodes.retain(|n| n.id != "n3");
            d.edges.retain(|e| e.to_node_id != "n3" && e.from_node_id != "n3");
        });
        edit_cv(&mut b, &page, "cv", |d| {
            d.nodes[2].text = "three, edited".into();
            d.edges.push(Edge::new("e13", "n1", "n3", EdgeStyle::Arrow));
        });
        sync(&mut a, &mut b);
        for s in [&a, &b] {
            let c = cv_of(s, &page, "cv");
            assert!(c.node("n3").is_some(), "kept until someone decides");
            let c = s.crdt_conflicts().unwrap();
            assert_eq!((c.len(), c[0].item.as_deref()), (1, Some("nodes/n3")));
        }
        let id = b.crdt_conflicts().unwrap()[0].id;
        b.resolve_conflict(id, how).unwrap();
        sync(&mut a, &mut b);
        converged(&a, &b, &page, &["cv"]);
        let c = cv_of(&a, &page, "cv");
        let ids: Vec<&str> = c.nodes.iter().map(|n| n.id.as_str()).collect();
        let edges: Vec<&str> = c.edges.iter().map(|e| e.id.as_str()).collect();
        if how == Resolution::Keep {
            assert_eq!(ids, vec!["n1", "n2", "n3"]);
            assert_eq!(edges, vec!["e12", "e13"], "e23 was deleted with the node on A; B's new edge stays");
        } else {
            assert_eq!(ids, vec!["n1", "n2"]);
            assert_eq!(edges, vec!["e12"], "an edge to a deleted node is not shown");
        }
        for e in &c.edges {
            assert!(c.node(&e.from_node_id).is_some() && c.node(&e.to_node_id).is_some());
        }
    }
}

#[test]
fn unknown_keys_survive_round_trips_and_merges() {
    let dir = TempDir::new().unwrap();
    let mut v: Value = serde_json::from_str(&sample_db().encode()).unwrap();
    v["futureTop"] = json!({"deep": [1, {"x": true}], "n": 1.25});
    v["rows"][0]["futureRow"] = json!("kept");
    let mut c: Value = serde_json::from_str(&sample_cv().encode()).unwrap();
    c["nodes"][0]["futureNode"] = json!([{"a": 1}]);
    c["futureCanvas"] = json!(null);
    let (mut a, mut b, page) = pair(&dir, &[block("db", "database", &v.to_string()), block("cv", "canvas", &c.to_string())]);
    assert_eq!(value_of(&b, &page, "db")["futureTop"], v["futureTop"]);
    assert_eq!(value_of(&b, &page, "db")["rows"][0]["futureRow"], json!("kept"));
    assert_eq!(value_of(&b, &page, "cv")["nodes"][0]["futureNode"], json!([{"a": 1}]));
    // A edits a known field, B an unknown one.
    let mut va = value_of(&a, &page, "db");
    va["rows"][1]["values"]["p_title"] = json!("x");
    a.update_block_text(&page, "db", &va.to_string()).unwrap();
    let mut vb = value_of(&b, &page, "db");
    vb["futureTop"]["n"] = json!(2);
    vb["rows"][0]["futureRow2"] = json!({"y": [null]});
    b.update_block_text(&page, "db", &vb.to_string()).unwrap();
    sync(&mut a, &mut b);
    converged(&a, &b, &page, &["db", "cv"]);
    let got = value_of(&a, &page, "db");
    assert_eq!(got["futureTop"]["n"], json!(2));
    assert_eq!(got["futureTop"]["deep"], json!([1, {"x": true}]));
    assert_eq!(got["rows"][0]["futureRow"], json!("kept"));
    assert_eq!(got["rows"][0]["futureRow2"], json!({"y": [null]}));
    assert_eq!(got["rows"][1]["values"]["p_title"], json!("x"));
}

#[test]
fn unreadable_text_stays_byte_identical() {
    let dir = TempDir::new().unwrap();
    let bad_db = "{\"rows\": [unfinished";
    let bad_cv = "not json at all \\\" [x](y) **z**";
    let big = format!("{{\"n\": {}}}", u64::MAX); // a number that does not fit in i64
    let (mut a, mut b, page) = pair(&dir, &[block("db", "database", bad_db), block("cv", "canvas", bad_cv), block("tk", "task", &big)]);
    assert_eq!(text_of(&b, &page, "db"), bad_db);
    assert_eq!(text_of(&b, &page, "cv"), bad_cv);
    assert_eq!(text_of(&b, &page, "tk"), big);
    // Still raw text: concurrent edits merge as characters, as before C1c.
    a.update_block_text(&page, "cv", &format!("{bad_cv} A")).unwrap();
    b.update_block_text(&page, "cv", &format!("B {bad_cv}")).unwrap();
    sync(&mut a, &mut b);
    assert_eq!(text_of(&a, &page, "cv"), format!("B {bad_cv} A"));
    assert_eq!(text_of(&b, &page, "cv"), text_of(&a, &page, "cv"));
    consistent(&a);
    consistent(&b);
}

#[test]
fn a_task_made_on_another_device_keeps_valid_json() {
    // C1b read task text as inline Markdown: `\"` lost its backslash and `[` gained one.
    let dir = TempDir::new().unwrap();
    let t = r#"{"v":4,"title":"say \"hi\" [now]","status":"todo","tags":["a","b"],"subtasks":[{"id":"s1","title":"one *x*","done":false}]}"#;
    let (mut a, mut b, page) = pair(&dir, &[block("tk", "task", t)]);
    let want: Value = serde_json::from_str(t).unwrap();
    assert_eq!(value_of(&b, &page, "tk"), want);
    // Concurrent edits of the title and of a subtask merge.
    let mut va = want.clone();
    va["title"] = json!("say \"hi\" [now] please");
    a.update_block_text(&page, "tk", &va.to_string()).unwrap();
    let mut vb = want.clone();
    vb["subtasks"][0]["done"] = json!(true);
    vb["subtasks"].as_array_mut().unwrap().push(json!({"id":"s2","title":"two"}));
    b.update_block_text(&page, "tk", &vb.to_string()).unwrap();
    sync(&mut a, &mut b);
    converged(&a, &b, &page, &["tk"]);
    let got = value_of(&a, &page, "tk");
    assert_eq!(got["title"], json!("say \"hi\" [now] please"));
    assert_eq!(got["subtasks"][0]["done"], json!(true));
    assert_eq!(got["subtasks"][1]["id"], json!("s2"));
}

#[test]
fn table_cells_edited_on_two_devices_both_stay() {
    let dir = TempDir::new().unwrap();
    let t = r#"{"v":1,"cols":2,"cells":["a","b","c","d"]}"#;
    let (mut a, mut b, page) = pair(&dir, &[block("tb", "table", t)]);
    a.update_block_text(&page, "tb", r#"{"v":1,"cols":2,"cells":["A","b","c","d"]}"#).unwrap();
    b.update_block_text(&page, "tb", r#"{"v":1,"cols":2,"cells":["a","b","c","D"]}"#).unwrap();
    sync(&mut a, &mut b);
    converged(&a, &b, &page, &["tb"]);
    assert_eq!(value_of(&a, &page, "tb")["cells"], json!(["A", "b", "c", "D"]));
}

#[test]
fn local_writes_keep_the_editor_string() {
    let dir = TempDir::new().unwrap();
    let mut s = new_store(&dir, "a");
    let page = s.create_page(None, "P").unwrap().id;
    // Keys in an order nobody else would choose, spaces included.
    let t = "{ \"views\":[{\"type\":\"table\",\"id\":\"v\"}], \"properties\":[{\"name\":\"N\",\"id\":\"p\",\"type\":\"text\"}],\"rows\":[] }";
    s.insert_block(&page, None, None, &block("db", "database", t)).unwrap();
    assert_eq!(text_of(&s, &page, "db"), t);
    consistent(&s);
}

// ------------------------------------------------------------------ performance

#[test]
fn performance_of_a_cell_edit_and_a_node_move_on_big_blocks() {
    let dir = TempDir::new().unwrap();
    let mut s = new_store(&dir, "big");
    let page = s.create_page(None, "Big").unwrap().id;
    let mut d = Database::empty();
    d.rows = (0..5000).map(|i| {
        let mut r = row(&format!("r{i}"), &format!("row number {i}"));
        r.values.insert("p_status".into(), json!("Pendiente"));
        r.values.insert("p_date".into(), json!("2026-12-20"));
        r
    }).collect();
    let mut c = CanvasData::default();
    c.nodes = (0..2000).map(|i| node(&format!("n{i}"), (i % 50) as f64 * 250., &format!("note {i}"))).collect();
    let db_text = d.encode();
    let cv_text = c.encode();
    let t = Instant::now();
    s.insert_block(&page, None, None, &block("db", "database", &db_text)).unwrap();
    let db_first = t.elapsed();
    let t = Instant::now();
    s.insert_block(&page, Some("db"), None, &block("cv", "canvas", &cv_text)).unwrap();
    let cv_first = t.elapsed();
    let n = 40u32;
    let mut worst_db = Duration::ZERO;
    let t = Instant::now();
    for i in 0..n {
        d.rows[2500].values.insert("p_status".into(), json!(if i % 2 == 0 { "Hecho" } else { "En curso" }));
        let text = d.encode();
        let k = Instant::now();
        s.update_block_text(&page, "db", &text).unwrap();
        worst_db = worst_db.max(k.elapsed());
    }
    let _ = t;
    let mut total_db = Duration::ZERO;
    let mut crdt_db = Duration::ZERO;
    let mut crdt_cv = Duration::ZERO;
    let mut crdt_raw = Duration::ZERO;
    for i in 0..n {
        d.rows[2500].values.insert("p_title".into(), json!(format!("row number 2500 {i}")));
        let text = d.encode();
        let k = Instant::now();
        s.update_block_text(&page, "db", &text).unwrap();
        total_db += k.elapsed();
        crdt_db += s.crdt_last_flush();
        worst_db = worst_db.max(k.elapsed());
    }
    let mut worst_cv = Duration::ZERO;
    let mut total_cv = Duration::ZERO;
    for i in 0..n {
        c.nodes[1000].x += 10. + i as f64;
        let text = c.encode();
        let k = Instant::now();
        s.update_block_text(&page, "cv", &text).unwrap();
        total_cv += k.elapsed();
        crdt_cv += s.crdt_last_flush();
        worst_cv = worst_cv.max(k.elapsed());
    }
    // The same writes on a paragraph of the same size: what the store costs without the CRDT
    // structure (triggers, search index, history).
    let mut total_raw = Duration::ZERO;
    s.insert_block(&page, Some("cv"), None, &block("raw", "code", &db_text)).unwrap();
    let mut raw = db_text.clone();
    for i in 0..n {
        raw.push(if i % 2 == 0 { 'x' } else { 'y' });
        let k = Instant::now();
        s.update_block_text(&page, "raw", &raw).unwrap();
        total_raw += k.elapsed();
        crdt_raw += s.crdt_last_flush();
    }
    let (out_n, out_b) = s.crdt_outbox_stats().unwrap();
    eprintln!(
        "perf: database 5000 rows ({} KB): first write {:?}, cell edit avg {:?} (CRDT part {:?}) worst {:?}; canvas 2000 nodes ({} KB): first write {:?}, node move avg {:?} (CRDT part {:?}) worst {:?}; same-size code block keystroke avg {:?} (CRDT part {:?}); outbox {} entries {} bytes",
        db_text.len() / 1024,
        db_first,
        total_db / n,
        crdt_db / n,
        worst_db,
        cv_text.len() / 1024,
        cv_first,
        total_cv / n,
        crdt_cv / n,
        worst_cv,
        total_raw / n,
        crdt_raw / n,
        out_n,
        out_b
    );
    consistent(&s);
    // The CRDT step is what C1c adds and must stay well under a frame. The whole write path also rewrites
    // the block's full text in SQLite (481 KB here), which is wall-clock bound and varies with the machine
    // (CI runners are slower): it only gets a coarse guard against gross regressions.
    assert!(crdt_db / n < Duration::from_millis(16), "cell edit CRDT step took {:?}", crdt_db / n);
    assert!(crdt_cv / n < Duration::from_millis(16), "node move CRDT step took {:?}", crdt_cv / n);
    assert!(total_db / n < Duration::from_millis(60), "cell edit took {:?}", total_db / n);
    assert!(total_cv / n < Duration::from_millis(60), "node move took {:?}", total_cv / n);
}

#[test]
fn a_cell_a_card_and_a_subtask_set_twice_are_asked() {
    let dir = TempDir::new().unwrap();
    let (mut a, mut b, page) = pair(&dir, &[block("db", "database", &sample_db().encode()), block("tk", "task", TASK)]);
    let task = |s: &mut Store, f: &dyn Fn(&mut Value)| {
        let mut t = value_of(s, &page, "tk");
        f(&mut t);
        s.update_block_text(&page, "tk", &t.to_string()).unwrap();
    };
    edit_db(&mut a, &page, "db", |d| {
        d.rows[0].values.insert("p_status".into(), json!("Hecho"));
    });
    edit_db(&mut b, &page, "db", |d| {
        d.rows[0].values.insert("p_status".into(), json!("En curso"));
    });
    task(&mut a, &|t| {
        t["columnId"] = json!("doing");
        t["status"] = json!("in_progress");
        t["subtasks"][0]["dueDate"] = json!("2027-01-01");
    });
    task(&mut b, &|t| {
        t["columnId"] = json!("done");
        t["status"] = json!("done");
        t["title"] = json!("title");
        t["subtasks"][0]["dueDate"] = json!("2027-01-02");
    });
    sync(&mut a, &mut b);
    converged(&a, &b, &page, &["db", "tk"]);
    let c = a.crdt_conflicts().unwrap();
    let mut at: Vec<_> = c.iter().map(|c| (c.block_id.as_deref().unwrap(), c.item.as_deref(), c.field.as_deref().unwrap(), c.values.len())).collect();
    at.sort();
    assert_eq!(at, [("db", Some("rows/r1"), "p_status", 2), ("tk", None, "columnId", 2), ("tk", Some("subtasks/s1"), "dueDate", 2)]);
    let place = c.iter().find(|c| c.field.as_deref() == Some("columnId")).unwrap();
    assert!(place.values.iter().any(|v| v.value == json!({"columnId": "doing", "status": "in_progress"}) && v.here));
    // Column and status go together.
    let t = value_of(&a, &page, "tk");
    assert_eq!(t["columnId"] == "done", t["status"] == "done");
    // Typing in the title leaves the questions waiting; each choice settles one, on both sides.
    task(&mut a, &|t| t["title"] = json!("title!"));
    assert_eq!(a.crdt_conflicts().unwrap().len(), 3);
    for c in a.crdt_conflicts().unwrap() {
        let v = c.values.iter().find(|v| !v.shown).unwrap();
        assert!(a.resolve_value_conflict(c.id, &v.value).unwrap());
    }
    assert!(a.crdt_conflicts().unwrap().is_empty());
    sync(&mut a, &mut b);
    converged(&a, &b, &page, &["db", "tk"]);
    assert!(b.crdt_conflicts().unwrap().is_empty());
    let was = db_of(&a, &page, "db").row("r1").unwrap().values.get("p_status").cloned();
    // A row deleted with a question in it, and back with «undo».
    edit_db(&mut a, &page, "db", |d| {
        d.rows[0].values.insert("p_status".into(), json!("x"));
    });
    edit_db(&mut b, &page, "db", |d| {
        d.rows[0].values.insert("p_status".into(), json!("y"));
    });
    sync(&mut a, &mut b);
    assert_ne!(was, db_of(&a, &page, "db").row("r1").unwrap().values.get("p_status").cloned());
    let before = db_of(&a, &page, "db");
    edit_db(&mut a, &page, "db", |d| {
        d.rows.remove(0);
    });
    assert!(a.crdt_conflicts().unwrap().is_empty());
    edit_db(&mut a, &page, "db", |d| *d = before);
    assert_eq!(a.crdt_conflicts().unwrap().len(), 1);
    sync(&mut a, &mut b);
    converged(&a, &b, &page, &["db", "tk"]);
}

#[test]
fn several_values_of_a_cell_are_one_value() {
    let dir = TempDir::new().unwrap();
    let mut d0 = sample_db();
    d0.properties.push(Property::new("p_multi", "m", PropType::MultiSelect));
    d0.rows[0].values.insert("p_multi".into(), json!(["a"]));
    let (mut a, mut b, page) = pair(&dir, &[block("db", "database", &d0.encode())]);
    for (s, v) in [(&mut a, json!(["a", "b"])), (&mut b, json!(["a", "c"]))] {
        edit_db(s, &page, "db", |d| {
            d.rows[0].values.insert("p_multi".into(), v);
        });
    }
    sync(&mut a, &mut b);
    converged(&a, &b, &page, &["db"]);
    let v: Vec<Value> = a.crdt_conflicts().unwrap()[0].values.iter().map(|v| v.value.clone()).collect();
    assert!(v.contains(&json!(["a", "b"])) && v.contains(&json!(["a", "c"])));
    // The column goes: its question too.
    edit_db(&mut a, &page, "db", |d| d.properties.retain(|p| p.id != "p_multi"));
    assert!(a.crdt_conflicts().unwrap().is_empty());
    sync(&mut a, &mut b);
    assert!(b.crdt_conflicts().unwrap().is_empty());
    converged(&a, &b, &page, &["db"]);
}

// ------------------------------------------------------------------ random convergence

#[derive(Clone, Debug)]
enum Op {
    AddRow { at: u8 },
    DelRow { i: u8 },
    Cell { i: u8, prop: u8, v: u8 },
    Type { i: u8, pos: u8, ch: u8 },
    MoveRow { i: u8, j: u8 },
    AddProp,
    DelProp { i: u8 },
    MoveProp { i: u8, j: u8 },
    AddNode,
    DelNode { i: u8 },
    MoveNode { i: u8, dx: i8 },
    NodeText { i: u8, pos: u8, ch: u8 },
    AddEdge { i: u8, j: u8 },
    DelEdge { i: u8 },
    Task { field: u8, v: u8 },
}

#[derive(Clone, Debug)]
enum Step {
    Do(u8, Op),
    Sync(u8, u8),
}

fn op() -> impl Strategy<Value = Op> {
    let b = any::<u8>;
    prop_oneof![
        3 => b().prop_map(|at| Op::AddRow { at }),
        2 => b().prop_map(|i| Op::DelRow { i }),
        4 => (b(), b(), b()).prop_map(|(i, prop, v)| Op::Cell { i, prop, v }),
        4 => (b(), b(), b()).prop_map(|(i, pos, ch)| Op::Type { i, pos, ch }),
        2 => (b(), b()).prop_map(|(i, j)| Op::MoveRow { i, j }),
        1 => Just(Op::AddProp),
        1 => b().prop_map(|i| Op::DelProp { i }),
        1 => (b(), b()).prop_map(|(i, j)| Op::MoveProp { i, j }),
        2 => Just(Op::AddNode),
        2 => b().prop_map(|i| Op::DelNode { i }),
        3 => (b(), any::<i8>()).prop_map(|(i, dx)| Op::MoveNode { i, dx }),
        3 => (b(), b(), b()).prop_map(|(i, pos, ch)| Op::NodeText { i, pos, ch }),
        2 => (b(), b()).prop_map(|(i, j)| Op::AddEdge { i, j }),
        1 => b().prop_map(|i| Op::DelEdge { i }),
        4 => (b(), b()).prop_map(|(field, v)| Op::Task { field, v }),
    ]
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        3 => (0u8..3, op()).prop_map(|(i, o)| Step::Do(i, o)),
        1 => (0u8..3, 0u8..3).prop_map(|(a, b)| Step::Sync(a, b)),
    ]
}

fn type_into(s: &str, pos: u8, ch: u8) -> String {
    let mut c: Vec<char> = s.chars().collect();
    if ch % 4 == 0 && !c.is_empty() {
        c.remove(pos as usize % c.len());
    } else {
        let at = if c.is_empty() { 0 } else { pos as usize % (c.len() + 1) };
        c.insert(at, (b'a' + ch % 26) as char);
    }
    c.into_iter().collect()
}

fn apply(s: &mut Store, page: &str, dev: usize, op: &Op, n: &mut usize) {
    *n += 1;
    let fresh = format!("{dev}_{n}");
    match op {
        Op::AddRow { at } => edit_db(s, page, "db", |d| {
            let at = *at as usize % (d.rows.len() + 1);
            d.rows.insert(at, row(&format!("r{fresh}"), "new"));
        }),
        Op::DelRow { i } => edit_db(s, page, "db", |d| {
            if !d.rows.is_empty() {
                let i = *i as usize % d.rows.len();
                d.rows.remove(i);
            }
        }),
        Op::Cell { i, prop, v } => edit_db(s, page, "db", |d| {
            if !d.rows.is_empty() {
                let i = *i as usize % d.rows.len();
                let p = d.properties[*prop as usize % d.properties.len()].id.clone();
                d.rows[i].values.insert(p, json!(["A", "B", "C"][*v as usize % 3]));
            }
        }),
        Op::Type { i, pos, ch } => edit_db(s, page, "db", |d| {
            if !d.rows.is_empty() {
                let i = *i as usize % d.rows.len();
                let cur = d.rows[i].values.get("p_title").and_then(Value::as_str).unwrap_or("").to_string();
                d.rows[i].values.insert("p_title".into(), json!(type_into(&cur, *pos, *ch)));
            }
        }),
        Op::MoveRow { i, j } => edit_db(s, page, "db", |d| {
            if d.rows.len() > 1 {
                let r = d.rows.remove(*i as usize % d.rows.len());
                let j = *j as usize % (d.rows.len() + 1);
                d.rows.insert(j, r);
            }
        }),
        Op::AddProp => edit_db(s, page, "db", |d| d.properties.push(Property::new(&format!("p{fresh}"), "col", PropType::Select))),
        Op::DelProp { i } => edit_db(s, page, "db", |d| {
            // The title column stays (the app never deletes the first property).
            if d.properties.len() > 1 {
                let i = 1 + *i as usize % (d.properties.len() - 1);
                d.properties.remove(i);
            }
        }),
        Op::MoveProp { i, j } => edit_db(s, page, "db", |d| {
            if d.properties.len() > 2 {
                let k = d.properties.len() - 1;
                let p = d.properties.remove(1 + *i as usize % k);
                d.properties.insert(1 + *j as usize % k, p);
            }
        }),
        Op::AddNode => edit_cv(s, page, "cv", |d| d.nodes.push(node(&format!("n{fresh}"), 0., "new"))),
        Op::DelNode { i } => edit_cv(s, page, "cv", |d| {
            if !d.nodes.is_empty() {
                let id = d.nodes.remove(*i as usize % d.nodes.len()).id;
                d.edges.retain(|e| e.from_node_id != id && e.to_node_id != id);
            }
        }),
        Op::MoveNode { i, dx } => edit_cv(s, page, "cv", |d| {
            if !d.nodes.is_empty() {
                let i = *i as usize % d.nodes.len();
                d.nodes[i].x += *dx as f64;
                d.viewport_x += 1.;
            }
        }),
        Op::NodeText { i, pos, ch } => edit_cv(s, page, "cv", |d| {
            if !d.nodes.is_empty() {
                let i = *i as usize % d.nodes.len();
                d.nodes[i].text = type_into(&d.nodes[i].text, *pos, *ch);
            }
        }),
        Op::AddEdge { i, j } => edit_cv(s, page, "cv", |d| {
            if d.nodes.len() > 1 {
                let a = d.nodes[*i as usize % d.nodes.len()].id.clone();
                let b = d.nodes[*j as usize % d.nodes.len()].id.clone();
                d.edges.push(Edge::new(format!("e{fresh}"), a, b, EdgeStyle::Arrow));
            }
        }),
        Op::Task { field, v } => {
            let mut t: Value = serde_json::from_str(&text_of(s, page, "tk")).unwrap();
            let o = t.as_object_mut().unwrap();
            let v = *v as usize % 4;
            match field % 5 {
                0 => {
                    let col = ["todo", "doing", "done", "todo"][v];
                    o.insert("columnId".into(), json!(col));
                    o.insert("status".into(), json!(["todo", "in_progress", "done", "todo"][v]));
                }
                1 if v == 0 => {
                    o.shift_remove("dueDate");
                }
                1 => {
                    o.insert("dueDate".into(), json!(format!("2026-12-0{v}")));
                }
                2 => {
                    o.insert("tags".into(), json!(vec!["x"; v]));
                }
                3 => {
                    o["subtasks"][0]["dueDate"] = json!(format!("2027-01-0{v}"));
                }
                _ => {
                    let was = o["title"].as_str().unwrap_or("").to_string();
                    o.insert("title".into(), json!(type_into(&was, *field, v as u8 + 1)));
                }
            }
            s.update_block_text(page, "tk", &t.to_string()).unwrap();
        }
        Op::DelEdge { i } => edit_cv(s, page, "cv", |d| {
            if !d.edges.is_empty() {
                d.edges.remove(*i as usize % d.edges.len());
            }
        }),
    }
}

const TASK: &str = r#"{"v":4,"title":"t","status":"todo","columnId":"todo","subtasks":[{"id":"s1","title":"sub","status":"todo"}]}"#;

fn check_all(s: &[Store], page: &str) -> Result<(), String> {
    for x in s {
        let bad = x.check_crdt_consistency().unwrap();
        if !bad.is_empty() {
            return Err(format!("{bad:?}"));
        }
        if Database::parse(&text_of(x, page, "db")).is_none() {
            return Err("database text no longer a database".into());
        }
        if let Err(e) = CanvasData::parse(&text_of(x, page, "cv")) {
            return Err(format!("canvas text no longer a canvas: {e}"));
        }
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 48, max_shrink_iters: 300, .. ProptestConfig::default() })]
    #[test]
    fn three_devices_converge_on_databases_and_canvases(steps in proptest::collection::vec(step(), 1..50)) {
        let dir = TempDir::new().unwrap();
        let mut s: Vec<Store> = (0..3).map(|i| new_store(&dir, &format!("s{i}"))).collect();
        let page = s[0].create_page(None, "start").unwrap().id;
        s[0].insert_block(&page, None, None, &block("db", "database", &sample_db().encode())).unwrap();
        s[0].insert_block(&page, Some("db"), None, &block("cv", "canvas", &sample_cv().encode())).unwrap();
        s[0].insert_block(&page, Some("cv"), None, &block("tk", "task", TASK)).unwrap();
        let bytes = s[0].crdt_export_all().unwrap();
        s[1].crdt_import(&bytes).unwrap();
        s[2].crdt_import(&bytes).unwrap();
        let mut n = 0;
        for st in &steps {
            match st {
                Step::Do(i, o) => apply(&mut s[*i as usize], &page, *i as usize, o, &mut n),
                Step::Sync(a, b) if a != b => {
                    let bytes = s[*a as usize].crdt_export_all().unwrap();
                    let rep = s[*b as usize].crdt_import(&bytes).unwrap();
                    prop_assert!(rep.rejected.is_empty());
                }
                Step::Sync(..) => {}
            }
            if let Err(e) = check_all(&s, &page) {
                prop_assert!(false, "after {:?}: {}", st, e);
            }
        }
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
        // Everyone lists the same conflicts.
        let list = |x: &Store| {
            let mut v: Vec<_> = x.crdt_conflicts().unwrap().into_iter().map(|c| (c.block_id, c.item, c.field, c.values.iter().map(|v| (v.value.to_string(), v.shown)).collect::<Vec<_>>())).collect();
            v.sort();
            v
        };
        let l0 = list(&s[0]);
        for x in &s[1..] {
            prop_assert_eq!(&list(x), &l0);
        }
        // Two people settle them at once, each their way. A choice inside a row the other one deletes is a
        // conflict of its own: one more round.
        let settle = |s: &mut Store, mut keep: bool| {
            for c in s.crdt_conflicts().unwrap() {
                match (c.values.first(), c.values.last()) {
                    (Some(a), Some(b)) => s.resolve_value_conflict(c.id, if keep { &a.value } else { &b.value }).unwrap(),
                    _ => s.resolve_conflict(c.id, if keep { Resolution::Keep } else { Resolution::Delete }).unwrap(),
                };
                keep = !keep;
            }
        };
        settle(&mut s[0], true);
        settle(&mut s[1], false);
        exchange(&mut s);
        for _ in 0..3 {
            settle(&mut s[2], true);
            exchange(&mut s);
        }
        for x in &s {
            prop_assert!(x.crdt_conflicts().unwrap().is_empty());
        }
        if let Err(e) = check_all(&s, &page) {
            prop_assert!(false, "at the end: {}", e);
        }
        let d0 = s[0].crdt_digest().unwrap();
        for x in &s[1..] {
            for id in ["db", "cv", "tk"] {
                prop_assert_eq!(value_of(x, &page, id), value_of(&s[0], &page, id));
            }
            prop_assert_eq!(&x.crdt_digest().unwrap(), &d0);
        }
    }
}
