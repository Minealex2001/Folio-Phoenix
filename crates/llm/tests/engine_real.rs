//! The embedded engine for real: the worker, the official llama-server and two small official models.
//! Ignored by default (it downloads ~1.1 GB and needs `./x.ps1 llm` or tools/llama/fetch.sh first). Only
//! synthetic prompts. Run:
//!
//! ```text
//! FOLIO_LLM_WORKER=<target>/release/folio-llm-worker[.exe]   FOLIO_LLAMA_DIR=<target>/release/llama
//! FOLIO_TEST_MODELS_DIR=<a temporary folder>                  (FOLIO_TEST_GPU_LAYERS=0 for the processor)
//! cargo test -p folio-llm --test engine_real -- --ignored --nocapture --test-threads=1
//! ```
//! `real_download` fetches Qwen3.5-0.8B Q8_0 and EmbeddingGemma 2 Q8_0 (catalogue, checked) into
//! `<FOLIO_TEST_MODELS_DIR>/llm`; `real_engine` loads, streams, cancels, embeds, unloads when idle and checks
//! that llama-server dies with a killed worker. Timings are printed.

use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use folio_llm::catalog::{self, ModelSpec};
use folio_llm::download::{self, DlState, Download, OnDisk};
use folio_llm::engine::{Engine, EngineChat, EngineEmbedder, EnginePaths, LoadOptions, Slot};
use folio_llm::hardware::{Machine, recommend};
use folio_llm::{CancelToken, ChatEvent, ChatProvider, ChatRequest, Embedder, ErrorKind, Message};

fn models_dir() -> PathBuf {
    download::dir(&PathBuf::from(std::env::var_os("FOLIO_TEST_MODELS_DIR").expect("FOLIO_TEST_MODELS_DIR")))
}

fn chat_model() -> &'static ModelSpec {
    catalog::get(catalog::TINY_CHAT)
}

fn embed_model() -> &'static ModelSpec {
    catalog::get(catalog::DEFAULT_EMBED)
}

fn wait(d: &Download) -> DlState {
    let t = Instant::now();
    let mut last = 0;
    while !d.finished() {
        std::thread::sleep(Duration::from_millis(500));
        let (done, total) = d.progress();
        if done / 100_000_000 != last {
            last = done / 100_000_000;
            eprintln!("  {}: {} / {} MB", d.model.file, done / 1_000_000, total / 1_000_000);
        }
        assert!(t.elapsed() < Duration::from_secs(3600));
    }
    d.state()
}

#[test]
#[ignore]
fn real_download() {
    let dir = models_dir();
    // the embedding model: paused half way, then resumed with Range
    let e = embed_model();
    if download::on_disk(&dir, e) != OnDisk::Ready {
        let _ = download::delete(&dir, e);
        let t = Instant::now();
        let mut d = Download::start(&dir, e);
        while d.progress().0 < e.bytes / 3 && !d.finished() {
            std::thread::sleep(Duration::from_millis(50));
        }
        d.pause();
        assert_eq!(d.state(), DlState::Paused);
        let OnDisk::Partial(have) = download::on_disk(&dir, e) else { panic!("a .part stays") };
        eprintln!("paused at {} MB", have / 1_000_000);
        let d = Download::start(&dir, e);
        assert_eq!(wait(&d), DlState::Done);
        eprintln!("{}: {:.1} s (with a pause), checked", e.file, t.elapsed().as_secs_f64());
    }
    let c = chat_model();
    if download::on_disk(&dir, c) != OnDisk::Ready {
        let t = Instant::now();
        let d = Download::start(&dir, c);
        assert_eq!(wait(&d), DlState::Done);
        eprintln!("{}: {:.1} s, checked", c.file, t.elapsed().as_secs_f64());
    }
    for m in [e, c] {
        assert_eq!(download::on_disk(&dir, m), OnDisk::Ready);
        assert_eq!(download::sha256_file(&download::path(&dir, m)).unwrap(), m.sha256);
    }
}

fn gpu_layers() -> i32 {
    std::env::var("FOLIO_TEST_GPU_LAYERS").ok().and_then(|v| v.parse().ok()).unwrap_or(-1)
}

fn alive(pid: u32) -> bool {
    if cfg!(windows) {
        let o = Command::new("tasklist").args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"]).output().unwrap();
        String::from_utf8_lossy(&o.stdout).contains(&format!("\"{pid}\""))
    } else {
        Command::new("kill").args(["-0", &pid.to_string()]).status().unwrap().success()
    }
}

/// Kill our own worker (its pid comes from the process this engine started) as a crash would.
fn kill_hard(pid: u32) {
    if cfg!(windows) {
        let o = Command::new("tasklist").args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"]).output().unwrap();
        assert!(String::from_utf8_lossy(&o.stdout).contains("folio-llm-worker"), "pid {pid} is not our worker");
        assert!(Command::new("taskkill").args(["/PID", &pid.to_string(), "/F"]).output().unwrap().status.success());
    } else {
        assert!(Command::new("kill").args(["-9", &pid.to_string()]).status().unwrap().success());
    }
}

