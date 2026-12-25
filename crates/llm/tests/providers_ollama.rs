//! Ollama through its native API (`/api/chat`, NDJSON) and LM Studio's context lookup, against the local stand-in.
//! Shapes follow <https://docs.ollama.com/api/chat>, <https://docs.ollama.com/capabilities/tool-calling>,
//! <https://docs.ollama.com/api/show> and <https://lmstudio.ai/docs/developer/rest/list>.

mod providers_support;

use folio_llm::*;
use providers_support::*;

fn ollama(server: &Server) -> Box<dyn ChatProvider> {
    provider_for(config(ProviderKind::Ollama, &server.base, "qwen3", None))
}

const DONE: &str = r#"{"model":"qwen3","message":{"role":"assistant","content":""},"done":true,"done_reason":"stop","prompt_eval_count":11,"eval_count":18}"#;

#[test]
fn streams_text_thinking_usage_and_sends_options() {
    let server = Server::start(vec![Reply::ndjson(&[
        r#"{"message":{"role":"assistant","content":"","thinking":"Pienso"},"done":false}"#,
        r#"{"message":{"role":"assistant","content":"Hola"},"done":false}"#,
        r#"{"message":{"role":"assistant","content":" mundo"},"done":false}"#,
        DONE,
    ])]);
    let req = ChatRequest { context_tokens: Some(8192), ..request() };
    let (r, text, reasoning) = run_req(ollama(&server).as_ref(), &req, &CancelToken::new());
    let done = r.unwrap();
    assert_eq!((text.as_str(), reasoning.as_str()), ("Hola mundo", "Pienso"));
    assert_eq!(done.usage, Some(Usage { prompt_tokens: 11, completion_tokens: 18, ..Default::default() }));
    assert!(!done.truncated && done.tool_calls.is_empty() && done.ttft_ms.is_some());
    let rec = server.request(0);
    assert_eq!((rec.method.as_str(), rec.path.as_str()), ("POST", "/api/chat"));
    let b = rec.json();
    assert_eq!(b["stream"], true);
    assert_eq!(b["model"], "qwen3");
    assert_eq!(b["options"]["num_ctx"], 8192);
    assert_eq!(b["options"]["num_predict"], 256);
    assert!((b["options"]["temperature"].as_f64().unwrap() - 0.2).abs() < 1e-6);
    assert!(b.get("think").is_none() && b.get("tools").is_none());
    assert_eq!(b["messages"][0], serde_json::json!({"role":"system","content":"Eres Quill."}));
}

#[test]
fn no_num_ctx_without_context_tokens() {
    let server = Server::start(vec![Reply::ndjson(&[DONE])]);
    let (r, _, _) = run(ollama(&server).as_ref(), &CancelToken::new());
    r.unwrap();
    let b = server.request(0).json();
    assert!(b["options"].get("num_ctx").is_none(), "{b}");
    assert_eq!(b["options"]["num_predict"], 256);
}

#[test]
fn base_url_without_v1_works_too() {
    let server = Server::start_with_prefix(vec![Reply::ndjson(&[DONE])], "");
    let (r, _, _) = run(ollama(&server).as_ref(), &CancelToken::new());
    r.unwrap();
    assert_eq!(server.request(0).path, "/api/chat");
}

