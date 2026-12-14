//! Tool calling (function calling) in every provider, against local HTTP stand-ins with streams written after each
//! provider's official docs (cited in `src/openai.rs`, `src/anthropic.rs`, `src/gemini.rs`): the tools go out in
//! the provider's own shape, streamed pieces are joined into complete calls (split JSON, parallel calls), the
//! history goes back in the provider's format, invalid arguments are kept raw, «no tools» errors are mapped and
//! cancelling in the middle of a call still closes the connection.

mod providers_support;

use folio_llm::*;
use providers_support::*;
use serde_json::{Value, json};

fn call(id: &str, name: &str, args: Value) -> ToolCall {
    ToolCall { id: id.into(), name: name.into(), raw: args.to_string(), arguments: args, valid_json: true }
}

/// A conversation after one round of two parallel calls: system, user, assistant (text + calls), two results.
fn history_request(id1: &str, id2: &str) -> ChatRequest {
    ChatRequest {
        messages: vec![
            Message::system("Eres Quill."),
            Message::user("¿Qué hay sobre el lanzamiento?"),
            Message::assistant_calls(
                "Busco.",
                vec![call(id1, "buscar", json!({"consulta": "lanzamiento"})), call(id2, "listar", json!({}))],
            ),
            Message::tool_result(id1, "<fuente n=\"1\">El lanzamiento es el martes.</fuente>"),
            Message::tool_result(id2, "[\"Inicio\",\"Lanzamiento\"]"),
        ],
        tools: tools(),
        ..request()
    }
}

// ---------------------------------------------------------------------------------------------------------------
// OpenAI-compatible
// ---------------------------------------------------------------------------------------------------------------

fn oa_chunk(delta: &str, finish: &str) -> String {
    format!(
        "data: {{\"id\":\"chatcmpl-1\",\"object\":\"chat.completion.chunk\",\"created\":1,\"model\":\"gpt-test\",\"choices\":[{{\"index\":0,\"delta\":{delta},\"logprobs\":null,\"finish_reason\":{finish}}}],\"usage\":null}}\n\n"
    )
}

