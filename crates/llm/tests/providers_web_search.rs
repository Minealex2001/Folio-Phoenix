//! The providers' own web search (`ChatRequest::native_web_search`) against canned streams written after the
//! official examples:
//! - Gemini «Grounding with Google Search»: <https://ai.google.dev/gemini-api/docs/google-search> (response with
//!   `groundingMetadata`: `webSearchQueries`, `searchEntryPoint.renderedContent`, `groundingChunks[].web`).
//! - Claude web search tool: <https://platform.claude.com/docs/en/agents-and-tools/tool-use/web-search-tool>
//!   («Streaming» and «Response») and citations streaming: <https://platform.claude.com/docs/en/build-with-claude/citations>.

mod providers_support;

use folio_llm::*;
use providers_support::*;

fn searching(req: ChatRequest) -> ChatRequest {
    ChatRequest { native_web_search: true, ..req }
}

fn gemini_stream() -> String {
    let first = r#"{"candidates": [{"content": {"parts": [{"text": "Spain won Euro 2024, "}], "role": "model"}, "index": 0}]}"#;
    let last = r#"{"candidates": [{"content": {"parts": [{"text": "defeating England 2-1 in the final."}], "role": "model"}, "finishReason": "STOP", "index": 0,
      "groundingMetadata": {
        "webSearchQueries": ["UEFA Euro 2024 winner", "who won euro 2024"],
        "searchEntryPoint": {"renderedContent": "<!-- HTML and CSS for the search widget -->"},
        "groundingChunks": [
          {"web": {"uri": "https://vertexaisearch.cloud.google.com/grounding-api-redirect/AAA", "title": "aljazeera.com"}},
          {"web": {"uri": "https://vertexaisearch.cloud.google.com/grounding-api-redirect/BBB", "title": "uefa.com"}},
          {"web": {"uri": "https://vertexaisearch.cloud.google.com/grounding-api-redirect/AAA", "title": "aljazeera.com"}}
        ],
        "groundingSupports": [{"segment": {"startIndex": 0, "endIndex": 20, "text": "Spain won Euro 2024"}, "groundingChunkIndices": [0]}]
      }}],
      "usageMetadata": {"promptTokenCount": 8, "candidatesTokenCount": 12, "totalTokenCount": 20}}"#
        .replace('\n', " ");
    format!("data: {first}\r\n\r\ndata: {last}\r\n\r\n")
}

#[test]
fn gemini_grounding_with_google_search() {
    let server = Server::start_with_prefix(vec![Reply::sse(&gemini_stream())], "/v1beta");
    let p = provider_for(config(ProviderKind::Gemini, &server.base, "gemini-test", Some(KEY)));
    let (r, text, _) = run_req(p.as_ref(), &searching(request()), &CancelToken::new());
    let done = r.unwrap();
    assert_eq!(text, "Spain won Euro 2024, defeating England 2-1 in the final.");
    assert_eq!(
        done.web_citations,
        vec![
            WebCitation { url: "https://vertexaisearch.cloud.google.com/grounding-api-redirect/AAA".into(), title: "aljazeera.com".into() },
            WebCitation { url: "https://vertexaisearch.cloud.google.com/grounding-api-redirect/BBB".into(), title: "uefa.com".into() },
        ]
    );
    assert_eq!(done.web_searches, 2);
    assert_eq!(done.search_entry_point_html.as_deref(), Some("<!-- HTML and CSS for the search widget -->"));
    assert_eq!(server.request(0).json()["tools"], serde_json::json!([{ "google_search": {} }]));
}

#[test]
fn gemini_sends_google_search_only_when_asked_and_without_function_tools() {
    let plain = || Reply::sse(&gemini_stream());
    let server = Server::start_with_prefix(vec![plain(), plain()], "/v1beta");
    let p = provider_for(config(ProviderKind::Gemini, &server.base, "gemini-test", Some(KEY)));
    // Not asked: no tools at all.
    run_req(p.as_ref(), &request(), &CancelToken::new()).0.unwrap();
    assert!(server.request(0).json().get("tools").is_none());
    // Asked, with function tools: only the declarations (see gemini.rs, «Grounding with Google Search»).
    run_req(p.as_ref(), &searching(tools_request()), &CancelToken::new()).0.unwrap();
    let tools = server.request(1).json()["tools"].clone();
    assert_eq!(tools.as_array().unwrap().len(), 1);
    assert!(tools[0].get("functionDeclarations").is_some());
}

