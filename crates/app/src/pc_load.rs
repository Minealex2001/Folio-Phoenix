//! Is the computer busy with something else? Folio's background AI work (Quill's memory, the index's vectors) steps
//! aside while another program needs the machine: a game, a render, a video call at full screen, a big build.
//!
//! A [`Watcher`] thread reads the machine every few seconds ([`Probe`]) and says when the verdict changes. What
//! counts as busy ([`verdict`]), always about **other** programs (Folio and the processes it started are left
//! out, so Quill's own model never pauses itself):
//! - **graphics card**: another program keeps it working ([`GPU_OTHERS`]). Per program on Windows (the
//!   «GPU Engine» performance counters, the same Task Manager shows) and on Linux with an NVIDIA card
//!   (`nvidia-smi pmon`). Where only the whole card is known (macOS: `ioreg` «Device Utilization %»; Linux with
//!   AMD: `gpu_busy_percent`), it counts only while Folio's own model is not working ([`GPU_TOTAL`]).
//! - **processor**: other programs use more than [`CPU_OTHERS`] of it.
//! - **memory**: what would be free without Folio's processes is under [`MEM_FREE_MIN_MIB`] or
//!   [`MEM_FREE_MIN_SHARE`] of the total.
//! - **full screen** (Windows only: `SHQueryUserNotificationState`): a game or presentation at full screen that is
//!   not Folio. macOS and Linux have no such question to ask; the other signals cover games there.
//!
//! A sample is busy twice in a row before the verdict becomes busy (full screen: at once); it goes back to calm only
//! after [`CALM`] without any busy sample, so a game's loading screen does not let the model back in.
//!
//! Nothing about which programs run is kept or logged: only the kind of reason and percentages.
//!
//! Status per system: Windows built and tried here; macOS and Linux «solo compila».
//!
//! Debug-only test hook: `FOLIO_TEST_PC_BUSY=<file>` replaces the readings: busy while the file exists (its
//! content, `gpu`, `cpu`, `memory` or `fullscreen`, gives the reason; anything else is `gpu`). With
//! `FOLIO_QUILL_LEARN_FAST=1` the calm wait is a few seconds.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[cfg(target_os = "linux")]
#[path = "pc_load/linux.rs"]
mod sys;
#[cfg(target_os = "macos")]
#[path = "pc_load/macos.rs"]
mod sys;
#[cfg(windows)]
#[path = "pc_load/windows.rs"]
mod sys;
#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
#[path = "pc_load/none.rs"]
mod sys;

/// Another program uses the graphics card this much (percent of its busiest engine): busy.
pub const GPU_OTHERS: f32 = 35.0;
/// The whole card is this busy while Folio's model rests (systems that only know the total): busy.
pub const GPU_TOTAL: f32 = 50.0;
/// Other programs use this much of the processor (percent of all cores): busy.
pub const CPU_OTHERS: f32 = 60.0;
/// Less than this would be free without Folio's processes: busy.
pub const MEM_FREE_MIN_MIB: u64 = 2048;
/// …or less than this share of the total.
pub const MEM_FREE_MIN_SHARE: f64 = 0.12;
/// Time between readings.
pub const EVERY: Duration = Duration::from_secs(3);
/// Without a busy reading this long, the computer is calm again.
pub const CALM: Duration = Duration::from_secs(90);

/// Why the computer counts as busy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Busy {
    Fullscreen,
    Gpu,
    Cpu,
    Memory,
}

impl Busy {
    /// For the log.
    pub fn id(self) -> &'static str {
        match self {
            Busy::Fullscreen => "fullscreen",
            Busy::Gpu => "gpu",
            Busy::Cpu => "cpu",
            Busy::Memory => "memory",
        }
    }

    fn from_word(w: &str) -> Busy {
        match w.trim() {
            "cpu" => Busy::Cpu,
            "memory" => Busy::Memory,
            "fullscreen" => Busy::Fullscreen,
            _ => Busy::Gpu,
        }
    }
}

