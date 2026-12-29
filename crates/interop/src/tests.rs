//! Engine tests: a notebook with every block kind through Markdown and back, hostile archives, a
//! hand-built Notion export, awkward names, and HTML/PDF smoke checks.

use std::io::Write;
use std::path::{Path, PathBuf};

use folio_core::Block;
use folio_store::{NewPage, Store, StoreOptions};
use serde_json::{Map, Value, json};

use crate::*;

fn store(dir: &Path, name: &str) -> Store {
    Store::create(dir.join(name), StoreOptions::default()).unwrap()
}

fn b(kind: &str, text: &str, depth: u8, extra: Value) -> Block {
    Block {
        id: String::new(),
        kind: kind.into(),
        text: text.into(),
        depth: depth as _,
        checked: None,
        extra: extra.as_object().cloned().unwrap_or_default(),
    }
}

fn page(id: &str, parent: Option<&str>, title: &str, blocks: Vec<Block>) -> NewPage {
    NewPage { id: id.into(), parent: parent.map(Into::into), title: title.into(), emoji: None, extra: Map::new(), blocks, attachment_refs: Vec::new() }
}

/// A notebook with every block kind, a page tree, attachments and mentions.
fn fixture(s: &mut Store) {
    let png = {
        // 1x1 PNG.
        let raw: &[u8] = &[
            0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0x0D, 0x49, 0x48, 0x44, 0x52, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 0x1F, 0x15, 0xC4, 0x89, 0, 0, 0, 0x0D,
            0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x60, 0x60, 0xF8, 0x0F, 0, 0x01, 0x04, 0x01, 0, 0x5F, 0xE5, 0xC3, 0x4B, 0, 0, 0, 0, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42,
            0x60, 0x82,
        ];
        s.add_attachment_bytes(raw, Some("punto.png"), None).unwrap()
    };
    let pdf = s.add_attachment_bytes(b"%PDF-1.4 fake", Some("informe final.pdf"), None).unwrap();
    let img = png.v1_relative_path();
    let file = pdf.v1_relative_path();
    let mut todo_done = b("todo", "hecho", 0, json!({}));
    todo_done.checked = Some(true);
    let mut todo_open = b("todo", "pendiente *ya*", 1, json!({}));
    todo_open.checked = Some(false);
    let task = json!({"title":"Llamar a Ana","status":"in_progress","priority":"high","dueDate":"2026-12-24","tags":["casa"],"subtasks":[{"title":"marcar","done":false}]}).to_string();
    let table = json!({"v":1,"cols":2,"cells":["Nombre","Edad","Ana | B","3"]}).to_string();
    let drive = json!({"v":1,"viewType":"list","folders":[{"id":"f1","name":"Facturas [2026]"}],"entries":[
        {"id":"e1","name":"informe final.pdf","url":file,"fileType":"file","folderId":"f1","sizeBytes":13,"addedAtMs":1700000000000i64,"custom":{"a":1}},
        {"id":"e2","name":"punto.png","url":img,"fileType":"image"}],"future":true})
    .to_string();
    let header: Vec<String> = ["Nombre", "Estado", "Precio", "Fecha"].map(String::from).to_vec();
    let recs: Vec<Vec<String>> = [["Pan | integral", "Hecho", "2.5", "2026-12-20"], ["Leche", "Pendiente", "1", ""], ["Café", "Hecho", "", "2026-12-21"]]
        .iter()
        .map(|r| r.map(String::from).to_vec())
        .collect();
    let database = folio_core::database::Database::from_records(&header, &recs).encode();
    let main = vec![
        b("h1", "Uno", 0, json!({})),
        b("h2", "Dos", 0, json!({})),
        b("h3", "Tres", 0, json!({})),
        b("paragraph", "Hola **negrita**, *cursiva*, ~~tachado~~, <u>subrayado</u>, ==resaltado==, =={green}verde==, `código` y [web](https://example.com/a b).", 0, json!({})),
        b("paragraph", "Mención a [@Hija](folio://open/hija) y caracteres raros: # * _ [x] <tag> 1. ñ 😀", 0, json!({})),
        b("paragraph", "línea uno\nlínea dos", 0, json!({})),
        b("bullet", "viñeta", 0, json!({})),
        b("bullet", "anidada", 1, json!({})),
        b("numbered", "primero", 0, json!({})),
        b("numbered", "segundo", 0, json!({})),
        todo_done,
        todo_open,
        b("quote", "una cita\ncon dos líneas", 0, json!({})),
        b("callout", "ojo con esto", 0, json!({"icon":"⚠️"})),
        b("divider", "", 0, json!({})),
        b("code", "fn main() {\n    println!(\"```\");\n}", 0, json!({"codeLanguage":"rust","codeWrap":true})),
        b("toggle", "desplegable", 0, json!({})),
        b("paragraph", "dentro del desplegable", 1, json!({})),
        b("table", &table, 0, json!({})),
        b("image", &img, 0, json!({"imageWidth":0.5})),
        b("image", "https://example.com/x.png", 0, json!({})),
        b("file", "informe final.pdf", 0, json!({"url": file})),
        b("bookmark", "Ejemplo", 0, json!({"url":"https://example.com","description":"desc"})),
        b("embed", "", 0, json!({"url":"https://www.youtube.com/watch?v=x"})),
        b("task", &task, 0, json!({})),
        b("kanban", r#"{"columns":[{"id":"todo","title":"Por hacer"}]}"#, 0, json!({})),
        b("canvas", r##"{"nodes":[{"id":"a","type":"text","x":0.0,"y":0.0,"width":200.0,"height":120.0,"text":"Idea -->","shapeType":"rectangle","color":"#FFF9C4","futureKey":1},{"id":"b","type":"shape","x":300.0,"y":0.0,"width":120.0,"height":80.0,"shapeType":"diamond"}],"edges":[{"id":"e","fromNodeId":"a","toNodeId":"b","label":"sí","style":"arrow"}],"strokes":[],"viewportX":0.0,"viewportY":0.0,"viewportScale":1.0}"##, 0, json!({})),
        b("meeting_note", "Ana: hola\nLuis: adiós", 0, json!({"meetingNoteTitle":"Semanal","meetingNoteSummary":{"narrative":"Breve"}})),
        b("toc", "", 0, json!({})),
        b("breadcrumb", "", 0, json!({})),
        b("mermaid", "graph TD; A-->B", 0, json!({})),
        b("database", &database, 0, json!({})),
        b("equation", "\\int_0^1 x\\,dx = \\tfrac{1}{2}", 0, json!({})),
        b("equation", "a = 1\n\nb = 2", 0, json!({})),
        b("paragraph", "Cuesta $5 y vale $x^2$ en línea", 0, json!({})),
        b("paragraph", "", 0, json!({})),
        b("drive", &drive, 0, json!({})),
        b("drive", "", 0, json!({})),
    ];
    let mut p = page("raiz", None, "Página raíz", main);
    p.emoji = Some("📘".into());
    p.extra.insert("createdAt".into(), json!("2026-01-02T03:04:05Z"));
    p.attachment_refs = vec![(png.hash.clone(), 19), (pdf.hash.clone(), 21)];
    let pages = vec![
        p,
        page("hija", Some("raiz"), "Hija", vec![b("paragraph", "Vuelve a [@Página raíz](folio://open/raiz)", 0, json!({}))]),
        page("nieta", Some("hija"), "Nieta", vec![]),
        page("otra", None, "CON", vec![b("paragraph", "nombre reservado", 0, json!({}))]),
        page("otra2", None, "con", vec![b("paragraph", "duplicado sin mayúsculas", 0, json!({}))]),
        page("larga", None, &"Título muy largo ".repeat(12), vec![]),
        page("raro", None, "a/b:c*d?\"e<f>g|h. ", vec![]),
    ];
    s.insert_pages(&pages, &|| false).unwrap();
}

/// Pages as (title path, blocks) with ids replaced by titles, for comparison.
fn snapshot(s: &Store) -> Vec<(String, Vec<(String, String, u8, Option<bool>, Value)>)> {
    let tree = s.page_tree().unwrap();
    let title: std::collections::HashMap<String, String> = tree.iter().map(|e| (e.meta.id.clone(), e.meta.title.clone())).collect();
    let fix = |t: &str| {
        let mut t = t.to_string();
        for (id, ti) in &title {
            t = t.replace(&format!("folio://open/{id}"), &format!("folio://open/<{ti}>"));
        }
        t
    };
    let mut out = Vec::new();
    let mut path: Vec<String> = Vec::new();
    for e in &tree {
        path.truncate(e.depth as usize);
        path.push(e.meta.title.clone());
        let blocks = s
            .load_blocks(&e.meta.id)
            .unwrap()
            .into_iter()
            .map(|b| (b.kind, fix(&b.text), b.depth as u8, b.checked, serde_json::from_str(&fix(&serde_json::to_string(&b.extra).unwrap())).unwrap()))
            .collect();
        out.push((path.join(" / "), blocks));
    }
    out
}

fn export_to(s: &Store, format: ExportFormat, scope: ExportScope, dest: &Path, zip: bool) -> ExportReport {
    export(s, &ExportOptions { format, scope, dest: dest.to_path_buf(), zip, notebook_name: "Mi libreta".into() }, &Progress::new()).unwrap()
}

fn import_from(s: &mut Store, sources: Vec<PathBuf>, tmp: &Path) -> anyhow::Result<ImportReport> {
    import(s, &ImportOptions { sources, temp_dir: Some(tmp.to_path_buf()), ..Default::default() }, &Progress::new())
}

#[test]
fn every_block_kind_survives_markdown_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let mut a = store(dir.path(), "a.folio");
    fixture(&mut a);
    let out = dir.path().join("out");
    let rep = export_to(&a, ExportFormat::Markdown, ExportScope::Notebook, &out, false);
    assert_eq!(rep.pages, 7);
    assert_eq!(rep.attachments, 2);
    let root = rep.output.clone();
    assert!(root.join("adjuntos").join("punto.png").exists(), "{:?}", std::fs::read_dir(root.join("adjuntos")).map(|r| r.flatten().map(|e| e.file_name()).collect::<Vec<_>>()));
    // Names safe on every system; duplicates distinguished deterministically.
    let names: Vec<String> = std::fs::read_dir(&root).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    assert!(names.iter().all(|n| !n.contains([':', '*', '?', '"', '<', '>', '|'])), "{names:?}");
    assert!(names.contains(&"CON_.md".to_string()) && names.contains(&"con_ (2).md".to_string()), "{names:?}");
    assert!(names.iter().all(|n| n.chars().count() <= 90), "{names:?}");

    let mut b2 = store(dir.path(), "b.folio");
    let imp = import_from(&mut b2, vec![root.clone()], dir.path()).unwrap();
    assert_eq!(imp.pages, 7, "{:?}", imp.skipped.lines());
    assert_eq!(imp.attachments, 2);
    let (sa, sb) = (snapshot(&a), snapshot(&b2));
    for (pa, pb) in sa.iter().zip(&sb) {
        assert_eq!(pa.0, pb.0);
        for (x, y) in pa.1.iter().zip(&pb.1) {
            assert_eq!(x, y, "page {}", pa.0);
        }
        assert_eq!(pa.1.len(), pb.1.len(), "page {}", pa.0);
    }
    assert_eq!(sa.len(), sb.len());
    // Attachment bytes identical (same content hashes) and referenced.
    let ha: Vec<String> = a.list_attachments().unwrap().into_iter().map(|i| i.hash).collect();
    for h in &ha {
        assert!(!b2.attachment_refs(h).unwrap().is_empty());
    }
    // Times came along.
    let raiz = b2.page_tree().unwrap().into_iter().find(|e| e.meta.title == "Página raíz").unwrap();
    assert_eq!(raiz.meta.emoji.as_deref(), Some("📘"));
    assert_eq!(raiz.meta.extra.get("createdAt"), Some(&json!("2026-01-02T03:04:05Z")));

    // Through a ZIP too, into an existing notebook under a new parent page.
    let z = dir.path().join("libreta.zip");
    export_to(&a, ExportFormat::Markdown, ExportScope::Notebook, &z, true);
    assert!(z.exists() && !dir.path().join("libreta.zip.part").exists());
    let mut c = store(dir.path(), "c.folio");
    let first = c.create_page(None, "Ya estaba").unwrap();
    let r = import(&mut c, &ImportOptions { sources: vec![z], wrapper_title: Some("Importado".into()), temp_dir: Some(dir.path().to_path_buf()), ..Default::default() }, &Progress::new()).unwrap();
    assert_eq!(r.pages, 8, "the wrapper and the 7 pages (the ZIP's top folder is not a page)");
    let tree = c.page_tree().unwrap();
    assert_eq!(tree[0].meta.id, first.id);
    assert_eq!(tree[1].meta.title, "Importado");
    assert_eq!(tree[1].meta.extra.get("isFolder"), Some(&json!(true)));
    let sc = snapshot(&c);
    let raiz_c = sc.iter().find(|p| p.0.ends_with("/ Página raíz")).unwrap();
    assert_eq!(raiz_c.1, sa.iter().find(|p| p.0 == "Página raíz").unwrap().1);
    // The temporary extraction folder is gone.
    assert!(std::fs::read_dir(dir.path()).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().starts_with("folio-import-")));
}

