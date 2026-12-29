//! A page as an A4 PDF, laid out here with `printpdf` (pure Rust, MIT): real text (selectable and
//! searchable) in the bundled Inter and Source Serif 4 (subset and embedded), working links,
//! embedded pictures. Light paper. Characters the fonts lack (emoji, CJK) are left out and counted.

use folio_core::{Block, parse_inline};
use folio_i18n::tr;
use printpdf::{
    Actions, Color, Destination, PdfFontHandle, FontId, LinePoint, LinkAnnotation, Mm, Op, PaintMode, ParsedFont, PdfDocument, PdfPage, PdfSaveOptions,
    Point, Polygon, PolygonRing, Pt, RawImage, Rect, Rgb, TextItem, TextRenderingMode, WindingOrder, XObjectTransform,
};
use serde_json::Value;

use std::collections::HashMap;

use crate::export::PageLinks;
use crate::mdout::Links;

const INTER: &[u8] = include_bytes!("../../ui/assets/fonts/InterVariable.ttf");
const INTER_I: &[u8] = include_bytes!("../../ui/assets/fonts/InterVariable-Italic.ttf");
const SERIF: &[u8] = include_bytes!("../../ui/assets/fonts/SourceSerif4Variable-Roman.ttf");

const W: f32 = 595.28;
const H: f32 = 841.89;
const LEFT: f32 = 62.0;
const RIGHT: f32 = W - 62.0;
const TOP: f32 = H - 64.0;
const BOTTOM: f32 = 60.0;
const BODY: f32 = 10.5;

/// The three faces, parsed once per export.
pub struct Fonts {
    faces: [ParsedFont; 3],
}

impl Fonts {
    pub fn load() -> anyhow::Result<Self> {
        let mut w = Vec::new();
        let p = |b: &[u8], w: &mut Vec<_>| ParsedFont::from_bytes(b, 0, w).ok_or_else(|| anyhow::anyhow!("{}", tr!("store-export-pdf-font")));
        Ok(Self { faces: [p(INTER, &mut w)?, p(INTER_I, &mut w)?, p(SERIF, &mut w)?] })
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Face {
    Sans = 0,
    Italic = 1,
    Serif = 2,
}

#[derive(Clone)]
struct Style {
    face: Face,
    size: f32,
    bold: bool,
    color: (u8, u8, u8),
    link: Option<String>,
    strike: bool,
    code: bool,
    /// Highlighted: a box of its colour behind the word.
    mark: Option<folio_core::Highlight>,
}

struct Word {
    text: String,
    style: Style,
    width: f32,
    /// Width of the space that follows (0 when none).
    space: f32,
    newline: bool,
}

const INK: (u8, u8, u8) = (27, 30, 24);
const MUTED: (u8, u8, u8) = (95, 100, 89);
const FAINT: (u8, u8, u8) = (139, 142, 132);
const ACCENT: (u8, u8, u8) = (84, 106, 40);
const RULE: (u8, u8, u8) = (220, 218, 208);
const SOFT: (u8, u8, u8) = (240, 238, 230);

fn col(c: (u8, u8, u8)) -> Color {
    Color::Rgb(Rgb::new(c.0 as f32 / 255., c.1 as f32 / 255., c.2 as f32 / 255., None))
}

fn pt(x: f32, y: f32) -> Point {
    Point { x: Pt(x), y: Pt(y) }
}

struct Writer<'a> {
    fonts: &'a Fonts,
    ids: [FontId; 3],
    pages: Vec<Vec<Op>>,
    ops: Vec<Op>,
    y: f32,
    doc: &'a mut PdfDocument,
    missing: usize,
    /// Where each block of this PDF starts: (page index, y in points).
    anchors: HashMap<String, (usize, f32)>,
    /// Links to a block of this PDF, resolved once every block has its place: (page index, op index, block).
    jumps: Vec<(usize, usize, String)>,
}

impl Writer<'_> {
    fn glyph_w(&self, face: Face, c: char, size: f32) -> Option<f32> {
        let f = self.fonts.faces[face as usize].as_azul();
        let g = f.lookup_glyph_index(c as u32).filter(|g| *g != 0)?;
        let mut adv = f.get_horizontal_advance(g) as f32;
        if c == ' ' && adv == 0.0 {
            // The variable fonts' space has no advance of its own in `hmtx` here.
            adv = f.space_width.unwrap_or(0) as f32;
        }
        if adv == 0.0 && c == ' ' {
            return Some(size * 0.26);
        }
        Some(adv / f.font_metrics.units_per_em as f32 * size)
    }

