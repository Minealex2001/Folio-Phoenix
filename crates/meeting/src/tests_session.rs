//! The worker driven end to end with WAV files (no device, no Whisper: a transcriber that reports the
//! length of what it was given).

use std::io::{BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use web_time::{Duration, Instant};

use crate::journal::{self, Rec};
use crate::proto::{Command, Event, Lane, Line, ProblemKind, RecoverArgs, Source, StartArgs};
use crate::session::{self, Emit};
use crate::transcribe::testing::echo_loader;
use crate::worker::{Backend, serve};

fn tone(ms: usize, amp: f32) -> Vec<i16> {
    (0..ms * 16).map(|i| crate::dsp::to_i16((i as f32 * 0.09).sin() * amp)).collect()
}

fn silence(ms: usize) -> Vec<i16> {
    vec![0; ms * 16]
}

/// A 16 kHz mono file of silence with tones at the given (start, length) ms.
fn file(dir: &Path, name: &str, total_ms: usize, tones: &[(usize, usize)]) -> PathBuf {
    let mut s = silence(total_ms);
    for (at, len) in tones {
        let t = tone(*len, 0.3);
        s[at * 16..at * 16 + t.len()].copy_from_slice(&t);
    }
    let p = dir.join(name);
    crate::wav::write_atomic(&p, 1, 16_000, &s).unwrap();
    p
}

struct Harness {
    tx: Option<std::io::PipeWriter>,
    rx: Receiver<Event>,
    seen: Vec<Event>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Harness {
    fn new() -> Self {
        let (r, w) = std::io::pipe().unwrap();
        let (etx, rx) = channel();
        let etx = std::sync::Mutex::new(etx);
        let emit: Emit = std::sync::Arc::new(move |e| {
            let _ = etx.lock().unwrap().send(e);
        });
        let backend = Backend {
            version: "test".into(),
            gpu_backend: None,
            gpus: Box::new(Vec::new),
            threads: 1,
            loader: Box::new(|m, _| echo_loader(if m.ends_with("slow.bin") { 400 } else { 5 })),
            live: Some(Box::new(|m| if m.ends_with("bad.tzf.gz") { Box::new(|| Err("bad".into())) } else { crate::transcribe::testing::picky_loader() })),
            // `community1` set: a whole engine as community-1 ("broken": one that fails, to reach the fallback)
            diarizer: Some(Box::new(|m: crate::proto::SpeakerModels| {
                Box::new(move || match &m.community1 {
                    Some(p) => Ok(Box::new(crate::speakers::testing::LoudnessWhole::new(p.ends_with("broken"))) as Box<dyn crate::speakers::Diarizer>),
                    None => Ok(Box::new(crate::speakers::testing::Loudness) as Box<dyn crate::speakers::Diarizer>),
                })
            })),
            // the "phrase" is anything loud
            wake: Some(std::sync::Arc::new(|_: &crate::proto::WakeArgs| Ok(Box::new(|x: &[i16]| x.iter().any(|s| s.unsigned_abs() > 5_000).then_some(8_000_usize)) as crate::worker::Ear))),
            // a "voice" is something loud three times
            teach: Some(std::sync::Arc::new(|_: &Path| {
                let (mut n, mut loud) = (0, false);
                Ok(Box::new(move |x: &[i16]| {
                    let was = std::mem::replace(&mut loud, x.iter().any(|s| s.unsigned_abs() > 5_000));
                    n += u32::from(loud && !was);
                    (crate::wake::LessonAt { heard: n, of: 3, level: 0.0, again: None }, (n == 3).then(|| crate::wake::Voice::from_bytes(&[1, 1, 1, 0, 127]).unwrap()))
                }) as crate::worker::Teacher)
            })),
        };
        let thread = std::thread::spawn(move || serve(BufReader::new(r), emit, backend));
        Self { tx: Some(w), rx, seen: Vec::new(), thread: Some(thread) }
    }

    fn send(&mut self, c: &Command) {
        let mut l = serde_json::to_string(c).unwrap();
        l.push('\n');
        self.tx.as_mut().unwrap().write_all(l.as_bytes()).unwrap();
    }

    /// Events until one matches (included); panics after `secs`.
    fn until(&mut self, secs: u64, f: impl Fn(&Event) -> bool) -> Event {
        let end = Instant::now() + Duration::from_secs(secs);
        loop {
            let left = end.saturating_duration_since(Instant::now());
            let e = self.rx.recv_timeout(left).unwrap_or_else(|_| panic!("timed out; seen: {:?}", self.seen.iter().filter(|e| !matches!(e, Event::Level { .. })).collect::<Vec<_>>()));
            self.seen.push(e.clone());
            if f(&e) {
                return e;
            }
        }
    }

    fn close(mut self) {
        self.tx = None;
        if let Some(t) = self.thread.take() {
            t.join().unwrap();
        }
    }
}

fn start(dir: &Path, mic: Option<PathBuf>, system: Option<PathBuf>, speed: f32, model: &Path) -> Command {
    Command::Start(StartArgs {
        dir: dir.to_path_buf(),
        resume: false,
        source: Source::Files { mic, system, speed },
        model: model.to_path_buf(),
        model_name: "echo".into(),
        gpu: false,
        language: Some("es".into()),
        live: true,
        live_model: None,
        meta: serde_json::json!({"title": "Prueba"}),
        speakers: None,
        far: false,
        after_wake: false,
    })
}

fn fake_model(dir: &Path) -> PathBuf {
    let p = dir.join("model.bin");
    std::fs::write(&p, b"x").unwrap();
    p
}

/// Four seconds of voice and one of silence, twice, at the speed of a real talk (doubled), with the light model of `live`.
fn talk(lang: &str, live: &str, model: &str) -> Vec<Event> {
    let d = tempfile::tempdir().unwrap();
    let model = d.path().join(model);
    std::fs::write(&model, b"x").unwrap();
    let light = d.path().join(live);
    std::fs::write(&light, b"x").unwrap();
    let wav = file(d.path(), "a.wav", 10_000, &[(0, 4_000), (5_000, 4_000)]);
    let mut h = Harness::new();
    let Command::Start(a) = start(&d.path().join("s"), Some(wav), None, 2.0, &model) else { unreachable!() };
    h.send(&Command::Start(StartArgs { live_model: Some(light), language: Some(lang.into()), ..a }));
    h.until(20, |e| matches!(e, Event::Finished { .. }));
    let seen = h.seen.iter().filter(|e| matches!(e, Event::Partial { .. } | Event::Final(_) | Event::Log { .. })).cloned().collect();
    h.close();
    seen
}

fn partials(ev: &[Event]) -> Vec<String> {
    ev.iter().filter_map(|e| if let Event::Partial { text, .. } = e { Some(text.clone()) } else { None }).collect()
}

#[test]
fn a_light_model_writes_while_somebody_talks_and_the_other_the_final_text() {
    let ev = talk("es", "light.tzf.gz", "model.bin");
    let p = partials(&ev);
    assert!(p.len() >= 8, "{ev:?}");
    assert!(p.iter().all(|t| t.starts_with('~')), "{p:?}");
    let finals: Vec<_> = ev.iter().filter_map(|e| if let Event::Final(l) = e { Some(l.text.clone()) } else { None }).collect();
    assert_eq!(finals.len(), 2, "{ev:?}");
    assert!(finals.iter().all(|t| t.ends_with(" ms") && !t.contains('~')), "{finals:?}");
}

#[test]
fn what_is_not_final_yet_stays_on_the_screen_while_the_next_turn_is_spoken() {
    let mut o = crate::session::Open::default();
    assert!(o.write(0, "uno"));
    o.close(0);
    assert!(!o.write(0, "uno dos"), "its final text is on its way");
    assert!(o.write(5_000, "tres"));
    assert_eq!(o.text(), Some((0, "uno tres".into())));
    o.settle(0);
    assert_eq!(o.text(), Some((5_000, "tres".into())));
    assert!(!o.write(0, "uno"), "late, and settled");
    o.close(5_000);
    o.settle(5_000);
    assert_eq!(o.text(), None);
}

#[test]
fn without_the_light_model_or_in_a_language_it_does_not_know_the_other_writes_it_all() {
    for (lang, live, why) in [("es", "bad.tzf.gz", "not loaded"), ("eu", "light.tzf.gz", "language eu")] {
        let ev = talk(lang, live, "model.bin");
        let p = partials(&ev);
        assert!(p.len() >= 3 && p.iter().all(|t| !t.contains('~')), "{ev:?}");
        assert!(ev.iter().any(|e| matches!(e, Event::Log { message } if message.contains(why))), "{ev:?}");
    }
}

#[test]
fn the_monitor_measures_levels_retargets_writes_nothing_and_yields_to_start() {
    let d = tempfile::tempdir().unwrap();
    let model = fake_model(d.path());
    let loud = file(d.path(), "loud.wav", 20_000, &[(0, 20_000)]);
    let files = |mic: Option<PathBuf>, system: Option<PathBuf>| Some(Source::Files { mic, system, speed: 1.0 });
    let before: Vec<_> = std::fs::read_dir(d.path()).unwrap().collect();
    let mut h = Harness::new();
    h.send(&Command::Monitor { source: files(Some(loud.clone()), None) });
    assert!(matches!(h.until(5, |e| matches!(e, Event::Monitoring { .. })), Event::Monitoring { mic: Some(_), system: None }));
    let Event::MonitorLevel { mic, system } = h.until(5, |e| matches!(e, Event::MonitorLevel { mic, .. } if *mic > 0.)) else { unreachable!() };
    assert!(mic > 0.5 && system == 0.0, "{mic} {system}");
    // re-target: the tone moves to the other track; the old source is closed first
    h.send(&Command::Monitor { source: files(None, Some(loud.clone())) });
    assert!(matches!(h.until(5, |e| matches!(e, Event::Monitoring { .. })), Event::Monitoring { mic: None, system: None }));
    assert!(matches!(h.until(5, |e| matches!(e, Event::Monitoring { .. })), Event::Monitoring { mic: None, system: Some(_) }));
    h.until(5, |e| matches!(e, Event::MonitorLevel { mic, system } if *mic == 0. && *system > 0.5));
    // the monitor writes nothing anywhere
    assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), before.len());
    // a recording takes the devices: the monitor closes, the session starts
    h.send(&start(&d.path().join("s"), Some(loud), None, 0.0, &model));
    h.until(5, |e| matches!(e, Event::Monitoring { mic: None, system: None }));
    h.until(5, |e| matches!(e, Event::Started { .. }));
    h.send(&Command::Stop);
    h.until(30, |e| matches!(e, Event::Finished { .. }));
    // no level from the monitor after it closed
    let n = h.seen.iter().rposition(|e| matches!(e, Event::Monitoring { mic: None, system: None })).unwrap();
    assert!(!h.seen[n..].iter().any(|e| matches!(e, Event::MonitorLevel { .. })));
    // `None` stops it; a monitor running at shutdown is closed too
    h.send(&Command::Monitor { source: files(Some(d.path().join("loud.wav")), None) });
    h.until(5, |e| matches!(e, Event::Monitoring { mic: Some(_), .. }));
    h.send(&Command::Monitor { source: None });
    h.until(5, |e| matches!(e, Event::Monitoring { mic: None, system: None }));
    h.send(&Command::Monitor { source: files(Some(d.path().join("loud.wav")), None) });
    h.until(5, |e| matches!(e, Event::Monitoring { mic: Some(_), .. }));
    h.close();
}