#[test]
fn single_page_and_subtree_exports() {
    let dir = tempfile::tempdir().unwrap();
    let mut a = store(dir.path(), "a.folio");
    fixture(&mut a);
    let f = dir.path().join("una.md");
    let r = export_to(&a, ExportFormat::Markdown, ExportScope::Page("raiz".into()), &f, false);
    assert_eq!(r.pages, 1);
    let md = std::fs::read_to_string(&f).unwrap();
    assert!(md.starts_with("---\ntitle: \"Página raíz\""), "{md}");
    assert!(md.contains("![](adjuntos/punto.png)") || md.contains("adjuntos/punto.png"), "{md}");
    assert!(dir.path().join("adjuntos").join("informe final.pdf").exists());
    let r = export_to(&a, ExportFormat::Markdown, ExportScope::PageTree("raiz".into()), &dir.path().join("arbol"), false);
    assert_eq!(r.pages, 3);
    assert!(r.output.join("Página raíz").join("Hija").join("Nieta.md").exists() || r.output.join("Página raíz.md").exists());
}

#[test]
fn a_database_is_exported_with_its_name_its_groups_and_its_cards() {
    use folio_core::database::{Database, TITLE, ViewType, chart::Agg};
    let mut db = Database::with_chart();
    let (tag, amount) = (db.properties[1].id.clone(), db.properties[2].id.clone());
    db.properties[1].options = vec!["Casa".into(), "Ocio".into()];
    for (t, k, n) in [("Luz", "Casa", 40), ("Agua", "Casa", 20), ("Cine", "Ocio", 9)] {
        db.add_row_with(&[("p_title", t.into()), (&tag, k.into()), (&amount, n.into())]);
    }
    let v = &mut db.views[0];
    (v.ty, v.rows_by, v.totals) = (ViewType::Table, Some(tag), vec![(amount, Agg::Sum)]);
    let block = |db: &Database| {
        let mut b = folio_core::Block { id: "b".into(), kind: "database".into(), text: db.encode(), depth: 0, checked: None, extra: Default::default() };
        b.extra.insert(TITLE.into(), "Gastos".into());
        b
    };
    let parts = crate::table::database_as_blocks(&block(&db), true).unwrap();
    assert_eq!(parts.iter().map(|b| b.kind.as_str()).collect::<Vec<_>>(), ["h3", "paragraph", "table", "paragraph", "table"]);
    assert_eq!((parts[0].text.as_str(), parts[1].text.as_str(), parts[3].text.as_str()), ("Gastos", "**Casa**", "**Ocio**"));
    let casa = crate::table::parse(&parts[2].text);
    assert!(casa.len() == 4 && casa[3].iter().any(|c| c.starts_with("Suma: 60")), "{casa:?}");

    db.views[0].ty = ViewType::Gallery;
    let dir = tempfile::tempdir().unwrap();
    let mut s = folio_store::Store::create(dir.path().join("a.folio"), Default::default()).unwrap();
    let page = uuid::Uuid::new_v4().to_string();
    s.insert_pages(&[folio_store::NewPage { id: page.clone(), parent: None, title: "P".into(), emoji: None, extra: Default::default(), blocks: vec![block(&db)], attachment_refs: vec![] }], &|| false).unwrap();
    let r = crate::web::prepare(&s, &crate::web::Asked { page: &page, subpages: false, copy: false, author: None }).unwrap();
    let h = crate::web::shown(&r, 0);
    for there in ["Gastos</h3>", "<strong>Ocio</strong>", "class=\"cards medium\"", "class=\"item\"", "<strong>Cine</strong>"] {
        assert!(h.contains(there), "{there}: {h}");
    }
}

#[test]
fn html_and_pdf_exports() {
    let dir = tempfile::tempdir().unwrap();
    let mut a = store(dir.path(), "a.folio");
    fixture(&mut a);
    let h = dir.path().join("p.html");
    export_to(&a, ExportFormat::Html, ExportScope::Page("raiz".into()), &h, false);
    let html = std::fs::read_to_string(&h).unwrap();
    assert!(html.contains("<mark class=\"hl-yellow\">resaltado</mark>") && html.contains("<mark class=\"hl-green\">verde</mark>"), "{html}");
    assert!(html.contains("<h1") && html.contains("data:image/png;base64,") && !html.contains("<script"), "{html}");
    // Equations and diagrams are drawn (SVG), with their source as the alternative text.
    assert!(html.contains("class=\"equation drawn\"") && html.contains("class=\"mermaid drawn\"") && html.contains("data:image/svg+xml;base64,"), "{html}");
    let p = dir.path().join("p.pdf");
    export_to(&a, ExportFormat::Pdf, ExportScope::Page("raiz".into()), &p, false);
    let pdf = std::fs::read(&p).unwrap();
    assert!(pdf.starts_with(b"%PDF") && pdf.len() > 2000);
    // Fonts are subset: far smaller than the three embedded font files.
    assert!(pdf.len() < 400_000, "{} bytes", pdf.len());
    if let Ok(out) = std::env::var("FOLIO_PDF_TEST_OUT") {
        std::fs::write(Path::new(&out).join("page.pdf"), &pdf).unwrap();
    }
    let r = export_to(&a, ExportFormat::Pdf, ExportScope::Notebook, &dir.path().join("pdfs"), false);
    assert_eq!(r.pages, 7);
}

fn zip_with(path: &Path, entries: &[(&str, &[u8])]) {
    let f = std::fs::File::create(path).unwrap();
    let mut z = zip::ZipWriter::new(f);
    for (n, d) in entries {
        z.start_file(*n, zip::write::SimpleFileOptions::default().large_file(true)).unwrap();
        z.write_all(d).unwrap();
    }
    z.finish().unwrap();
}

fn assert_refused(dir: &Path, name: &str, entries: &[(&str, &[u8])], limits: Limits, why: &str) {
    let z = dir.join(name);
    zip_with(&z, entries);
    let mut s = store(dir, &format!("{name}.folio"));
    let tmp = dir.join(format!("{name}-tmp"));
    std::fs::create_dir(&tmp).unwrap();
    let r = import(&mut s, &ImportOptions { sources: vec![z], temp_dir: Some(tmp.clone()), limits, ..Default::default() }, &Progress::new());
    let e = r.expect_err(why).to_string();
    assert!(e.contains(why), "{e}");
    assert_eq!(s.page_tree().unwrap().len(), 0);
    assert_eq!(std::fs::read_dir(&tmp).unwrap().count(), 0, "temp folder left behind");
}

#[test]
fn hostile_archives_are_refused_without_leaving_anything() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    assert_refused(d, "trav.zip", &[("a.md", b"x"), ("../../evil.md", b"x")], Limits::default(), "sale de la carpeta");
    assert_refused(d, "abs.zip", &[("/etc/evil.md", b"x")], Limits::default(), "absoluta");
    assert_refused(d, "drive.zip", &[("C:/evil.md", b"x")], Limits::default(), "absoluta");
    let deep = "a/".repeat(60) + "x.md";
    assert_refused(d, "deep.zip", &[(&deep, b"x")], Limits::default(), "anidadas");
    // Decompressed bytes are counted, not the sizes the archive declares.
    let big = vec![0u8; 3 * 1024 * 1024];
    let small = Limits { max_total_bytes: 1024 * 1024, ..Limits::default() };
    assert_refused(d, "bomb.zip", &[("a.md", &big)], small.clone(), "límite de tamaño");
    let few = Limits { max_files: 3, ..Limits::default() };
    assert_refused(d, "many.zip", &[("1.md", b"x"), ("2.md", b"x"), ("3.md", b"x"), ("4.md", b"x")], few, "demasiados archivos");
    assert!(!d.join("evil.md").exists() && !d.parent().unwrap().join("evil.md").exists());

    // Links that try to leave the folder are dropped, not followed.
    let v = d.join("vault");
    std::fs::create_dir_all(v.join("sub")).unwrap();
    std::fs::write(d.join("secret.txt"), "secreto").unwrap();
    std::fs::write(v.join("sub").join("n.md"), "[s](../../secret.txt) ![x](/etc/passwd) [j](javascript:alert(1)) <script>alert(1)</script>").unwrap();
    let mut s = store(d, "v.folio");
    let r = import_from(&mut s, vec![v], d).unwrap();
    assert_eq!(r.attachments, 0);
    let p = s.page_tree().unwrap().into_iter().find(|e| e.meta.title == "n").unwrap();
    let text: String = s.load_blocks(&p.meta.id).unwrap().iter().map(|b| format!("{} {}|", b.text, Value::Object(b.extra.clone()))).collect();
    assert!(!text.contains("secret") && !text.contains("passwd") && !text.contains("javascript:"), "{text}");
}

#[test]
fn notion_export_fixture() {
    // Built by hand after Notion's help page ("Export your content", Markdown & CSV); see the
    // assumptions in the report: `Title <32 hex>.md`, a folder of the same name for subpages and
    // files, databases as `Name <id>.csv` + `Name <id>_all.csv` and a folder of row pages, big
    // exports split into inner `…-Part-N.zip` files.
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let id = |n: u8| format!("{:032x}", n as u128 * 0x1111);
    let inner = d.join("Export-Part-1.zip");
    let home = format!("Inicio {}", id(1));
    let sub = format!("Proyecto {}", id(2));
    let db = format!("Tareas {}", id(3));
    let home_md = format!(
        "# Inicio\n\n<aside>\n💡 Recuerda **esto**\n\n</aside>\n\n- Desplegable\n    \n    Contenido oculto\n    \n\n[Proyecto]({}/{}.md)\n\n![foto]({}/foto%20mia.png)\n\n[Tareas]({}.csv)\n",
        home.replace(' ', "%20"),
        sub.replace(' ', "%20"),
        home.replace(' ', "%20"),
        home.replace(' ', "%20") + "/" + &db.replace(' ', "%20")
    );
    let row = format!("# Comprar pan\n\nEstado: Hecho\nFecha: 1 de diciembre de 2026\n\nNotas de la fila.\n");
    let csv = "\u{feff}Nombre,Estado,Fecha\nComprar pan,Hecho,\"1 de diciembre de 2026\"\n\"Llamar, a Ana\",Pendiente,\nBarrer,Pendiente,\n";
    zip_with(
        &inner,
        &[
            (&format!("{home}.md"), home_md.as_bytes()),
            (&format!("{home}/{sub}.md"), b"# Proyecto\n\nVolver a [Inicio](../Inicio%2000000000000000000000000000001111.md)\n"),
            (&format!("{home}/foto mia.png"), b"\x89PNG\r\n\x1a\nnot really"),
            (&format!("{home}/{db}.csv"), csv.as_bytes()),
            (&format!("{home}/{db}_all.csv"), csv.as_bytes()),
            (&format!("{home}/{db}/Comprar pan {}.md", id(4)), row.as_bytes()),
        ],
    );
    let outer = d.join("notion.zip");
    let inner_bytes = std::fs::read(&inner).unwrap();
    zip_with(&outer, &[("Export-Part-1.zip", &inner_bytes)]);
    let mut s = store(d, "n.folio");
    let r = import_from(&mut s, vec![outer], d).unwrap();
    assert!(r.notion);
    assert_eq!(r.databases, 1);
    assert_eq!(r.attachments, 1);
    let snap = snapshot(&s);
    let titles: Vec<&str> = snap.iter().map(|p| p.0.as_str()).collect();
    assert_eq!(titles, ["Inicio", "Inicio / Proyecto", "Inicio / Tareas", "Inicio / Tareas / Comprar pan"], "{snap:#?}");
    let home = &snap[0].1;
    assert_eq!(home[0].0, "callout", "{home:#?}");
    assert!(home[0].1.contains("Recuerda **esto**"), "{home:#?}");
    assert_eq!(home[0].4.get("icon"), Some(&json!("💡")));
    assert!(home.iter().any(|b| b.1.contains("folio://open/<Proyecto>")), "{home:#?}");
    assert!(home.iter().any(|b| b.0 == "image"), "{home:#?}");
    assert!(home.iter().any(|b| b.1.contains("folio://open/<Tareas>")), "{home:#?}");
    assert!(snap[1].1[0].1.contains("folio://open/<Inicio>"), "{:#?}", snap[1]);
    let block = &snap[2].1[0];
    assert_eq!(block.0, "database");
    let db = folio_core::database::Database::parse(&block.1).unwrap();
    let names: Vec<&str> = db.properties.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["Nombre", "Estado", "Fecha"]);
    assert_eq!(db.properties[1].ty, folio_core::database::PropType::Select);
    assert_eq!(db.properties[2].ty, folio_core::database::PropType::Date);
    assert_eq!(db.rows.len(), 3);
    assert_eq!(db.rows[0].values.get(&db.properties[2].id), Some(&json!("2026-12-01")));
    assert_eq!(db.rows[1].values.get(&db.properties[0].id), Some(&json!("Llamar, a Ana")));
    // The name of a row with its own page links to it; the others stay plain text.
    let first = db.rows[0].values.get(&db.properties[0].id).and_then(|v| v.as_str()).unwrap_or("");
    assert!(first.contains("folio://open/<Comprar pan>"), "{first}");
    assert_eq!(db.row_title(&db.rows[0]), "Comprar pan");
}

