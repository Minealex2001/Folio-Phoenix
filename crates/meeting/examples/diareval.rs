//! Speaker separation on REAL recordings with human reference (docs/INVESTIGACION_DIARIZACION.md,
//! «Grabaciones reales»). Not part of the app. Public corpora only (AMI, VoxConverse): never a recording
//! of the owner.
//!
//!   hyp folio <wav> <segmentation.onnx> <campplus.onnx> <threads> <out.rttm> [expected]
//!       the engine Folio used until 2026-12-16: sherpa-onnx (pyannote segmentation 3.0 + CAM++) in
//!       20-minute blocks and Folio's own grouping (`speakers::diarize`, the same code as the worker).
//!   hyp speakrs <wav> <models_dir> <out_prefix>
//!       pyannote community-1 through speakrs (native CPU): writes `<out_prefix>.rttm` (with overlap) and
//!       `<out_prefix>.excl.rttm` (one speaker at a time, what each transcript line can show).
//!   hyp folio-new <wav> <models_dir> <threads> <out.rttm> [expected]
//!       the new default path through Folio's library (`speakers::diarize_whole`) with the speakrs engine.
//!   hyp folio-c1 <wav> <models_dir> <out.rttm>
//!       community-1 through Folio's library as the worker runs it (`speakers::separate` with
//!       `community1::Community1`: passes of up to 2 h joined by voice print, exclusive turns).
//!       `DIAR_PASS_MIN=<minutes>` shortens the passes to measure the joining on real meetings.
//!   exclusive <in.rttm> <out.rttm>
//!       one speaker at a time, as `speakers::plan_line` reads turns: in overlap the speaker who had the
//!       floor keeps it (to compare the block engine's output with community-1's exclusive output).
//!   score <ref.rttm> <uem|-> <hyp.rttm> <collar_s>
//!       one JSON line: DER (miss, false alarm, confusion), speakers in the reference and found, splits and
//!       merges (same rules as `diarbench`). Overlapped speech is scored; the UEM limits the scored time.
//!
//! `hyp` prints one JSON line with the wall time and the peak memory of the process (Linux, `VmHWM`).
//! Audio: 16 kHz mono WAV (any WAV `folio_meeting::wav` reads is resampled).

use std::path::Path;
use std::time::Instant;

use folio_meeting::speakers::{self, Diarizer};
use folio_meeting::wav;

const RATE: usize = 16_000;
const FPS: f64 = 100.0;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    match (a.first().map(String::as_str), a.get(1).map(String::as_str)) {
        (Some("hyp"), Some("folio")) => hyp_folio(&a[2], &a[3], &a[4], a[5].parse().unwrap(), &a[6], a.get(7).and_then(|v| v.parse().ok())),
        (Some("hyp"), Some("speakrs")) => hyp_speakrs(&a[2], &a[3], &a[4]),
        (Some("hyp"), Some("folio-c1")) => hyp_folio_c1(&a[2], &a[3], &a[4]),
        (Some("exclusive"), _) => exclusive(&a[1], &a[2]),
        (Some("score"), _) => score(&a[1], &a[2], &a[3], a[4].parse().unwrap()),
        _ => eprintln!("see the header of examples/diareval.rs"),
    }
}

fn load(p: &str) -> Vec<f32> {
    wav::read(Path::new(p)).unwrap().mono_at(RATE as u32)
}

fn peak_mb() -> f64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| s.lines().find(|l| l.starts_with("VmHWM:")).and_then(|l| l.split_whitespace().nth(1)?.parse::<f64>().ok()))
        .map_or(-1.0, |kb| kb / 1024.0)
}

fn id_of(p: &str) -> String {
    Path::new(p).file_stem().unwrap().to_string_lossy().split('.').next().unwrap().to_string()
}

fn write_rttm(path: &str, file: &str, turns: &[(f64, f64, String)]) {
    let mut s = String::new();
    for (a, b, k) in turns {
        if b > a {
            s += &format!("SPEAKER {file} 1 {a:.3} {:.3} <NA> <NA> {k} <NA> <NA>\n", b - a);
        }
    }
    std::fs::write(path, s).unwrap();
}

fn report(engine: &str, wav: &str, dur: f64, wall: f64, n: usize) {
    println!("{{\"engine\":\"{engine}\",\"file\":\"{}\",\"dur_min\":{:.1},\"wall_s\":{wall:.1},\"rtf\":{:.3},\"peak_mb\":{:.0},\"speakers\":{n}}}", id_of(wav), dur / 60.0, wall / dur, peak_mb());
}

// ---------------------------------------------------------------- the engines

mod sherpa_engine {
    use folio_meeting::speakers::Diarizer;
    use sherpa_onnx::*;

