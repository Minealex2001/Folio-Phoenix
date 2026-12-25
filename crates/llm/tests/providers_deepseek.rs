//! DeepSeek through OpenAiCompat, against canned streams written after the official docs
//! (<https://api-docs.deepseek.com/>, <https://api-docs.deepseek.com/api/create-chat-completion>,
//! <https://api-docs.deepseek.com/guides/thinking_mode>, <https://api-docs.deepseek.com/api/list-models>,
//! <https://api-docs.deepseek.com/quick_start/error_codes>).

mod providers_support;

use folio_llm::*;
use providers_support::*;
use serde_json::json;

fn chunk(delta: &str, finish: &str, usage: &str) -> String {
    format!(
        "data: {{\"id\":\"d1\",\"object\":\"chat.completion.chunk\",\"created\":1,\"model\":\"deepseek-flash\",\"choices\":[{{\"index\":0,\"delta\":{delta},\"finish_reason\":{finish}}}],\"usage\":{usage}}}\n\n"
    )
}

const USAGE: &str = r#"{"prompt_tokens":30,"completion_tokens":5,"total_tokens":35,"prompt_cache_hit_tokens":0,"prompt_cache_miss_tokens":30}"#;

#[test]
fn kind_metadata() {
    let k = ProviderKind::DeepSeek;
    assert_eq!((k.id(), k.label()), ("deepseek", "DeepSeek"));
    assert_eq!(ProviderKind::from_id("deepseek"), Some(k));
    assert!(k.needs_key() && !k.is_european() && !k.recommended());
    assert_eq!(k.default_base_url(), "https://api.deepseek.com");
    assert!(k.regions().is_empty());
    assert_eq!(Region::of_url(k.default_base_url()), None);
}

