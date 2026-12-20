//! Other systems: no graphics card or full screen reading; the processor and the memory still count.

use std::collections::HashSet;

use super::GpuReading;

pub struct Os;

impl Os {
    pub fn new() -> Self {
        Os
    }
    pub fn gpu(&mut self, _ours: &HashSet<u32>, _ours_working: bool) -> GpuReading {
        GpuReading::default()
    }
    pub fn fullscreen_other(&mut self, _ours: &HashSet<u32>) -> bool {
        false
    }
}
