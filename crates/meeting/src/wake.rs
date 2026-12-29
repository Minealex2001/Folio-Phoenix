//! «Oye Quill»: the wake phrase, heard on the device ([`Wake`], feature `sherpa`). Off unless the user turns it on.
//!
//! Sound goes through three steps, the dear ones only when the cheap one asks for them:
//! 1. [`Gate`]: how loud it is. While nobody talks nothing else runs.
//! 2. While somebody talks, sherpa-onnx's keyword spotter over a small Spanish model that writes *sounds*, not words, looks for
//!    /oʝekil/ said in several ways ([`FULL`]).
//! 3. When the voice stops, the last two seconds are looked at again for the phrase with its last sound lost ([`CUT`]), as in a bare
//!    «Oye Quill.»: only good when it is the last thing said.
//!
//! With a [`Voice`] learnt ([`Lesson`]), the phrase counts only if it sounds like it (`eval/2026-12-29/voz.md`).
//!
//! Nothing heard is kept, written or logged: five seconds live in memory while somebody talks and are overwritten.
//! Numbers, model, licence and what it does not do well: `crates/meeting/eval/2026-12-28/oye-quill.md`.

#![cfg_attr(not(feature = "sherpa"), allow(dead_code))]

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::models::{self, ModelSpec, OnDisk};

/// How easily it wakes: more heard, more false alarms.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sensitivity {
    Low,
    #[default]
    Normal,
    High,
}

macro_rules! m {
    ($id:literal, $file:literal, $bytes:literal, $sha:literal) => {
        ModelSpec {
            id: $id,
            file: concat!("oye-quill-es/", $file),
            name: "Oye Quill",
            label: "Zipformer (Bookbot)",
            bytes: $bytes,
            sha256: $sha,
            url: Some(concat!("https://huggingface.co/bookbot/sherpa-onnx-zipformer-streaming-robust-es-v0/resolve/84292e7be72913202e1cf857ca76a8ae7cbc5760/", $file)),
            unpack: None,
        }
    };
}

/// The model (Apache-2.0): encoder, decoder and joiner of a streaming transducer that writes Spanish phonemes. Downloaded with
/// [`models::Download`] when the option is turned on. Sizes and SHA-256 of the files themselves, at a fixed revision.
pub const MODELS: [ModelSpec; 3] = [
    m!("wake-es-encoder", "encoder-epoch-80-avg-3-chunk-16-left-128.int8.onnx", 26_216_198, "60f6af003fd024ade3eee6e7cd68f601d503f41cb0119de4d14f2440de5aac1e"),
    m!("wake-es-decoder", "decoder-epoch-80-avg-3-chunk-16-left-128.int8.onnx", 303_119, "b91e365a213ad4b1a65d121912835c5161264eeecb97855309d5ee1e4035d01c"),
    m!("wake-es-joiner", "joiner-epoch-80-avg-3-chunk-16-left-128.int8.onnx", 19_987, "edd5093e1cb558901089cb09279323d6c69ce053634c6abd9d9370f0ec0f66a5"),
];

/// What has to be on disk before [`Wake::new`].
pub fn model() -> &'static [ModelSpec] {
    &MODELS
}

/// All of it is in `dir` (the models folder).
pub fn ready(dir: &Path) -> bool {
    MODELS.iter().all(|m| models::on_disk(dir, m) == OnDisk::Ready)
}

/// The model that tells voices apart, only to answer to one of them (CAM++, the same file as the meetings').
pub fn voice_model() -> &'static ModelSpec {
    &models::SPEAKER_MODELS[1]
}

/// [`voice_model`] is in `dir`.
pub fn voice_ready(dir: &Path) -> bool {
    models::on_disk(dir, voice_model()) == OnDisk::Ready
}

/// How somebody sounds when saying the phrase: only numbers, one row each time it was said. Biometric: of this device alone, in the
/// place where it keeps its secrets, never in a log.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Voice(Vec<Vec<f32>>);