#[test]
fn obsidian_vault_wikilinks_and_front_matter() {
    let dir = tempfile::tempdir().unwrap();
    let v = dir.path().join("Bóveda");
    std::fs::create_dir_all(v.join("Diario").join("adjuntos")).unwrap();
    std::fs::write(v.join("Índice.md"), "---\ntags: [a, b]\naliases:\n  - inicio\n---\n# Índice\n\nVer [[Día 1]], [[Diario/Día 1|el primero]] y [[Nada]].\n\n![[gato.jpg]]\n\n> [!warning] Cuidado\n> texto\n").unwrap();
    std::fs::write(v.join("Diario").join("Día 1.md"), "Hoy. [volver](../%C3%8Dndice.md)\n").unwrap();
    std::fs::write(v.join("Diario").join("adjuntos").join("gato.jpg"), b"\xff\xd8\xff jpg").unwrap();
    let mut s = store(dir.path(), "o.folio");
    let r = import_from(&mut s, vec![v], dir.path()).unwrap();
    assert_eq!(r.pages, 3, "{:?}", r.skipped.lines()); // Bóveda? no: Diario folder page + 2 notes
    let snap = snapshot(&s);
    let idx = snap.iter().find(|p| p.0.ends_with("Índice")).unwrap();
    let all: String = idx.1.iter().map(|b| b.1.clone() + "\n").collect();
    assert!(all.matches("folio://open/<Día 1>").count() == 2, "{all}");
    assert!(idx.1.iter().any(|b| b.0 == "image"), "{:#?}", idx.1);
    assert!(idx.1.iter().any(|b| b.0 == "callout"), "{:#?}", idx.1);
    let dia = snap.iter().find(|p| p.0.ends_with("Día 1")).unwrap();
    assert!(dia.1[0].1.contains("folio://open/<Índice>"), "{dia:#?}");
    let meta = s.page_tree().unwrap().into_iter().find(|e| e.meta.title == "Índice").unwrap().meta;
    // Front-matter tags are the page's tags (not a leftover of the front matter)…
    assert_eq!(meta.extra.get("tags"), Some(&json!(["a", "b"])));
    assert!(meta.extra.get("frontMatter").and_then(|f| f.get("tags")).is_none(), "{:?}", meta.extra);
    assert_eq!(meta.extra.get("frontMatter").and_then(|f| f.get("aliases")), Some(&json!(["inicio"])));
    // … and come back from a Markdown export, as top-level `tags:` other tools read.
    let out = dir.path().join("out");
    export_to(&s, ExportFormat::Markdown, ExportScope::Notebook, &out, false);
    let md = std::fs::read_to_string(walk(&out).into_iter().find(|p| p.to_string_lossy().ends_with("Índice.md")).unwrap()).unwrap();
    assert!(md.contains("\ntags: [\"a\",\"b\"]\n"), "{md}");
    let mut again = store(dir.path(), "o2.folio");
    import_from(&mut again, vec![out], dir.path()).unwrap();
    let meta = again.page_tree().unwrap().into_iter().find(|e| e.meta.title == "Índice").unwrap().meta;
    assert_eq!(meta.extra.get("tags"), Some(&json!(["a", "b"])));
    // Tags written as a string, with `#`, repeated.
    let v2 = dir.path().join("v2");
    std::fs::create_dir(&v2).unwrap();
    std::fs::write(v2.join("n.md"), "---\ntags: \"#uno, dos tres\"\ntag: uno\n---\nx\n").unwrap();
    let mut s3 = store(dir.path(), "o3.folio");
    import_from(&mut s3, vec![v2], dir.path()).unwrap();
    let meta = s3.page_tree().unwrap().into_iter().find(|e| e.meta.title == "n").unwrap().meta;
    assert_eq!(meta.extra.get("tags"), Some(&json!(["uno", "dos", "tres"])));
}

fn walk(d: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(d).unwrap().flatten() {
        if e.file_type().unwrap().is_dir() {
            out.extend(walk(&e.path()));
        } else {
            out.push(e.path());
        }
    }
    out
}

fn meta_of(s: &Store, title: &str) -> folio_core::PageMeta {
    s.page_tree().unwrap().into_iter().find(|e| e.meta.title == title).unwrap_or_else(|| panic!("no page {title}")).meta
}

/// The page's properties as (name, type, value, options).
fn props_of(s: &Store, title: &str) -> Vec<(String, String, Value, Value)> {
    let m = meta_of(s, title);
    m.extra
        .get("properties")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .map(|p| (p["name"].as_str().unwrap().to_string(), p["type"].as_str().unwrap().to_string(), p.get("value").cloned().unwrap_or(Value::Null), p.get("options").cloned().unwrap_or(Value::Null)))
                .collect()
        })
        .unwrap_or_default()
}

/// The day of a date property value (noon UTC of that day).
fn day_ms(y: i64, m: i64, d: i64) -> Value {
    json!(folio_core::database::value::days_from_civil(y, m, d) * 86_400_000 + 43_200_000)
}

fn texts(s: &Store, title: &str) -> Vec<(String, String)> {
    s.load_blocks(&meta_of(s, title).id).unwrap().into_iter().map(|b| (b.kind, b.text)).collect()
}

#[test]
fn notion_database_rows_get_properties_english_current_format() {
    // As Notion exported a database in 2024 (compared with real exports in AppFlowy-Collab's test
    // assets): an `Export-<uuid>/` folder, `Name <id>.csv` + `Name <id>_all.csv` whose columns can be
    // in another order than the pages', and one page per row whose property lines follow the title,
    // empty ones left out.
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let id = |n: u8| format!("{:032x}", n as u128 * 0x1111);
    let top = "Export-861529d6-3958-4104-805e-d57706471426";
    let db = format!("Tasks {}", id(1));
    let proj = format!("Projects {}", id(2));
    let csv = "\u{feff}Name,Assign,Date Created,Done,Due,Project,Status,Tags,Estimate\n\
Audit button colors,Ivan Zhao,\"September 17, 2024 1:52 PM\",No,\"May 10, 2024 → May 26, 2024\",Website (Projects%20x/Website%20aa.md),Next Up,\"Improvement, Marketing\",3\n\
Export logos,\"penny 🐧, Christina Lin\",\"September 17, 2024 1:52 PM\",Yes,\"November 7, 2022\",,Done,Marketing,0.5\n\
Standardize typography,Ryo,\"September 18, 2024 9:00 AM\",No,,,Done,Branding,\n";
    let row1 = "# Audit button colors\n\nAssign: Ivan Zhao\nStatus: Next Up\nTags: Improvement, Marketing\nDate Created: September 17, 2024 1:52 PM\nDue: May 10, 2024 → May 26, 2024\nProject: Website (../Projects%20x/Website%20aa.md)\nDone: No\nEstimate: 3\n\n# Description\n\nSome buttons use: the wrong blue.\n";
    let row2 = "# Export logos\n\nAssign: penny 🐧, Christina Lin\nStatus: Done\nTags: Marketing\nDate Created: September 17, 2024 1:52 PM\nDue: November 7, 2022\nDone: Yes\nEstimate: 0.5\n";
    let row3 = "# Standardize typography\n\nStatus: Done\n\nNotes: keep this paragraph.\n";
    let z = d.join("notion-en.zip");
    zip_with(
        &z,
        &[
            (&format!("{top}/index.html"), b"<html></html>".as_slice()),
            (&format!("{top}/{db}.csv"), csv.as_bytes()),
            (&format!("{top}/{db}_all.csv"), csv.as_bytes()),
            (&format!("{top}/{db}/Audit button colors {}.md", id(3)), row1.as_bytes()),
            (&format!("{top}/{db}/Export logos {}.md", id(4)), row2.as_bytes()),
            (&format!("{top}/{db}/Standardize typography {}.md", id(5)), row3.as_bytes()),
            (&format!("{top}/{proj}.md"), b"# Projects\n".as_slice()),
        ],
    );
    let mut s = store(d, "en.folio");
    let r = import_from(&mut s, vec![z], d).unwrap();
    assert!(r.notion && r.databases == 1);
    let p = props_of(&s, "Audit button colors");
    let names: Vec<&str> = p.iter().map(|x| x.0.as_str()).collect();
    // The page's order, not the CSV's.
    assert_eq!(names, ["Assign", "Status", "Tags", "Date Created", "Due", "Due (fin)", "Project", "Done", "Estimate"], "{p:#?}");
    let ty = |n: &str| p.iter().find(|x| x.0 == n).unwrap().1.clone();
    let val = |n: &str| p.iter().find(|x| x.0 == n).unwrap().2.clone();
    assert_eq!(ty("Assign"), "text"); // a person
    assert_eq!(val("Assign"), json!("Ivan Zhao"));
    assert_eq!(ty("Status"), "status");
    assert_eq!(val("Status"), json!("Next Up"));
    assert_eq!(p[1].3, json!(["Next Up", "Done"]));
    assert_eq!(ty("Tags"), "multi_select");
    assert_eq!(val("Tags"), json!(["Improvement", "Marketing"]));
    assert_eq!(p[2].3, json!(["Improvement", "Marketing", "Branding"]));
    assert_eq!(ty("Date Created"), "date");
    assert_eq!(val("Date Created"), day_ms(2024, 9, 17));
    assert_eq!(ty("Due"), "date");
    assert_eq!(val("Due"), day_ms(2024, 5, 10));
    assert_eq!(val("Due (fin)"), day_ms(2024, 5, 26)); // the end of a range, on its own
    assert_eq!(ty("Project"), "text"); // a relation: the title, without the link
    assert_eq!(val("Project"), json!("Website"));
    assert_eq!(ty("Done"), "checkbox");
    assert_eq!(val("Done"), json!(false));
    assert_eq!(ty("Estimate"), "number");
    assert_eq!(val("Estimate"), json!(3));
    // The property lines are gone from the body; the rest stays.
    let body = texts(&s, "Audit button colors");
    assert!(body.iter().all(|b| !b.1.contains("Assign") && !b.1.contains("Next Up")), "{body:#?}");
    assert_eq!(body[0], ("h1".into(), "Description".into()));
    assert!(body.iter().any(|b| b.1.contains("Some buttons use: the wrong blue.")));
    // Every row has every column, with the same ids and options.
    let p2 = props_of(&s, "Export logos");
    assert_eq!(p2.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), names);
    assert_eq!(p2[0].2, json!("penny 🐧, Christina Lin"));
    assert_eq!(p2[1].3, p[1].3);
    assert_eq!(p2[6].2, Value::Null); // no project
    assert_eq!(p2[7].2, json!(true));
    assert_eq!(p2[8].2, json!(0.5));
    let ids = |t: &str| meta_of(&s, t).extra["properties"].as_array().unwrap().iter().map(|p| p["id"].clone()).collect::<Vec<_>>();
    assert_eq!(ids("Audit button colors"), ids("Export logos"));
    let p3 = props_of(&s, "Standardize typography");
    assert_eq!(p3.len(), names.len());
    assert_eq!(p3[1].2, json!("Done"));
    assert_eq!(texts(&s, "Standardize typography"), [("paragraph".to_string(), "Notes: keep this paragraph.".to_string())]);
    // What could not be kept as Notion has it is in the report.
    let notes = r.approximations.lines().join("\n");
    for what in ["Relaciones", "Personas", "inicio", "hora"] {
        assert!(notes.contains(what), "{what}: {notes}");
    }
    // The database block is still there, unchanged.
    let dbmeta = meta_of(&s, "Tasks");
    assert_eq!(s.load_blocks(&dbmeta.id).unwrap()[0].kind, "database");
}

#[test]
fn notion_database_rows_get_properties_spanish_older_format() {
    // A Spanish workspace, exported without `_all.csv` nor the `Export-…` folder (how exports were
    // before Notion added them): month names in Spanish, Sí/No, «Estado», a day/month/year column.
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let id = |n: u8| format!("{:032x}", n as u128 * 0x2222);
    let db = format!("Tareas {}", id(1));
    let csv = "Nombre,Estado,Fecha,Etiquetas,Hecho,Entrega,Enlace,Responsable\n\
Comprar pan,Hecho,12 de marzo de 2024,\"casa, compra\",Sí,25/03/2024,https://ejemplo.es/pan,Ana\n\
Llamar a Luis,Pendiente,\"1 de abril de 2024 → 3 de abril de 2024\",compra,No,02/04/2024,,Ana\n\
Pintar,En curso,,casa,No,,,Luis\n";
    let row = "# Comprar pan\n\nEstado: Hecho\nFecha: 12 de marzo de 2024\nEtiquetas: casa, compra\nHecho: Sí\nEntrega: 25/03/2024\nEnlace: https://ejemplo.es/pan\nResponsable: Ana\n\nIntegral: si hay.\n";
    let row2 = "# Llamar a Luis\n\nEstado: Pendiente\nFecha: 1 de abril de 2024 → 3 de abril de 2024\nEtiquetas: compra\nHecho: No\nEntrega: 02/04/2024\nResponsable: Ana\n";
    let z = d.join("notion-es.zip");
    zip_with(
        &z,
        &[
            (&format!("{db}.csv"), csv.as_bytes()),
            (&format!("{db}/Comprar pan {}.md", id(2)), row.as_bytes()),
            (&format!("{db}/Llamar a Luis {}.md", id(3)), row2.as_bytes()),
        ],
    );
    let mut s = store(d, "es.folio");
    import_from(&mut s, vec![z], d).unwrap();
    let p = props_of(&s, "Comprar pan");
    let got: Vec<(&str, &str)> = p.iter().map(|x| (x.0.as_str(), x.1.as_str())).collect();
    assert_eq!(
        got,
        [
            ("Estado", "status"),
            ("Fecha", "date"),
            ("Fecha (fin)", "date"),
            ("Etiquetas", "multi_select"),
            ("Hecho", "checkbox"),
            ("Entrega", "date"),
            ("Enlace", "url"),
            ("Responsable", "text"),
        ],
        "{p:#?}"
    );
    assert_eq!(p[0].2, json!("Hecho"));
    assert_eq!(p[0].3, json!(["Hecho", "Pendiente", "En curso"]));
    assert_eq!(p[1].2, day_ms(2024, 3, 12));
    assert_eq!(p[3].2, json!(["casa", "compra"]));
    assert_eq!(p[3].3, json!(["casa", "compra"]));
    assert_eq!(p[4].2, json!(true));
    assert_eq!(p[5].2, day_ms(2024, 3, 25));
    assert_eq!(p[6].2, json!("https://ejemplo.es/pan"));
    assert_eq!(texts(&s, "Comprar pan"), [("paragraph".to_string(), "Integral: si hay.".to_string())]);
    let p2 = props_of(&s, "Llamar a Luis");
    assert_eq!(p2[1].2, day_ms(2024, 4, 1));
    assert_eq!(p2[4].2, json!(false));
    assert_eq!(p2[5].2, day_ms(2024, 4, 2)); // day/month: the column has a day > 12
    assert_eq!(p2[6].2, Value::Null);
}