    /// Width of `s`, dropping characters the face has no glyph for.
    fn measure(&mut self, s: &str, st: &Style) -> (String, f32) {
        let mut kept = String::new();
        let mut w = 0.0;
        for c in s.chars() {
            match self.glyph_w(st.face, c, st.size) {
                Some(g) => {
                    kept.push(c);
                    w += g;
                }
                None if c == '\u{fe0f}' || c == '\u{200d}' => {}
                None => self.missing += 1,
            }
        }
        let n = kept.chars().count() as f32;
        (kept, w + if st.bold { 0.006 * st.size * n } else { 0.0 })
    }

    fn new_page(&mut self) {
        let ops = std::mem::take(&mut self.ops);
        self.pages.push(ops);
        self.y = TOP;
    }

    fn need(&mut self, h: f32) {
        if self.y - h < BOTTOM && self.y < TOP - 1.0 {
            self.new_page();
        }
    }

    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, c: (u8, u8, u8)) {
        self.ops.push(Op::SetFillColor { col: col(c) });
        self.ops.push(Op::DrawPolygon {
            polygon: Polygon {
                rings: vec![PolygonRing {
                    points: [(x, y), (x + w, y), (x + w, y + h), (x, y + h)].into_iter().map(|(a, b)| LinePoint { p: pt(a, b), bezier: false }).collect(),
                }],
                mode: PaintMode::Fill,
                winding_order: WindingOrder::NonZero,
            },
        });
    }

    fn hline(&mut self, x1: f32, x2: f32, y: f32, c: (u8, u8, u8), t: f32) {
        self.ops.push(Op::SetOutlineColor { col: col(c) });
        self.ops.push(Op::SetOutlineThickness { pt: Pt(t) });
        self.ops.push(Op::DrawLine { line: printpdf::Line { points: vec![LinePoint { p: pt(x1, y), bezier: false }, LinePoint { p: pt(x2, y), bezier: false }], is_closed: false } });
    }

    fn vline(&mut self, x: f32, y1: f32, y2: f32, c: (u8, u8, u8), t: f32) {
        self.ops.push(Op::SetOutlineColor { col: col(c) });
        self.ops.push(Op::SetOutlineThickness { pt: Pt(t) });
        self.ops.push(Op::DrawLine { line: printpdf::Line { points: vec![LinePoint { p: pt(x, y1), bezier: false }, LinePoint { p: pt(x, y2), bezier: false }], is_closed: false } });
    }

    fn text_at(&mut self, x: f32, y: f32, s: &str, st: &Style) {
        if s.is_empty() {
            return;
        }
        let id = self.ids[st.face as usize].clone();
        self.ops.push(Op::StartTextSection);
        self.ops.push(Op::SetFillColor { col: col(st.color) });
        if st.bold {
            self.ops.push(Op::SetOutlineColor { col: col(st.color) });
            self.ops.push(Op::SetOutlineThickness { pt: Pt(st.size * 0.035) });
            self.ops.push(Op::SetTextRenderingMode { mode: TextRenderingMode::FillStroke });
        }
        self.ops.push(Op::SetFont { font: PdfFontHandle::External(id), size: Pt(st.size) });
        self.ops.push(Op::SetTextCursor { pos: pt(x, y) });
        self.ops.push(Op::ShowText { items: vec![TextItem::Text(s.to_string())] });
        if st.bold {
            self.ops.push(Op::SetTextRenderingMode { mode: TextRenderingMode::Fill });
        }
        self.ops.push(Op::EndTextSection);
    }

    fn words(&mut self, runs: Vec<(String, Style)>) -> Vec<Word> {
        let mut out: Vec<Word> = Vec::new();
        for (text, st) in runs {
            let space_w = self.glyph_w(st.face, ' ', st.size).unwrap_or(st.size * 0.28);
            for (li, line) in text.split('\n').enumerate() {
                if li > 0 {
                    out.push(Word { text: String::new(), style: st.clone(), width: 0.0, space: 0.0, newline: true });
                }
                let parts: Vec<&str> = line.split(' ').collect();
                for (i, p) in parts.iter().enumerate() {
                    let last = i + 1 == parts.len();
                    if p.is_empty() {
                        // A run ending in a space: the word before already has it.
                        if last && i > 0 {
                            continue;
                        }
                        if let Some(w) = out.last_mut().filter(|w| !w.newline) {
                            w.space += space_w;
                        }
                        continue;
                    }
                    let (kept, w) = self.measure(p, &st);
                    out.push(Word { text: kept, style: st.clone(), width: w, space: if last { 0.0 } else { space_w }, newline: false });
                }
            }
        }
        out
    }

    /// Lay out words from `x0` to `x1`; returns the lines as (start, end) ranges.
    fn break_lines(words: &mut Vec<Word>, width: f32) -> Vec<(usize, usize)> {
        // Split words wider than the line.
        let mut i = 0;
        while i < words.len() {
            if words[i].width > width && words[i].text.chars().count() > 1 {
                let w = &words[i];
                let n = w.text.chars().count();
                let per = (n as f32 * width / w.width).floor().max(1.0) as usize;
                let head: String = w.text.chars().take(per).collect();
                let tail: String = w.text.chars().skip(per).collect();
                let ratio = w.width / n as f32;
                let mut tw = Word { text: tail, style: w.style.clone(), width: ratio * (n - per) as f32, space: w.space, newline: false };
                tw.style = w.style.clone();
                words[i].text = head;
                words[i].width = ratio * per as f32;
                words[i].space = 0.0;
                words.insert(i + 1, tw);
            }
            i += 1;
        }
        let mut lines = Vec::new();
        let mut start = 0;
        let mut x = 0.0;
        for (i, w) in words.iter().enumerate() {
            if w.newline {
                lines.push((start, i));
                start = i + 1;
                x = 0.0;
                continue;
            }
            if x > 0.0 && x + w.width > width {
                lines.push((start, i));
                start = i;
                x = 0.0;
            }
            x += w.width + w.space;
        }
        lines.push((start, words.len()));
        lines
    }

    /// A wrapped paragraph. `bg` paints each line's band; `bar` draws a quote bar.
    fn para(&mut self, runs: Vec<(String, Style)>, x0: f32, lh: f32, bg: Option<(u8, u8, u8)>, bar: bool) {
        let mut words = self.words(runs);
        let lines = Self::break_lines(&mut words, RIGHT - x0 - if bg.is_some() { 16.0 } else { 0.0 });
        let pad = if bg.is_some() { 8.0 } else { 0.0 };
        for (li, (a, b)) in lines.iter().enumerate() {
            self.need(lh + if li == 0 { pad } else { 0.0 });
            let top_pad = if li == 0 { pad } else { 0.0 };
            let bottom_pad = if li + 1 == lines.len() { pad } else { 0.0 };
            if let Some(c) = bg {
                self.rect(x0, self.y - lh - top_pad - bottom_pad, RIGHT - x0, lh + top_pad + bottom_pad, c);
            }
            if bar {
                self.vline(x0, self.y, self.y - lh, RULE, 2.0);
            }
            self.y -= top_pad;
            let base = self.y - lh * 0.75;
            let mut x = x0 + pad + if bar { 12.0 } else { 0.0 };
            for w in &words[*a..*b] {
                if w.newline {
                    continue;
                }
                if w.style.code {
                    self.rect(x - 1.0, base - 2.5, w.width + 2.0, w.style.size + 3.0, SOFT);
                } else if let Some(h) = w.style.mark {
                    self.rect(x, base - 2.5, w.width + w.space, w.style.size + 3.0, h.rgb());
                }
                if w.space > 0.0 {
                    self.text_at(x, base, &format!("{} ", w.text), &w.style);
                } else {
                    self.text_at(x, base, &w.text, &w.style);
                }
                if w.style.strike {
                    self.hline(x, x + w.width, base + w.style.size * 0.3, w.style.color, 0.6);
                }
                if let Some(u) = &w.style.link {
                    self.hline(x, x + w.width, base - 1.5, ACCENT, 0.4);
                    // A block of this PDF: a jump inside it (its page is known once everything is laid out).
                    let action = match u.strip_prefix(JUMP) {
                        Some(block) => {
                            self.jumps.push((self.pages.len(), self.ops.len(), block.to_string()));
                            Actions::Goto(Destination::Xyz { page: 1, left: None, top: None, zoom: None })
                        }
                        None => Actions::Uri(u.clone()),
                    };
                    self.ops.push(Op::LinkAnnotation {
                        link: LinkAnnotation::new(
                            Rect { x: Pt(x), y: Pt(base - 3.0), width: Pt(w.width + w.space), height: Pt(w.style.size + 4.0), mode: None, winding_order: None },
                            action,
                            Some(printpdf::BorderArray::Solid([0.0, 0.0, 0.0])),
                            None,
                            None,
                        ),
                    });
                }
                x += w.width + w.space;
            }
            self.y -= lh + bottom_pad;
        }
    }

    /// A drawn equation or diagram: `w`×`h` points wide at most (smaller if it does not fit),
    /// centred between `x0` and the right margin.
    fn picture(&mut self, bytes: &[u8], w: f32, h: f32, x0: f32) -> bool {
        let mut warn = Vec::new();
        let Ok(img) = RawImage::decode_from_bytes(bytes, &mut warn) else { return false };
        let pw = img.width.max(1) as f32;
        let fit = ((RIGHT - x0) / w.max(1.0)).min((TOP - BOTTOM - 20.0) / h.max(1.0)).min(1.0);
        let (w, h) = (w * fit, h * fit);
        self.need(h + 10.0);
        let id = self.doc.add_image(&img);
        self.y -= 5.0;
        let x = x0 + ((RIGHT - x0) - w) / 2.0;
        self.ops.push(Op::UseXobject {
            id,
            transform: XObjectTransform { translate_x: Some(Pt(x)), translate_y: Some(Pt(self.y - h)), dpi: Some(pw * 72.0 / w), ..Default::default() },
        });
        self.y -= h + 7.0;
        true
    }

    fn image(&mut self, bytes: &[u8], x0: f32) -> bool {
        let mut warn = Vec::new();
        let Ok(img) = RawImage::decode_from_bytes(bytes, &mut warn) else { return false };
        let (pw, ph) = (img.width.max(1) as f32, img.height.max(1) as f32);
        let mut w = (RIGHT - x0).min(pw * 0.75);
        let mut h = w * ph / pw;
        let max_h = TOP - BOTTOM - 20.0;
        if h > max_h {
            w *= max_h / h;
            h = max_h;
        }
        self.need(h + 8.0);
        let id = self.doc.add_image(&img);
        self.y -= 4.0;
        self.ops.push(Op::UseXobject {
            id,
            transform: XObjectTransform { translate_x: Some(Pt(x0)), translate_y: Some(Pt(self.y - h)), dpi: Some(pw * 72.0 / w), ..Default::default() },
        });
        self.y -= h + 6.0;
        true
    }
}

