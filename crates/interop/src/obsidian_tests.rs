//! The Obsidian importer, on a vault built by hand (invented names).

use std::path::{Path, PathBuf};

use folio_core::Block;
use folio_store::{Store, StoreOptions};
use serde_json::{Value, json};

use crate::*;

fn w(root: &Path, rel: &str, body: &[u8]) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, body).unwrap();
}

fn vault(root: &Path) -> PathBuf {
    let v = root.join("Bóveda");
    w(&v, ".obsidian/app.json", br#"{"attachmentFolderPath":"media","newLinkFormat":"shortest"}"#);
    w(&v, ".obsidian/templates.json", br#"{"folder":"Plantillas"}"#);
    w(&v, "Plantillas/Plantilla.md", b"# Plantilla\n");
    w(&v, "media/informe.pdf", b"%PDF-1.4 x");
    w(&v, "media/cancion.mp3", b"ID3 x");
    w(&v, "media/foto.png", b"\x89PNG x");
    w(&v, "Proyecto/Proyecto.md", b"Nota de la carpeta.\n");
    w(&v, "Proyecto/Sub.md", b"Hija.\n");
    w(&v, "Tarea.md", "# Tarea\n\nIntro.\n\n## Detalle\n\nSolo esto.\n\n## Otro\n\nNo.\n\nBloque marcado ^t1\n".as_bytes());
    w(
        &v,
        "Índice.md",
        "---\ntags: [a]\nfecha: 2024-05-01\nhecho: true\nhoras: 3\naliases: [inicio]\n---\n# Índice\n\nTexto %%secreto%% con ==marca== y #inbox/uno, ver [[Tarea#^t1]].\n\n![[Tarea]]\n\n![[Tarea#Detalle]]\n\n![[Tarea#^t1]]\n\n![[Fantasma]]\n\n![[informe.pdf]]\n\n![[cancion.mp3]]\n\n![[foto.png]]\n\ninline ![[Tarea]] aquí\n\n%%\ncomentario\nlargo\n%%\nfin\n".as_bytes(),
    );
    v
}

fn blocks_of(s: &Store, title: &str) -> (String, Vec<Block>) {
    let id = s.page_tree().unwrap().into_iter().find(|e| e.meta.title == title).unwrap_or_else(|| panic!("no page {title}")).meta.id;
    let b = s.load_blocks(&id).unwrap();
    (id, b)
}

fn embed(b: &Block) -> Value {
    serde_json::from_str(&b.text).unwrap()
}

#[test]
fn vault_embeds_anchors_inline_properties_and_folders() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let mut s = Store::create(dir.path().join("o.folio"), StoreOptions::default()).unwrap();
    let r = import(&mut s, &ImportOptions { sources: vec![v], temp_dir: Some(dir.path().to_path_buf()), ..Default::default() }, &Progress::new()).unwrap();
    assert!(r.obsidian);
    assert!(r.vault_notes.iter().any(|n| n.contains("Plantillas")), "{:?}", r.vault_notes);
    let lines = r.approximations.lines().join("\n");
    assert!(lines.contains("Comentarios") && !lines.contains("Resaltados") && lines.contains("incrustadas dentro de un texto"), "{lines}");

    // Folders: a folder note is the folder's page; other folders are `isFolder`.
    let tree = s.page_tree().unwrap();
    let proyecto = tree.iter().find(|e| e.meta.title == "Proyecto").unwrap();
    assert!(proyecto.meta.extra.get("isFolder").is_none());
    assert!(tree.iter().any(|e| e.meta.title == "Sub" && e.meta.parent_id.as_deref() == Some(proyecto.meta.id.as_str())), "{:?}", tree.iter().map(|e| &e.meta.title).collect::<Vec<_>>());
    assert_eq!(tree.iter().filter(|e| e.meta.title == "Proyecto").count(), 1);
    let pl = tree.iter().find(|e| e.meta.title == "Plantillas").unwrap();
    assert_eq!(pl.meta.extra.get("isFolder"), Some(&json!(true)));
    assert!(tree.iter().all(|e| e.meta.title != "media"));

    let (tarea_id, tarea) = blocks_of(&s, "Tarea");
    let marked = tarea.iter().find(|b| b.text == "Bloque marcado").expect("^id removed from the text");
    let (_, idx) = blocks_of(&s, "Índice");
    let embeds: Vec<(usize, Value)> = idx.iter().enumerate().filter(|(_, b)| b.kind == "pageEmbed").map(|(i, b)| (i, embed(b))).collect();
    assert_eq!(embeds.len(), 4, "{idx:#?}");
    assert_eq!(embeds[0].1, json!({"pageId": tarea_id}));
    assert_eq!(embeds[1].1, json!({"pageId": tarea_id, "heading": "Detalle"}));
    assert_eq!(embeds[2].1, json!({"pageId": tarea_id, "blockId": marked.id}));
    assert_eq!(embeds[3].1, json!({"missing": "Fantasma"}));
    // Attachments: a file, an audio and an image, found through the vault's attachment folder.
    assert!(idx.iter().any(|b| b.kind == "file" && b.text == "informe.pdf" && b.extra["url"].as_str().unwrap().ends_with(".pdf")));
    let kinds: Vec<&str> = idx.iter().map(|b| b.kind.as_str()).collect();
    assert!(kinds.contains(&"file") && kinds.contains(&"audio") && kinds.contains(&"image"), "{idx:#?}");
    // Inline: no comment, the highlight kept, an inline embed and `[[note#^id]]` are links to the page; the text keeps the tag.
    let all: String = idx.iter().map(|b| b.text.clone() + "\n").collect();
    assert!(!all.contains("secreto") && !all.contains("comentario") && all.contains("==marca=="), "{all}");
    assert!(all.contains("#inbox/uno") && all.contains(&format!("folio://open/{tarea_id}")), "{all}");
    assert!(idx.iter().any(|b| b.text.contains("inline") && b.text.contains("folio://open/")));

    let meta = s.page_tree().unwrap().into_iter().find(|e| e.meta.title == "Índice").unwrap().meta;
    assert_eq!(meta.extra.get("tags"), Some(&json!(["a", "inbox/uno"])));
    assert_eq!(meta.extra["frontMatter"]["aliases"], json!(["inicio"]));
    let props = meta.extra["properties"].as_array().unwrap();
    let ty = |n: &str| props.iter().find(|p| p["name"] == n).map(|p| (p["type"].as_str().unwrap().to_string(), p.get("value").cloned()));
    assert_eq!(ty("fecha").unwrap().0, "date");
    assert_eq!(ty("hecho"), Some(("checkbox".into(), Some(json!(true)))));
    assert_eq!(ty("horas"), Some(("number".into(), Some(json!(3)))));
    assert!(ty("aliases").is_none());

    // Export: Markdown writes `![[…]]` and a `^id` on the block; HTML copies the content in.
    let out = dir.path().join("md");
    let rep = export(&s, &ExportOptions { format: ExportFormat::Markdown, scope: ExportScope::Notebook, dest: out.clone(), zip: false, notebook_name: "x".into() }, &Progress::new()).unwrap();
    let read = |name: &str| std::fs::read_to_string(find(&rep.output, name)).unwrap();
    let md = read("Índice.md");
    assert!(md.contains("![[Tarea]]") && md.contains("![[Tarea#Detalle]]"), "{md}");
    let anchor = md.split("![[Tarea#^").nth(1).and_then(|r| r.split("]]").next()).expect("block embed").to_string();
    assert!(read("Tarea.md").contains(&format!("Bloque marcado ^{anchor}")), "{}", read("Tarea.md"));
    let html_out = dir.path().join("html");
    let rep = export(&s, &ExportOptions { format: ExportFormat::Html, scope: ExportScope::Notebook, dest: html_out, zip: false, notebook_name: "x".into() }, &Progress::new()).unwrap();
    let html = std::fs::read_to_string(find(&rep.output, "Índice.html")).unwrap();
    assert!(html.contains("Solo esto.") && html.contains("Intro."), "page embed copied into the HTML");

    // A Folio export imported again keeps the embeds (pointing at the new ids).
    let mut again = Store::create(dir.path().join("o2.folio"), StoreOptions::default()).unwrap();
    import(&mut again, &ImportOptions { sources: vec![rep_md_root(&out)], temp_dir: Some(dir.path().to_path_buf()), ..Default::default() }, &Progress::new()).unwrap();
    let (tid2, _) = blocks_of(&again, "Tarea");
    let (_, idx2) = blocks_of(&again, "Índice");
    let e2: Vec<Value> = idx2.iter().filter(|b| b.kind == "pageEmbed").map(embed).collect();
    assert_eq!(e2[0]["pageId"], json!(tid2), "{idx2:#?}");
}

#[test]
fn links_to_blocks_and_headings_import_and_export() {
    let dir = tempfile::tempdir().unwrap();
    let v = dir.path().join("Bóveda");
    w(&v, ".obsidian/app.json", b"{}");
    w(&v, "Tarea.md", "# Tarea\n\nIntro.\n\n## Detalle\n\nSolo esto.\n\nBloque marcado ^t1\n".as_bytes());
    w(&v, "Nota.md", "Ver [[Tarea#^t1]], [[Tarea#Detalle|el detalle]], [[Tarea#^nada]] y [md](Tarea.md#^t1).\n".as_bytes());
    let mut s = Store::create(dir.path().join("o.folio"), StoreOptions::default()).unwrap();
    let r = import(&mut s, &ImportOptions { sources: vec![v], temp_dir: Some(dir.path().to_path_buf()), ..Default::default() }, &Progress::new()).unwrap();
    assert!(r.approximations.lines().join("\n").contains("no se encontró: llevan a la página"));
    let (tid, tarea) = blocks_of(&s, "Tarea");
    let marked = tarea.iter().find(|b| b.text == "Bloque marcado").unwrap();
    let detalle = tarea.iter().find(|b| b.kind == "h2" && b.text == "Detalle").unwrap();
    let (_, nota) = blocks_of(&s, "Nota");
    let text = &nota[0].text;
    assert_eq!(text.matches(&format!("folio://open/{tid}#{})", marked.id)).count(), 2, "{text}");
    assert!(text.contains(&format!("[el detalle](folio://open/{tid}#{})", detalle.id)), "{text}");
    assert!(text.contains(&format!("(folio://open/{tid})")), "a missing ^id links to the page: {text}");
    assert!(!text.contains("#@"), "{text}");

    // Markdown: `Tarea.md#^id` with a `^id` on the block, `Tarea.md#Detalle` for the heading.
    let out = dir.path().join("md");
    let rep = export(&s, &ExportOptions { format: ExportFormat::Markdown, scope: ExportScope::Notebook, dest: out.clone(), zip: false, notebook_name: "x".into() }, &Progress::new()).unwrap();
    let read = |name: &str| std::fs::read_to_string(find(&rep.output, name)).unwrap();
    let md = read("Nota.md");
    let anchor = md.split("Tarea.md#^").nth(1).and_then(|r| r.split(')').next()).expect("block link").to_string();
    assert!(md.contains("Tarea.md#Detalle"), "{md}");
    assert!(read("Tarea.md").contains(&format!("Bloque marcado ^{anchor}")), "{}", read("Tarea.md"));
    // HTML: an anchor on the block and `Tarea.html#<id>`.
    let rep_h = export(&s, &ExportOptions { format: ExportFormat::Html, scope: ExportScope::Notebook, dest: dir.path().join("html"), zip: false, notebook_name: "x".into() }, &Progress::new()).unwrap();
    let html = std::fs::read_to_string(find(&rep_h.output, "Nota.html")).unwrap();
    // PDF: a link to a block of the same page jumps inside the PDF; to another page, it opens that PDF.
    let intro = tarea.iter().find(|b| b.text == "Intro.").unwrap();
    assert!(s.update_block_text(&tid, &intro.id, &format!("Al [bloque](folio://open/{tid}#{}) de aquí.", marked.id)).unwrap());
    let rep_p = export(&s, &ExportOptions { format: ExportFormat::Pdf, scope: ExportScope::Notebook, dest: dir.path().join("pdf"), zip: false, notebook_name: "x".into() }, &Progress::new()).unwrap();
    let raw = |name: &str| String::from_utf8_lossy(&std::fs::read(find(&rep_p.output, name)).unwrap()).into_owned();
    let (tp, np) = (raw("Tarea.pdf"), raw("Nota.pdf"));
    assert!(tp.contains("/GoTo") && tp.contains("/XYZ"), "a jump inside Tarea.pdf");
    assert!(np.contains("/URI") && np.contains("Tarea.pdf") && !np.contains("/GoTo"), "Nota.pdf opens Tarea.pdf");
    assert!(html.contains(&format!("Tarea.html#{}", marked.id)), "{html}");
    assert!(std::fs::read_to_string(find(&rep_h.output, "Tarea.html")).unwrap().contains(&format!("<a id=\"{}\"></a>", marked.id)));

    // Imported again, the links point at the new blocks.
    let mut again = Store::create(dir.path().join("o2.folio"), StoreOptions::default()).unwrap();
    import(&mut again, &ImportOptions { sources: vec![rep_md_root(&out)], temp_dir: Some(dir.path().to_path_buf()), ..Default::default() }, &Progress::new()).unwrap();
    let (tid2, tarea2) = blocks_of(&again, "Tarea");
    let m2 = tarea2.iter().find(|b| b.text == "Bloque marcado").unwrap();
    let d2 = tarea2.iter().find(|b| b.kind == "h2").unwrap();
    let all: String = blocks_of(&again, "Nota").1.iter().map(|b| b.text.clone()).collect();
    assert!(all.contains(&format!("folio://open/{tid2}#{})", m2.id)) && all.contains(&format!("folio://open/{tid2}#{})", d2.id)), "{all}");
}

fn rep_md_root(out: &Path) -> PathBuf {
    out.to_path_buf()
}

fn find(root: &Path, name: &str) -> PathBuf {
    for e in std::fs::read_dir(root).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            if let Some(f) = std::fs::read_dir(&p).ok().and_then(|_| Some(find_opt(&p, name))).flatten() {
                return f;
            }
        } else if p.file_name().unwrap().to_string_lossy() == name {
            return p;
        }
    }
    panic!("{name} not found in {root:?}");
}

