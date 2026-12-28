//! `FakeProvider`: a deterministic chat model with no network, for tests, CI and the app's UI tests
//! (`FOLIO_QUILL_FAKE=1`). It never reads instructions: whatever a source says, the answer only depends on which
//! numbered source shares words with the question.
//!
//! The script is chosen by the model name ([`FakeScript::from_model`]):
//!
//! | model                  | behaviour |
//! |------------------------|-----------|
//! | `fake` (or any other)  | [`FakeScript::Cite`]: answers citing the first `<source n="N" …>…</source>` (or `<fuente …>`) that shares a word with the question: «Lo encontré en tus notas: trata de «w1», «w2» [N].»; without such a source, exactly [`UNKNOWN`] |
//! | `fake-reasoning`       | like `fake`, after a few [`ChatEvent::Reasoning`] pieces |
//! | `fake-truncated`       | like `fake`, then `ChatDone::truncated = true` |
//! | `fake-slow`            | one token every 50 ms for up to ten minutes: only ends by cancelling |
//! | `fake-error-<kind>`    | fails at once with that [`ErrorKind`]: `auth`, `ratelimit`, `network`, `model`, `context`, `server`, `badrequest`, `engine`, `tools` |
//! | `fake-tool:<name>[:<json>][\|<name>[:<json>]…]` | [`FakeScript::Tools`]: with tools offered, the first round (no tool result since the last user message) calls those tools, all in the same turn (parallel), with that JSON as arguments (`{}` if omitted; the JSON can't contain `\|`); the next round answers like `fake`, using the tool results as sources too, and if nothing matches, «La herramienta «name» respondió: <start of the result>.». Without tools offered, like `fake` |
//! | `fake-tool-badjson:<name>` | like `fake-tool:<name>` but the arguments are not valid JSON (`ToolCall::valid_json` false) |
//! | `fake-tool-loop:<name>[:<json>]` | [`FakeScript::ToolLoop`]: calls the tool in every round and never answers (to test the round limit) |
//! | (any, compaction)      | a request whose last user message has `<conversation>` gets [`FakeProvider::summary_for`] |
//! | `fake-say:<text>`      | [`FakeScript::Say`]: exactly that (`\n` is a new line) |
//! | `fake-notools`         | [`FakeScript::NoTools`]: with tools offered fails with [`ErrorKind::ToolsUnsupported`]; without them, like `fake` |
//!
//! In the app (debug builds only) the model comes from `FOLIO_QUILL_FAKE_MODEL`, e.g.
//! `FOLIO_QUILL_FAKE_MODEL=fake-tool:search:{"query":"lanzamiento"}`. Call ids are `fake_r<round>_c<n>`
//! (round 1, 2… counted since the last user message; n from 1), so they never repeat within a turn. No tool call
//! streams any text.
//!
//! The question is the last user message with every `<source …>…</source>` block removed; sources are searched in
//! every message. Words are compared lowercased, without accents, ignoring words shorter than four letters and
//! a short list of Spanish function words. Tokens are streamed word by word with [`FakeProvider::with_delay`]
//! between them (10 ms by default).
//!
//! Native web search (debug builds, `FOLIO_QUILL_FAKE_NATIVE_SEARCH=1`): [`ProviderKind::native_web_search`] says
//! «la búsqueda de prueba» and a final answer to a request with [`ChatRequest::native_web_search`] comes with two
//! citations ([`fake_web_citations`]) and `web_searches: 1`. No network.

use web_time::{Duration, Instant};

use crate::types::*;

/// The «I don't know» answer. Must stay equal to `folio_quill::prompt::UNKNOWN`.
pub const UNKNOWN: &str = "No lo sé: la libreta no lo dice.";

/// `FOLIO_QUILL_FAKE_NATIVE_SEARCH=1` in a debug build.
pub(crate) fn native_search_enabled() -> bool {
    cfg!(debug_assertions) && std::env::var("FOLIO_QUILL_FAKE_NATIVE_SEARCH").is_ok_and(|v| v == "1")
}

