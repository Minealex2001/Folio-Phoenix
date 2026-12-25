//! Per-notebook choices that `notebook.json` does not carry (the icon picked in the create
//! flow), kept in a one-word sidecar file so the existing metadata writer is untouched.

use std::path::Path;

/// Icons offered when creating a notebook, in the order of the picker (keys of `IconName`).
pub const ICONS: [&str; 12] =
    ["leaf", "book-open", "folder", "star", "rocket", "feather", "sparkles", "target", "zap", "layers", "house", "file-text"];

/// The default icon.
pub const DEFAULT_ICON: &str = "leaf";

const FILE: &str = "icon.txt";

/// Remember the icon of the notebook in `dir` (ignored if it is not one of [`ICONS`]).
pub fn set_icon(dir: &Path, icon: &str) {
    if ICONS.contains(&icon) {
        if let Err(e) = folio_store::fs::write(dir.join(FILE), icon) {
            crate::diag::warn("notebook: could not save the notebook icon", &[("dir", dir.into()), ("error", crate::diag::err(&e))]);
        }
    }
}

/// The icon of the notebook in `dir` (the default when none was set).
pub fn icon(dir: &Path) -> &'static str {
    let raw = folio_store::fs::read_to_string(dir.join(FILE)).unwrap_or_default();
    ICONS.iter().copied().find(|i| *i == raw.trim()).unwrap_or(DEFAULT_ICON)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_round_trips_and_falls_back() {
        let d = tempfile::TempDir::new().unwrap();
        assert_eq!(icon(d.path()), "leaf");
        set_icon(d.path(), "rocket");
        assert_eq!(icon(d.path()), "rocket");
        set_icon(d.path(), "../../etc/passwd");
        assert_eq!(icon(d.path()), "rocket");
        folio_store::fs::write(d.path().join("icon.txt"), "garbage").unwrap();
        assert_eq!(icon(d.path()), "leaf");
    }
}