#[test]
fn notion_pages_without_a_database_and_ordinary_pages() {
    // A Notion row page exported alone (no CSV): the block still becomes properties, typed from its
    // values. An ordinary Notion page whose first paragraph has a colon keeps it, and so does any
    // Markdown that is not a Notion export.
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let id = |n: u8| format!("{:032x}", n as u128 * 0x3333);
    let z = d.join("notion-sueltas.zip");
    zip_with(
        &z,
        &[
            (&format!("Reunión {}.md", id(1)), "# Reunión\n\nFecha: 12 de marzo de 2024 10:00\nLugar: Sala 2\nHecha: Sí\n\nActa.\n".as_bytes()),
            (&format!("Ideas {}.md", id(2)), "# Ideas\n\nNota: compra pan y leche\n\nMás cosas.\n".as_bytes()),
            (&format!("Lista {}.md", id(3)), "# Lista\n\n- Uno: a\n- Dos: b\n".as_bytes()),
        ],
    );
    let mut s = store(d, "sueltas.folio");
    import_from(&mut s, vec![z], d).unwrap();
    let p = props_of(&s, "Reunión");
    let got: Vec<(&str, &str)> = p.iter().map(|x| (x.0.as_str(), x.1.as_str())).collect();
    assert_eq!(got, [("Fecha", "date"), ("Lugar", "text"), ("Hecha", "checkbox")], "{p:#?}");
    assert_eq!(p[0].2, day_ms(2024, 3, 12));
    assert_eq!(p[1].2, json!("Sala 2"));
    assert_eq!(texts(&s, "Reunión"), [("paragraph".to_string(), "Acta.".to_string())]);
    // Untouched.
    assert!(props_of(&s, "Ideas").is_empty());
    assert_eq!(texts(&s, "Ideas")[0], ("paragraph".to_string(), "Nota: compra pan y leche".to_string()));
    assert!(props_of(&s, "Lista").is_empty());
    assert_eq!(texts(&s, "Lista").len(), 2);

    // Not a Notion export: nothing is taken, even lines that look like properties.
    let v = d.join("notas");
    std::fs::create_dir(&v).unwrap();
    std::fs::write(v.join("Diario.md"), "# Diario\n\nEstado: Hecho\nFecha: 12 de marzo de 2024\n\nHoy.\n").unwrap();
    let mut s2 = store(d, "notas.folio");
    import_from(&mut s2, vec![v], d).unwrap();
    assert!(props_of(&s2, "Diario").is_empty());
    assert!(texts(&s2, "Diario")[0].1.starts_with("Estado: Hecho"), "{:?}", texts(&s2, "Diario"));
}

#[test]
fn cancel_leaves_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let v = dir.path().join("v");
    std::fs::create_dir(&v).unwrap();
    for i in 0..20 {
        std::fs::write(v.join(format!("{i}.md")), "x").unwrap();
    }
    let mut s = store(dir.path(), "c.folio");
    let p = Progress::new();
    let prep = import::prepare(&ImportOptions { sources: vec![v], ..Default::default() }, &p).unwrap();
    p.cancel();
    let e = import::commit(&mut s, prep, &Limits::default(), &p).unwrap_err();
    assert!(e.is::<Cancelled>());
    assert_eq!(s.page_tree().unwrap().len(), 0);
}

/// 2,000 pages through Markdown and back, timed (`--ignored measure`; the peak memory is read
/// from outside the process).
#[test]
#[ignore]
fn measure_2000_pages() {
    let dir = tempfile::tempdir().unwrap();
    let mut a = store(dir.path(), "a.folio");
    let pic = a.add_attachment_bytes(&[7u8; 50_000], Some("foto.png"), None).unwrap().v1_relative_path();
    let mut pages = Vec::new();
    for i in 0..2000 {
        let parent = (i % 10 != 0).then(|| format!("p{}", i - i % 10));
        let mut blocks: Vec<Block> = (0..12)
            .map(|j| b(["paragraph", "bullet", "todo", "h2"][j % 4], &format!("Página {i}, bloque {j}: texto con **negrita** y [enlace](folio://open/p{})", (i + 1) % 2000), 0, json!({})))
            .collect();
        if i % 50 == 0 {
            blocks.push(b("image", &pic, 0, json!({})));
        }
        pages.push(page(&format!("p{i}"), parent.as_deref(), &format!("Página {i}"), blocks));
    }
    a.insert_pages(&pages, &|| false).unwrap();
    let t = web_time::Instant::now();
    let r = export_to(&a, ExportFormat::Markdown, ExportScope::Notebook, &dir.path().join("out"), false);
    let te = t.elapsed();
    let mut b2 = store(dir.path(), "b.folio");
    let t = web_time::Instant::now();
    let ri = import_from(&mut b2, vec![r.output.clone()], dir.path()).unwrap();
    let ti = t.elapsed();
    let tz = web_time::Instant::now();
    let rz = export_to(&a, ExportFormat::Markdown, ExportScope::Notebook, &dir.path().join("out.zip"), true);
    let tze = tz.elapsed();
    println!("MEASURE export {} pages / {} blocks / {:.1} MB in {te:?}; zip in {tze:?}; import {} pages / {} blocks in {ti:?}", r.pages, r.blocks, r.bytes as f64 / 1e6, ri.pages, ri.blocks);
    assert_eq!(ri.pages, 2000);
    let _ = rz;
}

#[test]
fn equations_and_diagrams_in_markdown() {
    use std::collections::HashMap;
    let kinds = |md: &str| -> Vec<(String, String)> {
        let mut r: HashMap<String, String> = HashMap::new();
        crate::mdin::parse(md, &mut r).blocks.into_iter().map(|b| (b.kind, b.text)).collect()
    };
    // Obsidian / Notion / GitHub ways of writing them.
    let k = kinds("Antes\n\n$$\nE = mc^2\n$$\n\n```mermaid\ngraph TD\n  A-->B\n```\n\n```math\n\\frac{a}{b}\n```\n\nTexto con $x_1$ en línea\n");
    assert_eq!(k[0], ("paragraph".into(), "Antes".into()));
    assert_eq!(k[1], ("equation".into(), "E = mc^2".into()));
    assert_eq!(k[2], ("mermaid".into(), "graph TD\n  A-->B".into()));
    assert_eq!(k[3], ("equation".into(), "\\frac{a}{b}".into()));
    assert_eq!(k[4].0, "paragraph");
    assert!(k[4].1.contains("$x_1$") || k[4].1.contains("$x\\_1$"), "{:?}", k[4]);
    // A one-line `$$…$$` paragraph is an equation too.
    assert_eq!(kinds("$$\\sqrt{2}$$")[0], ("equation".into(), "\\sqrt{2}".into()));

    // Export writes `$$` (or ```math when the source has a blank line) and ```mermaid, no markers.
    let blk = |kind: &str, text: &str| Block { id: String::new(), kind: kind.into(), text: text.into(), depth: 0, checked: None, extra: serde_json::Map::new() };
    struct NoLinks;
    impl crate::mdout::Links for NoLinks {
        fn page(&self, _: &str) -> Option<String> {
            None
        }
        fn asset(&mut self, _: &str) -> Option<String> {
            None
        }
    }
    let md = crate::mdout::render(&[blk("equation", "E = mc^2"), blk("equation", "a\n\nb"), blk("mermaid", "pie\n  \"A\" : 1")], &mut NoLinks);
    assert_eq!(md, "$$\nE = mc^2\n$$\n\n```math\na\n\nb\n```\n\n```mermaid\npie\n  \"A\" : 1\n```\n", "{md}");
}

#[test]
fn every_registered_exporter_has_a_writer() {
    let reg = folio_core::extensions::builtin();
    let ids: Vec<&str> = reg.exporters().map(|e| e.id.as_str()).collect();
    for f in [ExportFormat::Markdown, ExportFormat::Html, ExportFormat::Pdf, ExportFormat::Text] {
        assert_eq!(ExportFormat::of_exporter(f.exporter_id()), Some(f));
        assert!(ids.contains(&f.exporter_id()));
        // The descriptor's extension is the one written.
        assert_eq!(format!(".{}", reg.exporter(f.exporter_id()).unwrap().extension), f.ext());
    }
    assert_eq!(ids.len(), 4);
    assert_eq!(ExportFormat::of_exporter("com.ejemplo.github.export"), None);
}

#[test]
fn registered_importers_name_what_the_engine_reads() {
    let reg = folio_core::extensions::builtin();
    let md = reg.importer(folio_core::extensions::ids::IMPORT_MARKDOWN).unwrap();
    for name in ["a.md", "a.markdown", "a.txt", "a.html", "a.htm"] {
        assert!(md.reads_file(name), "{name}");
    }
    assert!(reg.importer(folio_core::extensions::ids::IMPORT_FOLDER).unwrap().folders);
    assert!(reg.importer(folio_core::extensions::ids::IMPORT_NOTION).unwrap().reads_file("Export.zip"));
    let one = reg.importer(folio_core::extensions::ids::IMPORT_ONENOTE).unwrap();
    for name in ["Trabajo.one", "Libreta.onetoc2", "Libreta.ONEPKG"] {
        assert!(one.reads_file(name) && crate::onenote::is_onenote_file(Path::new(name)), "{name}");
    }
    assert!(reg.importer(folio_core::extensions::ids::IMPORT_BACKUP).unwrap().reads_file(&format!("x.{}", folio_store::backup::BACKUP_EXT)));
}

/// «Voces conocidas»: the notebook's voices (names and prints) live in its database but never go into an export.
#[test]
fn voices_never_go_into_an_export() {
    const NAME: &str = "NombreDeVozSecretoLambda";
    let dir = tempfile::tempdir().unwrap();
    let mut a = store(dir.path(), "a.folio");
    fixture(&mut a);
    let v: Vec<f32> = vec![0.6, 0.8];
    a.voices_record_meeting(
        "m1",
        "raiz",
        &[folio_store::NewMeetingVoice { speaker: "Hablante 1".into(), model: "campp".into(), vector: v, speech_ms: 30_000, sample: None, state: folio_store::VOICE_NEW.into(), voice_id: None }],
    )
    .unwrap();
    a.voice_meeting_name("m1", "Hablante 1", &folio_store::NameAs::Name { name: NAME.into(), remember: true }).unwrap();
    assert_eq!(a.voices_count().unwrap(), 1);
    let out = dir.path().join("todo");
    export_to(&a, ExportFormat::Markdown, ExportScope::Notebook, &out, false);
    export_to(&a, ExportFormat::Html, ExportScope::Page("raiz".into()), &out.join("p.html"), false);
    export_to(&a, ExportFormat::Pdf, ExportScope::Page("raiz".into()), &out.join("p.pdf"), false);
    let mut files = 0;
    let mut stack = vec![out.clone()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
                continue;
            }
            files += 1;
            let b = std::fs::read(&p).unwrap();
            for needle in [NAME, "voice_meeting", "campp"] {
                assert!(!b.windows(needle.len()).any(|w| w == needle.as_bytes()), "{needle} in {}", p.display());
            }
        }
    }
    assert!(files >= 3, "{files}");
}

