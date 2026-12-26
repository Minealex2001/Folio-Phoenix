//! «Abrir con Folio» for backup files: the `.foliobackup` extension is associated with this executable,
//! so double-clicking a backup opens Folio on the restore flow for it.
//!
//! - Windows: per user under `HKCU\Software\Classes` (no elevation): `<ext>` → ProgID →
//!   `shell\open\command` = `"<exe>" "%1"`, type name «Copia de seguridad de Folio», and `DefaultIcon` =
//!   the executable's first icon (`crates/app/build.rs`). Done at startup when missing or broken (see
//!   [`decide`]), then `SHChangeNotify` tells Explorer.
//! - macOS: nothing to do at run time. The bundle's `Info.plist` must declare the type
//!   (`CFBundleDocumentTypes` + an exported UTI for `foliobackup`); the OS then delivers the file as an
//!   "open URLs" event, which `main.rs` already forwards (`Application::on_open_urls`).
//! - Linux: a desktop entry (`Exec="<exe>" %u`, `MimeType=application/x-foliobackup;x-scheme-handler/folio;`) in
//!   `$XDG_DATA_HOME/applications` and a shared-mime-info package mapping `*.foliobackup` to that type in
//!   `$XDG_DATA_HOME/mime/packages`, then `update-mime-database` and `update-desktop-database` when
//!   installed (freedesktop Desktop Entry Specification 1.5, «The Exec key»; Shared MIME-info Database
//!   0.21). `tools/linux/install.sh` writes the same files; doing it here too is what makes the AppImage
//!   work, which installs nothing (inside one, the program to name is `$APPIMAGE`, not the mounted
//!   executable). The file manager starts Folio with the path; a running Folio receives it through
//!   `instance.rs`'s socket.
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
    } else {
        folio_update::identity().prog_id.into()
    }
}

use folio_update::channel::identity_of;
use folio_update::Edition;

/// The edition a ProgID belongs to (the test one belongs to none).
fn edition_of(prog_id: &str) -> Option<Edition> {
    [Edition::Main, Edition::Nightly, Edition::Dev].into_iter().find(|e| identity_of(*e).prog_id == prog_id)
}

/// Who may take the association from whom: Folio over Nightly over development builds.
fn rank(prog_id: &str) -> u8 {
    match edition_of(prog_id) {
        Some(Edition::Main) => 3,
        Some(Edition::Nightly) => 2,
        Some(Edition::Dev) => 1,
        None => 0,
    }
}

/// The app's display name for a ProgID («Folio», «Folio Nightly», «Folio (desarrollo)»).
fn app_name_of(prog_id: &str) -> &'static str {
    identity_of(edition_of(prog_id).unwrap_or(Edition::Dev)).display_name
}

/// Whether a command-line argument is a backup to open (by extension: the real one or the test one).
pub fn backup_arg(arg: &str) -> Option<PathBuf> {
    // (a file manager may hand over the file as an address)
    let from_url = arg.get(..7).filter(|p| p.eq_ignore_ascii_case("file://")).and_then(|_| crate::shell::file_url_path(arg));
    let p = from_url.as_deref().unwrap_or(Path::new(arg));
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

/// The command the file manager runs: `"<exe>" "%1"` for Explorer, `"<exe>" %u` in a desktop entry.
pub fn open_command(exe: &Path) -> String {
    if cfg!(any(windows, target_os = "macos")) { explorer_command(exe) } else { linux::exec(exe) }
}

/// Explorer's form of the open command.
pub fn explorer_command(exe: &Path) -> String {
    format!("\"{}\" \"%1\"", exe.display())
}

/// Registry values to write: (subkey under `Software\Classes`, value name (`""` = the default value), data).
/// As Microsoft's «File Types» page asks, the ProgID is also listed under the extension's `OpenWithProgids`.
pub fn registry_values(ext: &str, prog_id: &str, exe: &Path) -> Vec<(String, String, String)> {
    let name = folio_i18n::tr!("data-notebooks-assoc-type", app = app_name_of(prog_id));
    vec![
        (ext.to_string(), String::new(), prog_id.to_string()),
        (format!("{ext}\\OpenWithProgids"), prog_id.to_string(), String::new()),
        (prog_id.to_string(), String::new(), name.to_string()),
        (format!("{prog_id}\\shell\\open\\command"), String::new(), open_command(exe)),
        // The executable's icon resource 1 (crates/app/build.rs), «path,index» (unquoted, as in Microsoft's «DefaultIcon» examples).
        (format!("{prog_id}\\DefaultIcon"), String::new(), format!("{},0", exe.display())),
    ]
}

/// The scheme of the addresses that open Folio on a page (`deep_link.rs`).
#[cfg(windows)]
pub fn scheme() -> &'static str {
    if std::env::var_os("FOLIO_TEST_ASSOC_EXT").is_some() { "foliotest" } else { "folio" }
}

