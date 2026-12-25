//! A Windows service, with an account of its own (`NT SERVICE\FolioCloud`) that can only write in the server's folders.
//! https://learn.microsoft.com/windows/win32/services/writing-a-servicemain-function

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicPtr, Ordering};

use anyhow::{Context as _, Result, bail, ensure};
use windows_sys::Win32::Foundation::{ERROR_SERVICE_DOES_NOT_EXIST, GetLastError};
use windows_sys::Win32::System::Console::GetConsoleProcessList;
use windows_sys::Win32::System::Services::*;
use windows_sys::Win32::UI::Shell::{IsUserAnAdmin, ShellExecuteW};

use super::{Places, run};

const NAME: &str = "FolioCloud";
/// SYSTEM and Administrators, by number: their names change with the language of Windows.
const OWNERS: [&str; 2] = ["*S-1-5-18:(OI)(CI)F", "*S-1-5-32-544:(OI)(CI)F"];

fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}

fn folder(var: &str) -> Result<PathBuf> {
    std::env::var_os(var).map(PathBuf::from).with_context(|| format!("%{var}% is missing"))
}

pub(super) fn places() -> Result<Places> {
    let (programs, data) = (folder("ProgramFiles")?.join("Folio Cloud"), folder("ProgramData")?.join("Folio Cloud"));
    Ok(Places { program: programs.join("folio-cloud.exe"), web: programs.join("web"), data: data.join("data"), copies: data.join("backups") })
}

pub(super) fn check() -> Result<()> {
    // SAFETY: no arguments.
    ensure!(unsafe { IsUserAnAdmin() } != 0, "it needs the administrator: open the terminal with «Run as administrator»");
    Ok(())
}

struct Handle(SC_HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: a handle of the service manager, closed once.
        unsafe { CloseServiceHandle(self.0) };
    }
}

fn last(what: &str) -> anyhow::Error {
    anyhow::anyhow!("{what}: {}", std::io::Error::last_os_error())
}

fn manager() -> Result<Handle> {
    // SAFETY: this computer's, by default.
    let h = unsafe { OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT | SC_MANAGER_CREATE_SERVICE) };
    if h.is_null() { Err(last("the services of Windows")) } else { Ok(Handle(h)) }
}

/// `None`: it is not installed.
fn service(m: &Handle) -> Result<Option<Handle>> {
    // SAFETY: `m` is open and the name ends in zero.
    let h = unsafe { OpenServiceW(m.0, wide(NAME).as_ptr(), SERVICE_ALL_ACCESS) };
    if !h.is_null() {
        return Ok(Some(Handle(h)));
    }
    // SAFETY: only reads the last error.
    if unsafe { GetLastError() } == ERROR_SERVICE_DOES_NOT_EXIST { Ok(None) } else { Err(last("the service")) }
}

/// Those of the service there is, kept next to the program.
pub(super) fn folders() -> Option<(Option<PathBuf>, Option<PathBuf>)> {
    let text = std::fs::read_to_string(places().ok()?.program.with_file_name("folders.txt")).ok()?;
    let mut l = text.lines().map(PathBuf::from);
    Some((l.next(), l.next()))
}

