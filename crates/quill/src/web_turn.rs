//! Quill and the web (docs/PLAN_MIGRACION.md, «Quill y la web»): what is chosen in Ajustes › Quill › Web, and running
//! `web_search` / `read_web` ([`crate::web`]) on the question's thread with `folio-web`.
//!
//! - Undecided at first: the tools are offered and the first call to one asks with a card ([`WebTurn::asks`]). On,
//!   without an engine, Quill only reads the addresses it is given («Solo leer enlaces»).
//! - What was searched for a while ago ([`KEPT_FOR`]) is not searched again; it is only in memory.
//! - Reads: no permission card. What they return is web text: it taints the turn ([`Taint::web`]), so any change
//!   after it asks with the web card.
//! - At most [`MAX_READS`] downloads and [`MAX_SEARCHES`] searches per question; then an error for the model.
//! - Never offered to MCP clients nor through the Copilot bridge: only to Quill's own loop.
//! - The log gets the engine, sizes, counts and durations; never the query, the path or the text.

use std::collections::HashMap;

use folio_i18n::tr;
use folio_llm::{CancelToken, ChatProvider, ErrorKind, ToolCall, ToolSpec};
use crate::agent::ToolOutcome;
use crate::tools::Taint;
use crate::web::{self as qweb, T_WEB_SEARCH, T_READ_WEB};
use crate::{Source, prompt};
use folio_web::engines::{Engine, Needs};
use folio_web::search::{DEFAULT_COUNT, Hit, MAX_COUNT, SearchConfig};
use serde_json::{Value, json};
use zeroize::Zeroizing;

/// Pages downloaded per question, at most.
pub const MAX_READS: usize = 5;
/// Searches per question, at most.
pub const MAX_SEARCHES: usize = 3;
/// How long a search is good for.
const KEPT_FOR: web_time::Duration = web_time::Duration::from_secs(30 * 60);
/// Searches kept, at most.
const KEPT: usize = 40;
/// Characters of one search's results given to the model, at most.
pub const MAX_SEARCH_CHARS: usize = 8_000;

/// Ajustes › Quill › Web.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WebPrefs {
    /// «Dejar que Quill use la web» (off by default).
    pub enabled: bool,
    /// The person said yes or no. Until then the first call to a web tool asks ([`WebTurn::asks`]).
    pub asked: bool,
    /// The engine id (`folio_web::engines::Engine::id`); `None`: «Solo leer enlaces».
    pub engine: Option<String>,
    /// The user's SearXNG address.
    pub searxng_url: String,
    /// With the provider's own search chosen: the basic one was allowed for the providers that have none.
    pub basic: bool,
}

impl WebPrefs {
    pub fn from_json(v: Option<&Value>) -> Self {
        let Some(v) = v else { return Self::default() };
        let enabled = v.get("enabled").and_then(Value::as_bool).unwrap_or(false);
        let engine = v.get("engine").and_then(Value::as_str).filter(|e| *e == PROVIDER || Engine::from_id(e).is_some()).map(str::to_string);
        let searxng_url = v.get("searxngUrl").and_then(Value::as_str).unwrap_or("").to_string();
        // Before there was `asked`, every file said `enabled: false` from the start: only one with something else
        // chosen says that somebody was there.
        let asked = v.get("asked").and_then(Value::as_bool).unwrap_or(false) || enabled || engine.is_some() || !searxng_url.is_empty();
        Self { enabled, asked, engine, searxng_url, basic: v.get("basic").and_then(Value::as_bool).unwrap_or(false) }
    }

    pub fn to_json(&self) -> Value {
        json!({ "enabled": self.enabled, "asked": self.asked, "engine": self.engine, "searxngUrl": self.searxng_url, "basic": self.basic })
    }

    /// «Permitir» on the first card. What was chosen in the settings while it waited stays.
    /// `refused`: the provider's own search does not work with this key ([`search_refused`]).
    pub fn allow(&mut self, provider: folio_llm::ProviderKind, refused: bool) {
        let own = native_name(provider).is_some() && !refused;
        if self.asked {
            self.basic |= self.enabled && self.provider_search() && !own;
            return;
        }
        *self = Self { enabled: true, asked: true, engine: Some(if own { PROVIDER } else { Engine::Basic.id() }.into()), searxng_url: std::mem::take(&mut self.searxng_url), basic: false };
    }

    /// Who will be asked if the answer is «Permitir», by its name.
    pub fn would_ask(&self, provider: folio_llm::ProviderKind, refused: bool) -> String {
        let mut p = self.clone();
        p.allow(provider, refused);
        let e = if p.basic { Some(Engine::Basic) } else { p.engine() };
        if p.provider_search() && !p.basic { native_name(provider) } else { e.map(|e| e.name().to_string()) }.unwrap_or_default()
    }

    pub fn engine(&self) -> Option<Engine> {
        self.engine.as_deref().and_then(Engine::from_id)
    }

    /// «La búsqueda de tu proveedor de Quill» is chosen.
    pub fn provider_search(&self) -> bool {
        // a page cannot read others, nor ask the search engines
        cfg!(target_arch = "wasm32") || self.engine.as_deref() == Some(PROVIDER)
    }
}

