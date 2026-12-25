//! The scripted engine behind `FOLIO_FAKE_MEETING=1` (see `engine.rs`). It records nothing and never
//! touches a device: it plays a fixed conversation on a clock, so the recording UI can be built and
//! looked at before the real engine exists.
//!
//! Extra debug variables: `FOLIO_FAKE_MEETING_PROBLEM=mic|system|disk|download|nogpu` raises that
//! problem three seconds in (`silent`: the system track records but stays at exact silence); `FOLIO_FAKE_MEETING_RECOVER=1` reports one unfinished recording;
//! `FOLIO_FAKE_MEETING_LONG=1` (or `=2`, three times as long: more than the transcript panel shows) swaps the script for one speaker talking 25 s on without a pause (a
//! partial of 480+ characters, words arriving steadily), then a short answer: the in-progress line that
//! must wrap on the page and show its tail in the floating window.
//! `FOLIO_FAKE_MEETING_VOICES=a,b~,c` (default `a,b`): the voice print of each «Hablante N» of the system track
//! («Voces conocidas»): the letter is the person (the same letter is the same voice in every meeting), `~` makes it
//! sound like them through a bad line (a proposal, «¿Marta Gil?»), `!` gives it too little speech, `-` sends no
//! prints at all (an older engine). A third letter turns one line of «Hablante 1» into «Hablante 3».
//! `FOLIO_FAKE_MEETING_AUDIO=1` hands back a synthetic recording (a hum where each line is said, exact
//! silence between them) so playback, «Saltar silencios», trimming and export can be tried.

use web_time::Instant;

use crate::engine::{EngineError, EngineEvent, EngineStatus, MeetingEngine, ModelInfo, Recoverable, StartConfig, Step};
use crate::meeting::{BookmarkType, Segment};

struct Line {
    at_ms: i64,
    say_ms: i64,
    speaker: &'static str,
    text: &'static str,
}

const SCRIPT: [Line; 8] = [
    Line { at_ms: 1_000, say_ms: 3_000, speaker: "Hablante 1", text: "Ahora lo gordo, que es la latencia al escribir." },
    Line { at_ms: 6_000, say_ms: 4_000, speaker: "Hablante 2", text: "En una página de diez bloques, la latencia sube a veinte milisegundos por pulsación." },
    Line { at_ms: 12_000, say_ms: 3_000, speaker: "Tú", text: "Luis, ¿puedes medirlo con un banco de pruebas reproducible?" },
    Line { at_ms: 17_000, say_ms: 3_000, speaker: "Hablante 1", text: "Sí, lo dejo en un script para que cualquiera pueda repetirlo." },
    Line { at_ms: 22_000, say_ms: 4_000, speaker: "Hablante 2", text: "Sospecho de la reordenación del índice de enlaces." },
    Line { at_ms: 28_000, say_ms: 3_000, speaker: "Hablante 1", text: "Si es eso, se arregla con un cálculo incremental." },
    Line { at_ms: 33_000, say_ms: 4_000, speaker: "Tú", text: "Antes de decidir nada, probamos el asa y el cálculo incremental con diez mil bloques." },
    Line { at_ms: 40_000, say_ms: 3_000, speaker: "Hablante 2", text: "Me parece sensato. Lo dejo escrito en el documento del plan." },
];

macro_rules! long_text {
    () => {
        "Y entonces lo que hicimos fue revisar todo el recorrido de la pulsación desde que llega el evento de teclado hasta que se pinta el cuadro, porque en las páginas largas con muchos bloques la latencia se disparaba y nadie sabía exactamente por qué, así que medimos cada etapa por separado, primero el índice de enlaces, luego la reordenación de los bloques, después el cálculo del diseño y por último la subida de la textura a la tarjeta gráfica, y resultó que el verdadero culpable era una copia completa del documento que se hacía en cada pulsación sin ninguna necesidad, de modo que la solución fue compartir el árbol y copiar solo la rama modificada."
    };
}

const LONG: [Line; 2] = [
    Line {
        at_ms: 1_000,
        say_ms: 25_000,
        speaker: "Hablante 1",
        text: long_text!(),
    },
    Line { at_ms: 28_000, say_ms: 3_000, speaker: "Hablante 2", text: "Perfecto, entonces lo probamos con diez mil bloques y lo medimos otra vez." },
];