impl std::fmt::Debug for Voice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Voice({})", self.0.len())
    }
}

impl Voice {
    const FORM: u8 = 1;

    /// To be kept: a byte for each number, which is all it takes to compare.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut b = vec![Self::FORM, self.0.len() as u8];
        for r in &self.0 {
            b.extend((r.len() as u16).to_le_bytes());
            let top = r.iter().fold(1e-9_f32, |a, x| a.max(x.abs()));
            b.extend(r.iter().map(|x| (x / top * 127.0).round() as i8 as u8));
        }
        b
    }

    pub fn from_bytes(b: &[u8]) -> Option<Self> {
        let (head, mut rest) = b.split_at_checked(2)?;
        if head[0] != Self::FORM || head[1] == 0 {
            return None;
        }
        let mut all = Vec::new();
        for _ in 0..head[1] {
            let (n, more) = rest.split_at_checked(2)?;
            let (row, more) = more.split_at_checked(u16::from_le_bytes([n[0], n[1]]) as usize)?;
            let mut r: Vec<f32> = row.iter().map(|x| *x as i8 as f32).collect();
            crate::voices::normalise(&mut r);
            all.push(r);
            rest = more;
        }
        rest.is_empty().then_some(Self(all))
    }
}

/// How like the learnt one a voice has to be. It lets in some others so that its owner is seldom left out: measured in
/// `eval/2026-12-29/voz.md`.
const SAME: f32 = 0.3;
/// The same between the times it is said while it learns.
const ALIKE: f32 = 0.35;
/// With the phrase less than this above the noise ([`above`]), the voice is not told: whoever it is, it answers.
/// Neither can it be learnt.
const NOISY: f32 = 5.0;

impl Voice {
    /// How like the learnt voice this print is.
    pub fn like(&self, print: &[f32]) -> f32 {
        let mut mean = vec![0.0; print.len()];
        for r in &self.0 {
            mean.iter_mut().zip(r).for_each(|(m, x)| *m += x);
        }
        crate::voices::normalise(&mut mean);
        crate::voices::cosine(&mean, print)
    }
}

/// Out of `x`, the phrase whose «i» began `end` samples before its end, without the quiet around it.
fn around(x: &[f32], end: usize) -> Vec<f32> {
    let i = x.len().saturating_sub(end);
    let x = &x[i.saturating_sub(HEAD)..(i + REST).min(x.len())];
    let loud: Vec<f32> = x.chunks(FRAME).map(crate::dsp::rms).collect();
    let least = 0.2 * loud.iter().fold(0.0, |a: f32, b| a.max(*b));
    let (Some(a), Some(b)) = (loud.iter().position(|l| *l > least), loud.iter().rposition(|l| *l > least)) else { return Vec::new() };
    x[a.saturating_sub(3) * FRAME..((b + 4) * FRAME).min(x.len())].to_vec()
}

/// How many times louder than the noise of the room `phrase` is, said somewhere in `x`: its most quiet moments are that noise.
fn above(phrase: &[f32], x: &[f32]) -> f32 {
    let mut quiet: Vec<f32> = x.chunks(2 * FRAME).map(crate::dsp::rms).collect();
    quiet.sort_by(f32::total_cmp);
    crate::dsp::rms(phrase) / quiet.get(quiet.len() / 10).copied().unwrap_or(0.0).max(1e-5)
}

/// How a [`Lesson`] goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LessonAt {
    /// Times it was said well, of how many.
    pub heard: u32,
    pub of: u32,
    /// 0..=1, to be drawn.
    pub level: f32,
    /// It has just been said, but it does not count.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub again: Option<Again>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Again {
    Quiet,
    Noise,
    /// It does not sound like the other times.
    Other,
}

impl Again {
    pub fn text(self) -> String {
        match self {
            Again::Quiet => folio_i18n::tr!("assist-mine-louder"),
            Again::Noise => folio_i18n::tr!("assist-mine-noise"),
            Again::Other => folio_i18n::tr!("assist-mine-other"),
        }
    }
}