/// The `engine` value of «La búsqueda de tu proveedor de Quill».
pub const PROVIDER: &str = "provider";

/// The name of a chat provider's own web search, as shown («Google (por Gemini)»); `None`: it has none.
pub fn native_name(kind: folio_llm::ProviderKind) -> Option<String> {
    kind.native_web_search().map(str::to_string)
}

/// The keychain entry of an engine's key.
pub fn key_entry(e: Engine) -> String {
    format!("quill/web/{}", e.id())
}

/// The search set-up of these preferences (blocking: `key` reads the keychain). `None`: no engine, or it lacks its key
/// or its address.
pub fn search_config(p: &WebPrefs, key: impl FnOnce(Engine) -> Option<Zeroizing<String>>) -> Option<SearchConfig> {
    let engine = p.engine()?;
    let (key, base_url) = match engine.needs() {
        Needs::Key => (Some(key(engine)?.to_string()), None),
        Needs::Url => (None, Some(Some(p.searxng_url.trim().to_string()).filter(|u| !u.is_empty())?)),
        Needs::Nothing => (None, None),
    };
    // results in the interface language (Wikipedia's edition, the engines' language filter)
    // (the engines with a list of their own have not all of Folio's languages)
    let lang = if matches!(engine, Engine::Basic | Engine::Searxng) { folio_i18n::lang().code() } else { folio_i18n::pick("es", "en") };
    Some(SearchConfig { engine, key, base_url, lang: lang.into(), country: None })
}

/// «Probar» in Ajustes: one search for "Folio" (blocking). The number of results, or the reason in Spanish.
pub fn try_engine(cfg: &SearchConfig) -> Result<usize, String> {
    let started = web_time::Instant::now();
    let r = folio_web::search::search(cfg, "Folio", 3, &|| false);
    folio_log::info("quill: web: engine tried", &[("engine", cfg.engine.id().into()), ("ok", r.is_ok().into()), ("results", r.as_ref().map(|h| h.len()).unwrap_or(0).into()), ("ms", folio_log::since(started))]);
    r.map(|h| h.len()).map_err(|e| e.message())
}

/// What a question may do with the web, set when it starts.
#[derive(Default)]
pub struct WebTurn {
    /// The web tools are offered.
    pub on: bool,
    /// Nobody has said whether the web may be used, or only the provider's own search was allowed and this one has none
    /// ([`Self::reads_on`]): whoever runs the tools asks before the first call that [`Self::needs_ok`].
    pub asks: bool,
    /// The web is on: reading an address does not ask, only searching does.
    reads_on: bool,
    /// «Ahora no»: not in this question.
    not_now: bool,
    /// The model was told to ask for the city.
    place_told: bool,
    /// The search engine (`None`: only `leer_web`).
    pub search: Option<SearchConfig>,
    /// The chat provider searches by itself this turn (its name, «Google (por Gemini)»): no `buscar_web`, except
    /// with [`Self::grounded_by`].
    pub native: Option<String>,
    /// Gemini can't search in a request that has function tools, so its Google search is `web_search` run as a
    /// request of its own ([`qweb::research`]) with this provider: the model decides when to search, as with any
    /// engine. Set by the caller after [`Self::resolve`].
    pub grounded_by: Option<Box<dyn ChatProvider>>,
    /// What those grounded searches did, for the answer (Google's terms: its pages and suggestions are shown).
    pub grounded: Option<Grounded>,
    /// The Gemini connection's key entry (`KeyRef::id`), to remember that Google refused its searches.
    pub grounded_key: String,
    reads: usize,
    searches: usize,
    /// Pages downloaded this question (a long page read in pieces is downloaded once).
    pages: HashMap<String, folio_web::article::Article>,
}

/// The grounded searches of a question ([`WebTurn::grounded_by`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Grounded {
    pub searches: u32,
    /// The pages they used, as given to the model (its numbers change when the turn renumbers them).
    pub pages: Vec<Source>,
    /// The last Search Suggestions HTML.
    pub entry_point_html: Option<String>,
}

/// What the «salió del equipo» line learns from one web call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WebUse {
    /// A search went to this engine (its name).
    Search(String),
    /// A page was downloaded.
    Page,
}

impl WebTurn {
    /// Blocking (the key comes from the keychain): call it on the question's thread. `provider`: the chat's
    /// provider, for «La búsqueda de tu proveedor»; `refused`: it does not work with this key ([`search_refused`]). Without
    /// one, the basic search takes its place, once it is allowed.
    pub fn resolve(p: &WebPrefs, provider: folio_llm::ProviderKind, refused: bool, key: impl FnOnce(Engine) -> Option<Zeroizing<String>>) -> Self {
        if !p.enabled {
            // (a page can only search with the provider's own)
            let could = !cfg!(target_arch = "wasm32") || native_name(provider).is_some();
            return Self { on: !p.asked && could, asks: !p.asked && could, ..Self::default() };
        }
        if p.provider_search() {
            let native = native_name(provider).filter(|_| !refused);
            let basic = native.is_none() && !cfg!(target_arch = "wasm32");
            let search = (basic && p.basic).then(|| search_config(&WebPrefs { engine: Some(Engine::Basic.id().into()), ..p.clone() }, |_| None)).flatten();
            return Self { on: true, reads_on: true, asks: basic && !p.basic, native, search, ..Self::default() };
        }
        Self { on: true, search: search_config(p, key), ..Self::default() }
    }

