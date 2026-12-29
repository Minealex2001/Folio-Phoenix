//! Word, Google Keep and Trello, with files made by hand (invented names).

use std::io::Write;
use std::path::Path;

use folio_core::Block;
use folio_core::extensions::ids;
use folio_store::{Store, StoreOptions};
use serde_json::{Value, json};

use crate::*;

fn w(root: &Path, rel: &str, body: impl AsRef<[u8]>) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, body).unwrap();
}

fn zip(at: &Path, files: &[(&str, &[u8])]) {
    let mut z = zip::ZipWriter::new(std::fs::File::create(at).unwrap());
    for (n, b) in files {
        z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(b).unwrap();
    }
    z.finish().unwrap();
}

struct Got {
    store: Store,
    report: ImportReport,
    _dir: tempfile::TempDir,
}

impl Got {
    /// `>` for each level, then the title.
    fn tree(&self) -> Vec<String> {
        self.store.page_tree().unwrap().iter().map(|e| format!("{}{}", ">".repeat(e.depth as usize), e.meta.title)).collect()
    }

    fn page(&self, title: &str) -> Vec<Block> {
        let id = self.store.page_tree().unwrap().into_iter().find(|e| e.meta.title == title).unwrap_or_else(|| panic!("no page {title}: {:?}", self.tree())).meta.id;
        self.store.load_blocks(&id).unwrap()
    }

    fn extra(&self, title: &str) -> serde_json::Map<String, Value> {
        self.store.page_tree().unwrap().into_iter().find(|e| e.meta.title == title).unwrap().meta.extra.into_iter().collect()
    }

    /// `>` for each level, the kind, the box and the text.
    fn short(&self, title: &str) -> Vec<String> {
        self.page(title).iter().map(|b| format!("{}{}{}: {}", ">".repeat(b.depth as usize), b.kind, b.checked.map_or("", |c| if c { "+" } else { "-" }), if b.text.starts_with("attachments/") { "@" } else { &b.text })).collect()
    }

    fn told(&self) -> String {
        format!("{:?} {:?}", self.report.approximations.lines(), self.report.skipped.lines())
    }
}

fn bring(sources: &[&Path]) -> Got {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::create(dir.path().join("n.folio"), StoreOptions::default()).unwrap();
    let temp = dir.path().join("tmp");
    std::fs::create_dir(&temp).unwrap();
    let report = import(&mut store, &ImportOptions { sources: sources.iter().map(|p| p.to_path_buf()).collect(), temp_dir: Some(temp.clone()), ..Default::default() }, &Progress::default()).unwrap();
    assert_eq!(std::fs::read_dir(temp).unwrap().count(), 0, "temporary files left");
    Got { store, report, _dir: dir }
}

// ------------------------------------------------------------------ Word

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n x";

