use super::*;
use std::io::{BufRead, BufReader};
use std::net::TcpListener;
use std::sync::{Arc, atomic::AtomicUsize};

const HOME: &str = "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaa1";
const KID: &str = "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaa2";
const HIDDEN: &str = "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaa3";
const LOST: &str = "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaa4";
const BLOCK: &str = "cccccccc-cccc-cccc-cccc-ccccccccccc1";
const DB: &str = "dddddddd-dddd-dddd-dddd-ddddddddddd1";
const DS: &str = "dddddddd-dddd-dddd-dddd-ddddddddddd2";
const ROW: &str = "bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbb1";
const ROW2: &str = "bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbb2";
const VIEW: &str = "ffffffff-ffff-ffff-ffff-fffffffffff1";
/// Shows the tasks somewhere else: only views.
const LINK: &str = "dddddddd-dddd-dddd-dddd-ddddddddddd3";
const VIEW2: &str = "ffffffff-ffff-ffff-ffff-fffffffffff2";
const ANA: &str = "eeeeeeee-eeee-eeee-eeee-eeeeeeeeeee1";

/// A small Notion. Every request is counted; `comments: false` is a permission without them.
struct Fake {
    base: String,
    asked: Arc<Mutex<Vec<String>>>,
    /// The permission stops being good after this many questions.
    good: Arc<AtomicUsize>,
}

fn title(t: &str) -> Value {
    json!({"title": {"id": "title", "type": "title", "title": [{"type": "text", "plain_text": t, "annotations": {}}]}})
}

fn fake(comments: bool) -> Fake {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    let asked = Arc::new(Mutex::new(Vec::new()));
    let good = Arc::new(AtomicUsize::new(usize::MAX));
    let (b, a, g) = (base.clone(), asked.clone(), good.clone());
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let (b, a, g) = (b.clone(), a.clone(), g.clone());
            std::thread::spawn(move || {
            let mut r = BufReader::new(s);
            loop {
                let mut line = String::new();
                if r.read_line(&mut line).unwrap_or(0) == 0 {
                    break;
                }
                let mut p = line.split_whitespace();
                let (method, path) = (p.next().unwrap_or("").to_string(), p.next().unwrap_or("").to_string());
                let (mut len, mut key, mut version) = (0, None, false);
                loop {
                    let mut h = String::new();
                    r.read_line(&mut h).unwrap();
                    let h = h.trim();
                    if h.is_empty() {
                        break;
                    }
                    let (k, v) = h.split_once(':').unwrap();
                    match k.to_ascii_lowercase().as_str() {
                        "content-length" => len = v.trim().parse().unwrap(),
                        "authorization" => key = Some(v.trim().to_string()),
                        "notion-version" => version = v.trim() == VERSION,
                        _ => {}
                    }
                }
                let mut body = vec![0; len];
                r.read_exact(&mut body).unwrap();
                let body: Value = serde_json::from_slice(&body).unwrap_or_default();
                let n = {
                    let mut a = a.lock().unwrap();
                    a.push(format!("{method} {path}"));
                    a.iter().filter(|x| **x == format!("{method} {path}")).count()
                };
                let (status, extra, out) = if path.starts_with("/files/") {
                    // The permission is never sent to where the files are.
                    assert_eq!(key, None);
                    if path.contains("gone") { (403, "", b"no".to_vec()) } else if path.contains("pic") { (200, "", b"\x89PNG\r\n\x1a\nx".to_vec()) } else { (200, "", b"file".to_vec()) }
                } else {
                    assert!(version);
                    let ok = key.as_deref() == Some("Bearer good") && a.lock().unwrap().len() <= g.load(Ordering::Relaxed);
                    let (s, e, v) = if ok { answer(&b, &method, &path, &body, n, comments) } else { (401, "", json!({"code": "unauthorized"})) };
                    (s, e, v.to_string().into_bytes())
                };
                let s = r.get_mut();
                let head = format!("HTTP/1.1 {status} x\r\ncontent-length: {}\r\n{extra}\r\n", out.len());
                if s.write_all(head.as_bytes()).and_then(|()| s.write_all(&out)).is_err() {
                    break;
                }
            }
            });
        }
    });
    Fake { base, asked, good }
}

fn list(v: Value) -> Value {
    json!({"results": v, "has_more": false, "next_cursor": null})
}