pub(super) fn stop() -> Result<()> {
    let m = manager()?;
    let Some(s) = service(&m)? else { return Ok(()) };
    // SAFETY: plain numbers for Windows to fill.
    let mut st: SERVICE_STATUS = unsafe { std::mem::zeroed() };
    // SAFETY: open handle, a place for the answer. An error: it was stopped.
    unsafe { ControlService(s.0, SERVICE_CONTROL_STOP, &mut st) };
    for _ in 0..120 {
        // SAFETY: as above.
        if unsafe { QueryServiceStatus(s.0, &mut st) } == 0 || st.dwCurrentState == SERVICE_STOPPED {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    bail!("the service does not stop")
}

/// As `CommandLineToArgvW` reads it. A folder has no quotes in Windows; one that ends in `\` would hide the last.
fn quoted(p: &Path) -> Result<String> {
    let s = p.to_str().context("a folder whose name is not text")?;
    let bare = s.trim_end_matches('\\');
    Ok(format!("\"{bare}{}\"", "\\\\".repeat(s.len() - bare.len())))
}

pub(super) fn register(p: &Places) -> Result<()> {
    let web = if p.web.join("index.html").is_file() { format!(" --web-dir {}", quoted(&p.web)?) } else { String::new() };
    let line = wide(format!("{} service home --data-dir {} --backup-dir {}{web}", quoted(&p.program)?, quoted(&p.data)?, quoted(&p.copies)?));
    std::fs::write(p.program.with_file_name("folders.txt"), format!("{}\n{}\n", p.data.display(), p.copies.display()))?;
    let account = wide(format!("NT SERVICE\\{NAME}"));
    let m = manager()?;
    let s = match service(&m)? {
        Some(s) => {
            // SAFETY: open handle; strings end in zero and live through the call; null leaves what there is.
            let ok = unsafe { ChangeServiceConfigW(s.0, SERVICE_NO_CHANGE, SERVICE_AUTO_START, SERVICE_NO_CHANGE, line.as_ptr(), null(), null_mut(), null(), account.as_ptr(), null(), null()) };
            ensure!(ok != 0, last("changing the service"));
            s
        }
        None => {
            // SAFETY: as above.
            let h = unsafe {
                CreateServiceW(m.0, wide(NAME).as_ptr(), wide("Folio Cloud").as_ptr(), SERVICE_ALL_ACCESS, SERVICE_WIN32_OWN_PROCESS, SERVICE_AUTO_START, SERVICE_ERROR_NORMAL, line.as_ptr(), null(), null_mut(), null(), account.as_ptr(), null())
            };
            ensure!(!h.is_null(), last("creating the service"));
            Handle(h)
        }
    };
    // It starts again by itself if it fails, as with Docker.
    run("sc.exe", &["failure", NAME, "reset=", "86400", "actions=", "restart/5000/restart/5000/restart/60000"])?;
    // What the server keeps is for nobody else on this computer.
    let mine = format!("NT SERVICE\\{NAME}:(OI)(CI)M");
    for d in [&p.data, &p.copies] {
        let d = d.to_str().context("a folder whose name is not text")?;
        run("icacls", &[d, "/inheritance:r", "/grant:r", OWNERS[0], "/grant:r", OWNERS[1], "/grant:r", &mine, "/Q"])?;
    }
    let program = p.program.to_str().context("a folder whose name is not text")?;
    let _ = run("netsh", &["advfirewall", "firewall", "delete", "rule", "name=Folio Cloud"]);
    // The network of home or the office, not one in a café.
    run("netsh", &["advfirewall", "firewall", "add", "rule", "name=Folio Cloud", "dir=in", "action=allow", &format!("program={program}"), "profile=private,domain", "enable=yes"])?;
    // SAFETY: open handle, no arguments.
    ensure!(unsafe { StartServiceW(s.0, 0, null()) } != 0, last("starting the service"));
    Ok(())
}

pub(super) fn remove() -> Result<()> {
    stop()?;
    let m = manager()?;
    let s = service(&m)?.context("it is not installed")?;
    // SAFETY: open handle.
    ensure!(unsafe { DeleteService(s.0) } != 0, last("removing the service"));
    let _ = run("netsh", &["advfirewall", "firewall", "delete", "rule", "name=Folio Cloud"]);
    Ok(())
}

// ------------------------------------------------------------------ opened with a double click

/// Opened from the Explorer, with a window of its own: Windows asks for permission and it is installed.
pub fn double_clicked() -> bool {
    let mut ids = [0u32; 2];
    // SAFETY: room for two; only this program in the console means that nobody typed anything.
    unsafe { GetConsoleProcessList(ids.as_mut_ptr(), 2) == 1 }
}

pub fn install_asking() -> Result<()> {
    // SAFETY: no arguments.
    if unsafe { IsUserAnAdmin() } == 0 {
        let me = std::env::current_exe()?;
        open(Some("runas"), me.as_os_str(), Some("install --window"))?;
        return Ok(());
    }
    super::install(None, None)?;
    open(None, OsStr::new(super::PANEL), None)
}

fn open(verb: Option<&str>, what: &OsStr, args: Option<&str>) -> Result<()> {
    let (verb, what, args) = (verb.map(wide), wide(what), args.map(wide));
    let ptr = |s: &Option<Vec<u16>>| s.as_ref().map_or(null(), |v| v.as_ptr());
    // SAFETY: strings end in zero and live through the call. Above 32, it went well.
    let r = unsafe { ShellExecuteW(null_mut(), ptr(&verb), what.as_ptr(), ptr(&args), null(), 5) };
    ensure!(r as usize > 32, last("opening it"));
    Ok(())
}

// ------------------------------------------------------------------ being the service

type Server = fn(Vec<String>) -> i32;
static WORK: OnceLock<(Server, Vec<String>)> = OnceLock::new();
static STATUS: AtomicPtr<core::ffi::c_void> = AtomicPtr::new(null_mut());

/// What Windows starts. It comes back once the service has stopped.
pub fn serve(server: Server, args: Vec<String>) -> Result<()> {
    let _ = WORK.set((server, args));
    let mut name = wide(NAME);
    let table = [SERVICE_TABLE_ENTRYW { lpServiceName: name.as_mut_ptr(), lpServiceProc: Some(main) }, SERVICE_TABLE_ENTRYW { lpServiceName: null_mut(), lpServiceProc: None }];
    // SAFETY: the table ends in an empty entry and lives until the service stops.
    ensure!(unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) } != 0, last("this is only for Windows to start"));
    Ok(())
}

