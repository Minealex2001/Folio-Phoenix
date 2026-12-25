//! Meta's Model API (Muse models) through OpenAiCompat, against canned streams written after the official docs
//! (<https://dev.meta.ai/docs/protocols/chat-completions>, <https://dev.meta.ai/docs/api-reference/chat-completions/schemas>,
//! <https://dev.meta.ai/docs/tool-calling>, <https://dev.meta.ai/docs/error-handling>,
//! <https://dev.meta.ai/docs/api-reference/models/schemas>).

mod providers_support;

use folio_llm::*;
use providers_support::*;
use serde_json::json;

fn chunk(delta: &str, finish: &str) -> String {
    format!(
        "data: {{\"id\":\"chatcmpl-m\",\"object\":\"chat.completion.chunk\",\"created\":1,\"model\":\"muse-spark-1.3\",\"choices\":[{{\"index\":0,\"delta\":{delta},\"finish_reason\":{finish}}}],\"usage\":null}}\n\n"
    )
}

const USAGE: &str = "data: {\"id\":\"chatcmpl-m\",\"object\":\"chat.completion.chunk\",\"created\":1,\"model\":\"muse-spark-1.3\",\"choices\":[],\"usage\":{\"prompt_tokens\":20,\"completion_tokens\":6,\"total_tokens\":26}}\n\n";

#[test]
fn kind_metadata() {
    let k = ProviderKind::Meta;
    assert_eq!((k.id(), k.label()), ("meta", "Meta (Muse)"));
    assert_eq!(ProviderKind::from_id("meta"), Some(k));
    assert!(k.needs_key() && !k.is_european() && !k.recommended());
    assert_eq!(k.default_base_url(), "https://api.meta.ai/v1");
}

