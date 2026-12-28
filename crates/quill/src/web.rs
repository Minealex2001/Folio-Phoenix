//! Quill's web tools (docs/PLAN_MIGRACION.md, «Quill y la web»): `web_search` and `read_web`. Only their
//! definitions, the line shown while they run and how a long page is cut; the app runs them (`folio-web`) and only
//! offers them when the user turned the web on in Ajustes › Quill › Web. They are not in the registry
//! ([`crate::tools::all`]): the MCP server and the Copilot bridge never offer them.
//!
//! Both read (never ask). What they return is a `<source kind="web">` ([`crate::prompt::web_block`]) and taints the
//! turn ([`crate::tools::Taint::web`]): a change after it always asks.

use folio_llm::{CancelToken, ChatProvider, ChatRequest, LlmError, ToolCall, ToolSpec, now};

use crate::Source;
use serde_json::{Value, json};

pub const T_WEB_SEARCH: &str = "web_search";
pub const T_READ_WEB: &str = "read_web";

/// Characters of a page given to the model in one `read_web` call; the rest with `from`.
pub const PAGE_PIECE_CHARS: usize = 12_000;

/// Whether `name` is one of the web tools.
pub fn is_web(name: &str) -> bool {
    name == T_WEB_SEARCH || name == T_READ_WEB
}

/// Whether the model says that what it searches for depends on where the user is, and it does not know.
pub fn needs_place(call: &ToolCall) -> bool {
    call.name == T_WEB_SEARCH && matches!(call.arguments.get("needs_place"), Some(Value::Bool(true)))
}

/// The same call, near `city` unless it already says so.
pub fn near(call: &ToolCall, city: &str) -> ToolCall {
    let mut call = call.clone();
    let (city, q) = (city.trim(), call.arguments.get("query").and_then(Value::as_str).unwrap_or("").trim().to_string());
    if !city.is_empty() && !q.is_empty() && !folio_core::fold(&q).contains(&folio_core::fold(city)) {
        call.arguments["query"] = json!(format!("{q} {city}"));
    }
    call
}

/// The tools a turn offers: `read_web` always (once the web is on), `web_search` only with a search engine.
pub fn specs(search: bool) -> Vec<ToolSpec> {
    let mut v = Vec::new();
    if search {
        v.push(ToolSpec {
            name: T_WEB_SEARCH.into(),
            description: "Searches the internet with the search engine the user chose. Returns titles, addresses and snippets; \
answer from the snippets when they say it, and read a page with read_web only if they do not. Use it only if the notebook is not enough to answer."
                .into(),
            parameters: json!({"type": "object", "properties": {
                "query": {"type": "string", "description": "What to search for, as keywords."},
                "limit": {"type": "integer", "description": "1-10; default 6."},
                "needs_place": {"type": "boolean", "description": "true if the answer depends on the user's city and you do not know it."}
            }, "required": ["query"]}),
        });
    }
    v.push(ToolSpec {
        name: T_READ_WEB.into(),
        description: "Downloads a web page (http or https) and returns its article as text, without menus or ads. A long page \
comes in parts and the result says which character to continue from. Addresses of this computer or the local network are not opened."
            .into(),
        parameters: json!({"type": "object", "properties": {
            "url": {"type": "string", "description": "The full address, with https://."},
            "from": {"type": "integer", "description": "Character to continue a long page from (0 = the start)."}
        }, "required": ["url"]}),
    });
    v
}

/// The site of an address, without `www.` («https://www.sqlite.org/releaselog» → «sqlite.org»).
pub fn site(url: &str) -> String {
    let rest = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let host = host.rsplit_once('@').map(|(_, h)| h).unwrap_or(host);
    host.strip_prefix("www.").unwrap_or(host).to_lowercase()
}

/// A short line, in the interface language, for the steps in the chat. Only the site of a URL, never its path or query.
pub fn describe_call(call: &ToolCall) -> String {
    let arg = |k: &str| call.arguments.get(k).and_then(Value::as_str).map(str::trim).unwrap_or("").to_string();
    match call.name.as_str() {
        T_WEB_SEARCH => {
            let q: String = arg("query").chars().take(SEARCH_LINE_CHARS).collect();
            folio_i18n::tr!("quillcore-web-searching", query = q.as_str())
        }
        T_READ_WEB => {
            let s = site(&arg("url"));
            if s.is_empty() { folio_i18n::tr!("quillcore-web-reading-page") } else { folio_i18n::tr!("quillcore-web-reading", site = s.as_str()) }
        }
        _ => call.name.clone(),
    }
}

