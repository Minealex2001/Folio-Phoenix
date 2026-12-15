//! Speaker diarization spike (docs/INVESTIGACION_DIARIZACION.md). Not part of the app.
//!
//!   kokoro <model_dir> <lines.txt> <out_dir> <sid> [<sid>...]   render each line per Kokoro voice
//!   mix <pool_dir> <voice,voice,..> <seconds> <seed> <out_prefix> build a conversation + ground truth
//!   run <wav> <ref.txt> <segmentation.onnx> <embedding.onnx> <threshold|-N> <threads>  diarize + score
//!
//! Pool layout: `<pool>/<voice>/NNN.wav`; indexes 0..30 are sentences, 30.. one-word interjections.
//! Ground truth (`<prefix>.ref.txt`): one turn per line, `start_s end_s speaker`.
//! `run` prints one JSON line. A negative threshold `-N` means "N speakers known".

use std::path::Path;
use std::time::Instant;

use folio_meeting::vad::Track;
use folio_meeting::wav;
use sherpa_onnx::*;

const RATE: usize = 16_000;
const LONG: usize = 30;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    match a.first().map(String::as_str) {
        Some("kokoro") => kokoro(&a[1], &a[2], &a[3], &a[4..]),
        Some("mix") => mix(&a[1], &a[2], a[3].parse().unwrap(), a[4].parse().unwrap(), &a[5]),
        Some("run") => run(&a[1], &a[2], &a[3], &a[4], a[5].parse().unwrap(), a[6].parse().unwrap()),
        _ => eprintln!("see the header of examples/diar.rs"),
    }
}

