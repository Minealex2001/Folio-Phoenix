//! Searching with the engine the user chose ([`crate::engines`]). Each engine's official API, with the user's key
//! or their own server. The query goes to that engine and nowhere else; the log gets the engine, the status, how
//! many results and how long it took, never the query.
//!
//! Request shapes, from each engine's official documentation (read 2026-12-16):
//! - Brave: GET `api.search.brave.com/res/v1/web/search`, `X-Subscription-Token`, `q`/`count`/`country`/`search_lang`;
//!   `web.results[]` `title`/`url`/`description`.
//! - Kagi: POST `kagi.com/api/v1/search`, Bearer, `{query, limit, filters.region}`; `data.search[]` `title`/`url`/`snippet`.
//! - Mojeek: GET `api.mojeek.com/search`, `api_key` in the query, `q`/`fmt=json`/`t`/`lb`/`rb`; `response.results[]`
//!   `title`/`url`/`desc`, errors in `response.status`.
//! - Linkup: POST `api.linkup.so/v1/search`, Bearer, `{q, depth, outputType: "searchResults", maxResults}`;
//!   `results[]` `name`/`url`/`content`.
//! - Tavily: POST `api.tavily.com/search`, Bearer, `{query, max_results}`; `results[]` `title`/`url`/`content`.
//! - Exa: POST `api.exa.ai/search`, `x-api-key`, `{query, numResults, contents.highlights}`; `results[]`
//!   `title`/`url`/`highlights`/`text`.
//! - Perplexity: POST `api.perplexity.ai/search`, Bearer, `{query, max_results, country}`; `results[]` `title`/`url`/`snippet`.
//! - You.com: POST `ydc-index.io/v1/search`, `X-API-Key`, `{query, count, country, language}`; `results.web[]`
//!   `title`/`url`/`description`/`snippets`.
//! - SearXNG: GET `<server>/search?q=…&format=json&language=…`; `results[]` `title`/`url`/`content`. 403 means the
//!   server does not allow the JSON format (`search.formats` in its `settings.yml`).
//! - Staan (Qwant and Ecosia's European index): its documentation site could not be read; the request is the one
//!   Open WebUI's Staan provider makes: GET `api.staan.ai/v2/search/web`, Bearer, `q`/`market` (`fr-fr`, `de-de`,
//!   `en-us`…); `web.results[]` `title`/`url`/`snippet`. Not yet tried with a real key.

use std::time::Instant;

use serde_json::{Value, json};

use crate::WebError;
use crate::engines::Engine;

/// Results asked for when the model doesn't say.
pub const DEFAULT_COUNT: usize = 6;
/// Results asked for, at most.
pub const MAX_COUNT: usize = 10;
/// Characters of one snippet given to the model, at most.
pub const MAX_SNIPPET_CHARS: usize = 600;
/// Bytes of an engine's answer, at most.
const MAX_ANSWER_BYTES: u64 = 4 * 1024 * 1024;

/// The engine and what it needs, as set in Ajustes › Quill › Web.
#[derive(Clone, Debug)]
pub struct SearchConfig {
    pub engine: Engine,
    /// The user's key (from the keychain), for engines that need one.
    pub key: Option<String>,
    /// The user's own server (SearXNG), e.g. `https://searx.example.org`.
    pub base_url: Option<String>,
    /// Language of the results, `es`, `en`… (the app's language by default).
    pub lang: String,
    /// Country of the results, `ES`, `FR`… (`None`: the engine's default).
    pub country: Option<String>,
}

/// One result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub title: String,
    pub url: String,
    /// Host without `www.`.
    pub site: String,
    /// What the engine says of the page, cut to [`MAX_SNIPPET_CHARS`].
    pub snippet: String,
}

