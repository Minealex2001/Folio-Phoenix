//! Frame timing for the status line.
//!
//! GPUI has no public frame-stats API, so we measure it ourselves:
//! `begin_frame` runs at the top of the root view's `render`, and
//! `end_frame` runs from a `canvas` painted last in the window, so the delta
//! is the CPU time of render + layout + prepaint + paint for one frame
//! (GPU submission/present is not included). Frame rate comes from the
//! interval between consecutive frames while the user is scrolling.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// `--bench-open`: print the open timings of a synthetic page and quit.
static BENCH_OPEN: AtomicBool = AtomicBool::new(false);

pub fn set_bench_open(on: bool) {
    BENCH_OPEN.store(on, Ordering::Relaxed);
}

pub fn bench_open() -> bool {
    BENCH_OPEN.load(Ordering::Relaxed)
}

const WINDOW: Duration = Duration::from_secs(1);

#[derive(Default)]
pub struct Perf {
    frame_start: Option<Instant>,
    /// (end time, cpu duration) of recent frames.
    frames: VecDeque<(Instant, Duration)>,
    last_scroll: Option<Instant>,
    /// CPU ms of frames drawn while scrolling since the burst began (reported
    /// once the burst ends, with `FOLIO_TRACE=1`).
    burst: Vec<f32>,
}

pub struct FrameStats {
    pub fps: f32,
    pub avg_cpu_ms: f32,
    pub max_cpu_ms: f32,
    pub scrolling: bool,
}

impl Perf {
    pub fn begin_frame(&mut self) {
        self.frame_start = Some(Instant::now());
    }

    pub fn end_frame(&mut self) {
        let Some(start) = self.frame_start.take() else {
            return;
        };
        let now = Instant::now();
        self.frames.push_back((now, now - start));
        let scrolling = self.last_scroll.is_some_and(|t| now - t < Duration::from_millis(400));
        if scrolling {
            self.burst.push((now - start).as_secs_f32() * 1000.);
        } else if !self.burst.is_empty() && crate::trace::enabled() {
            let mut v = std::mem::take(&mut self.burst);
            v.sort_by(|a, b| a.total_cmp(b));
            let avg = v.iter().sum::<f32>() / v.len() as f32;
            let at = |q: f32| v[(((v.len() - 1) as f32) * q).round() as usize];
            eprintln!(
                "[folio] scroll burst: {} frames, frame cpu ms avg {:.2} / median {:.2} / p99 {:.2} / max {:.2}",
                v.len(), avg, at(0.5), at(0.99), at(1.0)
            );
        } else {
            self.burst.clear();
        }
        while let Some(&(t, _)) = self.frames.front() {
            if now - t > WINDOW {
                self.frames.pop_front();
            } else {
                break;
            }
        }
    }

    /// A scroll burst has finished but has not been reported yet.
    pub fn burst_ended(&self) -> bool {
        !self.burst.is_empty() && self.last_scroll.is_some_and(|t| t.elapsed() > Duration::from_millis(500))
    }

    pub fn note_scroll(&mut self) {
        self.last_scroll = Some(Instant::now());
    }

    /// Stats over the last second of frames (only meaningful while scrolling).
    pub fn stats(&self) -> Option<FrameStats> {
        if self.frames.len() < 2 {
            return None;
        }
        let scrolling = self
            .last_scroll
            .is_some_and(|t| t.elapsed() < Duration::from_millis(400));
        let (first, _) = self.frames.front()?;
        let (last, _) = self.frames.back()?;
        let span = (*last - *first).as_secs_f32();
        let fps = if span > 0. {
            (self.frames.len() - 1) as f32 / span
        } else {
            0.
        };
        let n = self.frames.len() as f32;
        let total: f32 = self.frames.iter().map(|(_, d)| d.as_secs_f32()).sum();
        let max = self
            .frames
            .iter()
            .map(|(_, d)| d.as_secs_f32())
            .fold(0., f32::max);
        Some(FrameStats {
            fps,
            avg_cpu_ms: total / n * 1000.,
            max_cpu_ms: max * 1000.,
            scrolling,
        })
    }
}
