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

#[cfg(target_arch = "wasm32")]
mod browser {
    //! One page is one Folio, and `folio_store::web::start` sees to the other tabs.
    use super::*;

    pub fn claim(_: &str, _: bool, _: Option<&Path>) -> Claim {
        Claim::First(Guard(0))
    }

    pub fn quit_running(_: &str, _: web_time::Duration) -> Quit {
        Quit::NotRunning
    }

    pub fn wait_for_exit(_: u32, _: web_time::Duration) -> bool {
        true
    }
}
#[cfg(target_arch = "wasm32")]
pub use browser::*;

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
            Ok(()) => crate::diag::info("instance: notified the running instance", &[("message", kind.into())]),
            Err(e) => crate::diag::warn("instance: could not notify the running instance", &[("message", kind.into()), ("error", crate::diag::err(&e))]),
        }
        return Claim::Second;
    }
    // ponytail: two launches in the same instant can both get here; the later bind wins.
    if path.exists() {
        crate::diag::info("instance: a socket from a previous session does not answer, replacing it", &[("path", path.as_path().into())]);
    }
    let _ = std::fs::remove_file(&path);
    match UnixListener::bind(&path) {
        Ok(l) => {
            crate::diag::debug("instance: single instance ready", &[("path", path.as_path().into())]);
            std::thread::Builder::new()
                .name("folio-instance".into())
                .spawn(move || {
                    for c in l.incoming().flatten() {
                        let mut msg = String::new();
                        let _ = (&c).take(64 * 1024).read_to_string(&mut msg);
                        // `quit` is the only message with an answer (see [`quit_running`]).
                        if msg == "quit" {
                            crate::diag::info("instance: asked to quit by another process", &[]);
                            let reply = match request_quit(QUIT_ANSWER_WAIT) {
                                Some(true) => QUIT_OK,
                                _ => QUIT_BUSY,
                            };
                            let _ = (&c).write_all(reply.as_bytes());
                            continue;
                        }
                        crate::diag::info("instance: message from another instance", &[("kind", if msg.starts_with("open ") { "open backup" } else if msg == "show" { "show" } else { "other" }.into())]);
                        handle(&msg);
                    }
                })
                .ok();
        }
        Err(e) => crate::diag::warn("instance: single instance disabled, could not create the socket", &[("path", path.as_path().into()), ("error", crate::diag::err(&e))]),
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
/// (`file_assoc::take_pending`, read by `backups.rs`), and a `folio://` address to `deep_link`: the same queue the command line and Windows'
/// `WM_COPYDATA` use; anything else is ignored. The window is asked to show.
#[cfg_attr(windows, allow(dead_code))]
pub fn push_open_request(p: std::path::PathBuf) -> bool {
    if let Some(link) = p.to_str().filter(|s| crate::deep_link::is_link(s)) {
        crate::deep_link::queue(link);
        #[cfg(not(windows))]
        crate::tray::post(crate::tray::Cmd::Show);
        return true;
    }
    let Some(b) = p.to_str().and_then(crate::file_assoc::backup_arg) else {
        crate::diag::warn("instance: asked to open something that is not a backup, ignored", &[("extension", p.extension().map(|e| crate::diag::text(e.to_string_lossy())).into())]);
        return false;
    };
    crate::diag::info("instance: backup requested from outside (file association)", &[]);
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
            crate::diag::info("instance: notified the running instance", &[("target_pid", pid.into()), ("with_backup", open.is_some().into())]);
            return;
        }
        std::thread::sleep(web_time::Duration::from_millis(100));
    }
    crate::diag::warn("instance: another Folio with this data folder did not answer in 5 s", &[]);
}

#[cfg(windows)]
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

// ---------------------------------------------------------------------------------------------------------
// `folio --quit-running` and `folio --wait-pid`
//
// The Windows installer (`folio-setup`) and the macOS/Linux «move to Applications» (`relocate.rs`) need the
// running Folio of a data folder to quit, or to be waited for. `--quit-running` asks the instance of that
// folder and waits for the answer: exit code 0 when it closed (or none ran), 3 when it refused because a
// meeting is recording or a backup, an import or an export is running (the same gate the updater uses,
// `updates::busy_from`), 1 when it did not answer or did not close in time.
//
// Windows: the tray window gets `WM_FOLIO_QUIT`; the window procedure only queues `Cmd::QuitIfIdle`, so the
// answer is read with a second message (`WM_FOLIO_QUIT_STATUS`) until the window is gone.
// macOS and Linux: the line `quit` on the instance's socket, answered `ok` or `busy` on the same connection.

use std::sync::atomic::{AtomicU8, Ordering};
use web_time::{Duration, Instant};

