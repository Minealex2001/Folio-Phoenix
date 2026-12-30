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
        live_model: None,
        meta: serde_json::json!({"title": "TTS"}),
        speakers: None,
        far: false,
        after_wake: false,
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
    w2.send(&Cmd::Recover(RecoverArgs { dir: sess.clone(), model: model.clone(), model_name: String::new(), gpu: false, language: Some("es".into()), speakers: None }));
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

// ---- speaker separation on synthetic calls ----------------------------------------------------------
//
//   FOLIO_TEST_MODEL     a ggml model
//   FOLIO_TEST_DIAR_POOL clips per voice: <pool>/<voice>/NNN.wav (000-029 sentences, 030.. one-word interjections)
//   FOLIO_TEST_SPEAKERS  folder with pyannote-segmentation-3-0.onnx and 3dspeaker_speech_campplus_sv_en_voxceleb_16k.onnx
//   FOLIO_TEST_DIAR_CASES voices:seconds,...  (default "2:180,4:180")

/// xorshift64*: deterministic conversations without a dependency.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545F4914F6CDD1D) >> 11) as f64 / (1u64 << 53) as f64
    }
    fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.next()
    }
    fn pick(&mut self, n: usize) -> usize {
        (self.next() * n as f64) as usize % n
    }
}

const LONG: usize = 30;

