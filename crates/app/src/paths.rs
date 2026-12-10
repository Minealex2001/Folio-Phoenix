//! Where the app keeps its own data.
//!
//! Debug builds use `%LOCALAPPDATA%\FolioDev`, release builds
//! `%LOCALAPPDATA%\Folio2`. Nothing is ever read or written under
//! `%APPDATA%\Folio`: that belongs to the old Flutter app and is only
//! touched (read-only) by the v1 importer.

use std::path::{Path, PathBuf};

/// The one constant that decides the data folder name.
pub const DATA_DIR_NAME: &str = if cfg!(debug_assertions) { "FolioDev" } else { "Folio2" };

/// `%LOCALAPPDATA%\<DATA_DIR_NAME>` on Windows, `~/Library/Application Support/<DATA_DIR_NAME>` on
/// macOS, `$XDG_DATA_HOME/<DATA_DIR_NAME>` (default `~/.local/share`) on Linux.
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
    base.map(|b| b.join(DATA_DIR_NAME)).ok_or_else(|| "cannot locate the local application data folder".to_string())
}

/// `<data>\notebooks`
pub fn notebooks_dir(data: &Path) -> PathBuf {
    data.join("notebooks")
}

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
        assert_eq!(d.file_name().unwrap(), DATA_DIR_NAME);
        assert!(DATA_DIR_NAME == "FolioDev" || DATA_DIR_NAME == "Folio2");
        if cfg!(windows) {
            let local = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap());
            assert!(d.starts_with(&local));
            assert!(guard_not_old_app_data(&d).is_ok());
        }
        assert_eq!(cfg!(debug_assertions), DATA_DIR_NAME == "FolioDev");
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