/// Loudness (rms) of a phrase too low to learn from.
const LOW: f32 = 0.004;

/// How many times it has to be said.
pub const TIMES: u32 = 5;

const RATE: usize = 16_000;
/// 10 ms.
const FRAME: usize = 160;
/// Sound kept from before the voice starts.
const BEFORE: usize = RATE / 2;
/// What step 3 looks at.
const LAST: usize = 2 * RATE;
/// Sound kept: with noise behind, the phrase is told some seconds after it was said, and it has to be there to know whose it was.
const KEPT: usize = 5 * RATE;
/// The phrase: this long before its «i», and after it.
const HEAD: usize = RATE * 9 / 10;
const REST: usize = RATE * 3 / 10;
/// Quiet frames that end what is being said (step 3), and that close the gate.
const PAUSE: u32 = 30;
const CLOSE: u32 = 100;
/// Voiced frames of a bare «Oye Quill.», at least.
const VOICED: u32 = 20;

/// Is somebody talking? The noise of the room is followed, so a fan does not count.
#[derive(Debug)]
struct Gate {
    floor: f32,
    /// The voice of now: rises at once, falls in about a second.
    loud: f32,
    /// How loud this person speaks here: the same, falling in half a minute.
    usual: f32,
}

/// How loud a voice reaches the model, whose hearing drops with a quiet one.
const TARGET: f32 = 0.12;

/// What makes a voice of `rms` as loud as [`TARGET`]. Only up.
fn gain(rms: f32) -> f32 {
    (TARGET / rms.max(1e-4)).clamp(1.0, 40.0)
}

impl Gate {
    fn new() -> Self {
        Self { floor: 0.001, loud: 0.0, usual: 0.0 }
    }

    /// (it is voice, the voice has stopped)
    fn frame(&mut self, rms: f32) -> (bool, bool) {
        let voice = rms > (self.floor * 2.5).max(0.0012);
        // falls fast, rises slowly: a long turn is not taken for noise, a new fan is learnt in some seconds
        self.floor = if rms < self.floor { 0.9 * self.floor + 0.1 * rms } else { (self.floor * 1.0015).min(rms) }.max(1e-5);
        self.loud = rms.max(self.loud * 0.993);
        self.usual = rms.max(self.usual * 0.9995);
        (voice, !voice || rms < 0.12 * self.loud)
    }
}

#[cfg(feature = "sherpa")]
#[doc(hidden)]
pub use engine::Ear;
#[cfg(feature = "sherpa")]
pub use engine::{Lesson, Wake};

#[cfg(feature = "sherpa")]
mod engine {
    use std::collections::VecDeque;

    use sherpa_onnx::{KeywordSpotter, KeywordSpotterConfig, OnlineStream, SpeakerEmbeddingExtractor, SpeakerEmbeddingExtractorConfig};

    use super::*;

    /// The sounds the model writes, in its order (its `tokens.txt`, so that there is one file less to download).
    const TOKENS: &str = "<eps> <UNK> a ai au b d e ei eu f g i k l m n o oi ou p r s t t͡ʃ u wa we wi wo x ɲ ɾ ʎ ʝ θ #0";

    /// «Oye Quill» as people say it, and as the model hears it: /ʝ/ often starts with a touch (d, t), and «Cuil».
    const FULL: [&str; 7] = ["o ʝ e k i l", "o ʝ a k i l", "o d e k i l", "o t e k i l", "o ʝ e k wi l", "oi e k i l", "o ʎ e k i l"];
    /// Without its last sound.
    const CUT: [&str; 5] = ["o ʝ e k i", "o ʝ a k i", "o d e k i", "o t e k i", "o ʝ e k e"];

