//! Benchmark one (model, wav, mode) combination in a fresh process; prints one JSON line.
//! bench --model m.bin --wav a.wav [--ref a.txt] --lang es --mode stream|fixed30|fixed10 [--speed 1] [--threads N] [--gpu]
use folio_audio::wer::{self, Lang};
use folio_audio::*;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[cfg(windows)]
#[link(name = "winmm")]
extern "system" {
    fn timeBeginPeriod(p: u32) -> u32;
}

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

fn pct(v: &mut Vec<f64>, p: f64) -> f64 {
    if v.is_empty() {
        return f64::NAN;
    }
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[((v.len() - 1) as f64 * p).round() as usize]
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let model = arg(&args, "--model").unwrap();
    let wav = arg(&args, "--wav").unwrap();
    let lang_s = arg(&args, "--lang").unwrap_or("en".into());
    let mode = arg(&args, "--mode").unwrap_or("stream".into());
    let speed: f32 = arg(&args, "--speed").and_then(|s| s.parse().ok()).unwrap_or(1.0);
    let threads: usize = arg(&args, "--threads").and_then(|s| s.parse().ok()).unwrap_or(0);
    let gpu = args.iter().any(|a| a == "--gpu");
    let lang = if lang_s == "es" { Lang::Es } else { Lang::En };
    let reference = arg(&args, "--ref").map(|p| std::fs::read_to_string(p).unwrap());

    let mem0 = procstats::memory().1;
    let t_load = Instant::now();
    let mut ec = EngineConfig::new(&model);
    ec.threads = threads;
    ec.use_gpu = gpu;
    let engine = Engine::load(ec)?;
    let load_ms = t_load.elapsed().as_secs_f64() * 1000.0;
    let mem_loaded = procstats::memory().1;

    // UI-thread stand-in: ticks every 16 ms, records lateness.
    #[cfg(windows)]
    unsafe {
        timeBeginPeriod(1);
    }
    // idle baseline for the ticker (timer jitter of the machine itself)
    let (base_max, base_late) = {
        let mut last = Instant::now();
        let end = last + Duration::from_secs(4);
        let (mut mx, mut late_n) = (0i64, 0u64);
        while Instant::now() < end {
            std::thread::sleep(Duration::from_millis(16));
            let now = Instant::now();
            let late = (now.duration_since(last).as_micros() as i64 - 16_000).max(0);
            last = now;
            mx = mx.max(late);
            if late > 8_000 {
                late_n += 1;
            }
        }
        (mx as f64 / 1000.0, late_n)
    };
    let run = Arc::new(AtomicBool::new(true));
    let max_late_us = Arc::new(AtomicU64::new(0));
    let ticks = Arc::new(AtomicU64::new(0));
    let late_over_8ms = Arc::new(AtomicU64::new(0));
    let (r2, m2, t2, o2) = (run.clone(), max_late_us.clone(), ticks.clone(), late_over_8ms.clone());
    let ticker = std::thread::spawn(move || {
        let mut last = Instant::now();
        while r2.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(16));
            let now = Instant::now();
            let late = now.duration_since(last).as_micros() as i64 - 16_000;
            last = now;
            let late = late.max(0) as u64;
            m2.fetch_max(late, Ordering::Relaxed);
            if late > 8_000 {
                o2.fetch_add(1, Ordering::Relaxed);
            }
            t2.fetch_add(1, Ordering::Relaxed);
        }
    });

    let audio = wavio::read_wav_16k(std::path::Path::new(&wav))?;
    let audio_s = audio.len() as f64 / 16000.0;
    let cpu0 = procstats::cpu_seconds();
    let t0 = Instant::now();
    let (text, extra): (String, serde_like::Extra);
    if mode == "stream" {
        let mut cfg = SessionConfig::new(SourceConfig::File { path: wav.clone().into(), speed });
        cfg.engine = Some(engine.clone());
        cfg.language = if lang_s == "auto" { None } else { Some(lang_s.clone()) };
        let (session, events) = Session::start(cfg)?;
        let mut first_partial_wall = None;
        let mut partial_count = 0;
        for ev in events.iter() {
            match ev {
                Event::Partial { .. } => {
                    partial_count += 1;
                    if first_partial_wall.is_none() {
                        first_partial_wall = Some(t0.elapsed().as_secs_f64());
                    }
                }
                Event::Stopped => break,
                _ => {}
            }
        }
        let t = session.wait();
        let mut lat: Vec<f64> = t.segments.iter().map(|s| s.latency_ms).collect();
        let mut fp = t.first_partial_ms.clone();
        extra = serde_like::Extra {
            segments: t.segments.len(),
            lat_p50: pct(&mut lat, 0.5),
            lat_p95: pct(&mut lat, 0.95),
            lat_max: pct(&mut lat, 1.0),
            first_partial_global_s: first_partial_wall.unwrap_or(f64::NAN),
            first_partial_seg_p50: pct(&mut fp, 0.5),
            partials: partial_count,
            infer_s: t.stats.infer_ms_total / 1000.0,
        };
        text = t.text;
    } else {
        let n = if mode == "fixed10" { 10 } else { 30 };
        let (tx, ms) = naive::transcribe_fixed(&engine, &audio, n, if lang_s == "auto" { None } else { Some(&lang_s) });
        extra = serde_like::Extra { infer_s: ms / 1000.0, ..Default::default() };
        text = tx;
    }
    let wall = t0.elapsed().as_secs_f64();
    let cpu = procstats::cpu_seconds() - cpu0;
    run.store(false, Ordering::Relaxed);
    ticker.join().unwrap();
    let (peak, _) = procstats::memory();
    let w = reference.as_ref().map(|r| wer::wer(r, &text, lang));
    let threads_n = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1) as f64;
    let q = |s: &str| s.replace('\\', "\\\\").replace('"', "'").replace('\n', " ");
    let line = format!(
        "{{\"model\":\"{}\",\"wav\":\"{}\",\"mode\":\"{}\",\"speed\":{},\"gpu\":{},\"audio_s\":{:.1},\"wall_s\":{:.2},\"rtf_infer\":{:.3},\"rtf_wall\":{:.3},\"load_ms\":{:.0},\"peak_rss_mb\":{:.0},\"rss_after_load_mb\":{:.0},\"rss_before_mb\":{:.0},\"cpu_pct_of_machine\":{:.1},\"cpu_cores_busy\":{:.2},\"segments\":{},\"lat_p50_ms\":{:.0},\"lat_p95_ms\":{:.0},\"lat_max_ms\":{:.0},\"first_partial_s\":{:.2},\"first_partial_seg_p50_ms\":{:.0},\"partials\":{},\"tick_idle_max_late_ms\":{:.1},\"tick_idle_late_gt8ms\":{},\"tick_max_late_ms\":{:.1},\"ticks\":{},\"ticks_late_gt8ms\":{},\"wer\":{},\"errors\":{},\"ref_words\":{},\"text\":\"{}\"}}",
        engine.info.model, wav.rsplit(['\\', '/']).next().unwrap(), mode, speed, engine.info.gpu, audio_s, wall,
        extra.infer_s / audio_s, wall / audio_s, load_ms, peak as f64 / 1048576.0, mem_loaded as f64 / 1048576.0, mem0 as f64 / 1048576.0,
        cpu / wall / threads_n * 100.0, cpu / wall, extra.segments, extra.lat_p50, extra.lat_p95, extra.lat_max,
        extra.first_partial_global_s, extra.first_partial_seg_p50, extra.partials,
        base_max, base_late, max_late_us.load(Ordering::Relaxed) as f64 / 1000.0, ticks.load(Ordering::Relaxed), late_over_8ms.load(Ordering::Relaxed),
        w.as_ref().map_or("null".into(), |w| format!("{:.4}", w.wer())), w.as_ref().map_or(0, |w| w.errors()), w.as_ref().map_or(0, |w| w.ref_words), q(&text)
    );
    println!("{}", line.replace("NaN", "null").replace("inf", "null"));
    Ok(())
}

mod serde_like {
    #[derive(Default)]
    pub struct Extra {
        pub segments: usize,
        pub lat_p50: f64,
        pub lat_p95: f64,
        pub lat_max: f64,
        pub first_partial_global_s: f64,
        pub first_partial_seg_p50: f64,
        pub partials: usize,
        pub infer_s: f64,
    }
}
