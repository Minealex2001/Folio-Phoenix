//! macOS: the graphics card as a whole from `ioreg` (the IOAccelerator's «PerformanceStatistics» › «Device
//! Utilization %», the figure Activity Monitor's GPU history uses). macOS does not say it per program, so it counts
//! only while Folio's model rests (`pc_load::verdict`). Full screen: no public question for it; the card, the
//! processor and the memory cover games. Status: «solo compila».
//!
//! Docs: `man ioreg`; <https://developer.apple.com/documentation/iokit>.

use std::collections::HashSet;
use std::process::Command;

use super::GpuReading;

pub struct Os {
    works: bool,
}

impl Os {
    pub fn new() -> Self {
        Self { works: true }
    }

    pub fn gpu(&mut self, _ours: &HashSet<u32>, ours_working: bool) -> GpuReading {
        // Our own model computing: the total says nothing about others, do not even ask.
        if !self.works || ours_working {
            return GpuReading::default();
        }
        match Command::new("/usr/sbin/ioreg").args(["-r", "-d", "1", "-w", "0", "-c", "IOAccelerator"]).output() {
            Ok(o) if o.status.success() => GpuReading { others: None, total: device_utilization(&String::from_utf8_lossy(&o.stdout)) },
            _ => {
                self.works = false;
                crate::diag::warn("pc load: ioreg did not answer, no graphics card reading", &[]);
                GpuReading::default()
            }
        }
    }

    pub fn fullscreen_other(&mut self, _ours: &HashSet<u32>) -> bool {
        false
    }
}

/// The busiest «Device Utilization %» in `ioreg`'s output.
fn device_utilization(out: &str) -> Option<f32> {
    const KEY: &str = "\"Device Utilization %\"=";
    out.match_indices(KEY)
        .filter_map(|(i, _)| {
            let rest = &out[i + KEY.len()..];
            let end = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
            rest[..end].parse::<f32>().ok()
        })
        .reduce(f32::max)
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_ioreg() {
        let out = r#"  |   "PerformanceStatistics" = {"In use system memory"=123,"Device Utilization %"=37,"Renderer Utilization %"=30}"#;
        assert_eq!(super::device_utilization(out), Some(37.0));
        assert_eq!(super::device_utilization("nothing"), None);
    }
}
