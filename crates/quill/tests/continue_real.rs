//! A cut answer goes on by itself, with the embedded engine for real (llama-server and the tiny official model).
//! Ignored by default; synthetic prompt only. Run with the variables of `folio-llm`'s `engine_real` test:
//! `FOLIO_LLM_WORKER`, `FOLIO_LLAMA_DIR`, `FOLIO_TEST_MODELS_DIR` (with Qwen3.5-0.8B already downloaded).

use std::path::PathBuf;
use std::sync::Arc;

use folio_llm::catalog;
use folio_llm::download;
use folio_llm::engine::{Engine, EngineChat, EnginePaths, LoadOptions};
use folio_llm::{CancelToken, ChatDone, ChatEvent, ChatProvider, ChatRequest, Egress, LlmError, ProviderKind};

/// Logs every request the turn makes (how many messages, what came back).
struct Logged<'a>(&'a dyn ChatProvider);
impl ChatProvider for Logged<'_> {
    fn kind(&self) -> ProviderKind { self.0.kind() }
    fn egress(&self) -> Egress { self.0.egress() }
    fn model(&self) -> &str { self.0.model() }
    fn list_models(&self) -> Result<Vec<String>, LlmError> { self.0.list_models() }
    fn chat(&self, req: &ChatRequest, cancel: &CancelToken, on_event: &mut dyn FnMut(ChatEvent)) -> Result<ChatDone, LlmError> {
        let mut n = 0usize;
        let r = self.0.chat(req, cancel, &mut |e| { if let ChatEvent::Token(t) = &e { n += t.len(); } on_event(e) });
        eprintln!("request: {} messages, max_tokens {} -> {} bytes, {:?}", req.messages.len(), req.max_tokens, n, r.as_ref().map(|d| (d.truncated, d.usage.clone())));
        r
    }
}
use folio_quill::ask::{AskOptions, answer_with};
use folio_quill::{Source, SourceKind};

#[test]
#[ignore]
fn real_cut_answer_goes_on() {
    let paths = EnginePaths::locate().expect("FOLIO_LLM_WORKER / FOLIO_LLAMA_DIR");
    let dir = download::dir(&PathBuf::from(std::env::var_os("FOLIO_TEST_MODELS_DIR").expect("FOLIO_TEST_MODELS_DIR")));
    // FOLIO_TEST_CHAT_ID picks another catalogue model (default the tiny one); FOLIO_TEST_GPU_LAYERS=0 for the processor.
    let id = std::env::var("FOLIO_TEST_CHAT_ID").unwrap_or_else(|_| catalog::TINY_CHAT.to_string());
    let m = catalog::get(&id);
    let gpu_layers = std::env::var("FOLIO_TEST_GPU_LAYERS").ok().and_then(|v| v.parse().ok()).unwrap_or(-1);
    let path = download::path(&dir, m);
    assert!(path.is_file(), "{}", path.display());
    let engine = Engine::new(paths);
    let chat = EngineChat::new(engine, m.name, &path, LoadOptions { gpu_layers, ..LoadOptions::for_model(m) }, Arc::new(folio_llm::provider_for));
    // A tiny room so the answer is cut several times.
    let opts = AskOptions { max_tokens: 64, temperature: 0.0, ..AskOptions::default() };
    let mut shown = String::new();
    let steps: Vec<String> = (1..=12).map(|i| format!("Paso {i}: revisar el apartado {i} del informe y anotar las dudas del apartado {i}.")).collect();
    let src = Source { n: 1, kind: SourceKind::Page, page_id: Some("p".into()), block_id: Some("b".into()), event_id: None, title: "Lista de pasos".into(), text: steps.join("\n"), from_open_page: true, attached: false, dates: String::new(), notebook: None };
    let a = answer_with(&Logged(&chat), "¿Cuáles son los pasos de la Lista de pasos? Dímelos todos.", &[], &[src], 20_000, &opts, &CancelToken::new(), &mut |t| shown.push_str(t)).unwrap();
    eprintln!("streamed:\n{shown}\n---\nanswer ({} chars, truncated {}):\n{}", a.text.len(), a.truncated, a.text);
    assert!(!a.truncated, "still cut after going on");
    assert!(a.text.contains("apartado 12"), "{}", a.text);
}
