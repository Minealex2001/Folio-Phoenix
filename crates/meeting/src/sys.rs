//! Small Windows calls: free disk space, Windows' microphone privacy switch, and the Job Object that
//! makes the worker die with Folio. Other systems get harmless answers.

use std::path::Path;

/// Free bytes available to this user on the volume holding `path` (the nearest existing parent).
pub fn disk_free(path: &Path) -> Option<u64> {
    let mut p = path;
    while !p.exists() {
        p = p.parent()?;
    }
    imp::disk_free(p)
}

/// Windows' microphone switch for desktop apps (Settings > Privacy > Microphone): `Some(false)` when
/// it is off for every app or for desktop apps; `None` when it cannot be read.
pub fn mic_consent() -> Option<bool> {
    imp::mic_consent()
}

pub use imp::KillJob;

#[cfg(windows)]
mod imp {
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JobObjectExtendedLimitInformation, SetInformationJobObject,
    };
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn disk_free(p: &Path) -> Option<u64> {
        let w: Vec<u16> = p.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
        let mut free = 0u64;
        // SAFETY: valid NUL-terminated path; out pointers are valid or null.
        let ok = unsafe { GetDiskFreeSpaceExW(w.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut()) };
        (ok != 0).then_some(free)
    }

    fn reg_value(key: &str) -> Option<String> {
        let k = wide(key);
        let v = wide("Value");
        let mut buf = [0u16; 64];
        let mut len = (buf.len() * 2) as u32;
        // SAFETY: buffers are valid for the sizes given.
        let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, k.as_ptr(), v.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), buf.as_mut_ptr().cast(), &mut len) };
        if r != 0 {
            return None;
        }
        let n = (len as usize / 2).saturating_sub(1).min(buf.len());
        Some(String::from_utf16_lossy(&buf[..n]).trim_end_matches('\0').to_string())
    }

    pub fn mic_consent() -> Option<bool> {
        let base = r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone";
        let all = reg_value(base);
        let desktop = reg_value(&format!(r"{base}\NonPackaged"));
        if all.is_none() && desktop.is_none() {
            return None;
        }
        let denied = |v: &Option<String>| v.as_deref().is_some_and(|s| s.eq_ignore_ascii_case("Deny"));
        Some(!(denied(&all) || denied(&desktop)))
    }

    /// A Job Object with "kill on close": processes put in it end when the last handle (Folio's) closes,
    /// including when Folio crashes.
    pub struct KillJob(HANDLE);

    // SAFETY: a job handle can be used from any thread.
    unsafe impl Send for KillJob {}
    // SAFETY: as above, and `&KillJob` only assigns processes to it.
    unsafe impl Sync for KillJob {}

    impl KillJob {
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

        /// Put a child process (its raw handle) in the job.
        pub fn assign(&self, process: std::os::windows::io::RawHandle) -> bool {
            // SAFETY: the caller passes a live process handle.
            unsafe { AssignProcessToJobObject(self.0, process as HANDLE) != 0 }
        }
    }

    impl Drop for KillJob {
        fn drop(&mut self) {
            // SAFETY: we own the handle.
            unsafe { CloseHandle(self.0) };
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use std::path::Path;
    pub fn disk_free(_: &Path) -> Option<u64> {
        None
    }
    pub fn mic_consent() -> Option<bool> {
        None
    }
    pub struct KillJob;
    impl KillJob {
        pub fn new() -> Option<Self> {
            Some(Self)
        }
        pub fn assign(&self, _: i32) -> bool {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn free_space_is_known_for_an_existing_or_missing_folder() {
        let d = tempfile::tempdir().unwrap();
        if cfg!(windows) {
            assert!(super::disk_free(d.path()).unwrap() > 0);
            assert!(super::disk_free(&d.path().join("not").join("yet")).unwrap() > 0);
            let _ = super::mic_consent(); // readable or not, never panics
            assert!(super::KillJob::new().is_some());
        }
    }
}
