//! Markdown-inline "live preview": a source-preserving twin of
//! `folio_core::parse_inline`.
//!
//! The core parser returns the display text with the markers removed, which is
//! what read-only rendering needs. While a block is edited we want the markers
//! to stay visible (dimmed) so cursor offsets keep mapping 1:1 to the stored
//! string, so this module re-implements the same grammar but reports, for the
//! *source* string, which byte ranges are markers and which carry formatting.
//! A differential test against `parse_inline` keeps the two in step.
//!
//! Also here: toggling markers around a selection (Ctrl+B ...), repairing
//! markers when a block is split in the middle of a formatted run, and the
//! display-offset to source-offset mapping used for click hit-testing.

use std::ops::Range;

use folio_core::{Highlight, Marks};

const MAX_DEPTH: usize = 32;

/// A run of the source string with uniform styling.
#[derive(Debug, Clone, PartialEq)]
pub struct Seg {
    pub range: Range<usize>,
    pub marks: Marks,
    pub link: bool,
    /// A Markdown marker (`**`, `` ` ``, `](url)`, ...): shown dimmed.
    pub marker: bool,
    /// The label of a page mention drawn folded (set by `fold::Fold`, never by `parse`).
    pub chip: bool,
    /// An inline formula `\( … \)` (the whole source is one segment, with `marks.math`): how the
    /// editor shows it. `parse` says `Code`; the editor's display decides the rest.
    pub math: Math,
}

/// How a formula's segment is drawn in the block being edited.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Math {
    /// Not a formula.
    #[default]
    No,
    /// Its source, as text (the caret is in it): with this opacity (255 = opaque), which rises
    /// while the source fades in.
    Code(u8),
    /// Its source, dimmed: the drawing is on its way.
    Pending,
    /// Its source with a wavy red line: it does not draw (the message is in a tooltip).
    Error,
    /// Invisible placeholder text the width of the drawing, which is painted over it.
    Drawn,
}

/// A link `[text](url)` or page mention `[@Title](folio://open/id)` of the source, with the two
/// marker ranges that fold away (the editor draws just the label while the caret is elsewhere).
#[derive(Debug, Clone, PartialEq)]
pub struct LinkSpan {
    /// The whole link, `[` to `)`.
    pub full: Range<usize>,
    /// `[` (or `[](` for an empty label, whose address is then the label).
    pub open: Range<usize>,
    /// `](url)` (or `)`).
    pub close: Range<usize>,
    /// The address as written.
    pub url: Range<usize>,
    /// The address is `folio://open/<id>`.
    pub mention: bool,
}

/// A paired construct (emphasis, strike, underline, code) with its markers.
#[derive(Debug, Clone, PartialEq)]
pub struct Construct {
    pub open: Range<usize>,
    pub close: Range<usize>,
}

#[derive(Debug, Clone, Default)]
pub struct Parsed {
    /// Contiguous, in order, covering the whole source.
    pub segs: Vec<Seg>,
    pub constructs: Vec<Construct>,
    /// Links and mentions with an address, in source order, none spanning a line break.
    pub links: Vec<LinkSpan>,
    /// Inline formulas `\( … \)`, whole (delimiters included), in source order, one line each.
    pub maths: Vec<Range<usize>>,
    /// Highlights (`==…==`, `=={green}…==`) with their colour; also in `constructs`.
    pub highlights: Vec<(Construct, Highlight)>,
}

struct Parser<'a> {
    chars: Vec<char>,
    /// `offs[i]` = byte offset of char `i`; `offs[len]` = text length.
    offs: Vec<usize>,
    segs: Vec<Seg>,
    constructs: Vec<Construct>,
    links: Vec<LinkSpan>,
    maths: Vec<Range<usize>>,
    highlights: Vec<(Construct, Highlight)>,
    _text: &'a str,
}

pub fn parse(text: &str) -> Parsed {
    let chars: Vec<char> = text.chars().collect();
    let mut offs = Vec::with_capacity(chars.len() + 1);
    let mut o = 0;
    for c in &chars {
        offs.push(o);
        o += c.len_utf8();
    }
    offs.push(o);
    let n = chars.len();
    let mut p = Parser {
        chars,
        offs,
        segs: Vec::new(),
        constructs: Vec::new(),
        links: Vec::new(),
        maths: Vec::new(),
        highlights: Vec::new(),
        _text: text,
    };
    p.range(0, n, Marks::default(), false, 0);
    let mut segs = Vec::with_capacity(p.segs.len());
    for s in p.segs {
        if s.range.is_empty() {
            continue;
        }
        if let Some(last) = segs.last_mut() {
            let last: &mut Seg = last;
            if last.marks == s.marks && last.link == s.link && last.marker == s.marker && !s.marks.math {
                last.range.end = s.range.end;
                continue;
            }
        }
        segs.push(s);
    }
    Parsed {
        segs,
        constructs: p.constructs,
        links: p.links,
        maths: p.maths,
        highlights: p.highlights,
    }
}

fn is_punct(c: char) -> bool {
    c.is_ascii_punctuation()
}

fn run_len(chars: &[char], i: usize, end: usize, c: char) -> usize {
    let mut j = i;
    while j < end && chars[j] == c {
        j += 1;
    }
    j - i
}

