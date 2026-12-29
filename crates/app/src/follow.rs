//! Following a link of a text: which one is under the pointer, and opening it.
//!
//! A link to a page opens with a click (with Ctrl, or Cmd on a Mac, in a new tab). One to the web opens with Ctrl+click, since
//! a click there is to write; where nobody can write, with a click too. Everything that draws a text asks here.

use gpui::{App, Modifiers, Pixels, Point, TextLayout};

use crate::mention::{self, MentionSpan};

/// Ctrl, or Cmd on a Mac.
pub fn held(m: &Modifiers) -> bool {
    m.control || m.platform
}

/// The address under `at` in a drawn text, exactly there: past the end of a line there is none.
/// `source` is its Markdown and `spans`, the mentions that were drawn with another label.
pub fn under(layout: &Option<TextLayout>, spans: &[MentionSpan], source: &str, at: Point<Pixels>) -> Option<String> {
    let layout = layout.as_ref()?;
    // `index_for_position` asserts the element was measured and painted.
    let ix = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| layout.index_for_position(at))).ok()?.ok()?;
    if let Some(m) = mention::hit(spans, ix) {
        return (!m.missing).then(|| match &m.block {
            Some(b) => mention::block_uri(&m.page, b),
            None => mention::page_uri(&m.page),
        });
    }
    in_text(source, mention::map_back(spans, ix))
}

/// The address at an offset of the text as it is read, without its marks.
pub fn in_text(source: &str, ix: usize) -> Option<String> {
    let mut read = String::new();
    for s in folio_core::parse_inline(source) {
        let from = read.len();
        read.push_str(&s.text);
        if (from..read.len()).contains(&ix) && let Some(l) = s.link {
            return Some(l);
        }
    }
    bare(&read, ix)
}

/// A web address written as it is, without being a link.
pub fn bare(text: &str, ix: usize) -> Option<String> {
    let before = text.get(..ix)?;
    let from = before.rfind(char::is_whitespace).map_or(0, |i| i + before[i..].chars().next().map_or(1, char::len_utf8));
    let word = text[from..].split(char::is_whitespace).next()?;
    let low = word.to_ascii_lowercase();
    let start = ["https://", "http://", "www."].iter().filter_map(|p| low.find(p)).min()?;
    let mut url = &word[start..];
    // The stop of the sentence, or the bracket around it, is not of the address.
    while let Some(c) = url.chars().last().filter(|c| ".,;:!?»”\"'>]}".contains(*c) || *c == ')' && url.matches(')').count() > url.matches('(').count()) {
        url = &url[..url.len() - c.len_utf8()];
    }
    let here = ix.checked_sub(from + start)?;
    (here < url.len() && url.len() > 8).then(|| url.to_string())
}

/// Open what is not a page of this notebook. Whether there was something to open.
pub fn open_outside(url: &str, cx: &App) -> bool {
    let url = url.trim();
    let low = url.to_ascii_lowercase();
    if low.starts_with("https://") || low.starts_with("http://") {
        crate::kinds::open_url(cx, url);
    } else if low.starts_with("www.") {
        crate::kinds::open_url(cx, &format!("https://{url}"));
    } else if low.starts_with("mailto:") || low.starts_with("tel:") {
        crate::database::media::open_scheme(cx, url);
    } else {
        return false;
    }
    true
}

/// Whether a press on `url` follows it. `writable`: a click there would write.
pub fn follows(url: &str, m: &Modifiers, writable: bool) -> bool {
    held(m) || !writable || mention::page_id_of(url).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_link_under_the_pointer() {
        let s = "**ver** [la web](https://a.example/x) y [Plan](folio://open/p1) o https://b.example/y_(z).";
        let read: String = folio_core::parse_inline(s).into_iter().map(|s| s.text).collect();
        let at = |w: &str| in_text(s, read.find(w).unwrap());
        assert_eq!(at("la web").as_deref(), Some("https://a.example/x"));
        assert_eq!(at("Plan").as_deref(), Some("folio://open/p1"));
        assert_eq!(at("example/y").as_deref(), Some("https://b.example/y_(z)"));
        assert_eq!(at("ver"), None);
        assert_eq!(at(" y "), None);
        assert_eq!(in_text(s, read.len() - 1), None);
        assert_eq!(in_text(s, 999), None);
    }

    #[test]
    fn a_click_writes_and_ctrl_follows() {
        let ctrl = Modifiers { control: true, ..Default::default() };
        let none = Modifiers::default();
        assert!(!follows("https://a.example", &none, true));
        assert!(follows("https://a.example", &none, false));
        assert!(follows("https://a.example", &ctrl, true));
        assert!(follows("folio://open/p1", &none, true));
    }
}
