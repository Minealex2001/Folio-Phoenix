//! A recording session: takes audio from a source, writes it to the session folder as it comes
//! (segments + journal, see [`crate::journal`]), cuts each track into utterances, has them
//! transcribed, and at the end writes the meeting's audio and the final lines.
//!
//! "Tú" is whatever the microphone track says, "Otros" whatever the system output says. With
//! loudspeakers the microphone also hears the others: a microphone frame quieter than half the system
//! frame is not voice, and at the end a microphone line that repeats an overlapping system line is
//! dropped. When the recording stops, speaker separation ([`crate::speakers`]) may name the voices of the
//! system track «Hablante 1..N»; if it is off, has no models or fails, they stay "Otros".

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use web_time::{Duration, Instant};

use serde_json::Value;

use crate::dsp;
use crate::journal::{self, FINAL_AUDIO, Journal, Rec, SEG_CHANNELS, SEG_RATE, SEG_SAMPLES};
use crate::proto::{Event, Lane, Line, ProblemKind, Step};
use crate::source::AudioSource;
use crate::speakers::{self, DiarLoader};
use crate::transcribe::{self, Loader, Out, Queue, Request};
use crate::vad::{FRAME, Segmenter, Track, Utterance, Vad};

pub type Emit = Arc<dyn Fn(Event) + Send + Sync>;

/// Commands to a running session.
#[derive(Clone, Debug, PartialEq)]
pub enum Ctl {
    Pause,
    Resume,
    Bookmark(String),
    Marks(Vec<crate::proto::Mark>),
    /// Silence one track (`true`) or bring it back.
    Mute(Lane, bool),
    Meta(Value),
    Stop,
}

/// Whose voices are told apart, and with what: what the computer plays, or the only track of a phone.
pub type Split = (Lane, DiarLoader);

pub struct Config {
    pub dir: PathBuf,
    pub resume: bool,
    pub language: Option<String>,
    pub live: bool,
    pub model_name: String,
    pub meta: Value,
    pub mic: bool,
    pub system: bool,
    /// Speaker separation at the end (`None`: off).
    pub speakers: Option<Split>,
    /// The source can wait (audio recorded before): take no more while the transcription is behind, instead of holding
    /// it all in memory.
    pub patient: bool,
    /// Only record ([`crate::proto::StartArgs::far`]).
    pub far: bool,
    /// The model is light enough to write the turn being spoken again and again.
    pub quick: bool,
    /// Another model for the partial lines ([`crate::proto::StartArgs::live_model`]).
    pub live_loader: Option<Loader>,
}

/// When the turn being spoken is written again.
struct Pace {
    every: Duration,
    /// The least of it (samples) that is worth writing, and how much more there has to be each time.
    from: usize,
    more: usize,
}

const PACE: Pace = Pace { every: Duration::from_millis(900), from: 16_000, more: 8_000 };
const PACE_QUICK: Pace = Pace { every: Duration::from_millis(350), from: 9_600, more: 4_800 };

/// Below this much free disk the warning is shown; below [`DISK_STOP`] recording stops.
pub const DISK_WARN: u64 = 2 * 1024 * 1024 * 1024;
pub const DISK_STOP: u64 = 300 * 1024 * 1024;
/// Disk used per minute of meeting: stereo segments plus the mono copy at the end.
pub const BYTES_PER_MINUTE: u64 = 16_000 * 2 * 3 * 60;

