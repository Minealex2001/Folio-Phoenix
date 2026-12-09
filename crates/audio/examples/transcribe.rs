//! CLI: transcribe --devices | --file x.wav [--speed N] | --live --seconds N   [--model path] [--lang es|en|auto]
use folio_audio::*;
use std::path::PathBuf;
use std::time::Duration;

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

fn default_model() -> PathBuf {
    let base = std::env::var("FOLIO_MODELS").unwrap_or_else(|_| format!("{}\\FolioDev\\models", std::env::var("LOCALAPPDATA").unwrap_or_default()));
    PathBuf::from(base).join("ggml-small-q5_1.bin")
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--devices") {
        for d in list_devices()? {
            println!(
                "{:6} {} {:<50} {} Hz {}ch {}  id={}",
                format!("{:?}", d.kind),
                if d.is_default { "*" } else { " " },
                d.name,
                d.sample_rate,
                d.channels,
                d.sample_format,
                d.id
            );
        }
        println!("(Output devices can be captured as loopback; * = default)");
        return Ok(());
    }
    if args.iter().any(|a| a == "--probe") {
        let secs: f32 = arg(&args, "--seconds").and_then(|s| s.parse().ok()).unwrap_or(5.0);
        for (lb, name) in [(false, "mic"), (true, "loopback")] {
            match capture::probe(&DeviceSel::Default, lb, secs) {
                Ok(r) => println!("{name}: {r:#?}"),
                Err(e) => println!("{name}: ERROR {e}"),
            }
        }
        return Ok(());
    }
    let model = arg(&args, "--model").map(PathBuf::from).unwrap_or_else(default_model);
    let lang = arg(&args, "--lang").filter(|l| l != "auto");
    let source = if let Some(f) = arg(&args, "--file") {
        SourceConfig::File { path: f.into(), speed: arg(&args, "--speed").and_then(|s| s.parse().ok()).unwrap_or(1.0) }
    } else if args.iter().any(|a| a == "--live") {
        let sel = |n: &str| arg(&args, n).map(DeviceSel::Named).unwrap_or(DeviceSel::Default);
        SourceConfig::Live {
            mic: if args.iter().any(|a| a == "--no-mic") { None } else { Some(sel("--mic")) },
            loopback: if args.iter().any(|a| a == "--no-loopback") { None } else { Some(sel("--loopback")) },
        }
    } else {
        eprintln!("usage: transcribe --devices | --probe [--seconds N] | --file x.wav [--speed N] | --live --seconds N [--mic name] [--loopback name] [--no-mic] [--no-loopback] [--model m.bin] [--lang es]");
        return Ok(());
    };
    let live = matches!(source, SourceConfig::Live { .. });
    let seconds: u64 = arg(&args, "--seconds").and_then(|s| s.parse().ok()).unwrap_or(10);

    let mut cfg = SessionConfig::new(source);
    cfg.model_path = Some(model);
    cfg.language = lang;
    eprintln!("loading model...");
    let (session, events) = Session::start(cfg)?;
    let deadline = std::time::Instant::now() + Duration::from_secs(seconds);
    let mut session = Some(session);
    let mut max_level = 0f32;
    loop {
        match events.recv_timeout(Duration::from_millis(100)) {
            Ok(Event::Started { engine, sources }) => {
                eprintln!("engine: {} load {:.0} ms, {} threads, gpu={}", engine.model, engine.load_ms, engine.threads, engine.gpu);
                for s in sources {
                    eprintln!("source: {s:?}");
                }
            }
            Ok(Event::Partial { text, .. }) => print!("\r... {:<110}", text.chars().take(110).collect::<String>()),
            Ok(Event::Final(s)) => println!("\r[{:7.2} - {:7.2}] {}  ({:.0} ms after end of speech, infer {:.0} ms)", s.start_s, s.end_s, s.text, s.latency_ms, s.infer_ms),
            Ok(Event::SpeechStart { .. }) => {}
            Ok(Event::Level { mic, system, .. }) => max_level = max_level.max(mic).max(system),
            Ok(Event::Stats(_)) => {}
            Ok(Event::Error { message, fatal }) => eprintln!("error (fatal={fatal}): {message}"),
            Ok(Event::Stopped) => break,
            Err(_) => {}
        }
        if live && std::time::Instant::now() > deadline {
            if let Some(s) = session.take() {
                let t = s.stop();
                println!("\n--- full transcript ---\n{}\n(max level {:.4})", t.text, max_level);
                return Ok(());
            }
        }
    }
    let t = session.take().unwrap().wait();
    println!("\n--- full transcript ---\n{}", t.text);
    println!("{:#?}", t.stats);
    Ok(())
}
