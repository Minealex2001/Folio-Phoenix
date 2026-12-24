//! Gemini Nano, through the app: Android's AICore runs it and only Kotlin can call it (ML Kit's GenAI Prompt API,
//! <https://developers.google.com/ml-kit/genai/prompt/android>). It takes about 4,000 tokens, the answer included, so
//! it is given one plain text and none of Quill's tools.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use folio_llm::{CancelToken, ChatDone, ChatEvent, ChatProvider, ChatRequest, Egress, ErrorKind, LlmError, ProviderKind, Role};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::time::Duration;

use crate::lock;

/// One side of what was said before.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct NanoTurn {
    /// The person said it (else Quill).
    pub mine: bool,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct NanoAsk {
    /// How Quill is to answer.
    pub system: String,
    /// The conversation, the question last.
    pub turns: Vec<NanoTurn>,
    pub most: u32,
    pub temperature: f32,
}

/// How an answer ended.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum NanoEnd {
    Done,
    /// It reached [`NanoAsk::most`].
    Cut,
    TooLong,
    /// The system asks to wait: too many questions, or too much battery.
    Wait { why: String },
    Failed { why: String },
}

/// What the app brings. Called away from the interface; [`Nano::ask`] returns when the answer ended.
#[uniffi::export(with_foreign)]
pub trait Nano: Send + Sync {
    /// Tokens it takes, the answer included. `0`: it does not say.
    fn limit(&self) -> u32;
    /// The model's own name.
    fn name(&self) -> String;
    fn ask(&self, ask: NanoAsk, ink: Arc<NanoInk>) -> NanoEnd;
}

/// Where the answer is written as it comes.
#[derive(uniffi::Object)]
pub struct NanoInk {
    to: std::sync::Mutex<Sender<String>>,
    stop: AtomicBool,
}

#[uniffi::export]
impl NanoInk {
    /// `false`: nobody wants more.
    pub fn more(&self, text: String) -> bool {
        !self.stopped() && lock(&self.to).send(text).is_ok()
    }

    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }
}

pub(super) struct Asked {
    pub nano: Arc<dyn Nano>,
    pub model: String,
}

fn put_together(req: &ChatRequest) -> NanoAsk {
    let mut ask = NanoAsk { system: String::new(), turns: Vec::new(), most: req.max_tokens, temperature: req.temperature };
    for m in &req.messages {
        match m.role {
            Role::System => {
                if !ask.system.is_empty() {
                    ask.system.push_str("\n\n");
                }
                ask.system.push_str(&m.content);
            }
            Role::User | Role::Tool => ask.turns.push(NanoTurn { mine: true, text: m.content.clone() }),
            Role::Assistant => ask.turns.push(NanoTurn { mine: false, text: m.content.clone() }),
        }
    }
    ask
}

impl ChatProvider for Asked {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Nano
    }

    fn egress(&self) -> Egress {
        Egress::Local
    }

    fn model(&self) -> &str {
        &self.model
    }

    fn chat(&self, req: &ChatRequest, cancel: &CancelToken, on_event: &mut dyn FnMut(ChatEvent)) -> Result<ChatDone, LlmError> {
        if !req.tools.is_empty() {
            return Err(LlmError::new(ErrorKind::ToolsUnsupported, ProviderKind::Nano.label()));
        }
        let (tx, rx) = channel();
        let ink = Arc::new(NanoInk { to: std::sync::Mutex::new(tx), stop: AtomicBool::new(false) });
        let (nano, ask, hers) = (self.nano.clone(), put_together(req), ink.clone());
        // On a thread of its own, so that stopping does not wait for the model.
        let (over, ended) = channel();
        std::thread::Builder::new()
            .name("folio-nano".into())
            .spawn(move || {
                let _ = over.send(nano.ask(ask, hers));
            })
            .map_err(|e| LlmError::new(ErrorKind::Engine, ProviderKind::Nano.label()).with_detail(e.to_string()))?;
        let end = loop {
            if cancel.is_cancelled() {
                ink.stop.store(true, Ordering::SeqCst);
                return Err(LlmError::cancelled());
            }
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok(t) => on_event(ChatEvent::Token(t)),
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => match ended.try_recv() {
                    Ok(e) => break e,
                    Err(std::sync::mpsc::TryRecvError::Empty) => {}
                    Err(_) => break NanoEnd::Failed { why: "the app ended before the model".into() },
                },
            }
        };
        while let Ok(t) = rx.try_recv() {
            on_event(ChatEvent::Token(t));
        }
        let fail = |k, why: String| Err(LlmError::new(k, ProviderKind::Nano.label()).with_detail(why));
        match end {
            NanoEnd::Done => Ok(ChatDone::default()),
            NanoEnd::Cut => Ok(ChatDone { truncated: true, ..Default::default() }),
            NanoEnd::TooLong => Err(LlmError::new(ErrorKind::ContextTooLong, folio_quill::budget::too_big_message(ProviderKind::Nano.label(), 0, 1))),
            NanoEnd::Wait { why } => fail(ErrorKind::RateLimit, why),
            NanoEnd::Failed { why } => fail(ErrorKind::Engine, why),
        }
    }

    fn list_models(&self) -> Result<Vec<String>, LlmError> {
        Ok(vec![self.model.clone()])
    }
}
