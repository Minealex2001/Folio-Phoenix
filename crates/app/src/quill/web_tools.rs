//! Quill and the web (docs/PLAN_MIGRACION.md, «Quill y la web»): the preferences of Ajustes › Quill › Web, the
//! engine keys in the keychain (`quill/web/<engine>`), and running `buscar_web` / `leer_web` (`folio_quill::web`)
//! on the question's thread with `folio-web`.
//!
//! - Off by default. On, without an engine, Quill only reads the addresses it is given («Solo leer enlaces»).
//! - Reads: no permission card. What they return is web text: it taints the turn ([`Taint::web`]), so any change
//!   after it asks with the web card.
//! - At most [`MAX_READS`] downloads and [`MAX_SEARCHES`] searches per question; then a Spanish error for the model.
//! - Never offered to MCP clients nor through the Copilot bridge (only `service.rs` offers them, to Quill's own loop).
//! - The log gets the engine, sizes, counts and durations; never the query, the path or the text.

use std::collections::HashMap;

use folio_i18n::tr;
use folio_llm::{CancelToken, ToolCall, ToolSpec};
use folio_quill::agent::ToolOutcome;
use folio_quill::tools::Taint;
use folio_quill::web::{self as qweb, T_WEB_SEARCH, T_READ_WEB};
use folio_quill::{Source, prompt};
use folio_web::engines::{Engine, Needs};
use folio_web::search::{DEFAULT_COUNT, MAX_COUNT, SearchConfig};
use serde_json::{Value, json};

/// Pages downloaded per question, at most.
pub const MAX_READS: usize = 5;
/// Searches per question, at most.
pub const MAX_SEARCHES: usize = 3;
/// Characters of one search's results given to the model, at most.
pub const MAX_SEARCH_CHARS: usize = 8_000;

/// Ajustes › Quill › Web.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WebPrefs {
    /// «Dejar que Quill use la web» (off by default).
    pub enabled: bool,
    /// The engine id (`folio_web::engines::Engine::id`); `None`: «Solo leer enlaces».
    pub engine: Option<String>,
    /// The user's SearXNG address.
    pub searxng_url: String,
}

impl WebPrefs {
    pub fn from_json(v: Option<&Value>) -> Self {
        let Some(v) = v else { return Self::default() };
        Self {
            enabled: v.get("enabled").and_then(Value::as_bool).unwrap_or(false),
            engine: v.get("engine").and_then(Value::as_str).filter(|e| *e == PROVIDER || Engine::from_id(e).is_some()).map(str::to_string),
            searxng_url: v.get("searxngUrl").and_then(Value::as_str).unwrap_or("").to_string(),
        }
    }

