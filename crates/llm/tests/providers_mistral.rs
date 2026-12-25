//! Mistral AI through OpenAiCompat, against canned streams written after the official docs
//! (<https://docs.mistral.ai/api/endpoint/chat>, <https://docs.mistral.ai/inference/conversations/chat-completion>,
//! <https://docs.mistral.ai/api/endpoint/models>): usage only in the final chunk, `model_length`, array content
//! with `thinking` chunks, `{"detail": …}` error bodies.

mod providers_support;

use folio_llm::*;
use providers_support::*;

fn chunk(delta: &str, finish: &str, usage: &str) -> String {
    format!(
        "data: {{\"id\":\"cmpl-1\",\"object\":\"chat.completion.chunk\",\"created\":1,\"model\":\"mistral-test\",\"choices\":[{{\"index\":0,\"delta\":{delta},\"finish_reason\":{finish}}}],\"usage\":{usage}}}\n\n"
    )
}

fn stream(finish: &str) -> String {
    chunk(r#"{"role":"assistant","content":""}"#, "null", "null")
        + &chunk(r#"{"content":"384"}"#, "null", "null")
        + &chunk(
            r#"{"content":"400"}"#,
            &format!("\"{finish}\""),
            r#"{"prompt_tokens":19,"completion_tokens":7,"total_tokens":26}"#,
        )
        + "data: [DONE]\n\n"
}

#[test]
fn kind_metadata() {
    let k = ProviderKind::Mistral;
    assert_eq!((k.id(), k.label()), ("mistral", "Mistral AI"));
    assert_eq!(ProviderKind::from_id("mistral"), Some(k));
    assert!(k.needs_key() && k.is_european() && k.recommended());
    // EU endpoint by default (https://docs.mistral.ai/studio-api/regional-inference).
    assert_eq!(k.default_base_url(), "https://api.eu.mistral.ai/v1");
    assert_eq!(Region::of_url(k.default_base_url()), Some(Region::Eu));
    assert!(!ProviderKind::OpenAi.recommended() && !ProviderKind::Gemini.is_european());
    assert!(ProviderKind::Embedded.recommended() && ProviderKind::Ollama.recommended() && ProviderKind::LmStudio.recommended());
}

#[test]
fn streams_tokens_and_final_usage() {
    let server = Server::start(vec![Reply::sse(&stream("stop"))]);
    let p = provider_for(config(ProviderKind::Mistral, &server.base, "mistral-test", Some(KEY)));
    assert_eq!(p.egress(), Egress::Cloud { provider: ProviderKind::Mistral });
    let (r, text, _) = run(p.as_ref(), &CancelToken::new());
    let done = r.unwrap();
    assert_eq!(text, "384400");
    assert_eq!(done.usage, Some(Usage { prompt_tokens: 19, completion_tokens: 7, ..Default::default() }));
    assert!(!done.truncated);

    let req = server.request(0);
    assert_eq!(req.path, "/v1/chat/completions");
    assert_eq!(req.header("authorization"), Some(format!("Bearer {KEY}").as_str()));
    let body = req.json();
    assert_eq!(body["stream"], true);
    assert_eq!(body["max_tokens"], 256);
    assert!(body.get("stream_options").is_none());
    assert!(body.get("max_completion_tokens").is_none());
}

#[test]
fn length_and_model_length_are_truncated() {
    for f in ["length", "model_length"] {
        let server = Server::start(vec![Reply::sse(&stream(f))]);
        let p = provider_for(config(ProviderKind::Mistral, &server.base, "mistral-test", Some(KEY)));
        assert!(run(p.as_ref(), &CancelToken::new()).0.unwrap().truncated, "{f}");
    }
}

#[test]
fn array_content_with_thinking_chunks() {
    let s = chunk(
        r#"{"role":"assistant","content":[{"type":"thinking","thinking":[{"type":"text","text":"Pienso."}]}]}"#,
        "null",
        "null",
    ) + &chunk(r#"{"content":[{"type":"text","text":"Hecho [1]."}]}"#, "\"stop\"", r#"{"prompt_tokens":3,"completion_tokens":4,"total_tokens":7}"#)
        + "data: [DONE]\n\n";
    let server = Server::start(vec![Reply::sse(&s)]);
    let p = provider_for(config(ProviderKind::Mistral, &server.base, "magistral-test", Some(KEY)));
    let (r, text, reasoning) = run(p.as_ref(), &CancelToken::new());
    r.unwrap();
    assert_eq!((text.as_str(), reasoning.as_str()), ("Hecho [1].", "Pienso."));
}

#[test]
fn http_errors_never_show_the_key() {
    let cases = [
        (401, format!(r#"{{"detail":"Unauthorized: {KEY}"}}"#), ErrorKind::Auth),
        (429, r#"{"object":"error","message":"Requests rate limit exceeded","type":"rate_limited","code":"1300"}"#.to_string(), ErrorKind::RateLimit),
        (422, r#"{"detail":[{"type":"extra_forbidden","loc":["body","foo"],"msg":"Extra inputs are not permitted"}]}"#.to_string(), ErrorKind::BadRequest),
        (400, r#"{"object":"error","message":"Prompt contains 40000 tokens, too large for model with 32768 maximum context length","type":"invalid_request_error"}"#.to_string(), ErrorKind::ContextTooLong),
        (500, format!(r#"{{"detail":"Internal error {KEY}"}}"#), ErrorKind::Server),
    ];
    for (status, body, kind) in cases {
        let server = Server::start(vec![Reply::json(status, &body)]);
        let p = provider_for(config(ProviderKind::Mistral, &server.base, "mistral-test", Some(KEY)));
        let e = run(p.as_ref(), &CancelToken::new()).0.unwrap_err();
        assert_eq!(e.kind, kind, "status {status}");
        assert_no_key(&e);
    }
}

#[test]
fn cancel_mid_stream_closes_the_connection() {
    let s = chunk(r#"{"content":"Primero"}"#, "null", "null");
    let server = Server::start(vec![Reply::sse(&s).then(End::Stall)]);
    let p = provider_for(config(ProviderKind::Mistral, &server.base, "mistral-test", Some(KEY)));
    assert_cancel_mid_stream(p.as_ref(), &server);
}

#[test]
fn list_models_keeps_chat_models() {
    let server = Server::start(vec![Reply::json(
        200,
        r#"{"object":"list","data":[
            {"id":"mistral-small-latest","object":"model","type":"base","capabilities":{"completion_chat":true,"function_calling":true}},
            {"id":"mistral-embed","object":"model","type":"base","capabilities":{"completion_chat":false}}
        ]}"#,
    )]);
    let p = provider_for(config(ProviderKind::Mistral, &server.base, "mistral-small-latest", Some(KEY)));
    assert_eq!(p.list_models().unwrap(), vec!["mistral-small-latest".to_string()]);
    assert_eq!(server.request(0).path, "/v1/models");
}

#[test]
fn model_context_from_the_model_card() {
    let server = Server::start(vec![Reply::json(200, r#"{"id":"mistral-small-latest","object":"model","max_context_length":131072,"capabilities":{"completion_chat":true}}"#)]);
    let p = provider_for(config(ProviderKind::Mistral, &server.base, "mistral-small-latest", Some(KEY)));
    assert_eq!(p.model_context_max().unwrap(), Some(131_072));
    assert_eq!(server.request(0).path, "/v1/models/mistral-small-latest");
}
