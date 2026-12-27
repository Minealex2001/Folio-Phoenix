//! The icon of a page or a callout: an emoji or a letter or two, or a picture of the notebook
//! (`attachments/…`). The Folio before this one wrote `custom_icon:<id>` for its own.

/// It names a picture: it is never to be written as text.
pub fn is_picture(icon: &str) -> bool {
    let i = icon.trim();
    i.starts_with("attachments/") || i.starts_with("custom_icon:")
}

/// The icon where only text goes: nothing for a picture.
pub fn text(icon: Option<&str>) -> Option<&str> {
    icon.map(str::trim).filter(|i| !i.is_empty() && !is_picture(i))
}

/// «🚀 Title», or the title alone.
pub fn named(icon: Option<&str>, title: &str) -> String {
    match text(icon) {
        Some(i) => format!("{i} {title}"),
        None => title.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_not_text() {
        assert_eq!(named(Some("🚀"), "A"), "🚀 A");
        for i in [None, Some(""), Some("attachments/ab.png"), Some("custom_icon:1-2")] {
            assert_eq!(named(i, "A"), "A");
        }
    }
}
