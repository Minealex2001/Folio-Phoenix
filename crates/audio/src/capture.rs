//! Device enumeration and WASAPI capture (microphone + system-audio loopback) via cpal.
//!
//! cpal's WASAPI backend turns an *output* device opened as input into a loopback capture,
//! so no separate WASAPI crate is needed.

use crate::dsp::{self, Resampler, Ring, TARGET_RATE};
use anyhow::{anyhow, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, StreamConfig};
use crossbeam_channel::Sender;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceKind {
    Input,
    /// Render endpoint; capturable as loopback.
    Output,
}

#[derive(Debug, Clone)]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
    pub kind: DeviceKind,
    pub is_default: bool,
    pub sample_rate: u32,
    pub channels: u16,
    pub sample_format: String,
}

/// Which device to open.
#[derive(Debug, Clone)]
pub enum DeviceSel {
    Default,
    /// Exact id as returned by `list_devices`, or a case-insensitive substring of the name.
    Named(String),
}

pub fn list_devices() -> Result<Vec<DeviceInfo>> {
    let host = cpal::default_host();
    let def_in = host.default_input_device().and_then(|d| d.id().ok()).map(|i| i.to_string());
    let def_out = host.default_output_device().and_then(|d| d.id().ok()).map(|i| i.to_string());
    let mut v = Vec::new();
    for d in host.devices().map_err(|e| anyhow!("enumerate: {e}"))? {
        let id = d.id().map(|i| i.to_string()).unwrap_or_default();
        let name = d.description().map(|x| x.name().to_string()).unwrap_or_else(|_| "?".into());
        for (kind, cfg) in [
            (DeviceKind::Input, if d.supports_input() { d.default_input_config().ok() } else { None }),
            (DeviceKind::Output, if d.supports_output() { d.default_output_config().ok() } else { None }),
        ] {
            if let Some(c) = cfg {
                let is_default = match kind {
                    DeviceKind::Input => def_in.as_deref() == Some(id.as_str()),
                    DeviceKind::Output => def_out.as_deref() == Some(id.as_str()),
                };
                v.push(DeviceInfo {
                    id: id.clone(),
                    name: name.clone(),
                    kind,
                    is_default,
                    sample_rate: c.sample_rate(),
                    channels: c.channels(),
                    sample_format: format!("{:?}", c.sample_format()),
                });
            }
        }
    }
    Ok(v)
}

fn find_device(sel: &DeviceSel, kind: DeviceKind) -> Result<cpal::Device> {
    let host = cpal::default_host();
    match sel {
        DeviceSel::Default => match kind {
            DeviceKind::Input => host.default_input_device(),
            DeviceKind::Output => host.default_output_device(),
        }
        .ok_or_else(|| anyhow!("no default {kind:?} device")),
        DeviceSel::Named(n) => {
            let lc = n.to_lowercase();
            for d in host.devices().map_err(|e| anyhow!("{e}"))? {
                let ok_kind = match kind {
                    DeviceKind::Input => d.supports_input(),
                    DeviceKind::Output => d.supports_output(),
                };
                if !ok_kind {
                    continue;
                }
                let id = d.id().map(|i| i.to_string()).unwrap_or_default();
                let name = d.description().map(|x| x.name().to_lowercase()).unwrap_or_default();
                if id == *n || name.contains(&lc) {
                    return Ok(d);
                }
            }
            Err(anyhow!("device '{n}' not found"))
        }
    }
}

#[derive(Debug, Clone)]
pub struct StreamInfo {
    pub label: String,
    pub device: String,
    pub loopback: bool,
    pub sample_rate: u32,
    pub channels: u16,
    pub sample_format: String,
}

/// Counters written by the audio callback, readable from any thread.
#[derive(Default)]
pub struct StreamStats {
    pub callbacks: AtomicU64,
    pub frames: AtomicU64,
    pub rms_bits: AtomicU32,
    pub errors: AtomicU64,
    /// micros since `epoch` of the last callback (0 = never)
    pub last_cb_us: AtomicU64,
}

pub struct CaptureStream {
    _stream: cpal::Stream,
    pub ring: Arc<Ring>,
    pub info: StreamInfo,
    pub stats: Arc<StreamStats>,
}

