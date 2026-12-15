//! Speaker separation bench (docs/INVESTIGACION_DIARIZACION.md, «Banco de pruebas»). Not part of the app.
//! Synthetic calls with known speakers, scored through Folio's own `speakers::diarize` (blocks, merging,
//! the attendee hint) with the same sherpa-onnx models as the worker. Synthetic voices only
//! (`diar_voices.py`): never a recording of a person.
//!
//!   mix <pool> <spec> <minutes> <seed> <out_prefix> [shift=<voice>] [opus=<kbps>]
//!       spec: `voice[:share],...`; a share (e.g. 0.04) makes that voice a quiet participant with about
//!       that part of the speech. `shift=<voice>[:<factor>]` plays that voice from 40 % of the call on
//!       pitched and paced up by the factor (1.07 if not given), with another microphone and 5 dB quieter
//!       (still the same person). `opus=` passes the mix through Opus
//!       VoIP at that bitrate (needs `ffmpeg` on the PATH).
//!   run <wav> <ref.txt> <segmentation.onnx> <embedding.onnx> <threads> <cache_dir> [expected|-]
//!       prints one JSON line: DER, speakers found and true, splits and merges, time.
//!
//! Pool layout: `<pool>/<voice>/sNNN.wav` (sentences) and `iNNN.wav` (one-word interjections).
//! Ground truth (`<prefix>.ref.txt`): one turn per line, `start_s end_s voice`.
//! The cache keeps sherpa's turns and embeddings per audio slice, so a clustering change re-runs in
//! seconds. Knobs: `FOLIO_DIAR_THRESHOLD` (sherpa's clustering), `DIAR_BLOCK_MIN` (block length),
//! `DIAR_TUNE` (`name=value,...` for `speakers::Tuning`).

use std::collections::hash_map::DefaultHasher;
use std::hash::Hasher;
use std::path::{Path, PathBuf};
use std::time::Instant;

use folio_meeting::speakers::{self, Diarizer};
use folio_meeting::wav;
use sherpa_onnx::*;

const RATE: usize = 16_000;
const FPS: f64 = 100.0;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let opt = |k: &str| a.iter().find_map(|x| x.strip_prefix(&format!("{k}=")).map(str::to_string));
    match a.first().map(String::as_str) {
        Some("mix") => mix(&a[1], &a[2], a[3].parse().unwrap(), a[4].parse().unwrap(), &a[5], opt("shift"), opt("opus").map(|v| v.parse().unwrap())),
        Some("run") => run(&a[1], &a[2], &a[3], &a[4], a[5].parse().unwrap(), &a[6], a.get(7).and_then(|v| v.parse().ok())),
        _ => eprintln!("see the header of examples/diarbench.rs"),
    }
}

/// xorshift64*: deterministic, no dependency.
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

// ---------------------------------------------------------------- a participant's line

