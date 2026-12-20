//! Devices: listing, and capture of the microphone and of the system output (WASAPI loopback: cpal
//! opens an output device as an input) into 16 kHz mono per track.
//!
//! Problems are reported, not fatal, as long as one track works: no microphone, Windows' privacy
//! switch (the stream opens but gives exact zeros), a device unplugged while recording (the track goes on
//! as silence and the device is reopened when it comes back), no loopback.
//!
//! Loopback quirk (measured by the prototype): WASAPI delivers no buffers while nothing plays. The
//! tracks are kept in step with the clock: when a track sends nothing it is silence.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, StreamConfig};

use crate::dsp::{self, Resampler, Ring};
use crate::proto::{Device, ProblemKind};
use crate::source::{AudioSource, Pull, RATE};

fn name_of(d: &cpal::Device) -> String {
    d.description().map(|x| x.name().to_string()).unwrap_or_else(|_| "?".into())
}

fn id_of(d: &cpal::Device) -> String {
    d.id().map(|i| i.to_string()).unwrap_or_default()
}

/// Input devices (microphones) and output devices (capturable as loopback).
pub fn list_devices() -> (Vec<Device>, Vec<Device>) {
    let host = cpal::default_host();
    let def_in = host.default_input_device().map(|d| id_of(&d));
    let def_out = host.default_output_device().map(|d| id_of(&d));
    let (mut mics, mut outs) = (Vec::new(), Vec::new());
    if let Ok(devs) = host.devices() {
        for d in devs {
            let id = id_of(&d);
            let name = name_of(&d);
            if d.supports_input() && d.default_input_config().is_ok() {
                mics.push(Device { id: id.clone(), name: name.clone(), default: def_in.as_deref() == Some(id.as_str()) });
            }
            if d.supports_output() && d.default_output_config().is_ok() {
                outs.push(Device { default: def_out.as_deref() == Some(id.as_str()), id, name });
            }
        }
    }
    // defaults first
    mics.sort_by_key(|d| !d.default);
    outs.sort_by_key(|d| !d.default);
    (mics, outs)
}

/// Find a device: `""` = the default; else an exact id or a case-insensitive part of the name.
fn find(sel: &str, loopback: bool) -> Result<cpal::Device, (ProblemKind, String)> {
    let host = cpal::default_host();
    let missing = if loopback { ProblemKind::SystemUnavailable } else { ProblemKind::NoMic };
    if sel.is_empty() {
        let d = if loopback { host.default_output_device() } else { host.default_input_device() };
        return d.ok_or((missing, if loopback { folio_i18n::tr!("meet-lib-no-output") } else { folio_i18n::tr!("meet-lib-no-mic") }));
    }
    let lc = sel.to_lowercase();
    let devs = host.devices().map_err(|e| (ProblemKind::Unexpected, e.to_string()))?;
    for d in devs {
        let ok = if loopback { d.supports_output() } else { d.supports_input() };
        if ok && (id_of(&d) == sel || name_of(&d).to_lowercase().contains(&lc)) {
            return Ok(d);
        }
    }
    Err((missing, folio_i18n::tr!("meet-lib-device-missing", name = sel)))
}

#[derive(Default)]
struct Stats {
    callbacks: AtomicU64,
    /// Samples with any value other than exact zero.
    nonzero: AtomicU64,
    frames: AtomicU64,
    errors: AtomicU64,
    gone: AtomicBool,
    last_error: Mutex<String>,
}

struct Lane {
    _stream: cpal::Stream,
    ring: Arc<Ring>,
    stats: Arc<Stats>,
    rs: Resampler,
    queue: Vec<f32>,
    last_rx: Option<Instant>,
    opened: Instant,
    name: String,
    scratch: Vec<f32>,
}

