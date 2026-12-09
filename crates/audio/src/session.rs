//! Streaming transcription session: source -> VAD segmenter -> whisper engine -> events.

use crate::capture::{spawn_capture, DeviceSel, StreamInfo, SourceMsg};
use crate::dsp::{self, Resampler, TARGET_RATE};
use crate::engine::{Engine, EngineConfig, EngineInfo, Job, JobKind, JobResult};
use crate::segmenter::{EndReason, SegEvent, Segmenter, SegmenterConfig, FRAME_SAMPLES};
use crate::wavio;
use anyhow::{anyhow, Result};
use crossbeam_channel::{bounded, select, unbounded, Receiver, Sender};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use voice_activity_detector::VoiceActivityDetector;

#[derive(Debug, Clone)]
pub enum SourceConfig {
    /// Feed a WAV file through the same pipeline. `speed` 1.0 = real time, 0 = as fast as possible.
    File { path: PathBuf, speed: f32 },
    /// Live capture: microphone and/or system-audio loopback (an output device), mixed.
    Live { mic: Option<DeviceSel>, loopback: Option<DeviceSel> },
}

#[derive(Clone)]
pub struct SessionConfig {
    pub source: SourceConfig,
    /// Use an already-loaded engine (recommended: load once per app run)...
    pub engine: Option<Arc<Engine>>,
    /// ...or load one from this model file.
    pub model_path: Option<PathBuf>,
    /// ISO code ("es", "en") or None to auto-detect (the first confident segment locks the language).
    pub language: Option<String>,
    pub segmenter: SegmenterConfig,
    /// Emit live partial hypotheses for the open segment.
    pub partials: bool,
    /// Audio kept before the first voiced frame / after the last one when cutting a segment.
    pub pre_roll_ms: u32,
    pub post_roll_ms: u32,
    /// How much of the preceding transcript is passed to whisper as prompt.
    pub prompt_chars: usize,
    pub threads: usize,
}