    /// Boost and threshold of each sound for [`FULL`] and [`CUT`], and how far (s) from the last sound the quiet may start.
    fn tuning(s: Sensitivity) -> ((f32, f32), (f32, f32), f32) {
        match s {
            Sensitivity::Low => ((2.0, 0.1), (1.0, 0.25), 0.15),
            Sensitivity::Normal => ((3.0, 0.05), (1.0, 0.25), 0.25),
            Sensitivity::High => ((4.0, 0.015), (2.0, 0.1), 0.35),
        }
    }

    fn list(phrases: &[&str], (boost, threshold): (f32, f32)) -> String {
        phrases.iter().enumerate().map(|(i, p)| format!("{p} :{boost} #{threshold} @{i}")).collect::<Vec<_>>().join("/")
    }

    /// The sound (s) the model takes at a time.
    const STEP: f32 = 0.32;
    /// The quiet (s) after which sherpa begins to count again.
    const QUIET: f32 = 1.5;

    /// Samples the loudness is known ahead by.
    const AHEAD: usize = RATE / 5;

    /// Listens for the phrase. One per microphone; not to be shared between threads at once.
    pub struct Wake {
        spotter: KeywordSpotter,
        full: String,
        cut: String,
        near: f32,
        gate: Gate,
        /// Samples that do not fill a frame yet.
        rest: Vec<f32>,
        /// The last [`KEPT`] samples.
        last: VecDeque<f32>,
        /// While somebody talks.
        open: Option<Open>,
        /// Frames to ignore after it has been said.
        deaf: u32,
        /// Samples from about where the phrase ends to the end of what had been fed when it was heard.
        end: usize,
        /// Whom it answers to, if not to everybody.
        only: Option<(Ear, Voice)>,
        /// The phrase just heard, and what was around it.
        phrase: Vec<f32>,
        /// [`above`]
        above: f32,
    }

    /// Somebody says the phrase [`TIMES`] times, and it learns how they sound.
    pub struct Lesson {
        wake: Wake,
        ear: Ear,
        prints: Vec<Vec<f32>>,
    }

    impl Lesson {
        /// Both models, read from `dir`.
        pub fn new(dir: &Path) -> Result<Self, String> {
            Ok(Self { wake: Wake::new(dir)?, ear: Ear::new(dir)?, prints: Vec::new() })
        }

        /// Sound as it comes (16 kHz, mono).
        pub fn feed(&mut self, pcm: &[i16]) -> LessonAt {
            let said = self.wake.feed(pcm);
            let level = crate::dsp::meter(crate::dsp::rms(&pcm.iter().map(|s| *s as f32 / 32_768.0).collect::<Vec<_>>()));
            let again = if said && self.prints.len() < TIMES as usize { self.take() } else { None };
            LessonAt { heard: self.prints.len() as u32, of: TIMES, level, again }
        }

        /// The phrase has just been said: why it does not count, if it does not.
        fn take(&mut self) -> Option<Again> {
            let x = &self.wake.phrase;
            if crate::dsp::rms(x) < LOW {
                return Some(Again::Quiet);
            }
            if self.wake.above < NOISY {
                return Some(Again::Noise);
            }
            let Some(p) = self.ear.print(x) else { return Some(Again::Quiet) };
            if !self.prints.is_empty() && Voice(self.prints.clone()).like(&p) < ALIKE {
                // of two that differ, nobody knows which is the odd one
                if self.prints.len() == 1 {
                    self.prints[0] = p;
                }
                return Some(Again::Other);
            }
            self.prints.push(p);
            None
        }

        /// What it learnt, once it has been said the times it takes.
        pub fn voice(&self) -> Option<Voice> {
            (self.prints.len() >= TIMES as usize).then(|| Voice(self.prints.clone()))
        }
    }

    /// Tells voices apart ([`voice_model`]).
    #[doc(hidden)]
    pub struct Ear(SpeakerEmbeddingExtractor);

