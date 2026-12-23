//! The recovery-key sheet as a real A4 PDF (pure Rust, `printpdf`), laid out like the approved
//! mockup: Folio mark, notebook name, creation date, the key in groups of four in monospace, three
//! short instructions, a warning and ruled lines for a handwritten note. Always light paper.
//!
//! The bytes are only returned to the caller, who writes them to the one place the user chose;
//! nothing else touches the disk. Fonts: a subset of the bundled Inter and Source Serif 4 (their
//! default instances) is embedded; the key itself is set in the PDF standard Courier-Bold (ASCII).

use printpdf::{
    BuiltinFont, Color, FontId, LinePoint, Mm, Op, PaintMode, ParsedFont, PdfDocument, PdfFontHandle, PdfPage, PdfSaveOptions, Point, Polygon,
    PolygonRing, Pt, Rgb, TextItem, WindingOrder,
};

const INTER: &[u8] = include_bytes!("../../ui/assets/fonts/InterVariable.ttf");
const SERIF: &[u8] = include_bytes!("../../ui/assets/fonts/SourceSerif4Variable-Roman.ttf");

/// What the sheet says about the notebook.
pub struct SheetInfo<'a> {
    pub notebook_name: &'a str,
    pub created_ms: i64,
    /// The key of a Folio Cloud account (`notebook_name` is its address), not of a notebook.
    pub account: bool,
}

const MONTH_IDS: [&str; 12] = [
    "common-month-1", "common-month-2", "common-month-3", "common-month-4", "common-month-5", "common-month-6", "common-month-7",
    "common-month-8", "common-month-9", "common-month-10", "common-month-11", "common-month-12",
];

/// `10 de diciembre de 2026` / `December 10, 2026` for a Unix time in milliseconds (UTC), in the current language.
/// (The name is historical: it follows the interface language.)
pub fn spanish_date(ms: i64) -> String {
    let days = ms.div_euclid(86_400_000);
    // Civil-from-days (Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    let month = folio_i18n::tr(MONTH_IDS[(m - 1) as usize]);
    folio_i18n::tr!("common-date-day-month-year", day = d, month = month.as_str(), year = y)
}

/// Suggested file name: `Clave de recuperación - <name>.pdf` (in the current language) without characters Windows rejects.
pub fn suggested_file_name(notebook_name: &str) -> String {
    let clean: String =
        notebook_name.chars().map(|c| if "\\/:*?\"<>|".contains(c) || c.is_control() { '-' } else { c }).collect();
    let clean = clean.trim().trim_matches('.');
    let name = if clean.is_empty() { folio_i18n::tr!("data-security-pdf-file-default-name") } else { clean.to_string() };
    folio_i18n::tr!("data-security-pdf-file-name", name = name.as_str())
}

/// Split the key text into its groups (`ABCD-EFGH-…`).
pub fn key_groups(text: &str) -> Vec<String> {
    text.split('-').filter(|g| !g.is_empty()).map(str::to_string).collect()
}

fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::Rgb(Rgb::new(r as f32 / 255., g as f32 / 255., b as f32 / 255., None))
}

fn p(x: f32, y: f32) -> Point {
    Point::new(Mm(x), Mm(y))
}

struct Page {
    ops: Vec<Op>,
}