    /// The worker's sherpa diarizer (crates/meeting-worker/src/main.rs, `diar`), same threshold.
    pub struct Sherpa {
        pub sd: OfflineSpeakerDiarization,
        pub ex: SpeakerEmbeddingExtractor,
    }

    impl Sherpa {
        pub fn new(seg: &str, emb: &str, threads: i32) -> Sherpa {
            let mut cfg = OfflineSpeakerDiarizationConfig::default();
            cfg.segmentation.pyannote.model = Some(seg.into());
            cfg.segmentation.num_threads = threads;
            cfg.segmentation.provider = Some("cpu".into());
            cfg.embedding.model = Some(emb.into());
            cfg.embedding.num_threads = threads;
            cfg.embedding.provider = Some("cpu".into());
            cfg.clustering.threshold = std::env::var("FOLIO_DIAR_THRESHOLD").ok().and_then(|v| v.parse().ok()).unwrap_or(0.5);
            let sd = OfflineSpeakerDiarization::create(&cfg).expect("diarizer");
            let ex = SpeakerEmbeddingExtractor::create(&SpeakerEmbeddingExtractorConfig { model: Some(emb.into()), num_threads: threads, provider: Some("cpu".into()), ..Default::default() }).expect("extractor");
            Sherpa { sd, ex }
        }
    }

    impl Diarizer for Sherpa {
        fn turns(&mut self, x: &[f32], progress: &mut dyn FnMut(f32)) -> Result<Vec<(f32, f32, usize)>, String> {
            let r = self.sd.process_with_callback(x, |a, b| progress(a as f32 / b.max(1) as f32)).ok_or("process")?;
            Ok(r.sort_by_start_time().iter().map(|s| (s.start, s.end, s.speaker.max(0) as usize)).collect())
        }
        fn embed(&mut self, x: &[f32]) -> Option<Vec<f32>> {
            let s = self.ex.create_stream()?;
            s.accept_waveform(16_000, x);
            s.input_finished();
            if !self.ex.is_ready(&s) {
                return None;
            }
            self.ex.compute(&s)
        }
    }
}

fn hyp_folio(wav_path: &str, seg: &str, emb: &str, threads: i32, out: &str, expected: Option<usize>) {
    let x = load(wav_path);
    let dur = x.len() as f64 / RATE as f64;
    let t0 = Instant::now();
    let mut d: Box<dyn Diarizer> = Box::new(sherpa_engine::Sherpa::new(seg, emb, threads));
    let mut read = |a: i64, b: i64| x[((a as usize) * 16).min(x.len())..((b as usize) * 16).min(x.len())].to_vec();
    let (turns, _stats) = speakers::diarize(d.as_mut(), (dur * 1000.0) as i64, speakers::BLOCK_MS, expected, &speakers::Tuning::default(), &mut read, &mut |_| {}).expect("diarize");
    let wall = t0.elapsed().as_secs_f64();
    let n = turns.iter().map(|t| t.spk + 1).max().unwrap_or(0);
    let rows: Vec<(f64, f64, String)> = turns.iter().map(|t| (t.start_ms as f64 / 1000.0, t.end_ms as f64 / 1000.0, format!("S{}", t.spk))).collect();
    write_rttm(out, &id_of(wav_path), &rows);
    report("folio-sherpa", wav_path, dur, wall, n);
}

fn hyp_speakrs(wav_path: &str, models: &str, out: &str) {
    use speakrs::{ExecutionMode, OwnedDiarizationPipeline};
    let x = load(wav_path);
    let dur = x.len() as f64 / RATE as f64;
    let t0 = Instant::now();
    let mut p = OwnedDiarizationPipeline::from_dir(models, ExecutionMode::Cpu).expect("speakrs models");
    let r = p.run(&x).expect("speakrs run");
    let wall = t0.elapsed().as_secs_f64();
    let rows = |segs: &[speakrs::segment::Segment]| segs.iter().map(|s| (s.start, s.end, s.speaker.clone())).collect::<Vec<_>>();
    let id = id_of(wav_path);
    write_rttm(&format!("{out}.rttm"), &id, &rows(&r.segments));
    write_rttm(&format!("{out}.excl.rttm"), &id, &rows(&r.exclusive_segments));
    let mut names: Vec<&str> = r.segments.iter().map(|s| s.speaker.as_str()).collect();
    names.sort();
    names.dedup();
    report("speakrs", wav_path, dur, wall, names.len());
}

