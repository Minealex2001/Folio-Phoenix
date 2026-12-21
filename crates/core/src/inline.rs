//! Folio's Markdown-inline subset parser. Never panics; unbalanced markers
//! stay literal.

use crate::{Highlight, Marks, Span};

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

fn find_pair_close(chars: &[char], from: usize, end: usize, c: char) -> Option<usize> {
    let mut j = from;
    while j < end {
        if let Some(next) = skip_special(chars, j, end) {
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
    let (spans, st) = choose(spans);
    write(&spans, st, false)
}

/// [`spans_to_inline`] for a Markdown file: highlights in a colour other than yellow are written
/// the way Obsidian's Highlightr plugin writes them (`<mark style="background: #RRGGBBA6;">…</mark>`).
pub(crate) fn spans_to_markdown_inline(spans: &[Span]) -> String {
    let (spans, st) = choose(spans);
    write(&spans, st, true)
}

/// Adjacent runs with the same marks and link joined, empty runs dropped.
pub(crate) fn merge_spans(spans: &[Span]) -> Vec<Span> {
    merge(spans)
}

/// How to spell the runs: escape the markup characters inside the text or not, and which character
/// writes italic (`*` next to bold would read as `***`; `_` cannot close inside a word).
#[derive(Clone, Copy)]
struct Style {
    esc: bool,
    italic: char,
}

/// Italic `*`, `s` (smart: `_` right after a `*`) or `_`; plain text first, then escaped.
const STYLES: [Style; 6] = [
    Style { esc: false, italic: '*' },
    Style { esc: true, italic: '*' },
    Style { esc: false, italic: 's' },
    Style { esc: true, italic: 's' },
    Style { esc: false, italic: '_' },
    Style { esc: true, italic: '_' },
];

/// The runs to write and how, so Folio reads them back the same. Tries the plainest spelling
/// first; the first that reads back as the same runs wins. Some runs cannot be spelled at all in
/// Markdown (italic closing and bold closing at one point, emphasis on a lone space): then the
/// formatting that cannot be written is dropped, step by step, but never the text.
fn choose(spans: &[Span]) -> (Vec<Span>, Style) {
    let spans = merge(spans);
    let try_all = |v: &[Span]| STYLES.into_iter().find(|st| same(&parse(&write(v, *st, false)), v));
    if let Some(st) = try_all(&spans) {
        return (spans, st);
    }
    // Emphasis cannot start or end on a space (`**b* c***`): move the spaces at the edges of a
    // run out to the marks its neighbours share. Only the spaces change formatting.
    let shifted = merge(&shift_spaces(&spans));
    if let Some(st) = try_all(&shifted) {
        return (shifted, st);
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
        // All emphasis (bold, italic, strike); highlight, underline, code, maths and links stay.
        &|m: &mut Marks| { m.italic = false; m.bold = false; m.strike = false },
    ];
    for f in steps {
        let v = drop(&shifted, f);
        if let Some(st) = try_all(&v) {
            return (v, st);
        }
    }
    // Text, links, code and maths only: escaped text always reads back as text.
    let v = drop(&shifted, &|m: &mut Marks| *m = Marks::default());
    (v, STYLES[1])
}

fn common(a: &Marks, b: &Marks) -> Marks {
    Marks { bold: a.bold && b.bold, italic: a.italic && b.italic, strike: a.strike && b.strike, underline: a.underline && b.underline, highlight: if a.highlight == b.highlight { a.highlight } else { None }, code: false, math: false }
}

fn shift_spaces(spans: &[Span]) -> Vec<Span> {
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
        for (t, m) in [(lead, common(&prev, &s.marks)), (mid, s.marks), (tail, common(&s.marks, &next))] {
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
    Under,
}

fn has(m: &Marks, k: M) -> bool {
    match k {
        M::Bold => m.bold,
        M::Italic => m.italic,
        M::Strike => m.strike,
        M::Mark(h) => m.highlight == Some(h),
        M::Under => m.underline,
    }
}

/// `md`: for a Markdown file (see [`to_markdown`]).
fn open(k: M, md: bool, italic: char) -> String {
    match k {
        M::Bold => "**".into(),
        M::Italic => italic.to_string(),
        M::Strike => "~~".into(),
        M::Mark(h) if md && h != Highlight::Yellow => {
            let (r, g, b) = h.rgb();
            format!("<mark style=\"background: #{r:02X}{g:02X}{b:02X}A6;\">")
        }
        M::Mark(h) => h.opener(),
        M::Under => "<u>".into(),
    }
}

fn close(k: M, md: bool, italic: char) -> String {
    match k {
        M::Under => "</u>".into(),
        M::Mark(h) if md && h != Highlight::Yellow => "</mark>".into(),
        M::Mark(_) => "==".into(),
        other => open(other, md, italic),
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
    let pad = if t.starts_with('`') || t.ends_with('`') { " " } else { "" };
    format!("{fence}{pad}{t}{pad}{fence}")
}

fn write(spans: &[Span], st: Style, md: bool) -> String {
    let mut out = String::new();
    let mut i = 0;
    while i < spans.len() {
        let link = spans[i].link.clone();
        let mut j = i;
        while j < spans.len() && spans[j].link == link {
            j += 1;
        }
        let inner = write_marks(&spans[i..j], st, md);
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

fn write_marks(spans: &[Span], st: Style, md: bool) -> String {
    let mut out = String::new();
    // Open marks with the delimiter character each italic was opened with.
    let mut stack: Vec<(M, char)> = Vec::new();
    for (i, s) in spans.iter().enumerate() {
        while stack.iter().any(|(k, _)| !has(&s.marks, *k)) {
            let (k, c) = stack.pop().unwrap();
            out.push_str(&close(k, md, c));
        }
        let mark = s.marks.highlight.map(M::Mark);
        // The mark that lasts longest goes first (outermost), so fewer marks close and reopen.
        let mut opens: Vec<M> = [Some(M::Bold), Some(M::Italic), Some(M::Strike), mark, Some(M::Under)]
            .into_iter()
            .flatten()
            .filter(|k| has(&s.marks, *k) && !stack.iter().any(|(x, _)| x == k))
            .collect();
        opens.sort_by_key(|k| std::cmp::Reverse(lasts(spans, i, *k)));
        for k in opens {
            // Smart italic: `_` right after a `*` (so `**` + `*` never reads as `***`), else `*`.
            let c = match st.italic {
                's' if out.ends_with('*') => '_',
                's' => '*',
                c => c,
            };
            out.push_str(&open(k, md, c));
            stack.push((k, c));
        }
        if s.marks.math {
            // The formula's source as written (\( … \)): escaping it would turn it into text.
            out.push_str(&s.text);
        } else if s.marks.code {
            out.push_str(&code(&s.text));
        } else if st.esc {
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
        assert_eq!(H::from_css("#FF5582"), Some(H::Pink));
        assert_eq!(H::from_css("#ABF7F7A6"), Some(H::Blue));
        assert_eq!(H::from_css("rgba(255, 184, 108, 0.6)"), Some(H::Orange));
        assert_eq!(H::from_css("#CACFD9"), Some(H::Yellow));
        assert_eq!(H::from_css("#006400"), Some(H::Green));
        assert_eq!(H::from_css("nope"), None);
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