fn now_ms() -> i64 {
    web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

struct Core {
    dir: PathBuf,
    journal: Journal,
    emit: Emit,
    language: Option<String>,
    model_name: String,
    queue: Queue,
    results: Receiver<Out>,
    lines: Vec<Line>,
    last_text: [String; 2],
    finals_sent: u64,
    finals_done: u64,
    diar: Option<Split>,
    far: bool,
    /// Lines somebody else heard: they keep their words, whoever speaks.
    whole: bool,
    /// Nothing goes to the disk.
    fleeting: bool,
    /// The model of the partial lines, when it is another.
    quick: Option<(Queue, Receiver<Out>)>,
    /// The turn (its start) that model could not write: the other one tries.
    quick_not: [Option<i64>; 2],
    open: [Open; 2],
}

/// What a track says that is not final yet.
pub(crate) struct Open {
    /// Turns that ended and wait for their final text: when they began and what was on the screen.
    closed: VecDeque<(i64, String)>,
    /// The one being spoken.
    now: Option<(i64, String)>,
    /// When the last one that ended began.
    last: i64,
}

impl Default for Open {
    fn default() -> Self {
        Self { closed: VecDeque::new(), now: None, last: -1 }
    }
}

impl Open {
    pub(crate) fn close(&mut self, start_ms: i64) {
        let text = self.now.take().filter(|n| n.0 == start_ms).map(|n| n.1).unwrap_or_default();
        self.closed.push_back((start_ms, text));
        self.last = start_ms;
    }
    /// A partial text came; `false` when its turn has ended meanwhile, and its final text is on its way.
    pub(crate) fn write(&mut self, start_ms: i64, text: &str) -> bool {
        if self.over(start_ms) {
            return false;
        }
        self.now = Some((start_ms, text.to_string()));
        true
    }
    fn over(&self, start_ms: i64) -> bool {
        start_ms <= self.last
    }
    pub(crate) fn settle(&mut self, start_ms: i64) {
        self.closed.retain(|c| c.0 > start_ms);
    }
    pub(crate) fn text(&self) -> Option<(i64, String)> {
        let all: Vec<_> = self.closed.iter().chain(&self.now).filter(|t| !t.1.is_empty()).collect();
        Some((all.first()?.0, all.iter().map(|t| t.1.as_str()).collect::<Vec<_>>().join(" ")))
    }
}

impl Core {
    fn submit(&mut self, lane: Lane, u: Utterance) {
        if self.far {
            return;
        }
        let prompt = Some(self.last_text[lane.index()].clone()).filter(|p| !p.is_empty());
        self.open[lane.index()].close(u.start_ms);
        self.quick_not[lane.index()] = None;
        self.queue.submit(Request { lane, start_ms: u.start_ms, end_ms: u.end_ms, audio: u.audio, partial: false, prompt, language: self.language.clone() });
        self.finals_sent += 1;
    }

    /// Nobody is writing a partial line, nor should be writing something else first.
    fn partial_free(&self) -> bool {
        self.quick.as_ref().map_or_else(|| self.queue.idle(), |(q, _)| q.idle())
    }

    /// Have the turn being spoken written: by the light model if there is one and it can.
    fn ask_partial(&mut self, lane: Lane, start_ms: i64, audio: Vec<f32>) {
        let r = Request { lane, start_ms, end_ms: start_ms + audio.len() as i64 / 16, audio, partial: true, prompt: None, language: self.language.clone() };
        match &self.quick {
            Some((q, _)) if self.quick_not[lane.index()] != Some(start_ms) => q.submit(r),
            _ if self.queue.idle() => self.queue.submit(r),
            _ => {}
        }
    }

    fn partial(&mut self, live: bool, r: &transcribe::Reply) {
        if live && !r.aborted && r.error.is_none() && !transcribe::is_hallucination(&r.text) && self.open[r.lane.index()].write(r.start_ms, r.text.trim()) {
            self.say_open(r.lane);
        }
    }

    fn say_open(&self, lane: Lane) {
        if let Some((start_ms, text)) = self.open[lane.index()].text() {
            (self.emit)(Event::Partial { lane, start_ms, text });
        }
    }

    /// What the light model sent.
    fn drain_quick(&mut self, live: bool) {
        loop {
            let Some(Ok(out)) = self.quick.as_ref().map(|(_, rx)| rx.try_recv()) else { return };
            match out {
                Out::Ready(Ok(r)) => (self.emit)(Event::Log { message: format!("live text: {} loaded in {} ms", r.model, r.load_ms) }),
                Out::Ready(Err(e)) => {
                    (self.emit)(Event::Log { message: format!("live text: not loaded, the other model writes it ({e})") });
                    self.quick = None;
                }
                Out::Done(r) => match &r.error {
                    Some(e) => {
                        let k = r.lane.index();
                        if !self.open[k].over(r.start_ms) && self.quick_not[k].replace(r.start_ms) != Some(r.start_ms) {
                            (self.emit)(Event::Log { message: format!("live text: the other model writes this turn ({e})") });
                        }
                    }
                    None => self.partial(live, &r),
                },
            }
        }
    }

    /// Handle what the transcription thread sent. `live`: forward partial lines.
    fn drain(&mut self, live: bool, wait: Option<Duration>) {
        let mut first = true;
        loop {
            let msg = match (first, wait) {
                (true, Some(w)) => match self.results.recv_timeout(w) {
                    Ok(m) => m,
                    Err(RecvTimeoutError::Timeout) => return,
                    Err(RecvTimeoutError::Disconnected) => return,
                },
                _ => match self.results.try_recv() {
                    Ok(m) => m,
                    Err(_) => return,
                },
            };
            first = false;
            match msg {
                Out::Ready(Ok(r)) => {
                    (self.emit)(Event::Ready { backend: r.backend.clone(), device: r.device.clone(), model: if self.model_name.is_empty() { r.model.clone() } else { self.model_name.clone() }, load_ms: r.load_ms });
                    if let Some(why) = r.gpu_fallback {
                        (self.emit)(Event::Problem { kind: ProblemKind::NoGpu, message: why, free_mb: None });
                    }
                }
                Out::Ready(Err(e)) => (self.emit)(Event::Problem { kind: ProblemKind::ModelLoad, message: e, free_mb: None }),
                Out::Done(r) if r.partial => self.partial(live, &r),
                Out::Done(r) => {
                    self.finals_done += 1;
                    let text = r.text.trim().to_string();
                    let keep = r.error.is_none() && !transcribe::is_hallucination(&text);
                    self.open[r.lane.index()].settle(r.start_ms);
                    let stored = if keep { text.clone() } else { String::new() };
                    let _ = self.journal.add(&Rec::Text { lane: r.lane, start_ms: r.start_ms, end_ms: r.end_ms, text: stored }, false);
                    if keep {
                        let tail: String = text.chars().rev().take(200).collect::<Vec<_>>().into_iter().rev().collect();
                        self.last_text[r.lane.index()] = tail;
                        let line = Line { lane: r.lane, start_ms: r.start_ms, end_ms: r.end_ms, text, speaker: None };
                        self.lines.push(line.clone());
                        (self.emit)(Event::Final(line));
                        // (a final line takes the partial one off the screen: what is not final yet goes back)
                        if live {
                            self.say_open(r.lane);
                        }
                    } else if live {
                        // it was nothing after all: what was on the screen for it goes away
                        let (start_ms, text) = self.open[r.lane.index()].text().unwrap_or((r.start_ms, String::new()));
                        (self.emit)(Event::Partial { lane: r.lane, start_ms, text });
                    }
                }
            }
        }
    }

    /// Wait for every queued utterance, reporting progress.
    fn wait_all(&mut self) {
        let base = self.finals_done;
        let total = (self.finals_sent - base).max(1) as u32;
        (self.emit)(Event::Progress { step: Step::Transcribe, done: 0, total });
        let mut last = u64::MAX;
        while self.queue.pending_finals() > 0 || self.finals_done < self.finals_sent {
            self.drain(false, Some(Duration::from_millis(200)));
            if self.finals_done != last {
                last = self.finals_done;
                (self.emit)(Event::Progress { step: Step::Transcribe, done: (self.finals_done - base) as u32, total });
            }
        }
        (self.emit)(Event::Progress { step: Step::Transcribe, done: total, total });
    }

    /// Speakers, the meeting's audio, the journal's last word, and `finished`.
    fn finish(mut self, duration_ms: i64, segs: &[(u32, i64, u32)]) {
        self.wait_all();
        let mut lines = std::mem::take(&mut self.lines);
        let mut voices = Vec::new();
        match self.diar.take().filter(|(on, _)| lines.iter().any(|l| l.lane == *on)) {
            Some((on, load)) => {
                (self.emit)(Event::Progress { step: Step::Speakers, done: 0, total: 100 });
                let _ = self.journal.add(&Rec::Speakers, true);
                let t0 = Instant::now();
                let keep = lines.clone();
                // never lose or block a recording over this: any failure (or panic) keeps "Otros"
                match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.separate(on, load, keep, duration_ms, segs))) {
                    Ok(Ok((l, v))) => {
                        (self.emit)(Event::Log { message: format!("speakers: {} in {} ms", count_speakers(&l), t0.elapsed().as_millis()) });
                        lines = l;
                        voices = v;
                    }
                    Ok(Err(e)) => (self.emit)(Event::Log { message: format!("speakers: {e}; falling back to \"Others\"") }),
                    Err(_) => (self.emit)(Event::Log { message: "speakers: internal failure; falling back to \"Others\"".into() }),
                }
            }
            None => (self.emit)(Event::Progress { step: Step::Speakers, done: 0, total: 1 }),
        }
        let lines = dedupe_echo(lines);
        (self.emit)(Event::Progress { step: Step::Speakers, done: 1, total: 1 });
        let audio = match (!self.fleeting).then(|| write_final_audio(&self.dir, segs, &self.emit)).transpose() {
            Ok(p) => p,
            Err(e) => {
                (self.emit)(Event::Problem { kind: ProblemKind::Unexpected, message: folio_i18n::tr!("meet-lib-write-audio", error = e.to_string()), free_mb: None });
                None
            }
        };
        let _ = self.journal.add(&Rec::Finished { duration_ms, audio: audio.as_ref().map(|_| FINAL_AUDIO.to_string()), model: self.model_name.clone() }, true);
        // «Voces conocidas»: one print per «Hablante N», just before `finished` (protocol 7)
        if !voices.is_empty() {
            (self.emit)(Event::Voices { voices });
        }
        (self.emit)(Event::Finished { lines, audio, duration_ms, model: self.model_name.clone() });
    }
}

