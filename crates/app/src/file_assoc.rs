//! «Abrir con Folio» for backup files: the `.foliobackup` extension is associated with this executable,
//! so double-clicking a backup opens Folio on the restore flow for it.
//!
//! - Windows: per user under `HKCU\Software\Classes` (no elevation): `<ext>` → ProgID →
//!   `shell\open\command` = `"<exe>" "%1"`, type name «Copia de seguridad de Folio». No `DefaultIcon`:
//!   the executable carries no icon resource yet. Done at startup when missing or broken (see
//!   [`decide`]), then `SHChangeNotify` tells Explorer.
//! - macOS: nothing to do at run time. The bundle's `Info.plist` must declare the type
//!   (`CFBundleDocumentTypes` + an exported UTI for `foliobackup`); the OS then delivers the file as an
//!   "open URLs" event, which `main.rs` already forwards (`Application::on_open_urls`).
//! - Linux: nothing to do at run time. The package must install a `.desktop` file with
//!   `MimeType=application/x-folio-backup;` and `Exec=folio %f`, plus a shared-mime-info XML that maps
//!   `*.foliobackup` to that type. The path then arrives on the command line.
//!
//! Tests set `FOLIO_TEST_ASSOC_EXT` (e.g. `.foliobackuptest`): every name changes, so the real
//! association is never touched.

use std::path::{Path, PathBuf};

/// The extension handled, with its dot.
pub fn extension() -> String {
    match std::env::var("FOLIO_TEST_ASSOC_EXT") {
        Ok(e) if e.starts_with('.') && e.len() > 1 && !e.contains(['\\', '/']) => e,
        _ => format!(".{}", folio_store::backup::BACKUP_EXT),
    }
}

/// The ProgID of this build: release and debug builds never share one.
pub fn prog_id() -> String {
    if std::env::var_os("FOLIO_TEST_ASSOC_EXT").is_some() {
        "Folio.Backup.Test".into()
    } else if cfg!(debug_assertions) {
        DEV_PROG_ID.into()
    } else {
        RELEASE_PROG_ID.into()
    }
}

const RELEASE_PROG_ID: &str = "Folio.Backup";
const DEV_PROG_ID: &str = "Folio.Backup.Dev";

/// Whether a command-line argument is a backup to open (by extension: the real one or the test one).
pub fn backup_arg(arg: &str) -> Option<PathBuf> {
    let p = Path::new(arg);
    let ext = p.extension()?.to_str()?.to_ascii_lowercase();
    let ok = ext == folio_store::backup::BACKUP_EXT || extension().trim_start_matches('.').eq_ignore_ascii_case(&ext);
    (ok && !arg.starts_with('-')).then(|| std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf()))
}

/// Backup files waiting for the restore flow (command line, a second launch, the OS's open event).
static PENDING: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

/// Ask the app to open this backup as soon as it can (after the notebook picker / unlock).
pub fn queue_open(p: PathBuf) {
    PENDING.lock().unwrap_or_else(|e| e.into_inner()).push(p);
}