fn style(face: Face, size: f32, color: (u8, u8, u8)) -> Style {
    Style { face, size, bold: false, color, link: None, strike: false, code: false, mark: None }
}

/// Marks a link (`Style::link`) to a block drawn in this same PDF: a jump, not a URI.
const JUMP: &str = "\u{1}jump:";

fn marked(m: &folio_core::Marks, base: &Style) -> Style {
    let mut st = base.clone();
    st.bold |= m.bold;
    if m.italic && st.face == Face::Sans {
        st.face = Face::Italic;
    }
    st.strike = m.strike;
    st.mark = m.highlight;
    if let Some(i) = m.ink {
        st.color = i.rgb();
    }
    if m.code {
        st.code = true;
        st.size = base.size * 0.92;
    }
    st
}

/// Inline text to runs; links to exported pages point to their PDF (relative), links to a block of this page
/// jump to it inside the PDF, web links stay.
///
/// A link to a block of another page opens that page's PDF at its start: printpdf 0.13.1 only writes `/GoTo`
/// (inside this file) and `/URI` actions, not `/GoToR` with a named destination in another file.
fn runs(text: &str, base: &Style, links: &mut PageLinks) -> Vec<(String, Style)> {
    parse_inline(text)
        .into_iter()
        .map(|sp| {
            let mut st = marked(&sp.marks, base);
            if let Some(u) = sp.link {
                let target = if let Some(id) = u.strip_prefix("folio://open/") {
                    let (page, block) = id.split_once('#').map_or((id, None), |(p, b)| (p, Some(crate::names::decode_percent(b))));
                    match block.filter(|b| links.here.contains(b)) {
                        Some(b) => Some(format!("{JUMP}{b}")),
                        None => links.page(&crate::names::decode_percent(page)).map(|p| crate::names::encode_path(&p)),
                    }
                } else if u.starts_with("attachments/") {
                    links.asset(&u).map(|p| crate::names::encode_path(&p))
                } else if u.starts_with("http://") || u.starts_with("https://") || u.starts_with("mailto:") {
                    Some(u)
                } else {
                    None
                };
                if target.is_some() && sp.marks.ink.is_none() {
                    st.color = ACCENT;
                }
                st.link = target;
            }
            (sp.text, st)
        })
        .collect()
}