fn answer(base: &str, method: &str, path: &str, body: &Value, times: usize, comments: bool) -> (u16, &'static str, Value) {
    let away = base.replace("127.0.0.1", "localhost");
    let (path, query) = path.split_once('?').unwrap_or((path, ""));
    let page = |id: &str, t: &str, parent: Value| json!({"object": "page", "id": id, "parent": parent, "properties": title(t)});
    let row = |id: &str, t: &str| json!({"object": "page", "id": id, "parent": {"type": "data_source_id", "data_source_id": DS, "database_id": DB}, "created_time": "2026-01-01T00:00:00.000Z", "properties": {
        "Name": title(t)["title"], "Rel": {"id": "re", "type": "relation", "relation": [{"id": HOME}], "has_more": id == ROW},
        "Who": {"id": "%3Awh", "type": "people", "people": [{"id": ANA}]},
        "Doc": {"id": "do", "type": "files", "files": [{"name": "a.pdf", "type": "file", "file": {"url": format!("{base}/files/a?X-Amz-Signature=1")}}]},
    }});
    let v = match (method, path) {
        ("GET", "/v1/users/me") => json!({"bot": {"workspace_name": "Casa"}}),
        ("POST", "/v1/search") if body["filter"]["value"] == "data_source" => list(json!([{"object": "data_source", "id": DS, "title": [{"plain_text": "Tareas"}], "parent": {"type": "database_id", "database_id": DB}, "database_parent": {"type": "page_id", "page_id": HOME}}])),
        // Busy at first, then in two parts.
        ("POST", "/v1/search") if times == 1 => return (429, "retry-after: 1\r\n", json!({"code": "rate_limited"})),
        ("POST", "/v1/search") if body["start_cursor"].is_null() => json!({"results": [page(HOME, "Inicio", json!({"type": "workspace", "workspace": true})), page(KID, "Hija", json!({"type": "block_id", "block_id": BLOCK}))], "has_more": true, "next_cursor": "c2"}),
        ("POST", "/v1/search") => {
            assert_eq!(body["start_cursor"], "c2");
            list(json!([page(HIDDEN, "Suelta", json!({"type": "workspace", "workspace": true})), row(ROW, "Fila")]))
        }
        ("GET", p) if p == format!("/v1/blocks/{BLOCK}") => json!({"id": BLOCK, "parent": {"type": "page_id", "page_id": HOME}}),
        ("GET", p) if p == format!("/v1/pages/{HOME}") => {
            let mut v = page(HOME, "Inicio", json!({"workspace": true}));
            v["icon"] = json!({"type": "file", "file": {"url": format!("{base}/files/icon.png?X-Amz-Signature=9")}});
            v
        }
        ("GET", p) if p == format!("/v1/pages/{KID}") => page(KID, "Hija", json!({"page_id": HOME})),
        ("GET", p) if p == format!("/v1/pages/{HIDDEN}") => page(HIDDEN, "Suelta", json!({"workspace": true})),
        ("GET", p) if p == format!("/v1/pages/{ROW}") => row(ROW, "Fila"),
        ("GET", p) if p == format!("/v1/pages/{ROW2}") => row(ROW2, "Otra"),
        ("GET", p) if p == format!("/v1/pages/{HOME}/markdown") => {
            assert!(query.contains("markdown_version=v2"));
            json!({"truncated": true, "unknown_block_ids": [BLOCK], "markdown": format!("Hola <mention url=\"user://{ANA}\" />\n\n![x]({base}/files/foto.png?X-Amz-Signature=3)\n![y]({base}/files/gone.png?X-Amz-Signature=3)\n![z]({away}/files/pic?w=1)\n![z]({away}/files/page.png)\n![z]({away}/files/gone.png)\n\n- uno\n\n  <unknown url=\"https://www.notion.so/x#{}\" alt=\"toggle\" />", plain_id(BLOCK))})
        }
        ("GET", p) if p == format!("/v1/pages/{BLOCK}/markdown") => json!({"truncated": false, "markdown": format!("<page url=\"https://www.notion.so/{}\">Hija</page>\n<page url=\"https://www.notion.so/{}\">Cerrada</page>\n<database url=\"https://www.notion.so/{}\" inline=\"true\">Tareas</database>", plain_id(KID), plain_id(LOST), plain_id(DB))}),
        // Broken the first time.
        ("GET", p) if p == format!("/v1/pages/{KID}/markdown") && times == 1 => return (502, "", json!({})),
        ("GET", p) if p == format!("/v1/pages/{ROW}/markdown") => json!({"truncated": false, "markdown": format!("<database url=\"https://www.notion.so/{}\">Tareas</database>", plain_id(LINK))}),
        ("GET", p) if p.ends_with("/markdown") => json!({"truncated": false, "markdown": "Texto"}),
        ("GET", "/v1/comments") if !comments => return (403, "", json!({"code": "restricted_resource"})),
        ("GET", "/v1/comments") if query.contains(HOME) => list(json!([{"discussion_id": BLOCK, "created_time": "2026-01-01T10:00:00.000Z", "created_by": {"id": ANA}, "rich_text": [{"plain_text": "Bien", "annotations": {}}]}])),
        ("GET", "/v1/comments") => list(json!([])),
        ("GET", p) if p == format!("/v1/users/{ANA}") => json!({"id": ANA, "name": "Ana"}),
        ("GET", p) if p == format!("/v1/databases/{DB}") => json!({"id": DB, "title": [{"plain_text": "Tareas"}], "data_sources": [{"id": DS, "name": "Tareas"}]}),
        ("GET", p) if p == format!("/v1/databases/{LINK}") => json!({"id": LINK, "title": [], "data_sources": []}),
        ("GET", p) if p == format!("/v1/data_sources/{DS}") => json!({"id": DS, "parent": {"type": "database_id", "database_id": DB}, "properties": {
            "Name": {"id": "title", "type": "title", "title": {}}, "Rel": {"id": "re", "type": "relation", "relation": {"data_source_id": "x"}},
            "Who": {"id": "%3Awh", "type": "people", "people": {}}, "Doc": {"id": "do", "type": "files", "files": {}}}}),
        // Of the rows, only what is asked for.
        ("POST", p) if p == format!("/v1/data_sources/{DS}/query") => {
            let asked: Vec<String> = url::form_urlencoded::parse(query.as_bytes()).filter(|(k, _)| k == "filter_properties").map(|(_, v)| v.into_owned()).collect();
            let mut rows = json!([row(ROW, "Fila"), row(ROW2, "Otra")]);
            for r in rows.as_array_mut().unwrap() {
                r["properties"].as_object_mut().unwrap().retain(|n, p| n == "Name" || asked.contains(&folio_interop::names::decode_percent(p["id"].as_str().unwrap())));
            }
            list(rows)
        }
        ("GET", p) if p == format!("/v1/pages/{ROW}/properties/re") => list(json!([{"type": "relation", "relation": {"id": HOME}}, {"type": "relation", "relation": {"id": KID}}])),
        ("GET", "/v1/views") if query.contains(LINK) => list(json!([{"object": "view", "id": VIEW2}])),
        ("GET", p) if p == format!("/v1/views/{VIEW2}") => json!({"id": VIEW2, "name": "Tablero", "type": "gallery", "data_source_id": DS}),
        ("GET", "/v1/views") => list(json!([{"object": "view", "id": VIEW}])),
        ("GET", p) if p == format!("/v1/views/{VIEW}") => json!({"id": VIEW, "name": "Lista", "type": "list", "data_source_id": DS}),
        _ => return (404, "", json!({"code": "object_not_found"})),
    };
    (200, "", v)
}