/// The waiting backups (emptied).
pub fn take_pending() -> Vec<PathBuf> {
    std::mem::take(&mut *PENDING.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Whether something waits (cheap, for the app's tick).
pub fn has_pending() -> bool {
    !PENDING.lock().unwrap_or_else(|e| e.into_inner()).is_empty()
}

/// The command Explorer runs.
pub fn open_command(exe: &Path) -> String {
    format!("\"{}\" \"%1\"", exe.display())
}

/// Registry values to write: (subkey under `Software\Classes`, value name (`""` = the default value), data).
/// As Microsoft's «File Types» page asks, the ProgID is also listed under the extension's `OpenWithProgids`.
pub fn registry_values(ext: &str, prog_id: &str, exe: &Path) -> Vec<(String, String, String)> {
    let name = if prog_id == DEV_PROG_ID { "Copia de seguridad de Folio (desarrollo)" } else { "Copia de seguridad de Folio" };
    vec![
        (ext.to_string(), String::new(), prog_id.to_string()),
        (format!("{ext}\\OpenWithProgids"), prog_id.to_string(), String::new()),
        (prog_id.to_string(), String::new(), name.to_string()),
        (format!("{prog_id}\\shell\\open\\command"), String::new(), open_command(exe)),
    ]
}

/// The executable named in a `shell\open\command` value.
pub fn exe_of_command(cmd: &str) -> Option<PathBuf> {
    let cmd = cmd.trim();
    let exe = match cmd.strip_prefix('"') {
        Some(rest) => &rest[..rest.find('"')?],
        None => cmd.split_whitespace().next()?,
    };
    (!exe.is_empty()).then(|| PathBuf::from(exe))
}

/// What the registry says now about the extension.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Current {
    /// The ProgID the extension points to.
    pub prog_id: Option<String>,
    /// That ProgID's open command.
    pub command: Option<String>,
}

/// Whether this build should (re)write the association.
///
/// Rule: take it when nobody has it, or when the one who has it points to an executable that no longer
/// exists. Never take it from another Folio executable that still exists, with one exception: a release
/// build takes it from a development build (the installed app is what a double-click should open; a dev
/// build is a working copy). A dev build never takes it from a release one.
pub fn decide(cur: &Current, ours: &str, our_cmd: &str, exists: impl Fn(&Path) -> bool) -> bool {
    let Some(pid) = cur.prog_id.as_deref().filter(|p| !p.is_empty()) else { return true };
    let target_alive = cur.command.as_deref().and_then(exe_of_command).is_some_and(|e| exists(&e));
    if pid == ours {
        let same = cur.command.as_deref().is_some_and(|c| c.eq_ignore_ascii_case(our_cmd));
        return !same && !target_alive;
    }
    if !target_alive {
        return true;
    }
    ours == RELEASE_PROG_ID && pid == DEV_PROG_ID
}

/// Register at startup when needed. Never fails loudly: an association is a convenience.
pub fn ensure_registered() {
    let Ok(exe) = std::env::current_exe() else { return };
    let (ext, pid) = (extension(), prog_id());
    let cur = sys::read(&ext);
    let cmd = open_command(&exe);
    if !decide(&cur, &pid, &cmd, |p| p.is_file()) {
        return;
    }
    match sys::write(&registry_values(&ext, &pid, &exe)) {
        Ok(()) => eprintln!("[folio] {ext} files now open with {}", exe.display()),
        Err(e) => eprintln!("[folio] could not associate {ext} files: {e}"),
    }
}

#[cfg(windows)]
mod sys {
    use super::Current;
    use crate::instance::wide;
    use windows_sys::Win32::System::Registry::*;
    use windows_sys::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};

    fn classes(sub: &str) -> Vec<u16> {
        wide(&format!("Software\\Classes\\{sub}"))
    }

    fn read_default(sub: &str) -> Option<String> {
        let key = classes(sub);
        let mut buf = vec![0u16; 2048];
        let mut bytes = (buf.len() * 2) as u32;
        // SAFETY: null-terminated key name, no value name (the default value), a buffer of `bytes` bytes.
        let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), std::ptr::null(), RRF_RT_REG_SZ, std::ptr::null_mut(), buf.as_mut_ptr().cast(), &mut bytes) };
        if r != 0 {
            return None;
        }
        let n = (bytes as usize / 2).saturating_sub(1);
        Some(String::from_utf16_lossy(&buf[..n.min(buf.len())]))
    }

    pub fn read(ext: &str) -> Current {
        let prog_id = read_default(ext);
        let command = prog_id.as_deref().and_then(|p| read_default(&format!("{p}\\shell\\open\\command")));
        Current { prog_id, command }
    }

    pub fn write(values: &[(String, String, String)]) -> Result<(), String> {
        for (sub, name, value) in values {
            let key = classes(sub);
            let data = wide(value);
            let name_w = wide(name);
            let name_ptr = if name.is_empty() { std::ptr::null() } else { name_w.as_ptr() };
            let mut h: HKEY = std::ptr::null_mut();
            // SAFETY: creating/opening a key under HKCU with a null-terminated name; `h` is closed below.
            let r = unsafe { RegCreateKeyExW(HKEY_CURRENT_USER, key.as_ptr(), 0, std::ptr::null(), 0, KEY_SET_VALUE, std::ptr::null(), &mut h, std::ptr::null_mut()) };
            if r != 0 {
                return Err(format!("{sub}: error {r}"));
            }
            // SAFETY: an open key; REG_SZ data with its terminator, size in bytes.
            let r = unsafe { RegSetValueExW(h, name_ptr, 0, REG_SZ, data.as_ptr().cast(), (data.len() * 2) as u32) };
            // SAFETY: the key opened above.
            unsafe { RegCloseKey(h) };
            if r != 0 {
                return Err(format!("{sub}: error {r}"));
            }
        }
        // SAFETY: documented call with no item pointers for SHCNE_ASSOCCHANGED.
        unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST, std::ptr::null(), std::ptr::null()) };
        Ok(())
    }
}