/// An HTTP request to an engine, before it is sent (built apart so tests can check it without a network).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Req {
    pub post: bool,
    pub url: String,
    pub query: Vec<(&'static str, String)>,
    pub headers: Vec<(&'static str, String)>,
    pub body: Option<Value>,
}

fn key(cfg: &SearchConfig) -> Result<String, WebError> {
    cfg.key.as_deref().map(str::trim).filter(|k| !k.is_empty()).map(str::to_string).ok_or(WebError::BadKey)
}

fn lang(cfg: &SearchConfig) -> String {
    let l = cfg.lang.trim().to_ascii_lowercase();
    if l.len() >= 2 { l[..2].to_string() } else { "es".into() }
}

fn country(cfg: &SearchConfig) -> Option<String> {
    cfg.country.as_deref().map(str::trim).filter(|c| c.len() == 2).map(str::to_ascii_uppercase)
}

/// Staan's market: `lang-country`, lowercase; it serves French, English and German for now, so anything else
/// asks in English.
fn staan_market(cfg: &SearchConfig) -> String {
    let l = lang(cfg);
    let c = country(cfg).map(|c| c.to_ascii_lowercase());
    match (l.as_str(), c.as_deref()) {
        ("fr", Some(c)) => format!("fr-{c}"),
        ("fr", None) => "fr-fr".into(),
        ("de", Some(c)) => format!("de-{c}"),
        ("de", None) => "de-de".into(),
        ("en", Some("gb")) => "en-gb".into(),
        _ => "en-us".into(),
    }
}

pub(crate) fn build(cfg: &SearchConfig, q: &str, n: usize) -> Result<Req, WebError> {
    let get = |url: &str, query: Vec<(&'static str, String)>, headers: Vec<(&'static str, String)>| Req { post: false, url: url.into(), query, headers, body: None };
    let post = |url: &str, headers: Vec<(&'static str, String)>, body: Value| Req { post: true, url: url.into(), query: Vec::new(), headers, body: Some(body) };
    let bearer = |k: String| vec![("Authorization", format!("Bearer {k}"))];
    Ok(match cfg.engine {
        Engine::Brave => {
            let mut query = vec![("q", q.to_string()), ("count", n.to_string()), ("search_lang", lang(cfg))];
            if let Some(c) = country(cfg) {
                query.push(("country", c));
            }
            get("https://api.search.brave.com/res/v1/web/search", query, vec![("X-Subscription-Token", key(cfg)?), ("Accept", "application/json".into())])
        }
        Engine::Kagi => {
            let mut body = json!({"query": q, "limit": n});
            if let Some(c) = country(cfg) {
                body["filters"] = json!({"region": c});
            }
            post("https://kagi.com/api/v1/search", bearer(key(cfg)?), body)
        }
        Engine::Mojeek => {
            let mut query = vec![("q", q.to_string()), ("fmt", "json".into()), ("t", n.to_string()), ("api_key", key(cfg)?), ("lb", lang(cfg).to_ascii_uppercase())];
            if let Some(c) = country(cfg) {
                query.push(("rb", c));
            }
            get("https://api.mojeek.com/search", query, Vec::new())
        }
        Engine::Linkup => post("https://api.linkup.so/v1/search", bearer(key(cfg)?), json!({"q": q, "depth": "standard", "outputType": "searchResults", "maxResults": n})),
        Engine::Tavily => post("https://api.tavily.com/search", bearer(key(cfg)?), json!({"query": q, "max_results": n})),
        Engine::Exa => post("https://api.exa.ai/search", vec![("x-api-key", key(cfg)?)], json!({"query": q, "numResults": n, "contents": {"highlights": true}})),
        Engine::Perplexity => {
            let mut body = json!({"query": q, "max_results": n, "search_language_filter": [lang(cfg)]});
            if let Some(c) = country(cfg) {
                body["country"] = json!(c);
            }
            post("https://api.perplexity.ai/search", bearer(key(cfg)?), body)
        }
        Engine::You => {
            let mut body = json!({"query": q, "count": n, "language": lang(cfg).to_ascii_uppercase()});
            if let Some(c) = country(cfg) {
                body["country"] = json!(c);
            }
            post("https://ydc-index.io/v1/search", vec![("X-API-Key", key(cfg)?)], body)
        }
        Engine::Staan => get("https://api.staan.ai/v2/search/web", vec![("q", q.to_string()), ("market", staan_market(cfg))], [bearer(key(cfg)?), vec![("Accept", "application/json".into())]].concat()),
        Engine::Searxng => {
            let base = cfg.base_url.as_deref().map(str::trim).filter(|b| !b.is_empty()).ok_or(WebError::BadUrl)?;
            let base = base.trim_end_matches('/');
            let u = url::Url::parse(base).map_err(|_| WebError::BadUrl)?;
            if !matches!(u.scheme(), "http" | "https") {
                return Err(WebError::BadUrl);
            }
            get(&format!("{base}/search"), vec![("q", q.to_string()), ("format", "json".into()), ("language", lang(cfg))], vec![("Accept", "application/json".into())])
        }
    })
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string()
}

fn arr<'a>(v: &'a Value, path: &[&str]) -> &'a [Value] {
    let mut cur = v;
    for p in path {
        match cur.get(p) {
            Some(x) => cur = x,
            None => return &[],
        }
    }
    cur.as_array().map(Vec::as_slice).unwrap_or(&[])
}

