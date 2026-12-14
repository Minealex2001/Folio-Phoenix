//! What depends on the system: making llama-server die with the worker, the RAM size and AVX2.
//!
//! - Windows: a Job Object with "kill on close" holds every llama-server; when the worker ends (even
//!   killed), Windows closes the job handle and ends them.
//! - Linux: `prctl(PR_SET_PDEATHSIG, SIGKILL)` in the child before `exec`. The "parent" is the thread that
//!   forked: the worker only starts servers from its main thread, which lives as long as the process.
//! - macOS (no parent-death signal): a guard process (this same executable, `--guard <server> <worker>`)
//!   that polls `getppid()` and kills the server when the worker is gone. `FOLIO_LLM_FORCE_GUARD=1` uses the
//!   guard on Linux too, so CI exercises it.

use std::process::{Child, Command};

/// Ties started servers to this process (Windows). Elsewhere a no-op.
pub struct Reaper {
    #[cfg(windows)]
    job: Option<win::Job>,
}

impl Reaper {
    pub fn new() -> Self {
        Self {
            #[cfg(windows)]
            job: win::Job::new(),
        }
    }

    /// Prepare the command before it is spawned (Linux: the parent-death signal; Windows: no console).
    pub fn prepare(&self, c: &mut Command) {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            c.creation_flags(CREATE_NO_WINDOW);
        }
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::process::CommandExt;
            let parent = std::process::id() as libc::pid_t;
            // SAFETY: only async-signal-safe calls (prctl, getppid, _exit) between fork and exec.
            unsafe {
                c.pre_exec(move || {
                    if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL as libc::c_ulong, 0, 0, 0) != 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                    // the worker may have died between fork and prctl
                    if libc::getppid() != parent {
                        libc::_exit(1);
                    }
                    Ok(())
                });
            }
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        let _ = c;
    }

    /// After spawning: put it in the job (Windows) or start its guard (macOS, or forced). The guard, if
    /// any, must be killed before the server is (see `Running::drop` in main.rs).
    pub fn adopt(&self, child: &Child) -> Option<Child> {
        #[cfg(windows)]
        if let Some(j) = &self.job {
            use std::os::windows::io::AsRawHandle;
            j.assign(child.as_raw_handle());
        }
        if needs_guard() { spawn_guard(child.id()) } else { None }
    }
}

fn needs_guard() -> bool {
    cfg!(target_os = "macos") || (cfg!(unix) && std::env::var_os("FOLIO_LLM_FORCE_GUARD").is_some_and(|v| v == "1"))
}

#[cfg(unix)]
fn spawn_guard(server: u32) -> Option<Child> {
    let exe = std::env::current_exe().ok()?;
    let mut c = Command::new(exe);
    c.arg("--guard").arg(server.to_string()).arg(std::process::id().to_string());
    c.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    c.spawn().ok()
}

#[cfg(not(unix))]
fn spawn_guard(_: u32) -> Option<Child> {
    None
}

/// `--guard <server pid> <worker pid>`: kill the server as soon as the worker is no longer this process's
/// parent; end when the server ends.
#[cfg(unix)]
pub fn guard(server: u32, worker: u32) -> ! {
    let (server, worker) = (server as libc::pid_t, worker as libc::pid_t);
    loop {
        // SAFETY: plain syscalls on pids.
        unsafe {
            if libc::getppid() != worker {
                libc::kill(server, libc::SIGKILL);
                libc::_exit(0);
            }
            if libc::kill(server, 0) != 0 {
                libc::_exit(0);
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
}

#[cfg(not(unix))]
pub fn guard(_: u32, _: u32) -> ! {
    std::process::exit(2)
}

/// Total RAM in MiB (0 if unknown).
pub fn ram_mib() -> u64 {
    imp_ram() / (1024 * 1024)
}

#[cfg(windows)]
fn imp_ram() -> u64 {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    // SAFETY: a zeroed struct with its size set, as the API asks.
    unsafe {
        let mut m: MEMORYSTATUSEX = std::mem::zeroed();
        m.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        if GlobalMemoryStatusEx(&mut m) != 0 { m.ullTotalPhys } else { 0 }
    }
}

#[cfg(target_os = "linux")]
fn imp_ram() -> u64 {
    std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|s| s.lines().find_map(|l| l.strip_prefix("MemTotal:").map(|v| v.trim().trim_end_matches("kB").trim().parse::<u64>().ok())))
        .flatten()
        .map(|kb| kb * 1024)
        .unwrap_or(0)
}

#[cfg(target_os = "macos")]
fn imp_ram() -> u64 {
    let mut v: u64 = 0;
    let mut len = std::mem::size_of::<u64>();
    // SAFETY: NUL-terminated name, out buffer of the size given.
    let r = unsafe { libc::sysctlbyname(c"hw.memsize".as_ptr(), (&mut v as *mut u64).cast(), &mut len, std::ptr::null_mut(), 0) };
    if r == 0 { v } else { 0 }
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn imp_ram() -> u64 {
    0
}

/// AVX2 on x86 (llama.cpp's CPU path is far slower without it); `None` on other processors.
pub fn avx2() -> Option<bool> {
    #[cfg(any(target_arch = "x86_64", target_arch = "x86"))]
    {
        Some(std::arch::is_x86_feature_detected!("avx2"))
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "x86")))]
    {
        None
    }
}

#[cfg(windows)]
mod win {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JobObjectExtendedLimitInformation, SetInformationJobObject,
    };

    pub struct Job(HANDLE);

    impl Job {
        pub fn new() -> Option<Self> {
            // SAFETY: plain Win32 calls with valid pointers.
            unsafe {
                let h = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if h.is_null() {
                    return None;
                }
                let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let ok = SetInformationJobObject(
                    h,
                    JobObjectExtendedLimitInformation,
                    (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                );
                if ok == 0 {
                    CloseHandle(h);
                    return None;
                }
                Some(Self(h))
            }
        }

        pub fn assign(&self, process: std::os::windows::io::RawHandle) -> bool {
            // SAFETY: the caller passes a live process handle.
            unsafe { AssignProcessToJobObject(self.0, process as HANDLE) != 0 }
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            // SAFETY: we own the handle. Closing it ends every process still in the job.
            unsafe { CloseHandle(self.0) };
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn this_computer_has_memory() {
        if cfg!(any(windows, target_os = "linux", target_os = "macos")) {
            assert!(super::ram_mib() > 256);
        }
        assert_eq!(super::avx2().is_some(), cfg!(any(target_arch = "x86_64", target_arch = "x86")));
    }
}