    pub fn specs(&self) -> Vec<ToolSpec> {
        if !self.on {
            return Vec::new();
        }
        let mut specs = qweb::specs(self.asks || self.search.is_some() || self.grounded_by.is_some());
        // A browser reads no page of another site, nor asks a search engine: only the provider's own search.
        if cfg!(target_arch = "wasm32") {
            specs.retain(|s| s.name == T_WEB_SEARCH && (self.asks || self.grounded_by.is_some()));
        }
        specs
    }

    /// The person has to be asked before this call.
    pub fn needs_ok(&self, call: &ToolCall) -> bool {
        self.asks && !(self.reads_on && call.name == T_READ_WEB)
    }

    /// «Ahora no»: what the model is told, now and if it insists.
    pub fn refuse(&mut self) -> ToolOutcome {
        (self.not_now, self.asks) = (true, false);
        ToolOutcome::error(NOT_NOW)
    }

    /// The call with the city, if it depends on it. `city`: as in [`prompt::web_tool_rules`]. `Err`: nobody has said it and
    /// the model has to ask for it (only once: then it goes without).
    pub fn placed(&mut self, call: &ToolCall, city: Option<&str>) -> Result<ToolCall, ToolOutcome> {
        match city {
            _ if !qweb::needs_place(call) => {}
            Some(c) => return Ok(qweb::near(call, c)),
            None if !std::mem::replace(&mut self.place_told, true) => {
                return Err(ToolOutcome::error("The user's city is not known. Ask them in one short sentence which city they mean, or search again with the place in the query if they already said it."));
            }
            None => {}
        }
        Ok(call.clone())
    }

    /// Run `web_search` or `read_web`. `used` hears every search sent and page downloaded.
    pub async fn call_later(&mut self, call: &ToolCall, cancel: &CancelToken, used: &mut dyn FnMut(WebUse)) -> ToolOutcome {
        if self.not_now && !(self.reads_on && call.name == T_READ_WEB) {
            return ToolOutcome::error(NOT_NOW);
        }
        if !self.on || self.needs_ok(call) {
            return ToolOutcome::error("The web is turned off in Settings › Quill › Web.");
        }
        let args = match crate::agent::object_args(call) {
            Ok(a) => a.clone(),
            Err(e) => return ToolOutcome::error(e),
        };
        let started = web_time::Instant::now();
        let out = match call.name.as_str() {
            T_READ_WEB => self.read(&args, cancel, used),
            T_WEB_SEARCH if self.grounded_by.is_some() => self.grounded_search(&args, cancel, used).await,
            T_WEB_SEARCH => self.search(&args, cancel, used),
            _ => ToolOutcome::error(format!("There is no tool \"{}\".", call.name)),
        };
        folio_log::info(
            "quill: web tool finished",
            &[("tool", folio_log::text(&call.name)), ("ok", out.ok.into()), ("result_bytes", out.content.len().into()), ("sources", out.sources.len().into()), ("reads", self.reads.into()), ("searches", self.searches.into()), ("ms", folio_log::since(started))],
        );
        out
    }

