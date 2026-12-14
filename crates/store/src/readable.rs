//! Search over blocks whose text is JSON (`canvas`, `database`). The index holds their JSON as it
//! is, so a word can match a key or an id ("rectangle", "nodes") and a snippet shows JSON; worse,
//! FTS5 reads `\n` inside a JSON string as part of the next word. For these kinds the search
//! checks the words against the block's readable text (node texts and connector labels, cells)
//! and builds the snippet from it; they are also looked for directly in that text, so a word
//! after a line break in a note is found too.

use super::search::{HIT_END, HIT_START};

/// Kinds whose `text` is JSON with readable text inside.
pub const JSON_KINDS: &[&str] = &["canvas", "database"];

/// The readable text of a JSON block, one element per line (`None`: not such a block, or its
/// text cannot be read).
pub fn readable_text(kind: &str, text: &str) -> Option<String> {
    match kind {
        "canvas" => folio_core::canvas::CanvasData::parse(text).ok().map(|d| d.plain_text()),
        "database" => folio_core::database::Database::parse(text).map(|d| d.plain_text()),
        _ => None,
    }
}

/// A search term: folded words, and whether the last one may be a prefix (`word*`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Term {
    pub words: Vec<Vec<char>>,
    pub prefix: bool,
}

fn fold_char(c: char) -> char {
    let c = c.to_lowercase().next().unwrap_or(c);
    match c {
        'á' | 'à' | 'ä' | 'â' | 'ã' | 'å' => 'a',
        'é' | 'è' | 'ë' | 'ê' => 'e',
        'í' | 'ì' | 'ï' | 'î' => 'i',
        'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
        'ú' | 'ù' | 'ü' | 'û' => 'u',
        'ñ' => 'n',
        'ç' => 'c',
        c => c,
    }
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric()
}

fn words(s: &str) -> Vec<Vec<char>> {
    s.split(|c: char| !is_word(c)).filter(|w| !w.is_empty()).map(|w| w.chars().map(fold_char).collect()).collect()
}

/// The terms of a query, read as [`super::search::fts_query`] reads it: words, `"phrases"`, and
/// `word*` prefixes.
pub fn terms(q: &str) -> Vec<Term> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_phrase = false;
    let mut flush = |cur: &mut String, phrase: bool| {
        let t = cur.trim();
        let (t, prefix) = match t.strip_suffix('*') {
            Some(s) if !phrase && !s.is_empty() => (s, true),
            _ => (t, false),
        };
        let w = words(t);
        if !w.is_empty() {
            // A bare word with punctuation inside ("e-mail") is a phrase for FTS5 too.
            out.push(Term { words: w, prefix });
        }
        cur.clear();
    };
    for c in q.chars() {
        match c {
            '"' => {
                flush(&mut cur, in_phrase);
                in_phrase = !in_phrase;
            }
            c if c.is_whitespace() && !in_phrase => flush(&mut cur, false),
            c => cur.push(c),
        }
    }
    flush(&mut cur, in_phrase);
    out
}

/// Where each term matches in `text` (char ranges); `None` if one of them does not.
fn find_all(text: &[char], terms: &[Term]) -> Option<Vec<(usize, usize)>> {
    // Words of the text: (start, end) char positions, folded.
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    while i < text.len() {
        if is_word(text[i]) {
            let s = i;
            while i < text.len() && is_word(text[i]) {
                i += 1;
            }
            spans.push((s, i));
        } else {
            i += 1;
        }
    }
    let folded: Vec<char> = text.iter().map(|c| fold_char(*c)).collect();
    let word = |k: usize| &folded[spans[k].0..spans[k].1];
    let mut hits = Vec::new();
    for t in terms {
        let n = t.words.len();
        let mut found = false;
        for k in 0..spans.len() {
            if k + n > spans.len() {
                break;
            }
            let ok = (0..n).all(|j| {
                let w = word(k + j);
                let q = &t.words[j];
                if t.prefix && j + 1 == n { w.starts_with(q) } else { w == q.as_slice() }
            });
            if ok {
                hits.push((spans[k].0, spans[k + n - 1].1));
                found = true;
            }
        }
        if !found {
            return None;
        }
    }
    hits.sort();
    Some(hits)
}

/// Does `text` hold every term?
pub fn matches(text: &str, terms: &[Term]) -> bool {
    !terms.is_empty() && find_all(&text.chars().collect::<Vec<_>>(), terms).is_some()
}

/// A snippet of `text` around the first match (about a dozen words, `…` where it is cut), each
/// match between [`HIT_START`] and [`HIT_END`], lines joined with " · ". `None` if a term is missing.
pub fn snippet(text: &str, terms: &[Term]) -> Option<String> {
    let flat: String = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" · ");
    let chars: Vec<char> = flat.chars().collect();
    let hits = find_all(&chars, terms)?;
    let first = hits.first().map(|h| h.0).unwrap_or(0);
    let mut start = first.saturating_sub(32);
    while start > 0 && is_word(chars[start - 1]) {
        start -= 1;
    }
    let mut end = (first + 72).min(chars.len());
    while end < chars.len() && is_word(chars[end]) {
        end += 1;
    }
    let mut out = String::new();
    if start > 0 {
        out.push('…');
    }
    let mut i = start;
    for &(a, b) in hits.iter().filter(|(a, b)| *a >= start && *b <= end) {
        if a < i {
            continue;
        }
        out.extend(&chars[i..a]);
        out.push(HIT_START);
        out.extend(&chars[a..b]);
        out.push(HIT_END);
        i = b;
    }
    out.extend(&chars[i..end]);
    if end < chars.len() {
        out.push('…');
    }
    Some(out.trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terms_like_the_index() {
        let t = terms("Café \"dos palabras\" pre*");
        assert_eq!(t.len(), 3);
        assert_eq!(t[0].words, vec!["cafe".chars().collect::<Vec<_>>()]);
        assert_eq!(t[1].words.len(), 2);
        assert!(t[2].prefix);
        assert!(terms("  ").is_empty());
    }

    #[test]
    fn readable_matches_and_snippets() {
        let canvas = r#"{"nodes":[{"id":"a","type":"text","x":0,"y":0,"width":200,"height":120,"text":"Primera línea\nsegunda IDEA aquí","shapeType":"rectangle"},{"id":"b","type":"shape","x":0,"y":0,"width":1,"height":1,"shapeType":"rectangle"}],"edges":[],"strokes":[]}"#;
        let text = readable_text("canvas", canvas).unwrap();
        assert!(matches(&text, &terms("segunda")), "a word after a line break");
        assert!(matches(&text, &terms("idea linea")), "case and accents ignored, all words");
        assert!(!matches(&text, &terms("rectangle")), "keys and enum names are not text");
        assert!(!matches(&text, &terms("idea nada")));
        assert!(matches(&text, &terms("segu*")));
        assert!(!matches(&text, &terms("segu")));
        let s = snippet(&text, &terms("idea")).unwrap();
        assert_eq!(s, "Primera línea · segunda \u{E000}IDEA\u{E001} aquí", "lines read as one, split by a dot");
        assert!(readable_text("paragraph", "x").is_none());
        assert!(readable_text("canvas", "{roto").is_none());
    }

    #[test]
    fn long_text_is_cut_around_the_match() {
        let long = format!("{} objetivo {}", "palabra ".repeat(30), "final ".repeat(30));
        let s = snippet(&long, &terms("objetivo")).unwrap();
        assert!(s.starts_with('…') && s.ends_with('…'));
        assert!(s.contains("\u{E000}objetivo\u{E001}"));
        assert!(s.chars().count() < 130);
    }
}