fn open(sel: &str, loopback: bool) -> Result<Lane, (ProblemKind, String)> {
    let dev = find(sel, loopback)?;
    let name = name_of(&dev);
    let unavailable = if loopback { ProblemKind::SystemUnavailable } else { ProblemKind::NoMic };
    let cfg = if loopback { dev.default_output_config() } else { dev.default_input_config() }.map_err(|e| (unavailable, format!("{name}: {e}")))?;
    let (rate, ch, fmt) = (cfg.sample_rate(), cfg.channels() as usize, cfg.sample_format());
    // stderr reaches Folio's log through the worker's reader thread: device facts only, never audio
    eprintln!("[capture] opened {} rate={rate} channels={ch} format={fmt:?} loopback={loopback}", name);
    let sc: StreamConfig = cfg.into();
    let ring = Ring::new(rate as usize * 4);
    let stats = Arc::new(Stats::default());
    let (r2, s2) = (ring.clone(), stats.clone());
    let mut mono: Vec<f32> = Vec::with_capacity(4096);
    let mut handle = move |x: &[f32]| {
        mono.clear();
        dsp::downmix_to_mono(x, ch, &mut mono);
        r2.push(&mono);
        s2.callbacks.fetch_add(1, Ordering::Relaxed);
        s2.frames.fetch_add(mono.len() as u64, Ordering::Relaxed);
        let nz = mono.iter().filter(|v| **v != 0.0).count();
        s2.nonzero.fetch_add(nz as u64, Ordering::Relaxed);
    };
    let s3 = stats.clone();
    let err_cb = move |e: cpal::Error| {
        s3.errors.fetch_add(1, Ordering::Relaxed);
        if matches!(e.kind(), cpal::ErrorKind::DeviceNotAvailable | cpal::ErrorKind::StreamInvalidated | cpal::ErrorKind::DeviceChanged) {
            s3.gone.store(true, Ordering::Relaxed);
        }
        if let Ok(mut l) = s3.last_error.lock() {
            *l = e.to_string();
        }
    };
    let built = match fmt {
        SampleFormat::F32 => dev.build_input_stream::<f32, _, _>(sc, move |d, _| handle(d), err_cb, None),
        SampleFormat::I16 => {
            let mut tmp = Vec::new();
            dev.build_input_stream::<i16, _, _>(
                sc,
                move |d, _| {
                    tmp.clear();
                    tmp.extend(d.iter().map(|&s| s as f32 / 32768.0));
                    handle(&tmp)
                },
                err_cb,
                None,
            )
        }
        SampleFormat::I32 => {
            let mut tmp = Vec::new();
            dev.build_input_stream::<i32, _, _>(
                sc,
                move |d, _| {
                    tmp.clear();
                    tmp.extend(d.iter().map(|&s| s as f32 / 2_147_483_648.0));
                    handle(&tmp)
                },
                err_cb,
                None,
            )
        }
        other => return Err((unavailable, folio_i18n::tr!("meet-lib-format-unsupported", name = name.as_str(), format = format!("{other:?}")))),
    };
    let stream = built.map_err(|e| {
        let kind = match e.kind() {
            cpal::ErrorKind::PermissionDenied => ProblemKind::MicPermission,
            _ => unavailable,
        };
        (if loopback && kind == ProblemKind::MicPermission { ProblemKind::SystemUnavailable } else { kind }, format!("{name}: {e}"))
    })?;
    stream.play().map_err(|e| (unavailable, format!("{name}: {e}")))?;
    Ok(Lane { _stream: stream, ring, stats, rs: Resampler::new(rate, RATE), queue: Vec::new(), last_rx: None, opened: Instant::now(), name, scratch: Vec::new() })
}

impl Lane {
    fn pump(&mut self, now: Instant) {
        self.scratch.clear();
        if self.ring.drain_into(&mut self.scratch) > 0 {
            self.rs.process(&self.scratch, &mut self.queue);
            self.last_rx = Some(now);
        }
        // never let a track run more than 1 s ahead of the other
        if self.queue.len() > RATE as usize {
            let d = self.queue.len() - RATE as usize;
            self.queue.drain(..d);
        }
    }
    fn live(&self, now: Instant) -> bool {
        self.last_rx.is_some_and(|t| now.duration_since(t) < Duration::from_millis(300))
    }
    fn take(&mut self, n: usize) -> Vec<f32> {
        let k = n.min(self.queue.len());
        self.queue.drain(..k).collect()
    }
}