    fn read(&mut self, args: &serde_json::Map<String, Value>, cancel: &CancelToken, used: &mut dyn FnMut(WebUse)) -> ToolOutcome {
        let url = args.get("url").and_then(Value::as_str).map(str::trim).unwrap_or("").to_string();
        if url.is_empty() {
            return ToolOutcome::error("Missing \"url\".");
        }
        let from = args.get("from").and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))).unwrap_or(0) as usize;
        if !self.pages.contains_key(&url) {
            if self.reads >= MAX_READS {
                return ToolOutcome::error(format!("You have already read {MAX_READS} web pages for this question, the maximum. Answer with what you have."));
            }
            self.reads += 1;
            match folio_web::fetch::page(&url, &|| cancel.is_cancelled()) {
                Ok(a) => {
                    used(WebUse::Page);
                    self.pages.insert(url.clone(), a);
                }
                Err(e) => {
                    folio_log::info("quill: web: page not read", &[("reason", web_error_word(&e).into())]);
                    return ToolOutcome::error(e.message());
                }
            }
        }
        let a = &self.pages[&url];
        let (piece, next) = qweb::piece(&a.markdown, from, qweb::PAGE_PIECE_CHARS);
        if piece.trim().is_empty() && from > 0 {
            return ToolOutcome::error("The page has no more text.");
        }
        let title = if a.title.trim().is_empty() { a.site.clone() } else { a.title.clone() };
        let meta = json!({"tool": T_READ_WEB, "site": a.site, "words": a.words, "next": next});
        let mut source = Source::web(&url, &title, &piece);
        source.n = 1;
        ToolOutcome { content: format!("{meta}\n{}", prompt::web_block(1, &url, &title, &piece)), ok: true, sources: vec![source], taint: Taint::web(), change: None }
    }

    fn search(&mut self, args: &serde_json::Map<String, Value>, cancel: &CancelToken, used: &mut dyn FnMut(WebUse)) -> ToolOutcome {
        let Some(cfg) = self.search.clone() else {
            return ToolOutcome::error("No search engine is chosen: you can only read the addresses the user gives you.");
        };
        let q = args.get("query").and_then(Value::as_str).map(str::trim).unwrap_or("");
        if q.is_empty() {
            return ToolOutcome::error("Missing \"query\".");
        }
        let count = args.get("limit").and_then(Value::as_u64).map(|n| (n as usize).clamp(1, MAX_COUNT)).unwrap_or(DEFAULT_COUNT);
        let hits = match kept(&cfg, q, count) {
            Some(h) => h,
            None if self.searches >= MAX_SEARCHES => {
                return ToolOutcome::error(format!("You have already searched {MAX_SEARCHES} times for this question, the maximum. Answer with what you have or read one of the pages found."));
            }
            None => {
                self.searches += 1;
                match look(&cfg, q, count, cancel, used) {
                    Ok(h) => h,
                    Err(e) => return ToolOutcome::error(e.message()),
                }
            }
        };
        let mut body = String::new();
        let mut sources = Vec::new();
        for h in hits {
            let n = sources.len() as u32 + 1;
            let el = prompt::web_block(n, &h.url, &h.title, &h.snippet);
            if body.chars().count() + el.chars().count() > MAX_SEARCH_CHARS {
                break;
            }
            body.push_str(&el);
            let mut s = Source::web(&h.url, if h.title.trim().is_empty() { &h.site } else { &h.title }, &h.snippet);
            s.n = n;
            sources.push(s);
        }
        let meta = json!({"tool": T_WEB_SEARCH, "engine": cfg.engine.name(), "results": sources.len()});
        if sources.is_empty() {
            return ToolOutcome { content: format!("{meta}\n(the search engine found nothing)"), ok: true, sources, taint: Taint::web(), change: None };
        }
        ToolOutcome { content: format!("{meta}\n{body}"), ok: true, sources, taint: Taint::web(), change: None }
    }
}

const NOT_NOW: &str = "The user does not want to use the internet now. Do not call web_search or read_web again for this question: answer with what you have, \
and if that is not enough say so in one sentence.";

/// One search sent to the engine, and kept.
fn look(cfg: &SearchConfig, q: &str, count: usize, cancel: &CancelToken, used: &mut dyn FnMut(WebUse)) -> Result<Vec<Hit>, folio_web::WebError> {
    used(WebUse::Search(cfg.engine.name().to_string()));
    let hits = folio_web::search::search(cfg, q, count, &|| cancel.is_cancelled())
        .inspect_err(|e| folio_log::info("quill: web: search failed", &[("engine", cfg.engine.id().into()), ("reason", web_error_word(e).into())]))?;
    if !hits.is_empty() {
        keep(cfg, q, count, &hits, web_time::Instant::now());
    }
    Ok(hits)
}

/// The best results for whoever cannot use tools, as sources (their numbers are for the caller to give).
pub fn search_once(cfg: &SearchConfig, q: &str, most: usize, chars: usize, cancel: &CancelToken, used: &mut dyn FnMut(WebUse)) -> Result<Vec<Source>, folio_web::WebError> {
    let hits = match kept(cfg, q, DEFAULT_COUNT) {
        Some(h) => h,
        None => look(cfg, q, DEFAULT_COUNT, cancel, used)?,
    };
    Ok(hits.iter().take(most).map(|h| Source::web(&h.url, if h.title.trim().is_empty() { &h.site } else { &h.title }, h.snippet.chars().take(chars).collect::<String>())).collect())
}

struct Search {
    of: String,
    at: web_time::Instant,
    hits: Vec<Hit>,
}

/// What was searched for lately, only while Folio is open.
static SEARCHES: std::sync::Mutex<Vec<Search>> = std::sync::Mutex::new(Vec::new());

fn search_key(cfg: &SearchConfig, q: &str, count: usize) -> String {
    let q = folio_core::fold(q).split_whitespace().collect::<Vec<_>>().join(" ");
    format!("{}\n{}\n{}\n{count}\n{q}", cfg.engine.id(), cfg.lang, cfg.base_url.as_deref().unwrap_or(""))
}

fn kept(cfg: &SearchConfig, q: &str, count: usize) -> Option<Vec<Hit>> {
    kept_at(cfg, q, count, web_time::Instant::now())
}

fn kept_at(cfg: &SearchConfig, q: &str, count: usize, now: web_time::Instant) -> Option<Vec<Hit>> {
    let mut all = SEARCHES.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|s| now.saturating_duration_since(s.at) < KEPT_FOR);
    let of = search_key(cfg, q, count);
    all.iter().find(|s| s.of == of).map(|s| s.hits.clone())
}