fn kokoro(dir: &str, lines: &str, out: &str, sids: &[String]) {
    let d = |f: &str| Some(format!("{dir}/{f}"));
    let mut cfg = OfflineTtsConfig::default();
    cfg.model.kokoro = OfflineTtsKokoroModelConfig {
        model: d("model.onnx"),
        voices: d("voices.bin"),
        tokens: d("tokens.txt"),
        lexicon: d("lexicon-us-en.txt"),
        ..Default::default()
    };
    cfg.model.num_threads = 8;
    let tts = OfflineTts::create(&cfg).expect("kokoro");
    let text = std::fs::read_to_string(lines).unwrap();
    for sid in sids {
        let vd = format!("{out}/k{sid}");
        std::fs::create_dir_all(&vd).unwrap();
        for (i, l) in text.lines().filter(|l| !l.trim().is_empty()).enumerate() {
            let g = GenerationConfig { sid: sid.parse().unwrap(), ..Default::default() };
            let audio = tts.generate_with_config::<fn(&[f32], f32) -> bool>(l, &g, None).expect("generate");
            assert!(audio.save(&format!("{vd}/{i:03}.wav")));
        }
        eprintln!("voice {sid} done");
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

fn load_clip(p: &Path) -> Vec<f32> {
    let mut x = wav::read(p).unwrap().mono_at(RATE as u32);
    // trim leading/trailing near-silence so ground truth is speech, then normalise loudness
    let thr = 0.01;
    let s = x.iter().position(|v| v.abs() > thr).unwrap_or(0);
    let e = x.iter().rposition(|v| v.abs() > thr).map_or(x.len(), |i| i + 1);
    x = x[s..e].to_vec();
    let rms = (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt().max(1e-6);
    x.iter_mut().for_each(|v| *v *= 0.08 / rms);
    x
}

fn mix(pool: &str, voices: &str, secs: f64, seed: u64, out: &str) {
    let voices: Vec<&str> = voices.split(',').collect();
    let clips: Vec<Vec<Vec<f32>>> = voices
        .iter()
        .map(|v| {
            let mut f: Vec<_> = std::fs::read_dir(format!("{pool}/{v}")).unwrap().map(|e| e.unwrap().path()).collect();
            f.sort();
            f.iter().map(|p| load_clip(p)).collect()
        })
        .collect();
    let mut r = Rng(seed.wrapping_mul(2654435761).max(1));
    let total = (secs * RATE as f64) as usize;
    let mut buf = vec![0f32; total + 60 * RATE];
    let mut turns: Vec<(usize, usize, usize)> = Vec::new(); // start, end (samples), speaker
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
            // turn length log-uniform 1.5..30 s
            let target = (1.5f64.ln() + r.next() * (30f64.ln() - 1.5f64.ln())).exp();
            while (audio.len() as f64) < target * RATE as f64 {
                if !audio.is_empty() {
                    audio.extend(std::iter::repeat_n(0.0, (r.range(0.15, 0.35) * RATE as f64) as usize));
                }
                audio.extend_from_slice(&c[r.pick(LONG)]);
            }
        }
        let start = if prev != usize::MAX && kind < 0.15 && r.next() < 0.5 {
            // backchannel inside the previous turn
            let (ps, pe) = prev_turn;
            (ps + (pe - ps) / 3).max(ps)
        } else if prev != usize::MAX && r.next() < 0.15 {
            // overlap: start before the previous turn ends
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
            // a backchannel does not take the floor
            prev = spk;
            prev_turn = (start, end);
        }
    }
    buf.truncate(t + RATE / 2);
    // faint noise floor (-55 dBFS) so silence is not digital zero
    for v in buf.iter_mut() {
        *v += (r.next() as f32 - 0.5) * 0.006;
    }
    let pcm: Vec<i16> = buf.iter().map(|v| (v.clamp(-1.0, 1.0) * 32767.0) as i16).collect();
    wav::write_atomic(Path::new(&format!("{out}.wav")), 1, RATE as u32, &pcm).unwrap();
    turns.sort();
    let txt: String = turns.iter().map(|(s, e, k)| format!("{:.3} {:.3} {}\n", *s as f64 / RATE as f64, *e as f64 / RATE as f64, voices[*k])).collect();
    std::fs::write(format!("{out}.ref.txt"), txt).unwrap();
    eprintln!("{out}: {:.1} s, {} turns", buf.len() as f64 / RATE as f64, turns.len());
}

#[cfg(windows)]
#[repr(C)]
#[derive(Default)]
struct MemCounters {
    cb: u32,
    page_faults: u32,
    peak_ws: usize,
    ws: usize,
    _q: [usize; 4],
    pagefile: usize,
    peak_pagefile: usize,
}
#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess() -> isize;
    fn K32GetProcessMemoryInfo(p: isize, c: *mut MemCounters, cb: u32) -> i32;
}
#[cfg(windows)]
fn peak_mb() -> (f64, f64) {
    let mut m = MemCounters { cb: std::mem::size_of::<MemCounters>() as u32, ..Default::default() };
    unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut m, m.cb) };
    (m.peak_ws as f64 / 1048576.0, m.peak_pagefile as f64 / 1048576.0)
}
/// Elsewhere: the peak resident set (`VmHWM`) where /proc has it; no commit figure.
#[cfg(not(windows))]
fn peak_mb() -> (f64, f64) {
    let kb = std::fs::read_to_string("/proc/self/status").ok().and_then(|s| s.lines().find(|l| l.starts_with("VmHWM:")).and_then(|l| l.split_whitespace().nth(1)?.parse::<f64>().ok()));
    (kb.unwrap_or(0.0) / 1024.0, 0.0)
}

/// 10 ms frames.
const FPS: f64 = 100.0;