    impl Ear {
        pub fn new(dir: &Path) -> Result<Self, String> {
            if !voice_ready(dir) {
                return Err("wake phrase: the model of voices is not here".into());
            }
            let model = Some(models::path(dir, voice_model()).to_string_lossy().into_owned());
            SpeakerEmbeddingExtractor::create(&SpeakerEmbeddingExtractorConfig { model, num_threads: 1, provider: Some("cpu".into()), ..Default::default() })
                .map(Self)
                .ok_or_else(|| "wake phrase: the model of voices could not be loaded".into())
        }

        fn print(&self, x: &[f32]) -> Option<Vec<f32>> {
            let s = self.0.create_stream()?;
            s.accept_waveform(RATE as i32, x);
            s.input_finished();
            let mut v = self.0.is_ready(&s).then(|| self.0.compute(&s)).flatten()?;
            crate::voices::normalise(&mut v);
            Some(v)
        }
    }

    struct Open {
        stream: OnlineStream,
        /// Not given yet: its loudness is told by what comes next ([`AHEAD`]).
        wait: VecDeque<f32>,
        /// Samples since its start, those that wait too.
        fed: usize,
        voiced: u32,
        quiet: u32,
        steps: u32,
    }

    impl Wake {
        /// Its model, read from `dir`, with the sensitivity of the start.
        pub fn new(dir: &Path) -> Result<Self, String> {
            Self::with(dir, Sensitivity::default())
        }

        pub fn with(dir: &Path, sensitivity: Sensitivity) -> Result<Self, String> {
            // sherpa ends the process when a file is not there
            if !ready(dir) {
                return Err("wake phrase: the model is not complete".into());
            }
            let mut c = KeywordSpotterConfig::default();
            let file = |i: usize| Some(models::path(dir, &MODELS[i]).to_string_lossy().into_owned());
            c.model_config.transducer.encoder = file(0);
            c.model_config.transducer.decoder = file(1);
            c.model_config.transducer.joiner = file(2);
            c.model_config.tokens_buf = Some(TOKENS.split(' ').enumerate().map(|(i, t)| format!("{t} {i}\n")).collect::<String>().into_bytes());
            c.model_config.num_threads = 1;
            c.model_config.provider = Some("cpu".into());
            // it asks for one; the streams add theirs to it, so it is one that nobody says
            c.keywords_buf = Some("θ x θ x θ x θ x :0.1 #0.99 @-".into());
            let spotter = KeywordSpotter::create(&c).ok_or("wake phrase: the model could not be loaded")?;
            let mut w = Self { spotter, full: String::new(), cut: String::new(), near: 0.0, gate: Gate::new(), rest: Vec::new(), last: VecDeque::with_capacity(KEPT + FRAME), open: None, deaf: 0, end: 0, only: None, phrase: Vec::new(), above: 0.0 };
            w.set_sensitivity(sensitivity);
            Ok(w)
        }

        pub fn set_sensitivity(&mut self, s: Sensitivity) {
            let (full, cut, near) = tuning(s);
            (self.full, self.cut, self.near) = (list(&FULL, full), list(&CUT, cut), near);
            self.reset();
        }

        /// From now on it answers only to `voice` (`None`: to anybody). Comfort, not security: a recording of it passes.
        pub fn only(&mut self, dir: &Path, voice: Option<Voice>) -> Result<(), String> {
            self.only = voice.map(|v| Ear::new(dir).map(|e| (e, v))).transpose()?;
            Ok(())
        }

        /// How the phrase just heard sounded, for whoever measures.
        #[doc(hidden)]
        pub fn sounded(&self, ear: &Ear) -> Option<(Vec<f32>, f32)> {
            Some((ear.print(&self.phrase)?, self.above))
        }

        /// How long ago (samples) the «i» of the phrase that has just been heard began, where to cut for hearing only what comes after: Whisper writes the whole phrase as
        /// anything («puede que…»), and what is left of it here, as nothing.
        pub fn end(&self) -> usize {
            self.end
        }