fn open_stream(label: &str, sel: &DeviceSel, loopback: bool, epoch: Instant) -> Result<CaptureStream> {
    let dev = find_device(sel, if loopback { DeviceKind::Output } else { DeviceKind::Input })?;
    let name = dev.description().map(|d| d.name().to_string()).unwrap_or_default();
    let cfg = if loopback { dev.default_output_config() } else { dev.default_input_config() }
        .map_err(|e| anyhow!("default config for '{name}': {e}"))?;
    let (rate, ch, fmt) = (cfg.sample_rate(), cfg.channels() as usize, cfg.sample_format());
    let sc: StreamConfig = cfg.into();
    let ring = Ring::new(rate as usize * 4); // 4 s of mono at device rate
    let stats = Arc::new(StreamStats::default());

    let (r2, s2) = (ring.clone(), stats.clone());
    let mut mono: Vec<f32> = Vec::with_capacity(4096);
    let mut handle = move |interleaved: &[f32]| {
        mono.clear();
        dsp::downmix_to_mono(interleaved, ch, &mut mono);
        r2.push(&mono);
        s2.callbacks.fetch_add(1, Ordering::Relaxed);
        s2.frames.fetch_add(mono.len() as u64, Ordering::Relaxed);
        s2.rms_bits.store(dsp::rms(&mono).to_bits(), Ordering::Relaxed);
        s2.last_cb_us.store(epoch.elapsed().as_micros() as u64 + 1, Ordering::Relaxed);
    };
    let s3 = stats.clone();
    let err_cb = move |e: cpal::Error| {
        s3.errors.fetch_add(1, Ordering::Relaxed);
        eprintln!("[capture] stream error: {e}");
    };
    let stream = match fmt {
        SampleFormat::F32 => dev.build_input_stream::<f32, _, _>(sc, move |d, _| handle(d), err_cb, None),
        SampleFormat::I16 => {
            let mut tmp: Vec<f32> = Vec::new();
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
            let mut tmp: Vec<f32> = Vec::new();
            dev.build_input_stream::<i32, _, _>(
                sc,
                move |d, _| {
                    tmp.clear();
                    tmp.extend(d.iter().map(|&s| s as f32 / 2147483648.0));
                    handle(&tmp)
                },
                err_cb,
                None,
            )
        }
        other => return Err(anyhow!("unsupported sample format {other:?} on '{name}'")),
    }
    .map_err(|e| anyhow!("open '{name}': {e}"))?;
    stream.play().map_err(|e| anyhow!("start '{name}': {e}"))?;
    Ok(CaptureStream {
        _stream: stream,
        ring,
        info: StreamInfo {
            label: label.into(),
            device: name,
            loopback,
            sample_rate: rate,
            channels: ch as u16,
            sample_format: format!("{fmt:?}"),
        },
        stats,
    })
}

/// What the capture thread tells the pipeline.
pub enum SourceMsg {
    Audio(Vec<f32>),
    Level { mic: f32, system: f32 },
    Info(Vec<StreamInfo>),
    Error(String),
}

struct Lane {
    stream: CaptureStream,
    rs: Resampler,
    queue: Vec<f32>,
    last_rx: Option<Instant>,
    scratch: Vec<f32>,
}

impl Lane {
    fn new(stream: CaptureStream) -> Self {
        let rs = Resampler::new(stream.info.sample_rate, TARGET_RATE);
        Self { stream, rs, queue: Vec::new(), last_rx: None, scratch: Vec::new() }
    }
    fn pump(&mut self, now: Instant) {
        self.scratch.clear();
        if self.stream.ring.drain_into(&mut self.scratch) > 0 {
            self.rs.process(&self.scratch, &mut self.queue);
            self.last_rx = Some(now);
        }
        // never let a lane run more than 1 s behind
        if self.queue.len() > TARGET_RATE as usize {
            let drop = self.queue.len() - TARGET_RATE as usize;
            self.queue.drain(..drop);
        }
    }
    fn live(&self, now: Instant) -> bool {
        self.last_rx.map_or(false, |t| now.duration_since(t) < Duration::from_millis(300))
    }
    fn take(&mut self, n: usize) -> Vec<f32> {
        let k = n.min(self.queue.len());
        self.queue.drain(..k).collect()
    }
}