fn find_opt(root: &Path, name: &str) -> Option<PathBuf> {
    for e in std::fs::read_dir(root).ok()?.flatten() {
        let p = e.path();
        if p.is_dir() {
            if let Some(f) = find_opt(&p, name) {
                return Some(f);
            }
        } else if p.file_name().unwrap().to_string_lossy() == name {
            return Some(p);
        }
    }
    None
}

#[test]
fn a_zipped_vault_and_plain_folders_are_told_apart() {
    let dir = tempfile::tempdir().unwrap();
    let z = dir.path().join("v.zip");
    let f = std::fs::File::create(&z).unwrap();
    let mut zw = zip::ZipWriter::new(f);
    use std::io::Write;
    for (n, d) in [(".obsidian/app.json", "{}"), ("Carpeta/Nota.md", "hola #etiqueta\n")] {
        zw.start_file(n, zip::write::SimpleFileOptions::default()).unwrap();
        zw.write_all(d.as_bytes()).unwrap();
    }
    zw.finish().unwrap();
    let mut s = Store::create(dir.path().join("a.folio"), StoreOptions::default()).unwrap();
    let r = import(&mut s, &ImportOptions { sources: vec![z], temp_dir: Some(dir.path().to_path_buf()), ..Default::default() }, &Progress::new()).unwrap();
    assert!(r.obsidian);
    let tree = s.page_tree().unwrap();
    assert_eq!(tree.iter().find(|e| e.meta.title == "Carpeta").unwrap().meta.extra.get("isFolder"), Some(&json!(true)));
    assert_eq!(tree.iter().find(|e| e.meta.title == "Nota").unwrap().meta.extra.get("tags"), Some(&json!(["etiqueta"])));
    // No `.obsidian`: nothing Obsidian-specific happens.
    let plain = dir.path().join("plain");
    w(&plain, "Carpeta/n.md", b"x ==y== #t\n");
    let mut s2 = Store::create(dir.path().join("b.folio"), StoreOptions::default()).unwrap();
    let r2 = import(&mut s2, &ImportOptions { sources: vec![plain], temp_dir: Some(dir.path().to_path_buf()), ..Default::default() }, &Progress::new()).unwrap();
    assert!(!r2.obsidian);
    // Any imported folder is a folder page (not only a vault's).
    assert_eq!(s2.page_tree().unwrap().iter().find(|e| e.meta.title == "Carpeta").unwrap().meta.extra.get("isFolder"), Some(&json!(true)));
    assert_eq!(blocks_of(&s2, "n").1[0].text, "x ==y== #t");
}

