//! The worker protocol: one JSON object per line on the worker's stdin (commands, `cmd`) and stdout
//! (events, `ev`). Times are milliseconds of recording, pauses excluded.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Bumped when a command or event changes shape.
/// 2: `monitor` / `monitor_level` / `monitoring` (levels before recording). An older worker answers
/// `monitor` with a `log` line and nothing else: the levels just stay at rest.
/// 3: `speakers` in `start` / `recover` and `speaker` on lines. Both optional: an older worker ignores
/// `speakers` and its lines stay "Otros"; an older app ignores `speaker`.
/// 4: `mute` (one track records silence while recording). An older worker answers it with a `log`
/// line and keeps recording that track: the app checks `hello.protocol` before offering it.
/// 5: `muted_mic` in `level` (how loud the microphone is while muted, never recorded: "you are talking
/// muted"), `marks` (the app's bookmarks, with their type and note, kept in the journal for recovery)
/// and `label` in `bookmark`. All optional: an older app ignores them; to an older worker the app sends
/// `bookmark` instead of `marks`.
/// 6: [`META_EXPECTED_SPEAKERS`] in `meta` (of `start` or a later `meta`): how many people should be heard
/// on the system track, a hint for speaker separation. An older worker keeps it as any other meta and
/// separates without it.
/// 7: `voices` (one voice print per separated speaker, sent just before `finished`), for «Voces
/// conocidas». An older app ignores it; with an older worker no voice is recognised.
/// 8: `community1` in `speakers` (the folder of the pyannote community-1 models): the worker separates
/// with them and keeps segmentation 3.0 + CAM++ as the fallback. Optional: an older worker ignores it and
/// separates as before; an older app does not send it.
/// 9: `far` in `start` (somebody else will hear it: only record) and `recorded` when it stops; `recover` finishes with what
/// they heard and only needs a model for what they did not. An older worker transcribes as always.
/// 10: `wake` («Oye Quill»: the microphone is listened to for the phrase alone) and its `waking`, `heard`. An older worker answers
/// `wake` with a `log` line and nothing else.
/// 11: after `heard` the microphone stays open a moment, and what was said since the phrase waits in memory for a `start` with
/// `after_wake`, which begins with it; `waking` says the kind of its problem. The app does not listen with an older worker.
/// 12: `voice` and `learn` in `wake`, and its `lesson` and `learnt`: it answers only to one voice. The app does not listen with an
/// older worker, which would answer to anybody.
/// 13: `live_model` in `start`: a small model that writes the partial lines while the other writes the final ones. An older worker
/// ignores it and writes both with `model`, but it cannot open a TinyASR `model`.
pub const PROTOCOL: u32 = 13;

/// Key of `meta` (in `start`, or sent later with `meta`) with how many people should be heard on the
/// system track: the calendar event's attendees minus the owner, who is on the microphone. A soft hint
/// for speaker separation, never a fixed count (attendees who stay silent, a room sharing one
/// computer). The journal keeps it, so recovery uses it too. Leave it out when unknown.
pub const META_EXPECTED_SPEAKERS: &str = "expected_speakers";

/// [`META_EXPECTED_SPEAKERS`] of a recording's meta, when it is a sensible count (1..=64).
pub fn expected_speakers(meta: &Value) -> Option<usize> {
    meta.get(META_EXPECTED_SPEAKERS)?.as_u64().filter(|n| (1..=64).contains(n)).map(|n| n as usize)
}

/// The name «Hablante N» in the interface language (written into the transcript when the speakers are separated).
pub fn speaker_label(n: usize) -> String {
    folio_i18n::tr!("meet-lib-speaker", n = n)
}