impl SessionConfig {
    pub fn new(source: SourceConfig) -> Self {
        Self {
            source,
            engine: None,
            model_path: None,
            language: None,
            segmenter: SegmenterConfig::default(),
            partials: true,
            pre_roll_ms: 224,
            post_roll_ms: 160,
            prompt_chars: 200,
            threads: 0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Segment {
    pub id: u64,
    pub start_s: f64,
    pub end_s: f64,
    pub text: String,
    pub language: Option<String>,
    pub infer_ms: f64,
    /// Wall time from the end of speech (last voiced frame reaching the pipeline) to this final text.
    pub latency_ms: f64,
    pub reason: EndReason,
}

#[derive(Debug, Clone, Default)]
pub struct Stats {
    pub audio_s: f64,
    pub wall_s: f64,
    /// Sum of finalised-segment inference time / audio time they covered.
    pub final_rtf: f64,
    pub infer_ms_total: f64,
    pub pending_finals: usize,
    pub partials_done: u64,
    pub partials_dropped: u64,
    /// Inference backend in use ("cpu", "vulkan", "metal", ...).
    pub backend: String,
}

#[derive(Debug, Clone)]
pub enum Event {
    Started { engine: EngineInfo, sources: Vec<StreamInfo> },
    Level { t_s: f64, mic: f32, system: f32, mixed: f32 },
    SpeechStart { t_s: f64 },
    Partial { segment: u64, text: String, start_s: f64, end_s: f64 },
    Final(Segment),
    Stats(Stats),
    Error { message: String, fatal: bool },
    Stopped,
}

#[derive(Debug, Clone, Default)]
pub struct Transcript {
    pub segments: Vec<Segment>,
    pub text: String,
    pub stats: Stats,
    pub language: Option<String>,
    /// Per segment: wall ms from speech start to first partial hypothesis (segments that got one).
    pub first_partial_ms: Vec<f64>,
    pub engine: Option<EngineInfo>,
}

pub struct Session {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<Transcript>>,
}

impl Session {
    /// Start capturing/feeding and transcribing. Returns immediately after the source is open
    /// (and, if only `model_path` was given, the model is loaded).
    pub fn start(cfg: SessionConfig) -> Result<(Session, Receiver<Event>)> {
        let engine = match (&cfg.engine, &cfg.model_path) {
            (Some(e), _) => e.clone(),
            (None, Some(p)) => {
                let mut ec = EngineConfig::new(p.clone());
                ec.threads = cfg.threads;
                Engine::load(ec)?
            }
            _ => return Err(anyhow!("SessionConfig needs `engine` or `model_path`")),
        };
        let stop = Arc::new(AtomicBool::new(false));
        let (src_tx, src_rx) = bounded::<SourceMsg>(512);
        let (ev_tx, ev_rx) = unbounded::<Event>();
        let mut infos = Vec::new();
        let mut handles: Vec<JoinHandle<()>> = Vec::new();
        match &cfg.source {
            SourceConfig::File { path, speed } => {
                let (samples, rate) = wavio::read_wav_mono(path)?;
                let mut out = Vec::new();
                Resampler::new(rate, TARGET_RATE).process(&samples, &mut out);
                handles.push(spawn_file_feeder(out, *speed, src_tx, stop.clone()));
                infos.push(StreamInfo {
                    label: "file".into(),
                    device: path.display().to_string(),
                    loopback: false,
                    sample_rate: rate,
                    channels: 1,
                    sample_format: "wav".into(),
                });
            }
            SourceConfig::Live { mic, loopback } => {
                let (rtx, rrx) = bounded(1);
                handles.push(spawn_capture(mic.clone(), loopback.clone(), src_tx, stop.clone(), rtx));
                match rrx.recv_timeout(Duration::from_secs(10)) {
                    Ok(Ok(i)) => infos = i,
                    Ok(Err(e)) => {
                        stop.store(true, Ordering::SeqCst);
                        return Err(anyhow!(e));
                    }
                    Err(_) => {
                        stop.store(true, Ordering::SeqCst);
                        return Err(anyhow!("capture did not start within 10 s"));
                    }
                }
            }
        }
        let _ = ev_tx.send(Event::Started { engine: engine.info.clone(), sources: infos });
        let st = stop.clone();
        let thread = std::thread::Builder::new()
            .name("folio-pipeline".into())
            .spawn(move || {
                let t = Pipeline::new(cfg, engine, ev_tx.clone(), st).run(src_rx);
                for h in handles {
                    let _ = h.join();
                }
                let _ = ev_tx.send(Event::Stopped);
                t
            })?;
        Ok((Session { stop, thread: Some(thread) }, ev_rx))
    }

    /// Stop capture, flush the open segment, wait for pending inference, and return the full transcript.
    pub fn stop(mut self) -> Transcript {
        self.stop.store(true, Ordering::SeqCst);
        self.thread.take().map(|t| t.join().unwrap_or_default()).unwrap_or_default()
    }

    /// Block until the source ends by itself (file finished) and return the transcript.
    pub fn wait(mut self) -> Transcript {
        self.thread.take().map(|t| t.join().unwrap_or_default()).unwrap_or_default()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

fn spawn_file_feeder(samples: Vec<f32>, speed: f32, tx: Sender<SourceMsg>, stop: Arc<AtomicBool>) -> JoinHandle<()> {
    std::thread::Builder::new()
        .name("folio-file-feed".into())
        .spawn(move || {
            let chunk = if speed > 0.0 { 320 } else { 1600 }; // 20 ms paced, 100 ms unpaced
            let t0 = Instant::now();
            let mut pos = 0usize;
            while pos < samples.len() && !stop.load(Ordering::Relaxed) {
                if speed > 0.0 {
                    let due = Duration::from_secs_f64(pos as f64 / TARGET_RATE as f64 / speed as f64);
                    let el = t0.elapsed();
                    if due > el {
                        std::thread::sleep(due - el);
                    }
                }
                let end = (pos + chunk).min(samples.len());
                if tx.send(SourceMsg::Audio(samples[pos..end].to_vec())).is_err() {
                    break;
                }
                pos = end;
            }
        })
        .expect("spawn file feeder")
}

struct OpenSeg {
    id: u64,
    start_frame: u64,
    started_at: Instant,
    first_partial: Option<Duration>,
}

struct PendingFinal {
    id: u64,
    start_frame: u64,
    end_frame: u64,
    audio: Vec<f32>,
    speech_end_at: Instant,
    reason: EndReason,
    continuation: bool,
}

struct Pipeline {
    cfg: SessionConfig,
    engine: Arc<Engine>,
    ev: Sender<Event>,
    stop: Arc<AtomicBool>,
    vad: VoiceActivityDetector,
    seg: Segmenter,
    buf: Vec<f32>,
    buf_base: usize,    // absolute sample index of buf[0]
    processed: usize,   // absolute samples consumed by the VAD
    arrivals: VecDeque<(usize, Instant)>, // (absolute end sample of chunk, arrival time)
    open: Option<OpenSeg>,
    next_id: u64,
    pending: VecDeque<PendingFinal>,
    in_flight: Option<PendingFinal>,
    partial_in_flight: bool,
    res_tx: Sender<JobResult>,
    job_id: u64,
    transcript: Transcript,
    lang: Option<String>,
    prev_continues: bool,
    t0: Instant,
    last_stats: Instant,
    partials_done: u64,
    infer_ms_total: f64,
    final_audio_s: f64,
    last_mic: f32,
    last_sys: f32,
    prompt_text: String,
}

impl Pipeline {
    fn new(cfg: SessionConfig, engine: Arc<Engine>, ev: Sender<Event>, stop: Arc<AtomicBool>) -> (Self, Receiver<JobResult>) {
        let (res_tx, res_rx) = unbounded();
        let vad = VoiceActivityDetector::builder().sample_rate(16000).chunk_size(FRAME_SAMPLES).build().expect("silero vad");
        let lang = cfg.language.clone().filter(|l| l != "auto");
        let seg = Segmenter::new(cfg.segmenter.clone());
        let p = Pipeline {
            cfg,
            engine,
            ev,
            stop,
            vad,
            seg,
            buf: Vec::new(),
            buf_base: 0,
            processed: 0,
            arrivals: VecDeque::new(),
            open: None,
            next_id: 0,
            pending: VecDeque::new(),
            in_flight: None,
            partial_in_flight: false,
            res_tx,
            job_id: 0,
            transcript: Transcript::default(),
            lang,
            prev_continues: false,
            t0: Instant::now(),
            last_stats: Instant::now(),
            partials_done: 0,
            infer_ms_total: 0.0,
            final_audio_s: 0.0,
            last_mic: 0.0,
            last_sys: 0.0,
            prompt_text: String::new(),
        };
        (p, res_rx)
    }
}

trait RunPipeline {
    fn run(self, src: Receiver<SourceMsg>) -> Transcript;
}

impl RunPipeline for (Pipeline, Receiver<JobResult>) {
    fn run(self, src: Receiver<SourceMsg>) -> Transcript {
        let (mut p, res_rx) = self;
        p.t0 = Instant::now();
        let tick = crossbeam_channel::tick(Duration::from_millis(100));
        loop {
            select! {
                recv(src) -> m => match m {
                    Ok(SourceMsg::Audio(v)) => p.ingest(v),
                    Ok(SourceMsg::Level { mic, system }) => { p.last_mic = mic; p.last_sys = system; }
                    Ok(SourceMsg::Info(_)) => {}
                    Ok(SourceMsg::Error(e)) => { let _ = p.ev.send(Event::Error { message: e, fatal: false }); }
                    Err(_) => break,
                },
                recv(res_rx) -> r => if let Ok(r) = r { p.on_result(r) },
                recv(tick) -> _ => {
                    if p.stop.load(Ordering::Relaxed) { /* sources observe the flag and disconnect */ }
                }
            }
            p.maybe_stats();
        }
        // end of stream: flush open segment
        if let Some(e) = p.seg.flush() {
            p.on_seg_event(e);
        }
        // drain pending finals
        let deadline = Instant::now() + Duration::from_secs(600);
        while (p.in_flight.is_some() || !p.pending.is_empty()) && Instant::now() < deadline {
            if let Ok(r) = res_rx.recv_timeout(Duration::from_millis(200)) {
                p.on_result(r);
            }
        }
        p.finish()
    }
}

impl Pipeline {
    fn t_s(&self, abs_sample: usize) -> f64 {
        abs_sample as f64 / TARGET_RATE as f64
    }

    fn arrival_of(&self, abs_sample: usize) -> Instant {
        self.arrivals.iter().find(|(end, _)| *end >= abs_sample).map(|(_, t)| *t).unwrap_or_else(Instant::now)
    }

    fn ingest(&mut self, v: Vec<f32>) {
        let now = Instant::now();
        self.buf.extend_from_slice(&v);
        self.arrivals.push_back((self.buf_base + self.buf.len(), now));
        let mixed_rms = dsp::rms(&v);
        let _ = self.ev.send(Event::Level {
            t_s: self.t_s(self.buf_base + self.buf.len()),
            mic: self.last_mic,
            system: self.last_sys,
            mixed: mixed_rms,
        });
        while self.buf_base + self.buf.len() >= self.processed + FRAME_SAMPLES {
            let off = self.processed - self.buf_base;
            let prob = self.vad.predict(self.buf[off..off + FRAME_SAMPLES].iter().copied());
            self.processed += FRAME_SAMPLES;
            for e in self.seg.push(prob) {
                self.on_seg_event(e);
            }
        }
        // trim: keep what an open segment (or the pre-roll for a new one) needs
        let keep_from = match &self.open {
            Some(o) => (o.start_frame as usize * FRAME_SAMPLES).saturating_sub(self.pre_roll()),
            None => self.processed.saturating_sub(self.pre_roll() + FRAME_SAMPLES * 8),
        };
        if keep_from > self.buf_base + 160_000 {
            let drop = keep_from - self.buf_base;
            self.buf.drain(..drop);
            self.buf_base += drop;
            while self.arrivals.len() > 1 && self.arrivals.front().map_or(false, |(e, _)| *e < keep_from) {
                self.arrivals.pop_front();
            }
        }
    }

    fn pre_roll(&self) -> usize {
        (self.cfg.pre_roll_ms as usize * 16).max(0)
    }

    fn slice(&self, start_abs: usize, end_abs: usize) -> Vec<f32> {
        let s = start_abs.max(self.buf_base) - self.buf_base;
        let e = end_abs.min(self.buf_base + self.buf.len()).saturating_sub(self.buf_base);
        if e > s { self.buf[s..e].to_vec() } else { Vec::new() }
    }

    fn on_seg_event(&mut self, e: SegEvent) {
        match e {
            SegEvent::Start { first_frame } => {
                self.next_id += 1;
                let abs = first_frame as usize * FRAME_SAMPLES;
                let _ = self.ev.send(Event::SpeechStart { t_s: self.t_s(abs) });
                self.open = Some(OpenSeg { id: self.next_id, start_frame: first_frame, started_at: self.arrival_of(abs), first_partial: None });
            }
            SegEvent::PartialDue { start_frame, end_frame } => {
                if !self.cfg.partials || self.partial_in_flight {
                    return;
                }
                let Some(o) = &self.open else { return };
                let a0 = (start_frame as usize * FRAME_SAMPLES).saturating_sub(self.pre_roll());
                let audio = self.slice(a0, end_frame as usize * FRAME_SAMPLES);
                let id = o.id;
                self.partial_in_flight = true;
                self.job_id += 1;
                // encode the segment id in the job id's low bits is overkill; keep a map via job_id == segment id marker
                let job = Job {
                    id: id,
                    kind: JobKind::Partial,
                    audio,
                    prompt: Some(self.prompt()),
                    language: self.lang.clone(),
                    no_context: true,
                    single_segment: true,
                    short_audio_ctx: true,
                    filter_no_speech: true,
                    reply: self.res_tx.clone(),
                };
                self.engine.submit(job);
            }
            SegEvent::End { start_frame, end_frame, speech_end_frame, reason } => {
                let Some(o) = self.open.take() else { return };
                let a0 = (start_frame as usize * FRAME_SAMPLES).saturating_sub(self.pre_roll());
                let a1 = end_frame as usize * FRAME_SAMPLES + if reason == EndReason::Silence { self.cfg.post_roll_ms as usize * 16 } else { 0 };
                let audio = self.slice(a0, a1);
                let speech_end_at = self.arrival_of(speech_end_frame as usize * FRAME_SAMPLES);
                if let Some(fp) = o.first_partial {
                    self.transcript.first_partial_ms.push(fp.as_secs_f64() * 1000.0);
                }
                let continuation = self.prev_continues;
                self.pending.push_back(PendingFinal {
                    id: o.id,
                    start_frame: (a0 / FRAME_SAMPLES) as u64,
                    end_frame,
                    audio,
                    speech_end_at,
                    reason,
                    continuation,
                });
                self.prev_continues = reason == EndReason::MaxLength;
                if reason == EndReason::MaxLength {
                    if let Some(s) = self.seg.open_start() {
                        self.next_id += 1;
                        self.open = Some(OpenSeg { id: self.next_id, start_frame: s, started_at: Instant::now(), first_partial: None });
                    }
                }
                self.pump_finals();
            }
        }
    }

    fn prompt(&self) -> String {
        self.prompt_text.clone()
    }

    fn pump_finals(&mut self) {
        if self.in_flight.is_some() {
            return;
        }
        let Some(p) = self.pending.pop_front() else { return };
        self.job_id += 1;
        let job = Job {
            id: p.id,
            kind: JobKind::Final,
            audio: p.audio.clone(),
            prompt: Some(self.prompt()),
            language: self.lang.clone(),
            no_context: true, // context is carried explicitly through the prompt
            single_segment: true,
            short_audio_ctx: false,
            filter_no_speech: true,
            reply: self.res_tx.clone(),
        };
        self.in_flight = Some(p);
        self.engine.submit(job);
    }

    fn on_result(&mut self, r: JobResult) {
        match r.kind {
            JobKind::Partial => {
                self.partial_in_flight = false;
                if r.aborted || r.error.is_some() || r.text.is_empty() {
                    return;
                }
                self.partials_done += 1;
                if let Some(o) = &mut self.open {
                    if o.id == r.id {
                        if o.first_partial.is_none() {
                            o.first_partial = Some(o.started_at.elapsed());
                        }
                        let (s, e) = (o.start_frame as usize * FRAME_SAMPLES, self.processed);
                        let _ = self.ev.send(Event::Partial { segment: r.id, text: r.text, start_s: self.t_s(s), end_s: self.t_s(e) });
                    }
                }
            }
            JobKind::Final => {
                let Some(p) = self.in_flight.take() else { return };
                if let Some(e) = &r.error {
                    let _ = self.ev.send(Event::Error { message: format!("segment {}: {e}", p.id), fatal: false });
                } else {
                    self.infer_ms_total += r.infer_ms;
                    self.final_audio_s += r.audio_ms / 1000.0;
                    let mut text = r.text.clone();
                    if p.continuation {
                        text = strip_overlap(&self.transcript.text, &text);
                    }
                    if self.lang.is_none() && self.cfg.language.as_deref().map_or(true, |l| l == "auto") && text.split_whitespace().count() >= 3 {
                        self.lang = r.language.clone(); // lock auto-detected language after first confident segment
                    }
                    if !text.is_empty() && !is_hallucination(&text, p.audio.len()) {
                        let seg = Segment {
                            id: p.id,
                            start_s: self.t_s(p.start_frame as usize * FRAME_SAMPLES),
                            end_s: self.t_s(p.end_frame as usize * FRAME_SAMPLES),
                            text: text.clone(),
                            language: r.language.clone(),
                            infer_ms: r.infer_ms,
                            latency_ms: p.speech_end_at.elapsed().as_secs_f64() * 1000.0,
                            reason: p.reason,
                        };
                        if !self.transcript.text.is_empty() {
                            self.transcript.text.push(' ');
                        }
                        self.transcript.text.push_str(&text);
                        self.prompt_text = tail_chars(&self.transcript.text, self.cfg.prompt_chars);
                        self.transcript.segments.push(seg.clone());
                        let _ = self.ev.send(Event::Final(seg));
                    }
                }
                self.pump_finals();
            }
        }
    }

    fn stats(&self) -> Stats {
        Stats {
            audio_s: self.t_s(self.processed),
            wall_s: self.t0.elapsed().as_secs_f64(),
            final_rtf: if self.final_audio_s > 0.0 { self.infer_ms_total / 1000.0 / self.final_audio_s } else { 0.0 },
            infer_ms_total: self.infer_ms_total,
            pending_finals: self.pending.len() + self.in_flight.is_some() as usize,
            partials_done: self.partials_done,
            partials_dropped: self.engine.dropped_partials(),
            backend: match &self.engine.info.device { Some(d) => format!("{} ({d})", self.engine.info.backend), None => self.engine.info.backend.clone() },
        }
    }

    fn maybe_stats(&mut self) {
        if self.last_stats.elapsed() >= Duration::from_secs(1) {
            self.last_stats = Instant::now();
            let _ = self.ev.send(Event::Stats(self.stats()));
        }
    }

    fn finish(mut self) -> Transcript {
        self.transcript.stats = self.stats();
        self.transcript.language = self.lang.clone();
        self.transcript.engine = Some(self.engine.info.clone());
        self.transcript
    }
}

pub fn tail_chars(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        return s.to_string();
    }
    let skip = s.chars().count() - n;
    let t: String = s.chars().skip(skip).collect();
    // start at a word boundary
    if s.chars().nth(skip.saturating_sub(1)).map_or(false, |c| c.is_whitespace()) {
        return t;
    }
    match t.find(' ') {
        Some(i) => t[i + 1..].to_string(),
        None => t,
    }
}

fn norm_word(w: &str) -> String {
    w.chars().filter(|c| c.is_alphanumeric()).flat_map(|c| c.to_lowercase()).collect()
}

/// Remove words at the start of `new` that repeat the end of `prev` (overlap carried across a forced cut).
pub fn strip_overlap(prev: &str, new: &str) -> String {
    let pw: Vec<String> = prev.split_whitespace().map(norm_word).collect();
    let nw: Vec<&str> = new.split_whitespace().collect();
    let nn: Vec<String> = nw.iter().map(|w| norm_word(w)).collect();
    let max_k = 12.min(pw.len()).min(nn.len());
    for k in (1..=max_k).rev() {
        if pw[pw.len() - k..] == nn[..k] {
            return nw[k..].join(" ");
        }
    }
    new.to_string()
}

fn is_hallucination(text: &str, audio_samples: usize) -> bool {
    let n = norm_word(&text.replace(' ', ""));
    if n.is_empty() {
        return true;
    }
    if audio_samples > 3 * 16_000 {
        return false;
    }
    const JUNK: [&str; 8] =
        ["thankyou", "thanksforwatching", "gracias", "graciasporver", "subtitlesbytheamaraorgcommunity", "suscribete", "music", "musica"];
    JUNK.contains(&n.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlap_is_stripped() {
        assert_eq!(strip_overlap("we agreed to ship the beta on April", "ship the beta on April 2 and then"), "2 and then");
        assert_eq!(strip_overlap("hello there", "something else"), "something else");
        assert_eq!(strip_overlap("", "abc def"), "abc def");
    }

    #[test]
    fn tail_cuts_at_word_boundary() {
        assert_eq!(tail_chars("one two three four", 10), "three four");
        assert_eq!(tail_chars("short", 50), "short");
    }

    #[test]
    fn hallucination_filter_only_short_clips() {
        assert!(is_hallucination("Thank you.", 16_000));
        assert!(!is_hallucination("Thank you.", 16_000 * 6));
        assert!(!is_hallucination("Real sentence here", 16_000));
    }
}