#[test]
fn tool_call_and_the_way_back_with_tool_name() {
    let server = Server::start(vec![
        Reply::ndjson(&[
            r#"{"message":{"role":"assistant","content":"","tool_calls":[{"function":{"name":"search","arguments":{"query":"plan"}}}]},"done":false}"#,
            r#"{"message":{"role":"assistant","content":""},"done":true,"done_reason":"stop","prompt_eval_count":5,"eval_count":2}"#,
        ]),
        Reply::ndjson(&[r#"{"message":{"role":"assistant","content":"Listo"},"done":false}"#, DONE]),
    ]);
    let p = ollama(&server);
    let mut req = ChatRequest { tools: tools(), ..request() };
    let (r, _, _) = run_req(p.as_ref(), &req, &CancelToken::new());
    let done = r.unwrap();
    assert_eq!(done.tool_calls.len(), 1);
    let call = done.tool_calls[0].clone();
    assert!(call.id.starts_with("call_") && call.valid_json);
    assert_eq!((call.name.as_str(), &call.arguments), ("search", &serde_json::json!({"query":"plan"})));
    let b0 = server.request(0).json();
    assert_eq!(b0["tools"][0]["type"], "function");
    assert_eq!(b0["tools"][0]["function"]["name"], "search");

    req.messages.push(Message::assistant_calls("", vec![call.clone()]));
    req.messages.push(Message::tool_result(call.id.clone(), "{\"hits\":1}"));
    let (r, text, _) = run_req(p.as_ref(), &req, &CancelToken::new());
    r.unwrap();
    assert_eq!(text, "Listo");
    let m = server.request(1).json()["messages"].clone();
    assert_eq!(m[2]["tool_calls"][0]["function"]["name"], "search");
    assert_eq!(m[2]["tool_calls"][0]["function"]["arguments"], serde_json::json!({"query":"plan"}));
    assert_eq!(m[3], serde_json::json!({"role":"tool","tool_name":"search","content":"{\"hits\":1}"}));
}

#[test]
fn images_go_as_bare_base64() {
    let server = Server::start(vec![Reply::ndjson(&[DONE])]);
    let img = ImagePart::new("image/png", vec![1, 2, 3, 4]);
    let req = ChatRequest { messages: vec![Message::user_with_images("¿Qué ves?", vec![img.clone()])], ..request() };
    run_req(ollama(&server).as_ref(), &req, &CancelToken::new()).0.unwrap();
    let m = &server.request(0).json()["messages"][0];
    assert_eq!(m["content"], "¿Qué ves?");
    assert_eq!(m["images"][0], img.base64());
    assert!(!m["images"][0].as_str().unwrap().starts_with("data:"));
}

#[test]
fn length_is_truncated() {
    let server = Server::start(vec![Reply::ndjson(&[
        r#"{"message":{"role":"assistant","content":"abc"},"done":false}"#,
        r#"{"message":{"role":"assistant","content":""},"done":true,"done_reason":"length","prompt_eval_count":1,"eval_count":3}"#,
    ])]);
    assert!(run(ollama(&server).as_ref(), &CancelToken::new()).0.unwrap().truncated);
}

#[test]
fn errors_are_classified() {
    let server = Server::start(vec![Reply::json(400, r#"{"error":"registry.ollama.ai/library/gemma3:latest does not support tools"}"#)]);
    let e = run_req(ollama(&server).as_ref(), &ChatRequest { tools: tools(), ..request() }, &CancelToken::new()).0.unwrap_err();
    assert_eq!(e.kind, ErrorKind::ToolsUnsupported);

    let server = Server::start(vec![Reply::json(404, r#"{"error":"model 'nope' not found"}"#)]);
    let e = run(ollama(&server).as_ref(), &CancelToken::new()).0.unwrap_err();
    assert_eq!(e.kind, ErrorKind::ModelNotFound);

    let server = Server::start(vec![Reply::ndjson(&[r#"{"error":"the input length exceeds the context length"}"#])]);
    let e = run(ollama(&server).as_ref(), &CancelToken::new()).0.unwrap_err();
    assert_eq!(e.kind, ErrorKind::ContextTooLong);

    let e = run(provider_for(config(ProviderKind::Ollama, "http://127.0.0.1:1/v1", "m", None)).as_ref(), &CancelToken::new()).0.unwrap_err();
    assert_eq!(e.kind, ErrorKind::Network);
}

#[test]
fn cut_stream_is_a_network_error() {
    let server = Server::start(vec![Reply::ndjson(&[r#"{"message":{"role":"assistant","content":"a"},"done":false}"#])]);
    let e = run(ollama(&server).as_ref(), &CancelToken::new()).0.unwrap_err();
    assert_eq!(e.kind, ErrorKind::Network);
}

#[test]
fn cancel_closes_the_connection_fast() {
    let server = Server::start(vec![Reply::ndjson(&[r#"{"message":{"role":"assistant","content":"hola"},"done":false}"#]).then(End::Stall)]);
    assert_cancel_mid_stream(ollama(&server).as_ref(), &server);
}

#[test]
fn lists_models_from_tags() {
    let server = Server::start(vec![Reply::json(200, r#"{"models":[{"name":"qwen3:8b"},{"name":"llama3.2:latest"}]}"#)]);
    assert_eq!(ollama(&server).list_models().unwrap(), vec!["qwen3:8b", "llama3.2:latest"]);
    assert_eq!(server.request(0).path, "/api/tags");
}

#[test]
fn model_context_max_reads_show() {
    let server = Server::start(vec![Reply::json(
        200,
        r#"{"capabilities":["completion"],"model_info":{"general.architecture":"gemma4","gemma4.context_length":131072,"gemma4.block_count":42}}"#,
    )]);
    let cfg = config(ProviderKind::Ollama, &server.base, "gemma4", None);
    assert_eq!(folio_llm::ollama::model_context_max(&cfg).unwrap(), Some(131072));
    let rec = server.request(0);
    assert_eq!(rec.path, "/api/show");
    assert_eq!(rec.json()["model"], "gemma4");

    let server = Server::start(vec![Reply::json(200, r#"{"model_info":{}}"#)]);
    assert_eq!(folio_llm::ollama::model_context_max(&config(ProviderKind::Ollama, &server.base, "m", None)).unwrap(), None);
    let server = Server::start(vec![Reply::json(404, r#"{"error":"model 'x' not found"}"#)]);
    let e = folio_llm::ollama::model_context_max(&config(ProviderKind::Ollama, &server.base, "x", None)).unwrap_err();
    assert_eq!(e.kind, ErrorKind::ModelNotFound);
}

#[test]
fn lmstudio_loaded_context_v1() {
    let body = r#"{"models":[
      {"type":"llm","key":"otro/modelo","loaded_instances":[],"max_context_length":4096},
      {"type":"llm","key":"qwen/qwen3-8b","display_name":"Qwen3 8B","loaded_instances":[{"id":"qwen/qwen3-8b","config":{"context_length":16384,"parallel":4}}],"max_context_length":40960}]}"#;
    let server = Server::start(vec![Reply::json(200, body), Reply::json(200, body), Reply::json(200, body)]);
    let c = |m: &str| config(ProviderKind::LmStudio, &server.base, m, None);
    assert_eq!(folio_llm::lmstudio::loaded_context(&c("qwen/qwen3-8b")).unwrap(), folio_llm::lmstudio::LmContext { loaded: Some(16384), max: Some(40960) });
    assert_eq!(folio_llm::lmstudio::loaded_context(&c("otro/modelo")).unwrap(), folio_llm::lmstudio::LmContext { loaded: None, max: Some(4096) });
    assert_eq!(folio_llm::lmstudio::loaded_context(&c("no/existe")).unwrap(), folio_llm::lmstudio::LmContext::default());
    assert_eq!(server.request(0).path, "/api/v1/models");
}

#[test]
fn lmstudio_falls_back_to_v0() {
    let server = Server::start(vec![
        Reply::json(404, r#"{"error":"Unexpected endpoint"}"#),
        Reply::json(200, r#"{"id":"m","object":"model","state":"loaded","max_context_length":32768,"loaded_context_length":8192}"#),
    ]);
    let r = folio_llm::lmstudio::loaded_context(&config(ProviderKind::LmStudio, &server.base, "m", None)).unwrap();
    assert_eq!(r, folio_llm::lmstudio::LmContext { loaded: Some(8192), max: Some(32768) });
    assert_eq!(server.request(1).path, "/api/v0/models/m");
}