/// The scheme in the registry, as Microsoft's «Registering an Application to a URI Scheme» asks: the key has a
/// `URL Protocol` value. `ProgId` is ours: who wrote it (see [`decide`]).
pub fn scheme_values(scheme: &str, prog_id: &str, exe: &Path) -> Vec<(String, String, String)> {
    vec![
        (scheme.to_string(), String::new(), format!("URL:{}", app_name_of(prog_id))),
        (scheme.to_string(), "URL Protocol".into(), String::new()),
        (scheme.to_string(), SCHEME_OWNER.into(), prog_id.to_string()),
        (format!("{scheme}\\shell\\open\\command"), String::new(), explorer_command(exe)),
        (format!("{scheme}\\DefaultIcon"), String::new(), format!("{},0", exe.display())),
    ]
}

const SCHEME_OWNER: &str = "ProgId";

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
/// exists. Never take it from another Folio executable that still exists, with one exception: a more
/// important edition takes it from a less important one (Folio over Folio Nightly over a development
/// build: the installed app is what a double-click should open). Nightly and dev builds never take it
/// from Folio, and a dev build never from Nightly.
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
    edition_of(pid).is_some() && rank(ours) > rank(pid)
}

/// Register at startup when needed. Never fails loudly: an association is a convenience.
pub fn ensure_registered() {
    // (the package of the Microsoft Store declares them in its manifest)
    if folio_update::store::packaged() {
        return;
    }
    let Some(exe) = program_path() else { return };
    let (ext, pid) = (extension(), prog_id());
    // (on Linux the launcher declares both, and on macOS the bundle)
    #[cfg(windows)]
    {
        let values = scheme_values(scheme(), &pid, &exe);
        if decide(&sys::read_scheme(scheme()), &pid, &values[3].2, |p| p.is_file()) {
            match sys::write(&values) {
                Ok(()) => crate::diag::info("system: folio:// links open Folio", &[("program", exe.as_path().into())]),
                Err(e) => crate::diag::warn("system: could not register folio:// links", &[("error", crate::diag::err(&e))]),
            }
        }
    }
    let cur = sys::read(&ext);
    let values = registry_values(&ext, &pid, &exe);
    if !decide(&cur, &pid, &values[3].2, |p| p.is_file()) {
        return;
    }
    match sys::write(&values) {
        Ok(()) => crate::diag::info("system: backup extension associated with Folio", &[("extension", crate::diag::text(&ext)), ("program", exe.as_path().into())]),
        Err(e) => crate::diag::warn("system: could not associate the backup extension", &[("extension", crate::diag::text(&ext)), ("program", exe.as_path().into()), ("error", crate::diag::err(&e))]),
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
        read_value(sub, "")
    }

    fn read_value(sub: &str, name: &str) -> Option<String> {
        let key = classes(sub);
        let name_w = wide(name);
        let name_ptr = if name.is_empty() { std::ptr::null() } else { name_w.as_ptr() };
        let mut buf = vec![0u16; 2048];
        let mut bytes = (buf.len() * 2) as u32;
        // SAFETY: null-terminated key and value names (none: the default value), a buffer of `bytes` bytes.
        let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name_ptr, RRF_RT_REG_SZ, std::ptr::null_mut(), buf.as_mut_ptr().cast(), &mut bytes) };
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

    pub fn read_scheme(scheme: &str) -> Current {
        Current { prog_id: read_value(scheme, super::SCHEME_OWNER), command: read_default(&format!("{scheme}\\shell\\open\\command")) }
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

#[cfg(target_os = "macos")]
mod sys {
    use super::Current;
    // The bundle's Info.plist declares the type; Launch Services reads it (see the module docs).
    pub fn read(_: &str) -> Current {
        Current { prog_id: Some("installed-by-package".into()), command: None }
    }
    pub fn write(_: &[(String, String, String)]) -> Result<(), String> {
        Ok(())
    }
    pub fn exe() -> Option<std::path::PathBuf> {
        std::env::current_exe().ok()
    }
}

#[cfg(target_arch = "wasm32")]
mod sys {
    use super::Current;
    pub fn read(_: &str) -> Current {
        Current { prog_id: None, command: None }
    }
    pub fn write(_: &[(String, String, String)]) -> Result<(), String> {
        Ok(())
    }
    pub fn exe() -> Option<std::path::PathBuf> {
        None
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
mod sys {
    use super::{Current, linux};
    use std::path::PathBuf;

    fn data_home() -> Option<PathBuf> {
        std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()).map(PathBuf::from).or_else(|| dirs::home_dir().map(|h| h.join(".local").join("share")))
    }

    /// The desktop entry this build owns (its name is the «ProgID»).
    pub fn read(ext: &str) -> Current {
        let id = linux::desktop_id(&super::prog_id());
        let Some(path) = data_home().map(|d| d.join("applications").join(&id)) else { return Current { prog_id: None, command: None } };
        match std::fs::read_to_string(&path) {
            Ok(text) if linux::handles(&text, &linux::mime_type(ext)) && linux::handles(&text, &linux::scheme_type(&linux::mime_type(ext))) => Current { prog_id: Some(super::prog_id()), command: linux::exec_of(&text) },
            _ => Current { prog_id: None, command: None },
        }
    }

    /// `values` are `registry_values`: the extension, the ProgID, its name and its open command.
    pub fn write(values: &[(String, String, String)]) -> Result<(), String> {
        let (ext, pid, name, cmd) = (&values[0].0, &values[2].0, &values[2].2, &values[3].2);
        let data = data_home().ok_or("no home folder")?;
        let (apps, mime) = (data.join("applications"), data.join("mime"));
        let packages = mime.join("packages");
        std::fs::create_dir_all(&apps).and_then(|_| std::fs::create_dir_all(&packages)).map_err(|e| e.to_string())?;
        let mt = linux::mime_type(ext);
        let app_name = super::app_name_of(pid);
        std::fs::write(apps.join(linux::desktop_id(pid)), linux::desktop_entry(app_name, cmd, &mt)).map_err(|e| e.to_string())?;
        std::fs::write(packages.join(linux::mime_package(pid)), linux::mime_xml(ext, &mt, name)).map_err(|e| e.to_string())?;
        // Both tools come with the desktop (shared-mime-info, desktop-file-utils); without them the files
        // still count the next time the caches are rebuilt.
        let run = |cmd: &str, dir: &std::path::Path| {
            let _ = std::process::Command::new(cmd).arg(dir).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status();
        };
        run("update-mime-database", &mime);
        run("update-desktop-database", &apps);
        Ok(())
    }

    /// The program a double-click should start: the AppImage itself when running from one.
    pub fn exe() -> Option<PathBuf> {
        linux::program(std::env::var_os("APPIMAGE").map(PathBuf::from), std::env::current_exe().ok())
    }
}

#[cfg(windows)]
mod sys_exe {
    pub fn exe() -> Option<std::path::PathBuf> {
        std::env::current_exe().ok()
    }
}
#[cfg(windows)]
use sys_exe::exe as program_path;
#[cfg(not(windows))]
use sys::exe as program_path;

/// The freedesktop files (Linux and other freedesktop systems). Pure text: tested everywhere.
#[cfg_attr(any(windows, target_os = "macos"), allow(dead_code))]
pub mod linux {
    use std::path::PathBuf;

    /// `Folio.Backup` → `folio.desktop`; `Folio.Backup.Nightly` → `folio-nightly.desktop`; `Folio.Backup.Dev` → `folio-dev.desktop`; the test ProgID →
    /// `folio-test.desktop`. The release name is the one `tools/linux/install.sh` uses.
    pub fn desktop_id(prog_id: &str) -> String {
        format!("{}.desktop", stem(prog_id))
    }

    pub fn mime_package(prog_id: &str) -> String {
        format!("{}.xml", stem(prog_id))
    }

    fn stem(prog_id: &str) -> String {
        match prog_id.strip_prefix("Folio.Backup").unwrap_or(prog_id) {
            "" => "folio".into(),
            rest => format!("folio-{}", rest.trim_start_matches('.').to_ascii_lowercase()),
        }
    }

    /// `.foliobackup` → `application/x-foliobackup` (the type `tools/linux/folio-mime.xml` declares).
    pub fn mime_type(ext: &str) -> String {
        format!("application/x-{}", ext.trim_start_matches('.').to_ascii_lowercase())
    }

    /// The type of the `folio://` addresses («x-scheme-handler», Shared MIME-info Database 0.21).
    /// It goes with the file type, so that a test's entry never offers to open the real addresses.
    pub fn scheme_type(mime: &str) -> String {
        let test = mime.strip_prefix("application/x-") != Some(folio_store::backup::BACKUP_EXT);
        format!("x-scheme-handler/{}", if test { "foliotest" } else { "folio" })
    }

    /// The Exec value: the program quoted (spaces in the AppImage's folder), `%u` for one file or address (with
    /// `%f` the desktop does not hand over addresses).
    pub fn exec(exe: &std::path::Path) -> String {
        let p = exe.to_string_lossy();
        let q: String = p.chars().flat_map(|c| if matches!(c, '"' | '`' | '$' | '\\') { vec!['\\', c] } else { vec![c] }).collect();
        format!("\"{q}\" %u")
    }

    /// The launcher (the same as `tools/linux/folio.desktop`, with this program in `Exec`).
    pub fn desktop_entry(app_name: &str, exec: &str, mime: &str) -> String {
        let comment = folio_i18n::tr!("data-notebooks-assoc-comment");
        format!(
            "[Desktop Entry]\nType=Application\nName={app_name}\nComment={comment}\nExec={exec}\nIcon=folio\nTerminal=false\nCategories=Office;\nMimeType={mime};{};\nStartupWMClass=folio\n",
            scheme_type(mime)
        )
    }

    pub fn mime_xml(ext: &str, mime: &str, name: &str) -> String {
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<mime-info xmlns=\"http://www.freedesktop.org/standards/shared-mime-info\">\n  <mime-type type=\"{mime}\">\n    <comment>{name}</comment>\n    <glob pattern=\"*{ext}\"/>\n  </mime-type>\n</mime-info>\n"
        )
    }

    /// The Exec line of an entry, as written (`"<exe>" %u` or `<exe> %u`).
    pub fn exec_of(entry: &str) -> Option<String> {
        entry.lines().find_map(|l| l.strip_prefix("Exec=")).map(|s| s.trim().to_string())
    }

    /// Whether an entry declares `mime`.
    pub fn handles(entry: &str, mime: &str) -> bool {
        entry.lines().filter_map(|l| l.strip_prefix("MimeType=")).any(|v| v.split(';').any(|m| m.trim() == mime))
    }

    /// The AppImage when Folio runs from one (`$APPIMAGE`, set by its runtime), else this executable.
    pub fn program(appimage: Option<PathBuf>, exe: Option<PathBuf>) -> Option<PathBuf> {
        appimage.filter(|p| p.is_absolute() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("appimage"))).or(exe)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    #[test]
    fn values_point_the_extension_at_this_executable() {
        let exe = PathBuf::from(r"C:\Program Files\Folio\folio.exe");
        let v = registry_values(".foliobackup", "Folio.Backup", &exe);
        let s = |a: &str, b: &str, c: &str| (a.to_string(), b.to_string(), c.to_string());
        assert_eq!(v[0], s(".foliobackup", "", "Folio.Backup"));
        assert_eq!(v[1], s(".foliobackup\\OpenWithProgids", "Folio.Backup", ""));
        assert_eq!(v[2], s("Folio.Backup", "", "Copia de seguridad de Folio"));
        assert_eq!(v[3], s("Folio.Backup\\shell\\open\\command", "", &open_command(&exe)));
        assert_eq!(v[4], s("Folio.Backup\\DefaultIcon", "", r"C:\Program Files\Folio\folio.exe,0"));
        assert_eq!(explorer_command(&exe), r#""C:\Program Files\Folio\folio.exe" "%1""#);
        assert_eq!(exe_of_command(&explorer_command(&exe)), Some(exe.clone()));
        assert_eq!(exe_of_command("C:\\a.exe %1"), Some(PathBuf::from("C:\\a.exe")));
    }

    #[test]
    fn the_desktop_entry_and_mime_type_open_backups_with_this_program() {
        assert_eq!(linux::desktop_id("Folio.Backup"), "folio.desktop", "the name tools/linux/install.sh uses");
        assert_eq!(linux::desktop_id("Folio.Backup.Dev"), "folio-dev.desktop");
        assert_eq!(linux::desktop_id("Folio.Backup.Nightly"), "folio-nightly.desktop");
        assert_eq!(linux::mime_package("Folio.Backup.Nightly"), "folio-nightly.xml");
        assert_eq!(linux::desktop_id("Folio.Backup.Test"), "folio-test.desktop");
        assert_eq!(linux::mime_type(".foliobackup"), "application/x-foliobackup");
        let exe = PathBuf::from("/home/ana/Descargas/Folio x86_64.AppImage");
        let exec = linux::exec(&exe);
        assert_eq!(exec, r#""/home/ana/Descargas/Folio x86_64.AppImage" %u"#);
        assert_eq!(linux::exec(Path::new("/tmp/a$b")), r#""/tmp/a\$b" %u"#);
        let entry = linux::desktop_entry("Folio", &exec, "application/x-foliobackup");
        assert!(linux::handles(&entry, "application/x-foliobackup") && linux::handles(&entry, "x-scheme-handler/folio"));
        assert!(!linux::handles(&entry, "application/zip"));
        assert_eq!(linux::exec_of(&entry).as_deref(), Some(exec.as_str()));
        assert_eq!(exe_of_command(&exec), Some(exe.clone()));
        // the file installed by the package reads the same way
        let shipped = include_str!("../../../tools/linux/folio.desktop");
        assert!(linux::handles(shipped, "application/x-foliobackup") && linux::handles(shipped, "x-scheme-handler/folio"));
        assert!(linux::exec_of(shipped).unwrap().ends_with(" %u"));
        assert_eq!(exe_of_command(&linux::exec_of(shipped).unwrap()), Some(PathBuf::from("folio")));
        let xml = linux::mime_xml(".foliobackup", "application/x-foliobackup", "Copia de seguridad de Folio");
        assert!(xml.contains(r#"<mime-type type="application/x-foliobackup">"#) && xml.contains(r#"<glob pattern="*.foliobackup"/>"#));
        // from an AppImage, the AppImage is the program; otherwise this executable (Unix paths:
        // on Windows "/home/..." is not absolute, so this part only runs on Unix)
        if cfg!(unix) {
            let me = PathBuf::from("/opt/folio/folio");
            assert_eq!(linux::program(Some(exe.clone()), Some(me.clone())), Some(exe));
            assert_eq!(linux::program(Some("rel.AppImage".into()), Some(me.clone())), Some(me.clone()));
            assert_eq!(linux::program(None, Some(me.clone())), Some(me));
        }
    }

    /// Linux: the association is written under `XDG_DATA_HOME` and read back as ours; a second run
    /// leaves it alone. Uses the test extension and a temporary data home: nothing real is touched.
    #[test]
    #[cfg(all(unix, not(target_os = "macos")))]
    fn linux_registration_writes_the_entry_once() {
        let _g = crate::file_assoc::tests::ENV.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        // SAFETY: tests that read these variables hold ENV.
        unsafe {
            std::env::set_var("XDG_DATA_HOME", dir.path());
            std::env::set_var("FOLIO_TEST_ASSOC_EXT", ".foliobackuptest");
        }
        assert_eq!(sys::read(&extension()).prog_id, None);
        ensure_registered();
        let entry = std::fs::read_to_string(dir.path().join("applications/folio-test.desktop")).unwrap();
        assert!(linux::handles(&entry, "application/x-foliobackuptest"));
        let exe = std::env::current_exe().unwrap();
        assert_eq!(linux::exec_of(&entry), Some(linux::exec(&exe)));
        assert!(std::fs::read_to_string(dir.path().join("mime/packages/folio-test.xml")).unwrap().contains("*.foliobackuptest"));
        let cur = sys::read(&extension());
        assert_eq!(cur.prog_id.as_deref(), Some("Folio.Backup.Test"));
        assert!(!decide(&cur, &prog_id(), &open_command(&exe), |p| p.is_file()), "already ours: not written again");
        unsafe {
            std::env::remove_var("XDG_DATA_HOME");
            std::env::remove_var("FOLIO_TEST_ASSOC_EXT");
        }
    }

    /// Serialises the tests that change process environment variables.
    pub static ENV: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn the_scheme_opens_with_this_executable() {
        let exe = PathBuf::from(r"C:\Program Files\Folio\folio.exe");
        let v = scheme_values("folio", "Folio.Backup.Nightly", &exe);
        assert_eq!(v[0].2, "URL:Folio Nightly");
        assert!(v.iter().any(|(k, n, d)| k == "folio" && n == "URL Protocol" && d.is_empty()));
        assert_eq!(v[3], (r"folio\shell\open\command".into(), String::new(), explorer_command(&exe)));
        // the old app's registration has no owner: this Folio takes its place
        assert!(decide(&Current { prog_id: None, command: Some(r#""C:\alive\folio.exe" "%1""#.into()) }, "Folio.Backup", &v[3].2, |_| true));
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
        assert!(!decide(&cur(Some("Folio.Backup"), Some(r#""C:\alive\folio.exe" "%1""#)), "Folio.Backup.Dev", ours, alive), "dev never takes it from release");
        assert!(decide(&cur(Some("Folio.Backup.Dev"), Some(r#""C:\alive\folio.exe" "%1""#)), "Folio.Backup", ours, alive), "release takes it from dev");
        let (main, nightly) = ("Folio.Backup", "Folio.Backup.Nightly");
        let alive_cmd = r#""C:\alive\folio.exe" "%1""#;
        assert!(!decide(&cur(Some(main), Some(alive_cmd)), nightly, ours, alive), "nightly never takes it from Folio");
        assert!(decide(&cur(Some(nightly), Some(alive_cmd)), main, ours, alive), "Folio takes it from nightly");
        assert!(decide(&cur(Some("Folio.Backup.Dev"), Some(alive_cmd)), nightly, ours, alive), "nightly takes it from dev");
        assert!(!decide(&cur(Some(nightly), Some(alive_cmd)), "Folio.Backup.Dev", ours, alive), "dev never takes it from nightly");
        assert!(decide(&cur(Some(main), Some(r#""C:\gone\folio.exe" "%1""#)), nightly, ours, alive), "Folio's is broken: nightly may take it");
        assert_eq!(registry_values(".foliobackup", nightly, Path::new("C:\\n.exe"))[2].2, "Copia de seguridad de Folio Nightly");
        assert_eq!(registry_values(".foliobackup", "Folio.Backup.Dev", Path::new("C:\\n.exe"))[2].2, "Copia de seguridad de Folio (desarrollo)");
        assert!(decide(&cur(Some("Other.App"), Some(r#""C:\gone\x.exe" "%1""#)), "Folio.Backup.Dev", ours, alive));
        assert!(!decide(&cur(Some("Other.App"), Some(r#""C:\alive\x.exe" "%1""#)), "Folio.Backup.Dev", ours, alive));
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