#[test]
fn inline_maths_survive_every_export_as_text() {
    let dir = tempfile::tempdir().unwrap();
    let mut a = store(dir.path(), "a.folio");
    let src = r"Área \(\pi r^2\) y **\(a*b\)** con [enlace \(x\)](https://e.com) y \(sin cerrar";
    a.insert_pages(&[page("m", None, "Mates", vec![b("paragraph", src, 0, json!({}))])], &|| false).unwrap();
    let md = dir.path().join("m.md");
    let r = export_to(&a, ExportFormat::Markdown, ExportScope::Page("m".into()), &md, false);
    let f = if r.output.is_file() { r.output.clone() } else { md.clone() };
    let text = std::fs::read_to_string(&f).unwrap();
    assert!(text.contains(src), "{text}");
    let h = dir.path().join("m.html");
    export_to(&a, ExportFormat::Html, ExportScope::Page("m".into()), &h, false);
    let html = std::fs::read_to_string(&h).unwrap();
    // As text, with the delimiters (a page with MathJax would draw them). A formula in a link is its
    // own span, so it gets its own <a> to the same address, like bold inside a link.
    assert!(html.contains(r"\(\pi r^2\)") && html.contains(r"<strong>\(a*b\)</strong>"), "{html}");
    assert!(html.contains(r#"<a href="https://e.com">\(x\)</a>"#), "{html}");
    let p = dir.path().join("m.pdf");
    export_to(&a, ExportFormat::Pdf, ExportScope::Page("m".into()), &p, false);
    assert!(std::fs::read(&p).unwrap().starts_with(b"%PDF"));
}

#[test]
fn notion_keeps_files_relations_equal_titles_order_and_toggles() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let id = |n: u8| format!("{:032x}", n as u128 * 0x5555);
    let top = format!(
        "# ¿Qué: pasa / aquí?\n\n[Zeta](Que%20pasa%20aqui/Zeta%20{z}.md)\n\n<details>\n<summary>Un **desplegable**</summary>\n\nDentro\n\n- uno\n    \n    <details>\n    <summary>Otro</summary>\n    \n    hondo\n    \n    </details>\n    \n\n</details>\n\nFuera\n\n[Alfa](https://www.notion.so/Alfa-{a}?pvs=21)\n\n[https://youtu.be/x](https://youtu.be/x)\n\n[https://example.com](https://example.com)\n\n[DB](DB%20{db}.csv)\n",
        db = id(4),
        z = id(2),
        a = id(3)
    );
    let csv = format!(
        "Name,Cost,Client,Attached\nSame,\"$1,200.50\",Alfa (Que%20pasa%20aqui/Alfa%20{a}.md),DB/photo%201.png\nSame,$3,\"Alfa (Que%20pasa%20aqui/Alfa%20{a}.md), Gone (Gone%20{x}.md)\",\"DB/photo%201.png, https://example.com/a.pdf\"\nAnother,,,\n",
        a = id(3),
        x = id(99)
    );
    let z = d.join("n.zip");
    zip_with(
        &z,
        &[
            (&format!("Que pasa aqui {}.md", id(1)), top.as_bytes()),
            (&format!("Que pasa aqui/Zeta {}.md", id(2)), b"# Zeta\n".as_slice()),
            (&format!("Que pasa aqui/Alfa {}.md", id(3)), b"# Alfa\n".as_slice()),
            (&format!("DB {}_all.csv", id(4)), csv.as_bytes()),
            (&format!("DB/Same {}.md", id(5)), b"# Same\n\nCost: $3\n\nsecond\n".as_slice()),
            (&format!("DB/Same {}.md", id(6)), b"# Same\n\nCost: $1,200.50\n\nfirst\n".as_slice()),
            (&format!("DB/Another {}.md", id(7)), b"# Another\n".as_slice()),
            ("DB/photo 1.png", b"\x89PNG\r\n\x1a\nnot really".as_slice()),
        ],
    );
    let mut s = store(d, "n.folio");
    let r = import_from(&mut s, vec![z], d).unwrap();
    let titles: Vec<String> = shape(&s).into_iter().map(|t| t.1).collect();
    // The whole title, not the file's name; subpages and rows in Notion's order (the top, by title).
    assert_eq!(titles, ["DB", "Same", "Same", "Another", "¿Qué: pasa / aquí?", "Zeta", "Alfa"]);
    let page = s.load_blocks(&meta_of(&s, "¿Qué: pasa / aquí?").id).unwrap();
    let got: Vec<(&str, &str, u32)> = page.iter().map(|b| (b.kind.as_str(), b.text.as_str(), b.depth)).collect();
    let alfa = format!("folio://open/{}", meta_of(&s, "Alfa").id);
    let zeta = format!("[Zeta](folio://open/{})", meta_of(&s, "Zeta").id);
    assert_eq!(
        got,
        [
            ("paragraph", zeta.as_str(), 0),
            ("toggle", "Un **desplegable**", 0),
            ("paragraph", "Dentro", 1),
            ("bullet", "uno", 1),
            ("toggle", "Otro", 2),
            ("paragraph", "hondo", 3),
            ("paragraph", "Fuera", 0),
            ("paragraph", format!("[Alfa]({alfa})").as_str(), 0),
            ("embed", "", 0),
            ("paragraph", "[https://example.com](https://example.com)", 0),
            ("paragraph", format!("[DB](folio://open/{})", meta_of(&s, "DB").id).as_str(), 0),
        ]
    );
    // The table: numbers, links to the client and the file itself.
    let block = &s.load_blocks(&meta_of(&s, "DB").id).unwrap()[0];
    let db = folio_core::database::Database::parse(&block.text).unwrap();
    use folio_core::database::PropType as T;
    let cols: Vec<(&str, T)> = db.properties.iter().map(|p| (p.name.as_str(), p.ty)).collect();
    assert_eq!(cols, [("Name", T::Text), ("Cost ($)", T::Number), ("Client", T::Text), ("Attached", T::Files)]);
    let cell = |r: usize, c: usize| db.rows[r].values[&db.properties[c].id].clone();
    assert_eq!(cell(0, 1), json!(1200.5));
    assert_eq!(cell(0, 2), json!(format!("[Alfa]({alfa})")));
    assert_eq!(cell(1, 2), json!(format!("[Alfa]({alfa}), Gone")));
    let file = cell(0, 3)[0].as_str().unwrap().to_string();
    assert!(file.starts_with("[photo 1.png](attachments/") && file.ends_with(".png)"), "{file}");
    assert_eq!(cell(1, 3), json!([file, "https://example.com/a.pdf"]));
    assert_eq!(cell(2, 3), json!([]));
    assert_eq!(r.attachments, 1);
    assert!(!r.skipped.lines().join(" ").contains("ninguna nota"), "{:?}", r.skipped.lines());
    // Each row opens its own page.
    for (row, text) in [(0, "first"), (1, "second")] {
        let name = cell(row, 0);
        let page = name.as_str().unwrap().strip_prefix("[Same](folio://open/").unwrap().trim_end_matches(')').to_string();
        assert_eq!(s.load_blocks(&page).unwrap()[0].text, text);
    }
}

/// A Notion workspace export as Notion made them in 2026 (structure of a real one, fake names): one folder per
/// teamspace, without id, holding a folder named only by an id; subpage folders named by the title alone; databases
/// as `Name <id>_all.csv` and a `Name/` folder; a teamspace with only attachments used by other pages.
fn teamspace_export(d: &Path) -> PathBuf {
    let id = |n: u8| format!("{:032x}", n as u128 * 0x4444);
    let (a, b) = (id(100), id(101));
    let p = |ts: &str, c: &str, rest: &str| format!("Export-c6b0917d/{ts}/{c}/{rest}");
    let inicio = format!(
        "# Inicio\n\n[Sub](Inicio/Sub%20{})\n\n![foto](../../Adjuntos/x/foto.png)\n\n[Perdida](Perdida%20{}.md)\n\n[Fuera](../../../Otra%20{}.md)\n",
        id(2),
        id(90),
        id(91)
    )
    .replace(&format!("Sub%20{}", id(2)), &format!("Sub%20{}.md", id(2)));
    let dup_a = format!("# Dup\n\nVer [Hija](Dup/Hija%20{}.md)\n", id(7));
    let diseno = format!("# Diseño\n\n[Inicio](../../Producto/{a}/Inicio%20{}.md)\n", id(1));
    let z = d.join("Export-teamspaces.zip");
    zip_with(
        &z,
        &[
            (&p("Producto", &a, &format!("Inicio {}.md", id(1))), inicio.as_bytes()),
            (&p("Producto", &a, &format!("Inicio/Sub {}.md", id(2))), b"# Sub\n\nhola\n".as_slice()),
            (&p("Producto", &a, &format!("Tareas {}_all.csv", id(3))), b"Nombre,Estado\nFila,Hecho\n".as_slice()),
            (&p("Producto", &a, &format!("Tareas/Fila {}.md", id(4))), b"# Fila\n\nEstado: Hecho\n".as_slice()),
            (&p("Producto", &a, &format!("Dup {}.md", id(5))), b"# Dup\n\nsin enlaces\n".as_slice()),
            (&p("Producto", &a, &format!("Dup {}.md", id(6))), dup_a.as_bytes()),
            (&p("Producto", &a, &format!("Dup/Hija {}.md", id(7))), b"# Hija\n".as_slice()),
            (&p("Producto", &a, &format!("Carpeta/Suelta {}.md", id(8))), b"# Suelta\n".as_slice()),
            (&p("Ingeniería", &b, &format!("Diseño {}.md", id(10))), diseno.as_bytes()),
            // A page and a database with the same title: the rows folder is the database's.
            (&p("Ingeniería", &b, &format!("Ventas {}.md", id(11))), b"# Ventas\n\nresumen\n".as_slice()),
            (&p("Ingeniería", &b, &format!("Ventas {}_all.csv", id(12))), b"Nombre\nEnero\n".as_slice()),
            (&p("Ingeniería", &b, &format!("Ventas/Enero {}.md", id(13))), b"# Enero\n".as_slice()),
            ("Export-c6b0917d/Adjuntos/x/foto.png", b"\x89PNG\r\n\x1a\nnot really".as_slice()),
        ],
    );
    z
}

fn import_opts(s: &mut Store, sources: Vec<PathBuf>, tmp: &Path, f: impl FnOnce(&mut ImportOptions)) -> ImportReport {
    let mut o = ImportOptions { sources, temp_dir: Some(tmp.to_path_buf()), ..Default::default() };
    f(&mut o);
    import(s, &o, &Progress::new()).unwrap()
}

/// (depth, title, is section, is folder) of the whole tree.
fn shape(s: &Store) -> Vec<(u32, String, bool, bool)> {
    let flag = |m: &folio_core::PageMeta, k: &str| m.extra.get(k) == Some(&json!(true));
    s.page_tree().unwrap().into_iter().map(|e| (e.depth, e.meta.title.clone(), flag(&e.meta, "isSection"), flag(&e.meta, "isFolder"))).collect()
}

#[test]
fn notion_teamspaces_become_sections() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let z = teamspace_export(d);
    // Listed without importing; the teamspace with only attachments is left out.
    let ts = notion_teamspaces(std::slice::from_ref(&z), &Limits::default()).unwrap();
    assert_eq!(ts, [Teamspace { name: "Ingeniería".into(), pages: 4 }, Teamspace { name: "Producto".into(), pages: 8 }]);

    let mut s = store(d, "ts.folio");
    let r = import_opts(&mut s, vec![z.clone()], d, |o| o.wrapper_title = Some("Importado · x".into()));
    assert_eq!(r.sections, 2);
    let tree = shape(&s);
    let titles: Vec<(u32, &str)> = tree.iter().map(|t| (t.0, t.1.as_str())).collect();
    assert_eq!(
        titles,
        [
            (0, "Ingeniería"),
            (1, "Diseño"),
            (1, "Ventas"),
            (1, "Ventas"),
            (2, "Enero"),
            (0, "Producto"),
            (1, "Carpeta"),
            (2, "Suelta"),
            (1, "Dup"),
            (1, "Dup"),
            (2, "Hija"),
            (1, "Inicio"),
            (2, "Sub"),
            (1, "Tareas"),
            (2, "Fila"),
        ],
        "{tree:#?}"
    );
    assert!(tree.iter().all(|t| !(t.1.len() == 32 && t.1.bytes().all(|c| c.is_ascii_hexdigit()))));
    assert!(tree[0].2 && tree[5].2 && !tree[1].2, "{tree:#?}");
    assert!(tree[6].3, "an unpaired folder is a folder: {tree:#?}");
    let enero = s.page_tree().unwrap().into_iter().find(|e| e.meta.title == "Enero").unwrap().meta.parent_id.unwrap();
    assert_eq!(s.load_blocks(&enero).unwrap()[0].kind, "database");
    assert!(!tree.iter().any(|t| t.3 && t.1 != "Carpeta"), "{tree:#?}");
    // The one page whose links point into `Dup/` holds it.
    let hija_parent = s.page_tree().unwrap().into_iter().find(|e| e.meta.title == "Hija").unwrap().meta.parent_id.unwrap();
    assert!(s.load_blocks(&hija_parent).unwrap().iter().any(|b| b.text.contains("Hija")));
    assert_eq!(r.attachments, 1, "the attachments-only teamspace still serves the pages: {:?}", r.skipped.lines());
    let notes = r.approximations.lines().join("\n");
    assert!(notes.contains("Enlaces a páginas que no venían en la exportación de Notion: 2"), "{notes}");
    assert!(!notes.contains("Enlaces no seguidos"), "{notes}");
    assert!(texts(&s, "Diseño")[0].1.contains("folio://open/"), "a link to another teamspace is followed");
    assert_eq!(s.sections().unwrap().len(), 2);
}

