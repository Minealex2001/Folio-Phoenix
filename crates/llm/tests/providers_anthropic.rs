//! AnthropicProvider against canned streams written after the official streaming reference
//! (<https://platform.claude.com/docs/en/build-with-claude/streaming>) and errors page
//! (<https://platform.claude.com/docs/en/api/errors>).

mod providers_support;

use folio_llm::*;
use providers_support::*;

fn stream(stop_reason: &str) -> String {
    format!(
        "event: message_start
data: {{\"type\": \"message_start\", \"message\": {{\"id\": \"msg_1\", \"type\": \"message\", \"role\": \"assistant\", \"content\": [], \"model\": \"claude-test\", \"stop_reason\": null, \"stop_sequence\": null, \"usage\": {{\"input_tokens\": 25, \"output_tokens\": 1}}}}}}

event: content_block_start
data: {{\"type\": \"content_block_start\", \"index\": 0, \"content_block\": {{\"type\": \"thinking\", \"thinking\": \"\"}}}}

event: content_block_delta
data: {{\"type\": \"content_block_delta\", \"index\": 0, \"delta\": {{\"type\": \"thinking_delta\", \"thinking\": \"Miro la fuente 1.\"}}}}

event: content_block_delta
data: {{\"type\": \"content_block_delta\", \"index\": 0, \"delta\": {{\"type\": \"signature_delta\", \"signature\": \"EqQBCgIYAhIM\"}}}}

event: content_block_stop
data: {{\"type\": \"content_block_stop\", \"index\": 0}}

event: content_block_start
data: {{\"type\": \"content_block_start\", \"index\": 1, \"content_block\": {{\"type\": \"text\", \"text\": \"\"}}}}

event: ping
data: {{\"type\": \"ping\"}}

event: content_block_delta
data: {{\"type\": \"content_block_delta\",\"index\": 1,\"delta\": {{\"type\": \"text_delta\", \"text\": \"Hello\"}}}}

event: content_block_delta
data: {{\"type\": \"content_block_delta\",\"index\": 1,\"delta\": {{\"type\": \"text_delta\", \"text\": \"!\"}}}}

event: content_block_stop
data: {{\"type\": \"content_block_stop\", \"index\": 1}}

event: message_delta
data: {{\"type\": \"message_delta\", \"delta\": {{\"stop_reason\": \"{stop_reason}\", \"stop_sequence\":null}}, \"usage\": {{\"output_tokens\": 15}}}}

event: message_stop
data: {{\"type\": \"message_stop\"}}

"
    )
}

#[test]
fn streams_text_thinking_and_usage() {
    let server = Server::start(vec![Reply::sse(&stream("end_turn"))]);
    let p = provider_for(config(ProviderKind::Anthropic, &server.base, "claude-test", Some(KEY)));
    let (r, text, reasoning) = run(p.as_ref(), &CancelToken::new());
    let done = r.unwrap();
    assert_eq!(text, "Hello!");
    assert_eq!(reasoning, "Miro la fuente 1.");
    assert_eq!(done.usage, Some(Usage { prompt_tokens: 25, completion_tokens: 15, ..Default::default() }));
    assert!(!done.truncated);

    let req = server.request(0);
    assert_eq!(req.path, "/v1/messages");
    assert_eq!(req.header("x-api-key"), Some(KEY));
    assert_eq!(req.header("anthropic-version"), Some("2023-06-01"));
    assert_eq!(req.header("authorization"), None);
    let body = req.json();
    assert_eq!(body["system"], "Eres Quill.");
    assert_eq!(body["stream"], true);
    assert_eq!(body["max_tokens"], 256);
    assert_eq!(body["messages"].as_array().unwrap().len(), 1);
    assert_eq!(body["messages"][0]["role"], "user");
    assert_eq!(p.egress(), Egress::Cloud { provider: ProviderKind::Anthropic });
}

#[test]
fn max_tokens_is_truncated() {
    let server = Server::start(vec![Reply::sse(&stream("max_tokens"))]);
    let p = provider_for(config(ProviderKind::Anthropic, &server.base, "claude-test", Some(KEY)));
    assert!(run(p.as_ref(), &CancelToken::new()).0.unwrap().truncated);
}

#[test]
fn error_event_mid_stream() {
    let s = stream("end_turn");
    let cut = s.rfind("event: content_block_stop").unwrap();
    let s = format!(
        "{}event: error\ndata: {{\"type\": \"error\", \"error\": {{\"type\": \"overloaded_error\", \"message\": \"Overloaded\"}}}}\n\n",
        &s[..cut]
    );
    let server = Server::start(vec![Reply::sse(&s)]);
    let p = provider_for(config(ProviderKind::Anthropic, &server.base, "claude-test", Some(KEY)));
    let e = run(p.as_ref(), &CancelToken::new()).0.unwrap_err();
    assert_eq!(e.kind, ErrorKind::Server);
    assert!(e.message.contains("saturado"), "{}", e.message);
}

#[test]
fn stream_without_message_stop_is_a_cut() {
    let s = stream("end_turn");
    let s = &s[..s.find("event: message_stop").unwrap()];
    let server = Server::start(vec![Reply::sse(s)]);
    let p = provider_for(config(ProviderKind::Anthropic, &server.base, "claude-test", Some(KEY)));
    assert_eq!(run(p.as_ref(), &CancelToken::new()).0.unwrap_err().kind, ErrorKind::Network);
}

#[test]
fn connection_cut_mid_stream() {
    let s = stream("end_turn");
    let s = &s[..s.rfind("event: content_block_stop").unwrap()];
    let server = Server::start(vec![Reply::sse(s).then(End::Cut)]);
    let p = provider_for(config(ProviderKind::Anthropic, &server.base, "claude-test", Some(KEY)));
    assert_eq!(run(p.as_ref(), &CancelToken::new()).0.unwrap_err().kind, ErrorKind::Network);
}

#[test]
fn http_errors() {
    let body = |ty: &str, msg: &str| format!(r#"{{"type":"error","error":{{"type":"{ty}","message":"{msg}"}},"request_id":"req_1"}}"#);
    let cases = [
        (401, body("authentication_error", &format!("invalid x-api-key {KEY}")), ErrorKind::Auth),
        (403, body("permission_error", "no"), ErrorKind::Auth),
        (429, body("rate_limit_error", "slow down"), ErrorKind::RateLimit),
        (404, body("not_found_error", "model: claude-nope"), ErrorKind::ModelNotFound),
        (400, body("invalid_request_error", "prompt is too long: 250000 tokens > 200000 maximum"), ErrorKind::ContextTooLong),
        (413, body("request_too_large", "too big"), ErrorKind::ContextTooLong),
        (500, body("api_error", "oops"), ErrorKind::Server),
        (529, body("overloaded_error", "Overloaded"), ErrorKind::Server),
        (400, body("invalid_request_error", "messages: field required"), ErrorKind::BadRequest),
    ];
    for (status, b, kind) in cases {
        let server = Server::start(vec![Reply::json(status, &b)]);
        let p = provider_for(config(ProviderKind::Anthropic, &server.base, "claude-test", Some(KEY)));
        let e = run(p.as_ref(), &CancelToken::new()).0.unwrap_err();
        assert_eq!(e.kind, kind, "status {status}");
        assert_no_key(&e);
    }
}

#[test]
fn cancel_mid_stream_closes_the_connection() {
    let s = stream("end_turn");
    let s = &s[..s.rfind("event: content_block_stop").unwrap()];
    let server = Server::start(vec![Reply::sse(s).then(End::Stall)]);
    let p = provider_for(config(ProviderKind::Anthropic, &server.base, "claude-test", Some(KEY)));
    assert_cancel_mid_stream(p.as_ref(), &server);
}

#[test]
fn list_models_follows_pages() {
    let page1 = r#"{"data":[{"type":"model","id":"claude-a","display_name":"A","created_at":"2026-01-01T00:00:00Z"}],"has_more":true,"first_id":"claude-a","last_id":"claude-a"}"#;
    let page2 = r#"{"data":[{"type":"model","id":"claude-b","display_name":"B","created_at":"2026-01-01T00:00:00Z"}],"has_more":false,"first_id":"claude-b","last_id":"claude-b"}"#;
    let server = Server::start(vec![Reply::json(200, page1), Reply::json(200, page2)]);
    let p = provider_for(config(ProviderKind::Anthropic, &server.base, "claude-a", Some(KEY)));
    assert_eq!(p.list_models().unwrap(), vec!["claude-a".to_string(), "claude-b".to_string()]);
    assert_eq!(server.request(0).path, "/v1/models?limit=1000");
    assert_eq!(server.request(1).path, "/v1/models?limit=1000&after_id=claude-a");
    assert_eq!(server.request(1).header("x-api-key"), Some(KEY));
}

#[test]
fn model_context_from_max_input_tokens() {
    let server = Server::start(vec![Reply::json(200, r#"{"type":"model","id":"claude-a","display_name":"A","created_at":"2026-01-01T00:00:00Z","max_input_tokens":200000,"max_tokens":64000}"#)]);
    let p = provider_for(config(ProviderKind::Anthropic, &server.base, "claude-a", Some(KEY)));
    assert_eq!(p.model_context_max().unwrap(), Some(200_000));
    assert_eq!(server.request(0).path, "/v1/models/claude-a");
}
