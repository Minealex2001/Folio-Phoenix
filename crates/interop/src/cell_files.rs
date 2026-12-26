//! The files of a cell of a database: what each one is called and where it is.

use std::path::Path;

use folio_core::database::{PropType, value};
use serde_json::Value;

/// What comes after the last slash.
pub fn name_of(s: &str) -> String {
    let s = s.trim_end_matches('/');
    s.rsplit(['/', '\\']).next().unwrap_or(s).to_string()
}

/// One entry of a files cell: what it shows and the address it opens. Entries added in this app
/// are `[name](attachments/<hash>.<ext>)`; older ones are a bare path or address.
pub fn file_entry(s: &str) -> (String, String) {
    let spans = folio_core::parse_inline(s);
    if let [one] = spans.as_slice()
        && let Some(link) = &one.link
    {
        let name = if one.text.trim().is_empty() { name_of(link) } else { one.text.clone() };
        return (name, link.clone());
    }
    (name_of(s), s.trim().to_string())
}

/// The stored form of an attachment entry.
pub fn attachment_entry(name: &str, path: &str) -> String {
    let span = folio_core::Span { text: name.to_string(), marks: Default::default(), link: Some(path.to_string()) };
    crate::inline_to_folio(&[span])
}

const PICTURE_EXT: [&str; 6] = ["png", "jpg", "jpeg", "gif", "webp", "bmp"];

/// Whether an address names a picture (by its extension; attachments keep theirs).
pub fn is_picture(addr: &str) -> bool {
    let clean = addr.split(['?', '#']).next().unwrap_or(addr);
    let ext = Path::new(clean).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    PICTURE_EXT.contains(&ext.as_str())
}

/// The picture a card of the gallery has, from the value of the property chosen for it.
pub fn picture_of(v: &Value, ty: PropType) -> Option<String> {
    let items: Vec<String> = match v {
        Value::Array(_) => value::list_of(v),
        other => vec![value::display(other)],
    };
    items.into_iter().map(|s| file_entry(&s).1).find(|a| {
        let a = a.strip_prefix("file://").unwrap_or(a);
        !a.is_empty() && (is_picture(a) || (a.starts_with("http://") || a.starts_with("https://")) && ty != PropType::Files)
    })
}