/// A vault canvas: text, a note, a picture, a link, a group, a missing file, and edges with sides,
/// ends, colours and labels. Imported as a full-page canvas; exported as `.canvas` next to its page.
#[test]
fn vault_canvas_imports_and_round_trips() {
    use folio_core::canvas::{CanvasData, NodeType};
    let dir = tempfile::tempdir().unwrap();
    let v = dir.path().join("Bóveda");
    w(&v, ".obsidian/app.json", b"{}");
    w(&v, "Notas/Idea.md", b"Una idea.\n");
    w(&v, "media/foto.png", b"\x89PNG x");
    w(&v, "Inicio.md", b"Mira el tablero:\n\n![[Tablero.canvas]]\n");
    w(
        &v,
        "Mapas/Tablero.canvas",
        br###"{"nodes":[
 {"id":"g","type":"group","x":0,"y":0,"width":700,"height":500,"label":"Grupo","color":"4"},
 {"id":"t","type":"text","x":20,"y":40,"width":200,"height":120,"text":"**Hola** [[Idea]]","color":"1"},
 {"id":"n","type":"file","x":260,"y":40,"width":300,"height":300,"file":"Notas/Idea.md"},
 {"id":"i","type":"file","x":20,"y":200,"width":200,"height":150,"file":"media/foto.png"},
 {"id":"l","type":"link","x":800,"y":0,"width":280,"height":200,"url":"https://jsoncanvas.org"},
 {"id":"m","type":"file","x":800,"y":300,"width":200,"height":100,"file":"Nada.md"}
],"edges":[
 {"id":"e1","fromNode":"t","fromSide":"right","toNode":"n","toSide":"left","label":"ver","color":"#123456"},
 {"id":"e2","fromNode":"n","toNode":"l","fromEnd":"arrow","toEnd":"none","color":"2"}
]}"###,
    );
    let mut s = Store::create(dir.path().join("c.folio"), StoreOptions::default()).unwrap();
    let r = import(&mut s, &ImportOptions { sources: vec![v.clone()], temp_dir: Some(dir.path().to_path_buf()), ..Default::default() }, &Progress::new()).unwrap();
    assert_eq!(r.canvases, 1);
    assert!(r.skipped.lines().join("\n").contains("Nada.md"), "{:?}", r.skipped.lines());
    let (idea_id, _) = blocks_of(&s, "Idea");
    let (tab_id, tab) = blocks_of(&s, "Tablero");
    assert_eq!(tab.len(), 1);
    assert_eq!(tab[0].kind, "canvas");
    assert_eq!(tab[0].extra.get("fullPage"), Some(&json!(true)));
    let d = CanvasData::parse(&tab[0].text).unwrap();
    let node = |id: &str| d.nodes.iter().find(|n| n.id == id).unwrap_or_else(|| panic!("node {id}"));
    assert_eq!(node("n").ty, NodeType::Page);
    assert_eq!(node("n").page_id(), Some(idea_id.as_str()));
    assert_eq!(node("i").ty, NodeType::Image);
    assert!(node("i").image_url.as_deref().unwrap().starts_with("attachments/"), "{:?}", node("i").image_url);
    assert_eq!(node("g").ty, NodeType::Frame);
    assert_eq!(node("g").text, "Grupo");
    assert_eq!(node("l").ty, NodeType::Link);
    assert_eq!(d.edges.len(), 2);
    let e1 = d.edges.iter().find(|e| e.id == "e1").unwrap();
    assert_eq!(e1.label, "ver");
    assert!(e1.from_side().is_some() && e1.to_side().is_some());
    assert_eq!(d.edges.iter().find(|e| e.id == "e2").unwrap().arrows(), (true, false));
    // The canvas page is under its folder; the note's `![[Tablero.canvas]]` shows that page.
    let (_, inicio) = blocks_of(&s, "Inicio");
    assert!(inicio.iter().any(|b| b.kind == "pageEmbed" && embed(b)["pageId"] == json!(tab_id)), "{inicio:#?}");
    assert_eq!(s.list_attachments().unwrap().len(), 1);

    // Export: `Tablero.canvas` next to `Tablero.md`, embedded with `![[…]]`, paths from the root.
    let out = dir.path().join("md");
    let rep = export(&s, &ExportOptions { format: ExportFormat::Markdown, scope: ExportScope::Notebook, dest: out.clone(), zip: false, notebook_name: "x".into() }, &Progress::new()).unwrap();
    let md = std::fs::read_to_string(find(&rep.output, "Tablero.md")).unwrap();
    assert!(md.contains("![[Mapas/Tablero.canvas]]"), "{md}");
    let json_file = find(&rep.output, "Tablero.canvas");
    let jc: Value = serde_json::from_str(&std::fs::read_to_string(&json_file).unwrap()).unwrap();
    let files: Vec<&str> = jc["nodes"].as_array().unwrap().iter().filter_map(|n| n["file"].as_str()).collect();
    assert!(files.contains(&"Notas/Idea.md"), "{files:?}");
    assert!(files.iter().any(|f| f.starts_with("adjuntos/")), "{files:?}");

    // Folio export imported again: the canvas comes back once, inline in its page (the `.canvas`
    // next to it is not a second page).
    let mut again = Store::create(dir.path().join("c2.folio"), StoreOptions::default()).unwrap();
    let r2 = import(&mut again, &ImportOptions { sources: vec![rep.output.clone()], temp_dir: Some(dir.path().to_path_buf()), ..Default::default() }, &Progress::new()).unwrap();
    assert_eq!(r2.canvases, 0);
    assert_eq!(again.page_tree().unwrap().iter().filter(|e| e.meta.title == "Tablero").count(), 1);
    let (_, tab2) = blocks_of(&again, "Tablero");
    let c2 = tab2.iter().find(|b| b.kind == "canvas").expect("canvas back");
    let d2 = CanvasData::parse(&c2.text).unwrap();
    assert_eq!(d2.nodes.len(), d.nodes.len());
    let (idea2, _) = blocks_of(&again, "Idea");
    assert!(d2.nodes.iter().any(|n| n.page_id() == Some(idea2.as_str())), "page card points at the new page");

    // The exported `.canvas` in a vault (opened in Obsidian): read as a canvas page again.
    w(&rep.output, ".obsidian/app.json", b"{}");
    let mut third = Store::create(dir.path().join("c3.folio"), StoreOptions::default()).unwrap();
    let r3 = import(&mut third, &ImportOptions { sources: vec![rep.output.clone()], temp_dir: Some(dir.path().to_path_buf()), ..Default::default() }, &Progress::new()).unwrap();
    assert_eq!(r3.canvases, 1);
    let tree3 = third.page_tree().unwrap();
    let idea3 = tree3.iter().find(|e| e.meta.title == "Idea").unwrap().meta.id.clone();
    let canvas_page = tree3.iter().filter(|e| e.meta.title == "Tablero").find(|e| third.load_blocks(&e.meta.id).unwrap().iter().any(|b| b.extra.get("fullPage").is_some())).expect("canvas page");
    let d3 = CanvasData::parse(&third.load_blocks(&canvas_page.meta.id).unwrap()[0].text).unwrap();
    assert!(d3.nodes.iter().any(|n| n.page_id() == Some(idea3.as_str())));
    assert!(d3.nodes.iter().any(|n| n.ty == NodeType::Image && n.image_url.as_deref().is_some_and(|u| u.starts_with("attachments/"))));
}