fn find_code_close(chars: &[char], start: usize, n: usize, end: usize) -> Option<(usize, usize)> {
    let mut j = start + n;
    while j < end {
        if chars[j] == '`' {
            let r = run_len(chars, j, end, '`');
            if r == n {
                return Some((j, j + r));
            }
            j += r;
        } else {
            j += 1;
        }
    }
    None
}

/// For `\(` at `i`: the index just past the closing `\)` of an inline formula (on one line, not
/// blank; `\\` inside is a pair). Same rule as the core parser's.
pub(crate) fn find_math_close(chars: &[char], i: usize, end: usize) -> Option<usize> {
    if i + 1 >= end || chars[i] != '\\' || chars[i + 1] != '(' {
        return None;
    }
    let mut j = i + 2;
    while j + 1 < end {
        match chars[j] {
            // A code span binds tighter: `\(a` b\)` is no formula.
            '\n' | '`' => return None,
            '\\' if chars[j + 1] == ')' => {
                return chars[i + 2..j].iter().any(|c| !c.is_whitespace()).then_some(j + 2);
            }
            '\\' => j += 2,
            _ => j += 1,
        }
    }
    None
}

fn skip_special(chars: &[char], i: usize, end: usize) -> Option<usize> {
    match chars[i] {
        '\\' if find_math_close(chars, i, end).is_some() => find_math_close(chars, i, end),
        '\\' if i + 1 < end && is_punct(chars[i + 1]) => Some(i + 2),
        '`' => {
            let n = run_len(chars, i, end, '`');
            match find_code_close(chars, i, n, end) {
                Some((_, after)) => Some(after),
                None => Some(i + n),
            }
        }
        _ => None,
    }
}

fn matches_ci(chars: &[char], i: usize, end: usize, pat: &str) -> bool {
    let mut k = i;
    for p in pat.chars() {
        if k >= end || chars[k].to_ascii_lowercase() != p {
            return false;
        }
        k += 1;
    }
    true
}

fn find_emph_close(chars: &[char], from: usize, end: usize, m: char, n: usize) -> Option<usize> {
    let mut j = from;
    while j < end {
        if let Some(next) = skip_special(chars, j, end) {
            j = next;
            continue;
        }
        if chars[j] == m {
            let r = run_len(chars, j, end, m);
            let after = j + r;
            let usable = j > from
                && !chars[j - 1].is_whitespace()
                && (m != '_' || after >= end || !chars[after].is_alphanumeric());
            if usable {
                match n {
                    1 if r == 1 => return Some(j),
                    1 if r >= 3 => return Some(after - 1),
                    2 if r >= 2 => return Some(after - 2),
                    3 if r >= 3 => return Some(after - 3),
                    _ => {}
                }
            }
            j = after;
            continue;
        }
        j += 1;
    }
    None
}

fn find_pair_close(chars: &[char], from: usize, end: usize, c: char) -> Option<usize> {
    let mut j = from;
    while j < end {
        if let Some(next) = skip_special(chars, j, end) {
            j = next;
            continue;
        }
        if chars[j] == c
            && j + 1 < end
            && chars[j + 1] == c
            && j > from
            && !chars[j - 1].is_whitespace()
        {
            return Some(j);
        }
        j += 1;
    }
    None
}

fn find_u_close(chars: &[char], from: usize, end: usize) -> Option<usize> {
    let mut j = from;
    while j < end {
        if let Some(next) = skip_special(chars, j, end) {
            j = next;
            continue;
        }
        if chars[j] == '<' && matches_ci(chars, j, end, "</u>") {
            return Some(j);
        }
        j += 1;
    }
    None
}

/// For `[` at `i`: (label_end, url_start, url_end, after).
fn find_link(chars: &[char], i: usize, end: usize) -> Option<(usize, usize, usize, usize)> {
    let mut depth = 0usize;
    let mut j = i + 1;
    let mut close = None;
    while j < end {
        if let Some(next) = skip_special(chars, j, end) {
            j = next;
            continue;
        }
        match chars[j] {
            '[' => depth += 1,
            ']' => {
                if depth == 0 {
                    close = Some(j);
                    break;
                }
                depth -= 1;
            }
            _ => {}
        }
        j += 1;
    }
    let close = close?;
    if close + 1 >= end || chars[close + 1] != '(' {
        return None;
    }
    let us = close + 2;
    let mut pd = 0usize;
    let mut k = us;
    while k < end {
        match chars[k] {
            '\\' if k + 1 < end && is_punct(chars[k + 1]) => {
                k += 2;
                continue;
            }
            '(' => pd += 1,
            ')' => {
                if pd == 0 {
                    return Some((close, us, k, k + 1));
                }
                pd -= 1;
            }
            _ => {}
        }
        k += 1;
    }
    None
}

/// Same normalisation as the core parser; only its emptiness matters here
/// (a link with an empty target is plain text).
fn clean_url(raw: &[char]) -> String {
    let s: String = raw.iter().collect();
    let mut s = s.trim().to_string();
    if s.starts_with('<') {
        if let Some(p) = s.find('>') {
            s = s[1..p].to_string();
        }
    } else if let Some(p) = s.find(char::is_whitespace) {
        let rest = s[p..].trim_start();
        if rest.starts_with(['"', '\'', '(']) {
            s.truncate(p);
        }
    }
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\\'
            && let Some(&n) = it.peek()
            && is_punct(n)
        {
            out.push(n);
            it.next();
            continue;
        }
        out.push(c);
    }
    out
}