/// One track's device, with what is needed to report and recover its problems.
struct Slot {
    sel: Option<String>,
    loopback: bool,
    lane: Option<Lane>,
    lost_at: Option<Instant>,
    retry_at: Instant,
    told_permission: bool,
}

impl Slot {
    fn check(&mut self, now: Instant, out: &mut Vec<(ProblemKind, String)>) {
        let Some(sel) = self.sel.clone() else { return };
        if let Some(l) = &self.lane {
            let st = &l.stats;
            let cbs = st.callbacks.load(Ordering::Relaxed);
            // a microphone that stopped calling back for 1.5 s after it worked is gone (loopback is
            // silent by design while nothing plays: only its errors count)
            let stalled = !self.loopback && cbs > 0 && l.last_rx.is_some_and(|t| now.duration_since(t) > Duration::from_millis(1500));
            if st.gone.load(Ordering::Relaxed) || stalled {
                let why = st.last_error.lock().map(|s| s.clone()).unwrap_or_default();
                let kind = if self.loopback { ProblemKind::SystemLost } else { ProblemKind::MicLost };
                out.push((kind, if why.is_empty() { folio_i18n::tr!("meet-lib-device-stopped", name = l.name.as_str()) } else { folio_i18n::tr!("meet-lib-device-stopped-why", name = l.name.as_str(), why = why.as_str()) }));
                self.lane = None;
                self.lost_at = Some(now);
                self.retry_at = now + Duration::from_secs(2);
                return;
            }
            // privacy switch: the stream runs but every sample is exactly zero
            if !self.loopback && !self.told_permission && now.duration_since(l.opened) > Duration::from_millis(1500) && st.frames.load(Ordering::Relaxed) > 8_000 && st.nonzero.load(Ordering::Relaxed) == 0 {
                self.told_permission = true;
                out.push((ProblemKind::MicPermission, folio_i18n::tr!("meet-lib-mic-silence", name = l.name.as_str())));
            }
        } else if self.lost_at.is_some() && now >= self.retry_at {
            self.retry_at = now + Duration::from_secs(2);
            if let Ok(l) = open(&sel, self.loopback) {
                out.push((ProblemKind::Recovered, folio_i18n::tr!("meet-lib-device-back", name = l.name.as_str())));
                self.lane = Some(l);
                self.lost_at = None;
            }
        }
    }
}

enum Msg {
    Audio(Vec<f32>, Vec<f32>),
    Problem(ProblemKind, String),
}

/// Live capture of up to two devices, on its own thread.
pub struct DeviceSource {
    rx: Receiver<Msg>,
    stop: Arc<AtomicBool>,
    names: (Option<String>, Option<String>),
    thread: Option<std::thread::JoinHandle<()>>,
}

impl DeviceSource {
    /// Open the devices (`None` = track off; `Some("")` = default). Fails only when no track can be
    /// recorded; problems with one track come back in the first [`AudioSource::pull`].
    pub fn open(mic: Option<String>, system: Option<String>) -> Result<Self, (ProblemKind, String)> {
        let (tx, rx) = channel();
        let (ready_tx, ready_rx) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let st = stop.clone();
        let thread = std::thread::Builder::new().name("folio-capture".into()).spawn(move || run(mic, system, tx, st, ready_tx)).map_err(|e| (ProblemKind::Unexpected, e.to_string()))?;
        match ready_rx.recv() {
            Ok(Ok(names)) => Ok(Self { rx, stop, names, thread: Some(thread) }),
            Ok(Err(e)) => {
                let _ = thread.join();
                Err(e)
            }
            Err(_) => Err((ProblemKind::Unexpected, folio_i18n::tr!("meet-lib-capture-thread"))),
        }
    }
}

type Ready = Result<(Option<String>, Option<String>), (ProblemKind, String)>;

