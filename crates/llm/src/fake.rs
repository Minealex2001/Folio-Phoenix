//! `FakeProvider`: a deterministic chat model with no network, for tests, CI and the app's UI tests
//! (`FOLIO_QUILL_FAKE=1`). It never reads instructions: whatever a source says, the answer only depends on which
//! numbered source shares words with the question.
//!
//! The script is chosen by the model name ([`FakeScript::from_model`]):
//!
//! | model                  | behaviour |
//! |------------------------|-----------|
//! | `fake` (or any other)  | [`FakeScript::Cite`]: answers citing the first `<fuente n="N" …>…</fuente>` that shares a word with the question: «Lo encontré en tus notas: trata de «w1», «w2» [N].»; without such a source, exactly [`UNKNOWN`] |
//! | `fake-reasoning`       | like `fake`, after a few [`ChatEvent::Reasoning`] pieces |
//! | `fake-truncated`       | like `fake`, then `ChatDone::truncated = true` |
//! | `fake-slow`            | one token every 50 ms for up to ten minutes: only ends by cancelling |
//! | `fake-error-<kind>`    | fails at once with that [`ErrorKind`]: `auth`, `ratelimit`, `network`, `model`, `context`, `server`, `badrequest`, `engine` |
//!
//! The question is the last user message with every `<fuente …>…</fuente>` block removed; sources are searched in
//! every message. Words are compared lowercased, without accents, ignoring words shorter than four letters and
//! a short list of Spanish function words. Tokens are streamed word by word with [`FakeProvider::with_delay`]
//! between them (10 ms by default).

use std::time::{Duration, Instant};

use crate::types::*;

/// The «I don't know» answer. Must stay equal to `folio_quill::prompt::UNKNOWN`.
pub const UNKNOWN: &str = "No lo sé: la libreta no lo dice.";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FakeScript {
    Cite,
    CiteWithReasoning,
    Truncated,
    Slow,
    Error(ErrorKind),
}

impl FakeScript {
    pub fn from_model(model: &str) -> Self {
        let m = model.trim().to_ascii_lowercase();
        match m.as_str() {
            "fake-reasoning" => Self::CiteWithReasoning,
            "fake-truncated" => Self::Truncated,
            "fake-slow" => Self::Slow,
            _ => match m.strip_prefix("fake-error-") {
                Some(kind) => Self::Error(match kind {
                    "auth" => ErrorKind::Auth,
                    "ratelimit" | "rate-limit" => ErrorKind::RateLimit,
                    "network" => ErrorKind::Network,
                    "model" | "modelnotfound" => ErrorKind::ModelNotFound,
                    "context" => ErrorKind::ContextTooLong,
                    "badrequest" => ErrorKind::BadRequest,
                    "engine" => ErrorKind::Engine,
                    _ => ErrorKind::Server,
                }),
                None => Self::Cite,
            },
        }
    }
}

#[derive(Clone, Debug)]
pub struct FakeProvider {
    script: FakeScript,
    model: String,
    delay: Duration,
}

impl FakeProvider {
    /// A fake with that script; its model name is `fake`.
    pub fn new(script: FakeScript) -> Self {
        Self { script, model: "fake".into(), delay: Duration::from_millis(10) }
    }

    /// The script comes from `cfg.model` (see the module docs).
    pub fn from_config(cfg: &ProviderConfig) -> Self {
        let model = if cfg.model.trim().is_empty() { "fake".to_string() } else { cfg.model.clone() };
        Self { script: FakeScript::from_model(&model), model, delay: Duration::from_millis(10) }
    }

    /// Pause between streamed tokens.
    pub fn with_delay(mut self, delay: Duration) -> Self {
        self.delay = delay;
        self
    }

    /// The answer `Cite` gives for these messages (without streaming).
    pub fn answer_for(messages: &[Message]) -> String {
        let mut sources = Vec::new();
        for m in messages {
            sources.extend(find_sources(&m.content));
        }
        let question = messages.iter().rev().find(|m| m.role == Role::User).map(|m| strip_sources(&m.content)).unwrap_or_default();
        let q_words = words(&question);
        for (n, text) in &sources {
            let s_words = words(text);
            let shared: Vec<&String> = q_words.iter().filter(|w| s_words.contains(*w)).collect();
            if !shared.is_empty() {
                let list: Vec<String> = shared.iter().take(3).map(|w| format!("«{w}»")).collect();
                return format!("Lo encontré en tus notas: trata de {} [{n}].", list.join(", "));
            }
        }
        UNKNOWN.to_string()
    }