fn s<'a>(b: &'a Block, k: &str) -> &'a str {
    b.extra.get(k).and_then(Value::as_str).unwrap_or("").trim()
}

/// The PDF bytes of one page.
pub fn page(fonts: &Fonts, title: &str, blocks: &[Block], links: &mut PageLinks) -> anyhow::Result<Vec<u8>> {
    let mut doc = PdfDocument::new(title);
    let ids = [doc.add_font(&fonts.faces[0]), doc.add_font(&fonts.faces[1]), doc.add_font(&fonts.faces[2])];
    let mut w = Writer { fonts, ids, pages: Vec::new(), ops: Vec::new(), y: TOP, doc: &mut doc, missing: 0, anchors: HashMap::new(), jumps: Vec::new() };
    let untitled = tr!("common-untitled");
    let t = if title.trim().is_empty() { untitled.as_str() } else { title };
    w.para(vec![(t.to_string(), style(Face::Serif, 24.0, INK))], LEFT, 32.0, None, false);
    w.y -= 10.0;
    blocks_pdf(&mut w, blocks, links, 0.0);
    let missing = w.missing;
    let last = std::mem::take(&mut w.ops);
    w.pages.push(last);
    for (pi, oi, block) in std::mem::take(&mut w.jumps) {
        let Some(&(page, y)) = w.anchors.get(&block) else { continue };
        // (a block that starts at the very bottom is drawn on the next page)
        let dest = if y - BODY * 2.0 < BOTTOM && page + 1 < w.pages.len() { (page + 1, TOP) } else { (page, y) };
        if let Some(Op::LinkAnnotation { link }) = w.pages.get_mut(pi).and_then(|p| p.get_mut(oi)) {
            link.actions = Actions::Goto(Destination::Xyz { page: dest.0 + 1, left: None, top: Some(dest.1 + 6.0), zoom: None });
        }
    }
    let pages: Vec<PdfPage> = std::mem::take(&mut w.pages).into_iter().map(|ops| {
        let mut all = vec![];
        all.extend(ops);
        PdfPage::new(Mm(210.0), Mm(297.0), all)
    }).collect();
    if missing > 0 {
        links.notes.add(&folio_i18n::tr!("store-export-note-pdf-glyphs"), None);
    }
    let mut warnings = Vec::new();
    let bytes = doc.with_pages(pages).save(&PdfSaveOptions::default(), &mut warnings);
    anyhow::ensure!(bytes.starts_with(b"%PDF"), "{}", tr!("store-export-pdf-failed"));
    Ok(bytes)
}