/// True for the default speaker names in any language: «Hablante 3», «Speaker 3» (stored transcripts keep the
/// language they were written in).
pub fn is_generic_speaker(name: &str) -> bool {
    let name = name.trim();
    let n = name.chars().filter(char::is_ascii_digit).collect::<String>().parse::<usize>();
    n.is_ok_and(|n| {
        let mut a = folio_i18n::__FluentArgs::new();
        a.set("n", folio_i18n::__arg(n));
        folio_i18n::Lang::ALL.iter().any(|l| folio_i18n::tr_in(*l, "meet-lib-speaker", Some(&a)) == name)
    })
}

/// «Tú» / “You”: the microphone track's name, in whichever language the transcript was written.
pub fn is_you(name: &str) -> bool {
    folio_i18n::Lang::ALL.iter().any(|l| folio_i18n::tr_in(*l, "meet-lib-lane-you", None) == name.trim())
}

/// «Otros» / “Others”: the system track's name when speakers are not separated.
pub fn is_others(name: &str) -> bool {
    folio_i18n::Lang::ALL.iter().any(|l| folio_i18n::tr_in(*l, "meet-lib-lane-others", None) == name.trim())
}

/// Which track a line or a level comes from. The microphone is "Tú", the system output "Otros".
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lane {
    Mic,
    System,
}

impl Lane {
    pub fn speaker(self) -> &'static str {
        match self {
            Lane::Mic => folio_i18n::tr_static!("meet-lib-lane-you"),
            Lane::System => folio_i18n::tr_static!("meet-lib-lane-others"),
        }
    }
    pub fn index(self) -> usize {
        match self {
            Lane::Mic => 0,
            Lane::System => 1,
        }
    }
}

/// A bookmark as the app has it: minute, type (`important`, `decision`...) and an optional note.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mark {
    pub at_ms: i64,
    pub kind: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
}

/// Where the audio comes from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Source {
    /// `None`: that track is not recorded. `Some("")`: the system default device. Otherwise a device id or
    /// a case-insensitive part of its name.
    Devices { mic: Option<String>, system: Option<String> },
    /// WAV files instead of devices (tests, benchmarks). `speed` multiplies real time; `0` = as fast as possible.
    Files { mic: Option<PathBuf>, system: Option<PathBuf>, speed: f32 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StartArgs {
    /// The session folder (segments, journal). Created if missing.
    pub dir: PathBuf,
    /// Continue a session the previous worker lost (it crashed): keep its segments and lines.
    #[serde(default)]
    pub resume: bool,
    pub source: Source,
    pub model: PathBuf,
    #[serde(default)]
    pub model_name: String,
    #[serde(default)]
    pub gpu: bool,
    /// ISO code; `None` = detect.
    #[serde(default)]
    pub language: Option<String>,
    /// Send partial lines while recording.
    #[serde(default = "yes")]
    pub live: bool,
    /// Who writes the partial lines, when it is not `model` ([`crate::models::is_tiny`]). If it cannot, `model` does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live_model: Option<PathBuf>,
    /// Kept in the journal for recovery (notebook, page, title...).
    #[serde(default)]
    pub meta: Value,
    /// Separate the voices of the system track when the recording stops (`None`: all "Otros").
    #[serde(default)]
    pub speakers: Option<SpeakerModels>,
    /// Only record: what is said is heard elsewhere afterwards ([`crate::far`]), then [`Command::Recover`]. No model is used.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub far: bool,
    /// What is asked of Quill after [`Event::Heard`]: it begins just after the phrase, kept in memory until now, on the microphone
    /// that is already open. Nothing of it is written on the disk: no session folder, no audio in `finished`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub after_wake: bool,
}

/// The model files of speaker separation: pyannote segmentation 3.0 and CAM++ (the block engine, always
/// there as the fallback) and, when downloaded, the folder of pyannote community-1 (preferred).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SpeakerModels {
    pub segmentation: PathBuf,
    pub embedding: PathBuf,
    /// Folder with the files of [`crate::models::COMMUNITY1_MODELS`] (protocol 8).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub community1: Option<PathBuf>,
}