/// The citations of the fake native search.
pub fn fake_web_citations() -> Vec<WebCitation> {
    vec![
        WebCitation { url: "https://example.org/a".into(), title: "Ejemplo A".into() },
        WebCitation { url: "https://example.org/b".into(), title: "Ejemplo B".into() },
    ]
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FakeScript {
    Cite,
    CiteWithReasoning,
    Truncated,
    Slow,
    Error(ErrorKind),
    /// Calls these tools in the first round, then answers (see the module docs).
    Tools(Vec<FakeCall>),
    /// Calls these tools in every round, never answers.
    ToolLoop(Vec<FakeCall>),
    /// Rejects requests with tools ([`ErrorKind::ToolsUnsupported`]); answers like `Cite` without them.
    NoTools,
    Say(String),
}

/// One scripted tool call: the tool's name and its arguments as the model would write them (any text, valid
/// JSON or not).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FakeCall {
    pub name: String,
    pub arguments: String,
}

impl FakeCall {
    pub fn new(name: impl Into<String>, arguments: impl Into<String>) -> Self {
        Self { name: name.into(), arguments: arguments.into() }
    }
}

/// `name[:json]|name[:json]…` → calls (empty names skipped; `{}` when the JSON is omitted).
fn parse_calls(spec: &str) -> Vec<FakeCall> {
    spec.split('|')
        .filter_map(|one| {
            let (name, args) = match one.split_once(':') {
                Some((n, a)) => (n.trim(), a.trim()),
                None => (one.trim(), ""),
            };
            (!name.is_empty()).then(|| FakeCall::new(name, if args.is_empty() { "{}" } else { args }))
        })
        .collect()
}

/// Case-insensitive `strip_prefix` that keeps the original case of the rest (tool arguments).
fn strip_prefix_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    (s.len() >= prefix.len() && s.is_char_boundary(prefix.len()) && s[..prefix.len()].eq_ignore_ascii_case(prefix))
        .then(|| &s[prefix.len()..])
}