#[test]
fn the_wake_phrase_waits_a_moment_for_somebody_and_closes_the_microphone() {
    use crate::proto::WakeArgs;
    let d = tempfile::tempdir().unwrap();
    let a = file(d.path(), "a.wav", 5_000, &[(1_000, 500)]);
    let quiet = file(d.path(), "q.wav", 20_000, &[]);
    let before = std::fs::read_dir(d.path()).unwrap().count();
    let wake = |mic: &Path| Command::Wake { listen: Some(WakeArgs { source: Source::Files { mic: Some(mic.into()), system: None, speed: 2.0 }, models: d.path().into(), sensitivity: Default::default(), voice: None, learn: false }) };
    let mut h = Harness::new();
    h.send(&wake(&a));
    h.until(5, |e| matches!(e, Event::Waking { mic: Some(_), .. }));
    h.until(5, |e| matches!(e, Event::Heard));
    h.until(9, |e| matches!(e, Event::Waking { mic: None, error: None, .. }));
    // stopped when asked, and by a recording: nothing is said to have been heard
    h.send(&wake(&quiet));
    h.until(5, |e| matches!(e, Event::Waking { mic: Some(_), .. }));
    h.send(&Command::Wake { listen: None });
    h.until(5, |e| matches!(e, Event::Waking { mic: None, .. }));
    h.send(&wake(&d.path().join("missing.wav")));
    h.until(5, |e| matches!(e, Event::Waking { mic: None, error: Some(_), kind: Some(_) }));
    assert_eq!(h.seen.iter().filter(|e| matches!(e, Event::Heard)).count(), 1);
    assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), before);
    h.close();
}