fn run(mic: Option<String>, system: Option<String>, tx: Sender<Msg>, stop: Arc<AtomicBool>, ready: Sender<Ready>) {
    let now = Instant::now();
    let mut slots = [
        Slot { sel: mic, loopback: false, lane: None, lost_at: None, retry_at: now, told_permission: false },
        Slot { sel: system, loopback: true, lane: None, lost_at: None, retry_at: now, told_permission: false },
    ];
    let mut first_problems = Vec::new();
    for s in slots.iter_mut() {
        if let Some(sel) = s.sel.clone() {
            match open(&sel, s.loopback) {
                Ok(l) => s.lane = Some(l),
                Err(e) => {
                    first_problems.push(e);
                    s.sel = None;
                }
            }
        }
    }
    if slots.iter().all(|s| s.lane.is_none()) {
        let e = first_problems.into_iter().next().unwrap_or((ProblemKind::Unexpected, folio_i18n::tr!("meet-lib-nothing-to-record")));
        let _ = ready.send(Err(e));
        return;
    }
    let names = (slots[0].lane.as_ref().map(|l| l.name.clone()), slots[1].lane.as_ref().map(|l| l.name.clone()));
    if ready.send(Ok(names)).is_err() {
        return;
    }
    for (k, m) in first_problems {
        let _ = tx.send(Msg::Problem(k, m));
    }
    let t0 = Instant::now();
    let mut emitted: u64 = 0;
    let mut problems = Vec::new();
    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(10));
        let now = Instant::now();
        for s in slots.iter_mut() {
            if let Some(l) = s.lane.as_mut() {
                l.pump(now);
            }
            s.check(now, &mut problems);
        }
        for (k, m) in problems.drain(..) {
            let _ = tx.send(Msg::Problem(k, m));
        }
        let target = ((now.duration_since(t0).as_secs_f64() * RATE as f64) as u64).saturating_sub(emitted) as usize;
        let live: Vec<usize> = slots.iter().filter_map(|s| s.lane.as_ref().filter(|l| l.live(now)).map(|l| l.queue.len())).collect();
        // keep in step with the slowest live track; when none sends anything, follow the clock
        let n = if live.is_empty() { target } else { (*live.iter().min().unwrap()).min(target + RATE as usize / 10) };
        if n == 0 {
            continue;
        }
        let mut m = slots[0].lane.as_mut().map(|l| l.take(n)).unwrap_or_default();
        let mut s = slots[1].lane.as_mut().map(|l| l.take(n)).unwrap_or_default();
        m.resize(n, 0.0);
        s.resize(n, 0.0);
        emitted += n as u64;
        if tx.send(Msg::Audio(m, s)).is_err() {
            break;
        }
    }
}

impl AudioSource for DeviceSource {
    fn pull(&mut self) -> Pull {
        let mut p = Pull::default();
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Audio(a, b) => {
                    p.mic.extend(a);
                    p.system.extend(b);
                }
                Msg::Problem(k, m) => p.problems.push((k, m)),
            }
        }
        p
    }

    fn names(&self) -> (Option<String>, Option<String>) {
        self.names.clone()
    }
}

impl Drop for DeviceSource {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Open a device for `ms` and measure it; the audio is dropped as it comes. For tests of real devices
/// (levels only) and the "does it work" check.
#[derive(Debug, Clone)]
pub struct Probe {
    pub name: String,
    pub callbacks: u64,
    pub frames: u64,
    pub rms: f32,
    pub all_zero: bool,
}

pub fn probe(sel: &str, loopback: bool, ms: u64) -> Result<Probe, (ProblemKind, String)> {
    let mut l = open(sel, loopback)?;
    let end = Instant::now() + Duration::from_millis(ms);
    let (mut sum, mut n) = (0f64, 0u64);
    while Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
        l.pump(Instant::now());
        let chunk = l.take(usize::MAX);
        sum += chunk.iter().map(|x| (*x as f64) * (*x as f64)).sum::<f64>();
        n += chunk.len() as u64;
    }
    Ok(Probe {
        name: l.name.clone(),
        callbacks: l.stats.callbacks.load(Ordering::Relaxed),
        frames: l.stats.frames.load(Ordering::Relaxed),
        rms: if n == 0 { 0.0 } else { (sum / n as f64).sqrt() as f32 },
        all_zero: l.stats.nonzero.load(Ordering::Relaxed) == 0,
    })
}