fn keep(cfg: &SearchConfig, q: &str, count: usize, hits: &[Hit], at: web_time::Instant) {
    let mut all = SEARCHES.lock().unwrap_or_else(|e| e.into_inner());
    let of = search_key(cfg, q, count);
    all.retain(|s| s.of != of);
    if all.len() >= KEPT {
        all.remove(0);
    }
    all.push(Search { of, at, hits: hits.to_vec() });
}

impl WebTurn {
    /// `web_search` through the chat provider's own search (Gemini's Google Search), as a request of its own.
    async fn grounded_search(&mut self, args: &serde_json::Map<String, Value>, cancel: &CancelToken, used: &mut dyn FnMut(WebUse)) -> ToolOutcome {
        let Some(provider) = self.grounded_by.as_deref() else { return ToolOutcome::error("No search engine is chosen.") };
        let q = args.get("query").and_then(Value::as_str).map(str::trim).unwrap_or("");
        if q.is_empty() {
            return ToolOutcome::error("Missing \"query\".");
        }
        if self.searches >= MAX_SEARCHES {
            return ToolOutcome::error(format!("You have already searched {MAX_SEARCHES} times for this question, the maximum. Answer with what you have or read one of the pages found."));
        }
        self.searches += 1;
        let name = self.native.clone().unwrap_or_default();
        used(WebUse::Search(name.clone()));
        let r = match qweb::research_later(provider, q, cancel).await {
            Ok(r) => r,
            Err(e) => {
                folio_log::warn("quill: web: provider search failed", &[("provider", provider.kind().id().into()), ("kind", folio_log::text(&format!("{:?}", e.kind))), ("detail", e.detail.as_deref().map(folio_log::text).into())]);
                let refused = is_no_grounding(provider.kind(), &e);
                if refused {
                    mark_refused(&self.grounded_key);
                }
                return grounded_error(refused, &e);
            }
        };
        let g = self.grounded.get_or_insert_with(Grounded::default);
        g.searches += r.searches.max(1);
        if r.entry_point_html.is_some() {
            g.entry_point_html = r.entry_point_html.clone();
        }
        let sources = r.sources(1);
        for s in &sources {
            if !g.pages.iter().any(|p| p.web_url() == s.web_url()) {
                g.pages.push(s.clone());
            }
        }
        let meta = json!({"tool": T_WEB_SEARCH, "engine": name, "results": sources.len()});
        if sources.is_empty() {
            // a summary without pages can't be cited: the model is told what Google said, as plain text
            let text = if r.text.is_empty() { "(the search found nothing)".to_string() } else { r.text.clone() };
            return ToolOutcome { content: format!("{meta}\n{text}"), ok: true, sources, taint: Taint::web(), change: None };
        }
        let body: String = sources.iter().map(|s| prompt::web_block(s.n, s.web_url().unwrap_or_default(), &s.title, &s.text)).collect();
        ToolOutcome { content: format!("{meta}\n{body}"), ok: true, sources, taint: Taint::web(), change: None }
    }
}

/// Google refused a grounded search for the key's plan. Google Search through Gemini is not in the Gemini API's free
/// tier (<https://aistudio.google.com/docs/pricing>, «Grounding with Google Search»: «Not available» in the free
/// tier; read 2026-12-20) and the API has no way to ask a key's tier: a free key gets a 429 «You exceeded your
/// current quota, please check your plan and billing details» at once, every time, while its plain requests work.
/// A short burst over a paid project's limits says the same, so «Comprobar de nuevo» in Ajustes clears the mark.
pub fn is_no_grounding(kind: folio_llm::ProviderKind, e: &folio_llm::LlmError) -> bool {
    let text = format!("{} {}", e.message, e.detail.as_deref().unwrap_or("")).to_lowercase();
    kind == folio_llm::ProviderKind::Gemini && e.kind == ErrorKind::RateLimit && (text.contains("quota") || text.contains("billing") || text.contains("resource_exhausted"))
}

/// Gemini connections (`KeyRef::id`) whose searches Google refused this session ([`is_no_grounding`]).
static REFUSED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

pub fn mark_refused(key_id: &str) {
    let mut v = REFUSED.lock().unwrap_or_else(|e| e.into_inner());
    if !v.iter().any(|k| k == key_id) {
        v.push(key_id.to_string());
        folio_log::info("quill: web: gemini search refused for the plan, marked", &[]);
    }
}

/// A search of that connection worked.
pub fn clear_refused(key_id: &str) {
    REFUSED.lock().unwrap_or_else(|e| e.into_inner()).retain(|k| k != key_id);
}

/// Google refused this Gemini connection's searches: Quill doesn't offer them and Ajustes shows why.
pub fn search_refused(key_id: &str) -> bool {
    REFUSED.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|k| k == key_id)
}

/// The result of a failed grounded search: the user sees why (`user`, in the interface language); the model is told
/// not to answer as if it had searched.
fn grounded_error(refused: bool, e: &folio_llm::LlmError) -> ToolOutcome {
    let user = if refused { tr!("quillset-web-gemini-no-grounding") } else { e.message.clone() };
    let content = json!({
        "error": "The web search failed; nothing was searched.",
        "user": user,
        "note": "Tell the user, in the language of the question, that the web search did not work and why (the `user` text), and answer only with what you have. Do not try web_search again for this question.",
    });
    ToolOutcome { content: content.to_string(), ok: false, sources: Vec::new(), taint: Taint::default(), change: None }
}