/// Spawn the capture thread: opens the streams, mixes them to 16 kHz mono and sends chunks until `stop` is set.
/// Streams are created on the thread (cpal streams are not guaranteed `Send` on every backend).
pub fn spawn_capture(
    mic: Option<DeviceSel>,
    loopback: Option<DeviceSel>,
    tx: Sender<SourceMsg>,
    stop: Arc<AtomicBool>,
    ready: Sender<Result<Vec<StreamInfo>, String>>,
) -> std::thread::JoinHandle<()> {
    std::thread::Builder::new()
        .name("folio-capture".into())
        .spawn(move || {
            let epoch = Instant::now();
            let mut mic_lane = None;
            let mut sys_lane = None;
            if let Some(sel) = &mic {
                match open_stream("mic", sel, false, epoch) {
                    Ok(s) => mic_lane = Some(Lane::new(s)),
                    Err(e) => {
                        let _ = ready.send(Err(format!("{e}")));
                        return;
                    }
                }
            }
            if let Some(sel) = &loopback {
                match open_stream("loopback", sel, true, epoch) {
                    Ok(s) => sys_lane = Some(Lane::new(s)),
                    Err(e) => {
                        let _ = ready.send(Err(format!("{e}")));
                        return;
                    }
                }
            }
            if mic_lane.is_none() && sys_lane.is_none() {
                let _ = ready.send(Err("no capture source selected".into()));
                return;
            }
            let infos: Vec<StreamInfo> =
                [&mic_lane, &sys_lane].iter().filter_map(|l| l.as_ref().map(|l| l.stream.info.clone())).collect();
            let _ = ready.send(Ok(infos));

            let mut emitted: u64 = 0;
            let t0 = Instant::now();
            let mut last_level = Instant::now();
            let (mut acc_m, mut acc_s) = (Vec::<f32>::new(), Vec::<f32>::new());
            while !stop.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(10));
                let now = Instant::now();
                for l in mic_lane.iter_mut().chain(sys_lane.iter_mut()) {
                    l.pump(now);
                }
                let target = ((now.duration_since(t0).as_secs_f64() * TARGET_RATE as f64) as u64).saturating_sub(emitted) as usize;
                let live: Vec<usize> = [&mic_lane, &sys_lane]
                    .iter()
                    .filter_map(|l| l.as_ref().filter(|l| l.live(now)).map(|l| l.queue.len()))
                    .collect();
                // Sync to the slowest live lane; if every lane is silent (loopback emits nothing while idle),
                // fall back to wall-clock pacing so the timeline keeps moving.
                let n = if live.is_empty() { target } else { *live.iter().min().unwrap() };
                if n == 0 {
                    continue;
                }
                let m = mic_lane.as_mut().map(|l| l.take(n)).unwrap_or_default();
                let s = sys_lane.as_mut().map(|l| l.take(n)).unwrap_or_default();
                let mixed = dsp::mix(&m, &s);
                let mut mixed = mixed;
                mixed.resize(n, 0.0);
                emitted += n as u64;
                acc_m.extend_from_slice(&m);
                acc_s.extend_from_slice(&s);
                if tx.send(SourceMsg::Audio(mixed)).is_err() {
                    break;
                }
                if last_level.elapsed() >= Duration::from_millis(100) {
                    let _ = tx.send(SourceMsg::Level { mic: dsp::rms(&acc_m), system: dsp::rms(&acc_s) });
                    acc_m.clear();
                    acc_s.clear();
                    last_level = Instant::now();
                }
            }
        })
        .expect("spawn capture thread")
}

/// Result of a short device probe, for the "live sanity check".
#[derive(Debug, Clone)]
pub struct ProbeReport {
    pub info: StreamInfo,
    pub callbacks: u64,
    pub frames: u64,
    pub rms_overall: f32,
    pub peak: f32,
    pub first_buffer_ms: Option<f64>,
    pub errors: u64,
}

/// Open one device for `secs` seconds and report whether buffers arrive and at what level.
pub fn probe(sel: &DeviceSel, loopback: bool, secs: f32) -> Result<ProbeReport> {
    let epoch = Instant::now();
    let cs = open_stream(if loopback { "loopback" } else { "mic" }, sel, loopback, epoch)?;
    let mut all = Vec::<f32>::new();
    let mut first = None;
    let end = Instant::now() + Duration::from_secs_f32(secs);
    while Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
        let n = cs.ring.drain_into(&mut all);
        if n > 0 && first.is_none() {
            first = Some(epoch.elapsed().as_secs_f64() * 1000.0);
        }
    }
    Ok(ProbeReport {
        info: cs.info.clone(),
        callbacks: cs.stats.callbacks.load(Ordering::Relaxed),
        frames: cs.stats.frames.load(Ordering::Relaxed),
        rms_overall: dsp::rms(&all),
        peak: dsp::peak(&all),
        first_buffer_ms: first,
        errors: cs.stats.errors.load(Ordering::Relaxed),
    })
}