fn yes() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RecoverArgs {
    pub dir: PathBuf,
    pub model: PathBuf,
    #[serde(default)]
    pub model_name: String,
    #[serde(default)]
    pub gpu: bool,
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub speakers: Option<SpeakerModels>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Command {
    Hello,
    /// Devices, GPUs, microphone consent.
    Status,
    Start(StartArgs),
    Pause,
    Resume,
    Bookmark { kind: String },
    /// All the bookmarks of the recording as the app has them now (after one is added, retyped or
    /// noted): replaces the journal's, so a recovered meeting keeps their types and notes.
    Marks { marks: Vec<Mark> },
    /// Mute (`on`) or unmute one track while recording: it keeps its timeline but records silence, so
    /// nothing of it is kept, transcribed or separated, and its level is 0. Survives pause / resume.
    Mute { lane: Lane, on: bool },
    /// Extra data for the journal (the page made for the meeting).
    Meta { meta: Value },
    /// Stop recording, finish transcribing, write the audio, then `finished`.
    Stop,
    /// Finish a session from its journal (after a crash): transcribe what is missing, then `finished`.
    Recover(RecoverArgs),
    /// Levels only, before recording (the "Nueva reunión" sheet): open these devices and send
    /// `monitor_level` ~10 times a second; every buffer is dropped once measured. `None` closes them.
    /// Sending it again re-targets; `start` closes it first.
    Monitor { source: Option<Source> },
    /// Listen for «Oye Quill» ([`crate::wake`]) with only the microphone of `listen`: `waking` when it is open, `heard` once
    /// when it is said. The microphone then stays open some seconds for a `start` with `after_wake`; if none comes it is closed
    /// (`waking` with `None`) and what was kept is dropped. The sound never leaves the memory of this process. `None` stops;
    /// sending it again starts over; any other `start` stops it first.
    Wake { listen: Option<WakeArgs> },
    Ping,
    Shutdown,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WakeArgs {
    pub source: Source,
    /// The models folder, with [`crate::wake::MODELS`] in it.
    pub models: PathBuf,
    #[serde(default)]
    pub sensitivity: crate::wake::Sensitivity,
    /// Answer only to this one ([`crate::wake::voice_model`] has to be in `models`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<crate::wake::Voice>,
    /// Do not wait for it but learn who says it: `lesson` about ten times a second, and `learnt` at the end, when the microphone is
    /// closed. It is stopped as the other.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub learn: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub default: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Gpu {
    pub name: String,
    pub vram_mb: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WorkerStatus {
    pub mics: Vec<Device>,
    pub outputs: Vec<Device>,
    pub gpus: Vec<Gpu>,
    /// The GPU backend compiled into the worker (`vulkan`), if any.
    pub gpu_backend: Option<String>,
    /// Windows' microphone switch for desktop apps: `Some(false)` = denied.
    pub mic_consent: Option<bool>,
    pub threads: u32,
}

/// A settled line.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Line {
    pub lane: Lane,
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
    /// Who said it, when speaker separation ran («Hablante 1»...); `None` = the lane's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker: Option<String>,
}

impl Line {
    /// The name shown for this line.
    pub fn who(&self) -> &str {
        self.speaker.as_deref().unwrap_or(self.lane.speaker())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProblemKind {
    /// No input device at all.
    NoMic,
    /// The microphone gives exact silence: Windows' privacy switch blocks it.
    MicPermission,
    /// The microphone stopped (unplugged); the track goes on as silence until it comes back.
    MicLost,
    /// The output device cannot be captured (missing, exclusive mode).
    SystemUnavailable,
    SystemLost,
    DiskLow,
    ModelMissing,
    ModelLoad,
    /// GPU asked for but not usable: the processor transcribes.
    NoGpu,
    /// A lost device works again (informative).
    Recovered,
    Unexpected,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    Transcribe,
    Speakers,
    Audio,
}

/// The voice of one separated speaker, for «Voces conocidas». Prints of different `model`s never
/// compare: each saved voice keeps the model it was made with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VoicePrint {
    /// The label on its lines («Hablante 2»).
    pub speaker: String,
    /// Which embedding model made it, e.g. `wespeaker-resnet34` or `campp`. Never a path.
    pub model: String,
    /// L2-normalised: cosine similarity is the dot product.
    pub vector: Vec<f32>,
    /// How much this speaker spoke (ms): short voices make weak prints.
    pub speech_ms: i64,
    /// About 5 s where only this speaker talks, to play back («Escuchar»). `None`: no clean stretch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample: Option<(i64, i64)>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "ev", rename_all = "snake_case")]
pub enum Event {
    Hello { version: String, protocol: u32, gpu_backend: Option<String>, pid: u32 },
    Status(WorkerStatus),
    /// Capture is running. Device names actually opened (`None`: track off or unavailable).
    Started { mic: Option<String>, system: Option<String>, resumed_ms: i64 },
    /// The model is loaded.
    Ready { backend: String, device: Option<String>, model: String, load_ms: u64 },
    /// ~10 per second while recording. Levels 0..=1 (display scale), `t_ms` = recording time.
    Level {
        t_ms: i64,
        mic: f32,
        system: f32,
        /// While the microphone is muted: its level before muting (only measured, never kept).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        muted_mic: Option<f32>,
    },
    Partial { lane: Lane, start_ms: i64, text: String },
    Final(Line),
    Bookmark {
        at_ms: i64,
        kind: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        label: String,
    },
    Progress { step: Step, done: u32, total: u32 },
    Problem { kind: ProblemKind, message: String, #[serde(default)] free_mb: Option<u64> },
    /// After speaker separation, just before `finished`: one print per «Hablante N» of the system track.
    Voices { voices: Vec<VoicePrint> },
    /// A recording with `far` stopped: all of it is in its folder.
    Recorded { duration_ms: i64 },
    Finished { lines: Vec<Line>, audio: Option<PathBuf>, duration_ms: i64, model: String },
    Failed { kind: ProblemKind, message: String },
    Pong,
    Log { message: String },
    /// The monitor's devices: opened (their names) or, with both `None`, closed and released.
    Monitoring { mic: Option<String>, system: Option<String> },
    /// ~10 per second while monitoring. Levels 0..=1 on the same scale as `level`.
    MonitorLevel { mic: f32, system: f32 },
    /// Listening for the wake phrase with this microphone; `None`: it is closed, `error` when it was not asked to.
    Waking {
        mic: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<ProblemKind>,
    },
    /// «Oye Quill» has been said. The microphone waits for a `start` with `after_wake`.
    Heard,
    /// How the learning of a voice goes.
    Lesson(crate::wake::LessonAt),
    /// The voice, once: nobody but the app has it, and it is not kept here.
    Learnt { voice: crate::wake::Voice },
}

impl Event {
    pub fn to_line(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| r#"{"ev":"log","message":"unserialisable event"}"#.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_expected_speakers_hint_is_read_from_meta() {
        assert_eq!(expected_speakers(&serde_json::json!({"title": "x", "expected_speakers": 3})), Some(3));
        for bad in [serde_json::json!({}), serde_json::json!({"expected_speakers": 0}), serde_json::json!({"expected_speakers": "3"}), serde_json::json!({"expected_speakers": 500}), serde_json::json!(null)] {
            assert_eq!(expected_speakers(&bad), None, "{bad}");
        }
    }

    #[test]
    fn commands_and_events_round_trip_as_one_line() {
        let c = Command::Start(StartArgs {
            dir: "C:\\x".into(),
            resume: false,
            source: Source::Files { mic: Some("a.wav".into()), system: None, speed: 0. },
            model: "m.bin".into(),
            model_name: "base".into(),
            gpu: true,
            language: Some("es".into()),
            live: true,
            live_model: Some("t.tzf.gz".into()),
            meta: serde_json::json!({"page": "p1"}),
            speakers: Some(SpeakerModels { segmentation: "s.onnx".into(), embedding: "e.onnx".into(), community1: Some("c1".into()) }),
            far: false,
            after_wake: false,
        });
        let s = serde_json::to_string(&c).unwrap();
        assert!(!s.contains('\n') && s.contains(r#""cmd":"start""#), "{s}");
        assert_eq!(serde_json::from_str::<Command>(&s).unwrap(), c);
        let e = Event::Final(Line { lane: Lane::Mic, start_ms: 1, end_ms: 2, text: "hola".into(), speaker: None });
        let l = e.to_line();
        assert!(l.contains(r#""ev":"final""#) && l.contains(r#""lane":"mic""#) && !l.contains("speaker"), "{l}");
        assert_eq!(serde_json::from_str::<Event>(&l).unwrap(), e);
        let e = Event::Final(Line { lane: Lane::System, start_ms: 1, end_ms: 2, text: "sí".into(), speaker: Some("Hablante 2".into()) });
        assert_eq!(serde_json::from_str::<Event>(&e.to_line()).unwrap(), e);
        assert_eq!(serde_json::from_str::<Command>(r#"{"cmd":"ping"}"#).unwrap(), Command::Ping);
        // defaults keep old callers working
        let min = r#"{"cmd":"start","dir":"d","source":{"kind":"devices","mic":"","system":null},"model":"m"}"#;
        match serde_json::from_str::<Command>(min).unwrap() {
            Command::Start(a) => assert!(a.live && !a.resume && a.language.is_none() && a.speakers.is_none()),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn wake_round_trips() {
        let c = Command::Wake { listen: Some(WakeArgs { source: Source::Devices { mic: Some(String::new()), system: None }, models: "m".into(), sensitivity: crate::wake::Sensitivity::High, voice: None, learn: false }) };
        let s = serde_json::to_string(&c).unwrap();
        assert!(s.contains(r#""cmd":"wake""#) && s.contains(r#""sensitivity":"high""#), "{s}");
        assert_eq!(serde_json::from_str::<Command>(&s).unwrap(), c);
        assert_eq!(serde_json::from_str::<Command>(r#"{"cmd":"wake","listen":null}"#).unwrap(), Command::Wake { listen: None });
        assert_eq!(Event::Heard.to_line(), r#"{"ev":"heard"}"#);
        assert!(!s.contains("voice") && !s.contains("learn"), "{s}");
        let voice = crate::wake::Voice::from_bytes(&[1, 1, 2, 0, 127, 0]).unwrap();
        let e = Event::Learnt { voice: voice.clone() };
        assert_eq!(serde_json::from_str::<Event>(&e.to_line()).unwrap(), e);
        assert!(!format!("{:?}", Command::Wake { listen: Some(WakeArgs { source: Source::Devices { mic: None, system: None }, models: "m".into(), sensitivity: Default::default(), voice: Some(voice), learn: true }) }).contains("1.0"));
        let e = Event::Lesson(crate::wake::LessonAt { heard: 2, of: 5, level: 0.5, again: Some(crate::wake::Again::Quiet) });
        assert_eq!(e.to_line(), r#"{"ev":"lesson","heard":2,"of":5,"level":0.5,"again":"quiet"}"#);
    }

    #[test]
    fn monitor_round_trips() {
        for c in [Command::Monitor { source: Some(Source::Devices { mic: Some(String::new()), system: None }) }, Command::Monitor { source: None }] {
            let s = serde_json::to_string(&c).unwrap();
            assert!(s.contains(r#""cmd":"monitor""#), "{s}");
            assert_eq!(serde_json::from_str::<Command>(&s).unwrap(), c);
        }
        for e in [Event::MonitorLevel { mic: 0.5, system: 0.0 }, Event::Monitoring { mic: Some("Yeti".into()), system: None }] {
            assert_eq!(serde_json::from_str::<Event>(&e.to_line()).unwrap(), e);
        }
        assert!(Event::MonitorLevel { mic: 0.5, system: 0.0 }.to_line().contains(r#""ev":"monitor_level""#));
    }
}