/// Columns: one after the other under a small label (a PDF page is one flow); a template button:
/// its label, then the blocks it inserts, indented.
fn composite_pdf(w: &mut Writer, b: &Block, links: &mut PageLinks, x0: f32) {
    use crate::composite::{self, Columns, Template};
    let lh = BODY * 1.55;
    let label = |w: &mut Writer, t: String| {
        w.y -= 4.0;
        w.para(vec![(t, style(Face::Italic, BODY * 0.85, FAINT))], x0, lh, None, false);
    };
    if b.kind == composite::COLUMNS {
        let c = Columns::load(&b.text, &mut String::new);
        let n = c.columns.len();
        for (i, col) in c.columns.iter().enumerate() {
            label(w, tr!("store-export-column", index = i + 1, total = n));
            blocks_pdf(w, &col.blocks, links, x0 - LEFT + 12.0);
        }
        return;
    }
    let t = Template::load(&b.text);
    let mut st = style(Face::Sans, BODY, ACCENT);
    st.bold = true;
    w.y -= 3.0;
    w.para(vec![(t.shown_label().to_string(), st), (format!("  · {}", tr!("store-export-template-button")), style(Face::Sans, BODY * 0.85, FAINT))], x0, lh, Some(SOFT), false);
    blocks_pdf(w, &t.blocks, links, x0 - LEFT + 12.0);
}