fn anthropic_stream() -> String {
    let events = [
        ("message_start", r#"{"type": "message_start", "message": {"id": "msg_abc123", "type": "message", "role": "assistant", "content": [], "usage": {"input_tokens": 6039, "output_tokens": 1}}}"#),
        ("content_block_start", r#"{"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}"#),
        ("content_block_delta", r#"{"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "I'll search. "}}"#),
        ("content_block_stop", r#"{"type": "content_block_stop", "index": 0}"#),
        ("content_block_start", r#"{"type": "content_block_start", "index": 1, "content_block": {"type": "server_tool_use", "id": "srvtoolu_xyz789", "name": "web_search"}}"#),
        ("content_block_delta", r#"{"type": "content_block_delta", "index": 1, "delta": {"type": "input_json_delta", "partial_json": "{\"query\":\"claude shannon birth date\"}"}}"#),
        ("content_block_stop", r#"{"type": "content_block_stop", "index": 1}"#),
        ("content_block_start", r#"{"type": "content_block_start", "index": 2, "content_block": {"type": "web_search_tool_result", "tool_use_id": "srvtoolu_xyz789", "content": [{"type": "web_search_result", "title": "Claude Shannon - Wikipedia", "url": "https://en.wikipedia.org/wiki/Claude_Shannon", "encrypted_content": "EqgfCioIARgBIiQ3YTAw", "page_age": "April 30, 2025"}, {"type": "web_search_result", "title": "Not cited", "url": "https://example.com/other", "encrypted_content": "Eq"}]}}"#),
        ("content_block_stop", r#"{"type": "content_block_stop", "index": 2}"#),
        ("content_block_start", r#"{"type": "content_block_start", "index": 3, "content_block": {"type": "text", "text": "", "citations": []}}"#),
        ("content_block_delta", r#"{"type": "content_block_delta", "index": 3, "delta": {"type": "citations_delta", "citation": {"type": "web_search_result_location", "url": "https://en.wikipedia.org/wiki/Claude_Shannon", "title": "Claude Shannon - Wikipedia", "encrypted_index": "Eo8BCioIAhgBIiQyYjQ0", "cited_text": "Claude Elwood Shannon (April 30, 1916 – February 24, 2001)"}}}"#),
        ("content_block_delta", r#"{"type": "content_block_delta", "index": 3, "delta": {"type": "text_delta", "text": "Claude Shannon was born on April 30, 1916."}}"#),
        ("content_block_delta", r#"{"type": "content_block_delta", "index": 3, "delta": {"type": "citations_delta", "citation": {"type": "web_search_result_location", "url": "https://en.wikipedia.org/wiki/Claude_Shannon", "title": "Claude Shannon - Wikipedia", "encrypted_index": "Eo8B", "cited_text": "Petoskey, Michigan"}}}"#),
        ("content_block_stop", r#"{"type": "content_block_stop", "index": 3}"#),
        ("message_delta", r#"{"type": "message_delta", "delta": {"stop_reason": "end_turn", "stop_sequence": null}, "usage": {"output_tokens": 931, "server_tool_use": {"web_search_requests": 1}}}"#),
        ("message_stop", r#"{"type": "message_stop"}"#),
    ];
    events.iter().map(|(e, d)| format!("event: {e}\ndata: {d}\n\n")).collect()
}

#[test]
fn anthropic_web_search_citations_and_count() {
    let server = Server::start(vec![Reply::sse(&anthropic_stream())]);
    let p = provider_for(config(ProviderKind::Anthropic, &server.base, "claude-test", Some(KEY)));
    let (r, text, _) = run_req(p.as_ref(), &searching(tools_request()), &CancelToken::new());
    let done = r.unwrap();
    assert_eq!(text, "I'll search. Claude Shannon was born on April 30, 1916.");
    assert_eq!(done.web_citations, vec![WebCitation { url: "https://en.wikipedia.org/wiki/Claude_Shannon".into(), title: "Claude Shannon - Wikipedia".into() }]);
    assert_eq!(done.web_searches, 1);
    assert!(done.tool_calls.is_empty(), "the server tool is not a client call: {:?}", done.tool_calls);
    assert!(done.search_entry_point_html.is_none());
    // Next to the client tools.
    let tools = server.request(0).json()["tools"].clone();
    let tools = tools.as_array().unwrap();
    assert_eq!(tools.len(), 3);
    assert_eq!(tools[2], serde_json::json!({ "type": "web_search_20250305", "name": "web_search", "max_uses": 3 }));
}

#[test]
fn anthropic_search_tool_only_when_asked() {
    let server = Server::start(vec![Reply::sse(&anthropic_stream()), Reply::sse(&anthropic_stream())]);
    let p = provider_for(config(ProviderKind::Anthropic, &server.base, "claude-test", Some(KEY)));
    run_req(p.as_ref(), &request(), &CancelToken::new()).0.unwrap();
    assert!(server.request(0).json().get("tools").is_none());
    run_req(p.as_ref(), &searching(request()), &CancelToken::new()).0.unwrap();
    assert_eq!(server.request(1).json()["tools"][0]["type"], "web_search_20250305");
}

#[test]
fn anthropic_pause_turn_is_a_cut() {
    let s = anthropic_stream().replace("\"end_turn\"", "\"pause_turn\"");
    let server = Server::start(vec![Reply::sse(&s)]);
    let p = provider_for(config(ProviderKind::Anthropic, &server.base, "claude-test", Some(KEY)));
    assert!(run_req(p.as_ref(), &searching(request()), &CancelToken::new()).0.unwrap().truncated);
}

#[test]
fn which_providers_search() {
    assert_eq!(ProviderKind::Gemini.native_web_search(), Some("Google (por Gemini)"));
    assert_eq!(ProviderKind::Anthropic.native_web_search(), Some("la búsqueda de Claude"));
    for k in [ProviderKind::OpenAi, ProviderKind::Mistral, ProviderKind::Meta, ProviderKind::DeepSeek, ProviderKind::Embedded, ProviderKind::Ollama, ProviderKind::LmStudio, ProviderKind::Copilot] {
        assert_eq!(k.native_web_search(), None, "{k:?}");
    }
}

#[test]
fn unsupported_provider_ignores_it() {
    let s = "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"ok\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n";
    let server = Server::start(vec![Reply::sse(s)]);
    let p = provider_for(config(ProviderKind::LmStudio, &server.base, "m", None));
    let done = run_req(p.as_ref(), &searching(request()), &CancelToken::new()).0.unwrap();
    assert!(done.web_citations.is_empty() && done.web_searches == 0);
    let body = server.request(0).json();
    assert!(body.get("tools").is_none() && body.get("web_search_options").is_none());
}

/// The fake search needs `FOLIO_QUILL_FAKE_NATIVE_SEARCH=1`; the env is process-wide, so this is the only test
/// here that sets it.
#[test]
fn fake_native_search() {
    let p = FakeProvider::new(FakeScript::Cite).with_delay(std::time::Duration::ZERO);
    let req = searching(ChatRequest { messages: vec![Message::user("hola")], ..Default::default() });
    let off = p.chat(&req, &CancelToken::new(), &mut |_| {}).unwrap();
    assert!(off.web_citations.is_empty() && off.web_searches == 0);
    // SAFETY: no other test in this binary reads or writes this variable.
    unsafe { std::env::set_var("FOLIO_QUILL_FAKE_NATIVE_SEARCH", "1") };
    assert_eq!(ProviderKind::Fake.native_web_search(), Some("la búsqueda de prueba"));
    let on = p.chat(&req, &CancelToken::new(), &mut |_| {}).unwrap();
    assert_eq!(on.web_citations, fake::fake_web_citations());
    assert_eq!(on.web_searches, 1);
    let not_asked = p.chat(&ChatRequest { native_web_search: false, ..req }, &CancelToken::new(), &mut |_| {}).unwrap();
    assert!(not_asked.web_citations.is_empty());
}