/// How a Spanish `web_search` step starts; the query follows, then `»` ([`searched_query`] reads it back, also in
/// English: «Searching the web for “…”», and in lines stored in either language).
pub const SEARCH_LINE_PREFIX: &str = "Buscando en la web «";
const SEARCH_LINE_PREFIX_EN: &str = "Searching the web for “";
const SEARCH_LINE_CHARS: usize = 120;

/// The query of a `web_search` step line (also of a stored one), for «Buscar en <buscador>» (the app opens it in
/// the user's browser with the engine chosen in Ajustes › Quill › Web).
pub fn searched_query(line: &str) -> Option<&str> {
    let rest = match line.strip_prefix(SEARCH_LINE_PREFIX) {
        Some(r) => r.strip_suffix('»')?,
        None => line.strip_prefix(SEARCH_LINE_PREFIX_EN)?.strip_suffix('”')?,
    };
    Some(rest.trim()).filter(|q| !q.is_empty())
}

/// What a separate grounded search found ([`research`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Research {
    /// The provider's summary of what it found.
    pub text: String,
    pub citations: Vec<folio_llm::WebCitation>,
    pub searches: u32,
    pub entry_point_html: Option<String>,
}

impl Research {
    /// The research as web sources numbered from `first`: the summary goes with the first page it used (a model
    /// citing it cites that page), the others carry their title.
    pub fn sources(&self, first: u32) -> Vec<Source> {
        self.citations
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let text = if i == 0 { self.text.clone() } else { c.title.clone() };
                Source { n: first + i as u32, ..Source::web(&c.url, &c.title, text) }
            })
            .collect()
    }
}


/// What [`research`] asks the provider (English: only the model reads it; the summary follows the question's language).
const RESEARCH_PROMPT: &str = "Search the web for what you need to answer the user's question. Summarize what you find, in the language of \
the question, with concrete facts, dates and figures, without making anything up. If the web does not say, say so.";

/// The provider's own web search as a request of its own, without tools (Gemini can't search in a request that
/// also has function tools): its findings become web sources of the turn ([`Research::sources`]).
pub fn research(provider: &dyn ChatProvider, question: &str, cancel: &CancelToken) -> Result<Research, LlmError> {
    now(research_later(provider, question, cancel))
}

/// [`research`], waited for (the only way in a browser).
pub async fn research_later(provider: &dyn ChatProvider, question: &str, cancel: &CancelToken) -> Result<Research, LlmError> {
    let req = ChatRequest {
        messages: vec![folio_llm::Message::system(RESEARCH_PROMPT), folio_llm::Message::user(question)],
        max_tokens: 2048,
        temperature: 0.2,
        native_web_search: true,
        ..Default::default()
    };
    let mut text = String::new();
    let done = provider.chat_later(&req, cancel, &mut |ev| {
        if let folio_llm::ChatEvent::Token(t) = ev {
            text.push_str(&t);
        }
    })
    .await?;
    folio_log::info("quill: web: provider search done", &[("provider", provider.kind().id().into()), ("searches", done.web_searches.into()), ("citations", done.web_citations.len().into()), ("chars", text.chars().count().into())]);
    Ok(Research { text: text.trim().to_string(), citations: done.web_citations, searches: done.web_searches, entry_point_html: done.search_entry_point_html })
}