/// The same, three times as long (a turn of 1500+ characters, 60 s): longer than the transcript panel.
const LONGER: [Line; 2] = [
    Line { at_ms: 1_000, say_ms: 60_000, speaker: "Hablante 1", text: concat!(long_text!(), " ", long_text!(), " ", long_text!()) },
    Line { at_ms: 63_000, say_ms: 3_000, speaker: "Hablante 2", text: "Perfecto, entonces lo probamos con diez mil bloques y lo medimos otra vez." },
];

/// How long each processing step takes (ms of engine time).
const TRANSCRIBE_MS: i64 = 1_800;
const SPEAKERS_MS: i64 = 1_400;

pub struct FakeEngine {
    speed: f64,
    t0: Instant,
    manual: Option<i64>,
    /// Recording time banked before the running stretch.
    banked: i64,
    /// Engine wall time at which the running stretch began.
    run_from: i64,
    running: bool,
    stopped_at: Option<i64>,
    settled: usize,
    /// Muted tracks (mic, system): level 0, and their lines are not heard.
    muted: (bool, bool),
    /// Script lines dropped because their track was muted when they began.
    dropped: Vec<usize>,
    partial_words: usize,
    process_from: Option<i64>,
    finished: bool,
    problem: Option<EngineError>,
    problem_sent: bool,
    recover_demo: bool,
    long: u8,
    /// The system track gives exact silence (nothing plays on the output device).
    silent_system: bool,
    tick: u64,
    /// The pre-flight levels monitor: which sources are switched on.
    monitor: Option<(bool, bool)>,
}

/// The scripted meter: a level that moves every 100 ms of `k`.
/// A 16 kHz mono WAV in the temporary folder: a 200 Hz hum while each line is said, silence elsewhere,
/// two seconds past the last line. Synthetic: nothing is ever captured.
fn synthetic_audio(segs: &[Segment]) -> Option<String> {
    const RATE: i64 = 16_000;
    let end = segs.iter().filter_map(|s| s.end_ms).max()? + 2_000;
    let mut samples = vec![0i16; (end * RATE / 1000) as usize];
    for s in segs {
        let (Some(a), Some(b)) = (s.start_ms, s.end_ms) else { continue };
        for i in (a * RATE / 1000)..(b * RATE / 1000).min(samples.len() as i64) {
            let t = i as f32 / RATE as f32;
            samples[i as usize] = (6_000. * (std::f32::consts::TAU * 200. * t).sin()) as i16;
        }
    }
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("folio-fake-meeting-{}-{n}.wav", std::process::id()));
    folio_meeting::wav::write_atomic(&path, 1, RATE as u32, &samples).ok()?;
    Some(path.to_string_lossy().into_owned())
}

/// A unit vector of 192 numbers for fake person `who` (the same letter, the same voice).
fn fake_vector(who: char, noise: f32, salt: u64) -> Vec<f32> {
    let rand_vec = |seed: u64| {
        let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        let mut v: Vec<f32> = (0..192)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                (x % 2000) as f32 / 1000. - 1.
            })
            .collect();
        folio_meeting::voices::normalise(&mut v);
        v
    };
    let base = rand_vec(who as u64 + 1);
    let mut n = rand_vec(salt.wrapping_add(7_919));
    // Only what is unlike the voice, so that `noise` alone says how alike two meetings sound, whatever the salt.
    let along: f32 = base.iter().zip(&n).map(|(a, b)| a * b).sum();
    n.iter_mut().zip(&base).for_each(|(n, b)| *n -= along * b);
    folio_meeting::voices::normalise(&mut n);
    let mut v: Vec<f32> = base.iter().zip(&n).map(|(a, b)| a + noise * b).collect();
    folio_meeting::voices::normalise(&mut v);
    v
}