impl Parser<'_> {
    /// Emit chars `a..b` (char indices).
    fn emit(&mut self, a: usize, b: usize, marks: Marks, link: bool, marker: bool) {
        if a < b {
            self.segs.push(Seg {
                range: self.offs[a]..self.offs[b],
                marks,
                link,
                marker,
                chip: false,
                math: Math::No,
            });
        }
    }

    fn construct(&mut self, open: (usize, usize), close: (usize, usize)) {
        self.constructs.push(Construct {
            open: self.offs[open.0]..self.offs[open.1],
            close: self.offs[close.0]..self.offs[close.1],
        });
    }

    fn range(&mut self, start: usize, end: usize, marks: Marks, link: bool, depth: usize) {
        if depth > MAX_DEPTH {
            self.emit(start, end, marks, link, false);
            return;
        }
        let mut lit = start;
        let mut i = start;
        while i < end {
            let c = self.chars[i];
            match c {
                '\\' if find_math_close(&self.chars, i, end).is_some() => {
                    let after = find_math_close(&self.chars, i, end).unwrap_or(i + 2);
                    self.emit(lit, i, marks, link, false);
                    let mut m = marks;
                    m.math = true;
                    let range = self.offs[i]..self.offs[after];
                    self.maths.push(range.clone());
                    self.segs.push(Seg { range, marks: m, link, marker: false, chip: false, math: Math::Code(255) });
                    i = after;
                    lit = i;
                }
                '\\' if i + 1 < end && is_punct(self.chars[i + 1]) => {
                    self.emit(lit, i, marks, link, false);
                    self.emit(i, i + 1, marks, link, true);
                    self.emit(i + 1, i + 2, marks, link, false);
                    i += 2;
                    lit = i;
                }
                '`' => {
                    let n = run_len(&self.chars, i, end, '`');
                    if let Some((ce, after)) = find_code_close(&self.chars, i, n, end) {
                        self.emit(lit, i, marks, link, false);
                        let content: String = self.chars[i + n..ce].iter().collect();
                        let pad = content.len() > 2
                            && content.starts_with(' ')
                            && content.ends_with(' ')
                            && content.chars().any(|c| c != ' ');
                        let mut m = marks;
                        m.code = true;
                        self.emit(i, i + n, marks, link, true);
                        if pad {
                            self.emit(i + n, i + n + 1, marks, link, true);
                            self.emit(i + n + 1, ce - 1, m, link, false);
                            self.emit(ce - 1, ce, marks, link, true);
                        } else {
                            self.emit(i + n, ce, m, link, false);
                        }
                        self.emit(ce, after, marks, link, true);
                        self.construct((i, i + n), (ce, after));
                        i = after;
                        lit = i;
                    } else {
                        i += n;
                    }
                }
                '*' | '_' => {
                    let k = run_len(&self.chars, i, end, c);
                    let prev_ok = c != '_' || i == 0 || !self.chars[i - 1].is_alphanumeric();
                    let mut done = false;
                    if prev_ok {
                        for n in [3usize, 2, 1] {
                            if n > k {
                                continue;
                            }
                            let inner_start = i + n;
                            if inner_start >= end || self.chars[inner_start].is_whitespace() {
                                continue;
                            }
                            if let Some(cs) = find_emph_close(&self.chars, inner_start, end, c, n) {
                                self.emit(lit, i, marks, link, false);
                                let mut m = marks;
                                if n >= 2 {
                                    m.bold = true;
                                }
                                if n != 2 {
                                    m.italic = true;
                                }
                                self.emit(i, inner_start, marks, link, true);
                                self.range(inner_start, cs, m, link, depth + 1);
                                self.emit(cs, cs + n, marks, link, true);
                                self.construct((i, inner_start), (cs, cs + n));
                                i = cs + n;
                                lit = i;
                                done = true;
                                break;
                            }
                        }
                    }
                    if !done {
                        i += 1;
                    }
                }
                '~' if i + 2 < end
                    && self.chars[i + 1] == '~'
                    && !self.chars[i + 2].is_whitespace() =>
                {
                    if let Some(cs) = find_pair_close(&self.chars, i + 2, end, '~') {
                        self.emit(lit, i, marks, link, false);
                        let mut m = marks;
                        m.strike = true;
                        self.emit(i, i + 2, marks, link, true);
                        self.range(i + 2, cs, m, link, depth + 1);
                        self.emit(cs, cs + 2, marks, link, true);
                        self.construct((i, i + 2), (cs, cs + 2));
                        i = cs + 2;
                        lit = i;
                    } else {
                        i += 1;
                    }
                }
                '=' if i + 2 < end
                    && self.chars[i + 1] == '='
                    && folio_core::highlight_open(&self.chars, i, end).is_some() =>
                {
                    let (inner, colour) = folio_core::highlight_open(&self.chars, i, end).unwrap_or((i + 2, Highlight::Yellow));
                    if let Some(cs) = find_pair_close(&self.chars, inner, end, '=') {
                        self.emit(lit, i, marks, link, false);
                        let mut m = marks;
                        m.highlight = Some(colour);
                        self.emit(i, inner, marks, link, true);
                        self.range(inner, cs, m, link, depth + 1);
                        self.emit(cs, cs + 2, marks, link, true);
                        self.construct((i, inner), (cs, cs + 2));
                        let c = Construct { open: self.offs[i]..self.offs[inner], close: self.offs[cs]..self.offs[cs + 2] };
                        self.highlights.push((c, colour));
                        i = cs + 2;
                        lit = i;
                    } else {
                        i += 1;
                    }
                }
                '<' if matches_ci(&self.chars, i, end, "<u>") => {
                    if let Some(cs) =
                        find_u_close(&self.chars, i + 3, end).filter(|&cs| cs > i + 3)
                    {
                        self.emit(lit, i, marks, link, false);
                        let mut m = marks;
                        m.underline = true;
                        self.emit(i, i + 3, marks, link, true);
                        self.range(i + 3, cs, m, link, depth + 1);
                        self.emit(cs, cs + 4, marks, link, true);
                        self.construct((i, i + 3), (cs, cs + 4));
                        i = cs + 4;
                        lit = i;
                    } else {
                        i += 1;
                    }
                }
                '[' if !link => {
                    if let Some((le, us, ue, after)) = find_link(&self.chars, i, end) {
                        self.emit(lit, i, marks, link, false);
                        let target = clean_url(&self.chars[us..ue]);
                        let has_target = !target.is_empty();
                        if has_target && !self.chars[i..after].contains(&'\n') {
                            let (open_end, close_start) = if le == i + 1 { (us, ue) } else { (i + 1, le) };
                            self.links.push(LinkSpan {
                                full: self.offs[i]..self.offs[after],
                                open: self.offs[i]..self.offs[open_end],
                                close: self.offs[close_start]..self.offs[after],
                                url: self.offs[us]..self.offs[ue],
                                mention: crate::mention::page_id_of(&target).is_some(),
                            });
                        }
                        if le == i + 1 {
                            // `[](url)`: the url itself is the visible label.
                            self.emit(i, us, marks, false, true);
                            self.emit(us, ue, marks, has_target, !has_target);
                            self.emit(ue, after, marks, false, true);
                        } else {
                            self.emit(i, i + 1, marks, false, true);
                            self.range(i + 1, le, marks, has_target, depth + 1);
                            self.emit(le, after, marks, false, true);
                        }
                        i = after;
                        lit = i;
                    } else {
                        i += 1;
                    }
                }
                _ => i += 1,
            }
        }
        self.emit(lit, end, marks, link, false);
    }
}

