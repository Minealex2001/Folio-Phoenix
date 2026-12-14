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
        b("paragraph", "Hola **negrita**, *cursiva*, ~~tachado~~, <u>subrayado</u>, `código` y [web](https://example.com/a b).", 0, json!({})),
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
fn html_and_pdf_exports() {
    let dir = tempfile::tempdir().unwrap();
    let mut a = store(dir.path(), "a.folio");
    fixture(&mut a);
    let h = dir.path().join("p.html");
    export_to(&a, ExportFormat::Html, ExportScope::Page("raiz".into()), &h, false);
    let html = std::fs::read_to_string(&h).unwrap();
    assert!(html.contains("<h1") && html.contains("data:image/png;base64,") && !html.contains("<script"), "{html}");
    // Equations and diagrams are drawn (SVG), with their source as the alternative text.
    assert!(html.contains("class=\"equation\"") && html.contains("class=\"mermaid\"") && html.contains("data:image/svg+xml;base64,"), "{html}");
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
    assert_eq!(meta.extra.get("frontMatter").and_then(|f| f.get("tags")), Some(&json!(["a", "b"])));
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
    let t = std::time::Instant::now();
    let r = export_to(&a, ExportFormat::Markdown, ExportScope::Notebook, &dir.path().join("out"), false);
    let te = t.elapsed();
    let mut b2 = store(dir.path(), "b.folio");
    let t = std::time::Instant::now();
    let ri = import_from(&mut b2, vec![r.output.clone()], dir.path()).unwrap();
    let ti = t.elapsed();
    let tz = std::time::Instant::now();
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
    for f in [ExportFormat::Markdown, ExportFormat::Html, ExportFormat::Pdf] {
        assert_eq!(ExportFormat::of_exporter(f.exporter_id()), Some(f));
        assert!(ids.contains(&f.exporter_id()));
        // The descriptor's extension is the one written.
        assert_eq!(format!(".{}", reg.exporter(f.exporter_id()).unwrap().extension), f.ext());
    }
    assert_eq!(ids.len(), 3);
    assert_eq!(ExportFormat::of_exporter("com.ejemplo.github.export"), None);
}

#[test]
fn registered_importers_name_what_the_engine_reads() {
    let reg = folio_core::extensions::builtin();
    let md = reg.importer(folio_core::extensions::ids::IMPORT_MARKDOWN).unwrap();
    for name in ["a.md", "a.markdown", "a.txt"] {
        assert!(md.reads_file(name), "{name}");
    }
    assert!(reg.importer(folio_core::extensions::ids::IMPORT_FOLDER).unwrap().folders);
    assert!(reg.importer(folio_core::extensions::ids::IMPORT_NOTION).unwrap().reads_file("Export.zip"));
    assert!(reg.importer(folio_core::extensions::ids::IMPORT_BACKUP).unwrap().reads_file(&format!("x.{}", folio_store::backup::BACKUP_EXT)));
}