/// What the graphics card says ([`sys`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GpuReading {
    /// Percent used by programs that are not Folio (`None`: this system cannot tell programs apart).
    pub others: Option<f32>,
    /// Percent of the whole card (`None`: unknown).
    pub total: Option<f32>,
}

/// One reading of the machine.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Reading {
    pub gpu: GpuReading,
    /// Percent of all cores used by other programs.
    pub cpu_others: f32,
    pub mem_total_mib: u64,
    /// Free now plus what Folio's processes hold.
    pub mem_free_without_us_mib: u64,
    /// A program other than Folio is at full screen.
    pub fullscreen: bool,
}

/// What a reading means (`ours_working`: Folio's own model is computing right now, so the card's total is not
/// about other programs).
pub fn verdict(r: &Reading, ours_working: bool) -> Option<Busy> {
    if r.fullscreen {
        return Some(Busy::Fullscreen);
    }
    match (r.gpu.others, r.gpu.total) {
        (Some(o), _) if o >= GPU_OTHERS => return Some(Busy::Gpu),
        (None, Some(t)) if !ours_working && t >= GPU_TOTAL => return Some(Busy::Gpu),
        _ => {}
    }
    if r.mem_total_mib > 0 {
        let min = MEM_FREE_MIN_MIB.max((r.mem_total_mib as f64 * MEM_FREE_MIN_SHARE) as u64);
        if r.mem_free_without_us_mib < min {
            return Some(Busy::Memory);
        }
    }
    if r.cpu_others >= CPU_OTHERS {
        return Some(Busy::Cpu);
    }
    None
}

/// Turns the verdicts of each reading into a steady one.
#[derive(Debug)]
pub struct Steady {
    calm_after: Duration,
    busy: Option<Busy>,
    in_a_row: u32,
    last_busy: Option<Instant>,
}

impl Steady {
    pub fn new(calm_after: Duration) -> Self {
        Self { calm_after, busy: None, in_a_row: 0, last_busy: None }
    }

    /// One more reading's verdict; the steady verdict after it.
    pub fn feed(&mut self, v: Option<Busy>, now: Instant) -> Option<Busy> {
        match v {
            Some(b) => {
                self.in_a_row += 1;
                self.last_busy = Some(now);
                if self.busy.is_some() || b == Busy::Fullscreen || self.in_a_row >= 2 {
                    self.busy = Some(b);
                }
            }
            None => {
                self.in_a_row = 0;
                if self.busy.is_some() && self.last_busy.is_none_or(|t| now.duration_since(t) >= self.calm_after) {
                    self.busy = None;
                }
            }
        }
        self.busy
    }
}

/// Reads the machine.
pub struct Probe {
    sys: sysinfo::System,
    os: sys::Os,
    me: sysinfo::Pid,
    cores: f32,
}

impl Default for Probe {
    fn default() -> Self {
        Self::new()
    }
}

impl Probe {
    pub fn new() -> Self {
        Self {
            sys: sysinfo::System::new(),
            os: sys::Os::new(),
            me: sysinfo::Pid::from_u32(std::process::id()),
            cores: std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1) as f32,
        }
    }

    /// Folio and everything it started (the meeting and model workers, `llama-server`…).
    fn ours(&self) -> HashSet<u32> {
        let procs = self.sys.processes();
        let mut ours: HashSet<u32> = HashSet::from([self.me.as_u32()]);
        // Parents may come after their children in the map: repeat until nothing is added.
        loop {
            let before = ours.len();
            for (pid, p) in procs {
                if p.parent().is_some_and(|pp| ours.contains(&pp.as_u32())) {
                    ours.insert(pid.as_u32());
                }
            }
            if ours.len() == before {
                return ours;
            }
        }
    }

    pub fn read(&mut self, ours_working: bool) -> Reading {
        self.sys.refresh_processes_specifics(sysinfo::ProcessesToUpdate::All, sysinfo::ProcessRefreshKind::new().with_cpu().with_memory());
        self.sys.refresh_memory();
        let ours = self.ours();
        let mut cpu_others = 0.0f32;
        let mut ours_mem = 0u64;
        for (pid, p) in self.sys.processes() {
            let id = pid.as_u32();
            if ours.contains(&id) {
                ours_mem += p.memory();
            } else if id != 0 {
                // pid 0 is the idle process on Windows (its «use» is the free time)
                cpu_others += p.cpu_usage();
            }
        }
        let mib = |b: u64| b / (1024 * 1024);
        let total = self.sys.total_memory();
        Reading {
            gpu: self.os.gpu(&ours, ours_working),
            cpu_others: (cpu_others / self.cores).min(100.0),
            mem_total_mib: mib(total),
            // Files Folio has mapped count both as its own and as available: never more than there is.
            mem_free_without_us_mib: mib(self.sys.available_memory().saturating_add(ours_mem).min(total)),
            fullscreen: self.os.fullscreen_other(&ours),
        }
    }
}

