//! Linux: the graphics card per program with NVIDIA (`nvidia-smi pmon`, the driver's own tool); otherwise the whole
//! card where the kernel says it (`/sys/class/drm/card*/device/gpu_busy_percent`: amdgpu), which counts only while
//! Folio's model rests (`pc_load::verdict`). Intel cards say neither: the processor and the memory cover them. Full
//! screen: no common question on X11 and Wayland; the other signals cover games. Status: «solo compila».
//!
//! Docs: <https://docs.nvidia.com/deploy/nvidia-smi/index.html>,
//! <https://docs.kernel.org/gpu/amdgpu/driver-misc.html> (gpu_busy_percent).

use std::collections::HashSet;
use std::process::Command;

use super::GpuReading;

pub struct Os {
    /// `nvidia-smi` answered (`None`: not asked yet).
    nvidia: Option<bool>,
}

impl Os {
    pub fn new() -> Self {
        Self { nvidia: None }
    }

    pub fn gpu(&mut self, ours: &HashSet<u32>, ours_working: bool) -> GpuReading {
        if self.nvidia != Some(false) {
            match Command::new("nvidia-smi").args(["pmon", "-c", "1", "-s", "u"]).output() {
                Ok(o) if o.status.success() => {
                    self.nvidia = Some(true);
                    return GpuReading { others: Some(pmon_others(&String::from_utf8_lossy(&o.stdout), ours)), total: None };
                }
                _ => self.nvidia = Some(false),
            }
        }
        if ours_working {
            return GpuReading::default();
        }
        GpuReading { others: None, total: amdgpu_busy() }
    }

    pub fn fullscreen_other(&mut self, _ours: &HashSet<u32>) -> bool {
        false
    }
}

/// The `sm` percent of programs that are not ours, in `nvidia-smi pmon -s u` output (`# gpu pid type sm mem …`).
fn pmon_others(out: &str, ours: &HashSet<u32>) -> f32 {
    let mut sum = 0.0f32;
    for line in out.lines().filter(|l| !l.trim_start().starts_with('#')) {
        let f: Vec<&str> = line.split_whitespace().collect();
        let (Some(pid), Some(sm)) = (f.get(1).and_then(|p| p.parse::<u32>().ok()), f.get(3).and_then(|s| s.parse::<f32>().ok())) else { continue };
        if !ours.contains(&pid) {
            sum += sm;
        }
    }
    sum.min(100.0)
}

fn amdgpu_busy() -> Option<f32> {
    std::fs::read_dir("/sys/class/drm")
        .ok()?
        .flatten()
        .filter_map(|e| std::fs::read_to_string(e.path().join("device/gpu_busy_percent")).ok())
        .filter_map(|s| s.trim().parse::<f32>().ok())
        .reduce(f32::max)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    #[test]
    fn reads_pmon() {
        let out = "# gpu        pid  type    sm   mem   enc   dec   command\n# Idx          #   C/G     %     %     %     %   name\n    0       1234     G    45    10     -     -   game\n    0        777     C    30     5     -     -   llama-server\n    0          -     -     -     -     -     -   -\n";
        assert_eq!(super::pmon_others(out, &HashSet::from([777])), 45.0);
    }
}
