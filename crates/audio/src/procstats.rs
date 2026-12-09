//! Process memory / CPU time via kernel32 (Windows), no extra crates.
#[cfg(windows)]
mod win {
    #[repr(C)]
    #[derive(Default)]
    struct Counters {
        cb: u32,
        page_fault_count: u32,
        peak_working_set: usize,
        working_set: usize,
        quota_peak_paged: usize,
        quota_paged: usize,
        quota_peak_nonpaged: usize,
        quota_nonpaged: usize,
        pagefile: usize,
        peak_pagefile: usize,
    }
    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct FileTime {
        lo: u32,
        hi: u32,
    }
    extern "system" {
        fn GetCurrentProcess() -> isize;
        fn K32GetProcessMemoryInfo(h: isize, c: *mut Counters, cb: u32) -> i32;
        fn GetProcessTimes(h: isize, c: *mut FileTime, e: *mut FileTime, k: *mut FileTime, u: *mut FileTime) -> i32;
    }
    fn ft(f: FileTime) -> f64 {
        (((f.hi as u64) << 32) | f.lo as u64) as f64 * 100e-9
    }
    /// (peak working set bytes, current working set bytes)
    pub fn memory() -> (u64, u64) {
        unsafe {
            let mut c = Counters::default();
            c.cb = std::mem::size_of::<Counters>() as u32;
            K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb);
            (c.peak_working_set as u64, c.working_set as u64)
        }
    }
    /// Total process CPU seconds (user + kernel)
    pub fn cpu_seconds() -> f64 {
        unsafe {
            let (mut c, mut e, mut k, mut u) = (FileTime::default(), FileTime::default(), FileTime::default(), FileTime::default());
            GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u);
            ft(k) + ft(u)
        }
    }
}
#[cfg(windows)]
pub use win::{cpu_seconds, memory};
#[cfg(not(windows))]
pub fn memory() -> (u64, u64) { (0, 0) }
#[cfg(not(windows))]
pub fn cpu_seconds() -> f64 { 0.0 }
