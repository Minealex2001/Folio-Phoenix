//! The web for Folio (docs/PLAN_MIGRACION.md, «Quill y la web»): download a page safely, keep its article as
//! Markdown, and search with the engine the user chose. No GPUI, no notebook: callers run it on a background
//! thread and turn the Markdown into blocks with `folio-interop` (never another importer).
//!
//! Rules that hold for every request made here:
//! - Only `http` and `https`. Never this computer or the local network: the host is resolved first and every
//!   address checked ([`guard`]); redirects are followed by hand, at most [`MAX_REDIRECTS`], each one checked
//!   again. Otherwise a web page could make Quill call Folio's own MCP server on `127.0.0.1`.
//! - No cookies, no JavaScript, nothing stored. A size cap ([`MAX_BYTES`]) and a timeout ([`TIMEOUT`]).
//! - The log gets hosts, sizes, status codes and durations: never the query, the path or the text.

pub mod article;
pub mod engines;
pub mod fetch;
pub mod guard;
pub mod preview;
pub mod search;

use web_time::Duration;

/// Redirects followed, at most.
pub const MAX_REDIRECTS: usize = 5;
/// Bytes of one download, at most (a page or an image).
pub const MAX_BYTES: u64 = 8 * 1024 * 1024;
/// Whole request, at most.
pub const TIMEOUT: Duration = Duration::from_secs(20);
/// What Folio says it is.
pub const USER_AGENT: &str = concat!("Folio/", env!("CARGO_PKG_VERSION"), " (+https://github.com/Minealex2001/Folio-Phoenix)");

/// Why a request failed, in words the user and the model can act on (Spanish).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WebError {
    /// Not `http`/`https`, or not a URL at all.
    BadUrl,
    /// The address is this computer or the local network (also after a redirect or by DNS).
    Local { host: String },
    /// Too many redirects.
    Redirects,
    /// Bigger than [`MAX_BYTES`].
    TooBig,
    /// Not a page (a PDF, an image…) where a page was expected; the MIME type.
    NotHtml { mime: String },
    /// HTTP error status.
    Status(u16),
    /// DNS, TLS, connection, timeout.
    Network(String),
    /// The search engine refused the key (401/403).
    BadKey,
    /// The engine's quota or rate limit (429).
    Quota,
    /// Cancelled by the caller.
    Cancelled,
}

impl WebError {
    /// One Spanish sentence for the user and the model.
    pub fn message(&self) -> String {
        match self {
            WebError::BadUrl => folio_i18n::tr!("net-web-err-bad-url"),
            WebError::Local { host } => folio_i18n::tr!("net-web-err-local", host = host.as_str()),
            WebError::Redirects => folio_i18n::tr!("net-web-err-redirects"),
            WebError::TooBig => folio_i18n::tr!("net-web-err-too-big"),
            WebError::NotHtml { mime } => folio_i18n::tr!("net-web-err-not-html", mime = mime.as_str()),
            WebError::Status(c) => folio_i18n::tr!("net-web-err-status", status = c.to_string()),
            WebError::Network(m) => folio_i18n::tr!("net-web-err-network", why = m.as_str()),
            WebError::BadKey => folio_i18n::tr!("net-web-err-bad-key"),
            WebError::Quota => folio_i18n::tr!("net-web-err-quota"),
            WebError::Cancelled => folio_i18n::tr!("net-web-err-cancelled"),
        }
    }
}

impl std::fmt::Display for WebError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message())
    }
}

impl std::error::Error for WebError {}