/// The address of a link as the stored text writes it (`<..>` and titles removed, escapes undone).
pub fn link_target(raw: &str) -> String {
    clean_url(&raw.chars().collect::<Vec<_>>())
}

/// Source offset for a *display* offset (marker-free text), used to turn a
/// click in the read-only rendering into a cursor position in the source.
pub fn display_to_source(parsed: &Parsed, source: &str, display_offset: usize) -> usize {
    let mut cum = 0usize;
    for s in parsed.segs.iter().filter(|s| !s.marker) {
        let len = s.range.len();
        if display_offset < cum + len {
            let o = s.range.start + (display_offset - cum);
            return crate::text::clamp_char(source, o);
        }
        cum += len;
    }
    source.len()
}

// ---------------------------------------------------------------------------
// Toggling markers (Ctrl+B / Ctrl+I / Ctrl+E / Ctrl+Shift+S)
// ---------------------------------------------------------------------------

/// Number of `ch` directly before `at`, and directly after `at`.
fn run_before(text: &str, at: usize, ch: char) -> usize {
    text[..at].chars().rev().take_while(|&c| c == ch).count()
}

fn run_after(text: &str, at: usize, ch: char) -> usize {
    text[at..].chars().take_while(|&c| c == ch).count()
}

/// Does a run of `r` marker chars (min of both sides) contain this marker?
fn run_has_marker(marker: &str, r: usize) -> bool {
    match marker {
        "*" => r == 1 || r >= 3,
        "**" => r >= 2,
        m => r >= m.chars().count(),
    }
}

/// Selection trimmed of surrounding whitespace.
fn trim_range(text: &str, sel: &Range<usize>) -> Range<usize> {
    let s = &text[sel.clone()];
    let lead = s.len() - s.trim_start().len();
    let trail = s.len() - s.trim_end().len();
    if lead + trail >= s.len() {
        return sel.clone();
    }
    sel.start + lead..sel.end - trail
}

