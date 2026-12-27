//! Folio as the Microsoft Store installs it: an MSIX package (`deploy/msix`, docs/MICROSOFT_STORE.md). There Windows
//! updates it, its folder cannot be written and what it writes in AppData and in the registry is only its own.

use std::sync::OnceLock;

/// The data folder of the packaged Folio. Its own name on purpose: over the folder of a Folio installed apart, Windows
/// would change its notebooks in place and put SQLite's `-wal` in the package's private folder
/// (https://learn.microsoft.com/windows/msix/desktop/flexible-virtualization).
pub const DATA_DIR_NAME: &str = "FolioStore";

/// Where the Store tells and installs what is new.
pub const UPDATES_URL: &str = "ms-windows-store://downloadsandupdates";

/// Whether this process runs from a package.
pub fn packaged() -> bool {
    static P: OnceLock<bool> = OnceLock::new();
    *P.get_or_init(look)
}

#[cfg(windows)]
fn look() -> bool {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentPackageFullName(len: *mut u32, name: *mut u16) -> i32;
    }
    // «The process has no package identity» is another code (APPMODEL_ERROR_NO_PACKAGE).
    const ERROR_INSUFFICIENT_BUFFER: i32 = 122;
    let mut len = 0;
    // SAFETY: a length of zero and no buffer: it only says how long the name is.
    unsafe { GetCurrentPackageFullName(&mut len, std::ptr::null_mut()) == ERROR_INSUFFICIENT_BUFFER }
}

#[cfg(not(windows))]
fn look() -> bool {
    false
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_tests_are_not_a_package() {
        assert!(!super::packaged());
        assert_ne!(super::DATA_DIR_NAME, crate::identity().data_dir_name);
    }
}