        /// Forget what was being heard (another application had the microphone, Quill was talking…).
        pub fn reset(&mut self) {
            self.rest.clear();
            self.last.clear();
            self.open = None;
            self.gate = Gate::new();
            self.deaf = 0;
        }

        /// Sound as it comes (16 kHz, mono, pieces of any size). `true` once, when it has just been said.
        pub fn feed(&mut self, pcm: &[i16]) -> bool {
            self.rest.extend(pcm.iter().map(|s| *s as f32 / 32_768.0));
            let rest = std::mem::take(&mut self.rest);
            let mut said = false;
            let mut frames = rest.chunks_exact(FRAME);
            for f in &mut frames {
                if said {
                    self.end += FRAME;
                }
                said |= self.frame(f);
            }
            self.rest = frames.remainder().to_vec();
            if said {
                self.end += self.rest.len();
            }
            said
        }

        fn frame(&mut self, f: &[f32]) -> bool {
            let (voice, quiet) = self.gate.frame(crate::dsp::rms(f));
            if self.deaf > 0 {
                self.deaf -= 1;
                return false;
            }
            self.last.extend(f);
            self.last.drain(..self.last.len().saturating_sub(KEPT));
            match &mut self.open {
                None if !voice => return false,
                None => {
                    let stream = self.spotter.create_stream_with_keywords(&self.full);
                    let from = self.last.len().saturating_sub(BEFORE);
                    let wait: VecDeque<f32> = self.last.range(from..).copied().collect();
                    self.open = Some(Open { stream, fed: wait.len(), wait, voiced: 1, quiet: 0, steps: 0 });
                }
                Some(o) => {
                    o.wait.extend(f);
                    o.fed += f.len();
                    if o.wait.len() > AHEAD + 10 * FRAME {
                        let g = gain(self.gate.usual);
                        let x: Vec<f32> = o.wait.drain(..o.wait.len() - AHEAD).map(|s| s * g).collect();
                        o.stream.accept_waveform(RATE as i32, &x);
                    }
                    if quiet {
                        o.quiet += 1;
                    } else {
                        (o.quiet, o.voiced) = (0, o.voiced + 1);
                    }
                }
            }
            let mut o = self.open.take().unwrap();
            let (at_pause, close) = (o.quiet == PAUSE && o.voiced >= VOICED, o.quiet >= CLOSE);
            let ended = self.spot(&o.stream, &mut o.steps).map(|t| o.fed.saturating_sub((t.1 * RATE as f32) as usize)).or_else(|| if at_pause { self.cut_short() } else { None });
            let said = ended.is_some_and(|e| {
                let x = self.last.make_contiguous();
                self.phrase = around(x, e);
                self.above = above(&self.phrase, x);
                self.only.as_ref().is_none_or(|(ear, v)| self.above < NOISY || ear.print(&self.phrase).is_none_or(|p| v.like(&p) >= SAME))
            });
            if let Some(e) = ended {
                (self.end, self.deaf) = (e, 150);
                self.last.clear();
            } else if !close {
                self.open = Some(o);
            }
            said
        }

        /// Runs what there is to run; when the last sound of a phrase was, if one was said, and the «i» of [`FULL`]
        /// (its «l» is often told much later, from another word).
        ///
        /// sherpa counts the time of the sounds from the last long quiet, and does not say when that was; but it is a whole number of
        /// [`STEP`]s, and the last sound was written in this one (or just before, waiting for its two blanks).
        fn spot(&self, s: &OnlineStream, steps: &mut u32) -> Option<(f32, f32)> {
            while self.spotter.is_ready(s) {
                self.spotter.decode(s);
                *steps += 1;
                if let Some(r) = self.spotter.get_result(s).filter(|r| !r.keyword.is_empty()) {
                    let (t, n) = (&r.timestamps, r.timestamps.len());
                    let at = |i: usize| t.get(i).copied().unwrap_or(0.0);
                    let (last, i) = (at(n.saturating_sub(1)), at(n.saturating_sub(2)));
                    let from = ((*steps as f32 * STEP - last - 0.08) / STEP).floor() * STEP;
                    let from = if from > QUIET { from } else { 0.0 };
                    return Some((from + last, from + i));
                }
            }
            None
        }