#[test]
fn streams_reasoning_text_and_usage() {
    let s = chunk(r#"{"role":"assistant","content":null,"reasoning_content":"Pienso."}"#, "null")
        + &chunk(r#"{"content":"Hola"}"#, "null")
        + &chunk(r#"{"content":" [1]."}"#, "\"stop\"")
        + USAGE
        + "data: [DONE]\n\n";
    let server = Server::start(vec![Reply::sse(&s)]);
    let p = provider_for(config(ProviderKind::Meta, &server.base, "muse-spark-1.3", Some(KEY)));
    assert_eq!(p.egress(), Egress::Cloud { provider: ProviderKind::Meta });
    let (r, text, reasoning) = run(p.as_ref(), &CancelToken::new());
    let done = r.unwrap();
    assert_eq!((text.as_str(), reasoning.as_str()), ("Hola [1].", "Pienso."));
    assert_eq!(done.usage, Some(Usage { prompt_tokens: 20, completion_tokens: 6, ..Default::default() }));
    let req = server.request(0);
    assert_eq!(req.path, "/v1/chat/completions");
    assert_eq!(req.header("authorization"), Some(format!("Bearer {KEY}").as_str()));
    let body = req.json();
    assert_eq!(body["max_completion_tokens"], 256);
    assert!(body.get("max_tokens").is_none());
    assert_eq!(body["stream_options"]["include_usage"], true);
}

#[test]
fn tool_calls_by_index_and_history() {
    let s = chunk(r#"{"role":"assistant","content":null,"tool_calls":[{"index":0,"id":"call_abc123","type":"function","function":{"name":"search","arguments":"{\"query\":"}}]}"#, "null")
        + &chunk(r#"{"tool_calls":[{"index":0,"function":{"arguments":" \"lanzamiento\"}"}}]}"#, "null")
        + &chunk(r#"{"tool_calls":[{"index":1,"id":"call_def456","type":"function","function":{"name":"list","arguments":"{}"}}]}"#, "null")
        + &chunk("{}", "\"tool_calls\"")
        + USAGE
        + "data: [DONE]\n\n";
    let server = Server::start(vec![Reply::sse(&s)]);
    let p = provider_for(config(ProviderKind::Meta, &server.base, "muse-spark-1.3", Some(KEY)));
    let done = run_req(p.as_ref(), &tools_request(), &CancelToken::new()).0.unwrap();
    assert_eq!(done.tool_calls.len(), 2);
    assert_eq!(done.tool_calls[0].arguments, json!({"query": "lanzamiento"}));
    assert_eq!(done.tool_calls[1].id, "call_def456");
    let body = server.request(0).json();
    assert_eq!(body["tools"][0]["function"]["name"], "search");
    // Only "auto" is accepted, and it is the default: never sent.
    assert!(body.get("tool_choice").is_none());

    let server = Server::start(vec![Reply::sse(&(chunk(r#"{"content":"ok"}"#, "\"stop\"") + "data: [DONE]\n\n"))]);
    let p = provider_for(config(ProviderKind::Meta, &server.base, "muse-spark-1.3", Some(KEY)));
    let mut req = tools_request();
    req.messages.push(Message::assistant_calls("", done.tool_calls.clone()));
    req.messages.push(Message::tool_result("call_abc123", "uno"));
    req.messages.push(Message::tool_result("call_def456", "dos"));
    run_req(p.as_ref(), &req, &CancelToken::new()).0.unwrap();
    let m = server.request(0).json()["messages"].clone();
    assert_eq!(m[2]["tool_calls"][0]["id"], "call_abc123");
    assert_eq!(m[3], json!({"role": "tool", "content": "uno", "tool_call_id": "call_abc123"}));
    assert_eq!(m[4]["tool_call_id"], "call_def456");
}

#[test]
fn errors_from_the_docs() {
    let cases = [
        (401, format!(r#"{{"error":{{"message":"Invalid API key {KEY}","type":"authentication_error","param":null,"code":"invalid_api_key"}}}}"#), ErrorKind::Auth),
        (402, r#"{"error":{"message":"Billing is not configured","type":"billing_error","param":null,"code":"billing_not_configured"}}"#.to_string(), ErrorKind::BadRequest),
        (404, r#"{"error":{"message":"The model does not exist","type":"invalid_request_error","param":"model","code":"model_not_found"}}"#.to_string(), ErrorKind::ModelNotFound),
        (429, r#"{"error":{"message":"Rate limit exceeded","type":"rate_limit_error","param":null,"code":"rate_limit_exceeded"}}"#.to_string(), ErrorKind::RateLimit),
        (400, r#"{"error":{"message":"This model's maximum context length is only 1000000 tokens.","type":"invalid_request_error","param":null,"code":null}}"#.to_string(), ErrorKind::ContextTooLong),
        (503, r#"{"error":{"message":"overloaded","type":"server_error","param":null,"code":"service_overloaded"}}"#.to_string(), ErrorKind::Server),
    ];
    for (status, body, kind) in cases {
        let server = Server::start(vec![Reply::json(status, &body)]);
        let p = provider_for(config(ProviderKind::Meta, &server.base, "muse-spark-1.3", Some(KEY)));
        let e = run(p.as_ref(), &CancelToken::new()).0.unwrap_err();
        assert_eq!(e.kind, kind, "status {status}");
        assert_no_key(&e);
    }
}

#[test]
fn list_models_keeps_chat_models() {
    let server = Server::start(vec![Reply::json(
        200,
        r#"{"object":"list","data":[{"id":"muse-spark-1.3","object":"model","created":1,"owned_by":"meta"},{"id":"muse-ember-1.1","object":"model","created":1,"owned_by":"meta"},{"id":"muse-image-1.0","object":"model","created":1,"owned_by":"meta"},{"id":"muse-voice-transcribe-1.0","object":"model","created":1,"owned_by":"meta"},{"id":"sam-3.1","object":"model","created":1,"owned_by":"meta"}]}"#,
    )]);
    let p = provider_for(config(ProviderKind::Meta, &server.base, "muse-spark-1.3", Some(KEY)));
    assert_eq!(p.list_models().unwrap(), vec!["muse-spark-1.3".to_string(), "muse-ember-1.1".to_string()]);
    assert_eq!(server.request(0).path, "/v1/models");
}

#[test]
fn cancel_mid_stream() {
    let server = Server::start(vec![Reply::sse(&chunk(r#"{"content":"Primero"}"#, "null")).then(End::Stall)]);
    let p = provider_for(config(ProviderKind::Meta, &server.base, "muse-spark-1.3", Some(KEY)));
    assert_cancel_mid_stream(p.as_ref(), &server);
}