/// Toggle `marker` (e.g. `**`) around the selection. An empty selection
/// inserts an empty pair with the cursor between the markers (or removes an
/// empty pair the cursor is in). Returns the new text and selection.
pub fn toggle_marker(text: &str, sel: Range<usize>, marker: &str) -> (String, Range<usize>) {
    let sel = crate::text::clamp_char(text, sel.start.min(sel.end))
        ..crate::text::clamp_char(text, sel.start.max(sel.end));
    let m = marker.len();
    let ch = marker.chars().next().unwrap_or('*');

    if sel.is_empty() {
        let c = sel.start;
        let l = run_before(text, c, ch);
        let r = run_after(text, c, ch);
        if l.min(r) > 0 && run_has_marker(marker, l.min(r)) {
            // Inside an empty pair: remove it.
            let mut out = String::with_capacity(text.len());
            out.push_str(&text[..c - m]);
            out.push_str(&text[c + m..]);
            return (out, c - m..c - m);
        }
        let mut out = String::with_capacity(text.len() + 2 * m);
        out.push_str(&text[..c]);
        out.push_str(marker);
        out.push_str(marker);
        out.push_str(&text[c..]);
        return (out, c + m..c + m);
    }

    let inner = trim_range(text, &sel);

    // Markers just outside the selection: unwrap.
    let l = run_before(text, inner.start, ch);
    let r = run_after(text, inner.end, ch);
    if l.min(r) > 0 && run_has_marker(marker, l.min(r)) {
        let mut out = String::with_capacity(text.len());
        out.push_str(&text[..inner.start - m]);
        out.push_str(&text[inner.start..inner.end]);
        out.push_str(&text[inner.end + m..]);
        return (out, inner.start - m..inner.end - m);
    }

    // Selection includes its markers (e.g. selected `**word**`): unwrap.
    let body = &text[inner.clone()];
    let lead = body.chars().take_while(|&c| c == ch).count();
    let trail = body.chars().rev().take_while(|&c| c == ch).count();
    if lead + trail < body.chars().count()
        && lead.min(trail) > 0
        && run_has_marker(marker, lead.min(trail))
    {
        let mut out = String::with_capacity(text.len());
        out.push_str(&text[..inner.start]);
        out.push_str(&text[inner.start + m..inner.end - m]);
        out.push_str(&text[inner.end..]);
        return (out, inner.start..inner.end - 2 * m);
    }

    // Wrap.
    let mut out = String::with_capacity(text.len() + 2 * m);
    out.push_str(&text[..inner.start]);
    out.push_str(marker);
    out.push_str(&text[inner.start..inner.end]);
    out.push_str(marker);
    out.push_str(&text[inner.end..]);
    (out, inner.start + m..inner.end + m)
}

/// The ∑ button and the `/` command: wrap the selection in `\( … \)` (the caret goes after it, so
/// the formula is drawn at once), or with an empty selection insert `\(\)` with the caret inside.
/// Inside a formula (caret or selection) it is unwrapped instead, its source selected.
pub fn toggle_math(text: &str, sel: Range<usize>) -> (String, Range<usize>) {
    let sel = crate::text::clamp_char(text, sel.start.min(sel.end))..crate::text::clamp_char(text, sel.start.max(sel.end));
    let parsed = parse(text);
    let inside = |m: &&Range<usize>| {
        if sel.is_empty() { m.start < sel.start && sel.start < m.end } else { m.start <= sel.start && sel.end <= m.end }
    };
    if let Some(m) = parsed.maths.iter().find(inside) {
        let inner = m.start + 2..m.end - 2;
        let out = format!("{}{}{}", &text[..m.start], &text[inner.clone()], &text[m.end..]);
        return (out, m.start..m.start + inner.len());
    }
    if sel.is_empty() {
        let c = sel.start;
        if text[..c].ends_with("\\(") && text[c..].starts_with("\\)") {
            let out = format!("{}{}", &text[..c - 2], &text[c + 2..]);
            return (out, c - 2..c - 2);
        }
        let out = format!("{}\\(\\){}", &text[..c], &text[c..]);
        return (out, c + 2..c + 2);
    }
    let inner = trim_range(text, &sel);
    let out = format!("{}\\({}\\){}", &text[..inner.start], &text[inner.clone()], &text[inner.end..]);
    let after = inner.end + 4;
    (out, after..after)
}

/// What the «Resaltar» button (and Ctrl+Shift+H) and its colour menu do to the selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HighlightOp {
    /// The button: highlight in this colour, or take the highlight away if there is one.
    Toggle(Highlight),
    /// A colour of the menu: highlight in it, or recolour the highlight the selection is in.
    Set(Highlight),
    /// «Quitar resaltado».
    Remove,
}

/// Apply `op` to the selection. The highlight it touches (the caret inside, or any overlap) is taken
/// whole: recoloured or removed, never split. Returns the new text and selection.
pub fn highlight(text: &str, sel: Range<usize>, op: HighlightOp) -> (String, Range<usize>) {
    let sel = crate::text::clamp_char(text, sel.start.min(sel.end))..crate::text::clamp_char(text, sel.start.max(sel.end));
    let inner = if sel.is_empty() { sel.clone() } else { trim_range(text, &sel) };
    let parsed = parse(text);
    let hit = parsed.highlights.iter().find(|(c, _)| {
        if inner.is_empty() { c.open.end <= inner.start && inner.start <= c.close.start } else { inner.start < c.close.end && c.open.start < inner.end }
    });
    // Moves an offset of the old text past an edit that replaced `at` by `new_len` bytes.
    let shift = |o: usize, at: &Range<usize>, new_len: usize| -> usize {
        if o >= at.end { o - at.len() + new_len } else if o > at.start { at.start + new_len.min(o - at.start) } else { o }
    };
    match (hit, op) {
        (Some((c, _)), HighlightOp::Remove | HighlightOp::Toggle(_)) => {
            let out = format!("{}{}{}", &text[..c.open.start], &text[c.open.end..c.close.start], &text[c.close.end..]);
            if sel.is_empty() {
                let o = shift(sel.start.min(c.close.start), &c.open, 0);
                return (out, o..o);
            }
            let start = c.open.start;
            (out, start..start + (c.close.start - c.open.end))
        }
        (Some((c, old)), HighlightOp::Set(new)) => {
            if *old == new {
                return (text.to_string(), sel);
            }
            let opener = new.opener();
            let out = format!("{}{}{}", &text[..c.open.start], opener, &text[c.open.end..]);
            (out, shift(sel.start, &c.open, opener.len())..shift(sel.end, &c.open, opener.len()))
        }
        (None, HighlightOp::Remove) => (text.to_string(), sel),
        (None, HighlightOp::Toggle(h) | HighlightOp::Set(h)) => {
            let opener = h.opener();
            if inner.is_empty() {
                let c = inner.start;
                // The caret in an empty pair the button just made: take it away again.
                if matches!(op, HighlightOp::Toggle(_)) && text[..c].ends_with(opener.as_str()) && text[c..].starts_with("==") {
                    let out = format!("{}{}", &text[..c - opener.len()], &text[c + 2..]);
                    return (out, c - opener.len()..c - opener.len());
                }
                let out = format!("{}{opener}=={}", &text[..c], &text[c..]);
                return (out, c + opener.len()..c + opener.len());
            }
            let out = format!("{}{opener}{}=={}", &text[..inner.start], &text[inner.clone()], &text[inner.end..]);
            (out, inner.start + opener.len()..inner.end + opener.len())
        }
    }
}