        /// Step 3: the voice has just stopped. How long ago (samples) its last sound was.
        fn cut_short(&self) -> Option<usize> {
            let s = self.spotter.create_stream_with_keywords(&self.cut);
            let mut x: Vec<f32> = self.last.range(self.last.len().saturating_sub(LAST)..).copied().collect();
            let g = gain(x.chunks(FRAME).map(crate::dsp::rms).fold(0.0, f32::max));
            x.iter_mut().for_each(|s| *s *= g);
            s.accept_waveform(RATE as i32, &x);
            s.accept_waveform(RATE as i32, &vec![0.0; RATE / 2]);
            s.input_finished();
            let quiet_from = (x.len().saturating_sub(PAUSE as usize * FRAME)) as f32 / RATE as f32;
            self.spot(&s, &mut 0).filter(|t| t.0 + self.near >= quiet_from).map(|t| x.len().saturating_sub((t.0 * RATE as f32) as usize))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_model_is_files_of_one_fixed_revision() {
        for m in model() {
            assert_eq!(m.sha256.len(), 64);
            assert!(m.url.unwrap().starts_with("https://huggingface.co/") && !m.url.unwrap().contains("/main/"), "{}", m.id);
            assert!(m.url.unwrap().ends_with(m.file.rsplit('/').next().unwrap()));
        }
        let d = tempfile::tempdir().unwrap();
        assert!(!ready(d.path()));
    }

    #[test]
    fn the_phrase_is_cut_out_of_what_was_heard() {
        let sound = |n: usize, l: f32| (0..n).map(move |i| if i % 2 == 0 { l } else { -l });
        let x: Vec<f32> = sound(3 * RATE, 0.001).chain(sound(RATE / 2, 0.1)).chain(sound(RATE, 0.001)).collect();
        // (the «i» began 0.2 s before the voice ended)
        let p = around(&x, RATE + RATE / 5);
        assert!((RATE / 2..RATE * 6 / 10).contains(&p.len()), "{}", p.len());
        assert!(above(&p, &x) > NOISY);
        let noisy: Vec<f32> = sound(3 * RATE, 0.04).chain(sound(RATE / 2, 0.1)).chain(sound(RATE, 0.04)).collect();
        assert!(above(&around(&noisy, RATE + RATE / 5), &noisy) < NOISY);
        assert!(around(&[0.0; 800], 100).is_empty());
    }

    #[test]
    fn a_voice_comes_back_as_it_was_and_is_never_written_down() {
        let mut rows = vec![vec![0.3, -0.2, 0.9, 0.0], vec![0.1, 0.5, -0.4, 0.2]];
        rows.iter_mut().for_each(|r| crate::voices::normalise(r));
        let v = Voice(rows);
        let back = Voice::from_bytes(&v.to_bytes()).unwrap();
        assert!(v.0.iter().zip(&back.0).all(|(a, b)| crate::voices::cosine(a, b) > 0.999));
        assert_eq!(format!("{v:?}"), "Voice(2)");
        for bad in [&[][..], &[1, 0], &[1, 1, 9, 0, 3], &[2, 1, 1, 0, 3]] {
            assert!(Voice::from_bytes(bad).is_none());
        }
    }

    #[test]
    fn the_gate_stays_shut_in_silence_and_with_a_fan() {
        let mut g = Gate::new();
        assert!((0..500).all(|_| !g.frame(0.0002).0));
        // a fan opens it at first; it is learnt
        for _ in 0..3000 {
            g.frame(0.02);
        }
        assert!(!g.frame(0.021).0);
        assert!(g.frame(0.2).0);
        assert_eq!(g.frame(0.01), (false, true));
    }
}