    pub fn to_json(&self) -> Value {
        json!({ "enabled": self.enabled, "engine": self.engine, "searxngUrl": self.searxng_url })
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

/// Save an engine's key (blocking).
pub fn save_key(e: Engine, key: &str) -> Result<super::keys::KeyPlace, String> {
    let key = key.trim();
    if key.is_empty() {
        return Err(tr!("quillset-webtool-empty-key"));
    }
    let r = super::keys::put_named(&key_entry(e), key);
    crate::diag::info("quill: web: engine key saved", &[("engine", e.id().into()), ("ok", r.is_ok().into())]);
    r
}

/// Read an engine's key (blocking).
pub fn load_key(e: Engine) -> Option<zeroize::Zeroizing<String>> {
    super::keys::read_named(&key_entry(e)).map(|(k, _)| k)
}

/// The search set-up of these preferences (blocking: reads the keychain). `None`: no engine, or it lacks its key
/// or its address.
pub fn search_config(p: &WebPrefs) -> Option<SearchConfig> {
    let engine = p.engine()?;
    let (key, base_url) = match engine.needs() {
        Needs::Key => (Some(load_key(engine)?.to_string()), None),
        Needs::Url => (None, Some(Some(p.searxng_url.trim().to_string()).filter(|u| !u.is_empty())?)),
    };
    Some(SearchConfig { engine, key, base_url, lang: "es".into(), country: None })
}

/// «Probar» in Ajustes: one search for "Folio" (blocking). The number of results, or the reason in Spanish.
pub fn try_engine(cfg: &SearchConfig) -> Result<usize, String> {
    let started = web_time::Instant::now();
    let r = folio_web::search::search(cfg, "Folio", 3, &|| false);
    crate::diag::info("quill: web: engine tried", &[("engine", cfg.engine.id().into()), ("ok", r.is_ok().into()), ("results", r.as_ref().map(|h| h.len()).unwrap_or(0).into()), ("ms", crate::diag::since(started))]);
    r.map(|h| h.len()).map_err(|e| e.message())
}

/// What a question may do with the web, set when it starts.
#[derive(Default)]
pub struct WebTurn {
    /// The web tools are offered.
    pub on: bool,
    /// The search engine (`None`: only `leer_web`).
    pub search: Option<SearchConfig>,
    /// The chat provider searches by itself this turn (its name, «Google (por Gemini)»): no `buscar_web`.
    pub native: Option<String>,
    reads: usize,
    searches: usize,
    /// Pages downloaded this question (a long page read in pieces is downloaded once).
    pages: HashMap<String, folio_web::article::Article>,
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
    /// provider, for «La búsqueda de tu proveedor» (one without its own search leaves only `leer_web`).
    pub fn resolve(p: &WebPrefs, provider: folio_llm::ProviderKind) -> Self {
        if !p.enabled {
            return Self::default();
        }
        if p.provider_search() {
            return Self { on: true, native: native_name(provider), ..Self::default() };
        }
        Self { on: true, search: search_config(p), ..Self::default() }
    }

    pub fn specs(&self) -> Vec<ToolSpec> {
        if self.on && cfg!(not(target_arch = "wasm32")) { qweb::specs(self.search.is_some()) } else { Vec::new() }
    }

    /// Run `web_search` or `read_web`. `used` hears every search sent and page downloaded.
    pub fn call(&mut self, call: &ToolCall, cancel: &CancelToken, used: &mut dyn FnMut(WebUse)) -> ToolOutcome {
        if !self.on {
            return ToolOutcome::error("The web is turned off in Settings › Quill › Web.");
        }
        let args = match folio_quill::agent::object_args(call) {
            Ok(a) => a.clone(),
            Err(e) => return ToolOutcome::error(e),
        };
        let started = web_time::Instant::now();
        let out = match call.name.as_str() {
            T_READ_WEB => self.read(&args, cancel, used),
            T_WEB_SEARCH => self.search(&args, cancel, used),
            _ => ToolOutcome::error(format!("There is no tool \"{}\".", call.name)),
        };
        crate::diag::info(
            "quill: web tool finished",
            &[("tool", crate::diag::text(&call.name)), ("ok", out.ok.into()), ("result_bytes", out.content.len().into()), ("sources", out.sources.len().into()), ("reads", self.reads.into()), ("searches", self.searches.into()), ("ms", crate::diag::since(started))],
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
                    crate::diag::info("quill: web: page not read", &[("reason", web_error_word(&e).into())]);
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
        if self.searches >= MAX_SEARCHES {
            return ToolOutcome::error(format!("You have already searched {MAX_SEARCHES} times for this question, the maximum. Answer with what you have or read one of the pages found."));
        }
        self.searches += 1;
        let count = args.get("limit").and_then(Value::as_u64).map(|n| (n as usize).clamp(1, MAX_COUNT)).unwrap_or(DEFAULT_COUNT);
        used(WebUse::Search(cfg.engine.name().to_string()));
        let hits = match folio_web::search::search(&cfg, q, count, &|| cancel.is_cancelled()) {
            Ok(h) => h,
            Err(e) => {
                crate::diag::info("quill: web: search failed", &[("engine", cfg.engine.id().into()), ("reason", web_error_word(&e).into())]);
                return ToolOutcome::error(e.message());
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

    #[test]
    fn prefs_load_old_files_and_round_trip() {
        assert_eq!(WebPrefs::from_json(None), WebPrefs::default());
        assert!(!WebPrefs::default().enabled, "off by default");
        let p = WebPrefs { enabled: true, engine: Some("brave".into()), searxng_url: "https://s.example".into() };
        assert_eq!(WebPrefs::from_json(Some(&p.to_json())), p);
        // an engine this Folio does not know is dropped (back to «Solo leer enlaces»)
        assert_eq!(WebPrefs::from_json(Some(&json!({"enabled": true, "engine": "google"}))).engine, None);
        assert_eq!(key_entry(Engine::Brave), "quill/web/brave");
    }

    const P: folio_llm::ProviderKind = folio_llm::ProviderKind::Ollama;

    #[test]
    fn off_offers_nothing_and_read_only_has_no_search() {
        assert!(WebTurn::resolve(&WebPrefs::default(), P).specs().is_empty());
        let t = WebTurn::resolve(&WebPrefs { enabled: true, ..Default::default() }, P);
        let names: Vec<String> = t.specs().into_iter().map(|s| s.name).collect();
        assert_eq!(names, vec![T_READ_WEB.to_string()]);
        // SearXNG without its address: no search
        let t = WebTurn::resolve(&WebPrefs { enabled: true, engine: Some("searxng".into()), searxng_url: " ".into() }, P);
        assert!(t.search.is_none());
        let t = WebTurn::resolve(&WebPrefs { enabled: true, engine: Some("searxng".into()), searxng_url: "https://s.example".into() }, P);
        assert_eq!(t.specs().len(), 2);
        // the provider's own search: never `buscar_web`
        let t = WebTurn::resolve(&WebPrefs { enabled: true, engine: Some(PROVIDER.into()), ..Default::default() }, P);
        assert_eq!(t.specs().len(), 1);
        assert_eq!(WebPrefs::from_json(Some(&json!({"engine": "provider"}))).engine.as_deref(), Some(PROVIDER));
    }

    #[test]
    fn the_limits_hold() {
        let mut t = WebTurn { on: true, ..Default::default() };
        t.reads = MAX_READS;
        let call = ToolCall { id: "c".into(), name: T_READ_WEB.into(), raw: String::new(), arguments: json!({"url": "https://example.org"}), valid_json: true };
        let out = t.call(&call, &CancelToken::new(), &mut |_| panic!("nothing downloaded"));
        assert!(!out.ok && out.content.contains("the maximum"));
        let call = ToolCall { name: T_WEB_SEARCH.into(), arguments: json!({"query": "x"}), ..call };
        let out = t.call(&call, &CancelToken::new(), &mut |_| panic!("nothing sent"));
        assert!(!out.ok && out.content.contains("No search engine"));
        let mut off = WebTurn::default();
        assert!(!off.call(&call, &CancelToken::new(), &mut |_| {}).ok);
    }
}
