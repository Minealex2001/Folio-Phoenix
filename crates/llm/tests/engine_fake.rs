//! `Engine`, `EngineEmbedder` and `EngineChat` against the real worker and the fake llama-server of
//! crates/llm-worker (both built by `cargo test --workspace`, next to this test in the target folder).
//! Without them (e.g. `cargo test -p folio-llm` on a clean target) the test says so and passes.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use folio_llm::catalog;
use folio_llm::engine::{Engine, EngineChat, EngineEmbedder, EnginePaths, LoadOptions, Slot};
use folio_llm::hardware::{Machine, Recommendation, recommend};
use folio_llm::{CancelToken, ChatEvent, ChatProvider, ChatRequest, Embedder, ErrorKind, Message};

fn bin(name: &str) -> Option<PathBuf> {
    let f = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    std::env::current_exe().ok()?.ancestors().map(|d| d.join(&f)).find(|p| p.is_file())
}

fn setup() -> Option<(tempfile::TempDir, EnginePaths)> {
    let (Some(worker), Some(fake)) = (bin("folio-llm-worker"), bin("folio-llm-fake-server")) else {
        eprintln!("skipped: folio-llm-worker / folio-llm-fake-server not built (cargo test --workspace builds them)");
        return None;
    };
    let d = tempfile::tempdir().unwrap();
    let llama = d.path().join("llama");
    std::fs::create_dir_all(&llama).unwrap();
    std::fs::copy(fake, llama.join(format!("llama-server{}", std::env::consts::EXE_SUFFIX))).unwrap();
    Some((d, EnginePaths::new(worker, llama)))
}

fn model(d: &Path, name: &str, body: &str) -> PathBuf {
    let p = d.join(name);
    std::fs::write(&p, body).unwrap();
    p
}

#[test]
fn probe_status_and_the_hardware_rule() {
    let Some((_d, paths)) = setup() else { return };
    let s = Engine::probe(&paths).unwrap();
    assert!(s.server_found && s.server_ok);
    assert_eq!(s.devices[0].name, "Fake GPU");
    // 6000 MiB free is under the light model's 6 GB: background work only (or Cannot, on a small runner)
    let r = recommend(&Machine::from_status(&s));
    assert!(matches!(r, Recommendation::BackgroundOnly { .. } | Recommendation::Cannot { .. }), "{r:?}");
}

#[test]
fn embeddings_in_batches_with_prefixes_cancel_and_idle_reload() {
    let Some((d, paths)) = setup() else { return };
    let engine = Engine::new(paths);
    let spec = catalog::get(catalog::DEFAULT_EMBED);
    let m = model(d.path(), "emb.gguf", "dim=768");
    let opts = LoadOptions { idle_secs: Some(1), ..LoadOptions::for_model(spec) };
    let e = EngineEmbedder::new(engine.clone(), spec, &m).unwrap().with_batch(4).with_options(opts);
    assert_eq!((e.model_id(), e.dim()), ("embeddinggemma-2-q8_0", 768));
    let texts: Vec<String> = (0..10).map(|i| format!("nota {i} {}", "x".repeat(i))).collect();
    let t = Instant::now();
    let docs = e.embed(&texts, false, &CancelToken::new()).unwrap();
    eprintln!("10 texts in batches of 4 (load included): {:?}", t.elapsed());
    assert_eq!(docs.len(), 10);
    assert!(docs.iter().all(|v| v.len() == 768 && ((v.iter().map(|x| x * x).sum::<f32>()) - 1.0).abs() < 1e-3));
    assert_ne!(docs[0], docs[1], "in order (the fake answers out of order)");
    let q = e.embed(&texts[..1], true, &CancelToken::new()).unwrap();
    assert!(q[0][0] > docs[0][0] * 5.0, "the query prefix reached the model");
    let pid = engine.endpoint(Slot::Embed).unwrap().pid;

    let c = CancelToken::new();
    c.cancel();
    assert_eq!(e.embed(&texts, false, &c).unwrap_err().kind, ErrorKind::Cancelled);
    assert!(e.embed(&[], false, &CancelToken::new()).unwrap().is_empty());

    // idle: the worker unloads it; the next call loads it again by itself
    let t = Instant::now();
    while engine.endpoint(Slot::Embed).is_some() {
        assert!(t.elapsed() < Duration::from_secs(10), "idle unload");
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(e.embed(&texts[..2], false, &CancelToken::new()).unwrap().len(), 2);
    assert_ne!(engine.endpoint(Slot::Embed).unwrap().pid, pid, "a new llama-server");

    // the worker gone: started again on the next use
    engine.shutdown();
    assert!(engine.worker_pid().is_none());
    assert_eq!(e.embed(&texts[..1], false, &CancelToken::new()).unwrap().len(), 1);
    assert!(engine.ping(Duration::from_secs(5)));
}

#[test]
fn load_failures_are_spanish_engine_errors() {
    let Some((d, paths)) = setup() else { return };
    let engine = Engine::new(paths);
    let oom = model(d.path(), "oom.gguf", "oom=1");
    let e = engine.ensure_loaded(Slot::Chat, &oom, &LoadOptions::default()).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Engine);
    assert!(e.message.contains("memoria"), "{}", e.message);
    let e = engine.ensure_loaded(Slot::Chat, &d.path().join("none.gguf"), &LoadOptions::default()).unwrap_err();
    assert!(e.message.contains("fichero del modelo"));
    // a slow load is cancelled from another thread
    let slow = model(d.path(), "slow.gguf", "slow_ms=60000");
    let c = CancelToken::new();
    let c2 = c.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        c2.cancel();
    });
    let t = Instant::now();
    let e = engine.ensure_loaded(Slot::Chat, &slow, &LoadOptions { cancel: Some(c), ..LoadOptions::default() }).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Cancelled);
    assert!(t.elapsed() < Duration::from_secs(3));
    let e = engine.ensure_loaded(Slot::Chat, &slow, &LoadOptions { timeout: Duration::from_secs(1), ..LoadOptions::default() }).unwrap_err();
    assert!(e.message.contains("tardó"), "{}", e.message);
}