/// The suggestions of Google's «Search Suggestions» HTML (`searchEntryPoint.renderedContent`): each link's text and
/// address, in order. Folio can't render that HTML, so it shows these as chips that open in the browser.
pub fn entry_point_links(html: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = html;
    while let Some(a) = rest.find("<a") {
        rest = &rest[a + 2..];
        let Some(end) = rest.find("</a>") else { break };
        let tag = &rest[..end];
        rest = &rest[end + 4..];
        let Some(h) = tag.find("href=\"") else { continue };
        let href = &tag[h + 6..];
        let Some(q) = href.find('"') else { continue };
        let url = href[..q].replace("&amp;", "&");
        let Some(gt) = tag.find('>') else { continue };
        let label: String = strip_tags(&tag[gt + 1..]).split_whitespace().collect::<Vec<_>>().join(" ");
        if url.starts_with("https://") && !label.is_empty() {
            out.push((html_unescape(&label), url));
        }
    }
    out
}

fn strip_tags(s: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for c in s.chars() {
        match c {
            '<' => inside = true,
            '>' => inside = false,
            c if !inside => out.push(c),
            _ => {}
        }
    }
    out
}

fn html_unescape(s: &str) -> String {
    s.replace("&quot;", "\"").replace("&#39;", "'").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")
}

/// The piece of a page from character `from`, at most `max` characters, cut at a paragraph or line end when there is
/// one in the last third. Returns the piece and where the next one starts (`None`: the page ends here).
pub fn piece(text: &str, from: usize, max: usize) -> (String, Option<usize>) {
    let chars: Vec<char> = text.chars().collect();
    if from >= chars.len() {
        return (String::new(), None);
    }
    let end = (from + max).min(chars.len());
    if end == chars.len() {
        return (chars[from..].iter().collect(), None);
    }
    let min_cut = from + max * 2 / 3;
    let window: String = chars[min_cut..end].iter().collect();
    let at = |b: usize, len: usize| min_cut + window[..b].chars().count() + len;
    let cut = window.rfind("\n\n").map(|b| at(b, 2)).or_else(|| window.rfind('\n').map(|b| at(b, 1))).unwrap_or(end);
    (chars[from..cut].iter().collect(), Some(cut))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_lines_and_pieces() {
        assert!(is_web(T_READ_WEB) && is_web(T_WEB_SEARCH) && !is_web("buscar"));
        assert!(crate::tools::find(T_READ_WEB).is_none(), "not in the closed registry");
        assert_eq!(specs(false).len(), 1);
        assert_eq!(specs(true).len(), 2);
        assert_eq!(site("https://www.SQLite.org/releaselog?x=1"), "sqlite.org");
        assert_eq!(site("http://user@host.example:8080/a"), "host.example:8080");
        let call = |name: &str, args: Value| ToolCall { id: "c".into(), name: name.into(), raw: args.to_string(), arguments: args, valid_json: true };
        assert_eq!(describe_call(&call(T_READ_WEB, json!({"url": "https://sqlite.org/secret/path?q=1"}))), "Leyendo sqlite.org");
        assert_eq!(describe_call(&call(T_WEB_SEARCH, json!({"query": "SQLite"}))), "Buscando en la web «SQLite»");
        assert_eq!(crate::tools::describe_call(&call(T_READ_WEB, json!({"url": "https://a.org"}))), "Leyendo a.org");

        assert_eq!(searched_query("Buscando en la web «SQLite 3.50»"), Some("SQLite 3.50"));
        assert_eq!(searched_query("Leyendo sqlite.org"), None);
        let html = r#"<style>.chip{}</style><div class="carousel"><a class="chip" href="https://www.google.com/search?q=sqlite&amp;client=x">sqlite <b>3.50</b></a><a class="chip" href="javascript:x">no</a></div>"#;
        assert_eq!(entry_point_links(html), vec![("sqlite 3.50".to_string(), "https://www.google.com/search?q=sqlite&client=x".to_string())]);

        let text = format!("{}\n\n{}", "a".repeat(80), "b".repeat(80));
        let (p, next) = piece(&text, 0, 100);
        assert_eq!(p, format!("{}\n\n", "a".repeat(80)));
        assert_eq!(next, Some(82));
        let (p2, next2) = piece(&text, 82, 100);
        assert_eq!(p2, "b".repeat(80));
        assert_eq!(next2, None);
        assert_eq!(piece("abc", 5, 10), (String::new(), None));
        // no break: a hard cut
        let (p3, n3) = piece(&"x".repeat(30), 0, 10);
        assert_eq!((p3.len(), n3), (10, Some(10)));
    }
}