impl Core {
    /// Name the voices of a track: diarize it in blocks, cut the lines where the speaker changes and
    /// transcribe the pieces again (cleaner than cutting the text at Whisper's word times, ±0.3–0.5 s).
    /// Progress 0–80 % for the voices, 80–100 % for the pieces.
    fn separate(&mut self, on: Lane, load: DiarLoader, lines: Vec<Line>, duration_ms: i64, segs: &[(u32, i64, u32)]) -> Result<(Vec<Line>, Vec<crate::proto::VoicePrint>), String> {
        let emit = self.emit.clone();
        let mut last = 0;
        let mut step = move |p: u32| {
            if p != last {
                last = p;
                emit(Event::Progress { step: Step::Speakers, done: p, total: 100 });
            }
        };
        let mut d = load()?;
        let dir = self.dir.clone();
        // the app's hint, as the journal has it now (`start` or a later `meta`; also after a crash)
        let expected = journal::read(&dir).ok().and_then(|s| crate::proto::expected_speakers(&s.meta));
        if let Some(note) = d.take_note() {
            (self.emit)(Event::Log { message: format!("speakers: {note}") });
        }
        let mut read = |a: i64, b: i64| read_track(&dir, segs, on, a, b);
        let sep = match speakers::separate(d.as_mut(), duration_ms, speakers::BLOCK_MS, expected, &speakers::Tuning::default(), &mut read, &mut |f| step((f * 80.0) as u32)) {
            Ok(s) => s,
            // the preferred engine failed: the block engine, once, before giving up on names
            Err(e) => match d.fallback() {
                Some(mut fb) => {
                    (self.emit)(Event::Log { message: format!("speakers: {} failed ({e}); using {}", d.model(), fb.model()) });
                    drop(d);
                    speakers::separate(fb.as_mut(), duration_ms, speakers::BLOCK_MS, expected, &speakers::Tuning::default(), &mut read, &mut |f| step((f * 80.0) as u32))?
                }
                None => return Err(e),
            },
        };
        // numbers only (privacy): how the voices were grouped, to judge real calls without hearing them
        (self.emit)(Event::Log { message: format!("speakers: {}", sep.stats) });
        let turns = sep.turns.clone();
        if turns.is_empty() {
            return Err(folio_i18n::tr!("meet-lib-no-voices"));
        }
        let plans: Vec<Vec<speakers::Piece>> = lines.iter().map(|l| if l.lane == on { speakers::plan_line(l.start_ms, l.end_ms, &turns) } else { Vec::new() }).collect();
        let mut asked = 0usize;
        for p in plans.iter().filter(|p| p.len() > 1 && !self.whole).flatten() {
            let audio = read_track(&self.dir, segs, on, p.start_ms, p.end_ms);
            self.queue.submit(Request { lane: on, start_ms: p.start_ms, end_ms: p.end_ms, audio, partial: false, prompt: None, language: self.language.clone() });
            asked += 1;
        }
        let mut texts: HashMap<(i64, i64), String> = HashMap::new();
        let mut got = 0usize;
        while got < asked {
            match self.results.recv() {
                Ok(Out::Done(r)) if !r.partial => {
                    got += 1;
                    let t = r.text.trim();
                    if r.error.is_none() && !transcribe::is_hallucination(t) {
                        texts.insert((r.start_ms, r.end_ms), t.to_string());
                    }
                    step(80 + (got * 20 / asked) as u32);
                }
                Ok(_) => {}
                Err(_) => return Err(folio_i18n::tr!("meet-lib-transcription-stopped")),
            }
        }
        step(100);
        let (lines, names) = speakers::label_named(lines, &plans, &texts);
        let voices = speakers::voices(&sep, &names);
        Ok((lines, voices))
    }
}