#[test]
fn notion_teamspaces_chosen_flat_and_into_existing_notebooks() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let z = teamspace_export(d);
    // Only some teamspaces: links into the others say so.
    let mut s = store(d, "uno.folio");
    let r = import_opts(&mut s, vec![z.clone()], d, |o| o.teamspaces = Some(vec!["ingeniería".into()]));
    assert_eq!(shape(&s).iter().map(|t| t.1.as_str()).collect::<Vec<_>>(), ["Ingeniería", "Diseño", "Ventas", "Ventas", "Enero"]);
    assert!(r.approximations.lines().join("\n").contains("Enlaces a páginas de teamspaces que no se importaron: 1"), "{:?}", r.approximations.lines());

    // Without sections (one notebook per teamspace): the teamspace's pages at the top.
    let mut f = store(d, "plano.folio");
    import_opts(&mut f, vec![z.clone()], d, |o| {
        o.teamspaces = Some(vec!["Producto".into()]);
        o.teamspaces_flat = true;
    });
    let top: Vec<String> = shape(&f).into_iter().filter(|t| t.0 == 0).map(|t| t.1).collect();
    assert_eq!(top, ["Carpeta", "Dup", "Dup", "Inicio", "Tareas"]);
    assert!(!f.has_sections().unwrap());

    // Into a notebook that has pages: they are kept, in «Páginas».
    let mut e = store(d, "existente.folio");
    let mine = e.create_page(None, "Ya estaba").unwrap();
    e.create_page(Some(&mine.id), "Hija mía").unwrap();
    import_opts(&mut e, vec![z.clone()], d, |o| o.wrapper_title = Some("Importado · x".into()));
    let tree = shape(&e);
    let top: Vec<(&str, bool)> = tree.iter().filter(|t| t.0 == 0).map(|t| (t.1.as_str(), t.2)).collect();
    assert_eq!(top, [("Páginas", true), ("Ingeniería", true), ("Producto", true)], "{tree:#?}");
    assert_eq!((tree[1].0, tree[1].1.as_str(), tree[2].1.as_str()), (1, "Ya estaba", "Hija mía"));

    // A notebook with sections and an import without teamspaces: a new section, not a page at the top…
    let v = d.join("vault");
    std::fs::create_dir_all(&v).unwrap();
    std::fs::write(v.join("Nota.md"), "hola").unwrap();
    let mut x = store(d, "secciones.folio");
    let sec = x.create_section("Trabajo").unwrap();
    import_opts(&mut x, vec![v.clone()], d, |o| o.wrapper_title = Some("Importado · vault".into()));
    let tree = shape(&x);
    assert_eq!(tree.iter().map(|t| (t.0, t.1.as_str(), t.2)).collect::<Vec<_>>(), [(0, "Trabajo", true), (0, "Importado · vault", true), (1, "Nota", false)]);
    // … and, unwrapped, the pages go into the first section.
    import_opts(&mut x, vec![v], d, |_| {});
    let nota = x.page_tree().unwrap().into_iter().filter(|e| e.meta.title == "Nota").map(|e| e.meta.parent_id).collect::<Vec<_>>();
    assert!(nota.contains(&Some(sec.id.clone())), "{nota:?}");

    // A cancelled import leaves «Páginas» undone too.
    let mut c = store(d, "cancel.folio");
    c.create_page(None, "Sola").unwrap();
    let p = Progress::new();
    let prep = import::prepare(&ImportOptions { sources: vec![z], temp_dir: Some(d.to_path_buf()), ..Default::default() }, &p).unwrap();
    p.cancel();
    assert!(import::commit(&mut c, prep, &Limits::default(), &p).is_err());
    assert_eq!(shape(&c).into_iter().map(|t| t.1).collect::<Vec<_>>(), ["Sola"]);
}

#[test]
fn notion_single_page_export_is_not_a_teamspace() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let id = |n: u8| format!("{:032x}", n as u128 * 0x5555);
    let z = d.join("pagina.zip");
    zip_with(
        &z,
        &[
            (&format!("Plan {}.md", id(1)), format!("# Plan\n\n[Paso](Plan/Paso%20{}.md)\n", id(2)).as_bytes()),
            (&format!("Plan/Paso {}.md", id(2)), b"# Paso\n".as_slice()),
        ],
    );
    assert!(notion_teamspaces(std::slice::from_ref(&z), &Limits::default()).unwrap().is_empty());
    let mut s = store(d, "p.folio");
    let r = import_opts(&mut s, vec![z], d, |_| {});
    assert_eq!(r.sections, 0);
    assert_eq!(shape(&s).into_iter().map(|t| (t.0, t.1)).collect::<Vec<_>>(), [(0, "Plan".to_string()), (1, "Paso".to_string())]);
}

#[test]
fn several_sources_get_a_wrapper_each() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    for n in ["uno", "dos"] {
        std::fs::create_dir_all(d.join(n)).unwrap();
        std::fs::write(d.join(n).join("a.md"), n).unwrap();
    }
    std::fs::write(d.join("suelta.md"), "x").unwrap();
    std::fs::write(d.join("otra.md"), "y").unwrap();
    let mut s = store(d, "w.folio");
    import_opts(&mut s, vec![d.join("uno"), d.join("dos"), d.join("suelta.md"), d.join("otra.md")], d, |o| o.wrapper_title = Some("Importado · x".into()));
    let top: Vec<String> = shape(&s).into_iter().filter(|t| t.0 == 0).map(|t| t.1).collect();
    assert_eq!(top, ["Importado · dos", "Importado · suelta", "Importado · x"]);
}

#[test]
fn a_section_copies_to_another_notebook() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let mut a = store(d, "a.folio");
    fixture(&mut a);
    let sec = a.create_section("Equipo").unwrap();
    let raiz = a.page_tree().unwrap().into_iter().find(|e| e.meta.title == "Página raíz").unwrap().meta.id;
    a.move_page(&raiz, Some(&sec.id), None).unwrap();
    let mut b2 = store(d, "b.folio");
    let r = copy_children(&a, &sec.id, &mut b2, Some(d), &Progress::new()).unwrap();
    assert_eq!(r.pages, 3);
    assert_eq!(r.attachments, 2);
    let tree = shape(&b2);
    assert_eq!(tree.iter().map(|t| (t.0, t.1.as_str())).collect::<Vec<_>>(), [(0, "Página raíz"), (1, "Hija"), (2, "Nieta")]);
    let (sa, sb) = (snapshot(&a), snapshot(&b2));
    let raiz_a = sa.iter().find(|p| p.0.ends_with("Página raíz")).unwrap();
    assert_eq!(raiz_a.1, sb[0].1);
    assert!(std::fs::read_dir(d).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().starts_with("folio-copy-")));
}

/// A real Notion export, given in `FOLIO_NOTION_REAL` (`--ignored`): only counts are printed, never names.
#[test]
#[ignore]
fn real_notion_export_counts() {
    let Some(z) = std::env::var_os("FOLIO_NOTION_REAL") else { return };
    let dir = tempfile::tempdir().unwrap();
    let ts = notion_teamspaces(&[PathBuf::from(&z)], &Limits::default()).unwrap();
    let mut s = store(dir.path(), "real.folio");
    let r = import_opts(&mut s, vec![PathBuf::from(z)], dir.path(), |_| {});
    let tree = s.page_tree().unwrap();
    let hex = tree.iter().filter(|e| e.meta.title.len() == 32 && e.meta.title.bytes().all(|c| c.is_ascii_hexdigit())).count();
    let mut sib: std::collections::HashMap<(Option<String>, String), usize> = Default::default();
    for e in &tree {
        *sib.entry((e.meta.parent_id.clone(), e.meta.title.to_lowercase())).or_default() += 1;
    }
    let dups: usize = sib.values().filter(|n| **n > 1).map(|n| n - 1).sum();
    let folder_dups = tree.iter().filter(|e| e.meta.extra.get("isFolder") == Some(&json!(true)) && sib[&(e.meta.parent_id.clone(), e.meta.title.to_lowercase())] > 1).count();
    let db_rows_dups: usize = sib.iter().filter(|(k, n)| **n > 1 && k.0.as_ref().is_some_and(|p| s.load_blocks(p).unwrap().first().is_some_and(|b| b.kind == "database"))).map(|(_, n)| n - 1).sum();
    let mut kinds: std::collections::BTreeMap<String, usize> = Default::default();
    let (mut html, mut linked, mut rows, mut cells) = (0, 0, 0, std::collections::BTreeMap::<&str, usize>::new());
    for e in &tree {
        for b in s.load_blocks(&e.meta.id).unwrap() {
            html += usize::from(b.kind == "code" && b.extra.get("codeLanguage") == Some(&json!("html")) && b.text.starts_with('<'));
            if let Some(db) = (b.kind == "database").then(|| folio_core::database::Database::parse(&b.text)).flatten() {
                rows += db.rows.len();
                linked += db.rows.iter().filter(|r| r.values.get("p_title").and_then(Value::as_str).is_some_and(|t| t.contains("folio://open/"))).count();
                db.properties.iter().for_each(|p| *cells.entry(p.ty.stored()).or_default() += 1);
            }
            *kinds.entry(b.kind).or_default() += 1;
        }
    }
    println!("REAL blocks={kinds:?} html_as_code={html} db_rows={rows} db_rows_with_page={linked} db_columns={cells:?}");
    println!("REAL dup_with_folder={folder_dups} dup_rows_of_databases={db_rows_dups}");
    let roots = tree.iter().filter(|e| e.depth == 0).count();
    let folders = tree.iter().filter(|e| e.meta.extra.get("isFolder") == Some(&json!(true))).count();
    let depth = tree.iter().map(|e| e.depth).max().unwrap_or(0);
    println!("REAL teamspaces={} pages_per_ts={:?} sections={} roots={} pages={} hex_titles={hex} dup_siblings={dups} folders={folders} max_depth={depth} attachments={} databases={}", ts.len(), ts.iter().map(|t| t.pages).collect::<Vec<_>>(), s.sections().unwrap().len(), roots, r.pages, r.attachments, r.databases);
    for (what, n, _) in r.approximations.0.iter().chain(r.skipped.0.iter()) {
        println!("REAL note: {what}: {n}");
    }
}

/// Imports every OneNote file and notebook folder under `FOLIO_TEST_ONENOTE_DIR` (public samples,
/// for instance onenote.rs' `crates/parser/tests/samples`; never the owner's notebooks) and prints
/// what came out. Without the variable it does nothing.
#[test]
fn onenote_samples_from_env() {
    let Some(root) = std::env::var_os("FOLIO_TEST_ONENOTE_DIR") else { return };
    let mut found: Vec<PathBuf> = Vec::new();
    fn walk(d: &Path, out: &mut Vec<PathBuf>) {
        let mut rd: Vec<_> = std::fs::read_dir(d).unwrap().flatten().map(|e| e.path()).collect();
        rd.sort();
        for p in rd {
            if p.is_dir() {
                walk(&p, out);
            } else if crate::onenote::is_onenote_file(&p) && !p.to_string_lossy().contains("RecycleBin") && !p.to_string_lossy().contains("malformed") {
                out.push(p);
            }
        }
    }
    walk(Path::new(&root), &mut found);
    let mut failed = Vec::new();
    for f in found {
        if std::fs::metadata(&f).unwrap().len() > 50 * 1024 * 1024 {
            continue;
        }
        let dir = tempfile::tempdir().unwrap();
        let mut s = store(dir.path(), "n.folio");
        match import_from(&mut s, vec![f.clone()], dir.path()) {
            Ok(r) => {
                let snap = snapshot(&s);
                let mut kinds: std::collections::BTreeMap<String, usize> = Default::default();
                for p in &snap {
                    for b in &p.1 {
                        *kinds.entry(b.0.clone()).or_default() += 1;
                    }
                }
                println!("OK {} pages={} onenote={} attachments={} kinds={kinds:?}", f.display(), r.pages, r.onenote, r.attachments);
                for l in r.approximations.lines().iter().chain(r.skipped.lines().iter()) {
                    println!("    {l}");
                }
                if std::env::var_os("FOLIO_TEST_ONENOTE_DUMP").is_some() {
                    for p in &snap {
                        println!("  # {}", p.0);
                        for b in p.1.iter().take(40) {
                            println!("    {} d{} {:?} {}", b.0, b.2, b.3, b.1.chars().take(100).collect::<String>());
                        }
                    }
                }
            }
            Err(e) if e.to_string().contains("no tiene ninguna página") => println!("EMPTY {}", f.display()),
            Err(e) => {
                println!("ERR {} {e:#}", f.display());
                failed.push(f);
            }
        }
    }
    assert!(failed.is_empty(), "{failed:?}");
}

/// A OneNote section with an attached Word file (MIT sample from Microsoft's Interop-TestSuites,
/// `testdata/onenote/LICENSE`), imported as the `.one` file, as a notebook folder and as the ZIP
/// that OneNote for the web exports.
#[test]
fn onenote_section_as_file_folder_and_zip() {
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/onenote/OneWithFileData.one");
    let bytes = std::fs::read(&sample).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let folder = d.join("Mi libreta");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("Trabajo.one"), &bytes).unwrap();
    let zip = d.join("Mi libreta.zip");
    zip_with(&zip, &[("Mi libreta/Trabajo.one", &bytes)]);
    for (src, top) in [(sample.clone(), "OneWithFileData"), (folder.clone(), "Trabajo"), (zip.clone(), "Trabajo")] {
        let mut s = store(d, &format!("n{}.folio", top.len() + src.to_string_lossy().len()));
        let r = import_from(&mut s, vec![src.clone()], d).unwrap();
        assert_eq!(r.onenote, 1, "{src:?}");
        assert_eq!(r.attachments, 1, "{src:?}");
        let snap = snapshot(&s);
        let titles: Vec<&str> = snap.iter().map(|p| p.0.as_str()).collect();
        assert_eq!(titles, [top.to_string(), format!("{top} / Sin título")], "{src:?}");
        // The OneNote section is a folder.
        let section = s.page_tree().unwrap().into_iter().find(|e| e.meta.title == top).unwrap();
        assert_eq!(s.page_meta(&section.meta.id).unwrap().unwrap().extra.get("isFolder"), Some(&Value::Bool(true)), "{src:?}");
        let page = &snap[1].1;
        assert_eq!(page.len(), 1, "{page:#?}");
        assert_eq!(page[0].0, "file");
        assert!(page[0].1.starts_with("attachments/") && page[0].1.ends_with(".docx"), "{page:#?}");
    }
}

#[test]
fn onenote_rejects_a_file_that_is_not_onenote() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    std::fs::write(d.join("falso.one"), b"not a OneNote file at all").unwrap();
    let mut s = store(d, "n.folio");
    assert!(import_from(&mut s, vec![d.join("falso.one")], d).is_err());
    assert!(s.page_tree().unwrap().is_empty());
}