fn count(f: &Fake, what: &str) -> usize {
    f.asked.lock().unwrap().iter().filter(|a| a.contains(what)).count()
}

fn everything(i: &Inventory) -> Choice {
    Choice { space: "Casa".into(), top: i.top.iter().map(|t| (t.id.clone(), t.database)).collect(), all: true, sections: false }
}

#[test]
fn a_workspace_is_read_whole_and_goes_into_a_notebook() {
    let f = fake(true);
    let n = Notion::new(&f.base, " good\n");
    let run = Run::default();
    assert_eq!(n.who(&run).unwrap(), "Casa");
    let i = n.inventory(&run, &|_| {}).unwrap();
    // The page in a block of another is under it, and so is the table with its row.
    assert_eq!(i.top.iter().map(|t| (t.title.as_str(), t.pages)).collect::<Vec<_>>(), [("Inicio", 4), ("Suelta", 1)]);
    assert_eq!((i.pages, i.databases), (4, 1));

    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("notion");
    begin(&dir, &everything(&i)).unwrap();
    assert_eq!(left(&dir), Some(everything(&i)));
    copy(&n, &dir, &run).unwrap();
    let s = run.seen();
    assert_eq!((s.pages, s.databases, s.files, s.left, s.closed), (5, 1, 4, 0, 1));
    let db = load(&dir.join(format!("db/{}.json", plain_id(DB)))).unwrap();
    assert_eq!(db["sources"][0]["rows"][0]["properties"]["Rel"]["relation"].as_array().unwrap().len(), 2);
    assert_eq!(db["views"][0]["name"], "Lista");

    let mut store = folio_store::Store::create(tmp.path().join("n.folio"), Default::default()).unwrap();
    let r = folio_interop::notion_api::import(&mut store, &dir, false, Some(tmp.path()), &Default::default()).unwrap();
    let tree = store.page_tree().unwrap();
    let shape: Vec<(usize, &str)> = tree.iter().map(|e| (e.depth as usize, e.meta.title.as_str())).collect();
    assert_eq!(shape, [(0, "Inicio"), (1, "Hija"), (1, "Tareas"), (2, "Fila"), (2, "Otra"), (0, "Suelta")]);
    assert_eq!((r.databases, r.attachments), (1, 4));
    let home = store.load_blocks(&tree[0].meta.id).unwrap();
    assert!(home[0].text.contains("@Ana"), "{}", home[0].text);
    // The page that shows them somewhere else has the same table.
    let row = store.load_blocks(&tree[3].meta.id).unwrap().into_iter().find(|b| b.kind == "database").unwrap();
    let same = home.iter().find(|b| b.kind == "database").unwrap();
    assert_eq!(same.text, row.text);
    assert!(row.text.contains("Tablero"));
    let last = home.last().unwrap();
    assert!(last.text.starts_with("**Ana**") && last.text.ends_with("Bien"), "{}", last.text);
}

