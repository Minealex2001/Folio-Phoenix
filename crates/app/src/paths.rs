//! Where the app keeps its own data.
//!
//! The folder name comes from the build identity (`folio_update::identity()`): debug builds use
//! `FolioDev`, Nightly `FolioNightly`, the rest `Folio2`; the one of the
//! Microsoft Store, `FolioStore`. Nothing is ever read or written under
//! `%APPDATA%\Folio`: that belongs to the old Flutter app and is only
//! touched (read-only) by the v1 importer.

use std::path::{Path, PathBuf};

/// The data folder name of this build (from the identity).
pub fn data_dir_name() -> &'static str {
    if folio_update::store::packaged() { folio_update::store::DATA_DIR_NAME } else { folio_update::identity().data_dir_name }
}

/// `%LOCALAPPDATA%\<data_dir_name()>` on Windows, `~/Library/Application Support/<data_dir_name()>` on
/// macOS, `$XDG_DATA_HOME/<data_dir_name()>` (default `~/.local/share`) on Linux.
pub fn data_dir() -> Result<PathBuf, String> {
    let base = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|h| Path::new(&h).join("Library").join("Application Support"))
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".local").join("share")))
    };
    base.map(|b| b.join(data_dir_name())).ok_or_else(|| "cannot locate the local application data folder".to_string())
}

/// `<data>\notebooks`
pub use folio_store::notebooks::notebooks_dir;

/// Never write under `%APPDATA%\Folio` (the old app's data), whatever the
/// caller asked for.
pub fn guard_not_old_app_data(path: &Path) -> Result<(), String> {
    if let Some(roaming) = std::env::var_os("APPDATA") {
        let old = Path::new(&roaming).join("Folio");
        if path.starts_with(&old) {
            return Err(format!("{} is the old app's data folder; refusing to use it", path.display()));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_dir_is_under_local_app_data_with_the_build_specific_name() {
        let d = data_dir().unwrap();
        assert_eq!(d.file_name().unwrap(), data_dir_name());
        assert!(["FolioDev", "FolioNightly", "Folio2"].contains(&data_dir_name()));
        if cfg!(windows) {
            let local = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap());
            assert!(d.starts_with(&local));
            assert!(guard_not_old_app_data(&d).is_ok());
        }
        assert_eq!(cfg!(debug_assertions), data_dir_name() == "FolioDev");
    }

    #[test]
    fn the_old_apps_folder_is_refused() {
        if let Some(roaming) = std::env::var_os("APPDATA") {
            let old = Path::new(&roaming).join("Folio").join("x");
            assert!(guard_not_old_app_data(&old).is_err());
            assert!(guard_not_old_app_data(Path::new("C:\\somewhere\\else")).is_ok());
        }
    }
}