/// A folder of web pages: titles, links between them, pictures next to them and inside them.
#[test]
fn web_pages_import_as_pages() {
    let dir = tempfile::tempdir().unwrap();
    let web = dir.path().join("web");
    std::fs::create_dir_all(web.join("img")).unwrap();
    let png = b"\x89PNG\r\n\x1a\nuno";
    std::fs::write(web.join("img/foto.png"), png).unwrap();
    use base64::Engine as _;
    let inside = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
    std::fs::write(
        web.join("uno.html"),
        format!("<html><head><title>Página uno</title></head><body><h1>Página uno</h1><p>Va a <a href=\"dos.htm\">la otra</a>.</p><img src=\"img/foto.png\"><img src=\"data:image/png;base64,{}\"><ul><li>a<ul><li>b</li></ul></li></ul></body></html>", inside(b"\x89PNG\r\n\x1a\ndos")),
    )
    .unwrap();
    std::fs::write(web.join("dos.htm"), format!("<p>Suelta</p><img src='data:image/png;base64,{}'>", inside(b"\x89PNG\r\n\x1a\ntres"))).unwrap();
    let tmp = dir.path().join("tmp");
    let mut s = store(dir.path(), "h.folio");
    let r = import_from(&mut s, vec![web.clone()], &tmp).unwrap();
    assert_eq!((r.pages, r.attachments), (2, 3), "{r:?}");
    let tree = s.page_tree().unwrap();
    let id = |t: &str| tree.iter().find(|e| e.meta.title == t).unwrap_or_else(|| panic!("{t}")).meta.id.clone();
    let uno: Vec<(String, String)> = s.load_blocks(&id("Página uno")).unwrap().into_iter().map(|b| (b.kind, b.text)).collect();
    assert_eq!(uno.iter().map(|b| b.0.as_str()).collect::<Vec<_>>(), ["paragraph", "image", "image", "bullet", "bullet"], "{uno:?}");
    assert_eq!(uno[0].1, format!("Va a [la otra](folio://open/{}).", id("dos")));
    assert!(uno[1].1.starts_with("attachments/") && uno[2].1.starts_with("attachments/") && uno[1].1 != uno[2].1);
    assert_eq!(std::fs::read_dir(&tmp).map(|d| d.count()).unwrap_or(0), 0, "nothing temporary is left");

    // Next to notes, a web page is a file they link to.
    std::fs::write(web.join("nota.md"), "[abrir](dos.htm)").unwrap();
    let mut n = store(dir.path(), "n.folio");
    let r = import_from(&mut n, vec![web], &tmp).unwrap();
    assert_eq!((r.pages, r.attachments), (1, 1), "{r:?}");
}

#[test]
fn text_export_has_the_words_and_no_marks() {
    let dir = tempfile::tempdir().unwrap();
    let mut a = store(dir.path(), "a.folio");
    fixture(&mut a);
    let p = dir.path().join("p.txt");
    let r = export_to(&a, ExportFormat::Text, ExportScope::Page("raiz".into()), &p, false);
    assert_eq!(r.attachments, 0);
    let t = std::fs::read_to_string(&p).unwrap();
    assert!(t.starts_with("Página raíz\n===========\n"), "{t}");
    for want in ["Hola negrita, cursiva", "- viñeta\n  - anidada", "1. primero\n2. segundo", "informe final.pdf", "println!"] {
        assert!(t.contains(want), "{want} in {t}");
    }
    for not in ["<!--", "**", "folio://", "attachments/", "{\""] {
        assert!(!t.contains(not), "{not} in {t}");
    }
}

/// A notebook as Evernote exports it (the format of its DTD, invented notes): files by their MD5, tasks apart from the
/// text, links between notes, an encrypted text, a reminder.
#[test]
fn evernote_notebook() {
    use base64::Engine as _;
    use md5::{Digest, Md5};
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let (png, pdf) = (b"\x89PNG\r\n\x1a\nnot really".as_slice(), b"%PDF-1.4 x".as_slice());
    let hash = |b: &[u8]| Md5::digest(b).iter().map(|x| format!("{x:02x}")).collect::<String>();
    let b64 = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b).as_bytes().chunks(9).map(|c| String::from_utf8_lossy(c).into_owned()).collect::<Vec<_>>().join("\n");
    let note = |title: &str, body: &str, rest: &str| format!("<note><title>{title}</title><created>20200102T030405Z</created><updated>20210102T030405Z</updated>{rest}<content><![CDATA[<?xml version=\"1.0\" encoding=\"UTF-8\"?><!DOCTYPE en-note SYSTEM \"http://xml.evernote.com/pub/enml2.dtd\"><en-note>{body}</en-note>]]></content></note>");
    // (the DTD puts `content` second; here last, so the order does not matter to the reader)
    let task = |t: &str, s: &str, st: &str, more: &str| format!("<task><title>{t}</title><created>20200101T000000Z</created><updated>20200101T000000Z</updated><taskStatus>{st}</taskStatus><inNote>true</inNote><taskFlag>true</taskFlag><sortWeight>{s}</sortWeight><noteLevelID>i{s}</noteLevelID><taskGroupNoteLevelID>g1</taskGroupNoteLevelID>{more}</task>");
    let first = note(
        "Viaje &amp; más",
        &format!(
            "<div>Hola <a href=\"evernote:///view/1/s1/aa/bb/\">Segunda</a> y <a href=\"evernote:///view/1/s1/cc/dd/\">Perdida</a></div><div><en-media type=\"image/png\" hash=\"{}\"/></div><div style=\"--en-task-group:true; --en-id:g1;\"></div><en-crypt hint=\"perro\">QUJD</en-crypt><div>fin</div>",
            hash(png)
        ),
        &format!(
            "<tag>casa</tag><tag>viaje</tag><note-attributes><source-url>https://example.com/a</source-url><reminder-time>20260701T083000Z</reminder-time></note-attributes>{}{}<resource><data encoding=\"base64\">{}</data><mime>image/png</mime><resource-attributes><file-name>foto 100%.png</file-name></resource-attributes></resource><resource><data encoding=\"base64\">{}</data><mime>application/pdf</mime></resource>",
            task("Segundo", "B", "completed", ""),
            task("Primero", "A", "open", "<dueDate>20260701T083000Z</dueDate><dueDateUIOption>date_time</dueDateUIOption><timeZone>Europe/Madrid</timeZone><recurrence>RRULE:FREQ=WEEKLY</recurrence><reminder><created>x</created></reminder>"),
            b64(png),
            b64(pdf)
        ),
    );
    let second = note("Segunda", "<div>otra</div>", "");
    let head = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE en-export SYSTEM \"http://xml.evernote.com/pub/evernote-export4.dtd\">\n<en-export export-date=\"20260101T000000Z\" application=\"Evernote\" version=\"10\">\n";
    let one = d.join("Personal.enex");
    std::fs::write(&one, format!("{head}{first}\n{second}</en-export>")).unwrap();

    let mut s = store(d, "ev.folio");
    let r = import_from(&mut s, vec![one.clone()], d).unwrap();
    assert_eq!((r.evernote, r.pages, r.attachments), (2, 2, 2), "{:?} {:?}", r.approximations.lines(), r.skipped.lines());
    let m = meta_of(&s, "Viaje & más");
    assert_eq!(m.extra["tags"], json!(["casa", "viaje"]));
    assert_eq!(m.extra["createdAt"], json!("2020-01-02T03:04:05Z"));
    let p = props_of(&s, "Viaje & más");
    assert_eq!((p[0].0.as_str(), p[0].1.as_str(), &p[0].2), ("Origen", "url", &json!("https://example.com/a")));
    let b = s.load_blocks(&m.id).unwrap();
    let kinds: Vec<&str> = b.iter().map(|b| b.kind.as_str()).collect();
    assert_eq!(kinds, ["task", "paragraph", "image", "task", "task", "callout", "paragraph", "file"], "{b:#?}");
    let t = |i: usize| crate::task_block::parse(&b[i].text).unwrap();
    assert_eq!(t(0).title, "Viaje & más");
    assert_eq!((t(3).title.as_str(), t(3).done(), t(3).due.as_deref(), t(3).reminder, t(3).recurring_rule.as_deref()), ("Primero", false, Some("2026-07-01T10:30"), true, Some("FREQ=WEEKLY")));
    assert_eq!((t(4).title.as_str(), t(4).done()), ("Segundo", true));
    assert_eq!(b[1].text, format!("Hola [Segunda](folio://open/{}) y [Perdida](evernote:///view/1/s1/cc/dd/)", meta_of(&s, "Segunda").id));
    assert!(b[2].text.contains("attachments/") || b[2].extra["url"].as_str().unwrap().contains("attachments/"));
    assert!(b[5].text.contains("perro"));
    let notes = r.approximations.lines().join("\n");
    for what in ["Enlaces a notas", "Texto cifrado", "Recordatorios"] {
        assert!(notes.contains(what), "{what}: {notes}");
    }

    // A folder with several: each notebook apart. A file cut in half gives what it has; another kind of file, an error.
    let many = d.join("varias");
    std::fs::create_dir(&many).unwrap();
    std::fs::write(many.join("Uno.enex"), format!("{head}{second}</en-export>")).unwrap();
    let cut = format!("{head}{}{}", note("Entera", "<div>x</div>", ""), &first[..first.len() / 2]);
    std::fs::write(many.join("Dos.enex"), cut).unwrap();
    let mut s = store(d, "varias.folio");
    let r = import_from(&mut s, vec![many], d).unwrap();
    assert_eq!(r.evernote, 2);
    assert!(r.skipped.lines().join(" ").contains("cortados"), "{:?}", r.skipped.lines());
    assert_eq!(shape(&s), [(0, "Dos".to_string(), false, true), (1, "Entera".into(), false, false), (0, "Uno".into(), false, true), (1, "Segunda".into(), false, false)]);
    let bad = d.join("no.enex");
    std::fs::write(&bad, "hola").unwrap();
    assert!(import_from(&mut s, vec![bad], d).unwrap_err().to_string().contains(".enex"));
}

/// A page as Notion's «HTML» export writes it (the shape of a real one of 2026; the words are invented).
fn notion_page(id: &str, header: &str, title: &str, props: &str, body: &str) -> String {
    let props: String = props
        .lines()
        .filter_map(|l| l.split_once('|'))
        .map(|(ty, r)| {
            let (name, value) = r.split_once('|').unwrap();
            format!("<tr class=\"property-row property-row-{ty}\"><th><span class=\"icon property-icon\"><img src=\"https://www.notion.so/icons/x_gray.svg\"/></span>{name}</th><td>{value}</td></tr>")
        })
        .collect();
    format!("<html><head><meta charset=\"utf-8\"/><title>{title}</title><style>/* x */ body {{ }}</style></head><body><article id=\"{id}\" class=\"page sans\"><header>{header}<h1 class=\"page-title\" dir=\"auto\">{title}</h1><p class=\"page-description\" dir=\"auto\"></p><table class=\"properties\"><tbody>{props}</tbody></table></header><div class=\"page-body\">{body}</div></article><span class=\"sans\" style=\"font-size:14px;padding-top:2em\"></span></body></html>")
}

