//! Everything the installer asks of the system, behind one interface so the rest never knows where it runs:
//!
//! - [`windows`] (`#[cfg(windows)]`): the real thing, per user (HKCU, `%LOCALAPPDATA%`), never asking for
//!   administrator rights.
//! - [`fake`] (`FOLIO_SETUP_FAKE=<folder>`, any system): everything inside that folder; the registry and the
//!   shortcuts are text files, so the installer can be tried and tested on Linux.
//!
//! Outside Windows and without `FOLIO_SETUP_FAKE` there is no system: the program says it is for Windows and exits.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::Result;

pub mod fake;
#[cfg(windows)]
pub mod windows;

/// The values of one registry key (only strings and DWORDs are used).
pub type RegValues = BTreeMap<String, RegValue>;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
pub enum RegValue {
    Dword(u32),
    Str(String),
}

impl RegValue {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            RegValue::Str(s) => Some(s),
            RegValue::Dword(_) => None,
        }
    }
}

/// A shortcut (`.lnk`) to make.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shortcut {
    pub target: PathBuf,
    pub working_dir: PathBuf,
    pub description: String,
    /// Icon file and index (`folio.exe`, 0).
    pub icon: PathBuf,
    /// The AppUserModelID, so the shortcut and the running window share one taskbar button. `None`: Windows'
    /// own default for the executable (what Inno Setup's shortcuts did).
    pub app_id: Option<String>,
}

/// How a child program ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    Code(i32),
    /// Still running after the time allowed.
    #[cfg_attr(not(windows), allow(dead_code))]
    TimedOut,
}

pub trait System: Send + Sync {
    /// `%LOCALAPPDATA%` (FOLDERID_LocalAppData).
    fn local_app_data(&self) -> Result<PathBuf>;
    /// The per-user Start menu's Programs folder (FOLDERID_Programs).
    fn start_menu_programs(&self) -> Result<PathBuf>;
    /// The user's desktop (FOLDERID_Desktop).
    fn desktop(&self) -> Result<PathBuf>;
    fn temp_dir(&self) -> PathBuf;
    /// Bytes free for this user on the volume of `path` (or of its nearest existing parent).
    fn free_space(&self, path: &Path) -> Option<u64>;
    /// The drive's name for messages («C:»).
    fn drive_name(&self, path: &Path) -> String {
        drive_of(path)
    }

    /// HKCU values of `key`, or `None` when the key does not exist.
    fn reg_read(&self, key: &str) -> Option<RegValues>;
    /// Creates `key` if needed and sets these values (others are left alone).
    fn reg_write(&self, key: &str, values: &RegValues) -> Result<()>;
    /// Deletes `key` and everything under it (no error if it does not exist).
    fn reg_delete_tree(&self, key: &str) -> Result<()>;
    /// Deletes one value (no error if it does not exist).
    fn reg_delete_value(&self, key: &str, name: &str) -> Result<()>;
    /// Deletes `key` only if it has neither values nor subkeys.
    fn reg_delete_if_empty(&self, key: &str) -> Result<()>;

    fn create_shortcut(&self, lnk: &Path, s: &Shortcut) -> Result<()>;
    /// Tells Explorer that associations and shortcuts changed (`SHChangeNotify`).
    fn notify_shell(&self) {}

    /// Ids of the processes whose executable is inside `dir`.
    fn processes_in(&self, dir: &Path) -> Vec<u32>;
    /// Runs `exe args` without a window and waits at most `timeout`.
    fn run_wait(&self, exe: &Path, args: &[&str], timeout: Duration) -> Result<Exit>;
    /// Starts `exe args` and does not wait (Folio after installing; this program from %TEMP%).
    fn spawn(&self, exe: &Path, args: &[&str]) -> Result<()>;
    /// Opens a folder in the file manager.
    fn open_folder(&self, dir: &Path) -> Result<()>;
    /// Deletes `file` (this program, moved out of the folder it uninstalled) once this process has exited, with a
    /// hidden helper; then `then_dir` if it is empty by then.
    fn delete_after_exit(&self, file: &Path, then_dir: Option<&Path>) -> Result<()>;
    /// «Reducir movimiento» as the system has it (Windows: «Efectos de animación» off).
    fn reduce_motion(&self) -> bool {
        false
    }
}

/// The system for this run: the fake one with `FOLIO_SETUP_FAKE`, Windows' own on Windows, none elsewhere.
pub fn current() -> Option<Box<dyn System>> {
    if let Some(root) = std::env::var_os("FOLIO_SETUP_FAKE").filter(|v| !v.is_empty()) {
        return Some(Box::new(fake::Fake::new(PathBuf::from(root))));
    }
    #[cfg(windows)]
    {
        Some(Box::new(windows::Windows))
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// «C:» for `C:\Users\…`; the first part of the path otherwise.
pub fn drive_of(path: &Path) -> String {
    let s = path.to_string_lossy();
    let b = s.as_bytes();
    if b.len() >= 2 && b[1] == b':' && b[0].is_ascii_alphabetic() {
        return s[..2].to_ascii_uppercase();
    }
    if let Some(rest) = s.strip_prefix(r"\\") {
        // \\server\share
        let mut parts = rest.split('\\');
        if let (Some(a), Some(b)) = (parts.next(), parts.next()) {
            return format!(r"\\{a}\{b}");
        }
    }
    path.components()
        .find_map(|c| match c {
            std::path::Component::Normal(n) => Some(n.to_string_lossy().into_owned()),
            _ => None,
        })
        .unwrap_or_else(|| "/".into())
}

/// The nearest folder of `path` that exists (for free space and permissions).
pub fn existing_ancestor(path: &Path) -> Option<&Path> {
    path.ancestors().find(|p| p.is_dir())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drive_names() {
        assert_eq!(drive_of(Path::new(r"c:\Users\x")), "C:");
        assert_eq!(drive_of(Path::new(r"\\nas\apps\Folio")), r"\\nas\apps");
        assert_eq!(drive_of(Path::new("/tmp/fake/LocalAppData")), "tmp");
    }
}