#[test]
fn a_voice_is_learnt_and_the_microphone_is_closed() {
    use crate::proto::WakeArgs;
    let d = tempfile::tempdir().unwrap();
    let mut h = Harness::new();
    let learn = |mic: &Path| Command::Wake { listen: Some(WakeArgs { source: Source::Files { mic: Some(mic.into()), system: None, speed: 2.0 }, models: d.path().into(), sensitivity: Default::default(), voice: None, learn: true }) };
    h.send(&learn(&file(d.path(), "three.wav", 6_000, &[(1_000, 500), (2_500, 500), (4_000, 500)])));
    h.until(9, |e| matches!(e, Event::Learnt { .. }));
    h.until(5, |e| matches!(e, Event::Waking { mic: None, error: None, .. }));
    assert!(h.seen.iter().any(|e| matches!(e, Event::Lesson(a) if a.heard == 2)));
    assert!(!h.seen.iter().any(|e| matches!(e, Event::Heard)));
    // the sound ends before: nothing is learnt
    h.send(&learn(&file(d.path(), "one.wav", 2_000, &[(1_000, 500)])));
    h.until(9, |e| matches!(e, Event::Waking { mic: None, error: None, .. }));
    assert_eq!(h.seen.iter().filter(|e| matches!(e, Event::Learnt { .. })).count(), 1);
    h.close();
}

#[test]
fn what_is_said_right_after_the_phrase_begins_the_dictation_and_nothing_is_written() {
    use crate::proto::WakeArgs;
    let d = tempfile::tempdir().unwrap();
    let model = fake_model(d.path());
    // something before, the phrase at 6 s, the order just after it
    let a = file(d.path(), "a.wav", 20_000, &[(6_000, 400), (6_600, 1_500)]);
    let before = std::fs::read_dir(d.path()).unwrap().count();
    let mut h = Harness::new();
    h.send(&Command::Wake { listen: Some(WakeArgs { source: Source::Files { mic: Some(a.clone()), system: None, speed: 4.0 }, models: d.path().into(), sensitivity: Default::default(), voice: None, learn: false }) });
    h.until(5, |e| matches!(e, Event::Heard));
    // whoever listens takes its time
    std::thread::sleep(Duration::from_millis(700));
    let Command::Start(s) = start(&d.path().join("s"), Some(a.clone()), None, 1.0, &model) else { unreachable!() };
    h.send(&Command::Start(StartArgs { after_wake: true, live: false, ..s.clone() }));
    let Event::Finished { lines, audio, duration_ms, .. } = h.until(30, |e| matches!(e, Event::Finished { .. } | Event::Failed { .. })) else { panic!() };
    // half a second before it was noticed, not the 6 s; and nothing missing until the end
    assert!((14_000..=14_700).contains(&duration_ms), "{duration_ms}");
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].start_ms < 700 && lines[0].end_ms > 2_000, "{lines:?}");
    assert_eq!(audio, None);
    assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), before);
    // the phrase itself does not count as somebody speaking: nobody is waited for because of it
    let loud = h.seen.iter().filter(|e| matches!(e, Event::Level { mic, .. } if *mic > 0.1)).count();
    assert!(loud >= 1);
    // with nobody waiting, it is a dictation as any other
    h.send(&Command::Start(StartArgs { after_wake: true, live: false, source: Source::Files { mic: Some(a), system: None, speed: 0.0 }, ..s }));
    let Event::Finished { duration_ms, audio, .. } = h.until(30, |e| matches!(e, Event::Finished { .. } | Event::Failed { .. })) else { panic!() };
    assert_eq!((duration_ms, audio), (20_000, None));
    assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), before);
    h.close();
}