/// Draw a list of blocks (a page body, a column) `indent` points right of the margin.
fn blocks_pdf(w: &mut Writer, blocks: &[Block], links: &mut PageLinks, indent: f32) {
    crate::table::meet(links.store, blocks);
    let body = style(Face::Sans, BODY, INK);
    let lh = BODY * 1.55;
    let mut counters: Vec<u32> = Vec::new();
    // (a panel is one view under another)
    let mut open: Vec<Block> = Vec::new();
    for b in blocks {
        match crate::panel::rows(b) {
            Some(rows) => {
                open.extend(crate::table::database_as_blocks(b, false).unwrap_or_default());
                open.extend(rows.into_iter().flatten().map(|(_, mut t)| {
                    t.depth = b.depth;
                    t
                }));
            }
            None => open.push(b.clone()),
        }
    }
    let shown: Vec<Block> = open.iter().flat_map(|b| {
        let chart = crate::chart::is_chart(b);
        let mut out = crate::table::database_as_blocks(b, !chart).unwrap_or_default();
        if chart || out.is_empty() {
            out.push(b.clone());
        }
        out
    }).collect();
    // The callouts what is being written is in (their depth, and where their box starts): a bar joins it all.
    let mut held: Vec<u32> = Vec::new();
    let mut from: Option<(usize, f32, Vec<u32>)> = None;
    for b in shown.iter().map(Some).chain([None]) {
        if let Some((page, y, held)) = from.take() {
            let y = if w.pages.len() == page { y } else { TOP };
            for d in &held {
                w.vline(LEFT + indent + (*d as f32 * 18.0).min(180.0) + 1.5, y, w.y, SOFT, 3.0);
            }
        }
        let Some(b) = b else { break };
        held.retain(|d| *d < b.depth);
        if !held.is_empty() {
            from = Some((w.pages.len(), w.y, held.clone()));
        }
        if b.kind == "callout" {
            held.push(b.depth);
        }
        if !b.id.is_empty() {
            w.anchors.entry(b.id.clone()).or_insert((w.pages.len(), w.y));
        }
        if let Some(c) = crate::chart::drawn(b, ((RIGHT - LEFT - indent) / 0.75).max(200.0)) {
            let x0 = LEFT + indent + (b.depth as f32 * 18.0).min(180.0);
            if crate::chart::png(&c, 3.0).is_some_and(|png| w.picture(&png, c.width * 0.75, c.height * 0.75, x0)) {
                counters.truncate(b.depth as usize);
                continue;
            }
        }
        let d = b.depth as usize;
        counters.resize(counters.len().max(d + 1), 0);
        counters.truncate(d + 1);
        if b.kind == "numbered" {
            counters[d] += 1;
        } else {
            counters[d] = 0;
        }
        let x0 = LEFT + indent + (d as f32 * 18.0).min(180.0);
        let marker = |w: &mut Writer, m: &str, color| {
            let st = style(Face::Sans, BODY, color);
            let (m, mw) = w.measure(m, &st);
            w.need(lh);
            let y = w.y - lh * 0.75;
            w.text_at(x0 + 12.0 - mw, y, &m, &st);
        };
        let check = |w: &mut Writer, done: bool| {
            w.need(lh);
            let y = w.y - lh * 0.75 - 1.0;
            let (bx, s) = (x0 + 2.0, 8.0);
            w.rect(bx - 0.5, y - 0.5, s + 1.0, s + 1.0, if done { ACCENT } else { MUTED });
            if !done {
                w.rect(bx + 0.3, y + 0.3, s - 0.6, s - 0.6, (255, 255, 255));
            }
        };
        match b.kind.as_str() {
            "paragraph" | "text" => {
                w.y -= 3.0;
                w.para(runs(&b.text, &body, links), x0, lh, None, false)
            }
            "h1" | "h2" | "h3" => {
                let size = match b.kind.as_str() { "h1" => 18.0, "h2" => 15.0, _ => 12.5 };
                w.y -= size * 0.8;
                w.need(size * 3.0);
                let mut st = style(Face::Serif, size, INK);
                st.bold = true;
                w.para(runs(&b.text, &st, links), x0, size * 1.35, None, false);
            }
            "bullet" | "bulleted" | "toggle" => {
                marker(&mut *w, if b.kind == "toggle" { "▸" } else { "•" }, MUTED);
                w.para(runs(&b.text, &body, links), x0 + 18.0, lh, None, false);
            }
            "numbered" => {
                marker(&mut *w, &format!("{}.", counters[d]), MUTED);
                w.para(runs(&b.text, &body, links), x0 + 18.0, lh, None, false);
            }
            "todo" | "checkbox" => {
                let done = b.checked == Some(true);
                check(&mut *w, done);
                let st = if done { Style { strike: true, ..style(Face::Sans, BODY, FAINT) } } else { body.clone() };
                w.para(runs(&b.text, &st, links), x0 + 18.0, lh, None, false);
            }
            "task" => {
                let m: serde_json::Map<String, Value> = serde_json::from_str(&b.text).ok().and_then(|v: Value| v.as_object().cloned()).unwrap_or_default();
                let g = |k: &str| m.get(k).and_then(Value::as_str).unwrap_or("").to_string();
                let done = g("status") == "done";
                check(&mut *w, done);
                let title = Some(g("title")).filter(|t| !t.trim().is_empty()).unwrap_or_else(|| tr!("store-export-task-untitled"));
                let mut r = runs(&title, &if done { style(Face::Sans, BODY, FAINT) } else { body.clone() }, links);
                let mut meta = Vec::new();
                if !g("dueDate").is_empty() {
                    meta.push(tr!("store-export-task-due", date = g("dueDate")));
                }
                if !g("priority").is_empty() {
                    meta.push(tr!("store-export-task-priority", level = g("priority").as_str(), other = g("priority").as_str()));
                }
                if g("status") == "in_progress" {
                    meta.push(tr!("store-export-task-in-progress"));
                }
                if !meta.is_empty() {
                    r.push((format!("  {}", meta.join(" · ")), style(Face::Sans, BODY * 0.9, MUTED)));
                }
                w.para(r, x0 + 18.0, lh, None, false);
            }
            "quote" => {
                w.y -= 3.0;
                w.para(runs(&b.text, &style(Face::Sans, BODY, MUTED), links), x0, lh, None, true)
            }
            "callout" => {
                w.y -= 4.0;
                w.para(runs(&b.text, &body, links), x0, lh, Some(SOFT), false);
                w.y -= 2.0;
            }
            "divider" => {
                w.need(16.0);
                w.y -= 8.0;
                w.hline(x0, RIGHT, w.y, RULE, 0.7);
                w.y -= 8.0;
            }
            "code" => {
                w.y -= 4.0;
                let st = style(Face::Sans, BODY * 0.88, (50, 54, 46));
                w.para(vec![(b.text.clone(), st)], x0, BODY * 1.4, Some((243, 242, 236)), false);
                w.y -= 2.0;
            }
            "table" => {
                let rows = crate::table::parse(&b.text);
                let cols = rows.first().map(Vec::len).unwrap_or(1).max(1);
                let cw = (RIGHT - x0) / cols as f32;
                w.y -= 4.0;
                for (ri, r) in rows.iter().enumerate() {
                    let st = if ri == 0 { Style { bold: true, ..body.clone() } } else { body.clone() };
                    // Height of the row: the tallest cell.
                    let mut laid = Vec::new();
                    let mut nlines = 1;
                    for c in r {
                        let mut ws = w.words(runs(c, &st, links));
                        let ls = Writer::break_lines(&mut ws, cw - 10.0);
                        nlines = nlines.max(ls.len());
                        laid.push((ws, ls));
                    }
                    let rh = nlines as f32 * lh + 6.0;
                    w.need(rh);
                    if ri == 0 {
                        w.rect(x0, w.y - rh, RIGHT - x0, rh, SOFT);
                    }
                    w.hline(x0, RIGHT, w.y, RULE, 0.5);
                    for (ci, (ws, ls)) in laid.iter().enumerate() {
                        let cx = x0 + ci as f32 * cw + 5.0;
                        for (li, (a, bb)) in ls.iter().enumerate() {
                            let mut x = cx;
                            let base = w.y - 3.0 - li as f32 * lh - lh * 0.75;
                            for wd in &ws[*a..*bb] {
                                w.text_at(x, base, &if wd.space > 0.0 { format!("{} ", wd.text) } else { wd.text.clone() }, &wd.style);
                                x += wd.width + wd.space;
                            }
                        }
                    }
                    for ci in 0..=cols {
                        w.vline(x0 + ci as f32 * cw, w.y, w.y - rh, RULE, 0.5);
                    }
                    w.y -= rh;
                    w.hline(x0, RIGHT, w.y, RULE, 0.5);
                }
                w.y -= 4.0;
            }
            "canvas" => {
                let shown = crate::canvas::svg(&b.text, &Default::default(), &mut |a| links.image_bytes(a)).and_then(|svg| crate::canvas::png(&svg, 1800).ok()).is_some_and(|png| w.image(&png, x0));
                let st = style(Face::Italic, BODY * 0.9, MUTED);
                let _ = shown;
                w.para(vec![(crate::canvas::summary(&b.text), st)], x0, lh, None, false);
            }
            // Drawn at four pixels per point (sharp when printed); the source if it cannot be.
            k if crate::formula::is_drawn(k)
                && crate::formula::png(k, &b.text, BODY * 1.21, 4.0).is_some_and(|(png, pw, ph)| {
                    // Equations follow the body size; diagrams are drawn in CSS pixels (0.75 pt).
                    let f = if k == "equation" { 1.0 } else { 0.75 };
                    w.picture(&png, pw * f, ph * f, x0)
                }) => {}
            "image" => {
                let url = s(b, "url").to_string();
                let (addr, cap) = if !url.is_empty() && !(b.text.starts_with("http") || b.text.starts_with("attachments/")) { (url, b.text.clone()) } else { (b.text.trim().to_string(), String::new()) };
                let shown = !addr.starts_with("http") && links.image_bytes(&addr).is_some_and(|bytes| w.image(&bytes, x0));
                if !shown {
                    let mut st = style(Face::Sans, BODY, ACCENT);
                    if addr.starts_with("http") {
                        st.link = Some(addr.clone());
                    }
                    w.para(vec![(tr!("store-export-image-link", address = addr.as_str()), st)], x0, lh, None, false);
                }
                if !cap.trim().is_empty() {
                    w.para(vec![(cap, style(Face::Italic, BODY * 0.9, MUTED))], x0, lh, None, false);
                }
            }
            "file" | "audio" | "video" => {
                let url = s(b, "url").to_string();
                let name = if b.text.trim().is_empty() { url.rsplit('/').next().unwrap_or("archivo").to_string() } else { b.text.trim().to_string() };
                let mut st = style(Face::Sans, BODY, ACCENT);
                st.link = links.asset(&url).map(|p| crate::names::encode_path(&p));
                w.para(vec![(tr!("store-export-file", name = name.as_str()), st)], x0, lh, Some(SOFT), false);
            }
            "bookmark" | "embed" => {
                let url = s(b, "url").to_string();
                let title = if b.text.trim().is_empty() { url.clone() } else { b.text.trim().to_string() };
                let mut st = style(Face::Sans, BODY, ACCENT);
                if url.starts_with("http") {
                    st.link = Some(url.clone());
                }
                w.para(vec![(title, st), (format!("\n{url}"), style(Face::Sans, BODY * 0.85, FAINT))], x0, lh, Some(SOFT), false);
            }
            "drive" => {
                use crate::drive::{Node, size_label, tree};
                fn walk(w: &mut Writer, nodes: &[Node], depth: usize, x0: f32, lh: f32, links: &mut PageLinks) {
                    let x = x0 + 14.0 * depth as f32;
                    for n in nodes {
                        match n {
                            Node::Folder { name, children } => {
                                let mut st = style(Face::Sans, BODY, INK);
                                st.bold = true;
                                w.para(vec![(format!("{name}/"), st)], x, lh, None, false);
                                walk(w, children, depth + 1, x0, lh, links);
                            }
                            Node::File { name, url, size } => {
                                let mut st = style(Face::Sans, BODY, ACCENT);
                                st.link = if url.starts_with("http") { Some(url.clone()) } else { links.asset(url).map(|p| crate::names::encode_path(&p)) };
                                let mut runs = vec![(name.clone(), st)];
                                if let Some(s) = size {
                                    runs.push((format!("  ({})", size_label(*s)), style(Face::Sans, BODY * 0.85, FAINT)));
                                }
                                w.para(runs, x, lh, None, false);
                            }
                        }
                    }
                }
                let mut head = style(Face::Sans, BODY, INK);
                head.bold = true;
                w.y -= 4.0;
                w.para(vec![(tr!("store-export-drive-title"), head)], x0, lh, Some(SOFT), false);
                match tree(&b.text) {
                    Some(nodes) if nodes.is_empty() => w.para(vec![(tr!("store-export-empty"), style(Face::Italic, BODY, FAINT))], x0, lh, None, false),
                    Some(nodes) => walk(w, &nodes, 0, x0, lh, links),
                    None => w.para(vec![(tr!("store-export-drive-unreadable"), style(Face::Italic, BODY, FAINT))], x0, lh, None, false),
                }
            }
            "column_list" | "template_button" => composite_pdf(w, b, links, x0),
            "kanban" => w.para(vec![(tr!("store-export-kanban-note"), style(Face::Italic, BODY, FAINT))], x0, lh, None, false),
            "meeting_note" => {
                let mut st = style(Face::Serif, 13.0, INK);
                st.bold = true;
                let t = s(b, "meetingNoteTitle");
                w.y -= 6.0;
                w.para(vec![(if t.is_empty() { tr!("store-export-meeting") } else { tr!("store-export-meeting-titled", title = t) }, st)], x0, 18.0, None, false);
                if let Some(n) = b.extra.get("meetingNoteSummary").and_then(|v| v.get("narrative")).and_then(Value::as_str).filter(|n| !n.trim().is_empty()) {
                    w.para(vec![(n.to_string(), body.clone())], x0, lh, None, false);
                }
                for line in b.text.lines().filter(|l| !l.trim().is_empty()) {
                    let r = match line.split_once(": ") {
                        Some((who, said)) if who.len() <= 60 => vec![(format!("{who}: "), Style { bold: true, ..body.clone() }), (said.to_string(), body.clone())],
                        _ => vec![(line.to_string(), body.clone())],
                    };
                    w.y -= 2.0;
                    w.para(r, x0, lh, None, false);
                }
            }
            "toc" | "breadcrumb" => {}
            _ if !b.text.trim().is_empty() => w.para(vec![(b.text.clone(), style(Face::Sans, BODY * 0.88, (50, 54, 46)))], x0, BODY * 1.4, Some((243, 242, 236)), false),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_take_their_colour() {
        let base = Style { face: Face::Sans, size: 10., bold: false, color: INK, link: None, strike: false, code: false, mark: None };
        let r = parse_inline("a ~={red}b=~ =={purple}c==").into_iter().map(|s| (s.text, marked(&s.marks, &base))).collect::<Vec<_>>();
        assert_eq!(r.iter().map(|(t, s)| (t.as_str(), s.color, s.mark)).collect::<Vec<_>>(), [
            ("a ", INK, None), ("b", folio_core::Ink::Red.rgb(), None), (" ", INK, None), ("c", INK, Some(folio_core::Highlight::Purple)),
        ]);
    }

    #[test]
    fn measures_spaces_and_letters() {
        let fonts = Fonts::load().unwrap();
        let mut doc = PdfDocument::new("t");
        let ids = [FontId::new(), FontId::new(), FontId::new()];
        let w = Writer { fonts: &fonts, ids, pages: Vec::new(), ops: Vec::new(), y: TOP, doc: &mut doc, missing: 0, anchors: HashMap::new(), jumps: Vec::new() };
        for face in [Face::Sans, Face::Italic, Face::Serif] {
            let sp = w.glyph_w(face, ' ', 10.0).unwrap();
            let m = w.glyph_w(face, 'm', 10.0).unwrap();
            assert!((2.0..4.0).contains(&sp) && (6.0..11.0).contains(&m), "space {sp} m {m}");
        }
    }
}