fn hyp_folio_c1(wav_path: &str, models: &str, out: &str) {
    let x = load(wav_path);
    let dur = x.len() as f64 / RATE as f64;
    let pass = std::env::var("DIAR_PASS_MIN").ok().and_then(|v| v.parse::<i64>().ok()).map_or(speakers::WHOLE_MS, |m| m * 60_000);
    let t0 = Instant::now();
    let mut d = folio_meeting::community1::Community1::load(Path::new(models)).expect("models");
    let mut read = |a: i64, b: i64| x[((a as usize) * 16).min(x.len())..((b as usize) * 16).min(x.len())].to_vec();
    let sep = speakers::separate_whole(&mut d, (dur * 1000.0) as i64, pass, &mut read, &mut |_| {}).expect("separate");
    let wall = t0.elapsed().as_secs_f64();
    let rows: Vec<(f64, f64, String)> = sep.turns.iter().map(|t| (t.start_ms as f64 / 1000.0, t.end_ms as f64 / 1000.0, format!("S{}", t.spk))).collect();
    write_rttm(out, &id_of(wav_path), &rows);
    eprintln!("{}", sep.stats);
    report("folio-community1", wav_path, dur, wall, sep.stats.speakers);
}

fn exclusive(inp: &str, out: &str) {
    let segs = read_rttm(inp);
    let end = segs.iter().map(|s| s.1).fold(0.0, f64::max);
    let nf = (end * FPS) as usize + 2;
    let (m, names) = masks(&segs, nf);
    let mut lab: Vec<Option<usize>> = vec![None; nf];
    for f in 0..nf {
        let prev = if f > 0 { lab[f - 1] } else { None };
        lab[f] = if prev.is_some_and(|p| m[f].contains(&p)) { prev } else { m[f].first().copied() };
    }
    let mut rows: Vec<(f64, f64, String)> = Vec::new();
    let mut f = 0;
    while f < nf {
        let Some(k) = lab[f] else {
            f += 1;
            continue;
        };
        let s = f;
        while f < nf && lab[f] == Some(k) {
            f += 1;
        }
        rows.push((s as f64 / FPS, f as f64 / FPS, names[k].clone()));
    }
    let file = std::fs::read_to_string(inp).unwrap().split_whitespace().nth(1).unwrap_or("x").to_string();
    write_rttm(out, &file, &rows);
}

// ---------------------------------------------------------------- scoring

fn read_rttm(p: &str) -> Vec<(f64, f64, String)> {
    std::fs::read_to_string(p)
        .unwrap()
        .lines()
        .filter(|l| l.starts_with("SPEAKER"))
        .map(|l| {
            let v: Vec<&str> = l.split_whitespace().collect();
            let (s, d): (f64, f64) = (v[3].parse().unwrap(), v[4].parse().unwrap());
            (s, s + d, v[7].to_string())
        })
        .collect()
}

/// Scored intervals: the UEM (`file 1 start end` lines), or the whole reference span.
fn read_uem(p: &str, refs: &[(f64, f64, String)]) -> Vec<(f64, f64)> {
    if p == "-" {
        let end = refs.iter().map(|r| r.1).fold(0.0, f64::max);
        return vec![(0.0, end)];
    }
    std::fs::read_to_string(p)
        .unwrap()
        .lines()
        .filter_map(|l| {
            let v: Vec<&str> = l.split_whitespace().collect();
            (v.len() >= 4).then(|| (v[2].parse().unwrap(), v[3].parse().unwrap()))
        })
        .collect()
}

fn masks(segs: &[(f64, f64, String)], nf: usize) -> (Vec<Vec<usize>>, Vec<String>) {
    let mut names: Vec<String> = Vec::new();
    let mut m: Vec<Vec<usize>> = vec![Vec::new(); nf];
    for (s, e, k) in segs {
        let i = names.iter().position(|n| n == k).unwrap_or_else(|| {
            names.push(k.clone());
            names.len() - 1
        });
        for f in ((s * FPS).round() as usize)..((e * FPS).round() as usize).min(nf) {
            if !m[f].contains(&i) {
                m[f].push(i);
            }
        }
    }
    (m, names)
}

/// Maximum-weight one-to-one assignment (Hungarian algorithm on `-w`), rows = reference speakers.
fn assign(w: &[Vec<f64>]) -> Vec<Option<usize>> {
    let nr = w.len();
    let nh = w.first().map_or(0, |r| r.len());
    let n = nr.max(nh);
    if n == 0 {
        return vec![None; nr];
    }
    let maxw = w.iter().flatten().cloned().fold(0.0, f64::max);
    let cost = |i: usize, j: usize| if i < nr && j < nh { maxw - w[i][j] } else { maxw };
    // e-maxx formulation, 1-based
    let (mut u, mut v, mut p, mut way) = (vec![0.0; n + 1], vec![0.0; n + 1], vec![0usize; n + 1], vec![0usize; n + 1]);
    for i in 1..=n {
        p[0] = i;
        let mut j0 = 0;
        let mut minv = vec![f64::INFINITY; n + 1];
        let mut used = vec![false; n + 1];
        loop {
            used[j0] = true;
            let (i0, mut delta, mut j1) = (p[j0], f64::INFINITY, 0);
            for j in 1..=n {
                if !used[j] {
                    let cur = cost(i0 - 1, j - 1) - u[i0] - v[j];
                    if cur < minv[j] {
                        minv[j] = cur;
                        way[j] = j0;
                    }
                    if minv[j] < delta {
                        delta = minv[j];
                        j1 = j;
                    }
                }
            }
            for j in 0..=n {
                if used[j] {
                    u[p[j]] += delta;
                    v[j] -= delta;
                } else {
                    minv[j] -= delta;
                }
            }
            j0 = j1;
            if p[j0] == 0 {
                break;
            }
        }
        loop {
            let j1 = way[j0];
            p[j0] = p[j1];
            j0 = j1;
            if j0 == 0 {
                break;
            }
        }
    }
    let mut out = vec![None; nr];
    for j in 1..=n {
        if p[j] >= 1 && p[j] - 1 < nr && j - 1 < nh && w[p[j] - 1][j - 1] > 0.0 {
            out[p[j] - 1] = Some(j - 1);
        }
    }
    out
}