fn count_speakers(lines: &[Line]) -> usize {
    let mut s: Vec<&str> = lines.iter().filter_map(|l| l.speaker.as_deref()).collect();
    s.sort();
    s.dedup();
    s.len()
}

/// One track of the stored segments between two recording times, 16 kHz (silence where nothing is stored).
pub(crate) fn read_track(dir: &Path, segs: &[(u32, i64, u32)], lane: Lane, from_ms: i64, to_ms: i64) -> Vec<f32> {
    let per_ms = SEG_RATE as i64 / 1000;
    let mut out = vec![0f32; ((to_ms - from_ms).max(0) * per_ms) as usize];
    for (n, t0, frames) in segs {
        if t0 + *frames as i64 / per_ms <= from_ms || *t0 >= to_ms {
            continue;
        }
        let Ok((ch, _, s)) = crate::wav::read_i16(&journal::seg_path(dir, *n)) else { continue };
        let base = (t0 - from_ms) * per_ms;
        for (i, f) in s.chunks_exact(ch.max(1) as usize).enumerate() {
            let j = base + i as i64;
            if j >= out.len() as i64 {
                break;
            }
            if j >= 0 {
                out[j as usize] = dsp::from_i16(*f.get(lane.index()).unwrap_or(&0));
            }
        }
    }
    out
}