impl Page {
    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, fill: Color) {
        self.ops.push(Op::SetFillColor { col: fill });
        self.ops.push(Op::DrawPolygon {
            polygon: Polygon {
                rings: vec![PolygonRing {
                    points: [(x, y), (x + w, y), (x + w, y + h), (x, y + h)]
                        .into_iter()
                        .map(|(a, b)| LinePoint { p: p(a, b), bezier: false })
                        .collect(),
                }],
                mode: PaintMode::Fill,
                winding_order: WindingOrder::NonZero,
            },
        });
    }

    fn frame(&mut self, x: f32, y: f32, w: f32, h: f32, fill: Color, stroke: Color, thickness: f32) {
        self.ops.push(Op::SetFillColor { col: fill });
        self.ops.push(Op::SetOutlineColor { col: stroke });
        self.ops.push(Op::SetOutlineThickness { pt: Pt(thickness) });
        self.ops.push(Op::DrawPolygon {
            polygon: Polygon {
                rings: vec![PolygonRing {
                    points: [(x, y), (x + w, y), (x + w, y + h), (x, y + h)]
                        .into_iter()
                        .map(|(a, b)| LinePoint { p: p(a, b), bezier: false })
                        .collect(),
                }],
                mode: PaintMode::FillStroke,
                winding_order: WindingOrder::NonZero,
            },
        });
    }

    fn line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, color: Color, thickness: f32) {
        self.ops.push(Op::SetOutlineColor { col: color });
        self.ops.push(Op::SetOutlineThickness { pt: Pt(thickness) });
        self.ops.push(Op::DrawLine {
            line: printpdf::Line {
                points: vec![LinePoint { p: p(x1, y1), bezier: false }, LinePoint { p: p(x2, y2), bezier: false }],
                is_closed: false,
            },
        });
    }

    fn text(&mut self, font: &FontId, size: f32, x: f32, y: f32, color: Color, s: &str) {
        self.ops.push(Op::StartTextSection);
        self.ops.push(Op::SetFillColor { col: color });
        self.ops.push(Op::SetFont { font: PdfFontHandle::External(font.clone()), size: Pt(size) });
        self.ops.push(Op::SetTextCursor { pos: p(x, y) });
        self.ops.push(Op::ShowText { items: vec![TextItem::Text(s.to_string())] });
        self.ops.push(Op::EndTextSection);
    }

    fn mono(&mut self, size: f32, x: f32, y: f32, color: Color, s: &str) {
        self.ops.push(Op::StartTextSection);
        self.ops.push(Op::SetFillColor { col: color });
        self.ops.push(Op::SetFont { font: PdfFontHandle::Builtin(BuiltinFont::CourierBold), size: Pt(size) });
        self.ops.push(Op::SetTextCursor { pos: p(x, y) });
        self.ops.push(Op::ShowText { items: vec![TextItem::Text(s.to_string())] });
        self.ops.push(Op::EndTextSection);
    }

    /// A leaf: two arcs meeting at the tips, plus the midrib (the Folio mark).
    fn leaf(&mut self, x: f32, y: f32, size: f32, color: Color) {
        let pts = [(0.0, 0.0), (0.18, 0.5), (0.5, 0.82), (0.95, 0.95), (0.82, 0.5), (0.5, 0.18), (0.0, 0.0)];
        self.ops.push(Op::SetOutlineColor { col: color.clone() });
        self.ops.push(Op::SetOutlineThickness { pt: Pt(1.1) });
        self.ops.push(Op::DrawLine {
            line: printpdf::Line {
                points: pts.iter().map(|(a, b)| LinePoint { p: p(x + a * size, y + b * size), bezier: false }).collect(),
                is_closed: true,
            },
        });
        self.line(x, y, x + 0.62 * size, y + 0.62 * size, color, 1.1);
    }
}

