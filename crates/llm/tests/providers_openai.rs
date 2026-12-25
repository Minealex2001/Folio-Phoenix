//! OpenAiCompat against canned Chat Completions streams written after the official reference
//! (<https://developers.openai.com/api/reference/resources/chat>) and against Ollama / LM Studio / llama-server
//! style streams (no usage chunk, `reasoning` / `reasoning_content`, no `[DONE]`).

mod providers_support;

use std::time::{Duration, Instant};

use folio_llm::*;
use providers_support::*;

fn chunk(delta: &str, finish: &str) -> String {
    format!(
        "data: {{\"id\":\"chatcmpl-1\",\"object\":\"chat.completion.chunk\",\"created\":1,\"model\":\"gpt-test\",\"system_fingerprint\":\"fp_1\",\"choices\":[{{\"index\":0,\"delta\":{delta},\"logprobs\":null,\"finish_reason\":{finish}}}],\"usage\":null}}\n\n"
    )
}

fn openai_stream(finish: &str) -> String {
    let mut s = String::new();
    s += &chunk(r#"{"role":"assistant","content":""}"#, "null");
    s += &chunk(r#"{"content":"Hola"}"#, "null");
    s += &chunk(r#"{"content":", mundo"}"#, "null");
    s += &chunk("{}", &format!("\"{finish}\""));
    s += "data: {\"id\":\"chatcmpl-1\",\"object\":\"chat.completion.chunk\",\"created\":1,\"model\":\"gpt-test\",\"choices\":[],\"usage\":{\"prompt_tokens\":12,\"completion_tokens\":3,\"total_tokens\":15}}\n\n";
    s += "data: [DONE]\n\n";
    s
}

#[test]
fn openai_streams_tokens_and_usage() {
    let server = Server::start(vec![Reply::sse(&openai_stream("stop"))]);
    let p = provider_for(config(ProviderKind::OpenAi, &server.base, "gpt-test", Some(KEY)));
    let (r, text, reasoning) = run(p.as_ref(), &CancelToken::new());
    let done = r.unwrap();
    assert_eq!(text, "Hola, mundo");
    assert!(reasoning.is_empty());
    assert_eq!(done.usage, Some(Usage { prompt_tokens: 12, completion_tokens: 3, ..Default::default() }));
    assert!(!done.truncated);
    assert!(done.ttft_ms.is_some());

    let req = server.request(0);
    assert_eq!(req.method, "POST");
    assert_eq!(req.path, "/v1/chat/completions");
    assert_eq!(req.header("authorization"), Some(format!("Bearer {KEY}").as_str()));
    let body = req.json();
    assert_eq!(body["stream"], true);
    assert_eq!(body["stream_options"]["include_usage"], true);
    assert_eq!(body["model"], "gpt-test");
    assert_eq!(body["max_completion_tokens"], 256);
    assert_eq!(body["messages"][0]["role"], "system");
    assert_eq!(body["messages"][1]["content"], "¿Qué dice la nota?");
    assert_eq!(p.egress(), Egress::Cloud { provider: ProviderKind::OpenAi });
}

#[test]
fn length_finish_is_truncated() {
    let server = Server::start(vec![Reply::sse(&openai_stream("length"))]);
    let p = provider_for(config(ProviderKind::OpenAi, &server.base, "gpt-test", Some(KEY)));
    assert!(run(p.as_ref(), &CancelToken::new()).0.unwrap().truncated);
}

#[test]
fn llama_server_reasoning_without_usage() {
    // llama-server: reasoning_content deltas, ignores stream_options, ends with [DONE].
    let mut s = String::new();
    s += &chunk(r#"{"role":"assistant","content":null,"reasoning_content":"Pienso"}"#, "null");
    s += &chunk(r#"{"reasoning_content":" un poco."}"#, "null");
    s += &chunk(r#"{"content":"Respuesta [1]."}"#, "null");
    s += &chunk("{}", "\"stop\"");
    s += "data: [DONE]\n\n";
    let server = Server::start(vec![Reply::sse(&s)]);
    let p = provider_for(config(ProviderKind::Embedded, &server.base, "qwen", Some("random-local-key")));
    let (r, text, reasoning) = run(p.as_ref(), &CancelToken::new());
    let done = r.unwrap();
    assert_eq!(text, "Respuesta [1].");
    assert_eq!(reasoning, "Pienso un poco.");
    assert_eq!(done.usage, None);
    assert_eq!(p.egress(), Egress::Local);
    let body = server.request(0).json();
    assert_eq!(body["max_tokens"], 256);
    assert!(body.get("max_completion_tokens").is_none());
}

#[test]
fn ollama_reasoning_field_and_no_key() {
    // Ollama's /v1: `reasoning` deltas, a usage chunk, CRLF line endings and a keep-alive comment.
    let s = ": keep-alive\r\n\r\n".to_string()
        + &chunk(r#"{"role":"assistant","content":"","reasoning":"Hmm"}"#, "null").replace("\n\n", "\r\n\r\n")
        + &chunk(r#"{"content":"Sí"}"#, "null")
        + &chunk(r#"{"content":""}"#, "\"stop\"")
        + "data: {\"id\":\"c\",\"object\":\"chat.completion.chunk\",\"choices\":[],\"usage\":{\"prompt_tokens\":5,\"completion_tokens\":1,\"total_tokens\":6}}\n\n"
        + "data: [DONE]\n\n";
    let server = Server::start(vec![Reply::sse(&s)]);
    let p = provider_for(config(ProviderKind::LmStudio, &server.base, "llama3.2", None));
    let (r, text, reasoning) = run(p.as_ref(), &CancelToken::new());
    assert_eq!(r.unwrap().usage, Some(Usage { prompt_tokens: 5, completion_tokens: 1, ..Default::default() }));
    assert_eq!((text.as_str(), reasoning.as_str()), ("Sí", "Hmm"));
    assert_eq!(server.request(0).header("authorization"), None);
}

#[test]
fn lm_studio_stream_without_done_after_finish_is_accepted() {
    let s = chunk(r#"{"content":"Vale"}"#, "null") + &chunk("{}", "\"stop\"");
    let server = Server::start(vec![Reply::sse(&s)]);
    let p = provider_for(config(ProviderKind::LmStudio, &server.base, "local-model", None));
    let (r, text, _) = run(p.as_ref(), &CancelToken::new());
    r.unwrap();
    assert_eq!(text, "Vale");
}

#[test]
fn stream_closed_before_finish_is_a_cut() {
    let s = chunk(r#"{"content":"Medio"}"#, "null");
    let server = Server::start(vec![Reply::sse(&s)]);
    let p = provider_for(config(ProviderKind::LmStudio, &server.base, "m", None));
    let (r, text, _) = run(p.as_ref(), &CancelToken::new());
    assert_eq!(text, "Medio");
    assert_eq!(r.unwrap_err().kind, ErrorKind::Network);
}

#[test]
fn connection_cut_mid_stream() {
    let s = chunk(r#"{"content":"Medio"}"#, "null");
    let server = Server::start(vec![Reply::sse(&s).then(End::Cut)]);
    let p = provider_for(config(ProviderKind::LmStudio, &server.base, "m", None));
    let e = run(p.as_ref(), &CancelToken::new()).0.unwrap_err();
    assert_eq!(e.kind, ErrorKind::Network);
    assert!(e.message.contains("Se cortó"), "{}", e.message);
}

#[test]
fn error_inside_the_stream() {
    let s = chunk(r#"{"content":"a"}"#, "null") + "data: {\"error\":{\"message\":\"model is overloaded\",\"type\":\"server_error\",\"code\":503}}\n\n";
    let server = Server::start(vec![Reply::sse(&s)]);
    let p = provider_for(config(ProviderKind::LmStudio, &server.base, "m", None));
    assert_eq!(run(p.as_ref(), &CancelToken::new()).0.unwrap_err().kind, ErrorKind::Server);
}

#[test]
fn http_errors_are_mapped_and_never_show_the_key() {
    let cases = [
        (401, format!(r#"{{"error":{{"message":"Incorrect API key provided: {KEY}. You can find your API key at https://platform.openai.com.","type":"invalid_request_error","code":"invalid_api_key"}}}}"#), ErrorKind::Auth),
        (429, r#"{"error":{"message":"Rate limit reached","type":"requests","code":"rate_limit_exceeded"}}"#.to_string(), ErrorKind::RateLimit),
        (404, r#"{"error":{"message":"The model `nope` does not exist","type":"invalid_request_error","code":"model_not_found"}}"#.to_string(), ErrorKind::ModelNotFound),
        (400, r#"{"error":{"message":"This model's maximum context length is 8192 tokens.","code":"context_length_exceeded"}}"#.to_string(), ErrorKind::ContextTooLong),
        (500, format!(r#"{{"error":{{"message":"internal error for key {KEY}"}}}}"#), ErrorKind::Server),
        (400, r#"{"error":{"message":"bad"}}"#.to_string(), ErrorKind::BadRequest),
    ];
    for (status, body, kind) in cases {
        let server = Server::start(vec![Reply::json(status, &body)]);
        let p = provider_for(config(ProviderKind::OpenAi, &server.base, "gpt-test", Some(KEY)));
        let e = run(p.as_ref(), &CancelToken::new()).0.unwrap_err();
        assert_eq!(e.kind, kind, "status {status}");
        assert_no_key(&e);
        assert!(!format!("{p:?}", p = config(ProviderKind::OpenAi, &server.base, "m", Some(KEY))).contains(KEY));
    }
    let auth = {
        let server = Server::start(vec![Reply::json(401, "{}")]);
        let p = provider_for(config(ProviderKind::OpenAi, &server.base, "gpt-test", Some(KEY)));
        run(p.as_ref(), &CancelToken::new()).0.unwrap_err()
    };
    assert_eq!(auth.message, "La clave no es válida o no tiene permiso.");
}

#[test]
fn ollama_model_not_found() {
    let server = Server::start(vec![Reply::json(404, r#"{"error":{"message":"model \"nope\" not found, try pulling it first","type":"api_error"}}"#)]);
    let p = provider_for(config(ProviderKind::LmStudio, &server.base, "nope", None));
    let e = run(p.as_ref(), &CancelToken::new()).0.unwrap_err();
    assert_eq!(e.kind, ErrorKind::ModelNotFound);
    assert!(e.message.contains("nope") && e.message.contains("LM Studio"), "{}", e.message);
}

#[test]
fn openai_retries_without_temperature_when_rejected() {
    let rejected = r#"{"error":{"message":"Unsupported value: 'temperature' does not support 0.2 with this model. Only the default (1) value is supported.","type":"invalid_request_error","param":"temperature","code":"unsupported_value"}}"#;
    let server = Server::start(vec![Reply::json(400, rejected), Reply::sse(&openai_stream("stop"))]);
    let p = provider_for(config(ProviderKind::OpenAi, &server.base, "o-test", Some(KEY)));
    let (r, text, _) = run(p.as_ref(), &CancelToken::new());
    r.unwrap();
    assert_eq!(text, "Hola, mundo");
    assert!(server.request(0).json().get("temperature").is_some());
    assert!(server.request(1).json().get("temperature").is_none());
}

#[test]
fn cancel_mid_stream_closes_the_connection() {
    let s = chunk(r#"{"content":"Primero"}"#, "null");
    let server = Server::start(vec![Reply::sse(&s).then(End::Stall)]);
    let p = provider_for(config(ProviderKind::Embedded, &server.base, "m", None));
    assert_cancel_mid_stream(p.as_ref(), &server);
}

#[test]
fn cancel_while_waiting_for_headers() {
    // A server that accepts and never answers: cancel must still return quickly.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let _keep = listener.accept();
        std::thread::sleep(Duration::from_secs(10));
    });
    let p = provider_for(config(ProviderKind::LmStudio, &base, "m", None));
    let cancel = CancelToken::new();
    let c2 = cancel.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        c2.cancel();
    });
    let t = Instant::now();
    assert_eq!(run(p.as_ref(), &cancel).0.unwrap_err().kind, ErrorKind::Cancelled);
    assert!(t.elapsed() < Duration::from_millis(400), "{:?}", t.elapsed());
}

#[test]
fn idle_timeout_between_chunks() {
    let s = chunk(r#"{"content":"a"}"#, "null");
    let server = Server::start(vec![Reply::sse(&s).then(End::Stall)]);
    let mut cfg = config(ProviderKind::LmStudio, &server.base, "m", None);
    cfg.timeout = Duration::from_millis(300);
    let p = provider_for(cfg);
    let t = Instant::now();
    let e = run(p.as_ref(), &CancelToken::new()).0.unwrap_err();
    assert_eq!(e.kind, ErrorKind::Network);
    assert!(t.elapsed() < Duration::from_secs(3));
}

#[test]
fn nothing_listening_is_a_network_error() {
    let port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let p = provider_for(config(ProviderKind::LmStudio, &format!("http://127.0.0.1:{port}/v1"), "m", None));
    let e = run(p.as_ref(), &CancelToken::new()).0.unwrap_err();
    assert_eq!(e.kind, ErrorKind::Network);
    assert_eq!(e.message, "No se pudo conectar con LM Studio.");
    assert_eq!(p.list_models().unwrap_err().kind, ErrorKind::Network);
}

#[test]
fn list_models() {
    let server = Server::start(vec![Reply::json(
        200,
        r#"{"object":"list","data":[{"id":"gpt-a","object":"model","created":1,"owned_by":"openai"},{"id":"gpt-b","object":"model","created":2,"owned_by":"openai"}]}"#,
    )]);
    let p = provider_for(config(ProviderKind::OpenAi, &format!("{}/", server.base), "gpt-a", Some(KEY)));
    assert_eq!(p.list_models().unwrap(), vec!["gpt-a".to_string(), "gpt-b".to_string()]);
    let req = server.request(0);
    assert_eq!((req.method.as_str(), req.path.as_str()), ("GET", "/v1/models"));
    assert_eq!(req.header("authorization"), Some(format!("Bearer {KEY}").as_str()));
}

#[test]
fn list_models_auth_error_hides_key() {
    let server = Server::start(vec![Reply::json(401, &format!(r#"{{"error":{{"message":"bad key {KEY}"}}}}"#))]);
    let p = provider_for(config(ProviderKind::OpenAi, &server.base, "m", Some(KEY)));
    let e = p.list_models().unwrap_err();
    assert_eq!(e.kind, ErrorKind::Auth);
    assert_no_key(&e);
}

#[test]
fn lan_server_egress() {
    let p = provider_for(config(ProviderKind::LmStudio, "http://192.168.1.20:11434/v1", "m", None));
    assert_eq!(p.egress(), Egress::Network { host: "192.168.1.20".into() });
}