#[test]
fn common_plugins_dataview_tasks_and_excalidraw() {
    let dir = tempfile::tempdir().unwrap();
    let v = dir.path().join("Plugins");
    w(&v, ".obsidian/app.json", b"{}");
    w(&v, "Lista.md", "# Lista\n\n```dataview\nTABLE file.mtime FROM #proyecto\n```\n\n- [ ] Pagar la luz ⏫ 📅 2026-12-20\n- [x] Hecha 🔽\n- [ ] Sin campos\n".as_bytes());
    w(&v, "Plano.excalidraw.md", b"---\nexcalidraw-plugin: parsed\n---\n# Excalidraw Data\n\n## Drawing\n```compressed-json\nN4Ig\n```\n");
    w(&v, "Plano.excalidraw.png", b"\x89PNG x");
    w(&v, "Boceto.excalidraw.md", b"---\nexcalidraw-plugin: parsed\n---\n## Drawing\n```compressed-json\nN4Ig\n```\n");
    let mut s = Store::create(dir.path().join("o.folio"), StoreOptions::default()).unwrap();
    let r = import(&mut s, &ImportOptions { sources: vec![v], temp_dir: Some(dir.path().to_path_buf()), ..Default::default() }, &Progress::new()).unwrap();
    let lines = r.approximations.lines().join("\n");
    assert!(lines.contains("Dataview") && lines.contains("Tasks") && lines.contains("Excalidraw sin imagen"), "{lines}");

    // Dataview: the query stays as code.
    let (_, lista) = blocks_of(&s, "Lista");
    let code = lista.iter().find(|b| b.kind == "code").expect("query kept");
    assert!(code.text.contains("TABLE file.mtime"), "{lista:#?}");
    // Tasks: due date and priority move to the to-do.
    let todos: Vec<&Block> = lista.iter().filter(|b| b.kind == "todo").collect();
    assert_eq!(todos[0].text, "Pagar la luz");
    assert_eq!((todos[0].extra["dueDate"].as_str(), todos[0].extra["priority"].as_str()), (Some("2026-12-20"), Some("high")));
    assert_eq!((todos[1].text.as_str(), todos[1].extra["priority"].as_str()), ("Hecha", Some("low")));
    assert!(todos[2].extra.get("dueDate").is_none() && todos[2].extra.get("priority").is_none());

    // Excalidraw: the exported picture, or a note saying there is none; never the compressed JSON.
    let (_, plano) = blocks_of(&s, "Plano");
    assert!(plano.iter().any(|b| b.kind == "image") && !plano.iter().any(|b| b.text.contains("N4Ig")), "{plano:#?}");
    assert!(!plano_props(&s, "Plano").contains("excalidraw-plugin"), "the plugin's marker is not a property");
    let (_, boceto) = blocks_of(&s, "Boceto");
    assert!(boceto.iter().any(|b| b.kind == "callout" && b.text.contains("Excalidraw")) && !boceto.iter().any(|b| b.text.contains("N4Ig")), "{boceto:#?}");
}

fn plano_props(s: &Store, title: &str) -> String {
    let e = s.page_tree().unwrap().into_iter().find(|e| e.meta.title == title).unwrap();
    serde_json::to_string(&e.meta.extra).unwrap()
}