/// Build the sheet. `key_text` is `XXXX-XXXX-…` (8 groups). Returns the PDF bytes.
pub fn render(info: &SheetInfo<'_>, key_text: &str) -> Result<Vec<u8>, String> {
    let mut warnings = Vec::new();
    let either = |account: String, notebook: String| if info.account { account } else { notebook };
    let mut doc = PdfDocument::new(&folio_i18n::tr!("data-security-pdf-title"));
    let inter = ParsedFont::from_bytes(INTER, 0, &mut warnings).ok_or_else(|| folio_i18n::tr!("data-security-pdf-font-inter"))?;
    let serif = ParsedFont::from_bytes(SERIF, 0, &mut warnings).ok_or_else(|| folio_i18n::tr!("data-security-pdf-font-serif"))?;
    let inter = doc.add_font(&inter);
    let serif = doc.add_font(&serif);

    let paper = rgb(250, 249, 245);
    let ink = rgb(26, 30, 24);
    let muted = rgb(100, 104, 94);
    let faint = rgb(140, 142, 132);
    let green = rgb(84, 106, 40);
    let rule = rgb(214, 213, 204);
    let white = rgb(255, 255, 255);
    let note_bg = rgb(238, 237, 230);

    let (w, h) = (210.0f32, 297.0f32);
    let (l, r) = (24.0f32, w - 24.0);
    let mut pg = Page { ops: Vec::new() };
    pg.rect(0., 0., w, h, paper.clone());

    // Header.
    let top = h - 28.0;
    pg.leaf(l, top - 1.0, 6.5, green.clone());
    pg.text(&serif, 15., l + 9.5, top, ink.clone(), "Folio");
    pg.text(&inter, 7.5, r - 34.0, top, muted.clone(), &folio_i18n::tr!("data-security-pdf-heading"));
    pg.line(l, top - 6.0, r, top - 6.0, rule.clone(), 0.6);

    // Notebook.
    pg.text(&inter, 7.5, l, top - 20.0, green.clone(), &either(folio_i18n::tr!("cloud-acct-pdf-heading"), folio_i18n::tr!("data-security-pdf-notebook")));
    let name: String = {
        let n = info.notebook_name.trim();
        let mut s: String = n.chars().take(40).collect();
        if n.chars().count() > 40 {
            s.push('…');
        }
        s
    };
    let size = if name.chars().count() > 26 { 24.0 } else { 32.0 };
    pg.text(&serif, size, l, top - 33.0, ink.clone(), &name);
    pg.text(&inter, 9., l, top - 42.0, muted.clone(), &{
        let date = spanish_date(info.created_ms);
        either(folio_i18n::tr!("cloud-acct-pdf-created", date = date.as_str()), folio_i18n::tr!("data-security-pdf-created", date = date.as_str()))
    });

    // Lede.
    pg.text(&serif, 11.5, l, top - 58.0, ink.clone(), &either(folio_i18n::tr!("cloud-acct-pdf-lede-1"), folio_i18n::tr!("data-security-pdf-lede-1")));
    pg.text(&serif, 11.5, l, top - 64.5, ink.clone(), &either(folio_i18n::tr!("cloud-acct-pdf-lede-2"), folio_i18n::tr!("data-security-pdf-lede-2")));

    // Key box.
    let (bx, bw, bh) = (l, r - l, 52.0);
    let by = top - 74.0 - bh;
    pg.frame(bx, by, bw, bh, white.clone(), rule.clone(), 0.8);
    pg.text(&inter, 7., bx + 6.0, by + bh - 9.0, muted.clone(), &folio_i18n::tr!("data-security-pdf-your-key"));
    pg.text(&inter, 7., bx + bw - 42.0, by + bh - 9.0, muted.clone(), &folio_i18n::tr!("data-security-pdf-groups"));
    let groups = key_groups(key_text);
    let col_w = (bw - 12.0) / 4.0;
    for (i, g) in groups.iter().take(8).enumerate() {
        let (c, row) = ((i % 4) as f32, (i / 4) as f32);
        let gx = bx + 6.0 + c * col_w;
        let gy = by + bh - 24.0 - row * 17.0;
        pg.text(&inter, 6., gx, gy + 8.5, faint.clone(), &(i + 1).to_string());
        pg.mono(20., gx, gy, ink.clone(), g);
        if i % 4 != 0 {
            pg.line(gx - 3.0, gy - 3.0, gx - 3.0, gy + 10.0, rule.clone(), 0.4);
        }
    }

    // How to use.
    let hy = by - 14.0;
    pg.text(&inter, 7.5, l, hy, muted.clone(), &folio_i18n::tr!("data-security-pdf-how"));
    let steps: [[String; 3]; 3] = [
        [either(folio_i18n::tr!("cloud-acct-pdf-step1-1"), folio_i18n::tr!("data-security-pdf-step1-1")), either(folio_i18n::tr!("cloud-acct-pdf-step1-2"), folio_i18n::tr!("data-security-pdf-step1-2")), either(folio_i18n::tr!("cloud-acct-pdf-step1-3"), folio_i18n::tr!("data-security-pdf-step1-3"))],
        [folio_i18n::tr!("data-security-pdf-step2-1"), folio_i18n::tr!("data-security-pdf-step2-2"), folio_i18n::tr!("data-security-pdf-step2-3")],
        [either(folio_i18n::tr!("cloud-acct-pdf-step3-1"), folio_i18n::tr!("data-security-pdf-step3-1")), either(folio_i18n::tr!("cloud-acct-pdf-step3-2"), folio_i18n::tr!("data-security-pdf-step3-2")), String::new()],
    ];
    for (i, lines) in steps.iter().enumerate() {
        let sx = l + i as f32 * (bw / 3.0);
        pg.text(&serif, 17., sx, hy - 11.0, green.clone(), &(i + 1).to_string());
        for (j, line) in lines.iter().enumerate() {
            if !line.is_empty() {
                pg.text(&inter, 8.5, sx + 6.0, hy - 8.5 - j as f32 * 4.4, ink.clone(), line);
            }
        }
    }

    // Warning.
    let wy = hy - 36.0;
    pg.frame(l, wy - 11.5, bw, 19.5, note_bg, rule.clone(), 0.3);
    let warn = [either(folio_i18n::tr!("cloud-acct-pdf-warn-1"), folio_i18n::tr!("data-security-pdf-warn-1")), folio_i18n::tr!("data-security-pdf-warn-2"), folio_i18n::tr!("data-security-pdf-warn-3")];
    for (j, line) in warn.iter().enumerate() {
        pg.text(&inter, 8., l + 5.0, wy + 3.0 - j as f32 * 4.6, ink.clone(), line);
    }

    // Note lines.
    let ny = wy - 28.0;
    pg.text(&inter, 7.5, l, ny, muted.clone(), &folio_i18n::tr!("data-security-pdf-where"));
    pg.text(&inter, 8., r - 26.0, ny, faint.clone(), &folio_i18n::tr!("data-security-pdf-handwrite"));
    for i in 0..3 {
        let ly = ny - 12.0 - i as f32 * 12.0;
        pg.line(l, ly, r, ly, rule.clone(), 0.4);
    }

    // Footer.
    pg.text(&inter, 7., l, 20.0, faint.clone(), &folio_i18n::tr!("data-security-pdf-footer-1"));
    pg.text(&inter, 7., r - 47.0, 20.0, faint, &folio_i18n::tr!("data-security-pdf-footer-2"));

    let page = PdfPage::new(Mm(w), Mm(h), pg.ops);
    let bytes = doc.with_pages(vec![page]).save(&PdfSaveOptions::default(), &mut Vec::new());
    if bytes.is_empty() {
        return Err(folio_i18n::tr!("data-security-pdf-generate-failed"));
    }
    Ok(bytes)
}