/// A call of `secs` between `voices`: turns of 1.5–30 s, 15 % one-word interjections (half inside the
/// other's turn), 15 % overlaps of 0.3–1.5 s, pauses of 0.2–1 s (as in the study). Writes `<out>` and
/// returns the turns (start ms, end ms, voice).
fn mix(pool: &Path, voices: &[&str], secs: f64, seed: u64, out: &Path) -> Vec<(i64, i64, usize)> {
    const RATE: usize = 16_000;
    let clips: Vec<Vec<Vec<f32>>> = voices
        .iter()
        .map(|v| {
            let mut f: Vec<_> = std::fs::read_dir(pool.join(v)).unwrap().map(|e| e.unwrap().path()).collect();
            f.sort();
            f.iter()
                .map(|p| {
                    let mut x = folio_meeting::wav::read(p).unwrap().mono_at(RATE as u32);
                    let s = x.iter().position(|v| v.abs() > 0.01).unwrap_or(0);
                    let e = x.iter().rposition(|v| v.abs() > 0.01).map_or(x.len(), |i| i + 1);
                    x = x[s..e].to_vec();
                    let rms = (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt().max(1e-6);
                    x.iter_mut().for_each(|v| *v *= 0.08 / rms);
                    x
                })
                .collect()
        })
        .collect();
    let mut r = Rng(seed.wrapping_mul(2654435761).max(1));
    let total = (secs * RATE as f64) as usize;
    let mut buf = vec![0f32; total + 60 * RATE];
    let mut turns: Vec<(usize, usize, usize)> = Vec::new();
    let (mut t, mut prev, mut prev_turn) = (RATE / 2, usize::MAX, (0usize, 0usize));
    let gain: Vec<f32> = voices.iter().map(|_| 10f32.powf(r.range(-4.0, 4.0) as f32 / 20.0)).collect();
    while t < total {
        let mut spk = r.pick(voices.len());
        while voices.len() > 1 && spk == prev {
            spk = r.pick(voices.len());
        }
        let c = &clips[spk];
        let kind = r.next();
        let mut audio = Vec::new();
        if kind < 0.15 {
            audio.extend_from_slice(&c[LONG + r.pick(c.len() - LONG)]);
        } else {
            let target = (1.5f64.ln() + r.next() * (30f64.ln() - 1.5f64.ln())).exp();
            while (audio.len() as f64) < target * RATE as f64 {
                if !audio.is_empty() {
                    audio.extend(std::iter::repeat_n(0.0, (r.range(0.15, 0.35) * RATE as f64) as usize));
                }
                audio.extend_from_slice(&c[r.pick(LONG)]);
            }
        }
        let start = if prev != usize::MAX && kind < 0.15 && r.next() < 0.5 {
            let (ps, pe) = prev_turn;
            ps + (pe - ps) / 3
        } else if prev != usize::MAX && r.next() < 0.15 {
            let (ps, pe) = prev_turn;
            pe.saturating_sub(((r.range(0.3, 1.5) * RATE as f64) as usize).min((pe - ps) / 2))
        } else {
            t + (r.range(0.2, 1.0) * RATE as f64) as usize
        };
        let end = start + audio.len();
        if end >= buf.len() {
            break;
        }
        for (i, v) in audio.iter().enumerate() {
            buf[start + i] += v * gain[spk];
        }
        turns.push((start, end, spk));
        t = t.max(end);
        if !(kind < 0.15 && start < prev_turn.1) {
            prev = spk;
            prev_turn = (start, end);
        }
    }
    buf.truncate(t + RATE / 2);
    for v in buf.iter_mut() {
        *v += (r.next() as f32 - 0.5) * 0.006;
    }
    let pcm: Vec<i16> = buf.iter().map(|v| (v.clamp(-1.0, 1.0) * 32767.0) as i16).collect();
    folio_meeting::wav::write_atomic(out, 1, RATE as u32, &pcm).unwrap();
    turns.sort();
    turns.iter().map(|&(s, e, k)| ((s / 16) as i64, (e / 16) as i64, k)).collect()
}

/// Share of the reference speech (10 ms frames covered by some line) whose line says the right speaker,
/// with each label mapped one-to-one to the voice it covers most.
fn labelled_share(lines: &[(i64, i64, String)], refs: &[(i64, i64, usize)], nref: usize) -> f64 {
    let end = refs.iter().map(|r| r.1).max().unwrap_or(0) / 10 + 1;
    let mut truth = vec![0u32; end as usize];
    for &(s, e, k) in refs {
        for f in s / 10..(e / 10).min(end) {
            truth[f as usize] |= 1 << k;
        }
    }
    let names: Vec<&str> = {
        let mut n: Vec<&str> = lines.iter().map(|l| l.2.as_str()).collect();
        n.sort();
        n.dedup();
        n
    };
    let mut co = vec![vec![0u64; nref]; names.len()];
    let mut frames: Vec<(usize, u32)> = Vec::new();
    for (s, e, who) in lines {
        let li = names.iter().position(|n| n == who).unwrap();
        for f in (s / 10).max(0)..(e / 10).min(end) {
            let tr = truth[f as usize];
            if tr != 0 {
                frames.push((li, tr));
                for (k, c) in co[li].iter_mut().enumerate() {
                    *c += (tr >> k & 1) as u64;
                }
            }
        }
    }
    // greedy one-to-one mapping by co-occurrence
    let mut pairs: Vec<(u64, usize, usize)> = co.iter().enumerate().flat_map(|(l, row)| row.iter().enumerate().map(move |(k, &c)| (c, l, k))).collect();
    pairs.sort_by(|a, b| b.0.cmp(&a.0));
    let (mut map, mut used) = (vec![None; names.len()], vec![false; nref]);
    for (_, l, k) in pairs {
        if map[l].is_none() && !used[k] {
            map[l] = Some(k);
            used[k] = true;
        }
    }
    let good = frames.iter().filter(|(l, tr)| map[*l].is_some_and(|k| tr >> k & 1 == 1)).count();
    good as f64 / frames.len().max(1) as f64
}

#[cfg(windows)]
fn peak_mb(child: &Child) -> f64 {
    use std::os::windows::io::AsRawHandle;
    #[repr(C)]
    #[derive(Default)]
    struct Mem {
        cb: u32,
        faults: u32,
        peak_ws: usize,
        rest: [usize; 7],
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn K32GetProcessMemoryInfo(p: *mut std::ffi::c_void, c: *mut Mem, cb: u32) -> i32;
    }
    let mut m = Mem { cb: std::mem::size_of::<Mem>() as u32, ..Default::default() };
    // SAFETY: the child's handle is alive; `m` is a PROCESS_MEMORY_COUNTERS of the right size.
    unsafe { K32GetProcessMemoryInfo(child.as_raw_handle(), &mut m, m.cb) };
    m.peak_ws as f64 / 1_048_576.0
}

/// Elsewhere: the child's peak resident set where /proc has it (Linux), else 0.
#[cfg(not(windows))]
fn peak_mb(child: &Child) -> f64 {
    let kb = std::fs::read_to_string(format!("/proc/{}/status", child.id())).ok().and_then(|s| s.lines().find(|l| l.starts_with("VmHWM:")).and_then(|l| l.split_whitespace().nth(1)?.parse::<f64>().ok()));
    kb.unwrap_or(0.0) / 1024.0
}

#[test]
fn speakers_on_synthetic_calls() {
    let (Some(model), Some(pool), Some(spk)) = (std::env::var_os("FOLIO_TEST_MODEL"), std::env::var_os("FOLIO_TEST_DIAR_POOL"), std::env::var_os("FOLIO_TEST_SPEAKERS")) else {
        eprintln!("skipped: FOLIO_TEST_MODEL / FOLIO_TEST_DIAR_POOL / FOLIO_TEST_SPEAKERS not set");
        return;
    };
    let (model, pool, spk) = (PathBuf::from(model), PathBuf::from(pool), PathBuf::from(spk));
    // `FOLIO_TEST_C1=<folder>`: pyannote community-1 first (sherpa stays the fallback)
    let speakers = folio_meeting::proto::SpeakerModels { segmentation: spk.join("pyannote-segmentation-3-0.onnx"), embedding: spk.join("3dspeaker_speech_campplus_sv_en_voxceleb_16k.onnx"), community1: std::env::var_os("FOLIO_TEST_C1").map(PathBuf::from) };
    let all = ["pablo", "helena", "zira", "laura"];
    // real call audio (no reference): only counts, never the text
    if let Some(real) = std::env::var_os("FOLIO_TEST_DIAR_REAL") {
        let tmp = tempfile::tempdir().unwrap();
        let mut w = Worker::spawn();
        w.send(&Cmd::Start(StartArgs { dir: tmp.path().join("s"), resume: false, source: Source::Files { mic: None, system: Some(PathBuf::from(real)), speed: 0.0 }, model: model.clone(), model_name: "base".into(), gpu: true, language: None, live: false, live_model: None, meta: serde_json::json!({}), speakers: Some(speakers.clone()), far: false, after_wake: false }));
        let fin = w.until(3_600, |e| matches!(e, Event::Finished { .. } | Event::Failed { .. }));
        let peak = peak_mb(&w.child);
        let Event::Finished { lines, .. } = fin else { panic!("{fin:?}") };
        let before = w.seen.iter().filter(|e| matches!(e, Event::Final(_))).count();
        let mut per: Vec<(String, i64)> = Vec::new();
        for l in &lines {
            match per.iter_mut().find(|p| p.0 == l.who()) {
                Some(p) => p.1 += l.end_ms - l.start_ms,
                None => per.push((l.who().to_string(), l.end_ms - l.start_ms)),
            }
        }
        let log: Vec<String> = w.seen.iter().filter_map(|e| if let Event::Log { message } = e { Some(message.clone()) } else { None }).collect();
        // «Voces conocidas»: one print per named speaker, just before `finished`
        let voices: Vec<(String, String, usize, i64, Option<(i64, i64)>)> = w.seen.iter().find_map(|e| if let Event::Voices { voices } = e { Some(voices.iter().map(|v| (v.speaker.clone(), v.model.clone(), v.vector.len(), v.speech_ms / 1000, v.sample)).collect()) } else { None }).unwrap_or_default();
        eprintln!("[real] voces {voices:?}");
        eprintln!("[real] líneas {before} -> {}; segundos por hablante {:?}; {log:?}; pico {peak:.0} MB", lines.len(), per.iter().map(|p| (p.0.clone(), p.1 / 1000)).collect::<Vec<_>>());
        return;
    }
    let cases = std::env::var("FOLIO_TEST_DIAR_CASES").unwrap_or_else(|_| "2:180,4:180".into());
    for case in cases.split(',') {
        let (n, secs) = case.split_once(':').unwrap();
        let (n, secs): (usize, f64) = (n.parse().unwrap(), secs.parse().unwrap());
        let tmp = tempfile::tempdir().unwrap();
        let call = tmp.path().join("call.wav");
        let refs = mix(&pool, &all[..n], secs, 7 + n as u64, &call);
        let mut w = Worker::spawn();
        w.send(&Cmd::Start(StartArgs {
            dir: tmp.path().join("s"),
            resume: false,
            source: Source::Files { mic: None, system: Some(call), speed: 0.0 },
            model: model.clone(),
            model_name: "base".into(),
            gpu: true,
            language: Some("es".into()),
            live: false,
            live_model: None,
            meta: serde_json::json!({}),
            speakers: Some(speakers.clone()),
            far: false,
            after_wake: false,
        }));
        let fin = w.until(3_600, |e| matches!(e, Event::Finished { .. } | Event::Failed { .. }));
        let peak = peak_mb(&w.child);
        let Event::Finished { lines, .. } = fin else { panic!("{fin:?}") };
        let before: Vec<Line> = w.seen.iter().filter_map(|e| if let Event::Final(l) = e { Some(l.clone()) } else { None }).collect();
        let log: Vec<String> = w.seen.iter().filter_map(|e| if let Event::Log { message } = e { Some(message.clone()) } else { None }).collect();
        let t_speakers = w.seen.iter().position(|e| matches!(e, Event::Progress { step: folio_meeting::proto::Step::Speakers, done: 0, total: 100 }));
        let after: Vec<(i64, i64, String)> = lines.iter().map(|l| (l.start_ms, l.end_ms, l.who().to_string())).collect();
        // one label per original line: the label that covers most of it after separation
        let one_per_line: Vec<(i64, i64, String)> = before
            .iter()
            .map(|b| {
                let best = lines.iter().max_by_key(|l| (l.end_ms.min(b.end_ms) - l.start_ms.max(b.start_ms)).max(0)).map(|l| l.who().to_string()).unwrap_or_default();
                (b.start_ms, b.end_ms, best)
            })
            .collect();
        let found = {
            let mut s: Vec<&str> = lines.iter().map(|l| l.who()).collect();
            s.sort();
            s.dedup();
            s.len()
        };
        let speech_s = refs.iter().map(|r| r.1 - r.0).sum::<i64>() as f64 / 1000.0;
        eprintln!(
            "[{n} voces, {secs} s] hallados {found}; líneas {} -> {} (partidas {}); bien etiquetado: una por línea {:.1} %, tras partir {:.1} %; {:?}; pico de memoria del worker {peak:.0} MB; habla {speech_s:.0} s; evento de inicio de hablantes #{t_speakers:?}",
            before.len(),
            lines.len(),
            lines.len().saturating_sub(before.len()),
            100.0 * labelled_share(&one_per_line, &refs, n),
            100.0 * labelled_share(&after, &refs, n),
            log
        );
        assert_eq!(found, n, "{after:?}");
        assert!(labelled_share(&after, &refs, n) > 0.85);
    }
}