fn score(ref_path: &str, uem_path: &str, hyp_path: &str, collar: f64) {
    let refs = read_rttm(ref_path);
    let hyps = read_rttm(hyp_path);
    let uem = read_uem(uem_path, &refs);
    let end = refs.iter().chain(&hyps).map(|r| r.1).fold(0.0, f64::max).max(uem.iter().map(|u| u.1).fold(0.0, f64::max));
    let nf = (end * FPS) as usize + 2;
    let mut scored = vec![false; nf];
    for &(s, e) in &uem {
        for f in ((s * FPS).round() as usize)..((e * FPS).round() as usize).min(nf) {
            scored[f] = true;
        }
    }
    // no-score zone of ±collar around every reference boundary (md-eval)
    if collar > 0.0 {
        for (s, e, _) in &refs {
            for b in [*s, *e] {
                let (a, z) = (((b - collar) * FPS).round().max(0.0) as usize, (((b + collar) * FPS).round() as usize).min(nf));
                for f in scored.iter_mut().take(z).skip(a) {
                    *f = false;
                }
            }
        }
    }
    let (rm, rn) = masks(&refs, nf);
    let (hm, hn) = masks(&hyps, nf);
    let (nr, nh) = (rn.len(), hn.len());
    let mut co = vec![vec![0.0; nh]; nr];
    let (mut rtime, mut htime) = (vec![0.0; nr], vec![0.0; nh]);
    for f in (0..nf).filter(|&f| scored[f]) {
        for &r in &rm[f] {
            rtime[r] += 1.0;
            for &h in &hm[f] {
                co[r][h] += 1.0;
            }
        }
        for &h in &hm[f] {
            htime[h] += 1.0;
        }
    }
    let map = assign(&co);
    let (mut tot, mut miss, mut fa, mut conf) = (0.0, 0.0, 0.0, 0.0);
    for f in (0..nf).filter(|&f| scored[f]) {
        let (r, h) = (rm[f].len() as f64, hm[f].len() as f64);
        let hit = rm[f].iter().filter(|&&k| map[k].is_some_and(|m| hm[f].contains(&m))).count() as f64;
        tot += r;
        miss += (r - h).max(0.0);
        fa += (h - r).max(0.0);
        conf += r.min(h) - hit;
    }
    let p = |x: f64| 100.0 * x / tot.max(1.0);
    let holds = |r: usize, h: usize, part: f64| co[r][h] >= (part * rtime[r]).max(3.0 * FPS);
    let mut splits = 0;
    for r in 0..nr {
        let own = (0..nh).filter(|&h| holds(r, h, 0.15) && co[r][h] * 2.0 >= htime[h]).count();
        splits += own.saturating_sub(1);
    }
    let mut merges = 0;
    for h in 0..nh {
        merges += (0..nr).filter(|&r| holds(r, h, 0.3)).count().saturating_sub(1);
    }
    // speakers that matter: at least 2 % of the scored speech (or 15 s), on each side
    let speech: f64 = rtime.iter().sum();
    let big = |t: &[f64]| t.iter().filter(|&&x| x >= (0.02 * speech).min(15.0 * FPS)).count();
    println!(
        "{{\"ref\":\"{}\",\"hyp\":\"{}\",\"collar\":{collar},\"der\":{:.2},\"miss\":{:.2},\"fa\":{:.2},\"conf\":{:.2},\"ref_spk\":{nr},\"hyp_spk\":{nh},\"ref_big\":{},\"hyp_big\":{},\"splits\":{splits},\"merges\":{merges},\"scored_min\":{:.1}}}",
        id_of(ref_path),
        Path::new(hyp_path).file_name().unwrap().to_string_lossy(),
        p(miss + fa + conf),
        p(miss),
        p(fa),
        p(conf),
        big(&rtime),
        big(&htime),
        scored.iter().filter(|&&s| s).count() as f64 / FPS / 60.0
    );
}