/// What the instance answers to `quit` on the socket.
#[cfg_attr(windows, allow(dead_code))]
pub const QUIT_OK: &str = "ok\n";
#[cfg_attr(windows, allow(dead_code))]
pub const QUIT_BUSY: &str = "busy\n";
/// How long the instance takes to answer a `quit` request from its own UI thread.
#[cfg_attr(windows, allow(dead_code))]
const QUIT_ANSWER_WAIT: Duration = Duration::from_secs(10);

/// 0 not answered yet, 1 closing, 2 refused. One request at a time is enough.
static QUIT_ANSWER: AtomicU8 = AtomicU8::new(0);

/// A quit request arrived: forget the previous answer.
pub fn begin_quit_request() {
    QUIT_ANSWER.store(0, Ordering::SeqCst);
}

/// The app's answer to `Cmd::QuitIfIdle`: `closing` is false when something must not be cut.
pub fn answer_quit(closing: bool) {
    QUIT_ANSWER.store(if closing { 1 } else { 2 }, Ordering::SeqCst);
}

#[cfg_attr(unix, allow(dead_code))]
pub fn quit_answer_code() -> u8 {
    QUIT_ANSWER.load(Ordering::SeqCst)
}

/// Queue the command for the UI thread and wait for its answer (`Some(true)` closing, `Some(false)`
/// refused, `None` no answer in time).
#[cfg(unix)]
fn request_quit(wait: Duration) -> Option<bool> {
    begin_quit_request();
    crate::tray::post(crate::tray::Cmd::QuitIfIdle);
    let t0 = Instant::now();
    while t0.elapsed() < wait {
        match quit_answer_code() {
            1 => return Some(true),
            2 => return Some(false),
            _ => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    None
}

/// What `--quit-running` found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quit {
    /// No instance for that data folder.
    NotRunning,
    /// It said yes and is gone.
    Closed,
    /// It refused: something must not be cut.
    Busy,
    /// It did not answer, or did not close in time.
    Failed,
}

impl Quit {
    /// The process exit code of `folio --quit-running`.
    pub fn exit_code(self) -> i32 {
        match self {
            Quit::NotRunning | Quit::Closed => 0,
            Quit::Busy => 3,
            Quit::Failed => 1,
        }
    }
}

/// Ask the instance of `key` to quit and wait up to `wait` for it to go.
#[cfg(unix)]
pub fn quit_running(key: &str, wait: Duration) -> Quit {
    use std::io::{Read, Write};
    use std::net::Shutdown;
    use std::os::unix::net::UnixStream;
    let path = socket_path(key);
    let Ok(mut s) = UnixStream::connect(&path) else { return Quit::NotRunning };
    // The instance reads until the end of the message, so the write side is closed before waiting for the answer.
    let sent = s.write_all(b"quit").and_then(|_| s.shutdown(Shutdown::Write));
    let _ = s.set_read_timeout(Some(wait));
    let mut reply = String::new();
    if sent.is_err() || s.read_to_string(&mut reply).is_err() {
        return Quit::Failed;
    }
    match reply.as_str() {
        QUIT_BUSY => return Quit::Busy,
        QUIT_OK => {}
        _ => return Quit::Failed,
    }
    // «Closing» is only a promise: wait until nothing answers on the socket any more.
    let t0 = Instant::now();
    while t0.elapsed() < wait {
        if UnixStream::connect(&path).is_err() {
            return Quit::Closed;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Quit::Failed
}

#[cfg(windows)]
pub fn quit_running(key: &str, wait: Duration) -> Quit {
    use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, SMTO_ABORTIFHUNG, SendMessageTimeoutW};
    let class = wide(&tray_class(key));
    let find = || {
        // SAFETY: a null-terminated class name, no title.
        unsafe { FindWindowW(class.as_ptr(), std::ptr::null()) }
    };
    let hwnd = find();
    if hwnd.is_null() {
        return Quit::NotRunning;
    }
    let send = |hwnd, msg| {
        let mut res = 0usize;
        // SAFETY: a window handle just found, no pointers in the message; bounded if Folio hangs.
        let ok = unsafe { SendMessageTimeoutW(hwnd, msg, 0, 0, SMTO_ABORTIFHUNG, 2000, &mut res) };
        (ok != 0).then_some(res)
    };
    if send(hwnd, crate::tray::WM_FOLIO_QUIT).is_none() {
        return Quit::Failed;
    }
    let t0 = Instant::now();
    while t0.elapsed() < wait {
        std::thread::sleep(Duration::from_millis(100));
        let hwnd = find();
        if hwnd.is_null() {
            return Quit::Closed;
        }
        if send(hwnd, crate::tray::WM_FOLIO_QUIT_STATUS) == Some(2) {
            return Quit::Busy;
        }
    }
    Quit::Failed
}

/// Wait until the process `pid` has ended (at most `max`): a copy that Folio starts to take its place
/// waits for the old one to quit before claiming the instance. `true` when it is gone.
#[cfg(unix)]
pub fn wait_for_exit(pid: u32, max: Duration) -> bool {
    let t0 = Instant::now();
    loop {
        // SAFETY: signal 0 only checks that the process exists (kill(2)).
        let alive = unsafe { libc::kill(pid as libc::pid_t, 0) } == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM);
        if !alive {
            return true;
        }
        if t0.elapsed() >= max {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(windows)]
pub fn wait_for_exit(pid: u32, max: Duration) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_TIMEOUT};
    use windows_sys::Win32::System::Threading::{OpenProcess, WaitForSingleObject};
    // SYNCHRONIZE: the right to wait on the process (Microsoft: «Process Security and Access Rights»).
    const SYNCHRONIZE: u32 = 0x0010_0000;
    // SAFETY: a plain handle query; a process that no longer exists gives a null handle, which counts as gone.
    unsafe {
        let h = OpenProcess(SYNCHRONIZE, 0, pid);
        if h.is_null() {
            return true;
        }
        let r = WaitForSingleObject(h, max.as_millis().min(u32::MAX as u128 - 1) as u32);
        CloseHandle(h);
        r != WAIT_TIMEOUT
    }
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
        let t0 = web_time::Instant::now();
        while t0.elapsed().as_secs() < 5 {
            let got = crate::file_assoc::take_pending();
            let hit = got.iter().any(|p| p == want);
            for p in got.into_iter().filter(|p| p != want) {
                crate::file_assoc::queue_open(p);
            }
            if hit {
                return true;
            }
            std::thread::sleep(web_time::Duration::from_millis(20));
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

    /// The `quit` line: refused while busy, accepted when idle (the process is gone afterwards: here the
    /// "instance" is a thread that stops listening), and nothing to ask when no one runs.
    #[test]
    #[cfg(unix)]
    fn quit_running_asks_the_instance_and_reads_its_answer() {
        let key = key_for_text(&format!("/tmp/folio-quit-test-{}", std::process::id()));
        assert_eq!(quit_running(&key, Duration::from_secs(1)), Quit::NotRunning, "no socket, nothing running");
        assert_eq!(Quit::NotRunning.exit_code(), 0);
        assert_eq!(Quit::Closed.exit_code(), 0);
        assert_eq!(Quit::Busy.exit_code(), 3);
        assert_eq!(Quit::Failed.exit_code(), 1);

        let first = claim(&key, true, None);
        assert!(matches!(first, Claim::First(_)));
        // The app side: answers whenever a request is waiting (`request_quit` resets the answer to 0 first).
        let closing = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (c2, s2) = (closing.clone(), stop.clone());
        let ui = std::thread::spawn(move || {
            while !s2.load(Ordering::SeqCst) {
                if quit_answer_code() == 0 {
                    answer_quit(c2.load(Ordering::SeqCst));
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        });
        assert_eq!(quit_running(&key, Duration::from_secs(3)), Quit::Busy, "busy answer: exit code 3");
        closing.store(true, Ordering::SeqCst);
        // «ok» only counts once the socket stops answering: remove it like a process ending would.
        let sock = socket_path(&key);
        let remover = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(600));
            let _ = std::fs::remove_file(&sock);
        });
        let got = quit_running(&key, Duration::from_secs(4));
        stop.store(true, Ordering::SeqCst);
        ui.join().unwrap();
        remover.join().unwrap();
        assert_eq!(got, Quit::Closed, "ok, then the socket stops answering");
        let _ = std::fs::remove_file(socket_path(&key));
    }

    #[test]
    #[cfg(unix)]
    fn waiting_for_a_process_ends_when_it_does() {
        let mut child = std::process::Command::new("sleep").arg("0.4").spawn().unwrap();
        let pid = child.id();
        assert!(!wait_for_exit(pid, Duration::from_millis(50)), "still running after 50 ms");
        let t = std::thread::spawn(move || child.wait().unwrap());
        assert!(wait_for_exit(pid, Duration::from_secs(5)));
        t.join().unwrap();
        assert!(wait_for_exit(u32::MAX - 7, Duration::from_millis(50)), "a process that does not exist is already gone");
    }

    #[test]
    fn a_relative_folder_is_made_absolute_first() {
        let rel = Path::new("some-folder-that-does-not-exist");
        let abs = std::env::current_dir().unwrap().join(rel);
        assert_eq!(key_for(rel), key_for(&abs));
    }
}