/// The colour of the highlight the selection is in, if any (the menu marks it).
pub fn highlight_at(text: &str, sel: Range<usize>) -> Option<Highlight> {
    let parsed = parse(text);
    parsed.highlights.iter().find(|(c, _)| c.open.start <= sel.start && sel.end <= c.close.end).map(|(_, h)| *h)
}

// ---------------------------------------------------------------------------
// Splitting inside a formatted run
// ---------------------------------------------------------------------------

/// Split `text` at `at`. If the split falls inside a bold/italic/strike/
/// underline/code run, the run is closed on the left and reopened on the
/// right so both halves keep their formatting. Whitespace next to the split
/// stays outside the markers (a marker followed by a space would not parse).
pub fn split_text(text: &str, at: usize) -> (String, String) {
    let at = crate::text::clamp_char(text, at);
    let l_end = text[..at].trim_end().len();
    let r_start = at + (text[at..].len() - text[at..].trim_start().len());
    let parsed = parse(text);
    // Enclosing constructs, outermost first (smaller open start = outer).
    let mut enclosing: Vec<&Construct> = parsed
        .constructs
        .iter()
        .filter(|c| c.open.end < l_end && r_start < c.close.start)
        .collect();
    enclosing.sort_by_key(|c| c.open.start);
    let mut left = String::from(&text[..l_end]);
    for c in enclosing.iter().rev() {
        left.push_str(&text[c.close.clone()]);
    }
    left.push_str(&text[l_end..at]);
    let mut right = String::from(&text[at..r_start]);
    for c in &enclosing {
        right.push_str(&text[c.open.clone()]);
    }
    right.push_str(&text[r_start..]);
    (left, right)
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_core::parse_inline;

    /// What the core parser says, as (text, marks, link) with adjacent equal
    /// runs merged.
    fn core_view(text: &str) -> Vec<(String, Marks, bool)> {
        parse_inline(text)
            .into_iter()
            .map(|s| (s.text, s.marks, s.link.is_some()))
            .collect()
    }

    fn my_view(text: &str) -> Vec<(String, Marks, bool)> {
        let p = parse(text);
        let mut out: Vec<(String, Marks, bool)> = Vec::new();
        for s in p.segs.iter().filter(|s| !s.marker) {
            let t = &text[s.range.clone()];
            if let Some(last) = out.last_mut()
                && last.1 == s.marks
                && last.2 == s.link
                && !s.marks.math
            {
                last.0.push_str(t);
                continue;
            }
            out.push((t.to_string(), s.marks, s.link));
        }
        out
    }

    fn assert_cover(text: &str) {
        let p = parse(text);
        let mut pos = 0;
        for s in &p.segs {
            assert_eq!(s.range.start, pos, "gap in {text:?}");
            assert!(text.is_char_boundary(s.range.start) && text.is_char_boundary(s.range.end));
            assert!(!s.range.is_empty());
            pos = s.range.end;
        }
        assert_eq!(pos, text.len(), "short cover of {text:?}");
        for c in &p.constructs {
            assert!(c.open.end <= c.close.start);
            assert!(text.is_char_boundary(c.open.start) && text.is_char_boundary(c.close.end));
        }
    }

    const SAMPLES: &[&str] = &[
        "",
        "plain text",
        "**bold** and *italic* and ***both***",
        "a `code` b ``co`de`` c ` pad `",
        "~~strike~~ <u>under</u> <U>X</U>",
        "==mark== a == b ==**x**== `==c==` ==u =={green}g== =={zz}y== =={x y}n== =={pink} s==",
        "[label](https://example.com) and [](https://x.y)",
        "**bold *nested* text** end",
        "unbalanced ** and * and ~~ and ` and [x](",
        r"escaped \*star\* and \`tick\` and \\",
        "_under_ snake_case_word _x_y",
        "**日本語** é😀 *e\u{301}*",
        "[**bold link**](u) [a [b] c](u)",
        "line one\n**line** two\n",
        "* a *b* c",
        "a*b*c **",
        r"a \(x^2\) b \(y\)\(z\) c",
        r"**b \(a*b*c\) d** [l \(]\) y](u) `\(c\)` \\(e\)",
        r"\(unclosed and \( \) and \(a\\) and \(ok \\ x\)",
        "\\(across\nlines\\)",
    ];

    #[test]
    fn matches_core_parser() {
        for t in SAMPLES {
            assert_cover(t);
            assert_eq!(my_view(t), core_view(t), "input {t:?}");
        }
    }

    #[test]
    fn matches_core_on_random_inputs() {
        let alphabet: Vec<char> = "ab *_~={g}`[]()<u>/\\\\((\n😀é日".chars().collect();
        let mut state = 0x1234_5678_9abc_def0u64;
        for _ in 0..4000 {
            let mut s = String::new();
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let len = (state >> 58) as usize;
            for _ in 0..len {
                state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                s.push(alphabet[(state >> 40) as usize % alphabet.len()]);
            }
            assert_cover(&s);
            if !s.contains("[](") {
                // (the core parser normalises `<url>` / titles in empty-label links)
                assert_eq!(my_view(&s), core_view(&s), "input {s:?}");
            }
        }
    }

    #[test]
    fn markers_are_flagged() {
        let p = parse("a **b** c");
        let markers: Vec<_> = p
            .segs
            .iter()
            .filter(|s| s.marker)
            .map(|s| s.range.clone())
            .collect();
        assert_eq!(markers, vec![2..4, 5..7]);
        assert!(p.segs.iter().any(|s| s.marks.bold && !s.marker));
    }

    #[test]
    fn display_offsets_map_to_source() {
        let src = "a **bc** d";
        let p = parse(src);
        // display "a bc d"
        assert_eq!(display_to_source(&p, src, 0), 0);
        assert_eq!(display_to_source(&p, src, 2), 4); // before 'b'
        assert_eq!(display_to_source(&p, src, 3), 5);
        assert_eq!(display_to_source(&p, src, 4), 8); // the space after the marker
        assert_eq!(display_to_source(&p, src, 99), src.len());
        assert_eq!(display_to_source(&parse(""), "", 0), 0);
    }

    #[test]
    fn toggle_wraps_and_unwraps() {
        let (t, s) = toggle_marker("say hello now", 4..9, "**");
        assert_eq!(t, "say **hello** now");
        assert_eq!(&t[s.clone()], "hello");
        let (t2, s2) = toggle_marker(&t, s, "**");
        assert_eq!(t2, "say hello now");
        assert_eq!(&t2[s2], "hello");
    }

    #[test]
    fn highlight_colours() {
        use HighlightOp::*;
        let (t, s) = highlight("di hola ya", 3..7, Toggle(Highlight::Yellow));
        assert_eq!(t, "di ==hola== ya");
        assert_eq!(&t[s.clone()], "hola");
        assert!(parse(&t).segs.iter().any(|g| g.marks.highlight == Some(Highlight::Yellow) && &t[g.range.clone()] == "hola"));
        // Recolour (also from a part of it), then back to yellow, then remove.
        let (t2, s2) = highlight(&t, 6..7, Set(Highlight::Green));
        assert_eq!(t2, "di =={green}hola== ya");
        assert_eq!(&t2[s2], "o");
        let p = parse(&t2);
        assert!(p.segs.iter().any(|g| g.marks.highlight == Some(Highlight::Green) && &t2[g.range.clone()] == "hola"));
        assert!(p.segs.iter().any(|g| g.marker && &t2[g.range.clone()] == "=={green}"));
        let (t3, _) = highlight(&t2, 12..14, Set(Highlight::Yellow));
        assert_eq!(t3, "di ==hola== ya");
        let (t4, s4) = highlight(&t2, 12..16, Remove);
        assert_eq!(t4, "di hola ya");
        assert_eq!(&t4[s4], "hola");
        // The button on a highlight of another colour takes it away; with the caret inside too.
        assert_eq!(highlight(&t2, 12..12, Toggle(Highlight::Blue)).0, "di hola ya");
        // Each colour wraps and reads back.
        for h in Highlight::ALL {
            let (t, s) = highlight("a bc d", 2..4, Set(h));
            assert_eq!(highlight_at(&t, s.clone()), Some(h), "{t}");
            assert_eq!(folio_core::parse_inline(&t).iter().find(|x| x.marks.highlight.is_some()).map(|x| x.text.as_str()), Some("bc"));
        }
        // Empty selection: an empty pair, and the button again takes it away.
        let (t, s) = highlight("ab", 1..1, Toggle(Highlight::Pink));
        assert_eq!((t.as_str(), s.clone()), ("a=={pink}==b", 9..9));
        assert_eq!(highlight(&t, s, Toggle(Highlight::Pink)), ("ab".to_string(), 1..1));
    }

    #[test]
    fn toggle_selection_including_markers() {
        let (t, s) = toggle_marker("a **bold** b", 2..10, "**");
        assert_eq!(t, "a bold b");
        assert_eq!(&t[s], "bold");
    }

    #[test]
    fn toggle_italic_inside_bold_does_not_unwrap_bold() {
        let (t, _) = toggle_marker("**word**", 2..6, "*");
        assert_eq!(t, "***word***");
        let (t, _) = toggle_marker("***word***", 3..7, "*");
        assert_eq!(t, "**word**");
        let (t, _) = toggle_marker("***word***", 3..7, "**");
        assert_eq!(t, "*word*");
    }

    #[test]
    fn toggle_empty_selection() {
        let (t, s) = toggle_marker("ab", 1..1, "`");
        assert_eq!(t, "a``b");
        assert_eq!(s, 2..2);
        let (t, s) = toggle_marker(&t, s, "`");
        assert_eq!(t, "ab");
        assert_eq!(s, 1..1);
    }

    #[test]
    fn toggle_trims_whitespace_and_handles_unicode() {
        let (t, s) = toggle_marker("x 日本 y", 1..9, "~~");
        assert_eq!(t, "x ~~日本~~ y");
        assert_eq!(&t[s], "日本");
        // Mid-char offsets are clamped, not panicking.
        let _ = toggle_marker("é", 1..1, "*");
        let _ = toggle_marker("", 0..0, "**");
        let _ = toggle_marker("   ", 0..3, "**");
    }

    #[test]
    fn toggled_text_parses_as_formatted() {
        let (t, _) = toggle_marker("make this loud", 5..9, "**");
        let v = core_view(&t);
        assert!(v.iter().any(|(s, m, _)| s == "this" && m.bold));
    }

    #[test]
    fn split_repairs_formatting() {
        let (l, r) = split_text("a **bold text** z", 8);
        assert_eq!(l, "a **bold**");
        assert_eq!(r, " **text** z");
        // Splitting between words keeps both halves formatted.
        let (l, r) = split_text("**bold text**", 6);
        assert_eq!(l, "**bold**");
        assert_eq!(r, " **text**");
        let (l, r) = split_text("*ab*", 2);
        assert_eq!((l.as_str(), r.as_str()), ("*a*", "*b*"));
        let (l, r) = split_text("*abc*", 3);
        assert_eq!((l.as_str(), r.as_str()), ("*ab*", "*c*"));
    }

    #[test]
    fn inline_maths_parse() {
        let src = r"a \(x^2\) b `\(c\)` \(\) \(d\";
        let p = parse(src);
        assert_eq!(p.maths, vec![2..9]);
        // One that would close inside a code span is no formula.
        assert!(parse(r"\(x + `\(no\)`").maths.is_empty());
        let seg = p.segs.iter().find(|s| s.marks.math).unwrap();
        assert_eq!((seg.range.clone(), seg.math, seg.marker), (2..9, Math::Code(255), false));
        // Several per line, each its own segment; one inside bold keeps the bold.
        let p = parse(r"**\(a\)\(b\)** \(c\)");
        assert_eq!(p.maths, vec![2..7, 7..12, 15..20]);
        assert_eq!(p.segs.iter().filter(|s| s.marks.math).count(), 3);
        assert!(p.segs.iter().filter(|s| s.marks.math).take(2).all(|s| s.marks.bold));
        // A link label with a formula holding `]`: still one link, its label has the formula.
        let p = parse(r"[x \(]\) y](https://e.com) z");
        assert_eq!(p.links.len(), 1);
        assert_eq!(p.maths, vec![3..8]);
        // Escapes stay escapes; an escaped backslash before `(` is not a formula.
        assert!(parse(r"\\(x\) \*a\*").maths.is_empty());
        // A click on the display (marker-free) text maps into the formula's source.
        let src = r"**a** \(x\)";
        let p = parse(src);
        assert_eq!(display_to_source(&p, src, 2), 6);
        assert_eq!(display_to_source(&p, src, 4), 8);
    }

    #[test]
    fn toggle_math_wraps_inserts_and_unwraps() {
        let (t, s) = toggle_math("area pi r^2 here", 5..11);
        assert_eq!(t, r"area \(pi r^2\) here");
        assert_eq!(s, 15..15, "caret after the formula");
        let (t, s) = toggle_math("ab", 1..1);
        assert_eq!(t, r"a\(\)b");
        assert_eq!(s, 3..3);
        // Again in the empty pair: removed.
        assert_eq!(toggle_math(&t, s), ("ab".into(), 1..1));
        // Inside a formula (caret or selection): unwrapped, its source selected.
        let src = r"x \(a+b\) y";
        assert_eq!(toggle_math(src, 5..5), ("x a+b y".into(), 2..5));
        assert_eq!(toggle_math(src, 4..7), ("x a+b y".into(), 2..5));
        assert_eq!(toggle_math(src, 2..9), ("x a+b y".into(), 2..5));
        // At its edges the caret is outside: a new pair.
        assert_eq!(toggle_math(src, 9..9).0, r"x \(a+b\)\(\) y");
        let _ = toggle_math("é", 1..1);
        let _ = toggle_math("", 0..0);
    }

    #[test]
    fn split_plain_and_edges() {
        assert_eq!(split_text("abc", 1), ("a".into(), "bc".into()));
        assert_eq!(split_text("abc", 0), ("".into(), "abc".into()));
        assert_eq!(split_text("abc", 3), ("abc".into(), "".into()));
        assert_eq!(split_text("", 0), ("".into(), "".into()));
        // At the edge of a run nothing is duplicated.
        assert_eq!(split_text("**ab**", 2), ("**".into(), "ab**".into()));
        assert_eq!(split_text("é😀", 1), ("".into(), "é😀".into()));
    }
}