#[test]
fn it_goes_on_where_it_was() {
    let f = fake(false);
    let n = Notion::new(&f.base, "good");
    let run = Run::default();
    let tmp = tempfile::tempdir().unwrap();
    let c = Choice { space: "Casa".into(), top: vec![(plain_id(HOME), false)], all: false, sections: false };
    begin(tmp.path(), &c).unwrap();
    // The permission expires after the first page.
    f.good.store(f.asked.lock().unwrap().len() + 14, Ordering::Relaxed);
    assert_eq!(copy(&n, tmp.path(), &run), Err(Stop::Refused));
    let before = run.seen().pages + run.seen().databases;
    assert!(before > 0 && !tmp.path().join("space.json").exists());
    f.good.store(usize::MAX, Ordering::Relaxed);
    copy(&n, tmp.path(), &run).unwrap();
    assert_eq!((run.seen().pages, run.seen().databases), (4, 1));
    // Each once, and the comments asked for only until Notion said no.
    assert_eq!(count(&f, &format!("/v1/pages/{HOME}/markdown")), 1);
    assert_eq!(count(&f, "/files/icon.png"), 1);
    assert!(count(&f, "/v1/comments") <= 2);
    // A page that was not chosen does not come.
    assert!(!tmp.path().join(format!("pages/{}.json", plain_id(HIDDEN))).exists());
}

#[test]
fn stopping_and_a_bad_permission_are_told_apart() {
    let f = fake(true);
    let run = Run::default();
    assert_eq!(Notion::new(&f.base, "bad").who(&run), Err(Stop::Refused));
    assert_eq!(Notion::new("http://127.0.0.1:1", "good").who(&run), Err(Stop::Offline));
    run.stop.store(true, Ordering::Relaxed);
    assert_eq!(Notion::new(&f.base, "good").who(&run), Err(Stop::Asked));
}

#[test]
fn only_files_of_notion_are_fetched() {
    for u in ["https://prod-files-secure.s3.us-west-2.amazonaws.com/a/b/c.png?X-Amz-Algorithm=x&X-Amz-Signature=1", "https://file.notion.so/f/a.png", "https://img.notionusercontent.com/a.png"] {
        assert!(notions(u), "{u}");
    }
    for u in ["https://example.com/a.png", "https://images.unsplash.com/x?w=1", "file:///etc/passwd?X-Amz-Signature=1", "https://notion.so.example.com/a", "x"] {
        assert!(!notions(u), "{u}");
    }
    assert_eq!(put_in("- a\n\n  <unknown a=\"1\" />\nb", "<unknown a=\"1\" />", "x\n\ny\n"), "- a\n\n  x\n  \n  y\nb");
}