#[test]
fn two_tracks_become_tu_and_otros_lines_with_times_audio_and_a_journal() {
    let d = tempfile::tempdir().unwrap();
    let model = fake_model(d.path());
    let mic = file(d.path(), "mic.wav", 12_000, &[(1_000, 2_000)]);
    let sys = file(d.path(), "sys.wav", 12_000, &[(5_000, 3_000)]);
    let sess = d.path().join("s1");
    let mut h = Harness::new();
    h.send(&Command::Hello);
    assert!(matches!(h.until(5, |e| matches!(e, Event::Hello { .. })), Event::Hello { protocol: crate::proto::PROTOCOL, .. }));
    h.send(&start(&sess, Some(mic), Some(sys), 0.0, &model));
    let fin = h.until(30, |e| matches!(e, Event::Finished { .. } | Event::Failed { .. }));
    let Event::Finished { lines, audio, duration_ms, model } = fin else { panic!("{fin:?}") };
    assert_eq!(model, "echo");
    assert_eq!(duration_ms, 12_000);
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert_eq!(lines[0].lane, Lane::Mic);
    assert!((600..=1_000).contains(&lines[0].start_ms), "{lines:?}");
    assert_eq!(lines[1].lane, Lane::System);
    assert!((4_600..=5_000).contains(&lines[1].start_ms));
    assert!(lines[1].end_ms > 8_000 && lines[1].end_ms < 8_600);
    assert!(h.seen.iter().any(|e| matches!(e, Event::Started { mic: Some(_), system: Some(_), .. })));
    assert!(h.seen.iter().any(|e| matches!(e, Event::Ready { .. })));
    assert!(h.seen.iter().any(|e| matches!(e, Event::Final(l) if l.lane == Lane::Mic)));
    assert!(h.seen.iter().any(|e| matches!(e, Event::Progress { step: crate::proto::Step::Speakers, .. })));
    // the stored audio: the whole meeting, mono
    let a = crate::wav::read(&audio.unwrap()).unwrap();
    assert_eq!((a.channels, a.rate, a.frames()), (1, 16_000, 192_000));
    // the journal says the same
    let st = journal::read(&sess).unwrap();
    assert_eq!(st.segs.len(), 2);
    assert_eq!(st.segs[1].1, 10_000);
    assert_eq!(st.texts.iter().filter(|t| !t.text.is_empty()).count(), 2);
    assert_eq!(st.finished.as_ref().map(|f| f.0), Some(12_000));
    assert_eq!(st.title(), "Prueba");
    h.close();
}

#[test]
fn pause_drops_audio_from_the_recording_and_bookmarks_are_journalled() {
    let d = tempfile::tempdir().unwrap();
    let model = fake_model(d.path());
    let mic = file(d.path(), "mic.wav", 8_000, &[]);
    let sess = d.path().join("s");
    let mut h = Harness::new();
    // 8 s of file at 4x: 2 s of wall time; 0.5 s paused = 2 s of audio not recorded
    h.send(&start(&sess, Some(mic), None, 4.0, &model));
    h.until(5, |e| matches!(e, Event::Started { .. }));
    std::thread::sleep(Duration::from_millis(400));
    h.send(&Command::Bookmark { kind: "decision".into() });
    h.send(&Command::Pause);
    std::thread::sleep(Duration::from_millis(500));
    h.send(&Command::Resume);
    let Event::Finished { duration_ms, .. } = h.until(20, |e| matches!(e, Event::Finished { .. })) else { unreachable!() };
    assert!((5_400..=6_600).contains(&duration_ms), "{duration_ms}");
    let st = journal::read(&sess).unwrap();
    assert_eq!(st.bookmarks.len(), 1);
    assert!((1_000..=2_400).contains(&st.bookmarks[0].at_ms), "{:?}", st.bookmarks);
    h.close();
}

#[test]
fn a_muted_track_records_silence_and_keeps_its_timeline() {
    let d = tempfile::tempdir().unwrap();
    let model = fake_model(d.path());
    // 8 s at 4x = 2 s of wall time. The first tone (3.0-4.5 s, wall 0.75-1.1 s) falls while the
    // microphone is muted; the second (6.5-7.5 s, wall 1.6-1.9 s) after it comes back.
    let mic = file(d.path(), "mic.wav", 8_000, &[(3_000, 1_500), (6_500, 1_000)]);
    let sess = d.path().join("s");
    let mut h = Harness::new();
    h.send(&start(&sess, Some(mic), None, 4.0, &model));
    h.until(5, |e| matches!(e, Event::Started { .. }));
    h.send(&Command::Mute { lane: Lane::Mic, on: true });
    // pausing while muted does not unmute
    std::thread::sleep(Duration::from_millis(200));
    h.send(&Command::Pause);
    h.send(&Command::Resume);
    std::thread::sleep(Duration::from_millis(1_150));
    h.send(&Command::Mute { lane: Lane::Mic, on: false });
    let fin = h.until(20, |e| matches!(e, Event::Finished { .. } | Event::Failed { .. }));
    let Event::Finished { lines, audio, duration_ms, .. } = fin else { panic!("{fin:?}") };
    assert!((7_600..=8_000).contains(&duration_ms), "the clock went on while muted: {duration_ms}");
    let mic_lines: Vec<&Line> = lines.iter().filter(|l| l.lane == Lane::Mic).collect();
    assert_eq!(mic_lines.len(), 1, "only the tone after unmuting is heard: {lines:?}");
    assert!(mic_lines[0].start_ms >= 5_800, "{lines:?}");
    // the kept audio is silent where the track was muted, and has the second tone
    let a = crate::wav::read(&audio.unwrap()).unwrap();
    let s = &a.samples;
    assert!(s[3_100 * 16..4_400 * 16].iter().all(|x| *x == 0.0), "muted span kept nothing");
    assert!(s[(6_600 * 16).min(s.len())..(7_400 * 16).min(s.len())].iter().any(|x| *x != 0.0), "the unmuted tone is kept");
    // the muted microphone was still measured (for "you are talking muted"), and only while muted
    assert!(h.seen.iter().any(|e| matches!(e, Event::Level { muted_mic: Some(v), mic, .. } if *v > 0.05 && *mic == 0.0)), "a muted tone shows as muted_mic");
    assert!(!h.seen.iter().any(|e| matches!(e, Event::Level { muted_mic: Some(_), mic, .. } if *mic > 0.0)));
    h.close();
}

