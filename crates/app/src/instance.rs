//! One Folio per data folder. The first process owns a named mutex; a second launch with the same
//! data folder finds the first one's tray window, asks it to show its main window and exits.
//! Different `--data-dir` values give different names, so they run side by side (tests rely on it;
//! debug and release builds also use different default folders).
//!
//! The arguments of the second launch are not forwarded, except a backup file to open (a double-click
//! on a `.foliobackup` while Folio runs): it reaches the running Folio's restore queue
//! (`file_assoc::queue_open`). Otherwise the second launch only brings the running Folio forward (or,
//! with `--background`, does nothing at all).

use std::path::Path;

/// A short, stable key for a data folder (FNV-1a over the lower-cased absolute path, so `C:\X` and
/// `c:\x\` match; Windows paths are case-insensitive). Stable across builds, unlike `DefaultHasher`.
pub fn key_for(data_dir: &Path) -> String {
    let abs = std::fs::canonicalize(data_dir).unwrap_or_else(|_| {
        if data_dir.is_absolute() { data_dir.to_path_buf() } else { std::env::current_dir().map(|c| c.join(data_dir)).unwrap_or_else(|_| data_dir.to_path_buf()) }
    });
    key_for_text(&abs.to_string_lossy())
}

fn key_for_text(path: &str) -> String {
    let norm = path.trim_start_matches(r"\\?\").trim_end_matches(['\\', '/']).replace('/', "\\").to_lowercase();
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in norm.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

/// The mutex that marks the running instance.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn mutex_name(key: &str) -> String {
    format!("Local\\Folio.Instance.{key}")
}

/// The window class of the tray window (how a second launch finds the first).
pub fn tray_class(key: &str) -> String {
    format!("Folio.Tray.{key}")
}

/// What `claim` found.
pub enum Claim {
    /// This process is the instance for the folder (keep the guard alive for the whole run).
    First(#[allow(dead_code)] Guard),
    /// Another process owns the folder; it was asked to show itself (unless `quiet`).
    Second,
}

/// Holds the mutex handle (closed by Windows when the process ends).
pub struct Guard(#[allow(dead_code)] isize);

/// Become the instance for `key`, or hand over to the one that runs. `show`: ask the running one to
/// show its window (false for `--background`). `open`: a backup file to hand to the running one (it
/// opens the restore flow there).
#[cfg(windows)]
pub fn claim(key: &str, show: bool, open: Option<&Path>) -> Claim {
    use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
    use windows_sys::Win32::System::Threading::CreateMutexW;
    let name = wide(&mutex_name(key));
    // SAFETY: a null-terminated name; no security attributes.
    let h = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    // SAFETY: plain call right after CreateMutexW.
    let existed = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    if h.is_null() || !existed {
        return Claim::First(Guard(h as isize));
    }
    if show || open.is_some() {
        signal_running(key, open);
    }
    Claim::Second
}

/// macOS and Linux: a Unix socket named after the key. A second launch that can connect writes `show`
/// (or nothing with `--background`), or `open <path>` with [`claim`], and exits; the first one
/// listens on a thread, queues the path for the restore flow ([`push_open_request`]) and queues
/// [`crate::tray::Cmd::Show`]. A socket left by a crashed run refuses connections and is replaced.
/// (A bundled Folio on macOS is also kept single by the system, which sends `reopen` instead.)
#[cfg(unix)]
pub fn claim(key: &str, show: bool, open: Option<&Path>) -> Claim {
    use std::io::{Read, Write};
    use std::os::unix::net::{UnixListener, UnixStream};
    let path = socket_path(key);
    if let Ok(mut s) = UnixStream::connect(&path) {
        let msg = match open {
            Some(p) => format!("open {}", p.display()),
            None if show => "show".into(),
            None => String::new(),
        };
        let kind = if open.is_some() { "abrir copia" } else if show { "mostrar" } else { "nada (en segundo plano)" };
        match s.write_all(msg.as_bytes()) {
            Ok(()) => crate::diag::info("sistema: se avisó a la instancia que ya corre", &[("mensaje", kind.into())]),
            Err(e) => crate::diag::warn("sistema: no se pudo avisar a la instancia que ya corre", &[("mensaje", kind.into()), ("error", crate::diag::err(&e))]),
        }
        return Claim::Second;
    }
    // ponytail: two launches in the same instant can both get here; the later bind wins.
    if path.exists() {
        crate::diag::info("sistema: había un socket de una sesión anterior que no responde, se reemplaza", &[("ruta", path.as_path().into())]);
    }
    let _ = std::fs::remove_file(&path);
    match UnixListener::bind(&path) {
        Ok(l) => {
            crate::diag::debug("sistema: instancia única lista", &[("ruta", path.as_path().into())]);
            std::thread::Builder::new()
                .name("folio-instance".into())
                .spawn(move || {
                    for c in l.incoming().flatten() {
                        let mut msg = String::new();
                        let _ = (&c).take(64 * 1024).read_to_string(&mut msg);
                        crate::diag::info("sistema: mensaje de otra instancia", &[("tipo", if msg.starts_with("open ") { "abrir copia" } else if msg == "show" { "mostrar" } else { "otro" }.into())]);
                        handle(&msg);
                    }
                })
                .ok();
        }
        Err(e) => crate::diag::warn("sistema: instancia única desactivada, no se pudo crear el socket", &[("ruta", path.as_path().into()), ("error", crate::diag::err(&e))]),
    }
    Claim::First(Guard(0))
}

/// One message from a second launch (see [`claim`]).
#[cfg(unix)]
pub(crate) fn handle(msg: &str) {
    if let Some(p) = msg.strip_prefix("open ") {
        push_open_request(std::path::PathBuf::from(p));
    } else if msg == "show" {
        crate::tray::post(crate::tray::Cmd::Show);
    }
}

/// A file the system or a second launch asked this Folio to open: macOS's open-file event (through
/// `shell::hooks`) or the socket message above. A backup goes to the restore queue the app drains
/// (`file_assoc::take_pending`, read by `backups.rs`), the same queue the command line and Windows'
/// `WM_COPYDATA` use; anything else is ignored. The window is asked to show.
#[cfg_attr(windows, allow(dead_code))]
pub fn push_open_request(p: std::path::PathBuf) -> bool {
    let Some(b) = p.to_str().and_then(crate::file_assoc::backup_arg) else {
        crate::diag::warn("sistema: se pidió abrir algo que no es una copia de seguridad, se ignora", &[("extension", p.extension().map(|e| crate::diag::text(e.to_string_lossy())).into())]);
        return false;
    };
    crate::diag::info("sistema: copia de seguridad pedida desde fuera (asociación de ficheros)", &[]);
    crate::file_assoc::queue_open(b);
    #[cfg(not(windows))]
    crate::tray::post(crate::tray::Cmd::Show);
    true
}

/// The socket: in `$XDG_RUNTIME_DIR` (Linux, private to the user) or the user's temporary folder
/// (macOS: per user). Short, as socket paths are limited to about 100 bytes.
#[cfg(unix)]
pub fn socket_path(key: &str) -> std::path::PathBuf {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir);
    dir.join(format!("folio-{key}.sock"))
}

/// `dwData` of the WM_COPYDATA that carries a backup path (UTF-16, no terminator) to the running Folio.
#[cfg_attr(not(windows), allow(dead_code))]
pub const COPYDATA_OPEN_BACKUP: usize = 0xF011_0B4C;

/// Find the running instance's tray window (it may still be starting) and ask it to show itself,
/// handing it `open` first.
#[cfg(windows)]
fn signal_running(key: &str, open: Option<&Path>) {
    use windows_sys::Win32::System::DataExchange::COPYDATASTRUCT;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, FindWindowW, GetWindowThreadProcessId, PostMessageW, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_COPYDATA,
    };
    let class = wide(&tray_class(key));
    for _ in 0..50 {
        // SAFETY: a null-terminated class name, no title.
        let hwnd = unsafe { FindWindowW(class.as_ptr(), std::ptr::null()) };
        if !hwnd.is_null() {
            let mut pid = 0u32;
            // SAFETY: a window handle just found and a valid out pointer.
            unsafe {
                GetWindowThreadProcessId(hwnd, &mut pid);
                // This launch was started by the user, so it may hand the foreground over.
                if !crate::tray::no_foreground() {
                    AllowSetForegroundWindow(pid);
                }
                if let Some(p) = open {
                    let text: Vec<u16> = p.as_os_str().to_string_lossy().encode_utf16().collect();
                    let cds = COPYDATASTRUCT { dwData: COPYDATA_OPEN_BACKUP, cbData: (text.len() * 2) as u32, lpData: text.as_ptr() as *mut _ };
                    let mut res = 0usize;
                    // WM_COPYDATA must be sent (the data lives only during the call); bounded if Folio hangs.
                    SendMessageTimeoutW(hwnd, WM_COPYDATA, 0, &cds as *const _ as isize, SMTO_ABORTIFHUNG, 5000, &mut res);
                }
                PostMessageW(hwnd, crate::tray::WM_FOLIO_SHOW, 0, 0);
            }
            crate::diag::info("sistema: se avisó a la instancia que ya corre", &[("pid_destino", pid.into()), ("con_copia", open.is_some().into())]);
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    crate::diag::warn("sistema: otro Folio con esta carpeta de datos no respondió en 5 s", &[]);
}

#[cfg(windows)]
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_ignores_case_slashes_and_the_trailing_separator() {
        let a = key_for_text(r"C:\Users\X\AppData\Local\FolioDev");
        assert_eq!(a, key_for_text(r"c:\users\x\appdata\local\foliodev\"));
        assert_eq!(a, key_for_text("C:/Users/X/AppData/Local/FolioDev"));
        assert_eq!(a, key_for_text(r"\\?\C:\Users\X\AppData\Local\FolioDev"));
        assert_eq!(a.len(), 16);
    }

    #[test]
    fn different_folders_are_different_instances() {
        let dev = key_for_text(r"C:\Users\X\AppData\Local\FolioDev");
        let rel = key_for_text(r"C:\Users\X\AppData\Local\Folio2");
        let tmp = key_for_text(r"C:\Temp\folio-test-1");
        assert_ne!(dev, rel);
        assert_ne!(dev, tmp);
        assert_ne!(mutex_name(&dev), mutex_name(&rel));
        assert!(mutex_name(&dev).starts_with("Local\\Folio.Instance."));
        assert!(tray_class(&dev).starts_with("Folio.Tray."));
    }

    /// Waits for `want` to reach the restore queue (other tests may queue files too: only ours count).
    #[cfg(unix)]
    fn wait_queued(want: &Path) -> bool {
        let t0 = std::time::Instant::now();
        while t0.elapsed().as_secs() < 5 {
            let got = crate::file_assoc::take_pending();
            let hit = got.iter().any(|p| p == want);
            for p in got.into_iter().filter(|p| p != want) {
                crate::file_assoc::queue_open(p);
            }
            if hit {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        false
    }

    #[test]
    #[cfg(unix)]
    fn a_second_launch_finds_the_first_and_hands_over_the_backup() {
        let key = key_for_text(&format!("/tmp/folio-instance-test-{}", std::process::id()));
        let first = claim(&key, true, None);
        assert!(matches!(first, Claim::First(_)));
        assert!(matches!(claim(&key, false, None), Claim::Second), "the socket answers while the first runs");
        let file = std::env::temp_dir().join(format!("copia de prueba {}.foliobackup", std::process::id()));
        assert!(matches!(claim(&key, true, Some(&file)), Claim::Second));
        assert!(wait_queued(&file), "the path reaches the running instance's restore queue");
        let _ = std::fs::remove_file(socket_path(&key));
    }

    /// The paths a file manager hands over: macOS's `file://` URL and the socket message both end in
    /// the restore queue; a file that is not a backup does not.
    #[test]
    #[cfg(unix)]
    fn opened_files_reach_the_restore_queue() {
        let p = std::env::temp_dir().join(format!("año {}.foliobackup", std::process::id()));
        handle(&format!("open {}", p.display()));
        assert!(wait_queued(&p), "socket message");
        let url = format!("file://{}", p.display()).replace(' ', "%20").replace('ñ', "%C3%B1");
        let from_url = crate::shell::file_url_path(&url).unwrap();
        assert_eq!(from_url, p);
        assert!(push_open_request(from_url));
        assert!(wait_queued(&p), "Finder's open event");
        let other = std::env::temp_dir().join("notas.zip");
        assert!(!push_open_request(other.clone()));
        handle(&format!("open {}", other.display()));
        assert!(!wait_queued(&other));
    }

    #[test]
    fn a_relative_folder_is_made_absolute_first() {
        let rel = Path::new("some-folder-that-does-not-exist");
        let abs = std::env::current_dir().unwrap().join(rel);
        assert_eq!(key_for(rel), key_for(&abs));
    }
}
