//! Windows: the graphics card per program from the «GPU Engine» performance counters (PDH, the ones Task Manager
//! uses: instances `pid_<pid>_luid_…_engtype_<engine>`), and full screen from `SHQueryUserNotificationState`.
//!
//! Docs: <https://learn.microsoft.com/windows/win32/perfctrs/using-the-pdh-functions-to-consume-counter-data>,
//! <https://learn.microsoft.com/windows/win32/api/shellapi/nf-shellapi-shqueryusernotificationstate>.

use std::collections::{HashMap, HashSet};

use windows_sys::Win32::System::Performance::{
    PDH_CSTATUS_NEW_DATA, PDH_CSTATUS_VALID_DATA, PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA, PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhOpenQueryW,
};
use windows_sys::Win32::UI::Shell::{QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

use super::GpuReading;

/// `PDH_FMT_NOCAP100`: values over 100 are kept (several engines of one kind are added up afterwards).
const PDH_FMT_NOCAP100: u32 = 0x8000;

pub struct Os {
    query: PDH_HQUERY,
    counter: PDH_HCOUNTER,
}

impl Os {
    pub fn new() -> Self {
        let mut query: PDH_HQUERY = std::ptr::null_mut();
        let mut counter: PDH_HCOUNTER = std::ptr::null_mut();
        // SAFETY: plain PDH calls with out-pointers to locals; the path is a NUL-terminated UTF-16 string.
        unsafe {
            if PdhOpenQueryW(std::ptr::null(), 0, &mut query) != 0 {
                crate::diag::warn("pc load: cannot open the performance counters, no graphics card reading", &[]);
                return Self { query: std::ptr::null_mut(), counter };
            }
            let path: Vec<u16> = "\\GPU Engine(*)\\Utilization Percentage".encode_utf16().chain([0]).collect();
            let st = PdhAddEnglishCounterW(query, path.as_ptr(), 0, &mut counter);
            if st != 0 {
                crate::diag::warn("pc load: no GPU Engine counter, no graphics card reading", &[("status", crate::diag::text(&format!("{st:#x}")))]);
                PdhCloseQuery(query);
                return Self { query: std::ptr::null_mut(), counter: std::ptr::null_mut() };
            }
            // A rate counter: the first value comes with the second collection.
            PdhCollectQueryData(query);
        }
        Self { query, counter }
    }

    pub fn gpu(&mut self, ours: &HashSet<u32>, _ours_working: bool) -> GpuReading {
        if self.query.is_null() {
            return GpuReading::default();
        }
        let items = match self.collect() {
            Some(v) => v,
            None => return GpuReading::default(),
        };
        // Per kind of engine (3D, Compute, VideoDecode…): everyone's, and the others'. The answer is the busiest kind.
        let mut all: HashMap<String, f32> = HashMap::new();
        let mut others: HashMap<String, f32> = HashMap::new();
        for (name, v) in items {
            let Some((pid, eng)) = parse_instance(&name) else { continue };
            *all.entry(eng.to_string()).or_default() += v;
            if !ours.contains(&pid) {
                *others.entry(eng.to_string()).or_default() += v;
            }
        }
        let top = |m: &HashMap<String, f32>| m.values().copied().fold(0.0f32, f32::max).min(100.0);
        GpuReading { others: Some(top(&others)), total: Some(top(&all)) }
    }

    fn collect(&mut self) -> Option<Vec<(String, f32)>> {
        // SAFETY: the buffer is sized as PDH asks (second call) and read only for the items it says it wrote; the
        // names point into that same buffer.
        unsafe {
            if PdhCollectQueryData(self.query) != 0 {
                return None;
            }
            let (mut size, mut count) = (0u32, 0u32);
            let st = PdhGetFormattedCounterArrayW(self.counter, PDH_FMT_DOUBLE | PDH_FMT_NOCAP100, &mut size, &mut count, std::ptr::null_mut());
            if st != PDH_MORE_DATA || size == 0 {
                return Some(Vec::new());
            }
            let item = std::mem::size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>();
            let mut buf: Vec<PDH_FMT_COUNTERVALUE_ITEM_W> = vec![Default::default(); (size as usize).div_ceil(item) + 1];
            if PdhGetFormattedCounterArrayW(self.counter, PDH_FMT_DOUBLE | PDH_FMT_NOCAP100, &mut size, &mut count, buf.as_mut_ptr()) != 0 {
                return None;
            }
            let mut out = Vec::with_capacity(count as usize);
            for it in buf.iter().take(count as usize) {
                if it.FmtValue.CStatus != PDH_CSTATUS_VALID_DATA && it.FmtValue.CStatus != PDH_CSTATUS_NEW_DATA {
                    continue;
                }
                if it.szName.is_null() {
                    continue;
                }
                let mut len = 0usize;
                while *it.szName.add(len) != 0 {
                    len += 1;
                }
                let name = String::from_utf16_lossy(std::slice::from_raw_parts(it.szName, len));
                out.push((name, it.FmtValue.Anonymous.doubleValue as f32));
            }
            Some(out)
        }
    }

    pub fn fullscreen_other(&mut self, ours: &HashSet<u32>) -> bool {
        let mut state = 0;
        // SAFETY: an out-pointer to a local; the window calls only read.
        unsafe {
            if SHQueryUserNotificationState(&mut state) != 0 {
                return false;
            }
            if !matches!(state, QUNS_BUSY | QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE) {
                return false;
            }
            // Folio itself at full screen (zen mode) is not «something else».
            let w = GetForegroundWindow();
            let mut pid = 0u32;
            if !w.is_null() {
                GetWindowThreadProcessId(w, &mut pid);
            }
            !(pid != 0 && ours.contains(&pid))
        }
    }
}

impl Drop for Os {
    fn drop(&mut self) {
        if !self.query.is_null() {
            // SAFETY: the query this value opened.
            unsafe {
                PdhCloseQuery(self.query);
            }
        }
    }
}

/// `pid_1234_luid_0x00000000_0x0000D1B6_phys_0_eng_0_engtype_3D` → (1234, "3D").
fn parse_instance(name: &str) -> Option<(u32, &str)> {
    let rest = name.strip_prefix("pid_")?;
    let pid = rest.split('_').next()?.parse().ok()?;
    let eng = name.rsplit_once("_engtype_")?.1;
    Some((pid, eng))
}

#[cfg(test)]
mod tests {
    #[test]
    fn instance_names() {
        assert_eq!(super::parse_instance("pid_1234_luid_0x00000000_0x0000D1B6_phys_0_eng_0_engtype_3D"), Some((1234, "3D")));
        assert_eq!(super::parse_instance("pid_8_luid_0x0_0x1_phys_0_eng_3_engtype_VideoDecode"), Some((8, "VideoDecode")));
        assert_eq!(super::parse_instance("_Total"), None);
    }
}