/// Words of a line, lower-case, without punctuation.
fn words(t: &str) -> Vec<String> {
    t.split_whitespace().map(|w| w.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase()).filter(|w| !w.is_empty()).collect()
}

/// Drop microphone lines that repeat a system line spoken at the same time (loudspeaker echo).
/// The result is in time order.
pub fn dedupe_echo(mut lines: Vec<Line>) -> Vec<Line> {
    let sys: Vec<Line> = lines.iter().filter(|l| l.lane == Lane::System).cloned().collect();
    lines.retain(|m| {
        if m.lane != Lane::Mic {
            return true;
        }
        let mw = words(&m.text);
        !sys.iter().any(|s| {
            let overlap = (m.end_ms.min(s.end_ms) - m.start_ms.max(s.start_ms)).max(0);
            if overlap * 2 < (m.end_ms - m.start_ms).max(1) {
                return false;
            }
            let sw = words(&s.text);
            let common = mw.iter().filter(|w| sw.contains(w)).count();
            !mw.is_empty() && common * 2 >= mw.len()
        })
    });
    lines.sort_by_key(|l| (l.start_ms, l.lane.index()));
    lines
}

/// Concatenate the segments into the meeting's audio: 16 kHz mono, both tracks mixed.
fn write_final_audio(dir: &Path, segs: &[(u32, i64, u32)], emit: &Emit) -> std::io::Result<PathBuf> {
    let path = dir.join(FINAL_AUDIO);
    let tmp = dir.join("audio.wav.part");
    let mut w = crate::wav::WavWriter::create(&tmp, 1, SEG_RATE)?;
    let total = segs.len().max(1) as u32;
    for (i, (n, _, _)) in segs.iter().enumerate() {
        let (ch, _, s) = crate::wav::read_i16(&journal::seg_path(dir, *n))?;
        let mono: Vec<i16> = if ch == 2 { s.chunks_exact(2).map(|p| (p[0] as i32 + p[1] as i32).clamp(-32767, 32767) as i16).collect() } else { s };
        w.write(&mono)?;
        if i % 20 == 0 {
            emit(Event::Progress { step: Step::Audio, done: i as u32, total });
        }
    }
    w.finish()?;
    std::fs::rename(&tmp, &path)?;
    emit(Event::Progress { step: Step::Audio, done: total, total });
    Ok(path)
}

/// Feed the parts of the stored segments not yet transcribed (per track, from where its last line ended)
/// through fresh detectors and queue what they find. Used by recovery and by a resumed session.
fn catch_up(core: &mut Core, dir: &Path, st: &journal::State) {
    let from = [Lane::Mic, Lane::System].map(|l| st.transcribed_until(l).max(st.far_until));
    let mut tracks = [Track::new(from[0]), Track::new(from[1])];
    let on = [st.mic, st.system];
    for (n, t0, frames) in &st.segs {
        let end = t0 + *frames as i64 * 1000 / SEG_RATE as i64;
        if end <= from[0].min(from[1]) {
            continue;
        }
        let Ok((ch, _, s)) = crate::wav::read_i16(&journal::seg_path(dir, *n)) else { continue };
        for lane in [Lane::Mic, Lane::System] {
            let k = lane.index();
            if !on[k] || end <= from[k] {
                continue;
            }
            let skip = ((from[k] - t0).max(0) * SEG_RATE as i64 / 1000) as usize;
            let x: Vec<f32> = s.chunks_exact(ch.max(1) as usize).skip(skip).map(|f| dsp::from_i16(*f.get(k).unwrap_or(&0))).collect();
            for u in tracks[k].feed(&x, |_| true) {
                core.submit(lane, u);
            }
        }
    }
    for lane in [Lane::Mic, Lane::System] {
        if let Some(u) = tracks[lane.index()].flush() {
            core.submit(lane, u);
        }
    }
}

/// Run a recording until `Stop` (or the end of a file source, or the control channel closing), then
/// finish. Blocking: the worker runs it on its own thread.
pub fn record(cfg: Config, source: Box<dyn AudioSource>, loader: Loader, ctl: Receiver<Ctl>, emit: Emit) {
    run(cfg, source, loader, ctl, emit, None);
}

/// What is asked after «Oye Quill»: nothing of it goes to the disk. The first `before` samples may still be the
/// phrase: they are heard, but they are not a sign that somebody goes on speaking (`level`).
pub fn record_spoken(cfg: Config, source: Box<dyn AudioSource>, loader: Loader, ctl: Receiver<Ctl>, emit: Emit, before: usize) {
    run(cfg, source, loader, ctl, emit, Some(before));
}

