//! Pictures in a question: each provider sends them in its own documented shape (cited in `src/openai.rs`,
//! `src/anthropic.rs`, `src/gemini.rs` and `ProviderKind::sees_images`), before the question's text.

mod providers_support;

use folio_llm::*;
use providers_support::*;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\nfake";

fn image_request() -> ChatRequest {
    ChatRequest {
        messages: vec![
            Message::system("Eres Quill."),
            Message::user("antes"),
            Message::assistant("vale"),
            Message::user_with_images("¿Qué sale en la captura?", vec![ImagePart::new("image/png", PNG.to_vec())]),
        ],
        ..request()
    }
}

fn b64() -> String {
    ImagePart::new("image/png", PNG.to_vec()).base64()
}

fn sse_ok() -> String {
    "data: {\"id\":\"x\",\"object\":\"chat.completion.chunk\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"Hola\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n".into()
}

#[test]
fn openai_sends_image_url_objects_with_a_data_url() {
    for kind in [ProviderKind::OpenAi, ProviderKind::Meta, ProviderKind::Embedded, ProviderKind::LmStudio] {
        let server = Server::start(vec![Reply::sse(&sse_ok())]);
        let p = provider_for(config(kind, &server.base, "m", Some(KEY)));
        let _ = run_req(p.as_ref(), &image_request(), &CancelToken::new());
        let body = server.request(0).json();
        let msgs = body["messages"].as_array().unwrap();
        // earlier turns stay plain strings
        assert_eq!(msgs[1]["content"], "antes", "{kind:?}");
        let parts = msgs[3]["content"].as_array().unwrap();
        assert_eq!(parts[0]["type"], "image_url");
        assert_eq!(parts[0]["image_url"]["url"], format!("data:image/png;base64,{}", b64()), "{kind:?}");
        assert_eq!(parts[1], serde_json::json!({"type": "text", "text": "¿Qué sale en la captura?"}));
    }
}

#[test]
fn mistral_sends_the_data_url_as_a_string() {
    // Ollama now goes through its native API (bare base64 in `images`): see providers_ollama.rs.
    for kind in [ProviderKind::Mistral] {
        let server = Server::start(vec![Reply::sse(&sse_ok())]);
        let p = provider_for(config(kind, &server.base, "m", Some(KEY)));
        let _ = run_req(p.as_ref(), &image_request(), &CancelToken::new());
        let parts = server.request(0).json()["messages"][3]["content"].as_array().unwrap().clone();
        assert_eq!(parts[0]["image_url"], format!("data:image/png;base64,{}", b64()), "{kind:?}");
        assert_eq!(parts[1]["text"], "¿Qué sale en la captura?");
    }
}

#[test]
fn anthropic_sends_base64_image_blocks_before_the_text() {
    let server = Server::start(vec![Reply::sse("event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n")]);
    let p = provider_for(config(ProviderKind::Anthropic, &server.base, "claude-test", Some(KEY)));
    let _ = run_req(p.as_ref(), &image_request(), &CancelToken::new());
    let body = server.request(0).json();
    let msgs = body["messages"].as_array().unwrap();
    assert_eq!(msgs[0]["content"], "antes");
    let blocks = msgs[2]["content"].as_array().unwrap();
    assert_eq!(blocks[0]["type"], "image");
    assert_eq!(blocks[0]["source"]["type"], "base64");
    assert_eq!(blocks[0]["source"]["media_type"], "image/png");
    assert_eq!(blocks[0]["source"]["data"], b64());
    assert_eq!(blocks[1]["type"], "text");
}

#[test]
fn gemini_sends_inline_data_parts() {
    let server = Server::start(vec![Reply::sse("data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"Hola\"}]},\"finishReason\":\"STOP\"}]}\n\n")]);
    let p = provider_for(config(ProviderKind::Gemini, &server.base, "gemini-test", Some(KEY)));
    let _ = run_req(p.as_ref(), &image_request(), &CancelToken::new());
    let body = server.request(0).json();
    let parts = body["contents"][2]["parts"].as_array().unwrap();
    assert_eq!(parts[0]["inlineData"]["mimeType"], "image/png");
    assert_eq!(parts[0]["inlineData"]["data"], b64());
    assert_eq!(parts[1]["text"], "¿Qué sale en la captura?");
}

#[test]
fn deepseek_does_not_see_images_and_the_rest_do() {
    assert!(!ProviderKind::DeepSeek.sees_images());
    for k in [ProviderKind::OpenAi, ProviderKind::Anthropic, ProviderKind::Gemini, ProviderKind::Mistral, ProviderKind::Meta] {
        assert!(k.sees_images(), "{k:?}");
    }
    // Debug never prints the bytes
    assert_eq!(format!("{:?}", ImagePart::new("image/png", vec![1, 2, 3])), "ImagePart(image/png, 3 bytes)");
}

#[test]
fn the_fake_provider_says_how_many_images_it_got() {
    let p = FakeProvider::from_config(&config(ProviderKind::Fake, "", "fake", None));
    let (r, text, _) = run_req(&p, &image_request(), &CancelToken::new());
    r.unwrap();
    assert!(text.starts_with("Veo 1 imagen."), "{text}");
}