fn joined(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" … ")).unwrap_or_default()
}

/// Strip the few tags engines put in snippets (`<strong>`), decode the common entities, collapse spaces.
fn clean(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    let mut in_tag = false;
    for c in t.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            c if !in_tag => out.push(c),
            _ => {}
        }
    }
    let out = out.replace("&amp;", "&").replace("&quot;", "\"").replace("&#39;", "'").replace("&lt;", "<").replace("&gt;", ">").replace("&nbsp;", " ");
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn site(url: &str) -> Option<String> {
    let u = url::Url::parse(url).ok()?;
    if !matches!(u.scheme(), "http" | "https") {
        return None;
    }
    let h = u.host_str()?.to_ascii_lowercase();
    Some(h.strip_prefix("www.").unwrap_or(&h).to_string())
}

fn hit(title: String, url: String, snippet: String) -> Option<Hit> {
    let site = site(&url)?;
    let title = clean(&title);
    let mut snippet = clean(&snippet);
    if snippet.chars().count() > MAX_SNIPPET_CHARS {
        snippet = snippet.chars().take(MAX_SNIPPET_CHARS).collect::<String>() + "…";
    }
    Some(Hit { title: if title.is_empty() { site.clone() } else { title }, url, site, snippet })
}

/// The engine's answer → hits (or the engine's own error, for Mojeek, which says it in the body).
pub(crate) fn parse(engine: Engine, v: &Value) -> Result<Vec<Hit>, WebError> {
    let rows: Vec<Option<Hit>> = match engine {
        Engine::Brave => arr(v, &["web", "results"]).iter().map(|r| hit(s(r, "title"), s(r, "url"), s(r, "description"))).collect(),
        Engine::Staan => arr(v, &["web", "results"]).iter().map(|r| hit(s(r, "title"), s(r, "url"), s(r, "snippet"))).collect(),
        Engine::Kagi => arr(v, &["data", "search"]).iter().map(|r| hit(s(r, "title"), s(r, "url"), s(r, "snippet"))).collect(),
        Engine::Mojeek => {
            let status = v.pointer("/response/status").and_then(Value::as_str).unwrap_or("OK");
            if status.starts_with("ERROR") {
                let low = status.to_ascii_lowercase();
                return Err(if low.contains("limit") { WebError::Quota } else if low.contains("key") { WebError::BadKey } else { WebError::Network("el buscador respondió con un error".into()) });
            }
            arr(v, &["response", "results"]).iter().map(|r| hit(s(r, "title"), s(r, "url"), s(r, "desc"))).collect()
        }
        Engine::Linkup => arr(v, &["results"]).iter().filter(|r| s(r, "type") != "image").map(|r| hit(s(r, "name"), s(r, "url"), s(r, "content"))).collect(),
        Engine::Tavily | Engine::Searxng => arr(v, &["results"]).iter().map(|r| hit(s(r, "title"), s(r, "url"), s(r, "content"))).collect(),
        Engine::Exa => arr(v, &["results"])
            .iter()
            .map(|r| {
                let h = joined(r, "highlights");
                hit(s(r, "title"), s(r, "url"), if h.is_empty() { s(r, "text") } else { h })
            })
            .collect(),
        Engine::Perplexity => arr(v, &["results"]).iter().map(|r| hit(s(r, "title"), s(r, "url"), s(r, "snippet"))).collect(),
        Engine::You => arr(v, &["results", "web"])
            .iter()
            .map(|r| {
                let d = s(r, "description");
                hit(s(r, "title"), s(r, "url"), if d.is_empty() { joined(r, "snippets") } else { d })
            })
            .collect(),
    };
    Ok(rows.into_iter().flatten().collect())
}