fn run(mut cfg: Config, mut source: Box<dyn AudioSource>, loader: Loader, ctl: Receiver<Ctl>, emit: Emit, spoken: Option<usize>) {
    let journal = match if spoken.is_some() { Ok(Journal::nowhere()) } else { Journal::open(&cfg.dir) } {
        Ok(j) => j,
        Err(e) => {
            emit(Event::Failed { kind: ProblemKind::Unexpected, message: folio_i18n::tr!("meet-lib-write-dir", dir = cfg.dir.display().to_string(), error = e.to_string()) });
            return;
        }
    };
    let (tx, rx) = channel();
    let queue = if cfg.far { Queue::lazy(loader, tx) } else { Queue::start(loader, tx) };
    let quick = cfg.live_loader.take().map(|l| {
        let (tx, rx) = channel();
        (Queue::start(l, tx), rx)
    });
    let mut core = Core { dir: cfg.dir.clone(), journal, emit: emit.clone(), language: cfg.language.clone(), model_name: cfg.model_name.clone(), queue, results: rx, lines: Vec::new(), last_text: Default::default(), finals_sent: 0, finals_done: 0, diar: cfg.speakers.take(), far: cfg.far, whole: false, fleeting: spoken.is_some(), quick, quick_not: [None; 2], open: Default::default() };

    let mut segs: Vec<(u32, i64, u32)> = Vec::new();
    let mut t_samples: u64 = 0;
    let prev = if cfg.resume { journal::read(&cfg.dir).ok() } else { None };
    match &prev {
        Some(st) => {
            segs = st.segs.clone();
            t_samples = (st.recorded_ms() * SEG_RATE as i64 / 1000) as u64;
            core.lines = st.texts.iter().filter(|l| !l.text.is_empty()).cloned().collect();
            let _ = core.journal.add(&Rec::Resumed { at_ms: st.recorded_ms() }, true);
            catch_up(&mut core, &cfg.dir, st);
        }
        None => {
            let _ = core.journal.add(&Rec::Start { v: 1, created_ms: now_ms(), mic: cfg.mic, system: cfg.system, language: cfg.language.clone(), model: cfg.model_name.clone(), meta: cfg.meta.clone() }, true);
        }
    }
    let (mic_name, sys_name) = source.names();
    emit(Event::Started { mic: mic_name, system: sys_name, resumed_ms: (t_samples * 1000 / SEG_RATE as u64) as i64 });

    let origin = (t_samples * 1000 / SEG_RATE as u64) as i64;
    let (mut vad_m, mut vad_s) = (Vad::default(), Vad::default());
    let (mut seg_m, mut seg_s) = (Segmenter::new(origin), Segmenter::new(origin));
    let (mut pend_m, mut pend_s): (Vec<f32>, Vec<f32>) = (Vec::new(), Vec::new());
    let (mut buf_m, mut buf_s): (Vec<i16>, Vec<i16>) = (Vec::new(), Vec::new());
    let mut seg_t0 = origin;
    let mut before = spoken.unwrap_or(0);
    let mut seg_n = segs.iter().map(|s| s.0).max().unwrap_or(0);
    let mut paused = false;
    // muted tracks: [mic, system]
    let mut muted = [false; 2];
    let mut stop = false;
    let mut last_level = Instant::now();
    let (mut lvl_m, mut lvl_s): (Vec<f32>, Vec<f32>) = (Vec::new(), Vec::new());
    let mut lvl_muted: Vec<f32> = Vec::new();
    let mut last_partial = Instant::now();
    // how much of the turn being spoken was written last, and which turn it was
    let mut partial_len = [(0i64, 0usize); 2];
    let mut next_disk = Instant::now();
    let mut warned_disk: Option<Instant> = None;
    let mut told: Vec<ProblemKind> = Vec::new();

    let write_seg = |n: u32, t0: i64, m: &mut Vec<i16>, s: &mut Vec<i16>, core: &mut Core, segs: &mut Vec<(u32, i64, u32)>| {
        if core.fleeting {
            m.clear();
            s.clear();
            return;
        }
        let frames = m.len();
        let inter: Vec<i16> = m.iter().zip(s.iter()).flat_map(|(a, b)| [*a, *b]).collect();
        match crate::wav::write_atomic(&journal::seg_path(&core.dir, n), SEG_CHANNELS, SEG_RATE, &inter) {
            Ok(()) => {
                let _ = core.journal.add(&Rec::Seg { n, t0_ms: t0, frames: frames as u32 }, true);
                segs.push((n, t0, frames as u32));
            }
            Err(e) => (core.emit)(Event::Problem { kind: ProblemKind::Unexpected, message: folio_i18n::tr!("meet-lib-save-audio", error = e.to_string()), free_mb: None }),
        }
        m.clear();
        s.clear();
    };

    loop {
        loop {
            match ctl.try_recv() {
                Ok(Ctl::Pause) => paused = true,
                Ok(Ctl::Resume) => paused = false,
                Ok(Ctl::Mute(lane, on)) => muted[lane.index()] = on,
                Ok(Ctl::Bookmark(kind)) => {
                    let at = (t_samples * 1000 / SEG_RATE as u64) as i64;
                    let _ = core.journal.add(&Rec::Bookmark { at_ms: at, kind }, false);
                }
                Ok(Ctl::Marks(marks)) => {
                    let _ = core.journal.add(&Rec::Marks { marks }, false);
                }
                Ok(Ctl::Meta(m)) => {
                    let _ = core.journal.add(&Rec::Meta { meta: m }, true);
                }
                Ok(Ctl::Stop) => stop = true,
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                // Folio (or the worker's command loop) is gone: finish cleanly so the audio is complete.
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    stop = true;
                    break;
                }
            }
        }
        let mut pulled = if cfg.patient && core.queue.pending_finals() > 6 { Default::default() } else { source.pull() };
        // a muted track records silence: zeroed here, before anything keeps, measures or transcribes it
        // (the muted microphone is only measured first, for "you are talking muted")
        if muted[0] && !paused {
            lvl_muted.extend_from_slice(&pulled.mic);
        }
        if muted[0] {
            pulled.mic.iter_mut().for_each(|x| *x = 0.0);
        }
        if muted[1] {
            pulled.system.iter_mut().for_each(|x| *x = 0.0);
        }
        for (kind, message) in pulled.problems {
            if kind == ProblemKind::Recovered {
                told.retain(|k| !matches!(k, ProblemKind::MicLost | ProblemKind::SystemLost));
                emit(Event::Log { message });
                continue;
            }
            if !told.contains(&kind) {
                told.push(kind);
                emit(Event::Problem { kind, message, free_mb: None });
            }
        }
        if !paused && !pulled.mic.is_empty() {
            let old = before.min(pulled.mic.len());
            before -= old;
            lvl_m.extend_from_slice(&pulled.mic[old..]);
            lvl_s.extend_from_slice(&pulled.system[old..]);
            pend_m.extend_from_slice(&pulled.mic);
            pend_s.extend_from_slice(&pulled.system);
            let n = pulled.mic.len();
            for i in 0..n {
                buf_m.push(dsp::to_i16(pulled.mic[i]));
                buf_s.push(dsp::to_i16(pulled.system[i]));
                if buf_m.len() >= SEG_SAMPLES {
                    seg_n += 1;
                    write_seg(seg_n, seg_t0, &mut buf_m, &mut buf_s, &mut core, &mut segs);
                    seg_t0 = ((t_samples + i as u64 + 1) * 1000 / SEG_RATE as u64) as i64;
                }
            }
            t_samples += n as u64;
            let mut at = 0;
            while pend_m.len() - at >= FRAME {
                let (fm, fs) = (&pend_m[at..at + FRAME], &pend_s[at..at + FRAME]);
                let (rm, rs) = (dsp::rms(fm), dsp::rms(fs));
                let vm = vad_m.frame(rm) && cfg.mic && !(rs > 0.006 && rm < rs * 0.5);
                let vs = vad_s.frame(rs) && cfg.system;
                if let Some(u) = seg_m.push(fm, vm) {
                    core.submit(Lane::Mic, u);
                }
                if let Some(u) = seg_s.push(fs, vs) {
                    core.submit(Lane::System, u);
                }
                at += FRAME;
            }
            pend_m.drain(..at);
            pend_s.drain(..at);
        }
        core.drain(cfg.live, None);
        core.drain_quick(cfg.live);
        // a partial line for the turn being spoken, when the model has nothing else to do
        let light = if core.quick.is_some() { core.quick_not == [None; 2] } else { cfg.quick };
        let pace = if light { PACE_QUICK } else { PACE };
        if cfg.live && !cfg.far && last_partial.elapsed() >= pace.every && core.partial_free() {
            for (k, seg) in [(0usize, &seg_m), (1, &seg_s)] {
                if let Some((start, audio)) = seg.current()
                    && audio.len() >= pace.from
                    && audio.len() >= (if partial_len[k].0 == start { partial_len[k].1 + pace.more } else { 0 })
                {
                    partial_len[k] = (start, audio.len());
                    let lane = if k == 0 { Lane::Mic } else { Lane::System };
                    core.ask_partial(lane, start, audio);
                    last_partial = Instant::now();
                    break;
                }
            }
        }
        if last_level.elapsed() >= Duration::from_millis(100) {
            let t_ms = (t_samples * 1000 / SEG_RATE as u64) as i64;
            let muted_mic = muted[0].then(|| dsp::meter(dsp::rms(&lvl_muted)));
            emit(Event::Level { t_ms, mic: dsp::meter(dsp::rms(&lvl_m)), system: dsp::meter(dsp::rms(&lvl_s)), muted_mic });
            lvl_muted.clear();
            lvl_m.clear();
            lvl_s.clear();
            last_level = Instant::now();
        }
        if Instant::now() >= next_disk {
            next_disk = Instant::now() + Duration::from_secs(15);
            if let Some(free) = crate::sys::disk_free(&cfg.dir) {
                if free < DISK_STOP {
                    emit(Event::Problem { kind: ProblemKind::DiskLow, message: folio_i18n::tr!("meet-lib-disk-full"), free_mb: Some(free / 1_048_576) });
                    stop = true;
                } else if free < DISK_WARN && warned_disk.is_none_or(|t| t.elapsed() > Duration::from_secs(300)) {
                    warned_disk = Some(Instant::now());
                    emit(Event::Problem { kind: ProblemKind::DiskLow, message: folio_i18n::tr!("meet-lib-disk-minutes", minutes = free / BYTES_PER_MINUTE), free_mb: Some(free / 1_048_576) });
                }
            }
        }
        if stop || pulled.ended {
            break;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    drop(source);
    // (nobody is talking any more)
    core.quick = None;

    // close what is open
    if !pend_m.is_empty() {
        let k = pend_m.len();
        pend_m.resize(FRAME, 0.0);
        pend_s.resize(FRAME, 0.0);
        let _ = k;
        let (rm, rs) = (dsp::rms(&pend_m), dsp::rms(&pend_s));
        if let Some(u) = seg_m.push(&pend_m, vad_m.frame(rm) && cfg.mic) {
            core.submit(Lane::Mic, u);
        }
        if let Some(u) = seg_s.push(&pend_s, vad_s.frame(rs) && cfg.system) {
            core.submit(Lane::System, u);
        }
    }
    if let Some(u) = seg_m.flush() {
        core.submit(Lane::Mic, u);
    }
    if let Some(u) = seg_s.flush() {
        core.submit(Lane::System, u);
    }
    if !buf_m.is_empty() {
        seg_n += 1;
        write_seg(seg_n, seg_t0, &mut buf_m, &mut buf_s, &mut core, &mut segs);
    }
    let duration_ms = (t_samples * 1000 / SEG_RATE as u64) as i64;
    let _ = core.journal.add(&Rec::Stopped { duration_ms }, true);
    if cfg.far {
        return emit(Event::Recorded { duration_ms });
    }
    core.finish(duration_ms, &segs);
}

/// Finish a session from its folder alone (the worker or Folio died while it recorded or processed, or somebody else
/// heard it: only what they did not is transcribed).
pub fn recover(dir: &Path, loader: Loader, language: Option<String>, model_name: String, speakers: Option<Split>, emit: Emit) {
    let st = match journal::read(dir) {
        Ok(s) if s.started => s,
        Ok(_) => {
            emit(Event::Failed { kind: ProblemKind::Unexpected, message: folio_i18n::tr!("meet-lib-not-started") });
            return;
        }
        Err(e) => {
            emit(Event::Failed { kind: ProblemKind::Unexpected, message: folio_i18n::tr!("meet-lib-read-recording", error = e.to_string()) });
            return;
        }
    };
    // segments on disk may have a header that was never fixed; whole files are renamed in place, so
    // only the journal decides what counts
    let journal = match Journal::open(dir) {
        Ok(j) => j,
        Err(e) => {
            emit(Event::Failed { kind: ProblemKind::Unexpected, message: e.to_string() });
            return;
        }
    };
    let (tx, rx) = channel();
    let language = language.or(st.language.clone());
    let model_name = if model_name.is_empty() { st.model.clone() } else { model_name };
    let mut core = Core { dir: dir.to_path_buf(), journal, emit: emit.clone(), language, model_name, queue: Queue::lazy(loader, tx), results: rx, lines: st.texts.iter().filter(|l| !l.text.is_empty()).cloned().chain(crate::far::lines(&st, &st.far)).collect(), last_text: Default::default(), finals_sent: 0, finals_done: 0, diar: None, far: false, whole: st.far_until > 0, fleeting: false, quick: None, quick_not: [None; 2], open: Default::default() };
    // a crash during speaker separation is not repeated: the recording is finished without it
    if st.speakers_tried && st.finished.is_none() && speakers.is_some() {
        emit(Event::Log { message: "speakers: skipped (the previous attempt did not finish)".into() });
    } else if st.far.iter().all(|b| b.who == 0) {
        // else whoever heard it already said who speaks
        core.diar = speakers;
    }
    for m in &st.bookmarks {
        emit(Event::Bookmark { at_ms: m.at_ms, kind: m.kind.clone(), label: m.label.clone() });
    }
    let duration_ms = st.stopped.unwrap_or_else(|| st.recorded_ms());
    if st.finished.is_none() {
        catch_up(&mut core, dir, &st);
        if st.stopped.is_none() {
            let _ = core.journal.add(&Rec::Stopped { duration_ms }, true);
        }
    }
    core.drain(false, None);
    core.finish(duration_ms, &st.segs);
}
