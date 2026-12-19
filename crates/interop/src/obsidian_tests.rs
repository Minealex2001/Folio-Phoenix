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
    assert!(lines.contains("Comentarios") && lines.contains("Resaltados") && lines.contains("incrustadas dentro de un texto"), "{lines}");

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
    // Inline: no comment, no `==`, an inline embed and `[[note#^id]]` are links to the page; the text keeps the tag.
    let all: String = idx.iter().map(|b| b.text.clone() + "\n").collect();
    assert!(!all.contains("secreto") && !all.contains("comentario") && !all.contains("=="), "{all}");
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