/// The kind of a web error, for the log (never the address).
fn web_error_word(e: &folio_web::WebError) -> &'static str {
    use folio_web::WebError as E;
    match e {
        E::BadUrl => "bad_url",
        E::Local { .. } => "local_address",
        E::Redirects => "redirects",
        E::TooBig => "too_big",
        E::NotHtml { .. } => "not_html",
        E::Status(_) => "status",
        E::Network(_) => "network",
        E::BadKey => "bad_key",
        E::Quota => "quota",
        E::Cancelled => "cancelled",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// None of these waits for anything.
    fn at(f: impl Future<Output = ToolOutcome>) -> ToolOutcome {
        folio_llm::at_once(f).expect("answers at once")
    }

    #[test]
    fn prefs_load_old_files_and_round_trip() {
        assert_eq!(WebPrefs::from_json(None), WebPrefs::default());
        assert!(!WebPrefs::default().enabled, "off by default");
        let p = WebPrefs { enabled: true, asked: true, engine: Some("brave".into()), searxng_url: "https://s.example".into(), basic: true };
        assert_eq!(WebPrefs::from_json(Some(&p.to_json())), p);
        // an engine this Folio does not know is dropped (back to «Solo leer enlaces»)
        assert_eq!(WebPrefs::from_json(Some(&json!({"enabled": true, "engine": "google"}))).engine, None);
        assert_eq!(key_entry(Engine::Brave), "quill/web/brave");
    }

    const P: folio_llm::ProviderKind = folio_llm::ProviderKind::Ollama;

    #[test]
    fn off_offers_nothing_and_read_only_has_no_search() {
        assert!(WebTurn::resolve(&WebPrefs { asked: true, ..Default::default() }, P, false, |_| None).specs().is_empty());
        let t = WebTurn::resolve(&WebPrefs { enabled: true, ..Default::default() }, P, false, |_| None);
        let names: Vec<String> = t.specs().into_iter().map(|s| s.name).collect();
        assert_eq!(names, vec![T_READ_WEB.to_string()]);
        // SearXNG without its address: no search
        let t = WebTurn::resolve(&WebPrefs { enabled: true, engine: Some("searxng".into()), searxng_url: " ".into(), ..Default::default() }, P, false, |_| None);
        assert!(t.search.is_none());
        let t = WebTurn::resolve(&WebPrefs { enabled: true, engine: Some("searxng".into()), searxng_url: "https://s.example".into(), ..Default::default() }, P, false, |_| None);
        assert_eq!(t.specs().len(), 2);
        // Claude searches by itself: its tool is called `web_search` too, so Folio's is not sent next to it
        let t = WebTurn::resolve(&WebPrefs { enabled: true, engine: Some(PROVIDER.into()), ..Default::default() }, folio_llm::ProviderKind::Anthropic, false, |_| None);
        assert!(t.native.is_some() && !t.asks);
        assert_eq!(t.specs().into_iter().map(|s| s.name).collect::<Vec<_>>(), [T_READ_WEB]);
        assert_eq!(WebPrefs::from_json(Some(&json!({"engine": "provider"}))).engine.as_deref(), Some(PROVIDER));
    }

    #[test]
    fn undecided_it_asks_first() {
        // What an older Folio wrote without anybody choosing is not a «no».
        let old = WebPrefs::from_json(Some(&json!({"enabled": false, "engine": null, "searxngUrl": ""})));
        assert!(!old.asked);
        let no = WebPrefs { asked: true, ..Default::default() };
        assert!(!WebTurn::resolve(&no, P, false, |_| None).on);
        let mut t = WebTurn::resolve(&old, P, false, |_| None);
        assert!(t.asks && t.specs().len() == 2);
        let call = ToolCall { id: "c".into(), name: T_WEB_SEARCH.into(), raw: String::new(), arguments: json!({"query": "x"}), valid_json: true };
        let go = |t: &mut WebTurn| at(t.call_later(&call, &CancelToken::new(), &mut |_| panic!("nothing sent")));
        assert!(!go(&mut t).ok, "nothing goes out before the answer");
        assert!(t.refuse().content.contains("Do not call"));
        assert!(!t.asks && go(&mut t).content.contains("does not want"));
    }

    /// Allowed with a provider that searches, and then another that does not: every kind can search on the next question,
    /// or asks before going to somebody else.
    #[test]
    fn what_was_allowed_serves_with_any_provider() {
        use folio_llm::ProviderKind as K;
        let call = |name: &str| ToolCall { id: "c".into(), name: name.into(), raw: String::new(), arguments: json!({"query": "x"}), valid_json: true };
        for first in [K::Anthropic, K::Gemini, K::OpenAi, K::Mistral, K::Ollama] {
            for (next, refused) in [(K::Anthropic, false), (K::Gemini, false), (K::Gemini, true), (K::OpenAi, false), (K::Mistral, false), (K::Embedded, false), (K::Nano, false)] {
                let mut p = WebPrefs::default();
                p.allow(first, false);
                let p = WebPrefs::from_json(Some(&p.to_json()));
                let t = WebTurn::resolve(&p, next, refused, |_| None);
                assert_eq!([t.native.is_some(), t.search.is_some(), t.asks].iter().filter(|x| **x).count(), 1, "{first:?} {next:?} {refused}");
                assert_eq!(t.specs().iter().any(|s| s.name == T_WEB_SEARCH), t.native.is_none());
                if !t.asks {
                    continue;
                }
                // Reading was allowed: only searching asks, and the card says who gets it.
                assert!(t.needs_ok(&call(T_WEB_SEARCH)) && !t.needs_ok(&call(T_READ_WEB)));
                assert_eq!(p.would_ask(next, refused), Engine::Basic.name());
                let mut p = p.clone();
                p.allow(next, refused);
                assert_eq!(p.engine.as_deref(), Some(PROVIDER), "the first one still searches with its own");
                let p = WebPrefs::from_json(Some(&p.to_json()));
                assert!(WebTurn::resolve(&p, first, false, |_| None).native.is_some());
                let t = WebTurn::resolve(&p, next, refused, |_| None);
                assert!(!t.asks && t.search.is_some_and(|s| s.engine == Engine::Basic));
            }
        }
    }

    #[test]
    fn allowing_takes_the_providers_search_or_the_basic_one() {
        use folio_llm::ProviderKind as K;
        let allowed = |k, refused| {
            let mut p = WebPrefs::default();
            p.allow(k, refused);
            assert!(p.enabled && p.asked);
            p.engine.unwrap()
        };
        assert_eq!(allowed(K::Gemini, false), PROVIDER);
        assert_eq!(allowed(K::Gemini, true), "basic");
        assert_eq!(allowed(K::Mistral, false), "basic");
        assert_eq!(allowed(K::Nano, false), "basic");
        assert_eq!(WebPrefs::default().would_ask(K::Mistral, false), Engine::Basic.name());
        // What was chosen meanwhile in the settings stays.
        let mut p = WebPrefs { enabled: true, asked: true, engine: Some("brave".into()), ..Default::default() };
        p.allow(K::Gemini, false);
        assert_eq!(p.engine.as_deref(), Some("brave"));
    }

    #[test]
    fn the_city_goes_in_what_is_searched_for() {
        let call = |q: &str, place: bool| ToolCall { id: "c".into(), name: T_WEB_SEARCH.into(), raw: String::new(), arguments: json!({"query": q, "needs_place": place}), valid_json: true };
        let q = |c: ToolCall| c.arguments["query"].as_str().unwrap().to_string();
        let mut t = WebTurn { on: true, ..Default::default() };
        assert_eq!(q(t.placed(&call("horario biblioteca", true), Some("Valencia")).unwrap()), "horario biblioteca Valencia");
        assert_eq!(q(t.placed(&call("biblioteca de valencia", true), Some("València")).unwrap()), "biblioteca de valencia");
        assert_eq!(q(t.placed(&call("precio del oro", false), Some("Valencia")).unwrap()), "precio del oro");
        assert_eq!(q(t.placed(&call("horario biblioteca", true), Some("")).unwrap()), "horario biblioteca");
        // Nobody has said: the model asks for it, once.
        assert!(t.placed(&call("horario biblioteca", true), None).is_err());
        assert!(t.placed(&call("horario biblioteca", true), None).is_ok());
    }

    #[test]
    fn what_was_just_searched_for_is_not_sent_again() {
        let cfg = SearchConfig { engine: Engine::Searxng, key: None, base_url: Some("https://s.example/kept".into()), lang: "es".into(), country: None };
        let hit = Hit { title: "Biblioteca".into(), url: "https://b.example/".into(), site: "b.example".into(), snippet: "Cierra a las 20:30".into() };
        let now = web_time::Instant::now();
        keep(&cfg, "Horario  Biblioteca", DEFAULT_COUNT, &[hit], now);
        let mut t = WebTurn { on: true, search: Some(cfg.clone()), searches: MAX_SEARCHES, ..Default::default() };
        let call = ToolCall { id: "c".into(), name: T_WEB_SEARCH.into(), raw: String::new(), arguments: json!({"query": "horario biblioteca"}), valid_json: true };
        let out = at(t.call_later(&call, &CancelToken::new(), &mut |_| panic!("nothing sent")));
        assert!(out.ok && out.content.contains("20:30") && out.sources.len() == 1, "{}", out.content);
        let s = search_once(&cfg, "horario biblioteca", 4, 6, &CancelToken::new(), &mut |_| panic!("nothing sent")).unwrap();
        assert_eq!(s[0].text, "Cierra");
        // Not in another engine, nor for ever.
        assert!(kept_at(&SearchConfig { engine: Engine::Basic, ..cfg.clone() }, "horario biblioteca", DEFAULT_COUNT, now).is_none());
        assert!(kept_at(&cfg, "horario biblioteca", DEFAULT_COUNT, now + KEPT_FOR).is_none());
    }

    #[test]
    fn the_limits_hold() {
        let mut t = WebTurn { on: true, ..Default::default() };
        t.reads = MAX_READS;
        let call = ToolCall { id: "c".into(), name: T_READ_WEB.into(), raw: String::new(), arguments: json!({"url": "https://example.org"}), valid_json: true };
        let out = at(t.call_later(&call, &CancelToken::new(), &mut |_| panic!("nothing downloaded")));
        assert!(!out.ok && out.content.contains("the maximum"));
        let call = ToolCall { name: T_WEB_SEARCH.into(), arguments: json!({"query": "x"}), ..call };
        let out = at(t.call_later(&call, &CancelToken::new(), &mut |_| panic!("nothing sent")));
        assert!(!out.ok && out.content.contains("No search engine"));
        let mut off = WebTurn::default();
        assert!(!at(off.call_later(&call, &CancelToken::new(), &mut |_| {})).ok);
    }

    /// A Gemini stand-in: a grounded answer with two pages, or Google's free-tier refusal.
    struct Grounding(bool);

    impl ChatProvider for Grounding {
        fn kind(&self) -> folio_llm::ProviderKind {
            folio_llm::ProviderKind::Gemini
        }
        fn egress(&self) -> folio_llm::Egress {
            folio_llm::Egress::Cloud { provider: folio_llm::ProviderKind::Gemini }
        }
        fn model(&self) -> &str {
            "g"
        }
        fn chat(&self, req: &folio_llm::ChatRequest, _: &CancelToken, on: &mut dyn FnMut(folio_llm::ChatEvent)) -> Result<folio_llm::ChatDone, folio_llm::LlmError> {
            assert!(req.native_web_search && req.tools.is_empty(), "a grounded request of its own");
            if !self.0 {
                return Err(folio_llm::LlmError::new(ErrorKind::RateLimit, "x").with_detail("HTTP 429: You exceeded your current quota, please check your plan and billing details."));
            }
            on(folio_llm::ChatEvent::Token("summary".into()));
            let page = |u: &str| folio_llm::WebCitation { url: u.into(), title: u.into() };
            Ok(folio_llm::ChatDone { web_citations: vec![page("https://a.example"), page("https://b.example")], web_searches: 1, search_entry_point_html: Some("<a href=\"https://g.example\">q</a>".into()), ..Default::default() })
        }
        fn list_models(&self) -> Result<Vec<String>, folio_llm::LlmError> {
            Ok(Vec::new())
        }
    }

    fn gemini_turn(works: bool, key: &str) -> WebTurn {
        let mut t = WebTurn::resolve(&WebPrefs { enabled: true, engine: Some(PROVIDER.into()), ..Default::default() }, folio_llm::ProviderKind::Gemini, false, |_| None);
        t.grounded_by = Some(Box::new(Grounding(works)));
        t.grounded_key = key.into();
        t
    }

    #[test]
    fn gemini_searches_only_when_the_model_asks() {
        let mut t = gemini_turn(true, "conn-ok");
        let names: Vec<String> = t.specs().into_iter().map(|s| s.name).collect();
        assert!(names.contains(&T_WEB_SEARCH.to_string()), "Gemini's search is a tool: {names:?}");
        assert!(t.grounded.is_none(), "nothing searched before a call");
        let call = ToolCall { id: "c".into(), name: T_WEB_SEARCH.into(), raw: String::new(), arguments: json!({"query": "x"}), valid_json: true };
        let mut sent = Vec::new();
        let out = at(t.call_later(&call, &CancelToken::new(), &mut |u| sent.push(u)));
        assert!(out.ok && out.sources.len() == 2 && out.content.contains("summary"), "{}", out.content);
        assert_eq!(sent.len(), 1);
        let g = t.grounded.as_ref().unwrap();
        assert_eq!((g.searches, g.pages.len()), (1, 2));
        assert!(g.entry_point_html.is_some());
        at(t.call_later(&call, &CancelToken::new(), &mut |_| {}));
        assert_eq!(t.grounded.as_ref().unwrap().pages.len(), 2, "a page found twice is listed once");
    }

    #[test]
    fn a_free_gemini_key_is_told_and_remembered() {
        let mut t = gemini_turn(false, "conn-free");
        assert!(!search_refused("conn-free"));
        let call = ToolCall { id: "c".into(), name: T_WEB_SEARCH.into(), raw: String::new(), arguments: json!({"query": "x"}), valid_json: true };
        let out = at(t.call_later(&call, &CancelToken::new(), &mut |_| {}));
        assert!(!out.ok);
        let v: Value = serde_json::from_str(&out.content).unwrap();
        assert_eq!(v["user"].as_str(), Some(tr!("quillset-web-gemini-no-grounding").as_str()));
        assert!(search_refused("conn-free") && !search_refused("conn-ok"));
        // a plain rate limit of another provider is not a plan refusal
        let e = folio_llm::LlmError::new(ErrorKind::RateLimit, "slow down");
        assert!(!is_no_grounding(folio_llm::ProviderKind::Anthropic, &e));
        assert!(!is_no_grounding(folio_llm::ProviderKind::Gemini, &e));
    }

}