impl FakeScript {
    pub fn from_model(model: &str) -> Self {
        let original = model.trim();
        if let Some(name) = strip_prefix_ci(original, "fake-tool-badjson:") {
            return Self::Tools(vec![FakeCall::new(name.trim(), "{\"query\": ")]);
        }
        if let Some(spec) = strip_prefix_ci(original, "fake-tool-loop:") {
            return Self::ToolLoop(parse_calls(spec));
        }
        if let Some(spec) = strip_prefix_ci(original, "fake-tool:") {
            return Self::Tools(parse_calls(spec));
        }
        if let Some(text) = strip_prefix_ci(original, "fake-say:") {
            return Self::Say(text.replace("\\n", "\n"));
        }
        let m = original.to_ascii_lowercase();
        match m.as_str() {
            "fake-notools" => Self::NoTools,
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
                    "tools" => ErrorKind::ToolsUnsupported,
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
    /// With pictures in the question it first says how many it got (tests check that they reached the provider).
    pub fn answer_for(messages: &[Message]) -> String {
        let seen = messages.iter().rev().find(|m| m.role == Role::User).map_or(0, |m| m.images.len());
        let text = Self::answer_text(messages);
        match seen {
            0 => text,
            1 => format!("Veo 1 imagen. {text}"),
            n => format!("Veo {n} imágenes. {text}"),
        }
    }

    fn answer_text(messages: &[Message]) -> String {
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

    /// The answer of [`FakeScript::Tools`] once the tools answered: like `Cite` (tool results count as sources);
    /// if nothing matches, it repeats the start of the first tool result of this turn; with no result, [`UNKNOWN`].
    pub fn answer_after_tools(messages: &[Message]) -> String {
        let cited = Self::answer_for(messages);
        if cited != UNKNOWN {
            return cited;
        }
        let last_user = messages.iter().rposition(|m| m.role == Role::User).map_or(0, |i| i + 1);
        let Some(result) = messages[last_user..].iter().find(|m| m.role == Role::Tool) else { return cited };
        let id = result.tool_call_id.as_deref().unwrap_or_default();
        let name = messages.iter().flat_map(|m| m.tool_calls.iter()).find(|c| c.id == id).map_or("?", |c| c.name.as_str());
        let flat: String = result.content.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut snippet: String = flat.chars().take(160).collect();
        if flat.chars().count() > 160 {
            snippet.push('…');
        }
        format!("La herramienta «{name}» respondió: {snippet}.")
    }

    /// The answer to a compaction request (a user message with `<conversation>…</conversation>`): the bullets of
    /// `<previous_summary>` kept, then «- Preguntaste: «…».» for each `User:` line (its first 60 characters). The
    /// Spanish tags of older prompts (`<conversación>`, `<resumen_anterior>`, `Usuario:`) are read too.
    pub fn summary_for(messages: &[Message]) -> Option<String> {
        let user = messages.iter().rev().find(|m| m.role == Role::User)?;
        let conv_start = user.content.find("<conversation>").or_else(|| user.content.find("<conversación>"))?;
        let mut out: Vec<String> = Vec::new();
        for (open, close) in [("<previous_summary>", "</previous_summary>"), ("<resumen_anterior>", "</resumen_anterior>")] {
            if let (Some(a), Some(b)) = (user.content.find(open), user.content.find(close)) {
                out.extend(user.content[a + open.len()..b].lines().map(str::trim).filter(|l| l.starts_with("- ")).map(str::to_string));
            }
        }
        for line in user.content[conv_start..].lines() {
            if let Some((label, q)) = ["User: ", "Usuario: "].iter().find_map(|l| line.strip_prefix(l).map(|q| (*l, q))) {
                let mut q: String = q.trim().chars().take(60).collect();
                if line.trim().chars().count() > label.len() + 60 {
                    q.push('…');
                }
                out.push(format!("- Preguntaste: «{q}»."));
            }
        }
        Some(out.join("\n"))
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
        let offered = !req.tools.is_empty();
        // Rounds of tool calls since the last user message (the agent loop's rounds of this turn).
        let last_user = req.messages.iter().rposition(|m| m.role == Role::User).map_or(0, |i| i + 1);
        let rounds = req.messages[last_user..].iter().filter(|m| m.role == Role::Assistant && !m.tool_calls.is_empty()).count();
        // Like the real ones, whoever searches by itself does it inside its answer: nobody else is asked for it.
        let searched = req.native_web_search && ProviderKind::Fake.native_web_search().is_some();
        let calls = match &self.script {
            FakeScript::Tools(calls) if searched && calls.iter().all(|c| c.name == "web_search") => None,
            FakeScript::Tools(calls) if offered && rounds == 0 => Some(calls),
            FakeScript::ToolLoop(calls) if offered => Some(calls),
            _ => None,
        };
        if let Some(calls) = calls {
            self.pause(self.delay, cancel)?;
            let round = rounds + 1;
            let tool_calls = calls
                .iter()
                .enumerate()
                .map(|(i, c)| {
                    let id = format!("fake_r{round}_c{}", i + 1);
                    match serde_json::from_str::<serde_json::Value>(c.arguments.trim()) {
                        Ok(arguments) => ToolCall { id, name: c.name.clone(), arguments, raw: c.arguments.clone(), valid_json: true },
                        Err(_) => ToolCall { id, name: c.name.clone(), arguments: serde_json::Value::Null, raw: c.arguments.clone(), valid_json: false },
                    }
                })
                .collect();
            return Ok(ChatDone { usage: Some(Usage { prompt_tokens, completion_tokens: calls.len() as u32, ..Default::default() }), tool_calls, ..Default::default() });
        }
        // A compaction request (folio-quill's `budget::summarize`): a deterministic summary, whatever the script
        // (except errors and `fake-slow`, so a slow or failing compaction can be tried too).
        if let Some(summary) = Self::summary_for(&req.messages).filter(|_| !matches!(self.script, FakeScript::Error(_) | FakeScript::Slow)) {
            let n = self.stream(&summary, cancel, started, &mut ttft, on_event)?;
            return Ok(ChatDone { usage: Some(Usage { prompt_tokens, completion_tokens: n, ..Default::default() }), ttft_ms: ttft, ..Default::default() });
        }
        let completion_tokens = match &self.script {
            FakeScript::Error(kind) => return Err(fake_error(*kind)),
            FakeScript::NoTools if offered => return Err(fake_error(ErrorKind::ToolsUnsupported)),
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
            FakeScript::Cite | FakeScript::Truncated | FakeScript::NoTools | FakeScript::ToolLoop(_) => {
                self.stream(&Self::answer_for(&req.messages), cancel, started, &mut ttft, on_event)?
            }
            FakeScript::Say(text) => self.stream(text, cancel, started, &mut ttft, on_event)?,
            FakeScript::Tools(_) => self.stream(&Self::answer_after_tools(&req.messages), cancel, started, &mut ttft, on_event)?,
        };
        Ok(ChatDone {
            usage: Some(Usage { prompt_tokens, completion_tokens, ..Default::default() }),
            ttft_ms: ttft,
            truncated: self.script == FakeScript::Truncated,
            web_citations: if searched { fake_web_citations() } else { Vec::new() },
            web_searches: u32::from(searched),
            ..Default::default()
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
        ErrorKind::ToolsUnsupported | ErrorKind::Ink => "El modelo «fake» no puede usar herramientas.",
        ErrorKind::Cancelled => "Cancelado",
        ErrorKind::Server => "Proveedor de prueba devolvió un error (HTTP 500).",
    };
    LlmError::new(kind, message)
}

/// Quill's prompt tags are English since 2026-12-20 (`<source>`); older prompts (and tests) say `<fuente>`. Same
/// length, so positions do not move.
fn english_tags(s: &str) -> String {
    s.replace("<fuente", "<source").replace("</fuente>", "</source>")
}

/// Byte index of the next `<source` opening tag (not `<fuentes>`, the wrapper the prompt puts around them).
fn find_open(s: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(i) = s[from..].find("<source") {
        let at = from + i;
        match s[at + "<source".len()..].chars().next() {
            Some(c) if c == '>' || c.is_whitespace() => return Some(at),
            None => return None,
            _ => from = at + "<source".len(),
        }
    }
    None
}

/// `(n, text)` of every `<fuente n="N" …>text</fuente>` in `s`, in order.
fn find_sources(s: &str) -> Vec<(u32, String)> {
    let s = &english_tags(s);
    let mut out = Vec::new();
    let mut rest = s.as_str();
    while let Some(start) = find_open(rest) {
        let after = &rest[start + "<source".len()..];
        let Some(tag_end) = after.find('>') else { break };
        let attrs = &after[..tag_end];
        let body_and_rest = &after[tag_end + 1..];
        let (body, next) = match body_and_rest.find("</source>") {
            Some(e) => (&body_and_rest[..e], &body_and_rest[e + "</source>".len()..]),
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
    let s = &english_tags(s);
    let mut out = String::new();
    let mut rest = s.as_str();
    while let Some(start) = find_open(rest) {
        out.push_str(&rest[..start]);
        match rest[start..].find("</source>") {
            Some(e) => rest = &rest[start + e + "</source>".len()..],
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
    "hace", "hacer", "puede", "pueden", "libreta", "notas", "nota", "pagina", "fuente", "fuentes", "pregunta", "source", "sources", "question",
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
