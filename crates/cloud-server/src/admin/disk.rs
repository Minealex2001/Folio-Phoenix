//! How much room the disk of a folder has, in each system.

use std::path::Path;

/// In bytes. `free`: what this process may still write.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Space {
    pub total: u64,
    pub free: u64,
}

#[cfg(unix)]
pub fn space(dir: &Path) -> std::io::Result<Space> {
    let s = rustix::fs::statvfs(dir)?;
    // Without what is kept for root, so used + free is the whole.
    Ok(Space { total: (s.f_blocks - s.f_bfree + s.f_bavail) * s.f_frsize, free: s.f_bavail * s.f_frsize })
}

#[cfg(windows)]
pub fn space(dir: &Path) -> std::io::Result<Space> {
    use std::os::windows::ffi::OsStrExt as _;
    let wide: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
    let mut s = Space::default();
    // SAFETY: `wide` ends in zero and both numbers outlive the call; the last pointer may be null.
    let ok = unsafe { windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(wide.as_ptr(), &mut s.free, &mut s.total, std::ptr::null_mut()) };
    if ok == 0 { Err(std::io::Error::last_os_error()) } else { Ok(s) }
}

#[cfg(test)]
mod tests {
    #[test]
    fn this_disk_has_a_size() {
        let s = super::space(&std::env::temp_dir()).unwrap();
        assert!(s.total > 0 && s.free <= s.total);
        assert!(super::space(std::path::Path::new("no-such-folder-here")).is_err());
    }
}