/// RBJ biquad.
#[derive(Clone)]
struct Biquad {
    b: [f32; 3],
    a: [f32; 2],
    z: [f32; 2],
}
impl Biquad {
    fn new(high: bool, f0: f64) -> Self {
        let w = 2.0 * std::f64::consts::PI * f0 / RATE as f64;
        let (c, s) = (w.cos(), w.sin());
        let al = s / (2.0 * std::f64::consts::FRAC_1_SQRT_2);
        let a0 = 1.0 + al;
        let (b0, b1) = if high { ((1.0 + c) / 2.0, -(1.0 + c)) } else { ((1.0 - c) / 2.0, 1.0 - c) };
        Biquad { b: [(b0 / a0) as f32, (b1 / a0) as f32, (b0 / a0) as f32], a: [(-2.0 * c / a0) as f32, ((1.0 - al) / a0) as f32], z: [0.0; 2] }
    }
    fn run(&mut self, x: f32) -> f32 {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

/// A small room: Schroeder reverb (4 combs, 2 all-passes), `rt` seconds, `wet` share.
fn room(x: &[f32], rt: f64, wet: f32) -> Vec<f32> {
    let combs = [1557usize, 1617, 1491, 1422].map(|d| d * RATE / 44_100);
    let mut out = vec![0f32; x.len()];
    for d in combs {
        let g = 10f64.powf(-3.0 * d as f64 / (rt * RATE as f64)) as f32;
        let mut buf = vec![0f32; d];
        for (i, v) in x.iter().enumerate() {
            let y = buf[i % d];
            buf[i % d] = v + y * g;
            out[i] += y / 4.0;
        }
    }
    for d in [225usize, 556].map(|d| d * RATE / 44_100) {
        let mut buf = vec![0f32; d];
        for (i, v) in out.iter_mut().enumerate() {
            let y = -0.5 * *v + buf[i % d];
            buf[i % d] = *v + 0.5 * y;
            *v = y;
        }
    }
    x.iter().zip(&out).map(|(d, w)| d * (1.0 - wet) + w * wet * 2.0).collect()
}

/// One participant's microphone and line: band limits, room, level.
struct Channel {
    hp: f64,
    lp: f64,
    rt: f64,
    wet: f32,
    gain: f32,
}
impl Channel {
    fn random(r: &mut Rng) -> Self {
        Channel { hp: r.range(80.0, 250.0), lp: r.range(3_400.0, 7_500.0), rt: r.range(0.15, 0.45), wet: r.range(0.1, 0.3) as f32, gain: 10f32.powf(r.range(-4.0, 4.0) as f32 / 20.0) }
    }
    fn apply(&self, x: &[f32]) -> Vec<f32> {
        let (mut h, mut l, mut l2) = (Biquad::new(true, self.hp), Biquad::new(false, self.lp), Biquad::new(false, self.lp));
        let y: Vec<f32> = x.iter().map(|&v| l2.run(l.run(h.run(v)))).collect();
        room(&y, self.rt, self.wet).into_iter().map(|v| v * self.gain).collect()
    }
}

fn load_clip(p: &Path) -> Vec<f32> {
    let mut x = wav::read(p).unwrap().mono_at(RATE as u32);
    let thr = 0.01;
    let s = x.iter().position(|v| v.abs() > thr).unwrap_or(0);
    let e = x.iter().rposition(|v| v.abs() > thr).map_or(x.len(), |i| i + 1);
    x = x[s..e].to_vec();
    let rms = (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt().max(1e-6);
    x.iter_mut().for_each(|v| *v *= 0.08 / rms);
    x
}

/// Played `f` times faster: pitch and pace up by `f`.
fn shift(x: &[f32], f: f64) -> Vec<f32> {
    let n = (x.len() as f64 / f) as usize;
    (0..n)
        .map(|i| {
            let p = i as f64 * f;
            let (j, t) = (p as usize, (p - p.floor()) as f32);
            x[j] * (1.0 - t) + x.get(j + 1).copied().unwrap_or(0.0) * t
        })
        .collect()
}

struct Voice {
    name: String,
    share: Option<f64>,
    long: Vec<Vec<f32>>,
    short: Vec<Vec<f32>>,
    /// The `shift=` voice from 40 % of the call on.
    alt: Option<(Vec<Vec<f32>>, Vec<Vec<f32>>)>,
}

fn mix(pool: &str, spec: &str, minutes: f64, seed: u64, out: &str, shifted: Option<String>, opus: Option<u32>) {
    let mut r = Rng(seed.wrapping_mul(2654435761).max(1));
    let voices: Vec<Voice> = spec
        .split(',')
        .map(|v| {
            let (name, share) = v.split_once(':').map_or((v, None), |(n, s)| (n, Some(s.parse::<f64>().unwrap())));
            let mut f: Vec<PathBuf> = std::fs::read_dir(format!("{pool}/{name}")).unwrap().map(|e| e.unwrap().path()).collect();
            f.sort();
            let raw = |k: char| f.iter().filter(|p| p.file_name().unwrap().to_string_lossy().starts_with(k)).map(|p| load_clip(p)).collect::<Vec<_>>();
            let (l, s) = (raw('s'), raw('i'));
            let ch = Channel::random(&mut r);
            // `shift=voice[:factor]` (pitch and pace factor, 1.07 by default)
            let (sv, sf) = shifted.as_deref().map_or((None, 1.07), |s| s.split_once(':').map_or((Some(s), 1.07), |(v, f)| (Some(v), f.parse().unwrap())));
            let alt = (sv == Some(name)).then(|| {
                let mut c2 = Channel::random(&mut r);
                c2.gain = ch.gain * 10f32.powf(-5.0 / 20.0);
                let m = |v: &Vec<Vec<f32>>| v.iter().map(|x| c2.apply(&shift(x, sf))).collect::<Vec<_>>();
                (m(&l), m(&s))
            });
            Voice { name: name.into(), share, long: l.iter().map(|x| ch.apply(x)).collect(), short: s.iter().map(|x| ch.apply(x)).collect(), alt }
        })
        .collect();
    let total = (minutes * 60.0 * RATE as f64) as usize;
    let mut buf = vec![0f32; total + 90 * RATE];
    let mut turns: Vec<(usize, usize, usize)> = Vec::new();
    let (mut t, mut prev, mut prev_turn) = (RATE / 2, usize::MAX, (0usize, 0usize));
    // quiet voices are picked with about their share of turns (their turns are shorter); the rest evenly
    let quiet: f64 = voices.iter().filter_map(|v| v.share).map(|s| s * 1.1).sum();
    let loud = voices.iter().filter(|v| v.share.is_none()).count().max(1) as f64;
    let weight: Vec<f64> = voices.iter().map(|v| v.share.map_or((1.0 - quiet) / loud, |s| s * 1.1)).collect();
    while t < total {
        let mut spk;
        loop {
            let mut u = r.next() * weight.iter().sum::<f64>();
            spk = 0;
            while spk + 1 < voices.len() && u >= weight[spk] {
                u -= weight[spk];
                spk += 1;
            }
            if voices.len() == 1 || spk != prev {
                break;
            }
        }
        let v = &voices[spk];
        let (long, short) = match &v.alt {
            Some((l, s)) if t > total * 2 / 5 => (l, s),
            _ => (&v.long, &v.short),
        };
        let kind = r.next();
        let mut audio = Vec::new();
        let max_s: f64 = if v.share.is_some() { 10.0 } else { 30.0 };
        if kind < 0.15 {
            audio.extend_from_slice(&short[r.pick(short.len())]);
        } else {
            let target = (1.5f64.ln() + r.next() * (max_s.ln() - 1.5f64.ln())).exp();
            while (audio.len() as f64) < target * RATE as f64 {
                if !audio.is_empty() {
                    audio.extend(std::iter::repeat_n(0.0, (r.range(0.15, 0.35) * RATE as f64) as usize));
                }
                audio.extend_from_slice(&long[r.pick(long.len())]);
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
        for (i, x) in audio.iter().enumerate() {
            buf[start + i] += x;
        }
        turns.push((start, end, spk));
        t = t.max(end);
        if !(kind < 0.15 && start < prev_turn.1) {
            prev = spk;
            prev_turn = (start, end);
        }
    }
    buf.truncate(t + RATE / 2);
    // background: about -50 dBFS of low-passed noise
    let mut lp = Biquad::new(false, 2_000.0);
    for x in buf.iter_mut() {
        *x += lp.run((r.next() as f32 - 0.5) * 0.02);
    }
    let pcm: Vec<i16> = buf.iter().map(|v| (v.clamp(-1.0, 1.0) * 32767.0) as i16).collect();
    let wav_out = format!("{out}.wav");
    wav::write_atomic(Path::new(&wav_out), 1, RATE as u32, &pcm).unwrap();
    if let Some(k) = opus {
        let tmp = format!("{out}.opus");
        let ok = std::process::Command::new("ffmpeg").args(["-loglevel", "error", "-y", "-i", &wav_out, "-c:a", "libopus", "-b:a", &format!("{k}k"), "-application", "voip", &tmp]).status().unwrap().success()
            && std::process::Command::new("ffmpeg").args(["-loglevel", "error", "-y", "-i", &tmp, "-ar", "16000", "-ac", "1", "-c:a", "pcm_s16le", &wav_out]).status().unwrap().success();
        assert!(ok, "ffmpeg");
        let _ = std::fs::remove_file(tmp);
    }
    turns.sort();
    let txt: String = turns.iter().map(|(s, e, k)| format!("{:.3} {:.3} {}\n", *s as f64 / RATE as f64, *e as f64 / RATE as f64, voices[*k].name)).collect();
    std::fs::write(format!("{out}.ref.txt"), txt).unwrap();
    let speech: Vec<f64> = (0..voices.len()).map(|k| turns.iter().filter(|t| t.2 == k).map(|t| (t.1 - t.0) as f64 / RATE as f64).sum()).collect();
    let all: f64 = speech.iter().sum();
    let shares: Vec<String> = voices.iter().zip(&speech).map(|(v, s)| format!("{} {:.0} s ({:.1} %)", v.name, s, 100.0 * s / all)).collect();
    eprintln!("{out}: {:.1} min, {} turns; {}", buf.len() as f64 / RATE as f64 / 60.0, turns.len(), shares.join(", "));
}

// ---------------------------------------------------------------- the models, with a cache

struct Sherpa {
    sd: Option<OfflineSpeakerDiarization>,
    ex: Option<SpeakerEmbeddingExtractor>,
    seg: String,
    emb: String,
    threads: i32,
    thr: f32,
    cache: PathBuf,
    /// Seconds spent in the models (cache misses only).
    model_s: f64,
}

fn key(x: &[f32], tag: &str) -> String {
    let mut h = DefaultHasher::new();
    h.write(tag.as_bytes());
    h.write_usize(x.len());
    for v in x {
        h.write_u32(v.to_bits());
    }
    format!("{:016x}", h.finish())
}

impl Sherpa {
    fn sd(&mut self) -> &OfflineSpeakerDiarization {
        if self.sd.is_none() {
            let mut cfg = OfflineSpeakerDiarizationConfig::default();
            cfg.segmentation.pyannote.model = Some(self.seg.clone());
            cfg.segmentation.num_threads = self.threads;
            cfg.segmentation.provider = Some("cpu".into());
            cfg.embedding.model = Some(self.emb.clone());
            cfg.embedding.num_threads = self.threads;
            cfg.embedding.provider = Some("cpu".into());
            cfg.clustering.threshold = self.thr;
            self.sd = Some(OfflineSpeakerDiarization::create(&cfg).expect("diarizer"));
        }
        self.sd.as_ref().unwrap()
    }
    fn ex(&mut self) -> &SpeakerEmbeddingExtractor {
        if self.ex.is_none() {
            self.ex = Some(SpeakerEmbeddingExtractor::create(&SpeakerEmbeddingExtractorConfig { model: Some(self.emb.clone()), num_threads: self.threads, provider: Some("cpu".into()), ..Default::default() }).expect("extractor"));
        }
        self.ex.as_ref().unwrap()
    }
}

impl Diarizer for Sherpa {
    fn turns(&mut self, x: &[f32], progress: &mut dyn FnMut(f32)) -> Result<Vec<(f32, f32, usize)>, String> {
        let p = self.cache.join(format!("{}.turns", key(x, &format!("turns{}", self.thr))));
        if let Ok(s) = std::fs::read_to_string(&p) {
            progress(1.0);
            return Ok(s
                .lines()
                .map(|l| {
                    let v: Vec<&str> = l.split(' ').collect();
                    (v[0].parse().unwrap(), v[1].parse().unwrap(), v[2].parse().unwrap())
                })
                .collect());
        }
        let t0 = Instant::now();
        let r = self.sd().process_with_callback(x, |a, b| progress(a as f32 / b.max(1) as f32)).ok_or("process")?;
        let out: Vec<(f32, f32, usize)> = r.sort_by_start_time().iter().map(|s| (s.start, s.end, s.speaker.max(0) as usize)).collect();
        self.model_s += t0.elapsed().as_secs_f64();
        std::fs::write(&p, out.iter().map(|t| format!("{} {} {}\n", t.0, t.1, t.2)).collect::<String>()).unwrap();
        Ok(out)
    }

    fn embed(&mut self, x: &[f32]) -> Option<Vec<f32>> {
        let p = self.cache.join(format!("{}.emb", key(x, "emb")));
        if let Ok(s) = std::fs::read_to_string(&p) {
            return (s.trim() != "none").then(|| s.trim().split(',').map(|v| v.parse().unwrap()).collect());
        }
        let t0 = Instant::now();
        let ex = self.ex();
        let e = (|| {
            let s = ex.create_stream()?;
            s.accept_waveform(RATE as i32, x);
            s.input_finished();
            if !ex.is_ready(&s) {
                return None;
            }
            ex.compute(&s)
        })();
        self.model_s += t0.elapsed().as_secs_f64();
        std::fs::write(&p, e.as_ref().map_or("none".to_string(), |e| e.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(","))).unwrap();
        e
    }
}

// ---------------------------------------------------------------- scoring

fn run(wav_path: &str, ref_path: &str, seg: &str, emb: &str, threads: i32, cache: &str, expected: Option<usize>) {
    let samples = wav::read(Path::new(wav_path)).unwrap().mono_at(RATE as u32);
    let dur = samples.len() as f64 / RATE as f64;
    std::fs::create_dir_all(cache).unwrap();
    let thr = std::env::var("FOLIO_DIAR_THRESHOLD").ok().and_then(|v| v.parse().ok()).unwrap_or(0.5);
    let mut d = Sherpa { sd: None, ex: None, seg: seg.into(), emb: emb.into(), threads, thr, cache: cache.into(), model_s: 0.0 };
    let block = std::env::var("DIAR_BLOCK_MIN").ok().and_then(|v| v.parse::<i64>().ok()).map_or(speakers::BLOCK_MS, |m| m * 60_000);
    let t0 = Instant::now();
    let dur_ms = (dur * 1000.0) as i64;
    let (turns, stats) = diarize(&mut d, dur_ms, block, expected, &samples);
    let wall = t0.elapsed().as_secs_f64();
    let hyp: Vec<(f64, f64, usize)> = turns.iter().map(|t| (t.start_ms as f64 / 1000.0, t.end_ms as f64 / 1000.0, t.spk)).collect();

    let mut names: Vec<String> = Vec::new();
    let refs: Vec<(f64, f64, usize)> = std::fs::read_to_string(ref_path)
        .unwrap()
        .lines()
        .map(|l| {
            let p: Vec<&str> = l.split(' ').collect();
            let k = names.iter().position(|n| n == p[2]).unwrap_or_else(|| {
                names.push(p[2].into());
                names.len() - 1
            });
            (p[0].parse().unwrap(), p[1].parse().unwrap(), k)
        })
        .collect();
    let nf = (dur * FPS) as usize + 1;
    let nr = names.len();
    let nh = hyp.iter().map(|h| h.2 + 1).max().unwrap_or(0);
    let mask = |segs: &[(f64, f64, usize)]| {
        let mut m = vec![0u64; nf];
        for &(s, e, k) in segs {
            for f in ((s * FPS) as usize)..((e * FPS) as usize).min(nf) {
                m[f] |= 1 << k.min(63);
            }
        }
        m
    };
    let (rm, hm) = (mask(&refs), mask(&hyp));
    // co-occurrence (frames) and each speaker's own time
    let mut co = vec![vec![0u64; nh]; nr];
    for f in 0..nf {
        for r in 0..nr {
            if rm[f] >> r & 1 == 1 {
                for h in 0..nh {
                    co[r][h] += hm[f] >> h & 1;
                }
            }
        }
    }
    let rtime: Vec<u64> = (0..nr).map(|r| rm.iter().filter(|m| *m >> r & 1 == 1).count() as u64).collect();
    let htime: Vec<u64> = (0..nh).map(|h| hm.iter().filter(|m| *m >> h & 1 == 1).count() as u64).collect();
    let map = best_map(&co, nh);
    let der = {
        let (mut tot, mut miss, mut fa, mut conf) = (0u64, 0u64, 0u64, 0u64);
        for f in 0..nf {
            let (r, h) = (rm[f].count_ones() as u64, hm[f].count_ones() as u64);
            let hit = (0..nr).filter(|&k| rm[f] >> k & 1 == 1 && map[k].is_some_and(|m| hm[f] >> m & 1 == 1)).count() as u64;
            tot += r;
            miss += r.saturating_sub(h);
            fa += h.saturating_sub(r);
            conf += r.min(h) - hit;
        }
        let p = |x: u64| 100.0 * x as f64 / tot.max(1) as f64;
        (p(miss + fa + conf), p(miss), p(fa), p(conf))
    };
    // A label "holds" a true speaker when a good part of that speaker's speech (>= 15 % and >= 3 s) is in it.
    // split: a true speaker held by two or more labels that are mostly theirs;
    // merge: a label holding two or more true speakers.
    let holds = |r: usize, h: usize, part: f64| co[r][h] as f64 >= (part * rtime[r] as f64).max(3.0 * FPS);
    let mut splits = 0;
    let mut merges = 0;
    let mut detail = Vec::new();
    for r in 0..nr {
        let own: Vec<usize> = (0..nh).filter(|&h| holds(r, h, 0.15) && co[r][h] * 2 >= htime[h]).collect();
        if own.len() > 1 {
            splits += own.len() - 1;
            detail.push(format!("split {} in {}", names[r], own.len()));
        }
    }
    for h in 0..nh {
        let who: Vec<usize> = (0..nr).filter(|&r| holds(r, h, 0.3)).collect();
        if who.len() > 1 {
            merges += who.len() - 1;
            detail.push(format!("merge {}", who.iter().map(|&r| names[r].as_str()).collect::<Vec<_>>().join("+")));
        }
    }
    let big = (0..nh).filter(|&h| htime[h] as f64 >= 15.0 * FPS).count();
    // `DIAR_DUMP=<file>`: every voice group with its true speaker (most overlap), purity and print
    if let Ok(path) = std::env::var("DIAR_DUMP") {
        let mut read = |a: i64, b: i64| samples[((a as usize) * 16).min(samples.len())..((b as usize) * 16).min(samples.len())].to_vec();
        let (gs, _) = speakers::groups(&mut d, dur_ms, block, &mut read, &mut |_| {}).unwrap();
        let mut txt = String::new();
        for g in gs {
            let mut per = vec![0u64; nr];
            for &(s, e) in &g.turns {
                for f in ((s / 10) as usize)..((e / 10) as usize).min(nf) {
                    for (r, c) in per.iter_mut().enumerate() {
                        *c += rm[f] >> r & 1;
                    }
                }
            }
            let (who, n) = per.iter().enumerate().max_by_key(|x| x.1).map(|(r, n)| (r, *n)).unwrap_or((0, 0));
            let purity = n as f64 / per.iter().sum::<u64>().max(1) as f64;
            let pr = g.print.map_or("none".into(), |v| v.iter().map(|x| format!("{x:.5}")).collect::<Vec<_>>().join(","));
            let tt = g.turns.iter().map(|(s, e)| format!("{s}-{e}")).collect::<Vec<_>>().join(";");
            txt += &format!("{} {} {} {:.3} {} {}\n", g.block, g.ms, names[who], purity, pr, tt);
        }
        std::fs::write(path, txt).unwrap();
    }
    println!(
        "{{\"wav\":\"{}\",\"dur_min\":{:.1},\"expected\":{},\"ref_spk\":{nr},\"hyp_spk\":{nh},\"hyp_big\":{big},\"der\":{:.2},\"miss\":{:.2},\"fa\":{:.2},\"conf\":{:.2},\"splits\":{splits},\"merges\":{merges},\"detail\":\"{}\",\"stats\":\"{stats}\",\"wall_s\":{wall:.1},\"model_s\":{:.1}}}",
        Path::new(wav_path).file_name().unwrap().to_string_lossy(),
        dur / 60.0,
        expected.map_or("null".into(), |k| k.to_string()),
        der.0,
        der.1,
        der.2,
        der.3,
        detail.join("; "),
        d.model_s
    );
}

/// Folio's own diarization of the whole track, through the library (`DIAR_LEGACY=1`: the grouping
/// Folio used before 2026-12-15, kept here to compare).
fn diarize(d: &mut Sherpa, dur_ms: i64, block: i64, expected: Option<usize>, samples: &[f32]) -> (Vec<speakers::Turn>, speakers::Stats) {
    let mut read = |a: i64, b: i64| samples[((a as usize) * 16).min(samples.len())..((b as usize) * 16).min(samples.len())].to_vec();
    if std::env::var_os("DIAR_LEGACY").is_some() {
        let (gs, n) = speakers::groups(d, dur_ms, block, &mut read, &mut |_| {}).unwrap();
        return (legacy::diarize(&gs, n, dur_ms), speakers::Stats::default());
    }
    let t = speakers::Tuning::parse(&std::env::var("DIAR_TUNE").unwrap_or_default()).expect("DIAR_TUNE");
    speakers::diarize(d, dur_ms, block, expected, &t, &mut read, &mut |_| {}).expect("diarize")
}

/// For each ref speaker, the hyp speaker it maps to (one-to-one), maximising total co-occurrence: exact
/// over hyp subsets up to 16 labels, greedy beyond.
fn best_map(co: &[Vec<u64>], nh: usize) -> Vec<Option<usize>> {
    let nr = co.len();
    if nh > 16 {
        let mut pairs: Vec<(u64, usize, usize)> = (0..nr).flat_map(|r| (0..nh).map(move |h| (co[r][h], r, h))).collect();
        pairs.sort_by(|a, b| b.0.cmp(&a.0));
        let (mut out, mut used) = (vec![None; nr], vec![false; nh]);
        for (c, r, h) in pairs {
            if c > 0 && out[r].is_none() && !used[h] {
                out[r] = Some(h);
                used[h] = true;
            }
        }
        return out;
    }
    let states = 1usize << nh;
    let mut dp = vec![vec![u64::MAX; states]; nr + 1];
    fn go(r: usize, mask: usize, co: &[Vec<u64>], nh: usize, dp: &mut Vec<Vec<u64>>) -> u64 {
        if r == co.len() {
            return 0;
        }
        if dp[r][mask] != u64::MAX {
            return dp[r][mask];
        }
        let mut best = go(r + 1, mask, co, nh, dp);
        for h in 0..nh {
            if mask >> h & 1 == 0 {
                best = best.max(co[r][h] + go(r + 1, mask | 1 << h, co, nh, dp));
            }
        }
        dp[r][mask] = best;
        best
    }
    let mut out = vec![None; nr];
    let mut mask = 0;
    for r in 0..nr {
        let here = go(r, mask, co, nh, &mut dp);
        if go(r + 1, mask, co, nh, &mut dp) != here {
            let h = (0..nh).find(|&h| mask >> h & 1 == 0 && co[r][h] + go(r + 1, mask | 1 << h, co, nh, &mut dp) == here).unwrap();
            out[r] = Some(h);
            mask |= 1 << h;
        }
    }
    out
}

/// The grouping before 2026-12-15 (per-block `merge_small` with a 5 % floor, then greedy one-to-one
/// matching of each block's speakers to the meeting's at cos >= 0.5), on the same voice groups.
mod legacy {
    use folio_meeting::speakers::{Group, Turn};

    const JOIN_COS: f32 = 0.5;
    const SAME_COS: f32 = 0.7;

    fn cos(a: &[f32], b: &[f32]) -> f32 {
        let (d, na, nb) = a.iter().zip(b).fold((0.0, 0.0, 0.0), |(d, na, nb), (x, y)| (d + x * y, na + x * x, nb + y * y));
        d / (na * nb).sqrt().max(1e-9)
    }

    fn merge_small(ms: &[i64], cents: &[Option<Vec<f32>>], min_ms: i64) -> Vec<usize> {
        let big: Vec<usize> = (0..ms.len()).filter(|&k| ms[k] >= min_ms && cents[k].is_some()).collect();
        let biggest = big.iter().copied().max_by_key(|&k| ms[k]);
        let c = |k: usize| cents[k].as_ref().unwrap();
        let mut rep: Vec<usize> = (0..ms.len()).collect();
        let find = |rep: &[usize], mut k: usize| {
            while rep[k] != k {
                k = rep[k];
            }
            k
        };
        let mut pairs: Vec<(f32, usize, usize)> = big.iter().flat_map(|&a| big.iter().filter(move |&&b| b > a).map(move |&b| (a, b))).map(|(a, b)| (cos(c(a), c(b)), a, b)).filter(|p| p.0 >= SAME_COS).collect();
        pairs.sort_by(|a, b| b.0.total_cmp(&a.0));
        for (_, a, b) in pairs {
            let (ra, rb) = (find(&rep, a), find(&rep, b));
            if ra != rb {
                let (keep, gone) = if ms[ra] >= ms[rb] { (ra, rb) } else { (rb, ra) };
                rep[gone] = keep;
            }
        }
        (0..ms.len())
            .map(|k| {
                let t = if big.is_empty() || big.contains(&k) {
                    k
                } else {
                    match &cents[k] {
                        Some(v) => *big.iter().max_by(|a, b| cos(v, c(**a)).total_cmp(&cos(v, c(**b)))).unwrap(),
                        None => biggest.unwrap(),
                    }
                };
                find(&rep, t)
            })
            .collect()
    }

    #[derive(Default)]
    struct Voices {
        v: Vec<(Vec<f32>, f32)>,
    }

    impl Voices {
        fn join_block(&mut self, block: &[(Option<Vec<f32>>, i64)]) -> Vec<usize> {
            let mut pairs: Vec<(f32, usize, usize)> = Vec::new();
            for (i, (c, _)) in block.iter().enumerate() {
                if let Some(c) = c {
                    for (g, (gc, _)) in self.v.iter().enumerate() {
                        let s = cos(c, gc);
                        if s >= JOIN_COS {
                            pairs.push((s, i, g));
                        }
                    }
                }
            }
            pairs.sort_by(|a, b| b.0.total_cmp(&a.0));
            let mut ids: Vec<Option<usize>> = vec![None; block.len()];
            let mut used = vec![false; self.v.len()];
            for (_, i, g) in pairs {
                if ids[i].is_none() && !used[g] {
                    ids[i] = Some(g);
                    used[g] = true;
                    let (c, ms) = (block[i].0.as_ref().unwrap(), block[i].1 as f32 / 1000.0);
                    let (gc, w) = &mut self.v[g];
                    gc.iter_mut().zip(c).for_each(|(a, b)| *a += b * ms);
                    *w += ms;
                }
            }
            ids.iter()
                .enumerate()
                .map(|(i, id)| {
                    id.unwrap_or_else(|| {
                        let (c, ms) = (&block[i].0, block[i].1 as f32 / 1000.0);
                        self.v.push((c.as_ref().map(|c| c.iter().map(|x| x * ms).collect()).unwrap_or_default(), ms));
                        self.v.len() - 1
                    })
                })
                .collect()
        }
    }

    pub fn diarize(gs: &[Group], blocks: usize, dur_ms: i64) -> Vec<Turn> {
        let len = dur_ms / blocks as i64 + 1;
        let mut voices = Voices::default();
        let mut out = Vec::new();
        for b in 0..blocks {
            let (t0, t1) = (b as i64 * len, ((b as i64 + 1) * len).min(dur_ms));
            let mine: Vec<&Group> = gs.iter().filter(|g| g.block == b).collect();
            let k = mine.len();
            let ms: Vec<i64> = mine.iter().map(|g| g.ms).collect();
            let cents: Vec<Option<Vec<f32>>> = mine.iter().map(|g| g.print.clone()).collect();
            let target = merge_small(&ms, &cents, ((t1 - t0) / 20).clamp(2_000, 20_000));
            let keep: Vec<usize> = (0..k).filter(|&s| target[s] == s).collect();
            let block: Vec<(Option<Vec<f32>>, i64)> = keep.iter().map(|&s| (cents[s].clone(), (0..k).filter(|&o| target[o] == s).map(|o| ms[o]).sum())).collect();
            let ids = voices.join_block(&block);
            for (s, g) in mine.iter().enumerate() {
                let spk = ids[keep.iter().position(|&o| o == target[s]).unwrap()];
                out.extend(g.turns.iter().map(|&(a, e)| Turn { start_ms: a, end_ms: e, spk }));
            }
        }
        out.sort_by_key(|t| t.start_ms);
        out
    }
}