fn say(state: u32, code: u32) {
    let h = STATUS.load(Ordering::SeqCst);
    let st = SERVICE_STATUS {
        dwServiceType: SERVICE_WIN32_OWN_PROCESS,
        dwCurrentState: state,
        dwControlsAccepted: if state == SERVICE_RUNNING { SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN } else { 0 },
        // Its own number, or Windows takes it for a good end and does not start it again.
        dwWin32ExitCode: if code == 0 { 0 } else { 1066 },
        dwServiceSpecificExitCode: code,
        dwCheckPoint: 0,
        dwWaitHint: if state == SERVICE_STOP_PENDING { 60_000 } else { 0 },
    };
    // SAFETY: the handle Windows gave this service.
    unsafe { SetServiceStatus(h, &st) };
}

unsafe extern "system" fn main(_: u32, _: *mut windows_sys::core::PWSTR) {
    // SAFETY: called by Windows on this service's thread; the name ends in zero.
    let h = unsafe { RegisterServiceCtrlHandlerW(wide(NAME).as_ptr(), Some(told)) };
    if h.is_null() {
        return;
    }
    STATUS.store(h, Ordering::SeqCst);
    say(SERVICE_RUNNING, 0);
    let code = WORK.get().map_or(1, |(f, a)| std::panic::catch_unwind(|| f(a.clone())).unwrap_or(1));
    say(SERVICE_STOPPED, code as u32);
}

unsafe extern "system" fn told(what: u32) {
    if matches!(what, SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN) {
        say(SERVICE_STOP_PENDING, 0);
        crate::STOP.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_that_ends_in_a_bar_is_still_one_argument() {
        assert_eq!(quoted(Path::new("D:\\")).unwrap(), "\"D:\\\\\"");
        assert_eq!(quoted(Path::new("C:\\Mis copias")).unwrap(), "\"C:\\Mis copias\"");
    }
}