fn docx(at: &Path, body: &str, more: &[(&str, &[u8])]) {
    let doc = format!(
        r#"<?xml version="1.0"?><w:document xmlns:w="w" xmlns:r="r" xmlns:a="a" xmlns:m="m" xmlns:v="v" xmlns:o="o" xmlns:mc="mc" xmlns:wps="wps" xmlns:w14="w14" xmlns:wp="wp"><w:body>{body}<w:sectPr/></w:body></w:document>"#
    );
    let rels = r#"<Relationships><Relationship Id="rId1" Type="http://x/officeDocument" Target="word/document.xml"/></Relationships>"#;
    let links = r#"<Relationships>
        <Relationship Id="s" Type="http://x/styles" Target="styles.xml"/><Relationship Id="n" Type="http://x/numbering" Target="numbering.xml"/>
        <Relationship Id="f" Type="http://x/footnotes" Target="footnotes.xml"/><Relationship Id="c" Type="http://x/comments" Target="comments.xml"/>
        <Relationship Id="web" Type="http://x/hyperlink" Target="https://a.es/?a=1&amp;b=2" TargetMode="External"/>
        <Relationship Id="bad" Type="http://x/hyperlink" Target="file:///etc/passwd" TargetMode="External"/>
        <Relationship Id="img" Type="http://x/image" Target="media/image1.png"/><Relationship Id="emf" Type="http://x/image" Target="media/image2.emf"/>
        </Relationships>"#;
    let styles = r#"<w:styles><w:style w:styleId="Ttulo1"><w:name w:val="heading 1"/><w:rPr><w:b/></w:rPr></w:style><w:style w:styleId="Mio"><w:name w:val="Mio"/><w:basedOn w:val="Ttulo1"/></w:style>
        <w:style w:styleId="Ttulo5"><w:name w:val="heading 5"/></w:style><w:style w:styleId="Puesto"><w:name w:val="Title"/></w:style><w:style w:styleId="Cita"><w:name w:val="Quote"/><w:rPr><w:i/></w:rPr></w:style>
        <w:style w:styleId="Lista"><w:name w:val="List Bullet"/><w:pPr><w:numPr><w:numId w:val="1"/></w:numPr></w:pPr></w:style><w:style w:styleId="Lista2"><w:name w:val="List Bullet 2"/><w:pPr><w:numPr><w:numId w:val="1"/></w:numPr></w:pPr></w:style><w:style w:styleId="Fuerte"><w:name w:val="Strong"/><w:rPr><w:b/></w:rPr></w:style></w:styles>"#;
    let numbering = r#"<w:numbering><w:abstractNum w:abstractNumId="7"><w:lvl w:ilvl="0"><w:numFmt w:val="bullet"/><w:lvlText w:val="•"/></w:lvl><w:lvl w:ilvl="1"><w:numFmt w:val="lowerLetter"/></w:lvl></w:abstractNum>
        <w:abstractNum w:abstractNumId="8"><w:lvl w:ilvl="0"><w:numFmt w:val="bullet"/><w:lvlText w:val="☐"/></w:lvl></w:abstractNum>
        <w:num w:numId="1"><w:abstractNumId w:val="7"/></w:num><w:num w:numId="2"><w:abstractNumId w:val="8"/></w:num></w:numbering>"#;
    let feet = r#"<w:footnotes><w:footnote w:id="0"><w:p/></w:footnote><w:footnote w:id="2"><w:p><w:r><w:t xml:space="preserve">Al </w:t></w:r><w:hyperlink r:id="web"><w:r><w:t>pie</w:t></w:r></w:hyperlink></w:p></w:footnote></w:footnotes>"#;
    let feet_links = r#"<Relationships><Relationship Id="web" Type="http://x/hyperlink" Target="https://pie.es" TargetMode="External"/></Relationships>"#;
    let comments = r#"<w:comments><w:comment w:id="0" w:author="Ana" w:date="2026-01-02T10:00:00Z"><w:p><w:r><w:t>¿Seguro?</w:t></w:r></w:p></w:comment></w:comments>"#;
    let core = r#"<cp:coreProperties><dcterms:created>2020-01-02T03:04:05Z</dcterms:created><dcterms:modified>2021-01-02T03:04:05Z</dcterms:modified></cp:coreProperties>"#;
    let mut files: Vec<(&str, &[u8])> = vec![
        ("_rels/.rels", rels.as_bytes()),
        ("word/document.xml", doc.as_bytes()),
        ("word/_rels/document.xml.rels", links.as_bytes()),
        ("word/styles.xml", styles.as_bytes()),
        ("word/numbering.xml", numbering.as_bytes()),
        ("word/footnotes.xml", feet.as_bytes()),
        ("word/_rels/footnotes.xml.rels", feet_links.as_bytes()),
        ("word/comments.xml", comments.as_bytes()),
        ("word/media/image1.png", PNG),
        ("word/media/image2.emf", b"EMF"),
        ("docProps/core.xml", core.as_bytes()),
    ];
    files.extend(more);
    zip(at, &files);
}

fn word(body: &str) -> Got {
    let d = tempfile::tempdir().unwrap();
    let at = d.path().join("Informe.docx");
    docx(&at, body, &[]);
    bring(&[&at])
}