fn cosine(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

#[test]
#[ignore]
fn real_engine() {
    let paths = EnginePaths::locate().expect("FOLIO_LLM_WORKER / FOLIO_LLAMA_DIR");
    assert!(paths.server_present(), "llama-server in {}", paths.llama_dir.display());
    let dir = models_dir();
    let (cm, em) = (chat_model(), embed_model());
    let (chat_path, embed_path) = (download::path(&dir, cm), download::path(&dir, em));
    assert!(chat_path.is_file() && embed_path.is_file(), "run real_download first");

    let t = Instant::now();
    let st = Engine::probe(&paths).unwrap();
    eprintln!("probe: {:.2} s, devices {:?}, RAM {} MiB, AVX2 {:?}", t.elapsed().as_secs_f64(), st.devices, st.ram_mib, st.avx2);
    let r = recommend(&Machine::from_status(&st));
    eprintln!("hardware rule: {r:?}");

    let engine = Engine::new(paths.clone());
    let opts = LoadOptions { gpu_layers: gpu_layers(), ..LoadOptions::for_model(cm) };
    let chat = EngineChat::new(engine.clone(), cm.name, &chat_path, opts, Arc::new(folio_llm::provider_for));

    // -- load (the first run with a new llama-server also compiles the GPU shaders)
    let ep = chat.warm_up(&CancelToken::new()).unwrap();
    eprintln!("chat load: {:.2} s (pid {})", ep.load_secs, ep.pid);

    // -- a short streamed answer
    let req = |q: &str, n| ChatRequest { messages: vec![Message::system("Responde en español, muy breve."), Message::user(q)], max_tokens: n, temperature: 0.0, ..Default::default() };
    let mut text = String::new();
    let mut reasoning = 0usize;
    let t = Instant::now();
    let done = chat
        .chat(&req("¿Cuál es la capital de Francia? Responde con una palabra.", 64), &CancelToken::new(), &mut |e| match e {
            ChatEvent::Token(s) => text.push_str(&s),
            ChatEvent::Reasoning(s) => reasoning += s.len(),
        })
        .unwrap();
    eprintln!("answer: {:?} ({} reasoning bytes), {:.2} s, ttft {:?} ms, usage {:?}", text.trim(), reasoning, t.elapsed().as_secs_f64(), done.ttft_ms, done.usage);
    assert!(text.to_lowercase().contains("par"), "{text:?}");

    // -- cancel a long generation; the server stops it (the next answer does not wait behind it, -np 1)
    let c = CancelToken::new();
    let mut n = 0;
    let mut cancelled_at = None;
    let t = Instant::now();
    let r = chat.chat(&req("Escribe los números del 1 al 400, uno por línea.", 3000), &c, &mut |e| {
        if matches!(e, ChatEvent::Token(_)) {
            n += 1;
            if n == 20 {
                cancelled_at = Some(Instant::now());
                c.cancel();
            }
        }
    });
    let stop = cancelled_at.map(|a| a.elapsed());
    assert_eq!(r.unwrap_err().kind, ErrorKind::Cancelled);
    eprintln!("cancel: {n} tokens, returned {:?} after cancelling ({:.2} s in all)", stop, t.elapsed().as_secs_f64());
    assert!(stop.unwrap() < Duration::from_millis(500));
    let t = Instant::now();
    let mut first = None;
    chat.chat(&req("Di «sí».", 8), &CancelToken::new(), &mut |_| {
        first.get_or_insert(t.elapsed());
    })
    .unwrap();
    eprintln!("next answer after the cancel: first token in {:?}", first);
    assert!(first.unwrap() < Duration::from_secs(5), "generation was aborted");

    // -- embeddings
    let emb = EngineEmbedder::new(engine.clone(), em, &embed_path).unwrap().with_options(LoadOptions { gpu_layers: gpu_layers(), ..LoadOptions::for_model(em) });
    let docs = vec![
        "La reunión de presupuesto con el equipo de ventas es el martes a las diez en la sala azul.".to_string(),
        "Receta de tortilla: patatas, huevos, cebolla y aceite de oliva; cocinar a fuego lento.".to_string(),
    ];
    let t = Instant::now();
    let dv = emb.embed(&docs, false, &CancelToken::new()).unwrap();
    let first_embed = t.elapsed();
    let t = Instant::now();
    let qv = emb.embed(&["¿Cuándo nos reunimos para hablar del dinero?".to_string()], true, &CancelToken::new()).unwrap();
    let (rel, irr) = (cosine(&qv[0], &dv[0]), cosine(&qv[0], &dv[1]));
    eprintln!("embed: 2 docs {:.2} s (load included), 1 query {:.3} s; cos relevant {rel:.3}, unrelated {irr:.3}", first_embed.as_secs_f64(), t.elapsed().as_secs_f64());
    assert_eq!((dv.len(), dv[0].len()), (2, 768));
    assert!(rel > irr + 0.05);
    let many: Vec<String> = (0..64).map(|i| format!("Nota sintética número {i}: tareas, reuniones y apuntes de prueba {}.", "texto ".repeat(i % 40))).collect();
    // twice: the first time a batch shape is seen the GPU backend may still be preparing its kernels
    for round in 1..=2 {
        let t = Instant::now();
        emb.embed(&many, false, &CancelToken::new()).unwrap();
        eprintln!("embed: 64 docs in batches of 16, round {round}: {:.2} s", t.elapsed().as_secs_f64());
    }

    // -- both slots loaded at once; status reports them
    let s = engine.status(Duration::from_secs(60)).unwrap();
    eprintln!("status slots: {:?}; devices now {:?}", s.slots, s.devices);
    assert_eq!(s.slots.len(), 2);

    // -- a killed worker takes llama-server with it
    let (wpid, chat_pid, embed_pid) = (engine.worker_pid().unwrap(), engine.endpoint(Slot::Chat).unwrap().pid, engine.endpoint(Slot::Embed).unwrap().pid);
    assert!(alive(chat_pid) && alive(embed_pid));
    kill_hard(wpid);
    let t = Instant::now();
    while alive(chat_pid) || alive(embed_pid) {
        assert!(t.elapsed() < Duration::from_secs(10), "llama-server outlived the worker");
        std::thread::sleep(Duration::from_millis(100));
    }
    eprintln!("worker {wpid} killed: llama-server {chat_pid} and {embed_pid} gone in {:.2} s", t.elapsed().as_secs_f64());
    // and the engine starts again on the next request
    let t = Instant::now();
    let mut text = String::new();
    chat.chat(&req("Di «hola».", 16), &CancelToken::new(), &mut |e| {
        if let ChatEvent::Token(s) = e {
            text.push_str(&s)
        }
    })
    .unwrap();
    eprintln!("after the crash: answered {:?} in {:.2} s (reload included)", text.trim(), t.elapsed().as_secs_f64());
    drop(chat);
    drop(emb);
    engine.shutdown();

    // -- idle unload with a short idle time
    let idle = Engine::with_idle_secs(paths, 3);
    let ep = idle.ensure_loaded(Slot::Embed, &embed_path, &LoadOptions { gpu_layers: gpu_layers(), ..LoadOptions::for_model(em) }).unwrap();
    let t = Instant::now();
    while idle.endpoint(Slot::Embed).is_some() {
        assert!(t.elapsed() < Duration::from_secs(15), "idle unload");
        std::thread::sleep(Duration::from_millis(100));
    }
    let t2 = Instant::now();
    while alive(ep.pid) {
        assert!(t2.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(50));
    }
    eprintln!("idle unload after {:.1} s (idle 3 s), llama-server {} gone", t.elapsed().as_secs_f64(), ep.pid);
}

/// The owner's bug with the real server and EmbeddingGemma 2 (only the embedding model is needed, at
/// `download::path(<FOLIO_TEST_MODELS_DIR>/llm, embeddinggemma-2-q8_0)`): inputs of 2900-3600 tokens (links,
/// base64, CJK) that llama-server used to refuse with the whole batch («input (N tokens) is too large to
/// process…», HTTP 500) are now cut to fit and embedded, and the prose next to them keeps its vector.
#[test]
#[ignore]
fn real_long_inputs_are_cut_to_fit() {
    let paths = EnginePaths::locate().expect("FOLIO_LLM_WORKER / FOLIO_LLAMA_DIR");
    let em = embed_model();
    let path = download::path(&models_dir(), em);
    assert!(path.is_file(), "the embedding model at {}", path.display());
    let engine = Engine::new(paths);
    let e = EngineEmbedder::new(engine.clone(), em, &path).unwrap().with_options(LoadOptions { gpu_layers: gpu_layers(), ..LoadOptions::for_model(em) });
    let prose = "Reunión con el equipo de ventas el martes para revisar el presupuesto.".to_string();
    let texts = vec![
        prose.clone(),
        "https://example.org/a/b?c=d&e=f#".repeat(200),
        "QUJDREVGR0hJSktMTU5PUFFSU1RVVldYWVo0NTY3".repeat(120),
        "索引の断片".repeat(900),
    ];
    let t = Instant::now();
    let v = e.embed_each(&texts, false, &CancelToken::new()).unwrap();
    eprintln!("4 texts (3 longer than the slot), load included: {:.2} s", t.elapsed().as_secs_f64());
    assert!(v.iter().all(Option::is_some), "{:?}", v.iter().map(Option::is_some).collect::<Vec<_>>());
    // the prose vector is the one it gets alone (the batch did not change it)
    let alone = e.embed(&[prose], false, &CancelToken::new()).unwrap();
    assert!(cosine(v[0].as_ref().unwrap(), &alone[0]) > 0.999);
    // a long question is cut, never refused
    assert_eq!(e.embed(&texts[1..2], true, &CancelToken::new()).unwrap().len(), 1);
    engine.shutdown();
}