/// Text, then two parallel calls whose arguments arrive split in several pieces, the second interleaved.
fn oa_two_calls() -> String {
    let mut s = String::new();
    s += &oa_chunk(r#"{"role":"assistant","content":"Miro "}"#, "null");
    s += &oa_chunk(r#"{"content":"tus notas."}"#, "null");
    s += &oa_chunk(r#"{"tool_calls":[{"index":0,"id":"call_abc","type":"function","function":{"name":"buscar","arguments":""}}]}"#, "null");
    s += &oa_chunk(r#"{"tool_calls":[{"index":0,"function":{"arguments":"{\"cons"}}]}"#, "null");
    s += &oa_chunk(r#"{"tool_calls":[{"index":1,"id":"call_def","type":"function","function":{"name":"listar","arguments":""}}]}"#, "null");
    s += &oa_chunk(r#"{"tool_calls":[{"index":0,"function":{"arguments":"ulta\": \"lanza"}}]}"#, "null");
    s += &oa_chunk(r#"{"tool_calls":[{"index":0,"function":{"arguments":"miento\"}"}}]}"#, "null");
    s += &oa_chunk(r#"{"tool_calls":[{"index":1,"function":{"arguments":"{}"}}]}"#, "null");
    s += &oa_chunk("{}", "\"tool_calls\"");
    s += "data: {\"id\":\"chatcmpl-1\",\"object\":\"chat.completion.chunk\",\"choices\":[],\"usage\":{\"prompt_tokens\":40,\"completion_tokens\":20,\"total_tokens\":60}}\n\n";
    s += "data: [DONE]\n\n";
    s
}

#[test]
fn openai_sends_tools_and_joins_streamed_parallel_calls() {
    let server = Server::start(vec![Reply::sse(&oa_two_calls())]);
    let p = provider_for(config(ProviderKind::OpenAi, &server.base, "gpt-test", Some(KEY)));
    let (r, text, _) = run_req(p.as_ref(), &tools_request(), &CancelToken::new());
    let done = r.unwrap();
    assert_eq!(text, "Miro tus notas.");
    assert!(!done.truncated);
    assert_eq!(done.tool_calls.len(), 2);
    let (a, b) = (&done.tool_calls[0], &done.tool_calls[1]);
    assert_eq!((a.id.as_str(), a.name.as_str()), ("call_abc", "buscar"));
    assert!(a.valid_json);
    assert_eq!(a.arguments, json!({"consulta": "lanzamiento"}));
    assert_eq!(a.raw, "{\"consulta\": \"lanzamiento\"}");
    assert_eq!((b.id.as_str(), b.name.as_str(), &b.arguments), ("call_def", "listar", &json!({})));

    let body = server.request(0).json();
    let tools = body["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 2);
    assert_eq!(tools[0]["type"], "function");
    assert_eq!(tools[0]["function"]["name"], "buscar");
    assert_eq!(tools[0]["function"]["description"], "Busca en la libreta.");
    assert_eq!(tools[0]["function"]["parameters"]["required"][0], "consulta");
    // Automatic choice: nothing forced; OpenAI keeps its default parallel calls.
    assert!(body.get("tool_choice").is_none());
    assert!(body.get("parallel_tool_calls").is_none());
}

#[test]
fn without_tools_nothing_is_sent() {
    let server = Server::start(vec![Reply::sse(&(oa_chunk(r#"{"content":"Hola"}"#, "\"stop\"") + "data: [DONE]\n\n"))]);
    let p = provider_for(config(ProviderKind::OpenAi, &server.base, "gpt-test", Some(KEY)));
    let done = run(p.as_ref(), &CancelToken::new()).0.unwrap();
    assert!(done.tool_calls.is_empty());
    assert!(server.request(0).json().get("tools").is_none());
}

#[test]
fn embedded_engine_asks_for_parallel_calls() {
    // llama-server keeps parallel calls off unless `parallel_tool_calls: true` (llama.cpp function-calling docs).
    let server = Server::start(vec![Reply::sse(&oa_two_calls())]);
    let p = provider_for(config(ProviderKind::Embedded, &server.base, "qwen", None));
    let done = run_req(p.as_ref(), &tools_request(), &CancelToken::new()).0.unwrap();
    assert_eq!(done.tool_calls.len(), 2);
    assert_eq!(server.request(0).json()["parallel_tool_calls"], true);
}

#[test]
fn openai_history_round_trip() {
    let server = Server::start(vec![Reply::sse(&(oa_chunk(r#"{"content":"El martes [1]."}"#, "\"stop\"") + "data: [DONE]\n\n"))]);
    let p = provider_for(config(ProviderKind::LmStudio, &server.base, "qwen3", None));
    let (r, text, _) = run_req(p.as_ref(), &history_request("call_abc", "call_def"), &CancelToken::new());
    assert!(r.unwrap().tool_calls.is_empty());
    assert_eq!(text, "El martes [1].");
    let m = server.request(0).json()["messages"].clone();
    assert_eq!(m.as_array().unwrap().len(), 5);
    assert_eq!(m[2]["role"], "assistant");
    assert_eq!(m[2]["content"], "Busco.");
    assert_eq!(m[2]["tool_calls"][0]["id"], "call_abc");
    assert_eq!(m[2]["tool_calls"][0]["type"], "function");
    assert_eq!(m[2]["tool_calls"][0]["function"]["name"], "buscar");
    // Arguments go back as a JSON string.
    let args: Value = serde_json::from_str(m[2]["tool_calls"][0]["function"]["arguments"].as_str().unwrap()).unwrap();
    assert_eq!(args, json!({"consulta": "lanzamiento"}));
    assert_eq!(m[2]["tool_calls"][1]["function"]["arguments"], "{}");
    assert_eq!(m[3], json!({"role": "tool", "content": "<fuente n=\"1\">El lanzamiento es el martes.</fuente>", "tool_call_id": "call_abc"}));
    assert_eq!(m[4]["tool_call_id"], "call_def");
    assert!(m[3].get("name").is_none());
}

#[test]
fn invalid_json_arguments_are_kept_raw() {
    let s = oa_chunk(r#"{"tool_calls":[{"index":0,"id":"call_1","type":"function","function":{"name":"buscar","arguments":"{\"consulta\": "}}]}"#, "null")
        + &oa_chunk("{}", "\"tool_calls\"")
        + "data: [DONE]\n\n";
    let server = Server::start(vec![Reply::sse(&s)]);
    let p = provider_for(config(ProviderKind::LmStudio, &server.base, "m", None));
    let done = run_req(p.as_ref(), &tools_request(), &CancelToken::new()).0.unwrap();
    let c = &done.tool_calls[0];
    assert!(!c.valid_json);
    assert_eq!(c.arguments, Value::Null);
    assert_eq!(c.raw, "{\"consulta\": ");

    // Sent back, the invalid arguments become `{}` (llama-server would reject the request otherwise).
    let server = Server::start(vec![Reply::sse(&(oa_chunk(r#"{"content":"ok"}"#, "\"stop\"") + "data: [DONE]\n\n"))]);
    let p = provider_for(config(ProviderKind::LmStudio, &server.base, "m", None));
    let req = ChatRequest {
        messages: vec![Message::user("x"), Message::assistant_calls("", vec![c.clone()]), Message::tool_result("call_1", "error")],
        ..tools_request()
    };
    run_req(p.as_ref(), &req, &CancelToken::new()).0.unwrap();
    assert_eq!(server.request(0).json()["messages"][1]["tool_calls"][0]["function"]["arguments"], "{}");
}

#[test]
fn calls_without_ids_or_indexes_get_ids() {
    // A server that omits `index` and `id`: pieces continue the latest call; an id is generated.
    let s = oa_chunk(r#"{"tool_calls":[{"function":{"name":"buscar","arguments":"{\"consulta\":"}}]}"#, "null")
        + &oa_chunk(r#"{"tool_calls":[{"function":{"arguments":"\"x\"}"}}]}"#, "null")
        + &oa_chunk("{}", "\"tool_calls\"");
    let server = Server::start(vec![Reply::sse(&s)]);
    let p = provider_for(config(ProviderKind::LmStudio, &server.base, "m", None));
    let done = run_req(p.as_ref(), &tools_request(), &CancelToken::new()).0.unwrap();
    assert_eq!(done.tool_calls.len(), 1);
    assert_eq!(done.tool_calls[0].arguments, json!({"consulta": "x"}));
    assert!(!done.tool_calls[0].id.is_empty());
}

#[test]
fn ollama_model_without_tools() {
    let body = r#"{"error":{"message":"registry.ollama.ai/library/gemma3:latest does not support tools","type":"invalid_request_error","param":null,"code":null}}"#;
    let server = Server::start(vec![Reply::json(400, body)]);
    let p = provider_for(config(ProviderKind::LmStudio, &server.base, "gemma3", None));
    let e = run_req(p.as_ref(), &tools_request(), &CancelToken::new()).0.unwrap_err();
    assert_eq!(e.kind, ErrorKind::ToolsUnsupported);
    assert_eq!(e.message, "El modelo «gemma3» de LM Studio no puede usar herramientas.");
    assert!(!e.message.contains("registry"));
}

#[test]
fn llama_server_without_jinja_and_key_never_shown() {
    let server = Server::start(vec![Reply::json(400, r#"{"error":{"code":400,"message":"tools param requires --jinja flag","type":"invalid_request_error"}}"#)]);
    let p = provider_for(config(ProviderKind::Embedded, &server.base, "qwen", Some(KEY)));
    let e = run_req(p.as_ref(), &tools_request(), &CancelToken::new()).0.unwrap_err();
    assert_eq!(e.kind, ErrorKind::ToolsUnsupported);
    assert_no_key(&e);

    // A cloud 400 that names tools and echoes the key: mapped, key not shown.
    let body = format!(r#"{{"error":{{"message":"Tools are not supported for this model (key {KEY})","type":"invalid_request_error"}}}}"#);
    let server = Server::start(vec![Reply::json(400, &body)]);
    let p = provider_for(config(ProviderKind::OpenAi, &server.base, "gpt-test", Some(KEY)));
    let e = run_req(p.as_ref(), &tools_request(), &CancelToken::new()).0.unwrap_err();
    assert_eq!(e.kind, ErrorKind::ToolsUnsupported);
    assert_no_key(&e);
}

#[test]
fn openai_cancel_in_the_middle_of_a_call() {
    let s = oa_chunk(r#"{"content":"Miro"}"#, "null")
        + &oa_chunk(r#"{"tool_calls":[{"index":0,"id":"call_abc","type":"function","function":{"name":"buscar","arguments":"{\"cons"}}]}"#, "null");
    let server = Server::start(vec![Reply::sse(&s).then(End::Stall)]);
    let p = provider_for(config(ProviderKind::Embedded, &server.base, "m", None));
    assert_cancel_mid_stream_with(p.as_ref(), &server, &tools_request());
}

#[test]
fn openai_stream_cut_in_a_call_is_an_error() {
    let s = oa_chunk(r#"{"tool_calls":[{"index":0,"id":"call_abc","type":"function","function":{"name":"buscar","arguments":"{\"cons"}}]}"#, "null");
    let server = Server::start(vec![Reply::sse(&s)]);
    let p = provider_for(config(ProviderKind::LmStudio, &server.base, "m", None));
    assert_eq!(run_req(p.as_ref(), &tools_request(), &CancelToken::new()).0.unwrap_err().kind, ErrorKind::Network);
}

// ---------------------------------------------------------------------------------------------------------------
// Mistral
// ---------------------------------------------------------------------------------------------------------------

#[test]
fn mistral_whole_calls_in_one_delta_and_ids() {
    // Mistral: calls may come whole in one delta (both with index 0, distinct ids), arguments as a string or object.
    let s = "data: {\"id\":\"c\",\"object\":\"chat.completion.chunk\",\"model\":\"mistral-test\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"\",\"tool_calls\":[{\"id\":\"D681PevKs\",\"function\":{\"name\":\"buscar\",\"arguments\":\"{\\\"consulta\\\": \\\"lanzamiento\\\"}\"},\"index\":0},{\"id\":\"x9Kq2LmZa\",\"function\":{\"name\":\"listar\",\"arguments\":{}},\"index\":0}]},\"finish_reason\":\"tool_calls\"}],\"usage\":{\"prompt_tokens\":10,\"completion_tokens\":5,\"total_tokens\":15}}\n\ndata: [DONE]\n\n";
    let server = Server::start(vec![Reply::sse(s)]);
    let p = provider_for(config(ProviderKind::Mistral, &server.base, "mistral-test", Some(KEY)));
    let done = run_req(p.as_ref(), &tools_request(), &CancelToken::new()).0.unwrap();
    assert_eq!(done.tool_calls.len(), 2);
    assert_eq!(done.tool_calls[0].id, "D681PevKs");
    assert_eq!(done.tool_calls[0].arguments, json!({"consulta": "lanzamiento"}));
    assert_eq!((done.tool_calls[1].name.as_str(), &done.tool_calls[1].arguments), ("listar", &json!({})));
    assert!(server.request(0).json().get("tool_choice").is_none());
}

#[test]
fn mistral_history_maps_foreign_ids_and_names_results() {
    let server = Server::start(vec![Reply::sse(&(oa_chunk(r#"{"content":"ok"}"#, "\"stop\"") + "data: [DONE]\n\n"))]);
    let p = provider_for(config(ProviderKind::Mistral, &server.base, "mistral-test", Some(KEY)));
    // One id of Mistral's own form, one from another provider (Anthropic's).
    run_req(p.as_ref(), &history_request("D681PevKs", "toolu_01A09q90qw90lq917835lq9"), &CancelToken::new()).0.unwrap();
    let m = server.request(0).json()["messages"].clone();
    assert_eq!(m[2]["tool_calls"][0]["id"], "D681PevKs");
    let mapped = m[2]["tool_calls"][1]["id"].as_str().unwrap().to_string();
    assert_eq!(mapped.len(), 9);
    assert!(mapped.bytes().all(|b| b.is_ascii_alphanumeric()));
    assert_eq!(m[3]["tool_call_id"], "D681PevKs");
    assert_eq!(m[4]["tool_call_id"], mapped.as_str());
    assert_eq!(m[3]["name"], "buscar");
    assert_eq!(m[4]["name"], "listar");
}

// ---------------------------------------------------------------------------------------------------------------
// Anthropic
// ---------------------------------------------------------------------------------------------------------------

fn ev(name: &str, data: &str) -> String {
    format!("event: {name}\ndata: {data}\n\n")
}

fn anthropic_two_calls() -> String {
    let mut s = String::new();
    s += &ev("message_start", r#"{"type":"message_start","message":{"id":"msg_1","type":"message","role":"assistant","content":[],"model":"claude-test","stop_reason":null,"usage":{"input_tokens":50,"output_tokens":1}}}"#);
    s += &ev("content_block_start", r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#);
    s += &ev("content_block_delta", r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Miro tus notas."}}"#);
    s += &ev("content_block_stop", r#"{"type":"content_block_stop","index":0}"#);
    s += &ev("content_block_start", r#"{"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"toolu_01","name":"buscar","input":{}}}"#);
    s += &ev("content_block_delta", r#"{"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":""}}"#);
    s += &ev("content_block_delta", r#"{"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{\"consulta\":"}}"#);
    s += &ev("ping", r#"{"type":"ping"}"#);
    s += &ev("content_block_delta", r#"{"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":" \"lanzamiento\"}"}}"#);
    s += &ev("content_block_stop", r#"{"type":"content_block_stop","index":1}"#);
    s += &ev("content_block_start", r#"{"type":"content_block_start","index":2,"content_block":{"type":"tool_use","id":"toolu_02","name":"listar","input":{}}}"#);
    s += &ev("content_block_delta", r#"{"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":""}}"#);
    s += &ev("content_block_stop", r#"{"type":"content_block_stop","index":2}"#);
    s += &ev("message_delta", r#"{"type":"message_delta","delta":{"stop_reason":"tool_use","stop_sequence":null},"usage":{"output_tokens":89}}"#);
    s += &ev("message_stop", r#"{"type":"message_stop"}"#);
    s
}

#[test]
fn anthropic_sends_tools_and_joins_input_json() {
    let server = Server::start(vec![Reply::sse(&anthropic_two_calls())]);
    let p = provider_for(config(ProviderKind::Anthropic, &server.base, "claude-test", Some(KEY)));
    let (r, text, _) = run_req(p.as_ref(), &tools_request(), &CancelToken::new());
    let done = r.unwrap();
    assert_eq!(text, "Miro tus notas.");
    assert!(!done.truncated);
    assert_eq!(done.usage, Some(Usage { prompt_tokens: 50, completion_tokens: 89 }));
    assert_eq!(done.tool_calls.len(), 2);
    assert_eq!(done.tool_calls[0].id, "toolu_01");
    assert_eq!(done.tool_calls[0].arguments, json!({"consulta": "lanzamiento"}));
    // Empty input JSON means `{}`.
    assert_eq!((done.tool_calls[1].name.as_str(), done.tool_calls[1].valid_json, &done.tool_calls[1].arguments), ("listar", true, &json!({})));

    let body = server.request(0).json();
    assert_eq!(body["tools"][0], json!({"name": "buscar", "description": "Busca en la libreta.", "input_schema": tools()[0].parameters}));
    assert!(body.get("tool_choice").is_none());
}

#[test]
fn anthropic_history_merges_results_into_one_user_message() {
    let s = ev("message_start", r#"{"type":"message_start","message":{"usage":{"input_tokens":5,"output_tokens":1}}}"#)
        + &ev("content_block_delta", r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"El martes [1]."}}"#)
        + &ev("message_delta", r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":4}}"#)
        + &ev("message_stop", r#"{"type":"message_stop"}"#);
    let server = Server::start(vec![Reply::sse(&s)]);
    let p = provider_for(config(ProviderKind::Anthropic, &server.base, "claude-test", Some(KEY)));
    let mut req = history_request("toolu_01", "toolu_02");
    // A user text right after the results joins their message, after them.
    req.messages.push(Message::user("Y dime también la hora."));
    let (r, text, _) = run_req(p.as_ref(), &req, &CancelToken::new());
    r.unwrap();
    assert_eq!(text, "El martes [1].");
    let body = server.request(0).json();
    assert_eq!(body["system"], "Eres Quill.");
    let m = body["messages"].as_array().unwrap();
    assert_eq!(m.len(), 3, "{m:?}");
    assert_eq!(m[1]["role"], "assistant");
    assert_eq!(m[1]["content"][0], json!({"type": "text", "text": "Busco."}));
    assert_eq!(m[1]["content"][1], json!({"type": "tool_use", "id": "toolu_01", "name": "buscar", "input": {"consulta": "lanzamiento"}}));
    assert_eq!(m[1]["content"][2], json!({"type": "tool_use", "id": "toolu_02", "name": "listar", "input": {}}));
    assert_eq!(m[2]["role"], "user");
    let blocks = m[2]["content"].as_array().unwrap();
    assert_eq!(blocks.len(), 3);
    assert_eq!(blocks[0]["type"], "tool_result");
    assert_eq!(blocks[0]["tool_use_id"], "toolu_01");
    assert_eq!(blocks[0]["content"], "<fuente n=\"1\">El lanzamiento es el martes.</fuente>");
    assert_eq!(blocks[1]["tool_use_id"], "toolu_02");
    assert_eq!(blocks[2], json!({"type": "text", "text": "Y dime también la hora."}));
}

#[test]
fn anthropic_invalid_input_json() {
    let s = ev("content_block_start", r#"{"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"toolu_01","name":"buscar","input":{}}}"#)
        + &ev("content_block_delta", r#"{"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"{\"consulta\": tru"}}"#)
        + &ev("message_delta", r#"{"type":"message_delta","delta":{"stop_reason":"tool_use"}}"#)
        + &ev("message_stop", r#"{"type":"message_stop"}"#);
    let server = Server::start(vec![Reply::sse(&s)]);
    let p = provider_for(config(ProviderKind::Anthropic, &server.base, "claude-test", Some(KEY)));
    let done = run_req(p.as_ref(), &tools_request(), &CancelToken::new()).0.unwrap();
    let c = &done.tool_calls[0];
    assert!(!c.valid_json && c.arguments.is_null());
    assert_eq!(c.raw, "{\"consulta\": tru");
}

#[test]
fn anthropic_cancel_in_the_middle_of_a_call() {
    let s = ev("content_block_delta", r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Miro"}}"#)
        + &ev("content_block_start", r#"{"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"toolu_01","name":"buscar","input":{}}}"#)
        + &ev("content_block_delta", r#"{"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{\"cons"}}"#);
    let server = Server::start(vec![Reply::sse(&s).then(End::Stall)]);
    let p = provider_for(config(ProviderKind::Anthropic, &server.base, "claude-test", Some(KEY)));
    assert_cancel_mid_stream_with(p.as_ref(), &server, &tools_request());
}

// ---------------------------------------------------------------------------------------------------------------
// Gemini
// ---------------------------------------------------------------------------------------------------------------

fn g_resp(parts: &str, finish: Option<&str>) -> String {
    let finish = finish.map(|f| format!(",\"finishReason\": \"{f}\"")).unwrap_or_default();
    format!("data: {{\"candidates\": [{{\"content\": {{\"parts\": [{parts}],\"role\": \"model\"}}{finish},\"index\": 0}}],\"usageMetadata\": {{\"promptTokenCount\": 9, \"candidatesTokenCount\": 3, \"totalTokenCount\": 12}}}}\r\n\r\n")
}

#[test]
fn gemini_sends_declarations_and_keeps_ids_and_signatures() {
    // Gemini 3 style: ids, a thought signature on the first call only (thought-signatures docs).
    let s = g_resp(r#"{"text": "Miro tus notas."}"#, None)
        + &g_resp(
            r#"{"functionCall": {"name": "buscar", "args": {"consulta": "lanzamiento"}, "id": "fc1"}, "thoughtSignature": "U2lnQUJD+/=="}, {"functionCall": {"name": "listar", "args": {}, "id": "fc2"}}"#,
            Some("STOP"),
        );
    let server = Server::start_with_prefix(vec![Reply::sse(&s)], "/v1beta");
    let p = provider_for(config(ProviderKind::Gemini, &server.base, "gemini-test", Some(KEY)));
    let (r, text, _) = run_req(p.as_ref(), &tools_request(), &CancelToken::new());
    let done = r.unwrap();
    assert_eq!(text, "Miro tus notas.");
    assert_eq!(done.tool_calls.len(), 2);
    assert_eq!(done.tool_calls[0].name, "buscar");
    assert_eq!(done.tool_calls[0].arguments, json!({"consulta": "lanzamiento"}));
    assert_eq!(done.tool_calls[1].id, "fc2");
    let body = server.request(0).json();
    assert_eq!(
        body["tools"],
        json!([{"functionDeclarations": [
            {"name": "buscar", "description": "Busca en la libreta.", "parameters": tools()[0].parameters},
            {"name": "listar", "description": "Lista las páginas.", "parameters": tools()[1].parameters},
        ]}])
    );
    assert!(body.get("toolConfig").is_none());

    // Next round: the calls go back with their ids and the signature on the same part; the results as one user
    // content of functionResponse parts with the matching name and id.
    let server = Server::start_with_prefix(vec![Reply::sse(&g_resp(r#"{"text": "El martes [1]."}"#, Some("STOP")))], "/v1beta");
    let p = provider_for(config(ProviderKind::Gemini, &server.base, "gemini-test", Some(KEY)));
    let mut req = tools_request();
    let (c1, c2) = (done.tool_calls[0].clone(), done.tool_calls[1].clone());
    req.messages.push(Message::assistant_calls("Miro tus notas.", vec![c1.clone(), c2.clone()]));
    req.messages.push(Message::tool_result(&c1.id, "{\"paginas\": 2}"));
    req.messages.push(Message::tool_result(&c2.id, "Inicio, Lanzamiento"));
    let (r, text, _) = run_req(p.as_ref(), &req, &CancelToken::new());
    r.unwrap();
    assert_eq!(text, "El martes [1].");
    let c = server.request(0).json()["contents"].clone();
    assert_eq!(c.as_array().unwrap().len(), 3);
    assert_eq!(c[1]["role"], "model");
    assert_eq!(c[1]["parts"][0], json!({"text": "Miro tus notas."}));
    assert_eq!(
        c[1]["parts"][1],
        json!({"functionCall": {"name": "buscar", "args": {"consulta": "lanzamiento"}, "id": "fc1"}, "thoughtSignature": "U2lnQUJD+/=="})
    );
    assert_eq!(c[1]["parts"][2], json!({"functionCall": {"name": "listar", "args": {}, "id": "fc2"}}));
    assert_eq!(c[2]["role"], "user");
    assert_eq!(c[2]["parts"][0], json!({"functionResponse": {"name": "buscar", "id": "fc1", "response": {"result": {"paginas": 2}}}}));
    assert_eq!(c[2]["parts"][1], json!({"functionResponse": {"name": "listar", "id": "fc2", "response": {"result": "Inicio, Lanzamiento"}}}));
}

#[test]
fn gemini_calls_without_ids_get_one_that_is_not_sent_back() {
    let s = g_resp(r#"{"functionCall": {"name": "buscar", "args": {"consulta": "x"}}}, {"functionCall": {"name": "listar"}}"#, Some("STOP"));
    let server = Server::start_with_prefix(vec![Reply::sse(&s)], "/v1beta");
    let p = provider_for(config(ProviderKind::Gemini, &server.base, "gemini-2.0-flash", Some(KEY)));
    let done = run_req(p.as_ref(), &tools_request(), &CancelToken::new()).0.unwrap();
    let (a, b) = (done.tool_calls[0].clone(), done.tool_calls[1].clone());
    assert!(!a.id.is_empty() && a.id != b.id);
    assert_eq!(b.arguments, json!({}));

    let server = Server::start_with_prefix(vec![Reply::sse(&g_resp(r#"{"text": "ok"}"#, Some("STOP")))], "/v1beta");
    let p = provider_for(config(ProviderKind::Gemini, &server.base, "gemini-2.0-flash", Some(KEY)));
    let mut req = tools_request();
    req.messages.push(Message::assistant_calls("", vec![a.clone(), b.clone()]));
    req.messages.push(Message::tool_result(&a.id, "uno"));
    req.messages.push(Message::tool_result(&b.id, "dos"));
    run_req(p.as_ref(), &req, &CancelToken::new()).0.unwrap();
    let c = server.request(0).json()["contents"].clone();
    assert_eq!(c[1]["parts"][0], json!({"functionCall": {"name": "buscar", "args": {"consulta": "x"}}}));
    assert_eq!(c[2]["parts"][1], json!({"functionResponse": {"name": "listar", "response": {"result": "dos"}}}));
}

#[test]
fn gemini_model_without_function_calling() {
    let body = r#"{"error": {"code": 400, "message": "Function calling is not enabled for models/gemma-3-27b-it", "status": "INVALID_ARGUMENT"}}"#;
    let server = Server::start_with_prefix(vec![Reply::json(400, body)], "/v1beta");
    let p = provider_for(config(ProviderKind::Gemini, &server.base, "gemma-3-27b-it", Some(KEY)));
    let e = run_req(p.as_ref(), &tools_request(), &CancelToken::new()).0.unwrap_err();
    assert_eq!(e.kind, ErrorKind::ToolsUnsupported);
    assert_no_key(&e);
}

#[test]
fn gemini_malformed_call() {
    let server = Server::start_with_prefix(vec![Reply::sse(&g_resp(r#"{"text": ""}"#, Some("MALFORMED_FUNCTION_CALL")))], "/v1beta");
    let p = provider_for(config(ProviderKind::Gemini, &server.base, "gemini-test", Some(KEY)));
    assert_eq!(run_req(p.as_ref(), &tools_request(), &CancelToken::new()).0.unwrap_err().kind, ErrorKind::Server);
}

#[test]
fn gemini_cancel_in_the_middle_of_a_turn_with_calls() {
    let s = g_resp(r#"{"text": "Miro"}"#, None) + &g_resp(r#"{"functionCall": {"name": "buscar", "args": {"consulta": "x"}, "id": "fc1"}}"#, None);
    let server = Server::start_with_prefix(vec![Reply::sse(&s).then(End::Stall)], "/v1beta");
    let p = provider_for(config(ProviderKind::Gemini, &server.base, "gemini-test", Some(KEY)));
    assert_cancel_mid_stream_with(p.as_ref(), &server, &tools_request());
}
