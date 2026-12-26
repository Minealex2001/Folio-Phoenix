//! The bookmark block: what it stores and what the card shows.
//!
//! The old app stores the page title in `text` and the address in `url` (`link_title_fetch.dart`
//! fills the title when the block is made from a pasted URL). It has no description or picture
//! fields; if a block carries `description` / `image` strings (other tools, later versions)
//! they are shown, and only then is a picture ever fetched (and only when the setting for remote
//! pictures allows it, through `attach::fetch_remote`). Pure logic, no GPUI.

use crate::model::DocBlock;
use crate::paste::host_of;

/// What the card shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bookmark {
    /// Title (the block text), or the host when there is none.
    pub title: String,
    pub description: Option<String>,
    pub host: Option<String>,
    /// The address as stored.
    pub url: String,
    /// `image` field: the picture to show beside the text, kept in the notebook when the bookmark was made here, or an
    /// address (the old app).
    pub image: Option<String>,
    /// `icon` field: the web's own, kept in the notebook.
    pub icon: Option<String>,
}

impl Bookmark {
    /// Can the card open something?
    pub fn openable(&self) -> bool {
        crate::attach::is_http_url(&self.url)
    }
}

fn field(b: &DocBlock, k: &str) -> Option<String> {
    b.extra.get(k).and_then(serde_json::Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

/// Read a bookmark block.
pub fn read(b: &DocBlock) -> Bookmark {
    let url = field(b, "url").unwrap_or_default();
    let host = host_of(&url).map(|h| h.trim_start_matches("www.").to_string()).filter(|h| !h.is_empty());
    let text = b.source.trim();
    let title = if !text.is_empty() { text.to_string() } else { host.clone().unwrap_or_else(|| url.clone()) };
    Bookmark { title, description: field(b, "description"), host, url, image: field(b, "image"), icon: field(b, "icon") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Kind;
    use serde_json::Value;

    fn block(text: &str, extra: &[(&str, &str)]) -> DocBlock {
        let mut b = DocBlock::new_text(0, "b".into(), Kind::Other("bookmark".into()), 0, text.into());
        for (k, v) in extra {
            b.extra.insert((*k).into(), Value::from(*v));
        }
        b
    }

    #[test]
    fn title_host_and_fallbacks() {
        let b = read(&block("Un artículo", &[("url", "https://www.example.com/a/b?c=1")]));
        assert_eq!((b.title.as_str(), b.host.as_deref(), b.openable()), ("Un artículo", Some("example.com"), true));
        let b = read(&block("", &[("url", "https://example.com/x")]));
        assert_eq!(b.title, "example.com");
        let b = read(&block("", &[]));
        assert_eq!((b.title.as_str(), b.host.clone(), b.openable()), ("", None, false));
        // Only http(s) can be opened.
        assert!(!read(&block("x", &[("url", "file:///c:/a")])).openable());
        assert!(!read(&block("x", &[("url", "javascript:alert(1)")])).openable());
    }

    #[test]
    fn optional_fields_are_read_when_present() {
        let b = read(&block("t", &[("url", "https://a.org"), ("description", " Resumen "), ("image", "https://a.org/i.png")]));
        assert_eq!((b.description.as_deref(), b.image.as_deref()), (Some("Resumen"), Some("https://a.org/i.png")));
        let b = read(&block("t", &[("url", "https://a.org")]));
        assert_eq!((b.description, b.image), (None, None));
    }
}