#[test]
fn mute_goes_over_the_wire() {
    let c = Command::Mute { lane: Lane::System, on: true };
    let j = serde_json::to_string(&c).unwrap();
    assert_eq!(j, r#"{"cmd":"mute","lane":"system","on":true}"#);
    assert_eq!(serde_json::from_str::<Command>(&j).unwrap(), c);
}

#[test]
fn stop_mid_way_and_a_missing_model_and_a_second_start_are_handled() {
    let d = tempfile::tempdir().unwrap();
    let model = fake_model(d.path());
    let mic = file(d.path(), "mic.wav", 60_000, &[(500, 1_500)]);
    let mut h = Harness::new();
    h.send(&start(&d.path().join("x"), Some(mic.clone()), None, 1.0, &d.path().join("none.bin")));
    assert!(matches!(h.until(5, |e| matches!(e, Event::Failed { .. })), Event::Failed { kind: ProblemKind::ModelMissing, .. }));
    h.send(&start(&d.path().join("y"), Some(mic.clone()), None, 1.0, &model));
    h.until(5, |e| matches!(e, Event::Started { .. }));
    h.send(&start(&d.path().join("z"), Some(mic), None, 1.0, &model));
    assert!(matches!(h.until(5, |e| matches!(e, Event::Failed { .. })), Event::Failed { kind: ProblemKind::Unexpected, .. }));
    std::thread::sleep(Duration::from_millis(2_500));
    h.send(&Command::Stop);
    let Event::Finished { lines, duration_ms, .. } = h.until(20, |e| matches!(e, Event::Finished { .. })) else { unreachable!() };
    assert!((2_000..=4_000).contains(&duration_ms), "{duration_ms}");
    assert_eq!(lines.len(), 1);
    // levels were reported while recording, with the recording time
    assert!(h.seen.iter().any(|e| matches!(e, Event::Level { t_ms, mic, .. } if *t_ms > 0 && *mic > 0.0)));
    h.close();
}

#[test]
fn closing_the_input_finishes_the_recording_cleanly() {
    let d = tempfile::tempdir().unwrap();
    let model = fake_model(d.path());
    let mic = file(d.path(), "mic.wav", 60_000, &[]);
    let sess = d.path().join("s");
    let mut h = Harness::new();
    h.send(&start(&sess, Some(mic), None, 1.0, &model));
    h.until(5, |e| matches!(e, Event::Started { .. }));
    std::thread::sleep(Duration::from_millis(1_200));
    h.close(); // Folio went away
    let st = journal::read(&sess).unwrap();
    assert!(st.stopped.is_some() && st.finished.is_some());
    assert!(sess.join(journal::FINAL_AUDIO).is_file());
}

/// A session folder as a crash leaves it: three segments on disk, the first utterance transcribed,
/// no stop. Recovery transcribes the rest and writes the audio.
#[test]
fn recovery_finishes_a_crashed_session_from_its_journal() {
    let d = tempfile::tempdir().unwrap();
    let sess = d.path().join("crashed");
    let mut j = journal::Journal::open(&sess).unwrap();
    j.add(&Rec::Start { v: 1, created_ms: 1, mic: true, system: true, language: Some("es".into()), model: "echo".into(), meta: serde_json::json!({"title": "Caída"}) }, true).unwrap();
    // mic: voice at 2-4 s (already transcribed) and 21-23 s; system: voice at 12-15 s
    let mut mic = silence(30_000);
    let mut sys = silence(30_000);
    for (at, len, on_mic) in [(2_000usize, 2_000usize, true), (21_000, 2_000, true), (12_000, 3_000, false)] {
        let t = tone(len, 0.3);
        let buf = if on_mic { &mut mic } else { &mut sys };
        buf[at * 16..at * 16 + t.len()].copy_from_slice(&t);
    }
    for n in 0..3u32 {
        let r = (n as usize * 160_000)..((n as usize + 1) * 160_000);
        let inter: Vec<i16> = mic[r.clone()].iter().zip(&sys[r]).flat_map(|(a, b)| [*a, *b]).collect();
        crate::wav::write_atomic(&journal::seg_path(&sess, n + 1), 2, 16_000, &inter).unwrap();
        j.add(&Rec::Seg { n: n + 1, t0_ms: n as i64 * 10_000, frames: 160_000 }, true).unwrap();
    }
    j.add(&Rec::Text { lane: Lane::Mic, start_ms: 1_700, end_ms: 4_300, text: "ya transcrito".into() }, false).unwrap();
    j.add(&Rec::Bookmark { at_ms: 13_000, kind: "important".into() }, false).unwrap();
    // the app retyped it and wrote a note: what it sent last wins
    j.add(&Rec::Marks { marks: vec![crate::proto::Mark { at_ms: 13_000, kind: "decision".into(), label: "Se aprueba".into() }] }, false).unwrap();
    drop(j);
    // a half-written segment the journal never heard of is ignored
    std::fs::write(sess.join("seg-000004.wav.tmp"), b"RIFF").unwrap();

    let mut h = Harness::new();
    h.send(&Command::Recover(RecoverArgs { dir: sess.clone(), model: "m".into(), model_name: String::new(), gpu: false, language: None, speakers: None }));
    let Event::Finished { lines, audio, duration_ms, model } = h.until(30, |e| matches!(e, Event::Finished { .. } | Event::Failed { .. })) else { panic!("{:?}", h.seen) };
    assert_eq!(model, "echo", "the model named in the journal");
    assert_eq!(duration_ms, 30_000);
    let starts: Vec<(Lane, i64)> = lines.iter().map(|l| (l.lane, l.start_ms / 1000)).collect();
    assert_eq!(starts, vec![(Lane::Mic, 1), (Lane::System, 11), (Lane::Mic, 20)], "{lines:?}");
    assert_eq!(lines[0].text, "ya transcrito", "what was already done is kept, not redone");
    assert!(h.seen.iter().any(|e| matches!(e, Event::Bookmark { at_ms: 13_000, kind, label } if kind == "decision" && label == "Se aprueba")));
    assert_eq!(crate::wav::read(&audio.unwrap()).unwrap().frames(), 480_000);
    // a second recovery of a finished session gives the same result without new work
    h.send(&Command::Recover(RecoverArgs { dir: sess.clone(), model: "m".into(), model_name: String::new(), gpu: false, language: None, speakers: None }));
    let n_before = h.seen.len();
    let Event::Finished { lines: again, .. } = h.until(30, |e| matches!(e, Event::Finished { .. })) else { unreachable!() };
    assert_eq!(again, lines);
    assert!(!h.seen[n_before..].iter().any(|e| matches!(e, Event::Final(_))));
    h.close();
}

/// Somebody else hears it: nothing is transcribed while it records, and what they did not hear, here afterwards.
#[test]
fn a_recording_heard_elsewhere_needs_no_model() {
    let d = tempfile::tempdir().unwrap();
    let mic = file(d.path(), "mic.wav", 30_000, &[(1_000, 2_000)]);
    let sys = file(d.path(), "sys.wav", 30_000, &[(5_000, 3_000), (24_000, 3_000)]);
    let sess = d.path().join("far");
    let Command::Start(a) = start(&sess, Some(mic), Some(sys), 0.0, Path::new("")) else { unreachable!() };
    let mut h = Harness::new();
    h.send(&Command::Start(StartArgs { far: true, ..a }));
    let Event::Recorded { duration_ms } = h.until(30, |e| matches!(e, Event::Recorded { .. } | Event::Failed { .. })) else { panic!("{:?}", h.seen) };
    assert_eq!(duration_ms, 30_000);
    assert!(!h.seen.iter().any(|e| matches!(e, Event::Ready { .. } | Event::Final(_) | Event::Finished { .. })));

    let bit = |lane, start_ms, end_ms, who| crate::far::Bit { lane, start_ms, end_ms, who, text: format!("d{who}") };
    let far = |until_ms, bits| journal::Journal::open(&sess).unwrap().add(&Rec::Far { until_ms, bits }, true).unwrap();
    let again = Command::Recover(RecoverArgs { dir: sess.clone(), model: "".into(), model_name: "far".into(), gpu: false, language: None, speakers: None });
    // Half of it heard, then the rest here.
    far(20_000, vec![bit(Lane::Mic, 1_000, 3_000, 1), bit(Lane::System, 5_000, 8_000, 2)]);
    h.send(&again);
    let Event::Finished { lines, audio, .. } = h.until(30, |e| matches!(e, Event::Finished { .. })) else { unreachable!() };
    assert_eq!(lines.iter().map(|l| (l.lane, l.start_ms / 1000, l.speaker.is_some())).collect::<Vec<_>>(), [(Lane::Mic, 1, false), (Lane::System, 5, true), (Lane::System, 23, false)]);
    assert!(audio.is_some() && h.seen.iter().any(|e| matches!(e, Event::Ready { .. })));
    h.close();

    // All of it heard: the model is not even loaded.
    let text = std::fs::read_to_string(sess.join(journal::JOURNAL)).unwrap();
    std::fs::write(sess.join(journal::JOURNAL), text.lines().filter(|l| !l.contains(r#""t":"text""#) && !l.contains(r#""t":"finished""#)).map(|l| format!("{l}\n")).collect::<String>()).unwrap();
    far(30_000, vec![bit(Lane::System, 24_000, 27_000, 2)]);
    let mut h = Harness::new();
    h.send(&again);
    let Event::Finished { lines, .. } = h.until(30, |e| matches!(e, Event::Finished { .. })) else { unreachable!() };
    assert_eq!(lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["d1", "d2", "d2"]);
    assert!(!h.seen.iter().any(|e| matches!(e, Event::Ready { .. })));
    h.close();
}

/// The worker died while recording; a new one resumes the same folder: numbering, time and lines go on.
#[test]
fn a_resumed_session_continues_the_folder() {
    let d = tempfile::tempdir().unwrap();
    let model = fake_model(d.path());
    let sess = d.path().join("r");
    let first = file(d.path(), "a.wav", 10_000, &[(2_000, 2_000)]);
    let second = file(d.path(), "b.wav", 6_000, &[(1_000, 2_000)]);
    // first run, as a crash leaves it: segment and text journalled, no stop (emulated by a direct
    // session run whose journal is then cut before "stopped")
    {
        let mut h = Harness::new();
        h.send(&start(&sess, Some(first), None, 0.0, &model));
        h.until(20, |e| matches!(e, Event::Finished { .. }));
        h.close();
        let j = std::fs::read_to_string(sess.join(journal::JOURNAL)).unwrap();
        let cut: Vec<&str> = j.lines().filter(|l| !l.contains(r#""t":"stopped""#) && !l.contains(r#""t":"finished""#)).collect();
        std::fs::write(sess.join(journal::JOURNAL), cut.join("\n") + "\n").unwrap();
        std::fs::remove_file(sess.join(journal::FINAL_AUDIO)).unwrap();
    }
    let mut h = Harness::new();
    let Command::Start(mut a) = start(&sess, Some(second), None, 0.0, &model) else { unreachable!() };
    a.resume = true;
    h.send(&Command::Start(a));
    assert!(matches!(h.until(5, |e| matches!(e, Event::Started { .. })), Event::Started { resumed_ms: 10_000, .. }));
    let Event::Finished { lines, duration_ms, .. } = h.until(20, |e| matches!(e, Event::Finished { .. })) else { unreachable!() };
    assert_eq!(duration_ms, 16_000);
    assert_eq!(lines.iter().map(|l| l.start_ms / 1000).collect::<Vec<_>>(), vec![1, 10], "{lines:?}");
    let st = journal::read(&sess).unwrap();
    assert_eq!(st.segs.iter().map(|s| s.0).collect::<Vec<_>>(), vec![1, 2]);
    h.close();
}

#[test]
fn echo_of_the_others_in_the_microphone_is_dropped() {
    let l = |lane, s, e, t: &str| Line { lane, start_ms: s, end_ms: e, text: t.into(), speaker: None };
    let out = session::dedupe_echo(vec![
        l(Lane::Mic, 1_000, 3_000, "Hola, ¿me oís bien?"),
        l(Lane::System, 1_100, 3_100, "hola me oís bien"),
        l(Lane::Mic, 4_000, 6_000, "Sí, perfecto."),
        l(Lane::System, 4_200, 5_000, "Otra cosa distinta"),
    ]);
    assert_eq!(out.iter().map(|l| (l.lane, l.start_ms)).collect::<Vec<_>>(), vec![(Lane::System, 1_100), (Lane::Mic, 4_000), (Lane::System, 4_200)]);
}


/// Two voices on the system track (told apart by loudness in tests): the first line holds both and is cut
/// where they change, each piece transcribed again; names follow first appearance; the microphone stays
/// «Tú». Without models the same recording keeps "Otros".
#[test]
fn speakers_are_named_and_a_line_with_two_voices_is_cut() {
    let d = tempfile::tempdir().unwrap();
    let model = fake_model(d.path());
    let mut s = silence(16_000);
    for (at, len, amp) in [(1_000usize, 2_000usize, 0.3f32), (3_000, 2_000, 0.08), (8_000, 2_000, 0.08), (12_000, 2_000, 0.3)] {
        let t = tone(len, amp);
        s[at * 16..at * 16 + t.len()].copy_from_slice(&t);
    }
    let sys = d.path().join("sys.wav");
    crate::wav::write_atomic(&sys, 1, 16_000, &s).unwrap();
    let mic = file(d.path(), "mic.wav", 16_000, &[(6_000, 1_000)]);
    let seg = d.path().join("seg.onnx");
    std::fs::write(&seg, b"x").unwrap();
    let models = crate::proto::SpeakerModels { segmentation: seg.clone(), embedding: seg, community1: None };
    let mut h = Harness::new();
    let Command::Start(mut a) = start(&d.path().join("s"), Some(mic.clone()), Some(sys.clone()), 0.0, &model) else { unreachable!() };
    a.speakers = Some(models.clone());
    // the calendar's hint, in the recording's meta (protocol 6; a later `meta` command works the same)
    a.meta[crate::proto::META_EXPECTED_SPEAKERS] = 2.into();
    h.send(&Command::Start(a));
    let Event::Finished { lines, .. } = h.until(30, |e| matches!(e, Event::Finished { .. } | Event::Failed { .. })) else { panic!("{:?}", h.seen) };
    // the log says how the voices were grouped, in numbers only
    let log: Vec<&String> = h.seen.iter().filter_map(|e| if let Event::Log { message } = e { Some(message) } else { None }).collect();
    assert!(log.iter().any(|m| m.starts_with("speakers: engine campp · blocks 1 · groups 2 → speakers 2 (expected 2)")), "{log:?}");
    // «Voces conocidas»: one print per «Hablante N», right before `finished` (protocol 7)
    let at = h.seen.iter().position(|e| matches!(e, Event::Voices { .. })).expect("voices");
    assert!(matches!(h.seen[at + 1], Event::Finished { .. }), "{:?}", h.seen);
    let Event::Voices { voices } = &h.seen[at] else { unreachable!() };
    let names: Vec<&str> = voices.iter().map(|v| v.speaker.as_str()).collect();
    assert_eq!(names, vec!["Hablante 1", "Hablante 2"]);
    for v in voices {
        assert_eq!(v.model, crate::speakers::MODEL_CAMPP);
        assert!((v.vector.iter().map(|x| x * x).sum::<f32>() - 1.0).abs() < 1e-4, "L2-normalised: {v:?}");
        assert!(v.speech_ms > 1_000, "{v:?}");
        let (a, b) = v.sample.expect("a clean stretch");
        assert!((2_000..=5_000).contains(&(b - a)), "{v:?}");
    }
    assert_ne!(voices[0].vector, voices[1].vector);
    let got: Vec<(i64, &str)> = lines.iter().map(|l| (l.start_ms / 100, l.who())).collect();
    assert_eq!(got.iter().map(|g| g.1).collect::<Vec<_>>(), vec!["Hablante 1", "Hablante 2", "Tú", "Hablante 2", "Hablante 1"], "{lines:?}");
    // the cut falls where the voice changes, and each piece has its own (re-transcribed) text
    assert!((29..=30).contains(&lines[1].start_ms.div_euclid(100)), "{lines:?}");
    assert_eq!(lines[0].end_ms, lines[1].start_ms);
    assert!(lines[0].text.ends_with(" ms") && lines[1].text.ends_with(" ms"), "{lines:?}");
    assert!(h.seen.iter().any(|e| matches!(e, Event::Progress { step: crate::proto::Step::Speakers, total: 100, .. })));
    let st = journal::read(&d.path().join("s")).unwrap();
    assert!(st.speakers_tried, "the journal records the attempt, so a crash in it is not repeated by recovery");
    h.close();
    // the preferred whole engine (as community-1): same names and cut, its own prints
    for (folder, want, logged) in [("c1", crate::speakers::testing::MODEL_TEST, "speakers: engine test-whole · blocks 1 · groups 2 → speakers 2 (expected 2)"), ("broken", crate::speakers::MODEL_CAMPP, "speakers: test-whole failed (broken on purpose); using campp")] {
        let mut h = Harness::new();
        let Command::Start(mut a) = start(&d.path().join(folder), Some(mic.clone()), Some(sys.clone()), 0.0, &model) else { unreachable!() };
        a.speakers = Some(crate::proto::SpeakerModels { community1: Some(d.path().join(folder)), ..models.clone() });
        a.meta[crate::proto::META_EXPECTED_SPEAKERS] = 2.into();
        h.send(&Command::Start(a));
        let Event::Finished { lines, .. } = h.until(30, |e| matches!(e, Event::Finished { .. } | Event::Failed { .. })) else { panic!("{:?}", h.seen) };
        let log: Vec<&String> = h.seen.iter().filter_map(|e| if let Event::Log { message } = e { Some(message) } else { None }).collect();
        assert!(log.iter().any(|m| m.starts_with(logged)), "{log:?}");
        assert_eq!(lines.iter().map(|l| l.who()).collect::<Vec<_>>(), vec!["Hablante 1", "Hablante 2", "Tú", "Hablante 2", "Hablante 1"], "{lines:?}");
        let Some(Event::Voices { voices }) = h.seen.iter().find(|e| matches!(e, Event::Voices { .. })) else { panic!("{:?}", h.seen) };
        assert_eq!(voices.len(), 2);
        assert!(voices.iter().all(|v| v.model == want && (v.vector.iter().map(|x| x * x).sum::<f32>() - 1.0).abs() < 1e-4), "{voices:?}");
        h.close();
    }
    // no models on disk: exactly as before
    let mut h = Harness::new();
    let Command::Start(mut a) = start(&d.path().join("t"), Some(mic), Some(sys), 0.0, &model) else { unreachable!() };
    a.speakers = Some(crate::proto::SpeakerModels { segmentation: d.path().join("none.onnx"), embedding: d.path().join("none.onnx"), community1: None });
    h.send(&Command::Start(a));
    let Event::Finished { lines, .. } = h.until(30, |e| matches!(e, Event::Finished { .. })) else { unreachable!() };
    assert_eq!(lines.iter().filter(|l| l.lane == Lane::System).count(), 3, "{lines:?}");
    assert!(lines.iter().all(|l| l.speaker.is_none()));
    h.close();
}
/// «Transcribir otra vez»: a meeting's kept audio alone gives lines with their speakers, and the same audio.
#[test]
fn kept_audio_is_transcribed_again() {
    let root = tempfile::tempdir().unwrap();
    let model = fake_model(root.path());
    let kept = file(root.path(), "kept.wav", 12_000, &[(1_000, 2_000), (7_000, 2_000)]);
    let dir = root.path().join("again-1");
    assert_eq!(journal::stage(&dir, std::fs::File::open(&kept).unwrap(), None, serde_json::Value::Null).unwrap(), 12_000);
    let mut h = Harness::new();
    let speakers = Some(crate::proto::SpeakerModels { segmentation: model.clone(), embedding: model.clone(), community1: None });
    h.send(&Command::Recover(RecoverArgs { dir, model, model_name: "echo".into(), gpu: false, language: None, speakers }));
    let Event::Finished { lines, audio, duration_ms, .. } = h.until(30, |e| matches!(e, Event::Finished { .. } | Event::Failed { .. })) else { panic!("failed: {:?}", h.seen) };
    assert_eq!((lines.len(), duration_ms), (2, 12_000));
    assert!(lines.iter().all(|l| l.lane == Lane::System && l.speaker.is_some()), "{lines:?}");
    assert_eq!(std::fs::read(audio.unwrap()).unwrap(), std::fs::read(kept).unwrap(), "the same file: the notebook keeps one");
    h.close();
}