#[test]
fn streams_text_and_usage_with_thinking_off() {
    // Usage arrives on the last content chunk (no separate usage-only chunk).
    let s = chunk(r#"{"role":"assistant","content":""}"#, "null", "null")
        + &chunk(r#"{"content":"Hola"}"#, "null", "null")
        + &chunk(r#"{"content":" [1]."}"#, "\"stop\"", USAGE)
        + "data: [DONE]\n\n";
    let server = Server::start(vec![Reply::sse(&s)]);
    let p = provider_for(config(ProviderKind::DeepSeek, &server.base, "deepseek-flash", Some(KEY)));
    assert_eq!(p.egress(), Egress::Cloud { provider: ProviderKind::DeepSeek });
    let (r, text, _) = run(p.as_ref(), &CancelToken::new());
    let done = r.unwrap();
    assert_eq!(text, "Hola [1].");
    assert_eq!(done.usage, Some(Usage { prompt_tokens: 30, completion_tokens: 5, ..Default::default() }));
    let req = server.request(0);
    assert!(req.path.ends_with("/chat/completions"));
    assert_eq!(req.header("authorization"), Some(format!("Bearer {KEY}").as_str()));
    let body = req.json();
    assert_eq!(body["thinking"], json!({"type": "disabled"}));
    assert_eq!(body["max_tokens"], 256);
    assert_eq!(body["stream_options"]["include_usage"], true);
}

#[test]
fn reasoning_if_a_server_sends_it_anyway() {
    let s = chunk(r#"{"reasoning_content":"Pienso."}"#, "null", "null") + &chunk(r#"{"content":"Sí."}"#, "\"stop\"", USAGE) + "data: [DONE]\n\n";
    let server = Server::start(vec![Reply::sse(&s)]);
    let p = provider_for(config(ProviderKind::DeepSeek, &server.base, "deepseek-v4-pro", Some(KEY)));
    let (r, text, reasoning) = run(p.as_ref(), &CancelToken::new());
    r.unwrap();
    assert_eq!((text.as_str(), reasoning.as_str()), ("Sí.", "Pienso."));
}

#[test]
fn tool_calls_and_history() {
    let s = chunk(r#"{"role":"assistant","content":null,"tool_calls":[{"index":0,"id":"call_00_abc","type":"function","function":{"name":"search","arguments":"{\"query\":"}}]}"#, "null", "null")
        + &chunk(r#"{"tool_calls":[{"index":0,"function":{"arguments":" \"lanzamiento\"}"}}]}"#, "null", "null")
        + &chunk("{}", "\"tool_calls\"", USAGE)
        + "data: [DONE]\n\n";
    let server = Server::start(vec![Reply::sse(&s)]);
    let p = provider_for(config(ProviderKind::DeepSeek, &server.base, "deepseek-flash", Some(KEY)));
    let done = run_req(p.as_ref(), &tools_request(), &CancelToken::new()).0.unwrap();
    assert_eq!(done.tool_calls.len(), 1);
    assert_eq!(done.tool_calls[0].id, "call_00_abc");
    assert_eq!(done.tool_calls[0].arguments, json!({"query": "lanzamiento"}));
    let body = server.request(0).json();
    assert_eq!(body["tools"][0]["function"]["name"], "search");
    assert_eq!(body["thinking"]["type"], "disabled");

    let server = Server::start(vec![Reply::sse(&(chunk(r#"{"content":"ok"}"#, "\"stop\"", USAGE) + "data: [DONE]\n\n"))]);
    let p = provider_for(config(ProviderKind::DeepSeek, &server.base, "deepseek-flash", Some(KEY)));
    let mut req = tools_request();
    req.messages.push(Message::assistant_calls("", done.tool_calls.clone()));
    req.messages.push(Message::tool_result("call_00_abc", "uno"));
    run_req(p.as_ref(), &req, &CancelToken::new()).0.unwrap();
    let m = server.request(0).json()["messages"].clone();
    assert_eq!(m[2]["tool_calls"][0]["id"], "call_00_abc");
    assert_eq!(m[3], json!({"role": "tool", "content": "uno", "tool_call_id": "call_00_abc"}));
    // Thinking is off: no reasoning is ever replayed.
    assert!(m[2].get("reasoning_content").is_none());
}

#[test]
fn out_of_resources_is_an_error() {
    let s = chunk(r#"{"content":"Empie"}"#, "\"insufficient_system_resource\"", USAGE) + "data: [DONE]\n\n";
    let server = Server::start(vec![Reply::sse(&s)]);
    let p = provider_for(config(ProviderKind::DeepSeek, &server.base, "deepseek-flash", Some(KEY)));
    let e = run(p.as_ref(), &CancelToken::new()).0.unwrap_err();
    assert_eq!(e.kind, ErrorKind::Server);
    assert!(e.message.contains("DeepSeek"));
}

#[test]
fn errors_from_the_docs() {
    let cases = [
        (401, format!(r#"{{"error":{{"message":"Authentication Fails, Your api key: {KEY} is invalid","type":"authentication_error","param":null,"code":"invalid_request_error"}}}}"#), ErrorKind::Auth),
        (402, r#"{"error":{"message":"Insufficient Balance","type":"unknown_error","param":null,"code":"invalid_request_error"}}"#.to_string(), ErrorKind::BadRequest),
        (422, r#"{"error":{"message":"Invalid parameters","type":"invalid_request_error","param":null,"code":"invalid_request_error"}}"#.to_string(), ErrorKind::BadRequest),
        (429, r#"{"error":{"message":"Rate Limit Reached","type":"rate_limit_error","param":null,"code":"rate_limit"}}"#.to_string(), ErrorKind::RateLimit),
        (503, r#"{"error":{"message":"Server Overloaded","type":"server_error","param":null,"code":"server_error"}}"#.to_string(), ErrorKind::Server),
    ];
    for (status, body, kind) in cases {
        let server = Server::start(vec![Reply::json(status, &body)]);
        let p = provider_for(config(ProviderKind::DeepSeek, &server.base, "deepseek-flash", Some(KEY)));
        let e = run(p.as_ref(), &CancelToken::new()).0.unwrap_err();
        assert_eq!(e.kind, kind, "status {status}");
        if status == 402 {
            assert!(e.message.contains("saldo"), "{}", e.message);
        }
        assert_no_key(&e);
    }
}

#[test]
fn list_models() {
    let server = Server::start(vec![Reply::json(
        200,
        r#"{"object":"list","data":[{"id":"deepseek-flash","object":"model","owned_by":"deepseek","name":"DeepSeek-V4.1-Flash"},{"id":"deepseek-v4-pro","object":"model","owned_by":"deepseek"}]}"#,
    )]);
    let p = provider_for(config(ProviderKind::DeepSeek, &server.base, "deepseek-flash", Some(KEY)));
    assert_eq!(p.list_models().unwrap(), vec!["deepseek-flash".to_string(), "deepseek-v4-pro".to_string()]);
    assert!(server.request(0).path.ends_with("/models"));
}

#[test]
fn cancel_mid_stream() {
    let server = Server::start(vec![Reply::sse(&chunk(r#"{"content":"Primero"}"#, "null", "null")).then(End::Stall)]);
    let p = provider_for(config(ProviderKind::DeepSeek, &server.base, "deepseek-flash", Some(KEY)));
    assert_cancel_mid_stream(p.as_ref(), &server);
}

#[test]
fn model_context_from_the_model_list() {
    let server = Server::start(vec![Reply::json(200, r#"{"object":"list","data":[{"id":"deepseek-flash","object":"model","owned_by":"deepseek","context_window":1048576,"max_output_tokens":393216},{"id":"deepseek-v4-pro","object":"model","owned_by":"deepseek"}]}"#)]);
    let p = provider_for(config(ProviderKind::DeepSeek, &server.base, "deepseek-flash", Some(KEY)));
    assert_eq!(p.model_context_max().unwrap(), Some(1_048_576));
}
