//! GeminiProvider against canned `streamGenerateContent?alt=sse` streams written after the official reference
//! (<https://ai.google.dev/api/generate-content>, <https://ai.google.dev/api/models>).

mod providers_support;

use folio_llm::*;
use providers_support::*;

fn resp(parts: &str, finish: Option<&str>, usage: &str) -> String {
    let finish = finish.map(|f| format!(",\"finishReason\": \"{f}\"")).unwrap_or_default();
    format!(
        "data: {{\"candidates\": [{{\"content\": {{\"parts\": [{parts}],\"role\": \"model\"}}{finish},\"index\": 0}}],\"usageMetadata\": {usage},\"modelVersion\": \"gemini-test\"}}\r\n\r\n"
    )
}

fn stream(finish: &str) -> String {
    resp(r#"{"text": "Pensando…", "thought": true}"#, None, r#"{"promptTokenCount": 9, "totalTokenCount": 9}"#)
        + &resp(r#"{"text": "Hola"}"#, None, r#"{"promptTokenCount": 9, "candidatesTokenCount": 1, "totalTokenCount": 10}"#)
        + &resp(
            r#"{"text": " [1]."}"#,
            Some(finish),
            r#"{"promptTokenCount": 9, "candidatesTokenCount": 3, "thoughtsTokenCount": 2, "totalTokenCount": 14}"#,
        )
}

#[test]
fn streams_text_thoughts_and_usage() {
    let server = Server::start_with_prefix(vec![Reply::sse(&stream("STOP"))], "/v1beta");
    let p = provider_for(config(ProviderKind::Gemini, &server.base, "models/gemini-test", Some(KEY)));
    assert_eq!(p.model(), "gemini-test");
    let (r, text, reasoning) = run(p.as_ref(), &CancelToken::new());
    let done = r.unwrap();
    assert_eq!(text, "Hola [1].");
    assert_eq!(reasoning, "Pensando…");
    assert_eq!(done.usage, Some(Usage { prompt_tokens: 9, completion_tokens: 5, ..Default::default() }));
    assert!(!done.truncated);

    let req = server.request(0);
    assert_eq!(req.path, "/v1beta/models/gemini-test:streamGenerateContent?alt=sse");
    assert!(!req.path.contains(KEY));
    assert_eq!(req.header("x-goog-api-key"), Some(KEY));
    let body = req.json();
    assert_eq!(body["systemInstruction"]["parts"][0]["text"], "Eres Quill.");
    assert_eq!(body["contents"][0]["role"], "user");
    assert_eq!(body["contents"][0]["parts"][0]["text"], "¿Qué dice la nota?");
    assert_eq!(body["generationConfig"]["maxOutputTokens"], 256);
    assert_eq!(p.egress(), Egress::Cloud { provider: ProviderKind::Gemini });
}

#[test]
fn max_tokens_is_truncated() {
    let server = Server::start_with_prefix(vec![Reply::sse(&stream("MAX_TOKENS"))], "/v1beta");
    let p = provider_for(config(ProviderKind::Gemini, &server.base, "gemini-test", Some(KEY)));
    assert!(run(p.as_ref(), &CancelToken::new()).0.unwrap().truncated);
}

#[test]
fn stream_without_finish_reason_is_a_cut() {
    let s = resp(r#"{"text": "Hola"}"#, None, r#"{"promptTokenCount": 9}"#);
    let server = Server::start_with_prefix(vec![Reply::sse(&s)], "/v1beta");
    let p = provider_for(config(ProviderKind::Gemini, &server.base, "gemini-test", Some(KEY)));
    assert_eq!(run(p.as_ref(), &CancelToken::new()).0.unwrap_err().kind, ErrorKind::Network);
}

#[test]
fn connection_cut_mid_stream() {
    let s = resp(r#"{"text": "Hola"}"#, None, r#"{"promptTokenCount": 9}"#);
    let server = Server::start_with_prefix(vec![Reply::sse(&s).then(End::Cut)], "/v1beta");
    let p = provider_for(config(ProviderKind::Gemini, &server.base, "gemini-test", Some(KEY)));
    assert_eq!(run(p.as_ref(), &CancelToken::new()).0.unwrap_err().kind, ErrorKind::Network);
}

#[test]
fn http_errors() {
    let body = |code: u16, status: &str, msg: &str| format!(r#"{{"error":{{"code":{code},"message":"{msg}","status":"{status}"}}}}"#);
    let cases = [
        (400, body(400, "INVALID_ARGUMENT", &format!("API key not valid. Please pass a valid API key. ({KEY})")), ErrorKind::Auth),
        (403, body(403, "PERMISSION_DENIED", "denied"), ErrorKind::Auth),
        (429, body(429, "RESOURCE_EXHAUSTED", "quota"), ErrorKind::RateLimit),
        (404, body(404, "NOT_FOUND", "models/nope is not found for API version v1beta"), ErrorKind::ModelNotFound),
        (400, body(400, "INVALID_ARGUMENT", "The input token count (2000000) exceeds the maximum number of tokens allowed (1048576)."), ErrorKind::ContextTooLong),
        (500, body(500, "INTERNAL", "oops"), ErrorKind::Server),
        (400, body(400, "INVALID_ARGUMENT", "bad field"), ErrorKind::BadRequest),
    ];
    for (status, b, kind) in cases {
        let server = Server::start_with_prefix(vec![Reply::json(status, &b)], "/v1beta");
        let p = provider_for(config(ProviderKind::Gemini, &server.base, "gemini-test", Some(KEY)));
        let e = run(p.as_ref(), &CancelToken::new()).0.unwrap_err();
        assert_eq!(e.kind, kind, "status {status}: {b}");
        assert_no_key(&e);
    }
}

#[test]
fn blocked_answer() {
    let s = resp(r#"{"text": ""}"#, Some("SAFETY"), r#"{"promptTokenCount": 9}"#);
    let server = Server::start_with_prefix(vec![Reply::sse(&s)], "/v1beta");
    let p = provider_for(config(ProviderKind::Gemini, &server.base, "gemini-test", Some(KEY)));
    assert_eq!(run(p.as_ref(), &CancelToken::new()).0.unwrap_err().kind, ErrorKind::BadRequest);
}

#[test]
fn cancel_mid_stream_closes_the_connection() {
    let s = resp(r#"{"text": "Hola"}"#, None, r#"{"promptTokenCount": 9}"#);
    let server = Server::start_with_prefix(vec![Reply::sse(&s).then(End::Stall)], "/v1beta");
    let p = provider_for(config(ProviderKind::Gemini, &server.base, "gemini-test", Some(KEY)));
    assert_cancel_mid_stream(p.as_ref(), &server);
}

#[test]
fn list_models_filters_and_strips_prefix() {
    let page1 = r#"{"models":[
        {"name":"models/gemini-a","baseModelId":"gemini-a","version":"1","supportedGenerationMethods":["generateContent","countTokens"]},
        {"name":"models/embedding-x","supportedGenerationMethods":["embedContent"]}
    ],"nextPageToken":"tok/2"}"#;
    let page2 = r#"{"models":[{"name":"models/gemini-b","supportedGenerationMethods":["generateContent"]}]}"#;
    let server = Server::start_with_prefix(vec![Reply::json(200, page1), Reply::json(200, page2)], "/v1beta");
    let p = provider_for(config(ProviderKind::Gemini, &server.base, "gemini-a", Some(KEY)));
    assert_eq!(p.list_models().unwrap(), vec!["gemini-a".to_string(), "gemini-b".to_string()]);
    assert_eq!(server.request(0).path, "/v1beta/models?pageSize=1000");
    assert_eq!(server.request(1).path, "/v1beta/models?pageSize=1000&pageToken=tok%2F2");
    assert_eq!(server.request(1).header("x-goog-api-key"), Some(KEY));
}

#[test]
fn model_context_from_input_token_limit() {
    let server = Server::start_with_prefix(vec![Reply::json(200, r#"{"name":"models/gemini-a","inputTokenLimit":1048576,"outputTokenLimit":65536}"#)], "/v1beta");
    let p = provider_for(config(ProviderKind::Gemini, &server.base, "gemini-a", Some(KEY)));
    assert_eq!(p.model_context_max().unwrap(), Some(1_048_576));
    assert_eq!(server.request(0).path, "/v1beta/models/gemini-a");
}