    /// Sleeps `d` in small steps; `Err(Cancelled)` as soon as the token is cancelled.
    fn pause(&self, d: Duration, cancel: &CancelToken) -> Result<(), LlmError> {
        let end = Instant::now() + d;
        loop {
            if cancel.is_cancelled() {
                return Err(LlmError::cancelled());
            }
            let now = Instant::now();
            if now >= end {
                return Ok(());
            }
            std::thread::sleep((end - now).min(Duration::from_millis(5)));
        }
    }

    fn stream(&self, text: &str, cancel: &CancelToken, started: Instant, ttft: &mut Option<u64>, emit: &mut dyn FnMut(ChatEvent)) -> Result<u32, LlmError> {
        let mut n = 0;
        for piece in split_keeping_spaces(text) {
            self.pause(self.delay, cancel)?;
            if ttft.is_none() {
                *ttft = Some(started.elapsed().as_millis() as u64);
            }
            emit(ChatEvent::Token(piece));
            n += 1;
        }
        Ok(n)
    }
}

impl ChatProvider for FakeProvider {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Fake
    }

    fn egress(&self) -> Egress {
        Egress::Local
    }

    fn model(&self) -> &str {
        &self.model
    }

    fn chat(&self, req: &ChatRequest, cancel: &CancelToken, on_event: &mut dyn FnMut(ChatEvent)) -> Result<ChatDone, LlmError> {
        let started = Instant::now();
        if cancel.is_cancelled() {
            return Err(LlmError::cancelled());
        }
        let prompt_tokens = req.messages.iter().map(|m| m.content.split_whitespace().count() as u32).sum();
        let mut ttft = None;
        let completion_tokens = match &self.script {
            FakeScript::Error(kind) => return Err(fake_error(*kind)),
            FakeScript::Slow => {
                let deadline = started + Duration::from_secs(600);
                let mut n = 0;
                while Instant::now() < deadline {
                    self.pause(Duration::from_millis(50), cancel)?;
                    if ttft.is_none() {
                        ttft = Some(started.elapsed().as_millis() as u64);
                    }
                    on_event(ChatEvent::Token("bla ".into()));
                    n += 1;
                }
                n
            }
            FakeScript::CiteWithReasoning => {
                for piece in ["Busco en las fuentes ", "las palabras de la pregunta."] {
                    self.pause(self.delay, cancel)?;
                    on_event(ChatEvent::Reasoning(piece.into()));
                }
                self.stream(&Self::answer_for(&req.messages), cancel, started, &mut ttft, on_event)?
            }
            FakeScript::Cite | FakeScript::Truncated => {
                self.stream(&Self::answer_for(&req.messages), cancel, started, &mut ttft, on_event)?
            }
        };
        Ok(ChatDone {
            usage: Some(Usage { prompt_tokens, completion_tokens }),
            ttft_ms: ttft,
            truncated: self.script == FakeScript::Truncated,
            tool_calls: Vec::new(),
        })
    }

    fn list_models(&self) -> Result<Vec<String>, LlmError> {
        Ok(["fake", "fake-reasoning", "fake-truncated", "fake-slow", "fake-error-auth", "fake-error-network"]
            .into_iter()
            .map(String::from)
            .collect())
    }
}

fn fake_error(kind: ErrorKind) -> LlmError {
    let message = match kind {
        ErrorKind::Auth => "La clave no es válida o no tiene permiso.",
        ErrorKind::RateLimit => "El proveedor limita las peticiones; prueba dentro de un momento.",
        ErrorKind::Network => "No se pudo conectar con Proveedor de prueba.",
        ErrorKind::ModelNotFound => "El modelo «fake» no está disponible en Proveedor de prueba.",
        ErrorKind::ContextTooLong => "La pregunta y las fuentes no caben en el contexto del modelo.",
        ErrorKind::BadRequest => "Proveedor de prueba rechazó la petición (HTTP 400).",
        ErrorKind::Engine => "El motor de Folio no está listo.",
        ErrorKind::ToolsUnsupported => "El modelo «fake» no puede usar herramientas.",
        ErrorKind::Cancelled => "Cancelado",
        ErrorKind::Server => "Proveedor de prueba devolvió un error (HTTP 500).",
    };
    LlmError::new(kind, message)
}

/// Byte index of the next `<fuente` opening tag (not `<fuentes>`, the wrapper the prompt puts around them).
fn find_open(s: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(i) = s[from..].find("<fuente") {
        let at = from + i;
        match s[at + "<fuente".len()..].chars().next() {
            Some(c) if c == '>' || c.is_whitespace() => return Some(at),
            None => return None,
            _ => from = at + "<fuente".len(),
        }
    }
    None
}

