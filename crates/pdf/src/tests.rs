use super::*;

/// A PDF of one page made by hand: two lines of text, the first one highlighted, and a note.
fn sample(extra: &str) -> Vec<u8> {
    let content = "BT /F1 20 Tf 50 700 Td (Hola mundo) Tj 0 -30 Td (Segunda l\\355nea) Tj ET";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> {extra} >>"),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into(),
    ];
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut at = Vec::new();
    for (i, o) in objects.iter().enumerate() {
        at.push(out.len());
        out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).bytes());
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", at.len() + 1).bytes());
    at.iter().for_each(|a| out.extend(format!("{a:010} 00000 n \n").bytes()));
    out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF", at.len() + 1).bytes());
    out
}

const MARKS: &str = "/Annots [ << /Type /Annot /Subtype /Text /Rect [300 600 320 620] /Contents (Preguntar a Eva) >> \
    << /Type /Annot /Subtype /Highlight /Rect [50 695 160 720] /QuadPoints [50 720 95 720 50 695 95 695] /C [1 0.9 0] /Contents <FEFF00A1004F006A006F0021> >> \
    << /Type /Annot /Subtype /Link /Rect [0 0 10 10] >> ]";

#[test]
fn draws_a_page() {
    let doc = Doc::open(sample("")).unwrap();
    assert_eq!((doc.len(), doc.size(0)), (1, (600., 800.)));
    let p = doc.draw(0, 0.5).unwrap();
    assert_eq!((p.width, p.height, p.bgra.len()), (300, 400, 300 * 400 * 4));
    // White paper with ink on it.
    let dark = p.bgra.chunks_exact(4).filter(|c| c[0] < 100).count();
    assert!(p.bgra[0] == 255 && dark > 50 && dark < 3000, "{dark}");
    assert!(doc.draw(3, 1.).is_err());
}

#[test]
fn finds_words_where_they_are() {
    let doc = Doc::open(sample("")).unwrap();
    let t = doc.text(0);
    assert_eq!(t.plain(), "Hola mundo\nSegunda línea");
    let hits = t.find("LINEA");
    assert_eq!(hits.len(), 1);
    let r = hits[0][0];
    // «Segunda » in Helvetica 20 is some 85 points, and the line is 130 points from the top.
    assert!((r.x - 135.).abs() < 6. && (r.y..r.y + r.h).contains(&125.) && (r.w - 45.).abs() < 6., "{r:?}");
    // Across two lines, a box for each.
    assert_eq!(t.find("mundo segunda")[0].len(), 2);
    assert!(t.find("nada").is_empty() && t.find("  ").is_empty());
}

#[test]
fn selects_and_reads_on() {
    let t = Doc::open(sample("")).unwrap().text(0);
    // From before the first letter to the middle of the second line.
    let (what, boxes) = t.between((0., 95.), (90., 128.));
    assert!(what.starts_with("Hola mundo\nSegu") && boxes.len() == 2, "{what:?} {boxes:?}");
    assert_eq!(t.between((90., 128.), (0., 95.)).0, what);
    assert_eq!(t.paragraphs(), ["Hola mundo Segunda línea"]);
}

#[test]
fn reads_highlights_and_notes() {
    let doc = Doc::open(sample(MARKS)).unwrap();
    let m = doc.marks();
    assert_eq!(m.len(), 2);
    assert_eq!((m[0].kind, m[0].quote.as_str(), m[0].note.as_str()), (MarkKind::Highlight, "Hola", "¡Ojo!"));
    assert_eq!(m[0].color, Some([1., 0.9, 0.]));
    assert_eq!((m[1].kind, m[1].quote.as_str(), m[1].note.as_str()), (MarkKind::Note, "", "Preguntar a Eva"));
}

#[test]
fn a_broken_file_is_said() {
    assert_eq!(Doc::open(b"hola".to_vec()).err(), Some(Problem::Damaged));
    let mut half = sample("");
    half.truncate(120);
    assert!(Doc::open(half).is_err());
}
