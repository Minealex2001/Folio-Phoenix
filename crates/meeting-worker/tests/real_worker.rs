//! The real worker binary with Whisper, driven with WAV files (never devices). Needs a model and the
//! synthetic two-track meeting made by Windows text-to-speech; skipped when they are not given:
//!
//!   FOLIO_TEST_MODEL = path to a ggml model (e.g. ggml-base-q8_0.bin)
//!   FOLIO_TEST_AUDIO = folder with mic.wav, sys.wav and ref.txt ("mic|start_ms|text" per line)
//!
//! Run: `cargo test --release --manifest-path crates/meeting-worker/Cargo.toml -- --nocapture --test-threads 1`
//! (through `./x.ps1`'s worker environment).

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use folio_meeting::proto::{Command as Cmd, Event, Lane, Line, RecoverArgs, Source, StartArgs};

fn inputs() -> Option<(PathBuf, PathBuf)> {
    let m = PathBuf::from(std::env::var_os("FOLIO_TEST_MODEL")?);
    let a = PathBuf::from(std::env::var_os("FOLIO_TEST_AUDIO")?);
    (m.is_file() && a.join("mic.wav").is_file()).then_some((m, a))
}

struct Worker {
    child: Child,
    stdin: ChildStdin,
    rx: Receiver<Event>,
    seen: Vec<Event>,
}

impl Worker {
    fn spawn() -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_folio-meeting-worker")).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
        let out = child.stdout.take().unwrap();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            for l in BufReader::new(out).lines() {
                let Ok(l) = l else { break };
                if let Ok(e) = serde_json::from_str::<Event>(&l) {
                    let _ = tx.send(e);
                }
            }
        });
        let stdin = child.stdin.take().unwrap();
        Self { child, stdin, rx, seen: Vec::new() }
    }

    fn send(&mut self, c: &Cmd) {
        let mut l = serde_json::to_string(c).unwrap();
        l.push('\n');
        self.stdin.write_all(l.as_bytes()).unwrap();
        self.stdin.flush().unwrap();
    }

    fn until(&mut self, secs: u64, f: impl Fn(&Event) -> bool) -> Event {
        let end = Instant::now() + Duration::from_secs(secs);
        loop {
            let e = self.rx.recv_timeout(end.saturating_duration_since(Instant::now())).unwrap_or_else(|_| panic!("timed out: {:?}", self.seen.iter().filter(|e| !matches!(e, Event::Level { .. })).collect::<Vec<_>>()));
            self.seen.push(e.clone());
            if f(&e) {
                return e;
            }
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn start(dir: &Path, audio: &Path, model: &Path, speed: f32, gpu: bool) -> Cmd {
    Cmd::Start(StartArgs {
        dir: dir.into(),
        resume: false,
        source: Source::Files { mic: Some(audio.join("mic.wav")), system: Some(audio.join("sys.wav")), speed },
        model: model.into(),
        model_name: model.file_stem().unwrap().to_string_lossy().into(),
        gpu,
        language: Some("es".into()),
        live: true,
        meta: serde_json::json!({"title": "TTS"}),
    })
}

fn words(t: &str) -> Vec<String> {
    t.split_whitespace().map(|w| w.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase()).filter(|w| !w.is_empty()).collect()
}

/// Word error rate (edit distance over words).
fn wer(reference: &str, hyp: &str) -> f64 {
    let (r, h) = (words(reference), words(hyp));
    let mut d: Vec<Vec<usize>> = (0..=r.len()).map(|i| (0..=h.len()).map(|j| if i == 0 { j } else if j == 0 { i } else { 0 }).collect()).collect();
    for i in 1..=r.len() {
        for j in 1..=h.len() {
            d[i][j] = (d[i - 1][j] + 1).min(d[i][j - 1] + 1).min(d[i - 1][j - 1] + usize::from(r[i - 1] != h[j - 1]));
        }
    }
    d[r.len()][h.len()] as f64 / r.len().max(1) as f64
}

fn reference(audio: &Path) -> Vec<(Lane, i64, String)> {
    std::fs::read_to_string(audio.join("ref.txt"))
        .unwrap()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let p: Vec<&str> = l.trim_start_matches('\u{feff}').splitn(3, '|').collect();
            (if p[0] == "mic" { Lane::Mic } else { Lane::System }, p[1].parse().unwrap(), p[2].to_string())
        })
        .collect()
}