#[test]
fn notion_html_export() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let id = |n: u8| format!("{:032x}", n as u128 * 0x3333_0000_1111);
    let (home, sub, db, r1, r2) = (id(1), id(2), id(3), id(4), id(5));
    let body = format!(
        "<p class=\"\">Hola <strong>mundo</strong> y <mark class=\"highlight-yellow_background\" data-notion-highlight=\"yellow_background\">marca</mark></p>\
<nav class=\"block-color-gray table_of_contents\"><div class=\"table_of_contents-item\"><a class=\"table_of_contents-link\" href=\"#a\">Uno</a></div></nav>\
<h2 id=\"a\" class=\"block-color-blue_background\">Uno</h2>\
<ul class=\"bulleted-list\"><li style=\"list-style-type:disc\">a<ul class=\"bulleted-list\"><li style=\"list-style-type:circle\">b</li></ul></li></ul>\
<ol type=\"1\" class=\"numbered-list\" start=\"1\"><li>n</li></ol>\
<ul class=\"to-do-list\"><li><input type=\"checkbox\" class=\"checkbox checkbox-on\" disabled=\"\" checked=\"\"/><span class=\"to-do-children-checked\">hecho</span><div class=\"indented\"><p class=\"\">dentro</p></div></li></ul>\
<details open=\"\"><summary>Pliega</summary><div class=\"indented\"><p class=\"\">oculto</p></div></details>\
<details open=\"\" class=\"\"><summary style=\"font-weight:600\"><h2 style=\"display:inline-block\">Título que pliega</h2></summary><div class=\"indented\"><p class=\"\">más</p></div></details>\
<aside class=\"block-color-gray_background callout\" data-notion-callout-icon=\"💡\" style=\"display:flex\"><div style=\"font-size:1.5em\"><span class=\"icon\" data-emoji=\"💡\">💡</span></div><div style=\"width:100%\"><strong>Ojo</strong> con esto<ul class=\"bulleted-list\"><li>uno</li></ul></div></aside>\
<blockquote class=\"\">cita</blockquote><hr/>\
<div><link rel=\"stylesheet\" href=\"https://x/prism.css\"/><pre class=\"code code-wrap\"><code class=\"language-Python\" style=\"white-space:pre-wrap\">a = 1<br/>b = &quot;2&quot;</code></pre></div>\
<div class=\"column-list\"><div style=\"width:50%\" class=\"column\" data-notion-column-ratio=\"0.5\"><p class=\"\">izq</p></div><div style=\"width:50%\" class=\"column\" data-notion-column-ratio=\"0.5\"><h3>der</h3><p class=\"\">más</p></div></div>\
<figure class=\"image\"><a href=\"Inicio/foto%20mia.png\"><img style=\"width:336px\" src=\"Inicio/foto%20mia.png\"/></a><figcaption>Un pie</figcaption></figure>\
<figure><div class=\"source\"><a href=\"Inicio/hoja.pdf\" data-notion-file=\"\">hoja.pdf</a></div></figure>\
<figure><div class=\"source\"><a href=\"https://www.youtube.com/watch?v=x\">https://www.youtube.com/watch?v=x</a></div></figure>\
<figure><a href=\"https://ejemplo.es/\" class=\"bookmark source\"><div class=\"bookmark-info\"><div class=\"bookmark-text\"><div class=\"bookmark-title\">Ejemplo</div></div></div></a></figure>\
<figure class=\"equation\"><style>@import url('x')</style><div class=\"equation-container\"><span class=\"katex-display\"><span class=\"katex\"><math><semantics><mrow><mi>E</mi></mrow><annotation encoding=\"application/x-tex\">E=mc^2</annotation></semantics></math><span class=\"katex-html\">Emc</span></span></span></div></figure>\
<table class=\"simple-table\"><tbody><tr><td>c1</td><td>c2</td></tr><tr><td>c3</td><td><a href=\"https://a.es\">c4</a></td></tr></tbody></table>\
<figure class=\"link-to-page\"><a href=\"Inicio/Hija%20{sub}.html\" data-notion-page-id=\"x\"><img class=\"icon notion-static-icon\" src=\"https://www.notion.so/icons/run_gray.svg\"/>Hija</a></figure>\
<div class=\"collection-content\"><h4 class=\"collection-title\">Tareas</h4><a href=\"Tareas%20{db}.html\"><code>Tareas {db}.html</code></a><br/><div style=\"font-size:0.7em\"><b>Database: Notas</b><br/>depuración<table><tbody><tr><th>x</th></tr></tbody></table></div></div>\
<ul class=\"toggle\"><li><div><span class=\"user\" style=\"padding:0.2em\"><img src=\"https://s3/x\" class=\"icon user-icon\"/><span><b>Ana Pérez</b></span></span><time style=\"font-size:0.8em\">Jan 2, 2026, 3:04 PM</time></div><div style=\"padding:0.2em\">Me gusta</div><div></div></li></ul>"
    );
    let home_html = notion_page(&home, "<img class=\"page-cover-image\" src=\"Inicio/tapa.png\" style=\"object-position:center 50%\"/><div class=\"page-header-icon page-header-icon-with-cover\"><img class=\"icon\" src=\"Inicio/icono.png\"/></div>", "Inicio: ¿qué?", "", &body);
    let row = |n: &str, st: &str, tel: &str| {
        notion_page(
            "x",
            "<div class=\"page-header-icon undefined\"><img class=\"icon notion-static-icon\" src=\"https://www.notion.so/icons/target_gray.svg\"/></div>",
            n,
            &format!("status|Fase|<span class=\"status-value select-value-color-green\"><div class=\"status-dot\"></div>{st}</span>\nselect|Tamaño|<span class=\"selected-value select-value-color-red\">{n}-1</span>\nmulti_select|Temas|<span class=\"selected-value\">casa</span><span class=\"selected-value\">obra</span>\ndate|Fecha|<time datetime=\"2026-05-26\">May 10, 2026 → May 26, 2026</time>\nperson|Quién|<span class=\"user\"><img src=\"a.png\" class=\"icon user-icon\"/>Ana Pérez</span>\ntext|Teléfono|{tel}\ncheckbox|Listo|<input type=\"checkbox\" class=\"checkbox checkbox-on\" disabled=\"\"/>\nrelation|Va con|<a href=\"../Hija%20{sub}.html\">Hija</a>"),
            "<p class=\"\">De la fila</p>",
        )
    };
    let csv = format!("\u{feff}Name,Fase,Fecha,Listo,Quién,Tamaño,Teléfono,Temas,Va con\nPan,Hecha,\"May 10, 2026 → May 26, 2026\",Yes,Ana Pérez,Pan-1,0123,\"casa, obra\",Hija (../Hija%20{sub}.html)\nSal,Idea,\"May 10, 2026 → May 26, 2026\",Yes,Ana Pérez,Sal-1,0456,\"casa, obra\",\n");
    let inner = d.join("in.zip");
    zip_with(
        &inner,
        &[
            ("index.html", b"<html></html>".as_slice()),
            (&format!("Inicio {home}.html"), home_html.as_bytes()),
            ("Inicio/foto mia.png", b"\x89PNG\r\n\x1a\nfoto"),
            ("Inicio/tapa.png", b"\x89PNG\r\n\x1a\ntapa"),
            ("Inicio/icono.png", b"\x89PNG\r\n\x1a\nicono"),
            ("Inicio/hoja.pdf", b"%PDF-1.4"),
            (&format!("Inicio/Hija {sub}.html"), notion_page(&sub, "", "Hija", "", "<p class=\"\">hija</p>").as_bytes()),
            (&format!("Inicio/Tareas {db}_all.csv"), csv.as_bytes()),
            (&format!("Inicio/Tareas/Pan {r1}.html"), row("Pan", "Hecha", "0123").as_bytes()),
            (&format!("Inicio/Tareas/Sal {r2}.html"), row("Sal", "Idea", "0456").as_bytes()),
        ],
    );
    let z = d.join("html.zip");
    zip_with(&z, &[("ExportBlock-Part-1.zip", &std::fs::read(&inner).unwrap())]);
    assert!(notion_teamspaces(std::slice::from_ref(&z), &Limits::default()).unwrap().is_empty());
    let mut s = store(d, "html.folio");
    let r = import_from(&mut s, vec![z], d).unwrap();
    assert!(r.notion && r.databases == 1 && r.pages == 5, "{r:#?}");
    assert_eq!(r.attachments, 4, "{r:#?}");
    assert!(r.skipped.is_empty(), "{r:#?}");
    let snap = snapshot(&s);
    assert_eq!(snap.iter().map(|p| p.0.as_str()).collect::<Vec<_>>(), ["Inicio: ¿qué?", "Inicio: ¿qué? / Hija", "Inicio: ¿qué? / Tareas", "Inicio: ¿qué? / Tareas / Pan", "Inicio: ¿qué? / Tareas / Sal"]);
    let got: Vec<(&str, u8)> = snap[0].1.iter().map(|b| (b.0.as_str(), b.2)).collect();
    assert_eq!(
        got,
        [
            ("paragraph", 0), ("toc", 0), ("h2", 0), ("bullet", 0), ("bullet", 1), ("numbered", 0), ("todo", 0), ("paragraph", 1), ("toggle", 0), ("paragraph", 1), ("toggle", 0), ("paragraph", 1),
            ("callout", 0), ("bullet", 1), ("quote", 0), ("divider", 0), ("code", 0), ("column_list", 0), ("image", 0), ("file", 0), ("embed", 0), ("bookmark", 0), ("equation", 0), ("table", 0),
            ("paragraph", 0), ("paragraph", 0), ("toggle", 0), ("paragraph", 1)
        ],
        "{:#?}",
        snap[0].1
    );
    let at = |k: &str| snap[0].1.iter().find(|b| b.0 == k).unwrap();
    assert_eq!(at("paragraph").1, "Hola **mundo** y ==marca==");
    assert_eq!(at("h2").4["appearance"]["backgroundRole"], "secondary");
    assert_eq!(at("todo").3, Some(true));
    assert_eq!((at("callout").1.as_str(), &at("callout").4["icon"]), ("**Ojo** con esto", &json!("💡")));
    assert_eq!((at("code").1.as_str(), &at("code").4["codeLanguage"]), ("a = 1\nb = \"2\"", &json!("python")));
    let c = crate::composite::Columns::parse(&at("column_list").1, &mut || "n".into()).unwrap();
    assert_eq!(c.columns.iter().map(|c| c.blocks.iter().map(|b| b.text.as_str()).collect::<Vec<_>>()).collect::<Vec<_>>(), [vec!["izq"], vec!["der", "más"]]);
    assert!(at("image").1 == "Un pie" && at("image").4["url"].as_str().unwrap().starts_with("attachments/"));
    assert!(at("file").1.starts_with("attachments/"));
    assert_eq!(at("equation").1, "E=mc^2");
    let m = meta_of(&s, "Inicio: ¿qué?");
    assert!(m.emoji.as_deref().unwrap().starts_with("attachments/"));
    assert!(m.extra["cover"]["value"].as_str().unwrap().starts_with("attachments/"));
    let links: Vec<&String> = snap[0].1.iter().filter(|b| b.1.contains("folio://open/")).map(|b| &b.1).collect();
    assert_eq!(links.len(), 2, "{links:?}");
    assert!(snap[0].1.last().unwrap().1.contains("**Ana Pérez** · Jan 2, 2026, 3:04 PM\nMe gusta"), "{:?}", snap[0].1.last());
    // The types the export says: a select whose values are all different, a phone that is not a number.
    assert_eq!(meta_of(&s, "Pan").emoji.as_deref(), Some("🎯"));
    let p = props_of(&s, "Pan");
    let of = |n: &str| p.iter().find(|x| x.0 == n).map(|x| (x.1.as_str(), x.2.clone())).unwrap();
    assert_eq!(of("Fase"), ("status", json!("Hecha")));
    assert_eq!(of("Tamaño"), ("select", json!("Pan-1")));
    assert_eq!(of("Temas"), ("multi_select", json!(["casa", "obra"])));
    assert_eq!(of("Teléfono"), ("text", json!("0123")));
    assert_eq!(of("Quién"), ("text", json!("Ana Pérez")));
    assert_eq!(of("Listo"), ("checkbox", json!(true)));
    assert_eq!(of("Fecha"), ("date", day_ms(2026, 5, 10)));
    assert_eq!(of("Va con"), ("text", json!("Hija")));
    let db = snap[2].1.iter().find(|b| b.0 == "database").unwrap();
    let db = folio_core::database::Database::parse(&db.1).unwrap();
    let ty = |n: &str| db.properties.iter().find(|p| p.name == n).map(|p| (p.ty, p.options.len())).unwrap();
    use folio_core::database::PropType::*;
    assert_eq!([ty("Fase"), ty("Tamaño"), ty("Temas"), ty("Teléfono"), ty("Quién"), ty("Listo"), ty("Fecha")], [(Select, 2), (Select, 2), (MultiSelect, 2), (Text, 0), (Text, 0), (Checkbox, 0), (Date, 0)]);
}

#[test]
fn a_panel_is_exported_view_by_view() {
    use folio_core::database::{Database, TITLE, ViewType};
    let mut db = Database::with_chart();
    db.properties[1].options = vec!["Casa".into(), "Ocio".into()];
    let (tag, title) = (db.properties[1].id.clone(), db.title_property().id.clone());
    let amount = db.properties[2].id.clone();
    for (n, o) in [("Pan", "Casa"), ("Cine", "Ocio")] {
        db.add_row_with(&[(&title, n.into()), (&tag, o.into()), (&amount, 5.into())]);
    }
    let p = db.add_view(ViewType::Panel);
    let mut block = folio_core::Block { id: "b1".into(), kind: "database".into(), text: db.encode(), depth: 0, checked: None, extra: Default::default() };
    block.extra.insert(TITLE.into(), "Gastos".into());
    let dir = tempfile::tempdir().unwrap();
    let mut store = folio_store::Store::create(dir.path().join("a.folio"), Default::default()).unwrap();
    let page = uuid::Uuid::new_v4().to_string();
    store.insert_pages(&[folio_store::NewPage { id: page.clone(), parent: None, title: "P".into(), emoji: None, extra: Default::default(), blocks: vec![block.clone()], attachment_refs: vec![] }], &|| false).unwrap();
    let r = crate::web::prepare(&store, &crate::web::Asked { page: &page, subpages: false, copy: false, author: None }).unwrap();
    let h = crate::web::shown(&r, 0);
    let at = |t: &str| h.find(t).unwrap_or_else(|| panic!("{t}: {h}"));
    assert!(at("Gastos") < at("col w4") && at("col w4") < at("col w8") && at("col w8") < at("col w12") && at("col w12") < at("Cine"), "{h}");
    assert_eq!((h.matches("chart drawn").count(), h.matches("<table").count()), (2, 1));
    // As text, its rows: once, all of them.
    let rows = crate::table::database_rows(&block).unwrap();
    assert_eq!(rows.iter().flatten().filter(|c| *c == "Cine").count(), 1);
    assert_eq!(crate::panel::rows(&block).unwrap().concat().len(), db.view(&p).unwrap().panel.len());
}

#[test]
fn a_chart_with_nothing_to_draw_is_exported_as_its_rows() {
    let mut db = folio_core::database::Database::with_chart();
    let title = db.title_property().id.clone();
    db.add_row_with(&[(&title, "Pan".into())]);
    let block = folio_core::Block { id: "b1".into(), kind: "database".into(), text: db.encode(), depth: 0, checked: None, extra: Default::default() };
    assert!(crate::chart::drawn(&block, 680.).is_none());
    let dir = tempfile::tempdir().unwrap();
    let mut store = folio_store::Store::create(dir.path().join("a.folio"), Default::default()).unwrap();
    let page = uuid::Uuid::new_v4().to_string();
    store.insert_pages(&[folio_store::NewPage { id: page.clone(), parent: None, title: "P".into(), emoji: None, extra: Default::default(), blocks: vec![block.clone()], attachment_refs: vec![] }], &|| false).unwrap();
    let h = crate::web::shown(&crate::web::prepare(&store, &crate::web::Asked { page: &page, subpages: false, copy: false, author: None }).unwrap(), 0);
    assert!(h.contains("<table") && h.contains("Pan") && !h.contains("schemaVersion"), "{h}");
}