/// The prints of the fake meeting's system speakers (`FOLIO_FAKE_MEETING_VOICES`, see the top of this file); with a
/// third person, one line of «Hablante 1» becomes «Hablante 3». `None`: no prints (an older engine).
pub fn fake_voices(mut segs: Vec<Segment>, spec: Option<&str>) -> (Vec<Segment>, Option<Vec<folio_meeting::proto::VoicePrint>>) {
    let spec = spec.unwrap_or("a,b");
    if spec.trim() == "-" {
        return (segs, None);
    }
    let people: Vec<&str> = spec.split(',').map(str::trim).filter(|p| !p.is_empty()).collect();
    if people.len() >= 3
        && let Some(s) = segs.iter_mut().filter(|s| s.speaker == "Hablante 1").nth(2)
    {
        s.speaker = "Hablante 3".into();
    }
    // every meeting sounds a little different
    let salt = web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1);
    let prints = people
        .iter()
        .enumerate()
        .filter_map(|(i, p)| {
            let speaker = format!("Hablante {}", i + 1);
            let mine: Vec<&Segment> = segs.iter().filter(|s| s.speaker == speaker).collect();
            let first = mine.first()?;
            let who = p.chars().next()?;
            let noise = if p.contains('~') { 1.25 } else { 0.25 };
            // the fake meeting is short: its prints pretend to come from ten times as much speech
            let spoken: i64 = mine.iter().map(|s| s.end_ms.unwrap_or(0) - s.start_ms.unwrap_or(0)).sum::<i64>() * 10;
            let speech_ms = if p.contains('!') { 2_000 } else { spoken };
            let (a, b) = (first.start_ms.unwrap_or(0), first.end_ms.unwrap_or(0));
            Some(folio_meeting::proto::VoicePrint { speaker, model: "campp".into(), vector: fake_vector(who, noise, salt.wrapping_add(i as u64)), speech_ms, sample: Some((a, b.min(a + 5_000))) })
        })
        .collect();
    (segs, Some(prints))
}

fn wave(k: f32) -> (f32, f32) {
    (0.35 + 0.55 * (k * 0.9).sin().abs(), 0.2 + 0.5 * (k * 0.47).cos().abs())
}

impl FakeEngine {
    /// `speed` multiplies the script's clock (2.0: twice as fast).
    pub fn new(speed: f64) -> Self {
        let problem = match std::env::var("FOLIO_FAKE_MEETING_PROBLEM").as_deref() {
            Ok("mic") => Some(EngineError::MicPermission),
            Ok("system") => Some(EngineError::SystemAudioUnavailable),
            Ok("disk") => Some(EngineError::DiskLow { free_mb: 1800, minutes_left: 120 }),
            Ok("download") => Some(EngineError::ModelDownloadFailed { percent: 63, done_mb: 525, total_mb: 834 }),
            Ok("nogpu") => Some(EngineError::NoGpu),
            _ => None,
        };
        Self {
            speed,
            t0: Instant::now(),
            manual: None,
            banked: 0,
            run_from: 0,
            running: false,
            stopped_at: None,
            settled: 0,
            muted: (false, false),
            dropped: Vec::new(),
            partial_words: 0,
            process_from: None,
            finished: false,
            problem,
            problem_sent: false,
            recover_demo: std::env::var("FOLIO_FAKE_MEETING_RECOVER").as_deref() == Ok("1"),
            silent_system: std::env::var("FOLIO_FAKE_MEETING_PROBLEM").as_deref() == Ok("silent"),
            long: match std::env::var("FOLIO_FAKE_MEETING_LONG").as_deref() {
                Ok("1") => 1,
                Ok("2") => 2,
                _ => 0,
            },
            tick: 0,
            monitor: None,
        }
    }

    /// Tests: a clock moved by [`FakeEngine::advance`].
    pub fn manual() -> Self {
        let mut e = Self::new(1.0);
        e.problem = None;
        e.recover_demo = false;
        e.manual = Some(0);
        e
    }

    pub fn advance(&mut self, ms: i64) {
        if let Some(m) = &mut self.manual {
            *m += ms;
        }
    }

    fn script(&self) -> &'static [Line] {
        match self.long {
            1 => &LONG,
            2 => &LONGER,
            _ => &SCRIPT,
        }
    }

    fn wall(&self) -> i64 {
        match self.manual {
            Some(m) => m,
            None => (self.t0.elapsed().as_millis() as f64 * self.speed) as i64,
        }
    }
}