fn status_error(engine: Engine, code: u16) -> WebError {
    match code {
        403 if engine == Engine::Searxng => WebError::Network("tu servidor SearXNG no tiene activado el formato JSON (search.formats en settings.yml)".into()),
        401 | 403 => WebError::BadKey,
        402 | 429 => WebError::Quota,
        c => WebError::Status(c),
    }
}

/// Search. `count` is clamped to `1..=MAX_COUNT`. Hits without a valid `http(s)` URL are dropped.
pub fn search(cfg: &SearchConfig, query: &str, count: usize, cancel: &dyn Fn() -> bool) -> Result<Vec<Hit>, WebError> {
    let q = query.trim();
    if q.is_empty() {
        return Ok(Vec::new());
    }
    let n = count.clamp(1, MAX_COUNT);
    let req = build(cfg, q, n)?;
    if cancel() {
        return Err(WebError::Cancelled);
    }
    let started = Instant::now();
    let agent = ureq::Agent::new_with_config(
        ureq::Agent::config_builder().timeout_global(Some(crate::TIMEOUT)).max_redirects(3).user_agent(crate::USER_AGENT).http_status_as_error(false).build(),
    );
    let sent = if req.post {
        let mut r = agent.post(&req.url).header("Content-Type", "application/json");
        for (k, v) in &req.headers {
            r = r.header(*k, v);
        }
        r.send(req.body.as_ref().map(Value::to_string).unwrap_or_default())
    } else {
        let mut r = agent.get(&req.url);
        for (k, v) in &req.query {
            r = r.query(*k, v);
        }
        for (k, v) in &req.headers {
            r = r.header(*k, v);
        }
        r.call()
    };
    let engine = cfg.engine.id();
    let mut resp = match sent {
        Ok(r) => r,
        Err(e) => {
            folio_log::warn("web: search failed to connect", &[("engine", engine.into()), ("ms", folio_log::since(started)), ("error", folio_log::err(&e))]);
            return Err(WebError::Network(if matches!(e, ureq::Error::Timeout(_)) { "el buscador tardó demasiado".into() } else { "no se pudo conectar con el buscador".into() }));
        }
    };
    if cancel() {
        return Err(WebError::Cancelled);
    }
    let code = resp.status().as_u16();
    let body = resp.body_mut().with_config().limit(MAX_ANSWER_BYTES).read_to_string();
    if !(200..300).contains(&code) {
        folio_log::warn("web: search refused", &[("engine", engine.into()), ("status", code.into()), ("ms", folio_log::since(started))]);
        return Err(status_error(cfg.engine, code));
    }
    let v: Value = match body.ok().and_then(|b| serde_json::from_str(&b).ok()) {
        Some(v) => v,
        None => {
            folio_log::warn("web: search answer was not JSON", &[("engine", engine.into()), ("status", code.into())]);
            return Err(WebError::Network("el buscador respondió algo que no se entiende".into()));
        }
    };
    let hits = parse(cfg.engine, &v);
    match &hits {
        Ok(h) => folio_log::info("web: search done", &[("engine", engine.into()), ("results", h.len().into()), ("ms", folio_log::since(started))]),
        Err(e) => folio_log::warn("web: search error in answer", &[("engine", engine.into()), ("error", folio_log::text(format!("{e:?}")))]),
    }
    hits.map(|mut h| {
        h.truncate(n);
        h
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(engine: Engine) -> SearchConfig {
        SearchConfig { engine, key: Some("k".into()), base_url: Some("https://searx.example.org/".into()), lang: "es-ES".into(), country: Some("es".into()) }
    }

    #[test]
    fn every_engine_builds_a_request() {
        for e in Engine::ALL {
            let r = build(&cfg(e), "folio", 5).unwrap();
            assert!(r.url.starts_with("https://"), "{e:?}");
            let all = format!("{:?}{:?}{:?}", r.query, r.headers, r.body);
            assert!(all.contains("folio"), "{e:?} sends the query");
            if e != Engine::Searxng {
                assert!(all.contains('k'), "{e:?} sends the key");
            }
        }
        assert_eq!(build(&SearchConfig { key: None, ..cfg(Engine::Brave) }, "x", 3), Err(WebError::BadKey));
        assert_eq!(build(&SearchConfig { base_url: Some("ftp://x".into()), ..cfg(Engine::Searxng) }, "x", 3), Err(WebError::BadUrl));
        assert_eq!(build(&cfg(Engine::Searxng), "x", 3).unwrap().url, "https://searx.example.org/search");
    }

    #[test]
    fn staan_markets() {
        assert_eq!(staan_market(&cfg(Engine::Staan)), "en-us");
        assert_eq!(staan_market(&SearchConfig { lang: "fr".into(), country: None, ..cfg(Engine::Staan) }), "fr-fr");
        assert_eq!(staan_market(&SearchConfig { lang: "de".into(), country: Some("AT".into()), ..cfg(Engine::Staan) }), "de-at");
    }

    #[test]
    fn answers_are_read() {
        let brave = json!({"web": {"results": [{"title": "<strong>SQLite</strong> &amp; co", "url": "https://www.sqlite.org/a", "description": "Notas"}, {"title": "x", "url": "javascript:alert(1)"}]}});
        let h = parse(Engine::Brave, &brave).unwrap();
        assert_eq!(h, vec![Hit { title: "SQLite & co".into(), url: "https://www.sqlite.org/a".into(), site: "sqlite.org".into(), snippet: "Notas".into() }]);
        let mojeek = json!({"response": {"status": "OK", "results": [{"title": "T", "url": "https://m.uk/", "desc": "d"}]}});
        assert_eq!(parse(Engine::Mojeek, &mojeek).unwrap()[0].snippet, "d");
        assert_eq!(parse(Engine::Mojeek, &json!({"response": {"status": "ERROR: Daily Limit Reached"}})), Err(WebError::Quota));
        let linkup = json!({"results": [{"type": "image", "name": "i", "url": "https://a.b/i.png"}, {"type": "text", "name": "N", "url": "https://a.b/", "content": "c"}]});
        assert_eq!(parse(Engine::Linkup, &linkup).unwrap().len(), 1);
        let exa = json!({"results": [{"title": "E", "url": "https://e.x/", "highlights": ["uno", "dos"]}]});
        assert_eq!(parse(Engine::Exa, &exa).unwrap()[0].snippet, "uno … dos");
        let you = json!({"results": {"web": [{"title": "Y", "url": "https://y.c/", "snippets": ["s"]}]}});
        assert_eq!(parse(Engine::You, &you).unwrap()[0].snippet, "s");
        let kagi = json!({"data": {"search": [{"title": "K", "url": "https://k.c/"}]}});
        assert_eq!(parse(Engine::Kagi, &kagi).unwrap()[0].title, "K");
        assert!(parse(Engine::Tavily, &json!({})).unwrap().is_empty());
        let long = "a".repeat(2000);
        assert_eq!(parse(Engine::Perplexity, &json!({"results": [{"title": "P", "url": "https://p.ai/", "snippet": long}]})).unwrap()[0].snippet.chars().count(), MAX_SNIPPET_CHARS + 1);
    }

    #[test]
    fn statuses() {
        assert_eq!(status_error(Engine::Brave, 401), WebError::BadKey);
        assert_eq!(status_error(Engine::Tavily, 429), WebError::Quota);
        assert!(matches!(status_error(Engine::Searxng, 403), WebError::Network(_)));
        assert_eq!(status_error(Engine::Exa, 500), WebError::Status(500));
    }
}