fn check(lines: &[Line], refs: &[(Lane, i64, String)], label: &str) -> f64 {
    let hyp: String = lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join(" ");
    let r: String = refs.iter().map(|x| x.2.as_str()).collect::<Vec<_>>().join(" ");
    let w = wer(&r, &hyp);
    eprintln!("[{label}] WER {:.1} % over {} reference lines; {} lines out", w * 100.0, refs.len(), lines.len());
    // every reference line is attributed to its track and found within a second of where it was said
    for (lane, at, _) in refs {
        assert!(lines.iter().any(|l| l.lane == *lane && (l.start_ms - at).abs() <= 1_000), "[{label}] no {lane:?} line near {at} ms: {lines:?}");
    }
    w
}

#[test]
fn transcribes_the_two_track_meeting_on_the_processor_and_the_gpu() {
    let Some((model, audio)) = inputs() else {
        eprintln!("skipped: FOLIO_TEST_MODEL / FOLIO_TEST_AUDIO not set");
        return;
    };
    let refs = reference(&audio);
    let audio_ms = folio_meeting::wav::read(&audio.join("mic.wav")).unwrap().frames() as f64 / 16.0;
    for gpu in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let mut w = Worker::spawn();
        let t0 = Instant::now();
        w.send(&start(tmp.path(), &audio, &model, 0.0, gpu));
        let ready = w.until(60, |e| matches!(e, Event::Ready { .. }));
        let fin = w.until(300, |e| matches!(e, Event::Finished { .. } | Event::Failed { .. }));
        let took = t0.elapsed().as_secs_f64() * 1000.0;
        let Event::Finished { lines, duration_ms, audio: stored, .. } = fin else { panic!("{fin:?}") };
        let label = if gpu { "gpu" } else { "cpu" };
        eprintln!("[{label}] {ready:?}");
        eprintln!("[{label}] {:.0} ms of audio processed in {:.0} ms (x{:.1} real time)", audio_ms, took, audio_ms / took);
        assert!((duration_ms as f64 - audio_ms).abs() < 100.0);
        assert!(stored.is_some_and(|p| p.is_file()));
        let w_rate = check(&lines, &refs, label);
        assert!(w_rate < 0.25, "[{label}] WER too high: {w_rate}");
    }
}

#[test]
fn a_worker_killed_while_recording_leaves_a_journal_that_recovers_the_audio_and_lines() {
    let Some((model, audio)) = inputs() else {
        eprintln!("skipped: FOLIO_TEST_MODEL / FOLIO_TEST_AUDIO not set");
        return;
    };
    let refs = reference(&audio);
    let tmp = tempfile::tempdir().unwrap();
    let sess = tmp.path().join("s");
    let mut w = Worker::spawn();
    // twice real time: after ~8 s of wall clock, ~16 s of the meeting are in; the first 10 s are a segment
    w.send(&start(&sess, &audio, &model, 2.0, false));
    w.until(30, |e| matches!(e, Event::Started { .. }));
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(8) {
        let _ = w.rx.recv_timeout(Duration::from_millis(100)).map(|e| w.seen.push(e));
    }
    let live_before: Vec<Line> = w.seen.iter().filter_map(|e| if let Event::Final(l) = e { Some(l.clone()) } else { None }).collect();
    w.child.kill().unwrap(); // no goodbye: like a crash in whisper.cpp or a driver
    w.child.wait().unwrap();
    let st = folio_meeting::journal::read(&sess).unwrap();
    assert!(st.stopped.is_none() && st.finished.is_none());
    assert_eq!(st.segs.len(), 1, "one 10 s segment was on disk");

    let mut w2 = Worker::spawn();
    w2.send(&Cmd::Recover(RecoverArgs { dir: sess.clone(), model: model.clone(), model_name: String::new(), gpu: false, language: Some("es".into()) }));
    let fin = w2.until(120, |e| matches!(e, Event::Finished { .. } | Event::Failed { .. }));
    let Event::Finished { lines, duration_ms, audio: stored, .. } = fin else { panic!("{fin:?}") };
    eprintln!("[recover] {} lines before the kill, {} after recovery, {duration_ms} ms kept", live_before.len(), lines.len());
    assert_eq!(duration_ms, 10_000);
    assert_eq!(folio_meeting::wav::read(&stored.unwrap()).unwrap().frames(), 160_000);
    // what was said in the kept 10 s is there, on the right track; lines already sent are not lost
    let kept: Vec<_> = refs.iter().filter(|r| r.1 < 9_000).cloned().collect();
    assert!(!kept.is_empty());
    check(&lines, &kept, "recover");
    for l in live_before.iter().filter(|l| l.end_ms <= 10_000) {
        assert!(lines.contains(l), "line from before the crash lost: {l:?}");
    }
}