/// Write the sheet to `path` (the file the user chose in the save dialog). Nothing else is written.
pub fn save(path: &std::path::Path, info: &SheetInfo<'_>, key_text: &str) -> Result<(), String> {
    let bytes = render(info, key_text)?;
    folio_store::fs::write(path, bytes).map_err(|e| {
        // Only the system's error and the folder: never the key on the sheet.
        crate::diag::warn("keyring: could not save the recovery key sheet", &[("path", path.into()), ("error", crate::diag::err(&e))]);
        folio_i18n::tr!("data-security-pdf-save-failed", error = e.to_string().as_str())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_spanish() {
        assert_eq!(spanish_date(0), "1 de enero de 1970");
        // 2026-12-10T00:00:00Z
        assert_eq!(spanish_date(1_796_860_800_000), "10 de diciembre de 2026");
        // leap day
        assert_eq!(spanish_date(1_709_164_800_000), "29 de febrero de 2024");
    }

    #[test]
    fn file_names_avoid_forbidden_characters() {
        assert_eq!(suggested_file_name("Mi libreta"), "Clave de recuperación - Mi libreta.pdf");
        assert_eq!(suggested_file_name("a/b:c*"), "Clave de recuperación - a-b-c-.pdf");
        assert_eq!(suggested_file_name("  "), "Clave de recuperación - libreta.pdf");
    }

    #[test]
    fn groups_split_on_dashes() {
        assert_eq!(key_groups("ABCD-EFGH-JKMN"), ["ABCD", "EFGH", "JKMN"]);
    }

    #[test]
    fn the_sheet_is_a_small_real_pdf() {
        let key = "5C8J-MSJK-DT5R-R37D-JR39-AR1N-BXPX-ZTGQ";
        let info = SheetInfo { notebook_name: "Libreta personal", created_ms: 1_796_860_800_000, account: false };
        let bytes = render(&info, key).unwrap();
        assert!(bytes.starts_with(b"%PDF-"));
        assert!(String::from_utf8_lossy(&bytes[bytes.len().saturating_sub(16)..]).contains("%%EOF"));
        // Fonts are subset: far smaller than the 2 MB of the two embedded files.
        assert!(bytes.len() < 400_000, "{} bytes", bytes.len());
        // A very long name still renders.
        let long = SheetInfo { notebook_name: &"ñ".repeat(80), created_ms: 0, account: true };
        assert!(render(&long, key).is_ok());
        if let Ok(dir) = std::env::var("FOLIO_PDF_TEST_OUT") {
            folio_store::fs::write(std::path::Path::new(&dir).join("sheet.pdf"), &bytes).unwrap();
        }
    }
}