fn run(wav_path: &str, ref_path: &str, seg: &str, emb: &str, thr: f32, threads: i32) {
    let samples = wav::read(Path::new(wav_path)).unwrap().mono_at(RATE as u32);
    let dur = samples.len() as f64 / RATE as f64;
    let (m0, _) = peak_mb();
    let mut cfg = OfflineSpeakerDiarizationConfig::default();
    cfg.segmentation.pyannote.model = Some(seg.into());
    cfg.segmentation.num_threads = threads;
    // sliding-window shift as a fraction of the 10 s window (default 0.1 = 1 s): fewer windows, fewer embeddings
    if let Some(s) = std::env::var("DIAR_SHIFT").ok().and_then(|v| v.parse().ok()) {
        cfg.segmentation.pyannote.window_shift_ratio = s;
    }
    cfg.embedding.model = Some(emb.into());
    cfg.embedding.num_threads = threads;
    if thr < 0.0 {
        cfg.clustering.num_clusters = (-thr) as i32;
    } else {
        cfg.clustering.threshold = thr;
    }
    let mut ecfg = SpeakerEmbeddingExtractorConfig { model: Some(emb.into()), num_threads: threads, ..Default::default() };
    ecfg.provider = Some("cpu".into());
    let t0 = Instant::now();
    let live: Option<f32> = std::env::var("DIAR_LIVE").ok().and_then(|v| v.parse().ok());
    let (mut hyp, load_ms, run_ms) = if let Some(lthr) = live {
        // live approximation: no segmentation model; one embedding per VAD utterance, online clustering
        let ex = SpeakerEmbeddingExtractor::create(&ecfg).expect("extractor");
        let load_ms = t0.elapsed().as_millis();
        let t1 = Instant::now();
        let hyp = live_labels(&ex, &samples, lthr);
        (hyp, load_ms, t1.elapsed().as_millis())
    } else {
        let sd = OfflineSpeakerDiarization::create(&cfg).expect("diarizer");
        let load_ms = t0.elapsed().as_millis();
        let t1 = Instant::now();
        let res = sd.process(&samples).expect("process");
        let hyp: Vec<(f64, f64, usize)> = res.sort_by_start_time().iter().map(|s| (s.start as f64, s.end as f64, s.speaker as usize)).collect();
        (hyp, load_ms, t1.elapsed().as_millis())
    };
    let mut run_ms = run_ms;
    if let Some(min_s) = std::env::var("DIAR_MERGE").ok().and_then(|v| v.parse::<f64>().ok()) {
        let t2 = Instant::now();
        let ex = SpeakerEmbeddingExtractor::create(&ecfg).expect("extractor");
        hyp = merge_small(&ex, &samples, hyp, min_s);
        run_ms += t2.elapsed().as_millis();
    }
    let (peak, peak_commit) = peak_mb();
    let nspk = {
        let mut k: Vec<usize> = hyp.iter().map(|h| h.2).collect();
        k.sort();
        k.dedup();
        k.len()
    };
    std::fs::write(format!("{wav_path}.hyp.txt"), hyp.iter().map(|(s, e, k)| format!("{s:.3} {e:.3} {k}\n")).collect::<String>()).unwrap();
    let emb_tag = format!(
        "{}{}{}{}",
        Path::new(emb).file_name().unwrap().to_string_lossy(),
        std::env::var("DIAR_SHIFT").map_or(String::new(), |v| format!("+SHIFT{v}")),
        live.map_or(String::new(), |t| format!("+LIVE{t}")),
        std::env::var("DIAR_MERGE").map_or(String::new(), |v| format!("+MERGE{v}"))
    );
    let emb = emb_tag.as_str();
    if ref_path == "-" {
        return unscored(wav_path, emb, thr, threads, &samples, &hyp, nspk as i32, load_ms, run_ms, peak);
    }

    // ground truth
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
    let nh = hyp.iter().map(|h| h.2 + 1).max().unwrap_or(0);
    let mask = |segs: &[(f64, f64, usize)]| {
        let mut m = vec![0u32; nf];
        for &(s, e, k) in segs {
            for f in ((s * FPS) as usize)..((e * FPS) as usize).min(nf) {
                m[f] |= 1 << k;
            }
        }
        m
    };
    let (rm, hm) = (mask(&refs), mask(&hyp));
    // optimal ref->hyp mapping maximising co-occurrence (DP over hyp subsets; ref <= 7, hyp <= ~16)
    let nr = names.len();
    let mut co = vec![vec![0u64; nh]; nr];
    for f in 0..nf {
        for r in 0..nr {
            if rm[f] >> r & 1 == 1 {
                for h in 0..nh {
                    if hm[f] >> h & 1 == 1 {
                        co[r][h] += 1;
                    }
                }
            }
        }
    }
    let map = best_map(&co, nh);
    let mut collar = vec![false; nf];
    for &(s, e, _) in &refs {
        for b in [s, e] {
            let lo = ((b - 0.25) * FPS).max(0.0) as usize;
            for c in collar.iter_mut().take((((b + 0.25) * FPS) as usize).min(nf)).skip(lo) {
                *c = true;
            }
        }
    }
    let der = |use_collar: bool| {
        let (mut tot, mut miss, mut fa, mut conf) = (0u64, 0u64, 0u64, 0u64);
        for f in 0..nf {
            if use_collar && collar[f] {
                continue;
            }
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
    let (d0, mi0, fa0, cf0) = der(false);
    let (d25, ..) = der(true);
    let inv: Vec<Option<usize>> = (0..nh).map(|h| (0..nr).find(|&r| map[r] == Some(h))).collect();
    // per-turn attribution: majority hyp label over the turn's frames, mapped back to a ref speaker
    let label_of = |s: f64, e: f64| -> Option<usize> {
        let mut c = vec![0u32; nh];
        for f in ((s * FPS) as usize)..((e * FPS) as usize).min(nf) {
            for (h, n) in c.iter_mut().enumerate() {
                *n += hm[f] >> h & 1;
            }
        }
        c.iter().enumerate().max_by_key(|x| x.1).filter(|x| *x.1 > 0).map(|x| x.0)
    };
    let overlapped = |i: usize| refs.iter().enumerate().any(|(j, o)| j != i && o.0 < refs[i].1 && refs[i].0 < o.1);
    let mut buckets = [(0u32, 0u32); 4]; // <1.5 s, 1.5-10, >10, overlapped
    for (i, &(s, e, k)) in refs.iter().enumerate() {
        let ok = label_of(s, e).and_then(|h| inv[h]) == Some(k);
        let b = if overlapped(i) { 3 } else if e - s < 1.5 { 0 } else if e - s <= 10.0 { 1 } else { 2 };
        buckets[b].0 += ok as u32;
        buckets[b].1 += 1;
    }
    // What the app would show: utterances cut by Folio's own VAD on this track, each labelled with the
    // diarization speaker that overlaps it most. Score = share of the reference speech inside the
    // utterance whose speaker matches that label; also count utterances that span two speakers.
    let mut tr = Track::new(0);
    let mut utts: Vec<(f64, f64)> = tr.feed(&samples, |_| true).iter().map(|u| (u.start_ms as f64 / 1000.0, u.end_ms as f64 / 1000.0)).collect();
    if let Some(u) = tr.flush() {
        utts.push((u.start_ms as f64 / 1000.0, u.end_ms as f64 / 1000.0));
    }
    let (mut good, mut all, mut mixed) = (0u64, 0u64, 0u32);
    for &(s, e) in &utts {
        let lab = label_of(s, e).and_then(|h| inv[h]);
        let mut per = vec![0u64; nr];
        for f in ((s * FPS) as usize)..((e * FPS) as usize).min(nf) {
            for (k, n) in per.iter_mut().enumerate() {
                *n += (rm[f] >> k & 1) as u64;
            }
        }
        if per.iter().filter(|&&n| n >= 50).count() >= 2 {
            mixed += 1;
        }
        all += per.iter().sum::<u64>();
        good += lab.map_or(0, |k| per[k]);
    }
    let pct = |b: (u32, u32)| if b.1 == 0 { -1.0 } else { 100.0 * b.0 as f64 / b.1 as f64 };
    println!(
        "{{\"wav\":\"{}\",\"emb\":\"{}\",\"thr\":{thr},\"threads\":{threads},\"dur_s\":{dur:.1},\"ref_spk\":{nr},\"hyp_spk\":{},\"der\":{d0:.1},\"der_collar\":{d25:.1},\"miss\":{mi0:.1},\"fa\":{fa0:.1},\"conf\":{cf0:.1},\"turn_short\":{:.0},\"turn_mid\":{:.0},\"turn_long\":{:.0},\"turn_overlap\":{:.0},\"turns\":[{},{},{},{}],\"utt_n\":{},\"utt_mixed\":{mixed},\"utt_acc\":{:.1},\"load_ms\":{load_ms},\"run_ms\":{run_ms},\"rtf\":{:.4},\"peak_ws_mb\":{peak:.0},\"peak_commit_mb\":{peak_commit:.0},\"ws_before_mb\":{m0:.0}}}",
        Path::new(wav_path).file_name().unwrap().to_string_lossy(),
        Path::new(emb).file_name().unwrap().to_string_lossy(),
        nspk,
        pct(buckets[0]),
        pct(buckets[1]),
        pct(buckets[2]),
        pct(buckets[3]),
        buckets[0].1,
        buckets[1].1,
        buckets[2].1,
        buckets[3].1,
        utts.len(),
        100.0 * good as f64 / all.max(1) as f64,
        run_ms as f64 / 1000.0 / dur,
    );
}

fn embed(ex: &SpeakerEmbeddingExtractor, x: &[f32]) -> Option<Vec<f32>> {
    let s = ex.create_stream()?;
    s.accept_waveform(RATE as i32, x);
    s.input_finished();
    if !ex.is_ready(&s) {
        return None;
    }
    let mut e = ex.compute(&s)?;
    let n = e.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-9);
    e.iter_mut().for_each(|v| *v /= n);
    Some(e)
}

fn cos(a: &[f32], b: &[f32]) -> f32 {
    let (d, na, nb) = a.iter().zip(b).fold((0.0, 0.0, 0.0), |(d, na, nb), (x, y)| (d + x * y, na + x * x, nb + y * y));
    d / (na * nb).sqrt().max(1e-9)
}

/// Live approximation: each utterance of Folio's VAD gets one embedding and joins the closest known
/// speaker (running mean) if the cosine similarity reaches `thr`, else opens a new speaker. Utterances
/// shorter than 1 s never open a speaker (their embedding is unreliable).
fn live_labels(ex: &SpeakerEmbeddingExtractor, samples: &[f32], thr: f32) -> Vec<(f64, f64, usize)> {
    let mut tr = Track::new(0);
    let mut utts = tr.feed(samples, |_| true);
    utts.extend(tr.flush());
    let mut cent: Vec<Vec<f32>> = Vec::new();
    let mut out = Vec::new();
    for u in utts {
        let Some(e) = embed(ex, &u.audio) else { continue };
        let best = cent.iter().enumerate().map(|(i, c)| (i, cos(c, &e))).max_by(|a, b| a.1.total_cmp(&b.1));
        let long = u.end_ms - u.start_ms >= 1000;
        let k = match best {
            Some((i, s)) if s >= thr || !long => {
                cent[i].iter_mut().zip(&e).for_each(|(c, v)| *c += v);
                i
            }
            _ => {
                cent.push(e);
                cent.len() - 1
            }
        };
        out.push((u.start_ms as f64 / 1000.0, u.end_ms as f64 / 1000.0, k));
    }
    out
}

/// Clusters with less than `min_s` of speech join the nearest large cluster (centroid of up to 60 s
/// of its non-overlapped segments), then labels are renumbered by first appearance.
fn merge_small(ex: &SpeakerEmbeddingExtractor, samples: &[f32], hyp: Vec<(f64, f64, usize)>, min_s: f64) -> Vec<(f64, f64, usize)> {
    let nh = hyp.iter().map(|h| h.2 + 1).max().unwrap_or(0);
    let secs: Vec<f64> = (0..nh).map(|k| hyp.iter().filter(|h| h.2 == k).map(|h| h.1 - h.0).sum()).collect();
    let cut = |s: f64, e: f64| &samples[((s * RATE as f64) as usize).min(samples.len())..((e * RATE as f64) as usize).min(samples.len())];
    let cent: Vec<Option<Vec<f32>>> = (0..nh)
        .map(|k| {
            let mut x = Vec::new();
            for h in hyp.iter().filter(|h| h.2 == k) {
                if x.len() > 60 * RATE {
                    break;
                }
                x.extend_from_slice(cut(h.0, h.1));
            }
            embed(ex, &x)
        })
        .collect();
    let big: Vec<usize> = (0..nh).filter(|&k| secs[k] >= min_s && cent[k].is_some()).collect();
    let target: Vec<usize> = (0..nh)
        .map(|k| {
            if big.contains(&k) || big.is_empty() {
                return k;
            }
            // nearest large cluster by the small cluster's own centroid, or by each segment if none
            cent[k].as_ref().map_or(big[0], |c| *big.iter().max_by(|a, b| cos(c, cent[**a].as_ref().unwrap()).total_cmp(&cos(c, cent[**b].as_ref().unwrap()))).unwrap())
        })
        .collect();
    let mut order: Vec<usize> = Vec::new();
    let mut out: Vec<(f64, f64, usize)> = hyp
        .into_iter()
        .map(|(s, e, k)| {
            let t = target[k];
            let i = order.iter().position(|&o| o == t).unwrap_or_else(|| {
                order.push(t);
                order.len() - 1
            });
            (s, e, i)
        })
        .collect();
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

/// Real audio without ground truth: per-cluster speech time and turns, presence per 10-minute window
/// (label stability), short turns, overlap, and how often one of Folio's VAD utterances spans two
/// clusters (each with at least 0.5 s inside it).
#[allow(clippy::too_many_arguments)]
fn unscored(wav_path: &str, emb: &str, thr: f32, threads: i32, samples: &[f32], hyp: &[(f64, f64, usize)], n: i32, load_ms: u128, run_ms: u128, peak: f64) {
    let dur = samples.len() as f64 / RATE as f64;
    let nh = hyp.iter().map(|h| h.2 + 1).max().unwrap_or(0);
    let nf = (dur * FPS) as usize + 1;
    let mut cnt = vec![0u8; nf];
    let mut lab = vec![0u64; nf];
    for &(s, e, k) in hyp {
        for f in ((s * FPS) as usize)..((e * FPS) as usize).min(nf) {
            cnt[f] += 1;
            lab[f] |= 1 << k.min(63);
        }
    }
    let speech = cnt.iter().filter(|&&c| c > 0).count() as f64 / FPS;
    let overlap = cnt.iter().filter(|&&c| c > 1).count() as f64 / FPS;
    let windows = (dur / 600.0).ceil() as usize;
    let mut clusters = Vec::new();
    for k in 0..nh {
        let t: Vec<&(f64, f64, usize)> = hyp.iter().filter(|h| h.2 == k).collect();
        let secs: f64 = t.iter().map(|h| h.1 - h.0).sum();
        let pres: String = (0..windows)
            .map(|w| {
                let s: f64 = t.iter().map(|h| (h.1.min((w + 1) as f64 * 600.0) - h.0.max(w as f64 * 600.0)).max(0.0)).sum();
                format!("{s:.0}")
            })
            .collect::<Vec<_>>()
            .join(",");
        clusters.push(format!("{{\"k\":{k},\"secs\":{secs:.0},\"turns\":{},\"first\":{:.0},\"last\":{:.0},\"per10min\":[{pres}]}}", t.len(), t.first().map_or(0.0, |h| h.0), t.last().map_or(0.0, |h| h.1)));
    }
    let lens: Vec<f64> = hyp.iter().map(|h| h.1 - h.0).collect();
    let short = lens.iter().filter(|&&l| l < 1.5).count();
    let mut tr = Track::new(0);
    let mut utts: Vec<(f64, f64)> = tr.feed(samples, |_| true).iter().map(|u| (u.start_ms as f64 / 1000.0, u.end_ms as f64 / 1000.0)).collect();
    if let Some(u) = tr.flush() {
        utts.push((u.start_ms as f64 / 1000.0, u.end_ms as f64 / 1000.0));
    }
    let (mut mixed, mut mixed_secs, mut utt_secs) = (0, 0.0, 0.0);
    for &(s, e) in &utts {
        let mut per = vec![0u32; nh];
        for f in ((s * FPS) as usize)..((e * FPS) as usize).min(nf) {
            for (k, c) in per.iter_mut().enumerate() {
                *c += (lab[f] >> k & 1) as u32;
            }
        }
        utt_secs += e - s;
        if per.iter().filter(|&&c| c >= 50).count() >= 2 {
            mixed += 1;
            mixed_secs += e - s;
        }
    }
    println!(
        "{{\"wav\":\"{}\",\"emb\":\"{}\",\"thr\":{thr},\"threads\":{threads},\"dur_s\":{dur:.1},\"hyp_spk\":{n},\"segments\":{},\"short_lt1_5s\":{short},\"speech_s\":{speech:.0},\"overlap_s\":{overlap:.0},\"utt_n\":{},\"utt_mixed\":{mixed},\"utt_mixed_share_time\":{:.1},\"load_ms\":{load_ms},\"run_ms\":{run_ms},\"rtf\":{:.4},\"peak_ws_mb\":{peak:.0},\"clusters\":[{}]}}",
        Path::new(wav_path).file_name().unwrap().to_string_lossy(),
        Path::new(emb).file_name().unwrap().to_string_lossy(),
        hyp.len(),
        utts.len(),
        100.0 * mixed_secs / utt_secs.max(1e-9),
        run_ms as f64 / 1000.0 / dur,
        clusters.join(",")
    );
}

/// For each ref speaker, the hyp speaker it maps to (one-to-one), maximising total co-occurrence.
fn best_map(co: &[Vec<u64>], nh: usize) -> Vec<Option<usize>> {
    let nr = co.len();
    let states = 1usize << nh;
    // dp[r][mask] = best score assigning refs r.. with hyps in mask used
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