fn p(style: &str, text: &str) -> String {
    format!(r#"<w:p><w:pPr><w:pStyle w:val="{style}"/></w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>"#)
}

#[test]
fn a_word_document() {
    let g = word(&[
        p("Puesto", "El título"),
        p("Mio", "Uno"),
        p("Ttulo5", "Cinco"),
        r#"<w:p><w:r><w:t xml:space="preserve">Es </w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>neg</w:t></w:r><w:r><w:rPr><w:b w:val="1"/></w:rPr><w:t>rita</w:t></w:r><w:r><w:rPr><w:rStyle w:val="Fuerte"/><w:b w:val="0"/></w:rPr><w:t xml:space="preserve"> no </w:t></w:r><w:r><w:rPr><w:highlight w:val="green"/></w:rPr><w:t>verde</w:t></w:r><w:r><w:br/><w:t>2*3 H</w:t></w:r><w:r><w:rPr><w:vertAlign w:val="subscript"/></w:rPr><w:t>2</w:t></w:r><w:r><w:rPr><w:vanish/></w:rPr><w:t>oculto</w:t></w:r><w:r><w:footnoteReference w:id="2"/></w:r><w:r><w:commentReference w:id="0"/></w:r></w:p>"#.into(),
        r#"<w:p><w:hyperlink r:id="web"><w:r><w:rPr><w:u w:val="single"/></w:rPr><w:t>web</w:t></w:r></w:hyperlink><w:hyperlink r:id="bad"><w:r><w:t xml:space="preserve"> mal</w:t></w:r></w:hyperlink></w:p>"#.into(),
        r#"<w:p><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText>HYPERLINK "https://b.es"</w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>campo</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r><w:r><w:t xml:space="preserve"> fin</w:t></w:r></w:p>"#.into(),
        r#"<w:p><w:ins><w:r><w:t>nuevo</w:t></w:r></w:ins><w:del><w:r><w:delText>viejo</w:delText></w:r></w:del></w:p>"#.into(),
        r#"<w:p><w:r><w:rPr><w:color w:val="C00000"/></w:rPr><w:t>rojo</w:t></w:r><w:r><w:rPr><w:color w:val="auto"/></w:rPr><w:t xml:space="preserve"> no </w:t></w:r><w:r><w:rPr><w:color w:val="1F1F1F"/></w:rPr><w:t xml:space="preserve">ni este </w:t></w:r><w:r><w:rPr><w:color w:val="0070C0"/><w:highlight w:val="red"/></w:rPr><w:t>azul</w:t></w:r><w:hyperlink r:id="web"><w:r><w:rPr><w:color w:val="0563C1"/></w:rPr><w:t>web</w:t></w:r></w:hyperlink></w:p>"#.into(),
        p("Lista", "a"),
        p("Lista2", "aa"),
        r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="1"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>b</w:t></w:r></w:p>"#.into(),
        r#"<w:p><w:pPr><w:pStyle w:val="Lista"/><w:numPr><w:numId w:val="0"/></w:numPr></w:pPr><w:r><w:t>sin</w:t></w:r></w:p>"#.into(),
        r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="2"/></w:numPr></w:pPr><w:r><w:t>falta</w:t></w:r></w:p>"#.into(),
        r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="2"/></w:numPr></w:pPr><w:r><w:rPr><w:strike/></w:rPr><w:t>hecho</w:t></w:r></w:p>"#.into(),
        r#"<w:p><w:sdt><w:sdtPr><w14:checkbox><w14:checked w14:val="1"/></w14:checkbox></w:sdtPr><w:sdtContent><w:r><w:t>☒</w:t></w:r></w:sdtContent></w:sdt><w:r><w:t xml:space="preserve"> casilla</w:t></w:r></w:p>"#.into(),
        p("Cita", "cita"),
        r#"<w:p><w:r><w:rPr><w:rFonts w:ascii="Consolas"/></w:rPr><w:t>if a {</w:t></w:r></w:p><w:p><w:r><w:rPr><w:rFonts w:ascii="Consolas"/></w:rPr><w:tab/><w:t>b</w:t></w:r></w:p>"#.into(),
    ].concat());
    assert_eq!(g.tree(), ["El título"]);
    assert_eq!(
        g.short("El título"),
        [
            "h1: Uno", "h3: Cinco", "paragraph: Es **negrita** no =={green}verde==\n2*3 H₂[1]", "paragraph: [web](https://a.es/?a=1&b=2) mal", "paragraph: [campo](https://b.es) fin",
            "paragraph: nuevo", "paragraph: ~={red}rojo=~ no ni este =={red}~={blue}azul=~==[web](https://a.es/?a=1&b=2)", "bullet: a", ">bullet: aa", ">numbered: b", "paragraph: sin", "todo-: falta", "todo+: hecho", "todo+: casilla", "quote: cita", "code: if a {\n\tb", "divider: ", "paragraph: [1] Al [pie](https://pie.es)",
            "toggle: Comentarios (1)", ">paragraph: **Ana** · 2026-01-02\n¿Seguro?"
        ],
        "{}", g.told()
    );
    let x = g.extra("El título");
    assert_eq!((x["createdAt"].as_str(), x["updatedAt"].as_str()), (Some("2020-01-02T03:04:05Z"), Some("2021-01-02T03:04:05Z")));
    assert_eq!(g.report.word, 1);
    assert!(g.told().contains("Cambios sin aceptar"), "{}", g.told());
}

#[test]
fn pictures_tables_and_equations_of_word() {
    let pic = |id: &str| format!(r#"<w:drawing><wp:inline><wp:docPr descr="Un logo"/><a:blip r:embed="{id}"/></wp:inline></w:drawing>"#);
    let g = word(&[
        format!(r#"<w:p><w:r><w:t>antes</w:t></w:r><w:r>{}</w:r><w:r><w:t xml:space="preserve"> y después</w:t></w:r></w:p>"#, pic("img")),
        format!("<w:p><w:r>{}</w:r></w:p>", pic("emf")),
        format!(r#"<w:tbl><w:tr><w:tc><w:tcPr><w:gridSpan w:val="2"/></w:tcPr>{}</w:tc></w:tr><w:tr><w:tc><w:tcPr><w:vMerge w:val="restart"/></w:tcPr>{}{}</w:tc><w:tc><w:p><w:r>{}</w:r></w:p></w:tc></w:tr></w:tbl>"#, p("", "ancha"), p("", "1"), p("Lista", "2"), pic("img")),
        format!("<w:tbl><w:tr><w:tc>{}</w:tc></w:tr></w:tbl>", p("", "en un cuadro")),
        r#"<w:p><m:oMathPara><m:oMath><m:nary><m:naryPr><m:chr m:val="∑"/></m:naryPr><m:sub><m:r><m:t>i=1</m:t></m:r></m:sub><m:sup><m:r><m:t>n</m:t></m:r></m:sup><m:e><m:f><m:num><m:r><m:t>1</m:t></m:r></m:num><m:den><m:sSup><m:e><m:r><m:t>𝑥</m:t></m:r></m:e><m:sup><m:r><m:t>2</m:t></m:r></m:sup></m:sSup></m:den></m:f></m:e></m:nary></m:oMath></m:oMathPara></w:p>"#.into(),
        r#"<w:p><w:r><w:t xml:space="preserve">sea </w:t></w:r><m:oMath><m:rad><m:radPr><m:degHide m:val="1"/></m:radPr><m:deg/><m:e><m:r><m:t>α≤2</m:t></m:r></m:e></m:rad></m:oMath></w:p>"#.into(),
        r#"<w:p><w:r><mc:AlternateContent><mc:Choice><w:drawing><wps:txbx><w:txbxContent><w:p><w:r><w:t>flota</w:t></w:r></w:p></w:txbxContent></wps:txbx></w:drawing></mc:Choice><mc:Fallback><w:pict><v:textbox><w:txbxContent><w:p><w:r><w:t>flota</w:t></w:r></w:p></w:txbxContent></v:textbox></w:pict></mc:Fallback></mc:AlternateContent></w:r></w:p>"#.into(),
        r#"<w:p><w:r><w:pict><v:rect o:hr="t"/></w:pict></w:r></w:p>"#.into(),
        r#"<w:sdt><w:sdtPr><w:docPartObj><w:docPartGallery w:val="Table of Contents"/></w:docPartObj></w:sdtPr><w:sdtContent><w:p><w:r><w:t>Uno 1</w:t></w:r></w:p></w:sdtContent></w:sdt>"#.into(),
    ].concat());
    assert_eq!(g.tree(), ["Informe"]);
    let t = &g.page("Informe")[3];
    assert_eq!((t.kind.as_str(), crate::table::parse(&t.text)), ("table", vec![vec!["ancha".to_string(), String::new()], vec!["1\n• 2".into(), String::new()]]));
    let mut s = g.short("Informe");
    s.remove(3);
    assert_eq!(
        s,
        ["paragraph: antes y después", "image: @", "file: @", "image: @", "paragraph: en un cuadro", "equation: \\sum _{i=1}^{n} \\frac{1}{x^{2}}", "paragraph: sea \\(\\sqrt{\\alpha \\leq 2}\\)", "paragraph: flota", "divider: ", "toc: "],
        "{}", g.told()
    );
    assert_eq!(g.page("Informe")[1].extra["alt"], "Un logo");
    assert_eq!(g.report.attachments, 2);
}

/// Among documents, a `.docx` is a page; next to Markdown notes, a file of theirs.
#[test]
fn word_in_folders_and_zips() {
    let d = tempfile::tempdir().unwrap();
    let r = d.path().join("Papeles");
    std::fs::create_dir_all(r.join("Viejos")).unwrap();
    docx(&r.join("Uno.docx"), &p("", "uno"), &[]);
    docx(&r.join("Viejos/Dos.docx"), &p("", "dos"), &[]);
    w(&r, "~$Uno.docx", "x");
    w(&r, "Viejos/antiguo.doc", "x");
    w(&r, "lista.txt", "tres");
    let g = bring(&[&r]);
    assert_eq!(g.tree(), ["lista", "Uno", "Viejos", ">Dos"], "{}", g.told());
    assert!(g.told().contains(".doc antiguos"), "{}", g.told());

    let b = std::fs::read(r.join("Uno.docx")).unwrap();
    let z = d.path().join("varios.zip");
    zip(&z, &[("A.docx", &b), ("B.docx", &b)]);
    assert_eq!(bring(&[&z]).tree(), ["A", "B"]);

    w(&r, "nota.md", "[el informe](Uno.docx)");
    let g = bring(&[&r]);
    assert!(!g.tree().contains(&"Uno".to_string()));
    assert_eq!((g.report.word, g.report.attachments), (0, 1), "{:?}", g.short("nota"));

    // Broken: it is said, and the rest comes.
    let bad = d.path().join("roto.docx");
    std::fs::write(&bad, "no").unwrap();
    let g = bring(&[&bad, &r.join("lista.txt")]);
    assert_eq!(g.tree(), ["lista"]);
    assert!(g.told().contains("dañados"), "{}", g.told());
    assert!(loose_page("x.DOCX") && !loose_page("x.json"));
}

/// Nothing a document says can take more memory than it is let, or go too deep.
#[test]
fn a_hostile_document() {
    let deep = format!("{}{}{}", "<w:smartTag>".repeat(20_000), "<w:r><w:t>x</w:t></w:r>", "</w:smartTag>".repeat(20_000));
    let g = word(&format!("<w:p>{deep}</w:p>{}", p("", "sigue")));
    assert!(g.short("Informe").contains(&"paragraph: sigue".to_string()));

    let d = tempfile::tempdir().unwrap();
    let at = d.path().join("Bomba.docx");
    docx(&at, &p("", &"a".repeat(3_000_000)), &[]);
    let f = std::fs::File::open(&at).unwrap();
    assert!(crate::word::read(f, 0, 100_000, 1 << 30).is_err());
}

// ------------------------------------------------------------------ Keep

fn note(v: Value) -> String {
    let mut o = json!({"color": "DEFAULT", "isTrashed": false, "isPinned": false, "isArchived": false, "textContent": "", "title": "", "userEditedTimestampUsec": 1_600_000_000_000_000i64, "createdTimestampUsec": 1_500_000_000_000_000i64});
    o.as_object_mut().unwrap().extend(v.as_object().unwrap().clone());
    o.to_string()
}

#[test]
fn a_takeout_with_keep() {
    let d = tempfile::tempdir().unwrap();
    let z = d.path().join("takeout.zip");
    let a = note(json!({"title": "Compra", "listContent": [{"text": "pan", "isChecked": true}, {"text": "2*3", "isChecked": false}], "labels": [{"name": "Casa"}], "userEditedTimestampUsec": 1_700_000_000_000_000i64, "color": "RED"}));
    let b = note(json!({"textContent": "Una idea bastante larga que no cabe entera en el título de la página\n\notra línea", "attachments": [{"filePath": "x1.jpeg", "mimetype": "image/jpeg"}, {"filePath": "falta.png", "mimetype": "image/png"}], "annotations": [{"source": "WEBLINK", "title": "Web", "url": "https://a.es"}]}));
    let c = note(json!({"title": "Fija", "isPinned": true, "textContent": "a b", "textContentHtml": "<p dir=\"ltr\"><span style=\"font-weight:700\">a</span><span> b</span></p><p><br /></p><p>c</p>"}));
    let e = note(json!({"title": "Vieja", "isArchived": true, "textContent": "x"}));
    let t = note(json!({"title": "Tirada", "isTrashed": true}));
    let b64 = |s: &str| s.as_bytes().to_vec();
    zip(
        &z,
        &[
            ("Takeout/archive_browser.html", b"<html><body>indice</body></html>"),
            ("Takeout/Notas/Compra.json", &b64(&a)),
            ("Takeout/Notas/Compra.html", b"<html><body>Compra</body></html>"),
            ("Takeout/Notas/2020.json", &b64(&b)),
            ("Takeout/Notas/x1.jpg", b"\xff\xd8\xff x"),
            ("Takeout/Notas/Fija.json", &b64(&c)),
            ("Takeout/Notas/Vieja.json", &b64(&e)),
            ("Takeout/Notas/Tirada.json", &b64(&t)),
            ("Takeout/Notas/Etiquetas.txt", b"Casa"),
        ],
    );
    let g = bring(&[&z]);
    let long = "Una idea bastante larga que no cabe entera en el título de la…";
    assert_eq!(g.tree(), ["Fija", "Compra", long, "Archivadas", ">Vieja"], "{}", g.told());
    assert_eq!((g.report.keep, g.report.pages, g.report.attachments), (4, 5, 1));
    assert_eq!(g.short("Fija"), ["paragraph: **a** b", "paragraph: c"]);
    assert_eq!(g.short("Compra"), ["todo+: pan", "todo-: 2*3"]);
    assert_eq!(g.short(long), ["image: @", "paragraph: Una idea bastante larga que no cabe entera en el título de la página", "paragraph: otra línea", "bookmark: Web"]);
    let x = g.extra("Compra");
    assert_eq!((&x["tags"], x["createdAt"].as_str(), x["updatedAt"].as_str()), (&json!(["Casa"]), Some("2017-07-14T02:40:00Z"), Some("2023-11-14T22:13:20Z")));
    for told in ["papelera", "no venían en la descarga", "Colores"] {
        assert!(g.told().contains(told), "{told}: {}", g.told());
    }
    assert!(!g.told().contains("ninguna nota enlaza"), "{}", g.told());

    // The same notes out of the ZIP, in a folder or one by one.
    w(d.path(), "Keep/a.json", &a);
    w(d.path(), "Keep/c.json", &c);
    assert_eq!(bring(&[&d.path().join("Keep")]).tree(), ["Fija", "Compra"]);
    assert_eq!(bring(&[&d.path().join("Keep/a.json"), &d.path().join("Keep/c.json")]).tree(), ["Fija", "Compra"]);
}

/// A Takeout that also has Google Docs: both come.
#[test]
fn keep_and_documents_in_the_same_takeout() {
    let d = tempfile::tempdir().unwrap();
    let r = d.path().join("Takeout");
    w(&r, "Keep/a.json", note(json!({"title": "Nota"})));
    w(&r, "Keep/a.html", "<html><body>x</body></html>");
    w(&r, "Correo/x.txt", "nada");
    std::fs::create_dir_all(r.join("Drive")).unwrap();
    docx(&r.join("Drive/Carta.docx"), &p("", "hola"), &[]);
    let g = bring(&[&r]);
    let mut t = g.tree();
    t.sort();
    assert_eq!(t, [">Carta", "Drive", "Nota"], "{}", g.told());
}

// ------------------------------------------------------------------ Trello

fn board() -> Value {
    json!({
        "id": "5f5e1000aaaaaaaaaaaaaaaa", "name": "Reforma", "desc": "Lo de **casa**", "dateLastActivity": "2026-01-05T10:00:00.000Z",
        "lists": [
            {"id": "l2", "name": "Hecho", "closed": false, "pos": 3},
            {"id": "l1", "name": "Ideas", "closed": false, "pos": 1, "softLimit": 4},
            {"id": "l3", "name": "Vieja", "closed": true, "pos": 2}
        ],
        "members": [{"id": "m1", "fullName": "Ana", "username": "ana"}, {"id": "m2", "fullName": "Luis", "username": "luis"}],
        "customFields": [{"id": "f1", "name": "Coste", "type": "number"}, {"id": "f2", "name": "Zona", "options": [{"id": "o1", "value": {"text": "Cocina"}}]}],
        "checklists": [{"id": "k1", "idCard": "c1", "name": "Pasos", "pos": 1, "checkItems": [{"id": "i2", "name": "pintar", "state": "incomplete", "pos": 2}, {"id": "i1", "name": "medir", "state": "complete", "pos": 1, "due": "2026-02-01T12:00:00.000Z"}]}],
        "actions": [
            {"type": "commentCard", "date": "2026-01-04T12:00:00.000Z", "memberCreator": {"fullName": "Luis"}, "data": {"text": "vale", "card": {"id": "c1"}}},
            {"type": "commentCard", "date": "2026-01-03T12:00:00.000Z", "memberCreator": {"fullName": "Ana"}, "data": {"text": "¿azul?", "card": {"id": "c1"}}},
            {"type": "updateCard", "data": {"card": {"id": "c1"}}}
        ],
        "cards": [
            {"id": "c2", "name": "Segunda", "idList": "l1", "closed": false, "pos": 20, "labels": [{"name": "", "color": "sky_dark"}]},
            {"id": "c1", "name": "Pintar *todo*", "idList": "l1", "closed": false, "pos": 10, "desc": "Dos manos\n\n- mate", "due": "2026-02-03T12:00:00.000Z", "dueComplete": false, "dueReminder": 60, "start": "2026-02-01T12:00:00.000Z",
             "idMembers": ["m1", "m2"], "labels": [{"name": "Urgente", "color": "red"}],
             "attachments": [{"name": "foto.png", "url": "https://trello.com/1/cards/x/foto.png", "isUpload": true, "pos": 1}],
             "customFieldItems": [{"idCustomField": "f1", "value": {"number": "30"}}, {"idCustomField": "f2", "idValue": "o1"}]},
            {"id": "c3", "name": "Lista", "idList": "l2", "closed": false, "pos": 1},
            {"id": "c4", "name": "Guardada", "idList": "l1", "closed": true, "pos": 1},
            {"id": "c5", "name": "De otra", "idList": "l3", "closed": false, "pos": 1}
        ]
    })
}

#[test]
fn a_trello_board() {
    let d = tempfile::tempdir().unwrap();
    let at = d.path().join("abc.json");
    std::fs::write(&at, board().to_string()).unwrap();
    let g = bring(&[&at]);
    assert_eq!((g.tree(), g.report.trello), (vec!["Reforma".to_string()], 1));
    let b = g.page("Reforma");
    assert_eq!((b[0].kind.as_str(), b[0].text.as_str(), b[1].kind.as_str()), ("paragraph", "Lo de **casa**", "kanban"));
    let cfg = kanban::parse_config(&b[1].text);
    let cols: Vec<_> = cfg.columns.iter().map(|c| (c.label(), c.limit, c.hidden)).collect();
    assert_eq!(cols, [("Ideas".to_string(), Some(4), false), ("Hecho".into(), None, false), ("Archivadas".into(), None, true)]);
    let tasks: Vec<_> = b[2..].iter().map(|b| task_block::parse(&b.text).unwrap()).collect();
    let at: Vec<_> = tasks.iter().map(|t| (t.title.as_str(), cfg.columns[kanban::column_index(t.column.as_deref(), t.status, &cfg.columns)].label(), t.done())).collect();
    assert_eq!(at, [("Pintar \\*todo\\*", "Ideas".into(), false), ("Segunda", "Ideas".into(), false), ("Lista", "Hecho".into(), true), ("Guardada", "Archivadas".into(), true), ("De otra", "Archivadas".into(), true)]);
    let t = &tasks[0];
    assert_eq!((t.due_date().as_deref(), t.start.as_deref(), t.assignee.as_deref(), t.reminder, t.tags.clone()), (Some("2026-02-03"), Some("2026-02-01"), Some("Ana"), true, vec!["Urgente".to_string()]));
    assert_eq!(t.subtasks.iter().map(|s| (s.title.as_str(), s.done, s.due.as_deref())).collect::<Vec<_>>(), [("medir", true, Some("2026-02-01")), ("pintar", false, None)]);
    let doc: Vec<_> = t.description_doc().iter().map(|b| format!("{}: {}", b.kind, b.text)).collect();
    assert_eq!(
        doc,
        ["paragraph: Dos manos", "bullet: mate", "paragraph: También: Luis", "paragraph: Coste: 30", "paragraph: Zona: Cocina", "paragraph: [foto.png](https://trello.com/1/cards/x/foto.png)", "paragraph: **Ana** · 2026-01-03: ¿azul?", "paragraph: **Luis** · 2026-01-04: vale"]
    );
    assert_eq!(tasks[1].tags, ["celeste"]);
    assert!(g.told().contains("subidos a Trello") && g.told().contains("columna oculta"), "{}", g.told());
    assert_eq!(g.extra("Reforma")["createdAt"], "2020-09-13T12:26:40Z");

    // A whole workspace, in a ZIP with the same boards as tables; and what is not a board.
    let z = d.path().join("espacio.zip");
    let mut other = board();
    other["name"] = json!("Viaje");
    zip(&z, &[("e/a/a.json", board().to_string().as_bytes()), ("e/a/a.csv", b"Card ID,Card Name\n1,x\n"), ("e/b/b.json", other.to_string().as_bytes())]);
    let mut t = bring(&[&z]).tree();
    t.sort();
    assert_eq!(t, ["Reforma", "Viaje"]);
    let no = d.path().join("otra.json");
    std::fs::write(&no, "{\"a\":1}").unwrap();
    w(d.path(), "x.txt", "x");
    let g = bring(&[&no, &d.path().join("x.txt")]);
    assert_eq!(g.tree(), ["x"]);
    assert!(g.told().contains("no sabe leer"), "{}", g.told());
}

#[test]
fn they_are_in_the_registry() {
    let r = folio_core::extensions::builtin();
    assert!(r.importer(ids::IMPORT_WORD).unwrap().reads_file("Carta.DOCX"));
    assert!(r.importer(ids::IMPORT_KEEP).unwrap().reads_file("takeout.zip"));
    assert!(r.importer(ids::IMPORT_TRELLO).unwrap().reads_file("tablero.json"));
}