/// The debug test hook (`FOLIO_TEST_PC_BUSY`).
fn test_file() -> Option<PathBuf> {
    crate::quill::service::debug_env("FOLIO_TEST_PC_BUSY").map(PathBuf::from)
}

/// The calm wait in use ([`CALM`], or seconds with `FOLIO_QUILL_LEARN_FAST`).
fn calm_wait() -> Duration {
    if crate::quill::service::debug_env("FOLIO_QUILL_LEARN_FAST").is_some() { Duration::from_secs(6) } else { CALM }
}

/// The watching thread. Stops when dropped.
pub struct Watcher {
    stop: Arc<AtomicBool>,
}

impl Watcher {
    /// Starts watching. `ours_working` says whether Folio's own model computes right now; `on_change` is called
    /// (on the watching thread) with the first verdict (after two readings, a few seconds) and then each time it
    /// changes. Until that first call nothing is known: callers wait for it before starting heavy work.
    pub fn start(ours_working: Arc<dyn Fn() -> bool + Send + Sync>, on_change: impl Fn(Option<Busy>) + Send + 'static) -> Watcher {
        let stop = Arc::new(AtomicBool::new(false));
        let s2 = stop.clone();
        std::thread::Builder::new()
            .name("folio-pc-load".into())
            .spawn(move || {
                let test = test_file();
                let mut probe = if test.is_none() { Some(Probe::new()) } else { None };
                let mut steady = Steady::new(calm_wait());
                let mut last = None;
                let mut readings = 0u32;
                while !s2.load(Ordering::SeqCst) {
                    let working = ours_working();
                    let (v, reading) = match (&test, probe.as_mut()) {
                        (Some(f), _) => (std::fs::read_to_string(f).ok().map(|w| Busy::from_word(&w)), None),
                        (None, Some(p)) => {
                            let r = p.read(working);
                            (verdict(&r, working), Some(r))
                        }
                        (None, None) => (None, None),
                    };
                    let now = steady.feed(v, Instant::now());
                    readings += 1;
                    if now != last || readings == 2 {
                        let r = reading.unwrap_or_default();
                        crate::diag::info(
                            match (now, last == now) {
                                (Some(_), false) => "pc load: computer busy, background AI pauses",
                                (None, false) => "pc load: computer calm again",
                                (_, true) => "pc load: first reading",
                            },
                            &[
                                ("reason", now.or(last).map(Busy::id).unwrap_or("").into()),
                                ("gpu_others", r.gpu.others.map(|v| v.round() as u64).into()),
                                ("gpu_total", r.gpu.total.map(|v| v.round() as u64).into()),
                                ("cpu_others", (r.cpu_others.round() as u64).into()),
                                ("mem_free_without_us_mib", r.mem_free_without_us_mib.into()),
                                ("fullscreen", r.fullscreen.into()),
                                ("ours_working", working.into()),
                            ],
                        );
                        last = now;
                        on_change(now);
                    }
                    let mut waited = Duration::ZERO;
                    while waited < EVERY && !s2.load(Ordering::SeqCst) {
                        std::thread::sleep(Duration::from_millis(250));
                        waited += Duration::from_millis(250);
                    }
                }
            })
            .ok();
        Watcher { stop }
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn calm() -> Reading {
        Reading { gpu: GpuReading { others: Some(3.0), total: Some(10.0) }, cpu_others: 10.0, mem_total_mib: 32_768, mem_free_without_us_mib: 16_000, fullscreen: false }
    }

    #[test]
    fn what_counts_as_busy() {
        assert_eq!(verdict(&calm(), false), None);
        assert_eq!(verdict(&Reading { fullscreen: true, ..calm() }, false), Some(Busy::Fullscreen));
        assert_eq!(verdict(&Reading { gpu: GpuReading { others: Some(80.0), total: Some(99.0) }, ..calm() }, true), Some(Busy::Gpu));
        // our own model working the card hard is not «busy»
        assert_eq!(verdict(&Reading { gpu: GpuReading { others: Some(2.0), total: Some(99.0) }, ..calm() }, true), None);
        // only the total known: it counts while our model rests
        let total_only = Reading { gpu: GpuReading { others: None, total: Some(90.0) }, ..calm() };
        assert_eq!(verdict(&total_only, false), Some(Busy::Gpu));
        assert_eq!(verdict(&total_only, true), None);
        assert_eq!(verdict(&Reading { cpu_others: 75.0, ..calm() }, false), Some(Busy::Cpu));
        // 12 % of 32 GB is more than 2 GB
        assert_eq!(verdict(&Reading { mem_free_without_us_mib: 3_000, ..calm() }, false), Some(Busy::Memory));
        // a small machine: 2 GB is the floor
        assert_eq!(verdict(&Reading { mem_total_mib: 8_192, mem_free_without_us_mib: 2_100, ..calm() }, false), None);
        assert_eq!(verdict(&Reading { mem_total_mib: 8_192, mem_free_without_us_mib: 1_500, ..calm() }, false), Some(Busy::Memory));
    }

    #[test]
    fn busy_soon_calm_slowly() {
        let t0 = Instant::now();
        let mut s = Steady::new(Duration::from_secs(90));
        // one busy reading is not enough (a spike)…
        assert_eq!(s.feed(Some(Busy::Cpu), t0), None);
        assert_eq!(s.feed(None, t0 + Duration::from_secs(3)), None);
        // …two in a row are
        assert_eq!(s.feed(Some(Busy::Gpu), t0 + Duration::from_secs(6)), None);
        assert_eq!(s.feed(Some(Busy::Gpu), t0 + Duration::from_secs(9)), Some(Busy::Gpu));
        // calm readings for less than the wait: still busy
        assert_eq!(s.feed(None, t0 + Duration::from_secs(60)), Some(Busy::Gpu));
        // a busy reading in between starts the wait again
        assert_eq!(s.feed(Some(Busy::Gpu), t0 + Duration::from_secs(80)), Some(Busy::Gpu));
        assert_eq!(s.feed(None, t0 + Duration::from_secs(120)), Some(Busy::Gpu));
        assert_eq!(s.feed(None, t0 + Duration::from_secs(171)), None);
        // full screen counts at once
        assert_eq!(s.feed(Some(Busy::Fullscreen), t0 + Duration::from_secs(200)), Some(Busy::Fullscreen));
    }

    #[test]
    fn reads_this_machine() {
        let mut p = Probe::new();
        let _ = p.read(false);
        std::thread::sleep(Duration::from_millis(300));
        let r = p.read(false);
        assert!(r.mem_total_mib > 0);
        assert!(r.mem_free_without_us_mib <= r.mem_total_mib + 1);
        assert!((0.0..=100.0).contains(&r.cpu_others));
        assert!(p.ours().contains(&std::process::id()));
    }

    /// `x.ps1 test -p folio-app pc_load::tests::show -- --ignored --nocapture`: what this machine reads now.
    #[test]
    #[ignore]
    fn show() {
        let mut p = Probe::new();
        for _ in 0..4 {
            std::thread::sleep(Duration::from_secs(1));
            let r = p.read(false);
            println!("{r:?} -> {:?}", verdict(&r, false));
        }
    }
}