#[test]
fn chat_through_the_openai_client_streams_cancels_and_reloads_after_an_unload() {
    let Some((d, paths)) = setup() else { return };
    let engine = Engine::new(paths);
    let m = model(d.path(), "chat.gguf", "");
    let chat = EngineChat::new(engine.clone(), "Prueba", &m, LoadOptions::default(), Arc::new(folio_llm::provider_for));
    assert_eq!(chat.egress(), folio_llm::Egress::Local);
    let req = |n| ChatRequest { messages: vec![Message::system("Eres una prueba."), Message::user("Di algo.")], max_tokens: n, temperature: 0.0, ..Default::default() };
    let mut text = String::new();
    let done = chat
        .chat(&req(5), &CancelToken::new(), &mut |e| {
            if let ChatEvent::Token(t) = e {
                text.push_str(&t)
            }
        })
        .unwrap();
    assert_eq!(text, "t0 t1 t2 t3 t4 ");
    assert!(done.truncated, "finish_reason length");
    let cfg = engine.chat_config("Prueba").unwrap();
    assert!(cfg.base_url.starts_with("http://127.0.0.1:") && cfg.base_url.ends_with("/v1"));

    // cancel half way: returns within ~200 ms
    let c = CancelToken::new();
    let mut n = 0;
    let t = Instant::now();
    let r = chat.chat(&req(500), &c, &mut |e| {
        if matches!(e, ChatEvent::Token(_)) {
            n += 1;
            if n == 3 {
                c.cancel();
            }
        }
    });
    assert_eq!(r.unwrap_err().kind, ErrorKind::Cancelled);
    assert!(t.elapsed() < Duration::from_secs(2), "{:?}", t.elapsed());

    // unloaded (idle, crash, asked): the next question loads it again
    let pid = engine.endpoint(Slot::Chat).unwrap().pid;
    engine.unload(Slot::Chat);
    let mut text = String::new();
    chat.chat(&req(2), &CancelToken::new(), &mut |e| {
        if let ChatEvent::Token(t) = e {
            text.push_str(&t)
        }
    })
    .unwrap();
    assert_eq!(text, "t0 t1 ");
    assert_ne!(engine.endpoint(Slot::Chat).unwrap().pid, pid);
}

/// The owner's bug: dense text (no spaces: URLs, code, base64…) made chunks of far more than the 2048 tokens
/// of the embedding slot; llama-server refused the whole batch («input (3300 tokens) is too large to
/// process…», HTTP 500) and the indexer asked again forever. Now every input is cut to fit before it is
/// sent, a refused one is cut further, and one that still cannot go only costs its own vector.
#[test]
fn inputs_longer_than_the_slot_are_cut_and_one_bad_input_does_not_sink_the_batch() {
    let Some((d, paths)) = setup() else { return };
    let engine = Engine::new(paths);
    let spec = catalog::get(catalog::DEFAULT_EMBED);
    let embedder = |name: &str, body: &str| EngineEmbedder::new(engine.clone(), spec, model(d.path(), name, body)).unwrap().with_batch(8);
    let dense = "https://example.org/a/b?c=d&e=f#".repeat(200); // 6400 characters, not one space
    let cjk = "索引の断片".repeat(900); // 4500 characters, 13500 bytes
    let texts = vec!["nota corta".to_string(), dense.clone(), cjk.clone(), "otra nota".to_string()];
    let ok = CancelToken::new();

    // counted with /tokenize and cut in proportion
    let e = embedder("tok.gguf", "dim=768");
    assert!(e.token_budget() < spec.ctx as usize);
    let v = e.embed_each(&texts, false, &ok).unwrap();
    assert!(v.iter().all(Option::is_some), "everything fits once cut");
    assert_eq!(e.embed(&texts, false, &ok).unwrap().len(), 4);
    // a long question is cut too, never refused
    assert_eq!(e.embed(&[dense.clone()], true, &ok).unwrap().len(), 1);

    // a server without /tokenize: cut to the budget in bytes (a token is at least one byte)
    let e = embedder("notok.gguf", "dim=768\ntokenize=0");
    assert!(e.embed_each(&texts, false, &ok).unwrap().iter().all(Option::is_some));

    // the count was wrong (the server refuses the cut text): cut again from the tokens it reports
    let e = embedder("under.gguf", "dim=768\nundercount=1");
    let v = e.embed_each(&texts, false, &ok).unwrap();
    assert!(v.iter().all(Option::is_some), "refused once, then cut further and embedded");

    // an input the server never takes: only that one is left without a vector
    let e = embedder("poison.gguf", "dim=768\npoison=VENENO");
    let bad = vec!["nota corta".to_string(), "esto lleva VENENO dentro".to_string(), dense];
    let v = e.embed_each(&bad, false, &ok).unwrap();
    assert!(v[0].is_some() && v[1].is_none() && v[2].is_some(), "{:?}", v.iter().map(Option::is_some).collect::<Vec<_>>());
    assert_eq!(e.embed(&bad, false, &ok).unwrap_err().kind, ErrorKind::ContextTooLong, "embed() cannot leave a hole");
}