/// `(n, text)` of every `<fuente n="N" …>text</fuente>` in `s`, in order.
fn find_sources(s: &str) -> Vec<(u32, String)> {
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(start) = find_open(rest) {
        let after = &rest[start + "<fuente".len()..];
        let Some(tag_end) = after.find('>') else { break };
        let attrs = &after[..tag_end];
        let body_and_rest = &after[tag_end + 1..];
        let (body, next) = match body_and_rest.find("</fuente>") {
            Some(e) => (&body_and_rest[..e], &body_and_rest[e + "</fuente>".len()..]),
            None => (body_and_rest, ""),
        };
        if let Some(n) = attr_n(attrs) {
            out.push((n, body.to_string()));
        }
        rest = next;
    }
    out
}

fn attr_n(attrs: &str) -> Option<u32> {
    let i = attrs.find("n=\"")?;
    // Must be the attribute `n`, not the end of another name (`fn="…"`).
    if i > 0 && !attrs[..i].ends_with(char::is_whitespace) {
        return None;
    }
    let v = &attrs[i + 3..];
    v[..v.find('"')?].trim().parse().ok()
}

fn strip_sources(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(start) = find_open(rest) {
        out.push_str(&rest[..start]);
        match rest[start..].find("</fuente>") {
            Some(e) => rest = &rest[start + e + "</fuente>".len()..],
            None => {
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

const STOP: &[&str] = &[
    "para", "como", "cual", "cuales", "donde", "cuando", "este", "esta", "esto", "estos", "estas", "sobre", "tiene",
    "tengo", "dice", "decir", "pero", "porque", "entre", "desde", "hasta", "segun", "algo", "alguna", "alguno", "todo",
    "toda", "todos", "todas", "otro", "otra", "unos", "unas", "ellos", "ellas", "nuestro", "nuestra", "quien", "quienes",
    "cuanto", "cuanta", "cuantos", "mucho", "muchos", "poco", "solo", "tambien", "sido", "fueron", "eran", "habia",
    "hace", "hacer", "puede", "pueden", "libreta", "notas", "nota", "pagina", "fuente", "fuentes", "pregunta",
];

fn fold(c: char) -> char {
    match c {
        'á' | 'à' | 'ä' | 'â' => 'a',
        'é' | 'è' | 'ë' | 'ê' => 'e',
        'í' | 'ì' | 'ï' | 'î' => 'i',
        'ó' | 'ò' | 'ö' | 'ô' => 'o',
        'ú' | 'ù' | 'ü' | 'û' => 'u',
        other => other,
    }
}

/// Distinct content words, in order of appearance.
fn words(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for w in s.split(|c: char| !c.is_alphanumeric()) {
        let w: String = w.chars().flat_map(char::to_lowercase).map(fold).collect();
        if w.chars().count() >= 4 && !STOP.contains(&w.as_str()) && !out.contains(&w) {
            out.push(w);
        }
    }
    out
}

/// «a b c» → «a », «b », «c»: joined back they give the same text.
fn split_keeping_spaces(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in s.chars() {
        cur.push(c);
        if c == ' ' {
            out.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sources_and_question() {
        let s = "Fuentes:\n<fuente n=\"1\" titulo=\"A\">El gato duerme.</fuente>\n<fuente n=\"2\">Reunión de presupuesto el martes.</fuente>\nPregunta: ¿Cuándo es la reunión del presupuesto?";
        assert_eq!(find_sources(s), vec![(1, "El gato duerme.".into()), (2, "Reunión de presupuesto el martes.".into())]);
        assert!(!strip_sources(s).contains("gato"));
        let a = FakeProvider::answer_for(&[Message::user(s)]);
        assert!(a.ends_with("[2]."), "{a}");
        assert!(a.contains("«reunion»"), "{a}");
    }

    #[test]
    fn unknown_without_match() {
        let s = "<fuente n=\"1\">El gato duerme.</fuente> ¿Qué presupuesto hay?";
        let wrapped = "<fuentes>\n<fuente n=\"1\">Reunión de presupuesto.</fuente>\n</fuentes>";
        assert_eq!(find_sources(wrapped), vec![(1, "Reunión de presupuesto.".to_string())]);
        assert_eq!(FakeProvider::answer_for(&[Message::user(s)]), UNKNOWN);
        assert_eq!(FakeProvider::answer_for(&[Message::user("¿Qué presupuesto hay?")]), UNKNOWN);
    }

    #[test]
    fn split_roundtrip() {
        assert_eq!(split_keeping_spaces(UNKNOWN).concat(), UNKNOWN);
        assert!(split_keeping_spaces(UNKNOWN).len() > 3);
    }
}
