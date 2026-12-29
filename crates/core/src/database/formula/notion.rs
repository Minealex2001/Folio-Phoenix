//! A formula written in Notion, said as Folio says it.

use super::read::{Tok, tokens};

/// What the properties it names are called here.
pub struct Names<'a> {
    /// By the id Notion gives a property.
    pub by_id: &'a dyn Fn(&str) -> Option<String>,
    /// By the name it had there.
    pub by_name: &'a dyn Fn(&str) -> Option<String>,
}

fn quoted(name: &str) -> String {
    format!("prop(\"{}\")", name.replace('\\', "\\\\").replace('"', "\\\""))
}

/// `{{notion:block_property:<id>:…}}` to `prop("…")`.
fn references(src: &str, names: &Names) -> String {
    const OPEN: &str = "{{notion:block_property:";
    let mut out = String::new();
    let mut rest = src;
    while let Some(i) = rest.find(OPEN) {
        out.push_str(&rest[..i]);
        let after = &rest[i + OPEN.len()..];
        let Some(end) = after.find("}}") else {
            out.push_str(&rest[i..]);
            return out;
        };
        let id = after[..end].split(':').next().unwrap_or_default();
        out.push_str(&quoted(&(names.by_id)(id).unwrap_or_else(|| id.to_string())));
        rest = &after[end + 2..];
    }
    out + rest
}

/// The same formula here. The functions called otherwise are renamed (`formula/mod.rs`), and the properties, by the name
/// they have in Folio. What cannot be read stays as it is.
pub fn from_notion(src: &str, names: &Names) -> String {
    let src = references(src, names);
    let Ok(toks) = tokens(&src) else { return src };
    let mut out = String::new();
    let mut at = 0;
    for (n, (t, range)) in toks.iter().enumerate() {
        let calls = matches!(toks.get(n + 1), Some((Tok::Sign("("), _)));
        let of_prop = n >= 2 && matches!(&toks[n - 1].0, Tok::Sign("(")) && matches!(&toks[n - 2].0, Tok::Word(w) if w == "prop");
        let new = match t {
            Tok::Word(w) if calls => match w.as_str() {
                "day" => Some("weekday".to_string()),
                "date" => Some("day".to_string()),
                "replace" => Some("replaceFirst".to_string()),
                _ => None,
            },
            Tok::Str(s) if of_prop => (names.by_name)(s).filter(|n| n != s).map(|n| format!("\"{}\"", n.replace('\\', "\\\\").replace('"', "\\\""))),
            _ => None,
        };
        if let Some(new) = new {
            out.push_str(&src[at..range.start]);
            out.push_str(&new);
            at = range.end;
        }
    }
    out + &src[at..]
}

/// `src` with every reference to property `old` renamed to `new`: `prop("old")`, or the bare name. A new name that
/// could be read as something else (it has an operator in it) is written with `prop`.
pub fn rename(src: &str, old: &str, new: &str) -> String {
    // The bare names of the previous Folio, that may have anything in them: a whole argument.
    let src = super::super::edit::rename_argument(src, old, &bare(new));
    let Ok(toks) = tokens(&src) else { return src };
    let words: Vec<&str> = old.split_whitespace().collect();
    let mut out = String::new();
    let (mut at, mut n) = (0, 0);
    while n < toks.len() {
        let (t, range) = &toks[n];
        let calls = |n: usize| matches!(toks.get(n), Some((Tok::Sign("("), _)));
        if let Tok::Str(s) = t
            && s == old
            && n >= 2
            && calls(n - 1)
            && matches!(&toks[n - 2].0, Tok::Word(w) if w == "prop")
        {
            out.push_str(&src[at..range.start]);
            out.push_str(&format!("\"{}\"", new.replace('\\', "\\\\").replace('"', "\\\"")));
            at = range.end;
        }
        let word = |n: usize| matches!(toks.get(n), Some((Tok::Word(_), _)));
        let here = !words.is_empty() && words.iter().enumerate().all(|(k, w)| matches!(toks.get(n + k), Some((Tok::Word(x), _)) if x == w));
        let alone = (n == 0 || !word(n - 1) || is_joint(&toks[n - 1].0)) && (!word(n + words.len()) || is_joint(&toks[n + words.len()].0));
        if here && alone && !calls(n + words.len()) {
            out.push_str(&src[at..range.start]);
            out.push_str(&bare(new));
            at = toks[n + words.len() - 1].1.end;
            n += words.len();
            continue;
        }
        n += 1;
    }
    out + &src[at..]
}

fn is_joint(t: &Tok) -> bool {
    matches!(t, Tok::Word(w) if matches!(w.to_lowercase().as_str(), "and" | "or" | "not"))
}

/// A name as it can go in a formula.
pub fn bare(name: &str) -> String {
    let plain = matches!(tokens(name), Ok(t) if !t.is_empty() && t.iter().all(|(t, _)| matches!(t, Tok::Word(_)) && !is_joint(t)));
    if plain && !matches!(name, "true" | "false") { name.to_string() } else { quoted(name) }
}
