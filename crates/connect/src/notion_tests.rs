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

/// A page with everything that its Markdown says by halves, and what is in it.
const ODD: &str = "a0000000-0000-0000-0000-000000000001";
const SHEET: &str = "a0000000-0000-0000-0000-000000000002";
const FORM: &str = "b0000000-0000-0000-0000-000000000001";
const BUTTON: &str = "b0000000-0000-0000-0000-000000000002";
const PREVIEW: &str = "b0000000-0000-0000-0000-000000000003";
const DRIVE: &str = "b0000000-0000-0000-0000-000000000004";
const TEMPLATE: &str = "b0000000-0000-0000-0000-000000000005";
const CRUMBS: &str = "b0000000-0000-0000-0000-000000000006";
const LOST_FORM: &str = "b0000000-0000-0000-0000-000000000007";
const DB2: &str = "d0000000-0000-0000-0000-000000000001";
const DS2: &str = "d0000000-0000-0000-0000-000000000002";
const DEAL: &str = "d0000000-0000-0000-0000-000000000003";
const BOB: &str = "e0000000-0000-0000-0000-000000000001";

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
                let (mut len, mut key, mut version, mut agent) = (0, None, false, String::new());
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
                        "user-agent" => agent = v.trim().to_string(),
                        "referer" => panic!("nobody is told where from"),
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
                    let png = b"\x89PNG\r\n\x1a\nx".to_vec();
                    if path.contains("sig=old") || path.contains("closed") {
                        (403, "", b"no".to_vec())
                    } else if path.contains("shy") {
                        if agent.starts_with("Mozilla/") { (200, "", png) } else { (403, "", Vec::new()) }
                    } else if path.contains("logo") {
                        (200, "", b"<?xml version=\"1.0\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"8\" height=\"4\"><rect width=\"8\" height=\"4\"/></svg>".to_vec())
                    } else if path.contains("avif") {
                        (200, "", b"\0\0\0\x20ftypavif".to_vec())
                    } else if path.contains("missing") {
                        (404, "", b"<html>".to_vec())
                    } else if path.contains("sorry") {
                        (200, "", b"\n<!DOCTYPE html><p>".to_vec())
                    } else if path.contains("moved") {
                        (302, "location: /files/pic\r\n", Vec::new())
                    } else if path.contains("empty") {
                        (200, "", Vec::new())
                    } else if path.contains("gone") { (403, "", b"no".to_vec()) } else if path.contains("pic") { (200, "", b"\x89PNG\r\n\x1a\nx".to_vec()) } else { (200, "", b"file".to_vec()) }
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
    let unknown = |id: &str, alt: &str| format!("<unknown url=\"https://www.notion.so/{}#{}\" alt=\"{alt}\" />", plain_id(ODD), plain_id(id));
    let unsupported = |id: &str, kind: &str| json!({"object": "block", "id": id, "type": "unsupported", "has_children": false, "unsupported": {"block_type": kind}});
    let words = |t: &str| json!([{"type": "text", "plain_text": t, "annotations": {}}]);
    // The addresses read the first time are too old by now.
    let sig = if times == 1 { "X-Amz-Signature=1&sig=old" } else { "X-Amz-Signature=2" };
    let deal = |sig: &str| json!({"object": "page", "id": DEAL, "created_by": {"object": "user", "id": BOB}, "properties": {
        "Name": title("Trato")["title"], "Doc": {"id": "do", "type": "files", "files": [{"name": "contrato.pdf", "type": "file", "file": {"url": format!("{base}/files/c/contrato.pdf?{sig}")}}, {"name": "perdido.pdf", "type": "file", "file": {"url": format!("{base}/files/c/closed.pdf?{sig}")}}]},
        "Who": {"id": "wh", "type": "people", "people": [{"object": "user", "id": ANA, "name": "Ana", "type": "person", "person": {"email": "ana@example.com"}}]}}});
    let v = match (method, path) {
        ("GET", p) if p == format!("/v1/pages/{ODD}") => {
            let mut v = page(ODD, "Rara", json!({"workspace": true}));
            v["created_by"] = json!({"object": "user", "id": BOB});
            v
        }
        ("GET", p) if p == format!("/v1/pages/{ODD}/markdown") => json!({"truncated": false, "markdown": Value::from([
            unknown(FORM, "form"), unknown(BUTTON, "button"), unknown(PREVIEW, "link_preview"), unknown(DRIVE, "drive"), unknown(TEMPLATE, "template"), unknown(CRUMBS, "breadcrumb"), unknown(LOST_FORM, "form"),
            format!("![logo]({away}/files/logo.svg)"), format!("![shy]({away}/files/shy.png)"), format!("![closed]({away}/files/closed.png)"), format!("![avif]({away}/files/avif)"),
            format!("![missing]({away}/files/missing.png)"), format!("![sorry]({away}/files/sorry.png)"), format!("![moved]({away}/files/moved.png)"),
            format!("`![code]({away}/files/missing-code.png)`"),
            format!("![par]({base}/files/p/foto%20(1).png?pic&{sig})"),
            format!("<pdf source=\"{base}/files/b/libro.pdf?{}\">Libro</pdf>", sig.replace('&', "&amp;")),
            format!("<file source=\"{base}/files/e/empty.txt?{}\"></file>", sig.replace('&', "&amp;")),
            format!("<file source=\"attachment:x:informe.pdf\" url=\"https://www.notion.so/{}\">Informe</file>", plain_id(SHEET)),
            "<file source=\"attachment:y:nada.pdf\"></file>".to_string(),
        ].join("\n\n"))}),
        ("GET", p) if p == format!("/v1/pages/{SHEET}/markdown") => json!({"truncated": false, "markdown": format!("<file source=\"{base}/files/s/informe.pdf?X-Amz-Signature=5\">Informe</file>")}),
        ("GET", p) if p == format!("/v1/blocks/{FORM}") => unsupported(FORM, "form"),
        ("GET", p) if p == format!("/v1/blocks/{LOST_FORM}") => unsupported(LOST_FORM, "form"),
        ("GET", p) if p == format!("/v1/blocks/{BUTTON}") => unsupported(BUTTON, "button"),
        ("GET", p) if p == format!("/v1/blocks/{DRIVE}") => {
            let mut v = unsupported(DRIVE, "drive");
            v["unsupported"]["url"] = json!("https://drive.google.com/file/d/1");
            v
        }
        ("GET", p) if p == format!("/v1/blocks/{PREVIEW}") => json!({"id": PREVIEW, "type": "link_preview", "link_preview": {"url": "https://github.com/a/b/pull/1"}}),
        ("GET", p) if p == format!("/v1/blocks/{CRUMBS}") => json!({"id": CRUMBS, "type": "breadcrumb", "breadcrumb": {}}),
        ("GET", p) if p == format!("/v1/blocks/{TEMPLATE}") => json!({"id": TEMPLATE, "type": "template", "has_children": true, "template": {"rich_text": words("Añadir *otra*")}}),
        ("GET", p) if p == format!("/v1/blocks/{TEMPLATE}/children") => list(json!([
            {"id": BLOCK, "type": "to_do", "to_do": {"rich_text": words("Llamar"), "checked": false}},
            {"id": BLOCK, "type": "bulleted_list_item", "bulleted_list_item": {"rich_text": words("- punto")}},
            {"id": BLOCK, "type": "code", "code": {"rich_text": words("a\n\nb"), "language": "rust"}}])),
        ("GET", p) if p == format!("/v1/blocks/{ODD}/children") => list(json!([])),
        ("GET", p) if p == format!("/v1/views/{FORM}") => json!({"id": FORM, "name": "Alta", "type": "form", "parent": {"type": "database_id", "database_id": DB2}, "data_source_id": DS2}),
        ("GET", p) if p == format!("/v1/databases/{DB2}") => json!({"id": DB2, "title": words("Tratos"), "data_sources": [{"id": DS2}]}),
        ("GET", p) if p == format!("/v1/data_sources/{DS2}") => json!({"id": DS2, "parent": {"type": "database_id", "database_id": DB2}, "properties": {
            "Name": {"id": "title", "type": "title", "title": {}}, "Doc": {"id": "do", "type": "files", "files": {}}, "Who": {"id": "wh", "type": "people", "people": {}},
            "Rel": {"id": "re", "type": "relation", "relation": {"data_source_id": DS}}, "Sum": {"id": "su", "type": "rollup", "rollup": {"relation_property_name": "Rel", "rollup_property_name": "Name", "function": "count"}}}}),
        ("POST", p) if p == format!("/v1/data_sources/{DS2}/query") => list(json!([deal("X-Amz-Signature=1&sig=old")])),
        ("GET", p) if p == format!("/v1/pages/{DEAL}") => deal("X-Amz-Signature=2"),
        ("GET", "/v1/views") if query.contains(DB2) => list(json!([{"object": "view", "id": FORM}])),
        ("GET", p) if p == format!("/v1/users/{BOB}") => json!({"object": "user", "id": BOB, "name": "Bob", "type": "person", "person": {}}),
        ("GET", "/v1/users/me") => json!({"object": "user", "id": BLOCK, "type": "bot", "bot": {"workspace_name": "Casa", "owner": {"type": "user", "user": {"object": "user", "id": ANA, "name": "Ana", "person": {"email": "ana@example.com"}}}}}),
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
fn what_is_said_by_halves_is_asked_for_again() {
    let f = fake(true);
    let n = Notion::new(&f.base, "good");
    let run = Run::default();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("notion");
    begin(&dir, &Choice { space: "Casa".into(), top: vec![(plain_id(ODD), false)], all: false, sections: false }).unwrap();
    copy(&n, &dir, &run).unwrap();

    let files = load(&dir.join("files.json")).unwrap();
    let had = |end: &str| files.as_object().unwrap().iter().find(|(k, _)| k.ends_with(end)).map(|(_, v)| v.as_str().unwrap().to_string());
    // An address too old is asked for again, in the text and in a property; brackets in a name are part of it.
    for name in ["libro.pdf", "contrato.pdf", "informe.pdf", "empty.txt"] {
        assert!(had(name).is_some_and(|p| p.ends_with(name) && dir.join(BOOK).join(p).exists()), "{name}");
    }
    assert!(had("foto%20(1).png").unwrap().ends_with("foto (1).png"));
    assert_eq!(had("closed.pdf"), None);
    // One question for all the files of a page.
    assert_eq!(count(&f, &format!("/v1/pages/{ODD}/markdown")), 2);
    // Pictures of others: an SVG is drawn; only what is not there is gone.
    let logo = had("logo.svg").unwrap();
    assert!(logo.ends_with("logo.png") && fs::read(dir.join(BOOK).join(logo)).unwrap().starts_with(b"\x89PNG"));
    assert!(had("shy.png").unwrap().ends_with("shy.png") && had("moved.png").unwrap().ends_with("moved.png"));
    assert_eq!((had("closed.png"), had("avif")), (None, None));
    assert_eq!((had("missing.png").as_deref(), had("sorry.png").as_deref()), (Some(""), Some("")));
    assert_eq!(count(&f, "missing-code"), 0);

    let page = load(&dir.join(format!("pages/{}.json", plain_id(ODD)))).unwrap();
    let md = page["markdown"].as_str().unwrap();
    assert!(md.contains(&format!("<database url=\"https://www.notion.so/{}\" data-source-url=\"collection://{}\" inline=\"true\">Alta</database>", plain_id(DB2), plain_id(DS2))), "{md}");
    assert!(md.contains("alt=\"button\"") && !md.contains("breadcrumb") && !md.contains("link_preview\""), "{md}");
    let db = load(&dir.join(format!("db/{}.json", plain_id(DB2)))).unwrap();
    assert_eq!(db["views"][0]["type"], "form");

    // Who is who, whose it is, and the tables that were not chosen.
    let users = load(&dir.join("users.json")).unwrap();
    assert_eq!(users[plain_id(ANA)], json!({"name": "Ana", "email": "ana@example.com"}));
    assert_eq!(users[plain_id(BOB)], json!({"name": "Bob", "email": null}));
    assert_eq!(count(&f, &format!("/v1/users/{BOB}")), 1);
    assert_eq!(load(&dir.join("me.json")).unwrap(), json!({"id": plain_id(ANA), "name": "Ana", "email": "ana@example.com"}));
    assert_eq!(load(&dir.join("relations.json")).unwrap(), json!({plain_id(DS): plain_id(DB)}));

    let mut store = folio_store::Store::create(tmp.path().join("n.folio"), Default::default()).unwrap();
    let r = folio_interop::notion_api::import(&mut store, &dir, false, Some(tmp.path()), &Default::default()).unwrap();
    let blocks = store.load_blocks(&store.page_tree().unwrap()[0].meta.id).unwrap();
    let kinds: Vec<&str> = blocks.iter().map(|b| b.kind.as_str()).collect();
    assert_eq!(kinds, ["database", "paragraph", "bookmark", "bookmark", "template_button", "bookmark", "image", "image", "image", "image", "image", "image", "image", "paragraph", "image", "file", "file", "file", "paragraph"]);
    assert!(blocks[1].text.starts_with("[Botón de Notion](https://www.notion.so/"), "{}", blocks[1].text);
    let template: Value = serde_json::from_str(&blocks[4].text).unwrap();
    assert_eq!((&template["label"], &template["blocks"][0]["text"], &template["blocks"][1]["text"], &template["blocks"][2]["text"]), (&json!("Añadir *otra*"), &json!("Llamar"), &json!("- punto"), &json!("a\n\nb")));
    // What could not be had keeps its name and where it is.
    assert_eq!(blocks[18].text, format!("[nada.pdf](https://www.notion.so/{})", plain_id(ODD)));
    assert!(blocks[0].text.contains(&format!("[perdido.pdf](https://www.notion.so/{})", plain_id(DEAL))), "{}", blocks[0].text);
    let notes: HashMap<&str, (usize, &[String])> = r.approximations.0.iter().chain(&r.skipped.0).map(|(w, n, e)| (w.as_str(), (*n, e.as_slice()))).collect();
    let of = |id: &str| notes.iter().find(|(w, _)| w.starts_with(id)).map(|x| *x.1);
    assert_eq!(of("Bloques que Notion no deja leer"), Some((2, &["Botón de Notion · Rara".to_string(), "Formulario de Notion · Rara".to_string()][..])));
    assert_eq!(of("Imágenes de otras webs"), Some((2, &["Rara".to_string()][..])));
    assert_eq!(of("Archivos que Notion no incluyó"), Some((2, &["perdido.pdf".to_string(), "nada.pdf".to_string()][..])));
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
    f.good.store(f.asked.lock().unwrap().len() + 20, Ordering::Relaxed);
    assert_eq!(copy(&n, tmp.path(), &run), Err(Stop::Refused));
    let before = run.seen().pages + run.seen().databases;
    assert!(before > 0 && !tmp.path().join("space.json").exists());
    f.good.store(usize::MAX, Ordering::Relaxed);
    copy(&n, tmp.path(), &run).unwrap();
    assert_eq!((run.seen().pages, run.seen().databases), (4, 1));
    // Who was found before stopping is not forgotten.
    assert_eq!(load(&tmp.path().join("people.json")).unwrap()[plain_id(ANA)], "Ana");
    // Each once (the text, once more: it has a file that Notion refuses), and the comments asked for only until Notion said no.
    assert_eq!(count(&f, &format!("/v1/pages/{HOME}/markdown")), 2);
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
    for u in ["https://s3-us-west-2.amazonaws.com/secure.notion-static.com/a/b.png", "https://www.notion.so/signed/x?table=block", "https://prod-files-secure.s3.us-west-2.amazonaws.com/a/b/c.png?X-Amz-Algorithm=x&X-Amz-Signature=1", "https://file.notion.so/f/a.png", "https://img.notionusercontent.com/a.png"] {
        assert!(notions(u), "{u}");
    }
    for u in ["https://example.com/a.png", "https://images.unsplash.com/x?w=1", "file:///etc/passwd?X-Amz-Signature=1", "https://notion.so.example.com/a", "x"] {
        assert!(!notions(u), "{u}");
    }
    assert_eq!(put_in("- a\n\n  <unknown a=\"1\" />\nb", "<unknown a=\"1\" />", "x\n\ny\n"), "- a\n\n  x\n  \n  y\nb");
}
