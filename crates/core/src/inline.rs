//! Folio's Markdown-inline subset parser. Never panics; unbalanced markers
//! stay literal.

use crate::{Highlight, Ink, Marks, Span};

const MAX_DEPTH: usize = 32;

pub(crate) fn parse(text: &str) -> Vec<Span> {
    let chars: Vec<char> = text.chars().collect();
    let mut out: Vec<Span> = Vec::new();
    parse_range(&chars, 0, chars.len(), Marks::default(), None, &mut out, 0);
    out
}

fn push(out: &mut Vec<Span>, text: String, marks: Marks, link: &Option<String>) {
    if text.is_empty() {
        return;
    }
    if let Some(last) = out.last_mut() {
        if last.marks == marks && last.link == *link && !marks.math {
            last.text.push_str(&text);
            return;
        }
    }
    out.push(Span {
        text,
        marks,
        link: link.clone(),
    });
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

/// Closing backtick run of exactly `n` backticks; returns (content_end, after).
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

/// For `\(` at `i`: the index just past the closing `\)` of an inline formula `\( … \)` (on one
/// line, not blank). Inside, `\\` is skipped as a pair, so `\\)` does not close it. Same rule as
/// the editor's `markup::find_math_close`.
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

/// If `i` starts an inline formula, an escape or a code span, the index just past it.
pub(crate) fn skip_special(chars: &[char], i: usize, end: usize) -> Option<usize> {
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

/// Closer search for an emphasis run of `n` markers `m`, from `from`.
/// Returns the index where the closing markers begin.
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

/// For `==` at `i`: where the highlighted text starts (after `==` and an optional `{name}`) and its
/// colour, if what follows can start a highlight (not a space). Same rule as the editor's
/// `markup::highlight_open`.
pub fn highlight_open(chars: &[char], i: usize, end: usize) -> Option<(usize, crate::Highlight)> {
    let mut inner = i + 2;
    let mut colour = crate::Highlight::Yellow;
    if inner < end && chars[inner] == '{' {
        let name: String = chars[inner + 1..end].iter().take_while(|c| c.is_ascii_lowercase()).take(16).collect();
        let close = inner + 1 + name.len();
        if !name.is_empty() && close < end && chars[close] == '}' {
            colour = crate::Highlight::from_name(&name);
            inner = close + 1;
        }
    }
    (inner < end && !chars[inner].is_whitespace()).then_some((inner, colour))
}

/// For `~=` at `i`: where the coloured text starts (after `~={name}`) and its colour, if the name is
/// one of the nine and what follows is not a space.
pub fn ink_open(chars: &[char], i: usize, end: usize) -> Option<(usize, Ink)> {
    if i + 3 >= end || chars[i] != '~' || chars[i + 1] != '=' || chars[i + 2] != '{' {
        return None;
    }
    let name: String = chars[i + 3..end].iter().take_while(|c| c.is_ascii_lowercase()).take(16).collect();
    let inner = i + 4 + name.len();
    let ink = Ink::ALL.into_iter().find(|x| x.id() == name)?;
    (inner < end && chars[inner - 1] == '}' && !chars[inner].is_whitespace()).then_some((inner, ink))
}

/// Where the `=~` that closes a colour opened just before `from` begins. A colour holds no other, so
/// the search ends at the next `~={name}`. In a run of an even number of `=` before the `~`
/// (`==a==~~b~~`) those are the end of a highlight, unless nothing better comes (`~={red}a==~`).
pub fn find_ink_close(chars: &[char], from: usize, end: usize) -> Option<usize> {
    let mut j = from;
    let mut maybe = None;
    while j < end {
        if let Some(next) = skip_special(chars, j, end) {
            j = next;
            continue;
        }
        if chars[j] == '=' {
            let n = run_len(chars, j, end, '=');
            let at = j + n - 1;
            if at + 1 < end && chars[at + 1] == '~' && at > from && !chars[at - 1].is_whitespace() {
                if n % 2 == 1 {
                    return Some(at);
                }
                maybe = maybe.or(Some(at));
            }
            j += n;
            continue;
        }
        if ink_open(chars, j, end).is_some() {
            break;
        }
        j += 1;
    }
    maybe
}

/// If `i` starts a whole coloured text `~={name}…=~`, the index just past it.
pub fn skip_ink(chars: &[char], i: usize, end: usize) -> Option<usize> {
    let (inner, _) = ink_open(chars, i, end)?;
    Some(find_ink_close(chars, inner, end)? + 2)
}

/// Where the pair `cc` closes. A coloured text is skipped whole: its `=~` next to a `~~` or a `==`
/// is not that pair.
pub(crate) fn find_pair_close(chars: &[char], from: usize, end: usize, c: char) -> Option<usize> {
    let mut j = from;
    while j < end {
        if let Some(next) = skip_special(chars, j, end).or_else(|| skip_ink(chars, j, end)) {
            j = next;
            continue;
        }
        if chars[j] == c && j + 1 < end && chars[j + 1] == c && j > from && !chars[j - 1].is_whitespace() {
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

/// For `[` at `i`: (label_end, url_text_start, url_text_end, after).
pub(crate) fn find_link(chars: &[char], i: usize, end: usize) -> Option<(usize, usize, usize, usize)> {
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
        if c == '\\' {
            if let Some(&n) = it.peek() {
                if is_punct(n) {
                    out.push(n);
                    it.next();
                    continue;
                }
            }
        }
        out.push(c);
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn parse_range(
    chars: &[char],
    start: usize,
    end: usize,
    marks: Marks,
    link: Option<String>,
    out: &mut Vec<Span>,
    depth: usize,
) {
    let mut lit = String::new();
    let mut i = start;
    macro_rules! flush {
        () => {
            push(out, std::mem::take(&mut lit), marks, &link)
        };
    }
    if depth > MAX_DEPTH {
        let s: String = chars[start..end].iter().collect();
        push(out, s, marks, &link);
        return;
    }
    while i < end {
        let c = chars[i];
        match c {
            '\\' if find_math_close(chars, i, end).is_some() => {
                let after = find_math_close(chars, i, end).unwrap_or(i + 2);
                flush!();
                let mut m = marks;
                m.math = true;
                push(out, chars[i..after].iter().collect(), m, &link);
                i = after;
            }
            '\\' if i + 1 < end && is_punct(chars[i + 1]) => {
                lit.push(chars[i + 1]);
                i += 2;
            }
            '`' => {
                let n = run_len(chars, i, end, '`');
                if let Some((ce, after)) = find_code_close(chars, i, n, end) {
                    flush!();
                    let mut content: String = chars[i + n..ce].iter().collect();
                    if content.len() > 2
                        && content.starts_with(' ')
                        && content.ends_with(' ')
                        && content.chars().any(|c| c != ' ')
                    {
                        content = content[1..content.len() - 1].to_string();
                    }
                    let mut m = marks;
                    m.code = true;
                    push(out, content, m, &link);
                    i = after;
                } else {
                    for _ in 0..n {
                        lit.push('`');
                    }
                    i += n;
                }
            }
            '*' | '_' => {
                let k = run_len(chars, i, end, c);
                let prev_ok = c != '_' || i == 0 || !chars[i - 1].is_alphanumeric();
                let mut done = false;
                if prev_ok {
                    for n in [3usize, 2, 1] {
                        if n > k {
                            continue;
                        }
                        let inner_start = i + n;
                        if inner_start >= end || chars[inner_start].is_whitespace() {
                            continue;
                        }
                        if let Some(cs) = find_emph_close(chars, inner_start, end, c, n) {
                            flush!();
                            let mut m = marks;
                            if n >= 2 {
                                m.bold = true;
                            }
                            if n != 2 {
                                m.italic = true;
                            }
                            parse_range(chars, inner_start, cs, m, link.clone(), out, depth + 1);
                            i = cs + n;
                            done = true;
                            break;
                        }
                    }
                }
                if !done {
                    lit.push(c);
                    i += 1;
                }
            }
            '~' if i + 2 < end && chars[i + 1] == '~' && !chars[i + 2].is_whitespace() => {
                if let Some(cs) = find_pair_close(chars, i + 2, end, '~') {
                    flush!();
                    let mut m = marks;
                    m.strike = true;
                    parse_range(chars, i + 2, cs, m, link.clone(), out, depth + 1);
                    i = cs + 2;
                } else {
                    lit.push('~');
                    i += 1;
                }
            }
            '~' if ink_open(chars, i, end).is_some() => {
                let close = ink_open(chars, i, end).and_then(|(inner, ink)| Some((inner, ink, find_ink_close(chars, inner, end)?)));
                if let Some((inner, ink, cs)) = close {
                    flush!();
                    let mut m = marks;
                    m.ink = Some(ink);
                    parse_range(chars, inner, cs, m, link.clone(), out, depth + 1);
                    i = cs + 2;
                } else {
                    lit.push('~');
                    i += 1;
                }
            }
            '=' if i + 2 < end && chars[i + 1] == '=' && highlight_open(chars, i, end).is_some() => {
                let (inner, colour) = highlight_open(chars, i, end).unwrap_or((i + 2, crate::Highlight::Yellow));
                if let Some(cs) = find_pair_close(chars, inner, end, '=') {
                    flush!();
                    let mut m = marks;
                    m.highlight = Some(colour);
                    parse_range(chars, inner, cs, m, link.clone(), out, depth + 1);
                    i = cs + 2;
                } else {
                    lit.push('=');
                    i += 1;
                }
            }
            '<' if matches_ci(chars, i, end, "<u>") => {
                if let Some(cs) = find_u_close(chars, i + 3, end).filter(|&cs| cs > i + 3) {
                    flush!();
                    let mut m = marks;
                    m.underline = true;
                    parse_range(chars, i + 3, cs, m, link.clone(), out, depth + 1);
                    i = cs + 4;
                } else {
                    lit.push('<');
                    i += 1;
                }
            }
            '[' if link.is_none() => {
                if let Some((le, us, ue, after)) = find_link(chars, i, end) {
                    flush!();
                    let url = clean_url(&chars[us..ue]);
                    let target = if url.is_empty() { None } else { Some(url) };
                    if le == i + 1 {
                        if let Some(u) = target {
                            push(out, u.clone(), marks, &Some(u));
                        }
                    } else {
                        parse_range(chars, i + 1, le, marks, target, out, depth + 1);
                    }
                    i = after;
                } else {
                    lit.push('[');
                    i += 1;
                }
            }
            _ => {
                lit.push(c);
                i += 1;
            }
        }
    }
    flush!();
}

// ---------------------------------------------------------------- writing

/// Folio inline text for `spans`: the inverse of [`parse`]. The plain spelling is used when Folio
/// reads it back as the same runs; otherwise the markup characters inside the text are escaped.
/// (Moved here from `folio-interop` so the store can write block text from its CRDT.)
pub(crate) fn spans_to_inline(spans: &[Span]) -> String {
    let (spans, how) = choose(spans);
    how.write(&spans, false)
}

/// [`spans_to_inline`] for a Markdown file: highlights in a colour other than yellow are written
/// the way Obsidian's Highlightr plugin writes them (`<mark style="background: #RRGGBBA6;">…</mark>`).
pub(crate) fn spans_to_markdown_inline(spans: &[Span]) -> String {
    let (spans, how) = choose(spans);
    how.write(&spans, true)
}

/// Adjacent runs with the same marks and link joined, empty runs dropped.
pub(crate) fn merge_spans(spans: &[Span]) -> Vec<Span> {
    merge(spans)
}

/// How to spell the runs: escape the markup characters inside the text or not, and which character
/// writes italic (`*` next to bold would read as `***`; `_` cannot close inside a word).
/// `nest`: a mark that opens closes first the open ones that end before it and opens them again
/// inside (`<u>a</u>==<u>b </u>c==`), so no mark has to close early, maybe after a space
/// (`<u>a==b ==</u>==c==`), where it would not close.
/// `split`: an empty link `[]()`, which shows nothing, between a bold or italic that closes and
/// another that opens with the same character (`a**b**[]()*c*d`; `***` would read as one run).
/// `Split::All`: also between two that open together (`a*[]()**b**c*`).
#[derive(Clone, Copy)]
struct Style {
    esc: bool,
    italic: char,
    nest: bool,
    split: Split,
}

#[derive(Clone, Copy, PartialEq)]
enum Split {
    No,
    AfterClose,
    All,
}

/// Italic `*`, `s` (smart: `_` right after a `*`) or `_`; plain text first, then escaped.
/// `nest` goes last: it is longer and only needed when the others do not read back.
const STYLES: [Style; 12] = [
    Style { esc: false, italic: '*', nest: false, split: Split::No },
    Style { esc: true, italic: '*', nest: false, split: Split::No },
    Style { esc: false, italic: 's', nest: false, split: Split::No },
    Style { esc: true, italic: 's', nest: false, split: Split::No },
    Style { esc: false, italic: '_', nest: false, split: Split::No },
    Style { esc: true, italic: '_', nest: false, split: Split::No },
    Style { esc: false, italic: '*', nest: true, split: Split::No },
    Style { esc: true, italic: '*', nest: true, split: Split::No },
    Style { esc: false, italic: 's', nest: true, split: Split::No },
    Style { esc: true, italic: 's', nest: true, split: Split::No },
    Style { esc: false, italic: '_', nest: true, split: Split::No },
    Style { esc: true, italic: '_', nest: true, split: Split::No },
];

/// A [`Style`] and, when no single one is enough, the delimiter of each bold and italic in the order
/// they open (`true` is `_`; past the end, the style's).
struct Spelling {
    style: Style,
    picks: Vec<bool>,
}

impl Spelling {
    fn write(&self, spans: &[Span], md: bool) -> String {
        write(spans, self.style, md, &self.picks, &mut Vec::new())
    }
}

/// The first of [`STYLES`] whose spelling of `v` reads back as `v`.
fn one_style(v: &[Span]) -> Option<Spelling> {
    STYLES.into_iter().map(|style| Spelling { style, picks: Vec::new() }).find(|s| same(&parse(&s.write(v, false)), v))
}

/// Chooses `*` or `_` for each bold and italic, for runs that touch in ways no single style can
/// spell (`*_*__a__`). Works from left to right: tries the delimiters around the first character
/// that reads back wrong and keeps the ones that get furthest, for a bounded number of rounds.
fn mixed_styles(v: &[Span]) -> Option<Spelling> {
    const WINDOW: usize = 5;
    const ROUNDS: usize = 16;
    let want = merge(v);
    let ways = [Split::No, Split::AfterClose, Split::All].into_iter().flat_map(|split| [(false, split), (true, split)]);
    for (nest, split) in ways {
        let style = Style { esc: true, italic: '*', nest, split };
        let mut opened = Vec::new();
        let first = write(v, style, false, &[], &mut opened);
        let mut picks = vec![false; opened.len()];
        let mut reach = right_until(&parse(&first), &want);
        for _ in 0..ROUNDS {
            let Some(at) = reach else { return Some(Spelling { style, picks }) };
            // The openings around the wrong character.
            let from = opened.partition_point(|&o| o < at).saturating_sub(WINDOW / 2 + 1);
            let window = from..(from + WINDOW).min(picks.len());
            let mut best = None;
            for bits in 0..1usize << window.len() {
                let mut p = picks.clone();
                for (b, k) in window.clone().enumerate() {
                    p[k] = bits >> b & 1 == 1;
                }
                let r = right_until(&parse(&write(v, style, false, &p, &mut Vec::new())), &want);
                let Some(n) = r else { return Some(Spelling { style, picks: p }) };
                if n > best.as_ref().map_or(at, |(m, _)| *m) {
                    best = Some((n, p));
                }
            }
            let Some((n, p)) = best else { break };
            reach = Some(n);
            picks = p;
        }
    }
    None
}

/// The first character where `got` differs from `want` (text, marks or link); `None` if equal.
fn right_until(got: &[Span], want: &[Span]) -> Option<usize> {
    fn chars(v: &[Span]) -> impl Iterator<Item = (char, &Marks, &Option<String>)> {
        v.iter().flat_map(|s| s.text.chars().map(move |c| (c, &s.marks, &s.link)))
    }
    let (mut a, mut b) = (chars(got), chars(want));
    let mut n = 0;
    loop {
        match (a.next(), b.next()) {
            (None, None) => return None,
            (x, y) if x != y => return Some(n),
            _ => n += 1,
        }
    }
}

/// The runs to write and how, so Folio reads them back the same. Tries the plainest spelling
/// first; the first that reads back as the same runs wins. Emphasis on a space at the edge of a run
/// has no spelling, so only those spaces lose it. If a mix of delimiters ([`mixed_styles`]) is not
/// enough either, the formatting that cannot be written is dropped, step by step, but never the text.
fn choose(spans: &[Span]) -> (Vec<Span>, Spelling) {
    let spans = merge(spans);
    if let Some(how) = one_style(&spans) {
        return (spans, how);
    }
    // Emphasis cannot start or end on a space (`**b* c***`): move the spaces at the edges of a
    // run out to the marks its neighbours share. Only the spaces change formatting.
    let shifted = merge(&shift_spaces(&spans));
    if let Some(how) = one_style(&shifted) {
        return (shifted, how);
    }
    // No emphasis on those spaces at all: the runs next to them still keep theirs.
    let bare = merge(&edge_spaces(&spans, |_, _| Marks::default()));
    if let Some(how) = one_style(&bare) {
        return (bare, how);
    }
    for v in [&spans, &shifted, &bare] {
        if let Some(how) = mixed_styles(v) {
            return (v.clone(), how);
        }
    }
    let drop = |v: &[Span], f: &dyn Fn(&mut Marks)| -> Vec<Span> {
        merge(&v.iter().map(|s| {
            let mut s = s.clone();
            if !s.marks.code && !s.marks.math {
                f(&mut s.marks);
            }
            s
        }).collect::<Vec<_>>())
    };
    let steps: [&dyn Fn(&mut Marks); 3] = [
        // Italic where it meets bold or strike.
        &|m: &mut Marks| if m.bold || m.strike { m.italic = false },
        // All italic.
        &|m: &mut Marks| m.italic = false,
        // All emphasis (bold, italic, strike); highlight, colour, underline, code, maths and links stay.
        &|m: &mut Marks| { m.italic = false; m.bold = false; m.strike = false },
    ];
    for f in steps {
        let v = drop(&shifted, f);
        if let Some(how) = one_style(&v) {
            return (v, how);
        }
    }
    // Text, links, code and maths only: escaped text always reads back as text.
    let v = drop(&shifted, &|m: &mut Marks| *m = Marks::default());
    (v, Spelling { style: STYLES[1], picks: Vec::new() })
}

fn common(a: &Marks, b: &Marks) -> Marks {
    Marks { bold: a.bold && b.bold, italic: a.italic && b.italic, strike: a.strike && b.strike, underline: a.underline && b.underline, highlight: if a.highlight == b.highlight { a.highlight } else { None }, ink: if a.ink == b.ink { a.ink } else { None }, code: false, math: false }
}

fn shift_spaces(spans: &[Span]) -> Vec<Span> {
    edge_spaces(spans, common)
}

/// The spaces at the edges of each formatted run as runs of their own, with the marks `marks`
/// gives for the two runs they lie between.
fn edge_spaces(spans: &[Span], marks: impl Fn(&Marks, &Marks) -> Marks) -> Vec<Span> {
    let none = Marks::default();
    let mut out = Vec::new();
    for (i, s) in spans.iter().enumerate() {
        if s.marks.code || s.marks.math || s.marks == none {
            out.push(s.clone());
            continue;
        }
        let prev = if i > 0 && spans[i - 1].link == s.link { spans[i - 1].marks } else { none };
        let next = spans.get(i + 1).filter(|n| n.link == s.link).map(|n| n.marks).unwrap_or(none);
        let body = s.text.trim_start();
        let lead = &s.text[..s.text.len() - body.len()];
        let mid = body.trim_end();
        let tail = &body[mid.len()..];
        for (t, m) in [(lead, marks(&prev, &s.marks)), (mid, s.marks), (tail, marks(&s.marks, &next))] {
            if !t.is_empty() {
                out.push(Span { text: t.to_string(), marks: m, link: s.link.clone() });
            }
        }
    }
    out
}

fn merge(spans: &[Span]) -> Vec<Span> {
    let mut out: Vec<Span> = Vec::new();
    for s in spans {
        if s.text.is_empty() {
            continue;
        }
        match out.last_mut() {
            Some(l) if l.marks == s.marks && l.link == s.link => l.text.push_str(&s.text),
            _ => out.push(s.clone()),
        }
    }
    out
}

fn same(a: &[Span], b: &[Span]) -> bool {
    merge(a) == merge(b)
}

#[derive(Clone, Copy, PartialEq)]
enum M {
    Bold,
    Italic,
    Strike,
    Mark(Highlight),
    Letters(Ink),
    Under,
}

fn has(m: &Marks, k: M) -> bool {
    match k {
        M::Bold => m.bold,
        M::Italic => m.italic,
        M::Strike => m.strike,
        M::Mark(h) => m.highlight == Some(h),
        M::Letters(i) => m.ink == Some(i),
        M::Under => m.underline,
    }
}

fn marks_of(m: &Marks) -> impl Iterator<Item = M> + '_ {
    [Some(M::Bold), Some(M::Italic), Some(M::Strike), m.highlight.map(M::Mark), m.ink.map(M::Letters), Some(M::Under)].into_iter().flatten().filter(|k| has(m, *k))
}

/// `md`: for a Markdown file (see [`to_markdown`]).
fn open(k: M, md: bool, delim: char) -> String {
    match k {
        M::Bold => format!("{delim}{delim}"),
        M::Italic => delim.to_string(),
        M::Strike => "~~".into(),
        M::Mark(h) if md && h != Highlight::Yellow => {
            let (r, g, b) = h.rgb();
            format!("<mark style=\"background: #{r:02X}{g:02X}{b:02X}A6;\">")
        }
        M::Mark(h) => h.opener(),
        M::Letters(i) => i.opener(),
        M::Under => "<u>".into(),
    }
}

fn close(k: M, md: bool, delim: char) -> String {
    match k {
        M::Under => "</u>".into(),
        M::Mark(h) if md && h != Highlight::Yellow => "</mark>".into(),
        M::Mark(_) => "==".into(),
        M::Letters(_) => "=~".into(),
        other => open(other, md, delim),
    }
}

fn escape(t: &str) -> String {
    let mut o = String::with_capacity(t.len());
    for c in t.chars() {
        if matches!(c, '\\' | '*' | '_' | '`' | '[' | ']' | '~' | '=' | '<') {
            o.push('\\');
        }
        o.push(c);
    }
    o
}

fn code(t: &str) -> String {
    let mut longest = 0;
    let mut run = 0;
    for c in t.chars() {
        run = if c == '`' { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    let fence = "`".repeat(longest + 1);
    // The parser takes one space off each side when there is one on both.
    let spaced = t.starts_with(' ') && t.ends_with(' ') && t.chars().any(|c| c != ' ');
    let pad = if spaced || t.starts_with('`') || t.ends_with('`') { " " } else { "" };
    format!("{fence}{pad}{t}{pad}{fence}")
}

/// `opened` receives, for each bold and italic, the character of the text where it opens.
fn write(spans: &[Span], st: Style, md: bool, picks: &[bool], opened: &mut Vec<usize>) -> String {
    let mut start = 0;
    let mut out = String::new();
    let mut i = 0;
    while i < spans.len() {
        let link = spans[i].link.clone();
        let mut j = i;
        while j < spans.len() && spans[j].link == link {
            j += 1;
        }
        let inner = write_marks(&spans[i..j], st, md, picks, opened, start);
        start += text_len(&spans[i..j]);
        match link {
            Some(url) => {
                out.push('[');
                out.push_str(&inner);
                out.push_str("](");
                out.push_str(&url_text(&url));
                out.push(')');
            }
            None => out.push_str(&inner),
        }
        i = j;
    }
    out
}

/// A link address as written between `(` and `)`: as is when it reads back the same, else with
/// `\`, `(`, `)` and a first `<` escaped (the parser unescapes them).
fn url_text(url: &str) -> String {
    let mut depth = 0i32;
    let balanced = url.chars().all(|c| {
        depth += match c {
            '(' => 1,
            ')' => -1,
            _ => 0,
        };
        depth >= 0
    }) && depth == 0;
    let plain = balanced && !url.contains('\\') && !url.starts_with('<') && url.trim() == url && !url.chars().any(char::is_whitespace);
    if plain {
        return url.to_string();
    }
    let mut o = String::with_capacity(url.len() + 4);
    for (i, c) in url.chars().enumerate() {
        if matches!(c, '\\' | '(' | ')') || (i == 0 && c == '<') {
            o.push('\\');
        }
        o.push(c);
    }
    o
}

/// How many runs from `from` on keep mark `k` without a break.
fn lasts(spans: &[Span], from: usize, k: M) -> usize {
    spans[from..].iter().take_while(|s| has(&s.marks, k)).count()
}

fn text_len(spans: &[Span]) -> usize {
    spans.iter().map(|s| s.text.chars().count()).sum()
}

fn write_marks(spans: &[Span], st: Style, md: bool, picks: &[bool], opened: &mut Vec<usize>, start: usize) -> String {
    let mut out = String::new();
    // Open marks with the delimiter character each bold and italic was opened with.
    let mut stack: Vec<(M, char)> = Vec::new();
    for (i, s) in spans.iter().enumerate() {
        let before = out.len();
        while stack.iter().any(|(k, _)| !has(&s.marks, *k)) {
            let (k, c) = stack.pop().unwrap();
            out.push_str(&close(k, md, c));
        }
        if st.nest {
            let longest = marks_of(&s.marks).filter(|k| !stack.iter().any(|(x, _)| x == k)).map(|k| lasts(spans, i, k)).max().unwrap_or(0);
            while let Some(at) = stack.iter().position(|(k, _)| lasts(spans, i, *k) < longest) {
                while stack.len() > at {
                    let (k, c) = stack.pop().unwrap();
                    out.push_str(&close(k, md, c));
                }
            }
        }
        // The mark that lasts longest goes first (outermost), so fewer marks close and reopen.
        let mut opens: Vec<M> = marks_of(&s.marks).filter(|k| !stack.iter().any(|(x, _)| x == k)).collect();
        opens.sort_by_key(|k| std::cmp::Reverse(lasts(spans, i, *k)));
        let after_close = out.len();
        let closed = after_close > before;
        for k in opens {
            // Smart italic: `_` right after a `*` (so `**` + `*` never reads as `***`), else `*`.
            let mut c = match st.italic {
                _ if k == M::Bold => '*',
                's' if out.ends_with('*') => '_',
                's' => '*',
                c => c,
            };
            if matches!(k, M::Bold | M::Italic) {
                if let Some(&under) = picks.get(opened.len()) {
                    c = if under { '_' } else { '*' };
                }
                opened.push(start + text_len(&spans[..i]));
                // Inside a link's label it would be text.
                let split = match st.split {
                    Split::No => false,
                    Split::AfterClose => closed && out.len() == after_close,
                    Split::All => out.len() > before,
                };
                if split && s.link.is_none() && out.ends_with(c) {
                    out.push_str("[]()");
                }
            }
            out.push_str(&open(k, md, c));
            stack.push((k, c));
        }
        if s.marks.math {
            // The formula's source as written (\( … \)): escaping it would turn it into text.
            out.push_str(&s.text);
        } else if s.marks.code {
            out.push_str(&code(&s.text));
        } else if st.esc {
            // Right after `==`, `{name}` would be the colour of the highlight.
            if s.text.starts_with('{') && out.ends_with("==") {
                out.push('\\');
            }
            out.push_str(&escape(&s.text));
        } else {
            out.push_str(&s.text);
        }
    }
    while let Some((k, c)) = stack.pop() {
        out.push_str(&close(k, md, c));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn maths(text: &str) -> Vec<String> {
        parse(text).into_iter().filter(|s| s.marks.math).map(|s| s.text).collect()
    }

    #[test]
    fn letter_colours() {
        use crate::Highlight as H;
        let runs = |t: &str| parse(t).into_iter().map(|s| (s.text, s.marks.ink)).collect::<Vec<_>>();
        for i in Ink::ALL {
            let t = format!("a {}x **y**=~ b", i.opener());
            let s = parse(&t);
            assert_eq!(s.iter().filter(|s| s.marks.ink == Some(i)).map(|s| s.text.as_str()).collect::<String>(), "x y", "{t}");
            assert_eq!(spans_to_inline(&s), t);
            let (r, g, b) = i.rgb();
            assert_eq!((Ink::nearest(r, g, b), Ink::from_name(i.id())), (Some(i), Some(i)), "{t}");
        }
        // No name, another name, a space inside, no end: text.
        for t in ["~=a=~", "~={violeta}a=~", "~={red} a=~", "~={red}a =~", "~={red}a", "~={red}=~", "a ~= b =~"] {
            assert_eq!(runs(t), [(t.to_string(), None)]);
            assert_eq!(spans_to_inline(&parse(t)), t);
        }
        // Text that looks like a colour is written escaped and reads back as text.
        let lit = [Span { text: "~={red}a=~".into(), marks: Marks::default(), link: None }];
        assert_eq!(parse(&spans_to_inline(&lit)), lit);
        // Next to and inside the marks that share its characters.
        let red = Some(Ink::Red);
        for (t, strike, hl) in [
            ("~={red}~~a~~=~", true, None),
            ("~~~={red}a=~~~", true, None),
            ("~={red}==a===~", false, Some(H::Yellow)),
            ("==~={red}a=~==", false, Some(H::Yellow)),
            ("=={green}~={red}~~a~~=~==", true, Some(H::Green)),
        ] {
            let s = parse(t);
            assert_eq!(s, [Span { text: "a".into(), marks: Marks { ink: red, strike, highlight: hl, ..Default::default() }, link: None }], "{t}");
            assert_eq!(parse(&spans_to_inline(&s)), s, "{t}");
        }
        assert_eq!(runs("~={red}a=~~={blue}b=~~~c~~"), [("a".into(), red), ("b".into(), Some(Ink::Blue)), ("c".into(), None)]);
        assert_eq!(runs("~={red}==a==~~b~~=~"), [("a".into(), red), ("b".into(), red)]);
        assert_eq!(runs("~={red}a==~"), [("a=".into(), red)]);
        assert_eq!(runs("~={red}`=~`=~")[0], ("=~".into(), red));
        // Colours of other applications: black, white and near black are no colour.
        assert_eq!(Ink::from_css("#000000"), None);
        assert_eq!(Ink::from_css("#1F1F1F"), None);
        assert_eq!(Ink::from_css("#FFFFFF"), None);
        assert_eq!(Ink::from_css("#808080"), Some(Ink::Gray));
        for (c, i) in [("#FF0000", Ink::Red), ("#0070C0", Ink::Blue), ("#00B050", Ink::Green), ("#7030A0", Ink::Purple), ("#ED7D31", Ink::Orange), ("#FFC000", Ink::Yellow)] {
            assert_eq!(Ink::from_css(c), Some(i), "{c}");
        }
    }

    #[test]
    fn highlight_pairs() {
        let s = parse("a ==hola **x**== b");
        let hl: String = s.iter().filter(|s| s.marks.highlight.is_some()).map(|s| s.text.as_str()).collect();
        assert_eq!(hl, "hola x");
        assert!(s.iter().any(|s| s.marks.highlight == Some(crate::Highlight::Yellow) && s.marks.bold));
        // Colours: `=={name}`; unknown names are yellow; `{…}` that is no name is text.
        for h in crate::Highlight::ALL {
            let t = format!("a {}x y== b", h.opener());
            let s = parse(&t);
            assert_eq!(s.iter().find(|s| s.marks.highlight.is_some()).map(|s| (s.text.as_str(), s.marks.highlight)), Some(("x y", Some(h))), "{t}");
        }
        assert_eq!(parse("=={violeta}v==")[0].marks.highlight, Some(crate::Highlight::Yellow));
        assert_eq!(parse("=={violeta}v==")[0].text, "v");
        assert_eq!(parse("=={x y}z==")[0].text, "{x y}z");
        assert!(parse("=={green} x==").iter().all(|s| s.marks.highlight.is_none()));
        // Nearest colour of foreign highlights.
        use crate::Highlight as H;
        assert_eq!(H::from_css("#FFF3A3A6"), Some(H::Yellow));
        assert_eq!(H::from_css("#BBFABBA6;"), Some(H::Green));
        assert_eq!(H::from_css("#FF5582"), Some(H::Red));
        assert_eq!(H::from_css("#ABF7F7A6"), Some(H::Blue));
        assert_eq!(H::from_css("rgba(255, 184, 108, 0.6)"), Some(H::Orange));
        assert_eq!(H::from_css("#CACFD9"), Some(H::Gray));
        assert_eq!(H::from_css("#006400"), Some(H::Green));
        assert_eq!(H::from_css("#8B4513"), Some(H::Brown));
        assert_eq!(H::from_css("nope"), None);
        for h in H::ALL {
            let (r, g, b) = h.rgb();
            assert_eq!((H::nearest(r, g, b), H::from_name(h.id())), (h, h));
        }
        // Comparisons and unbalanced pairs stay literal.
        for t in ["a == b", "x ==y", "== y==", "a ==b ==", "`==c==`"] {
            assert!(parse(t).iter().all(|s| s.marks.highlight.is_none()), "{t}");
        }
        assert_eq!(parse("a == b").iter().map(|s| s.text.as_str()).collect::<String>(), "a == b");
    }

    #[test]
    fn inline_maths_are_whole_spans() {
        assert_eq!(maths(r"a \(x^2\) b"), [r"\(x^2\)"]);
        // One that would close inside a code span is no formula.
        assert!(maths(r"\(x + `\(no\)`").is_empty());
        // Several on a line, side by side: never merged.
        assert_eq!(maths(r"\(a\)\(b\) y \(c\)"), [r"\(a\)", r"\(b\)", r"\(c\)"]);
        // `\\` inside is a pair: `\\)` does not close.
        assert_eq!(maths(r"\(a \\ b\)"), [r"\(a \\ b\)"]);
        assert!(maths(r"\(a\\)").is_empty());
        // Unclosed, blank, across a line break, escaped backslash: not maths (escapes as before).
        assert!(maths(r"\(x").is_empty());
        assert_eq!(parse(r"\(x").iter().map(|s| s.text.as_str()).collect::<String>(), "(x");
        assert!(maths(r"\( \)").is_empty());
        assert!(maths("\\(a\nb\\)").is_empty());
        assert!(maths(r"\\(x\)").is_empty());
        // Inside code it is code.
        assert!(maths(r"`\(x\)`").is_empty());
        // Mixed with bold and links: the formula keeps the marks around it and hides its `*`.
        let s = parse(r"**b \(a*b*c\) d** [l \(y\)](u)");
        let m: Vec<_> = s.iter().filter(|s| s.marks.math).collect();
        assert_eq!(m.len(), 2);
        assert!(m[0].marks.bold && m[0].text == r"\(a*b*c\)");
        assert_eq!(m[1].link.as_deref(), Some("u"));
        // A `]` inside a formula does not end a link label.
        let s = parse(r"[x \(]\) y](u)");
        assert!(s.iter().all(|s| s.link.as_deref() == Some("u")), "{s:?}");
    }
}