#[cfg(not(windows))]
mod sys {
    use super::Current;
    // macOS and Linux register file types at install time (see the module docs).
    pub fn read(_: &str) -> Current {
        Current { prog_id: Some("installed-by-package".into()), command: None }
    }
    pub fn write(_: &[(String, String, String)]) -> Result<(), String> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_point_the_extension_at_this_executable() {
        let exe = PathBuf::from(r"C:\Program Files\Folio\folio.exe");
        let v = registry_values(".foliobackup", "Folio.Backup", &exe);
        let s = |a: &str, b: &str, c: &str| (a.to_string(), b.to_string(), c.to_string());
        assert_eq!(v[0], s(".foliobackup", "", "Folio.Backup"));
        assert_eq!(v[1], s(".foliobackup\\OpenWithProgids", "Folio.Backup", ""));
        assert_eq!(v[2], s("Folio.Backup", "", "Copia de seguridad de Folio"));
        assert_eq!(v[3], s("Folio.Backup\\shell\\open\\command", "", r#""C:\Program Files\Folio\folio.exe" "%1""#));
        assert_eq!(exe_of_command(&v[3].2), Some(exe));
        assert_eq!(exe_of_command("C:\\a.exe %1"), Some(PathBuf::from("C:\\a.exe")));
    }

    #[test]
    fn who_gets_the_association() {
        let ours = r#""C:\new\folio.exe" "%1""#;
        let alive = |p: &Path| p.to_string_lossy().contains("alive");
        let cur = |pid: Option<&str>, cmd: Option<&str>| Current { prog_id: pid.map(Into::into), command: cmd.map(Into::into) };
        assert!(decide(&cur(None, None), "Folio.Backup", ours, alive), "nobody has it");
        assert!(!decide(&cur(Some("Folio.Backup"), Some(ours)), "Folio.Backup", ours, alive), "already ours");
        assert!(decide(&cur(Some("Folio.Backup"), Some(r#""C:\gone\folio.exe" "%1""#)), "Folio.Backup", ours, alive), "broken: repaired");
        assert!(!decide(&cur(Some("Folio.Backup"), Some(r#""C:\alive\folio.exe" "%1""#)), "Folio.Backup", ours, alive), "another copy that exists keeps it");
        assert!(!decide(&cur(Some("Folio.Backup"), Some(r#""C:\alive\folio.exe" "%1""#)), DEV_PROG_ID, ours, alive), "dev never takes it from release");
        assert!(decide(&cur(Some(DEV_PROG_ID), Some(r#""C:\alive\folio.exe" "%1""#)), "Folio.Backup", ours, alive), "release takes it from dev");
        assert!(decide(&cur(Some("Other.App"), Some(r#""C:\gone\x.exe" "%1""#)), DEV_PROG_ID, ours, alive));
        assert!(!decide(&cur(Some("Other.App"), Some(r#""C:\alive\x.exe" "%1""#)), DEV_PROG_ID, ours, alive));
    }

    #[test]
    fn backup_paths_on_the_command_line() {
        assert!(backup_arg(r"C:\x\Mi libreta 2026-12-10 14-30-00.foliobackup").is_some());
        assert!(backup_arg("copia.FOLIOBACKUP").is_some());
        assert!(backup_arg("notas.zip").is_none());
        assert!(backup_arg("--data-dir").is_none());
        assert!(backup_arg("sin-extension").is_none());
        assert!(backup_arg("copia.foliobackup").unwrap().is_absolute());
    }
}
