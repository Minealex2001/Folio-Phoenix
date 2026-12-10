//! «Abrir Folio al iniciar Windows»: a value under HKCU `Software\Microsoft\Windows\CurrentVersion\Run`
//! that starts this executable hidden in the tray (`--background`). The switch shows what the registry
//! really says: missing, or pointing at another executable or data folder, reads as off.
//!
//! Debug and release builds use different value names, and `FOLIO_AUTOSTART_NAME` overrides the name
//! (tests use it so they never touch the real entry).

use std::path::Path;

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

/// The registry value name for this build.
pub fn value_name() -> String {
    std::env::var("FOLIO_AUTOSTART_NAME")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| if cfg!(debug_assertions) { "Folio (desarrollo)".into() } else { "Folio".into() })
}

/// The command written to the registry: the executable, `--background`, and the data folder when
/// Folio was started with one (so autostart opens the same folder).
pub fn command_line(exe: &Path, data_dir: Option<&Path>) -> String {
    let mut s = format!("\"{}\" --background", exe.display());
    if let Some(d) = data_dir {
        s.push_str(&format!(" --data-dir \"{}\"", d.display()));
    }
    s
}

/// Whether a registry value starts this Folio the way `command_line` would (case and spacing aside).
pub fn is_ours(value: &str, expected: &str) -> bool {
    let norm = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    norm(value) == norm(expected)
}

fn expected(data_dir: Option<&Path>) -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    // Windows starts it from another working folder: a relative --data-dir must be made absolute.
    let dir = data_dir.map(|d| std::path::absolute(d).unwrap_or_else(|_| d.to_path_buf()));
    Some(command_line(&exe, dir.as_deref()))
}

/// What the registry says now.
pub fn is_enabled(data_dir: Option<&Path>) -> bool {
    match (read(&value_name()), expected(data_dir)) {
        (Some(v), Some(e)) => is_ours(&v, &e),
        _ => false,
    }
}

/// Write or remove the value. Returns what the registry says afterwards.
pub fn set_enabled(on: bool, data_dir: Option<&Path>) -> bool {
    let name = value_name();
    if on {
        if let Some(cmd) = expected(data_dir)
            && let Err(e) = write(&name, &cmd)
        {
            eprintln!("[folio] could not turn on autostart: {e}");
        }
    } else if read(&name).is_some() {
        // Only our own entry is removed; a value of the same name pointing elsewhere is left alone.
        if expected(data_dir).is_some_and(|e| read(&name).is_some_and(|v| is_ours(&v, &e)))
            && let Err(e) = delete(&name)
        {
            eprintln!("[folio] could not turn off autostart: {e}");
        }
    }
    is_enabled(data_dir)
}

#[cfg(windows)]
fn read(name: &str) -> Option<String> {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
    let (key, val) = (crate::instance::wide(RUN_KEY), crate::instance::wide(name));
    let mut buf = vec![0u16; 2048];
    let mut bytes = (buf.len() * 2) as u32;
    // SAFETY: null-terminated strings, a buffer of `bytes` bytes and its size.
    let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), val.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), buf.as_mut_ptr().cast(), &mut bytes) };
    if r != 0 {
        return None;
    }
    let n = (bytes as usize / 2).saturating_sub(1);
    Some(String::from_utf16_lossy(&buf[..n.min(buf.len())]))
}

#[cfg(windows)]
fn write(name: &str, cmd: &str) -> Result<(), String> {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegSetKeyValueW};
    let (key, val, data) = (crate::instance::wide(RUN_KEY), crate::instance::wide(name), crate::instance::wide(cmd));
    // SAFETY: null-terminated strings; the data size includes the terminator, as REG_SZ expects.
    let r = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), val.as_ptr(), REG_SZ, data.as_ptr().cast(), (data.len() * 2) as u32) };
    if r == 0 { Ok(()) } else { Err(format!("error {r}")) }
}

#[cfg(windows)]
fn delete(name: &str) -> Result<(), String> {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RegDeleteKeyValueW};
    let (key, val) = (crate::instance::wide(RUN_KEY), crate::instance::wide(name));
    // SAFETY: null-terminated strings.
    let r = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), val.as_ptr()) };
    if r == 0 { Ok(()) } else { Err(format!("error {r}")) }
}

#[cfg(not(windows))]
fn read(_: &str) -> Option<String> {
    None
}
#[cfg(not(windows))]
fn write(_: &str, _: &str) -> Result<(), String> {
    Err("solo en Windows".into())
}
#[cfg(not(windows))]
fn delete(_: &str) -> Result<(), String> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn the_command_starts_hidden_and_keeps_the_data_folder() {
        let exe = PathBuf::from(r"C:\Program Files\Folio\folio.exe");
        assert_eq!(command_line(&exe, None), r#""C:\Program Files\Folio\folio.exe" --background"#);
        assert_eq!(
            command_line(&exe, Some(Path::new(r"D:\datos folio"))),
            r#""C:\Program Files\Folio\folio.exe" --background --data-dir "D:\datos folio""#
        );
    }

    #[test]
    fn another_executable_or_folder_reads_as_off() {
        let exe = PathBuf::from(r"C:\Folio\folio.exe");
        let ours = command_line(&exe, None);
        assert!(is_ours(&ours, &ours));
        assert!(is_ours(&ours.to_uppercase().replace(' ', "  "), &ours));
        assert!(!is_ours(r#""C:\Otro\folio.exe" --background"#, &ours));
        assert!(!is_ours(&command_line(&exe, Some(Path::new(r"C:\x"))), &ours));
        assert!(!is_ours(r#""C:\Folio\folio.exe""#, &ours), "without --background the window would show");
    }

    #[test]
    fn debug_and_release_never_share_the_value_name() {
        // SAFETY of the env read: tests in this module never set the variable.
        if std::env::var("FOLIO_AUTOSTART_NAME").is_err() {
            let n = value_name();
            if cfg!(debug_assertions) {
                assert_ne!(n, "Folio");
            } else {
                assert_eq!(n, "Folio");
            }
        }
    }
}