impl MeetingEngine for FakeEngine {
    fn name(&self) -> &'static str {
        "fake"
    }

    fn status(&mut self) -> EngineStatus {
        let mut problems = Vec::new();
        if let Some(p) = &self.problem
            && matches!(p, EngineError::MicPermission | EngineError::SystemAudioUnavailable | EngineError::NoGpu | EngineError::ModelDownloadFailed { .. })
        {
            problems.push(p.clone());
        }
        EngineStatus {
            installed: true,
            mic_devices: vec!["Micrófono de prueba (simulado)".into()],
            system_devices: vec!["Altavoces de prueba (simulado)".into()],
            model: Some(ModelInfo { name: "Whisper de prueba".into(), size_mb: 834, ready: true, uses_gpu: true }),
            hardware: Some("Motor simulado: no hay dispositivo real".into()),
            problems,
        }
    }

    fn start(&mut self, _cfg: &StartConfig) -> Result<(), EngineError> {
        if let Some(p @ EngineError::MicPermission) = &self.problem {
            return Err(p.clone());
        }
        self.monitor = None;
        self.banked = 0;
        self.run_from = self.wall();
        self.running = true;
        self.stopped_at = None;
        self.settled = 0;
        self.muted = (false, false);
        self.dropped.clear();
        self.partial_words = 0;
        self.process_from = None;
        self.finished = false;
        self.problem_sent = false;
        Ok(())
    }

    fn pause(&mut self) {
        if self.running {
            self.banked += self.wall() - self.run_from;
            self.running = false;
        }
    }

    fn resume(&mut self) {
        if !self.running && self.stopped_at.is_none() {
            self.run_from = self.wall();
            self.running = true;
        }
    }

    fn bookmark(&mut self, _kind: BookmarkType) {}

    fn set_muted(&mut self, mic: bool, on: bool) {
        if mic {
            self.muted.0 = on;
        } else {
            self.muted.1 = on;
        }
    }

    fn stop(&mut self) {
        if self.stopped_at.is_none() {
            let t = self.elapsed_ms();
            self.stopped_at = Some(t);
            self.running = false;
            self.process_from = Some(self.wall());
        }
    }

    fn elapsed_ms(&self) -> i64 {
        if let Some(t) = self.stopped_at {
            return t;
        }
        if self.running { self.banked + self.wall() - self.run_from } else { self.banked }
    }

    fn poll(&mut self) -> Vec<EngineEvent> {
        let mut out = Vec::new();
        if let Some(p0) = self.process_from {
            if self.finished {
                return out;
            }
            let d = self.wall() - p0;
            if d < TRANSCRIBE_MS {
                let f = d as f32 / TRANSCRIBE_MS as f32;
                let total = self.script().len();
                out.push(EngineEvent::Progress { step: Step::Transcribe, fraction: Some(f), detail: format!("{} de {} fragmentos", (f * total as f32) as usize, total) });
            } else if d < TRANSCRIBE_MS + SPEAKERS_MS {
                let f = (d - TRANSCRIBE_MS) as f32 / SPEAKERS_MS as f32;
                out.push(EngineEvent::Progress { step: Step::Speakers, fraction: Some(f), detail: "3 hablantes detectados".into() });
            } else {
                self.finished = true;
                let segments: Vec<Segment> = self
                    .script()
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| !self.dropped.contains(i))
                    .map(|(_, l)| l)
                    .map(|l| Segment { end_ms: Some(l.at_ms + l.say_ms), start_ms: Some(l.at_ms), speaker: l.speaker.into(), text: l.text.into() })
                    .collect();
                let (segments, prints) = fake_voices(segments, std::env::var("FOLIO_FAKE_MEETING_VOICES").ok().as_deref());
                if let Some(p) = prints {
                    out.push(EngineEvent::Voices(p));
                }
                let audio = if std::env::var("FOLIO_FAKE_MEETING_AUDIO").as_deref() == Ok("1") { synthetic_audio(&segments) } else { None };
                let duration_ms = if audio.is_some() { segments.iter().filter_map(|s: &Segment| s.end_ms).max().unwrap_or(0) + 2_000 } else { self.elapsed_ms() };
                out.push(EngineEvent::Finished { segments, audio, duration_ms });
            }
            return out;
        }
        if !self.running {
            return out;
        }
        let t = self.elapsed_ms();
        self.tick += 1;
        let (mic, system) = wave(self.tick as f32);
        let script = self.script();
        // the muted microphone is still measured: loud while "Tú" has a line going on
        let talking = script.iter().any(|l| l.speaker == "Tú" && (l.at_ms..l.at_ms + l.say_ms).contains(&t));
        let muted_mic = self.muted.0.then(|| if talking { mic.max(0.35) } else { 0.02 });
        let system = if self.silent_system { 0. } else { system };
        let (mic, system) = (if self.muted.0 { 0. } else { mic }, if self.muted.1 { 0. } else { system });
        out.push(EngineEvent::Level { mic, system, muted_mic });
        if let Some(p) = self.problem.clone()
            && !self.problem_sent
            && t >= 3_000
            && matches!(p, EngineError::SystemAudioUnavailable | EngineError::DiskLow { .. })
        {
            self.problem_sent = true;
            out.push(EngineEvent::Problem(p));
        }
        while self.settled < script.len() {
            let l = &script[self.settled];
            if t < l.at_ms {
                break;
            }
            // a line that begins while its track is muted is never heard
            let muted = if l.speaker == "Tú" { self.muted.0 } else { self.muted.1 };
            if self.partial_words == 0 && muted {
                self.dropped.push(self.settled);
                self.settled += 1;
                continue;
            }
            let words: Vec<&str> = l.text.split_whitespace().collect();
            let shown = (((t - l.at_ms) as f32 / l.say_ms as f32) * words.len() as f32) as usize;
            if t >= l.at_ms + l.say_ms {
                out.push(EngineEvent::Final(Segment { end_ms: Some(l.at_ms + l.say_ms), start_ms: Some(l.at_ms), speaker: l.speaker.into(), text: l.text.into() }));
                self.settled += 1;
                self.partial_words = 0;
            } else {
                if shown != self.partial_words && shown > 0 {
                    self.partial_words = shown;
                    out.push(EngineEvent::Partial { speaker: l.speaker.into(), text: words[..shown.min(words.len())].join(" ") });
                }
                break;
            }
        }
        out
    }

    fn recoverable(&mut self) -> Vec<Recoverable> {
        if self.recover_demo {
            vec![Recoverable { session_id: "fake-1".into(), title: "Retrospectiva del sprint 13".into(), kept_ms: 22 * 60_000 + 14_000, page_id: None, block_id: None, started_ms: None, far: false }]
        } else {
            Vec::new()
        }
    }

    fn recover(&mut self, _session_id: &str) -> Result<(), EngineError> {
        self.recover_demo = false;
        self.banked = 22 * 60_000;
        self.stopped_at = Some(self.banked);
        self.process_from = Some(self.wall());
        self.finished = false;
        Ok(())
    }

    fn discard(&mut self, _session_id: &str) {
        self.recover_demo = false;
    }

    fn set_monitor(&mut self, on: Option<(bool, bool)>) {
        self.monitor = on.filter(|(m, s)| *m || *s);
    }

    fn monitor_levels(&mut self) -> Option<(f32, f32)> {
        let (m, s) = self.monitor?;
        let (mic, system) = wave((self.wall() / 100) as f32);
        Some((if m { mic } else { 0. }, if s { system } else { 0. }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> StartConfig {
        StartConfig { title: "t".into(), language: None, mic: true, system: true, live_transcript: true, expected_speakers: None, far: false }
    }

    #[test]
    fn partial_settles_into_a_final_and_pause_stops_the_clock() {
        let mut e = FakeEngine::manual();
        e.start(&cfg()).unwrap();
        e.advance(2_500);
        let ev = e.poll();
        assert!(ev.iter().any(|x| matches!(x, EngineEvent::Partial { speaker, .. } if speaker == "Hablante 1")));
        e.pause();
        e.advance(60_000);
        assert_eq!(e.elapsed_ms(), 2_500, "paused time does not count");
        assert!(e.poll().is_empty());
        e.resume();
        e.advance(1_600);
        let ev = e.poll();
        assert!(ev.iter().any(|x| matches!(x, EngineEvent::Final(s) if s.start_ms == Some(1_000))));
    }

    #[test]
    fn stop_runs_the_steps_in_order_then_finishes_once() {
        let mut e = FakeEngine::manual();
        e.start(&cfg()).unwrap();
        e.advance(45_000);
        e.poll();
        e.stop();
        e.advance(500);
        assert!(matches!(e.poll()[0], EngineEvent::Progress { step: Step::Transcribe, .. }));
        e.advance(2_000);
        assert!(matches!(e.poll()[0], EngineEvent::Progress { step: Step::Speakers, .. }));
        e.advance(2_000);
        let ev = e.poll();
        assert!(matches!(&ev[0], EngineEvent::Voices(p) if p.len() == 2 && p.iter().all(|p| p.vector.len() == 192)), "{:?}", ev.first().map(std::mem::discriminant));
        match &ev[1] {
            EngineEvent::Finished { segments, duration_ms, .. } => {
                assert_eq!(segments.len(), 8);
                assert_eq!(*duration_ms, 45_000);
            }
            other => panic!("{other:?}"),
        }
        assert!(e.poll().is_empty());
    }

    #[test]
    fn the_monitor_moves_follows_the_switches_and_stops_with_start() {
        let mut e = FakeEngine::manual();
        assert_eq!(e.monitor_levels(), None);
        e.set_monitor(Some((true, true)));
        let a = e.monitor_levels().unwrap();
        e.advance(100);
        let b = e.monitor_levels().unwrap();
        assert!(a.0 > 0. && a.1 > 0. && a != b, "{a:?} {b:?}");
        e.set_monitor(Some((false, true)));
        assert!(e.monitor_levels().is_some_and(|(m, s)| m == 0. && s > 0.));
        e.set_monitor(Some((false, false)));
        assert_eq!(e.monitor_levels(), None);
        e.set_monitor(Some((true, false)));
        e.start(&cfg()).unwrap();
        assert_eq!(e.monitor_levels(), None, "the recording owns the devices");
        e.set_monitor(Some((true, true)));
        e.set_monitor(None);
        assert_eq!(e.monitor_levels(), None);
    }

    #[test]
    fn the_real_run_never_gets_the_fake_without_the_variable() {
        // Not set in the test environment unless someone exports it: the default engine is the honest one.
        if std::env::var("FOLIO_FAKE_MEETING").is_err() {
            assert_eq!(crate::engine::engine_for_run(None).name(), "none");
            let dir = tempfile::tempdir().unwrap();
            assert_ne!(crate::engine::engine_for_run(Some(dir.path())).name(), "fake");
            assert!(!crate::engine::NoEngine.status().installed);
            assert_eq!(crate::engine::NoEngine.start(&cfg()), Err(EngineError::NotInstalled));
        }
    }
}

#[cfg(test)]
mod voice_tests {
    use super::*;
    use folio_meeting::voices::{Ask, KnownVoice, Verdict, recognise};

    fn segs() -> Vec<Segment> {
        SCRIPT.iter().map(|l| Segment { start_ms: Some(l.at_ms), end_ms: Some(l.at_ms + l.say_ms), speaker: l.speaker.into(), text: l.text.into() }).collect()
    }

    #[test]
    fn fake_prints_are_recognised_meeting_after_meeting() {
        let (_, p1) = fake_voices(segs(), Some("a,b"));
        let p1 = p1.unwrap();
        let saved = vec![
            KnownVoice { id: 1, name: "Ana".into(), model: "campp".into(), vector: p1[0].vector.clone() },
            KnownVoice { id: 2, name: "Marta".into(), model: "campp".into(), vector: p1[1].vector.clone() },
        ];
        let (s2, p2) = fake_voices(segs(), Some("a,b~,c"));
        assert!(s2.iter().any(|s| s.speaker == "Hablante 3"));
        let a = recognise(&p2.unwrap(), &saved, &Ask::default());
        assert_eq!(a[0].verdict, Verdict::Known { voice_id: 1, name: "Ana".into() });
        assert!(matches!(a[1].verdict, Verdict::Proposal { voice_id: 2, .. }), "{:?}", a[1].verdict);
        assert_eq!(a[2].verdict, Verdict::New);
        assert!(fake_voices(segs(), Some("-")).1.is_none());
        let (_, short) = fake_voices(segs(), Some("a!"));
        assert_eq!(recognise(&short.unwrap(), &saved, &Ask::default())[0].verdict, Verdict::TooShort);
    }
}
