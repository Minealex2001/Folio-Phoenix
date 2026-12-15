//! OAuth for remote MCP servers, as the MCP authorization spec asks (2026-07-28, same flow as 2025-11-25):
//!
//! 1. The server answers `401` with `WWW-Authenticate: Bearer resource_metadata="…", scope="…"` ([`Challenge`]).
//! 2. **Protected resource metadata** (RFC 9728): the `resource_metadata` URL, otherwise the well-known URL with the
//!    endpoint's path, then at the root. It names the authorization server(s); the first is used.
//! 3. **Authorization server metadata**: RFC 8414 and OpenID Connect discovery URLs in the spec's order (path insertion
//!    first); the `issuer` in the document must equal the one the URL was built from.
//! 4. **Client**: a client id the user gave (pre-registered) or **Dynamic Client Registration** (RFC 7591, a public
//!    native client: `token_endpoint_auth_method: none`, `application_type: native`, the loopback redirect). Client ID
//!    Metadata Documents need an `https` page hosted by Folio, which does not exist: not used.
//! 5. **PKCE** `S256` (refused if the server does not list it), `state`, the **`resource`** parameter (RFC 8707) on the
//!    authorization and token requests, scopes from the challenge or else the metadata's `scopes_supported`
//!    (+ `offline_access` when the authorization server offers it, to get a refresh token).
//! 6. The browser comes back to `http://127.0.0.1:<port>/callback` (RFC 8252 loopback); `iss` is checked as RFC 9207
//!    asks; the code is exchanged for tokens; refresh tokens are used (and rotated) later ([`OAuthTokens`]).
//!
//! Sources (read 2026-12-15): <https://modelcontextprotocol.io/specification/2026-07-28/basic/authorization>,
//! `/authorization/authorization-server-discovery`, `/authorization/client-registration`; RFC 9728, 8414, 7591, 7636,
//! 8707, 8252 §7.3, 9207.
//!
//! Outside loopback addresses every URL must be `https`. Nothing here logs; tokens live in zeroizing buffers.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64URL;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use super::{ErrorKind, McpError, TokenSource};

/// How long Folio waits for the browser sign-in.
pub const WAIT: Duration = Duration::from_secs(10 * 60);
/// An access token is renewed this long before it expires.
const MARGIN_MS: i64 = 60_000;
const HTTP_TIMEOUT: Duration = Duration::from_secs(20);

// ------------------------------------------------------------------ challenge

/// The `Bearer` challenge of a `WWW-Authenticate` header.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Challenge {
    pub resource_metadata: Option<String>,
    pub scope: Option<String>,
    /// `invalid_token`, `insufficient_scope`…
    pub error: Option<String>,
}

impl Challenge {
    /// Parse a `WWW-Authenticate` value (RFC 9110 §11.6.1 auth-params; only the `Bearer` scheme is read).
    pub fn parse(header: &str) -> Option<Challenge> {
        let lower = header.to_ascii_lowercase();
        let start = lower.find("bearer")?;
        let rest = &header[start + 6..];
        let mut c = Challenge::default();
        let mut s = rest.trim_start();
        while !s.is_empty() {
            let eq = s.find('=');
            let Some(eq) = eq else { break };
            let key = s[..eq].trim().trim_start_matches(',').trim().to_ascii_lowercase();
            if key.contains(' ') {
                // another scheme starts here
                break;
            }
            s = s[eq + 1..].trim_start();
            let value;
            if let Some(q) = s.strip_prefix('"') {
                let mut out = String::new();
                let mut chars = q.char_indices();
                let mut end = q.len();
                while let Some((i, ch)) = chars.next() {
                    match ch {
                        '\\' => {
                            if let Some((_, n)) = chars.next() {
                                out.push(n);
                            }
                        }
                        '"' => {
                            end = i + 1;
                            break;
                        }
                        _ => out.push(ch),
                    }
                }
                value = out;
                s = &q[end.min(q.len())..];
            } else {
                let end = s.find(',').unwrap_or(s.len());
                value = s[..end].trim().to_string();
                s = &s[end..];
            }
            s = s.trim_start().trim_start_matches(',').trim_start();
            match key.as_str() {
                "resource_metadata" => c.resource_metadata = Some(value),
                "scope" => c.scope = Some(value),
                "error" => c.error = Some(value),
                _ => {}
            }
        }
        Some(c)
    }
}

// ------------------------------------------------------------------ small HTTP helpers

/// `http://127.0.0.1…`, `http://localhost…`, `http://[::1]…`.
pub fn is_loopback_url(url: &str) -> bool {
    let rest = url.split("://").nth(1).unwrap_or("");
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit('@').next().unwrap_or("");
    let name = if let Some(v6) = host.strip_prefix('[') { v6.split(']').next().unwrap_or("") } else { host.split(':').next().unwrap_or("") };
    name == "localhost" || name == "::1" || name.parse::<Ipv4Addr>().is_ok_and(|a| a.is_loopback())
}

fn check_url(url: &str) -> Result<(), McpError> {
    if url.starts_with("https://") || (url.starts_with("http://") && is_loopback_url(url)) {
        Ok(())
    } else {
        Err(McpError::new(ErrorKind::Auth, "El servidor de inicio de sesión no usa una dirección segura (https)."))
    }
}

/// The host of a URL for the log (the path and query can hold identifiers or codes).
fn host_for_log(url: &str) -> folio_log::Value {
    folio_log::text(url.split("://").nth(1).unwrap_or(url).split(['/', '?', '#']).next().unwrap_or(""))
}

fn agent_for(url: &str) -> ureq::Agent {
    super::remote::agent(url, HTTP_TIMEOUT, HTTP_TIMEOUT)
}

/// GET → (status, JSON or Null).
fn get_json(url: &str) -> Result<(u16, Value), McpError> {
    check_url(url)?;
    let resp = agent_for(url)
        .get(url)
        .header("Accept", "application/json")
        .header("MCP-Protocol-Version", crate::MODERN_VERSIONS[0])
        .call()
        .map_err(|e| {
            folio_log::warn("mcp: oauth: no se pudo conectar (GET)", &[("host", host_for_log(url)), ("error", folio_log::err(&e))]);
            McpError::new(ErrorKind::Transport, "No se pudo conectar con el servidor de inicio de sesión.")
        })?;
    let status = resp.status().as_u16();
    let v = resp.into_body().with_config().limit(1024 * 1024).read_to_string().ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null);
    folio_log::debug("mcp: oauth: GET", &[("host", host_for_log(url)), ("estado_http", status.into()), ("json", (!v.is_null()).into())]);
    Ok((status, v))
}

fn post(url: &str, ctype: &str, body: String, basic: Option<(&str, &str)>) -> Result<(u16, Value), McpError> {
    check_url(url)?;
    let mut req = agent_for(url).post(url).header("Content-Type", ctype).header("Accept", "application/json");
    if let Some((id, secret)) = basic {
        let b = base64::engine::general_purpose::STANDARD.encode(format!("{}:{}", enc(id), enc(secret)));
        req = req.header("Authorization", &format!("Basic {b}"));
    }
    let resp = req.send(body.into_bytes()).map_err(|e| {
        folio_log::warn("mcp: oauth: no se pudo conectar (POST)", &[("host", host_for_log(url)), ("error", folio_log::err(&e))]);
        McpError::new(ErrorKind::Transport, "No se pudo conectar con el servidor de inicio de sesión.")
    })?;
    let status = resp.status().as_u16();
    let v = resp.into_body().with_config().limit(1024 * 1024).read_to_string().ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null);
    folio_log::debug("mcp: oauth: POST", &[("host", host_for_log(url)), ("estado_http", status.into()), ("json", (!v.is_null()).into())]);
    Ok((status, v))
}

fn enc(s: &str) -> String {
    let mut o = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
    }
    o
}

fn dec(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => match u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16) {
                Ok(v) => {
                    out.push(v);
                    i += 2;
                }
                Err(_) => out.push(b'%'),
            },
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn form(pairs: &[(&str, &str)]) -> String {
    pairs.iter().map(|(k, v)| format!("{}={}", enc(k), enc(v))).collect::<Vec<_>>().join("&")
}

fn parse_query(q: &str) -> HashMap<String, String> {
    q.split('&').filter(|p| !p.is_empty()).map(|p| p.split_once('=').unwrap_or((p, ""))).map(|(k, v)| (dec(k), dec(v))).collect()
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// `scheme://host[:port]` and the path of a URL (without query or fragment; no trailing slash).
fn split_url(url: &str) -> (String, String) {
    let (scheme, rest) = url.split_once("://").unwrap_or(("https", url));
    let rest = rest.split(['?', '#']).next().unwrap_or("");
    let (host, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, ""),
    };
    (format!("{}://{}", scheme.to_ascii_lowercase(), host.to_ascii_lowercase()), path.trim_end_matches('/').to_string())
}

/// The canonical URI of an MCP endpoint (RFC 8707 / the spec's «Canonical Server URI»): lowercase scheme and host,
/// no fragment, no trailing slash.
pub fn canonical_resource(url: &str) -> String {
    let (origin, path) = split_url(url.trim());
    format!("{origin}{path}")
}

// ------------------------------------------------------------------ discovery

/// What an authorization server says about itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthServer {
    pub issuer: String,
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    pub registration_endpoint: Option<String>,
    pub scopes_supported: Vec<String>,
    pub iss_parameter_supported: bool,
    pub s256: bool,
}

/// Everything needed to sign in to one MCP server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Discovery {
    /// The `resource` parameter.
    pub resource: String,
    pub server: AuthServer,
    /// The scopes to ask for (`None`: no `scope` parameter).
    pub scope: Option<String>,
}

/// The protected resource metadata URLs to try, in the spec's order.
pub fn resource_metadata_urls(mcp_url: &str, challenge: Option<&Challenge>) -> Vec<String> {
    if let Some(u) = challenge.and_then(|c| c.resource_metadata.clone()) {
        return vec![u];
    }
    let (origin, path) = split_url(mcp_url);
    let mut v = Vec::new();
    if !path.is_empty() {
        v.push(format!("{origin}/.well-known/oauth-protected-resource{path}"));
    }
    v.push(format!("{origin}/.well-known/oauth-protected-resource"));
    v
}

/// The authorization server metadata URLs for an issuer, in the spec's order.
pub fn auth_server_metadata_urls(issuer: &str) -> Vec<String> {
    let (origin, path) = split_url(issuer);
    if path.is_empty() {
        vec![format!("{origin}/.well-known/oauth-authorization-server"), format!("{origin}/.well-known/openid-configuration")]
    } else {
        vec![
            format!("{origin}/.well-known/oauth-authorization-server{path}"),
            format!("{origin}/.well-known/openid-configuration{path}"),
            format!("{origin}{path}/.well-known/openid-configuration"),
        ]
    }
}

fn strs(v: &Value, k: &str) -> Vec<String> {
    v.get(k).and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default()
}

/// Steps 2 and 3: from the MCP endpoint (and its 401 challenge) to the authorization server.
pub fn discover(mcp_url: &str, challenge: Option<&Challenge>) -> Result<Discovery, McpError> {
    let mut prm: Option<Value> = None;
    for u in resource_metadata_urls(mcp_url, challenge) {
        if let Ok((200, v)) = get_json(&u)
            && v.get("authorization_servers").and_then(Value::as_array).is_some_and(|a| !a.is_empty())
        {
            prm = Some(v);
            break;
        }
    }
    let prm = prm.ok_or_else(|| McpError::new(ErrorKind::Auth, "El servidor MCP no dice dónde iniciar sesión (no publica sus metadatos OAuth)."))?;
    let canonical = canonical_resource(mcp_url);
    // RFC 9728 §3.3: the metadata's resource must be the endpoint (or the origin/path it lives under).
    let resource = match prm.get("resource").and_then(Value::as_str) {
        Some(r) => {
            let r = canonical_resource(r);
            if canonical == r || canonical.starts_with(&format!("{r}/")) {
                r
            } else {
                return Err(McpError::new(ErrorKind::Auth, "Los metadatos OAuth del servidor MCP son de otra dirección: Folio no los usa."));
            }
        }
        None => canonical,
    };
    let issuer = prm["authorization_servers"][0].as_str().unwrap_or("").trim().to_string();
    if issuer.is_empty() {
        return Err(McpError::new(ErrorKind::Auth, "El servidor MCP no dice dónde iniciar sesión."));
    }
    let mut meta: Option<Value> = None;
    for u in auth_server_metadata_urls(&issuer) {
        if let Ok((200, v)) = get_json(&u) {
            // RFC 8414 §3.3: the issuer in the document must be the one the URL came from.
            if v.get("issuer").and_then(Value::as_str) == Some(issuer.as_str()) {
                meta = Some(v);
                break;
            }
        }
    }
    let m = meta.ok_or_else(|| McpError::new(ErrorKind::Auth, "No se pudieron leer los datos del servidor de inicio de sesión."))?;
    let s = |k: &str| m.get(k).and_then(Value::as_str).map(str::to_string);
    let server = AuthServer {
        issuer: issuer.clone(),
        authorization_endpoint: s("authorization_endpoint").ok_or_else(|| McpError::protocol("sin authorization_endpoint"))?,
        token_endpoint: s("token_endpoint").ok_or_else(|| McpError::protocol("sin token_endpoint"))?,
        registration_endpoint: s("registration_endpoint"),
        scopes_supported: strs(&m, "scopes_supported"),
        iss_parameter_supported: m.get("authorization_response_iss_parameter_supported").and_then(Value::as_bool).unwrap_or(false),
        s256: strs(&m, "code_challenge_methods_supported").iter().any(|x| x == "S256"),
    };
    check_url(&server.authorization_endpoint)?;
    check_url(&server.token_endpoint)?;
    let mut scope = challenge.and_then(|c| c.scope.clone()).or_else(|| {
        let s = strs(&prm, "scopes_supported");
        (!s.is_empty()).then(|| s.join(" "))
    });
    if server.scopes_supported.iter().any(|x| x == "offline_access") && !scope.as_deref().unwrap_or("").split(' ').any(|x| x == "offline_access") {
        scope = Some(match scope {
            Some(s) if !s.trim().is_empty() => format!("{s} offline_access"),
            _ => "offline_access".into(),
        });
    }
    Ok(Discovery { resource, server, scope })
}

// ------------------------------------------------------------------ registration

/// A client id (and secret, if the server issued one) at one authorization server.
#[derive(Clone, PartialEq, Eq)]
pub struct ClientReg {
    pub client_id: String,
    pub client_secret: Option<Zeroizing<String>>,
    /// `none`, `client_secret_post` or `client_secret_basic`.
    pub auth_method: String,
}

impl std::fmt::Debug for ClientReg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClientReg").field("client_id", &self.client_id).field("auth_method", &self.auth_method).finish_non_exhaustive()
    }
}

impl ClientReg {
    /// A public client id the user typed (pre-registered).
    pub fn public(client_id: &str) -> Self {
        ClientReg { client_id: client_id.trim().to_string(), client_secret: None, auth_method: "none".into() }
    }
}

/// Dynamic Client Registration (RFC 7591) as a native public client.
pub fn register(server: &AuthServer, redirect_uri: &str, client_name: &str) -> Result<ClientReg, McpError> {
    let Some(ep) = &server.registration_endpoint else {
        return Err(McpError::new(
            ErrorKind::Auth,
            "Este servidor no deja que Folio se registre solo. Pide a quien lo administra un «client id» para Folio y escríbelo en Avanzado.",
        ));
    };
    let body = json!({
        "client_name": client_name,
        "redirect_uris": [redirect_uri],
        "grant_types": ["authorization_code", "refresh_token"],
        "response_types": ["code"],
        "token_endpoint_auth_method": "none",
        "application_type": "native",
    });
    let (status, v) = post(ep, "application/json", body.to_string(), None)?;
    if !(200..300).contains(&status) {
        return Err(McpError::new(ErrorKind::Auth, format!("El servidor de inicio de sesión no aceptó registrar a Folio (HTTP {status}).")));
    }
    let id = v.get("client_id").and_then(Value::as_str).filter(|s| !s.is_empty()).ok_or_else(|| McpError::protocol("registro sin client_id"))?;
    let secret = v.get("client_secret").and_then(Value::as_str).map(|s| Zeroizing::new(s.to_string()));
    let method = v.get("token_endpoint_auth_method").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| if secret.is_some() { "client_secret_basic".into() } else { "none".into() });
    Ok(ClientReg { client_id: id.to_string(), client_secret: secret, auth_method: method })
}

// ------------------------------------------------------------------ tokens

/// Tokens of a sign-in.
#[derive(Clone)]
pub struct Tokens {
    pub access: Zeroizing<String>,
    pub refresh: Option<Zeroizing<String>>,
    /// Unix ms; `None`: the server did not say.
    pub expires_at_ms: Option<i64>,
}

impl std::fmt::Debug for Tokens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Tokens").field("expires_at_ms", &self.expires_at_ms).field("refresh", &self.refresh.is_some()).finish_non_exhaustive()
    }
}

fn token_call<'a>(token_endpoint: &str, reg: &'a ClientReg, mut pairs: Vec<(&'a str, &'a str)>) -> Result<Tokens, McpError> {
    let basic = match (&reg.client_secret, reg.auth_method.as_str()) {
        (Some(s), "client_secret_basic") => Some((reg.client_id.as_str(), s.as_str())),
        _ => None,
    };
    if basic.is_none() {
        pairs.push(("client_id", &reg.client_id));
        if let Some(s) = &reg.client_secret {
            pairs.push(("client_secret", s.as_str()));
        }
    }
    let (status, v) = post(token_endpoint, "application/x-www-form-urlencoded", form(&pairs), basic)?;
    if status == 200 {
        let access = v.get("access_token").and_then(Value::as_str).filter(|s| !s.is_empty()).ok_or_else(|| McpError::protocol("sin access_token"))?;
        let exp = v.get("expires_in").and_then(|e| e.as_i64().or_else(|| e.as_str().and_then(|s| s.parse().ok())));
        return Ok(Tokens {
            access: Zeroizing::new(access.to_string()),
            refresh: v.get("refresh_token").and_then(Value::as_str).map(|r| Zeroizing::new(r.to_string())),
            expires_at_ms: exp.map(|e| now_ms() + e * 1000),
        });
    }
    let code = v.get("error").and_then(Value::as_str).unwrap_or("");
    folio_log::warn(
        "mcp: oauth: el servidor de inicio de sesión rechazó la petición de tokens",
        &[("host", host_for_log(token_endpoint)), ("estado_http", status.into()), ("error_oauth", folio_log::text(code)), ("concesion", pairs.iter().find(|(k, _)| *k == "grant_type").map(|(_, v)| folio_log::text(*v)).into()), ("metodo_cliente", folio_log::text(&reg.auth_method))],
    );
    Err(match code {
        "invalid_grant" => McpError::new(ErrorKind::Auth, "La sesión del servidor MCP caducó: inicia sesión otra vez."),
        _ => McpError::new(ErrorKind::Auth, format!("El servidor de inicio de sesión rechazó la petición (HTTP {status}{}{code}).", if code.is_empty() { "" } else { ", " })),
    })
}

/// Code → tokens.
pub fn exchange_code(d: &Discovery, reg: &ClientReg, code: &str, verifier: &str, redirect: &str) -> Result<Tokens, McpError> {
    token_call(
        &d.server.token_endpoint,
        reg,
        vec![("grant_type", "authorization_code"), ("code", code), ("redirect_uri", redirect), ("code_verifier", verifier), ("resource", &d.resource)],
    )
}

/// Refresh token → new tokens (the refresh token may rotate).
pub fn refresh(token_endpoint: &str, reg: &ClientReg, refresh_token: &str, resource: &str) -> Result<Tokens, McpError> {
    token_call(token_endpoint, reg, vec![("grant_type", "refresh_token"), ("refresh_token", refresh_token), ("resource", resource)])
}

// ------------------------------------------------------------------ the stored sign-in and its token source

/// What Folio keeps of a sign-in (in the system keyring, as JSON). Bound to the authorization server's issuer.
#[derive(Clone, PartialEq, Eq)]
pub struct StoredAuth {
    pub issuer: String,
    pub token_endpoint: String,
    pub resource: String,
    pub client: ClientReg,
    pub refresh: Option<Zeroizing<String>>,
    pub access: Option<Zeroizing<String>>,
    pub expires_at_ms: Option<i64>,
}

impl std::fmt::Debug for StoredAuth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StoredAuth").field("issuer", &self.issuer).field("client", &self.client).finish_non_exhaustive()
    }
}

impl StoredAuth {
    pub fn to_json(&self) -> Value {
        json!({
            "issuer": self.issuer,
            "tokenEndpoint": self.token_endpoint,
            "resource": self.resource,
            "clientId": self.client.client_id,
            "clientSecret": self.client.client_secret.as_ref().map(|s| s.as_str()),
            "authMethod": self.client.auth_method,
            "refresh": self.refresh.as_ref().map(|s| s.as_str()),
            "access": self.access.as_ref().map(|s| s.as_str()),
            "expiresAt": self.expires_at_ms,
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
        Some(StoredAuth {
            issuer: s("issuer")?,
            token_endpoint: s("tokenEndpoint")?,
            resource: s("resource").unwrap_or_default(),
            client: ClientReg { client_id: s("clientId")?, client_secret: s("clientSecret").map(Zeroizing::new), auth_method: s("authMethod").unwrap_or_else(|| "none".into()) },
            refresh: s("refresh").map(Zeroizing::new),
            access: s("access").map(Zeroizing::new),
            expires_at_ms: v.get("expiresAt").and_then(Value::as_i64),
        })
    }

    fn apply(&mut self, t: Tokens) {
        self.access = Some(t.access);
        if t.refresh.is_some() {
            self.refresh = t.refresh;
        }
        self.expires_at_ms = t.expires_at_ms;
    }
}

/// A [`TokenSource`] over a stored sign-in: gives the access token while it is good, refreshes it when it expires or
/// the server refuses it, and calls `on_change` with the new state (to keep the rotated refresh token).
pub struct OAuthTokens {
    state: Mutex<Option<StoredAuth>>,
    on_change: Box<dyn Fn(Option<&StoredAuth>) + Send + Sync>,
}

impl OAuthTokens {
    pub fn new(stored: Option<StoredAuth>, on_change: impl Fn(Option<&StoredAuth>) + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(OAuthTokens { state: Mutex::new(stored), on_change: Box::new(on_change) })
    }
}

impl TokenSource for OAuthTokens {
    fn token(&self, force: bool) -> Result<Option<Zeroizing<String>>, McpError> {
        let mut st = self.state.lock().unwrap_or_else(|p| p.into_inner());
        let Some(s) = st.as_mut() else { return Ok(None) };
        let fresh = s.access.is_some() && s.expires_at_ms.is_none_or(|e| e - MARGIN_MS > now_ms());
        if fresh && !force {
            return Ok(s.access.clone());
        }
        let Some(rt) = s.refresh.clone() else {
            // nothing to refresh with: the server's 401 will ask for a new sign-in
            return Ok(if force { None } else { s.access.clone() });
        };
        folio_log::debug("mcp: oauth: renovando la sesión", &[("host", host_for_log(&s.token_endpoint)), ("forzado", force.into())]);
        match refresh(&s.token_endpoint, &s.client, &rt, &s.resource) {
            Ok(t) => {
                folio_log::debug("mcp: oauth: sesión renovada", &[("host", host_for_log(&s.token_endpoint)), ("caduca_en_s", t.expires_at_ms.map(|e| (e - now_ms()) / 1000).into())]);
                s.apply(t);
                (self.on_change)(Some(s));
                Ok(s.access.clone())
            }
            Err(e) if e.kind == ErrorKind::Auth => {
                folio_log::info("mcp: oauth: la sesión terminó y se olvida (hay que iniciar sesión otra vez)", &[("host", host_for_log(&s.token_endpoint))]);
                // the session is over: forget it
                *st = None;
                (self.on_change)(None);
                Ok(None)
            }
            Err(e) => Err(e),
        }
    }
}

// ------------------------------------------------------------------ PKCE and the browser sign-in

/// A PKCE pair (RFC 7636): 32 random bytes as the verifier, `S256` challenge.
pub struct Pkce {
    pub verifier: Zeroizing<String>,
    pub challenge: String,
}

fn random_b64(n: usize) -> String {
    let mut b = Zeroizing::new(vec![0u8; n]);
    getrandom::fill(b.as_mut_slice()).expect("operating system random generator failed");
    B64URL.encode(b.as_slice())
}

impl Pkce {
    pub fn new() -> Self {
        let v = random_b64(32);
        let challenge = B64URL.encode(Sha256::digest(v.as_bytes()));
        Pkce { verifier: Zeroizing::new(v), challenge }
    }
}

impl Default for Pkce {
    fn default() -> Self {
        Self::new()
    }
}

/// The authorization request URL.
pub fn authorize_url(d: &Discovery, client_id: &str, redirect: &str, state: &str, challenge: &str) -> String {
    let mut p = vec![
        ("response_type", "code"),
        ("client_id", client_id),
        ("redirect_uri", redirect),
        ("state", state),
        ("code_challenge", challenge),
        ("code_challenge_method", "S256"),
        ("resource", d.resource.as_str()),
    ];
    if let Some(s) = d.scope.as_deref().filter(|s| !s.trim().is_empty()) {
        p.push(("scope", s));
    }
    let sep = if d.server.authorization_endpoint.contains('?') { '&' } else { '?' };
    format!("{}{sep}{}", d.server.authorization_endpoint, form(&p))
}

/// Where the browser comes back to: `http://127.0.0.1:<port>/callback`.
pub struct Loopback {
    listener: TcpListener,
    port: u16,
}

impl Loopback {
    pub fn bind() -> std::io::Result<Self> {
        let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))?;
        let port = listener.local_addr()?.port();
        listener.set_nonblocking(true)?;
        Ok(Loopback { listener, port })
    }

    pub fn redirect_uri(&self) -> String {
        format!("http://127.0.0.1:{}/callback", self.port)
    }

    /// Wait for the authorization response: the code, or why there is none. `expected_iss` and `iss_required` apply
    /// RFC 9207 §2.4 as the MCP spec's table says.
    pub fn wait(&self, state: &str, expected_iss: &str, iss_required: bool, stop: &dyn Fn() -> bool, limit: Duration) -> Result<Zeroizing<String>, McpError> {
        let until = Instant::now() + limit;
        loop {
            if stop() || Instant::now() > until {
                return Err(McpError::new(ErrorKind::Cancelled, "Se dejó de esperar al navegador."));
            }
            let Ok((stream, _)) = self.listener.accept() else {
                std::thread::sleep(Duration::from_millis(100));
                continue;
            };
            if let Some(r) = serve(stream, state, expected_iss, iss_required) {
                return r;
            }
        }
    }
}

fn page(title: &str, text: &str) -> String {
    format!(
        "<!doctype html><html lang=\"es\"><head><meta charset=\"utf-8\"><title>Folio</title>\
<style>body{{margin:0;height:100vh;display:grid;place-items:center;background:#101211;color:#e6e8e6;\
font:15px/1.5 system-ui,sans-serif}}main{{max-width:420px;padding:32px;text-align:center}}\
h1{{font:500 22px/1.3 Georgia,serif;margin:0 0 8px}}p{{color:#a3a8a4;margin:0}}</style></head>\
<body><main><h1>{title}</h1><p>{text}</p></main></body></html>"
    )
}

/// The answer in the query, checked (`None`: not ours, keep waiting).
pub fn read_answer(params: &HashMap<String, String>, state: &str, expected_iss: &str, iss_required: bool) -> Option<Result<Zeroizing<String>, McpError>> {
    if params.get("state").map(String::as_str) != Some(state) {
        return None;
    }
    match params.get("iss") {
        Some(iss) if iss != expected_iss => {
            // RFC 9207: a mismatch is not acted on, not even its error.
            return Some(Err(McpError::new(ErrorKind::Auth, "La respuesta del inicio de sesión no viene del servidor esperado. Por seguridad, Folio la descarta.")));
        }
        None if iss_required => {
            return Some(Err(McpError::new(ErrorKind::Auth, "La respuesta del inicio de sesión no dice de qué servidor viene. Por seguridad, Folio la descarta.")));
        }
        _ => {}
    }
    if let Some(err) = params.get("error") {
        return Some(Err(if err == "access_denied" {
            McpError::new(ErrorKind::Cancelled, "Se canceló el inicio de sesión.")
        } else {
            McpError::new(ErrorKind::Auth, format!("El servidor no completó el inicio de sesión ({}).", err.chars().take(60).collect::<String>()))
        }));
    }
    params.get("code").map(|c| Ok(Zeroizing::new(c.clone())))
}

fn serve(mut s: TcpStream, state: &str, expected_iss: &str, iss_required: bool) -> Option<Result<Zeroizing<String>, McpError>> {
    let _ = s.set_nonblocking(false);
    let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    while buf.len() < 64 * 1024 {
        match s.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
        if buf.windows(4).any(|w| w == b"\r\n\r\n") {
            break;
        }
    }
    let text = String::from_utf8_lossy(&buf).into_owned();
    let target = text.lines().next().unwrap_or("").split(' ').nth(1).unwrap_or("/");
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let answer = if path == "/callback" { read_answer(&parse_query(query), state, expected_iss, iss_required) } else { None };
    let (status, html) = match &answer {
        Some(Ok(_)) => ("200 OK", page("Sesión iniciada", "Ya puedes volver a Folio. Esta pestaña se puede cerrar.")),
        Some(Err(_)) => ("200 OK", page("No se inició sesión", "Vuelve a Folio para intentarlo de nuevo.")),
        None => ("404 Not Found", page("Folio", "Esta dirección solo sirve para iniciar sesión.")),
    };
    let _ = write!(s, "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{html}", html.len());
    let _ = s.flush();
    answer
}

/// An unauthenticated probe of the endpoint, to read its 401 challenge (any answer that is not a 401 gives `None`).
pub fn probe_challenge(mcp_url: &str) -> Option<Challenge> {
    let body = json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": { "protocolVersion": crate::LEGACY_VERSIONS[0], "capabilities": {}, "clientInfo": { "name": "folio", "version": env!("CARGO_PKG_VERSION") } } });
    let resp = agent_for(mcp_url)
        .post(mcp_url)
        .header("Content-Type", "application/json")
        .header("Accept", "application/json, text/event-stream")
        .send(body.to_string().into_bytes())
        .ok()?;
    if resp.status().as_u16() != 401 {
        return None;
    }
    resp.headers().get("www-authenticate").and_then(|v| v.to_str().ok()).and_then(Challenge::parse).or(Some(Challenge::default()))
}

/// A browser sign-in under way: open [`Pending::url`] in the browser, then [`Pending::finish`] waits for it.
pub struct Pending {
    /// The authorization page.
    pub url: String,
    lb: Loopback,
    redirect: String,
    state: String,
    pkce: Pkce,
    d: Discovery,
    reg: ClientReg,
}

/// The first half of the browser sign-in to an MCP server: discovery (probing the endpoint for its 401 challenge
/// when none is given), registration (unless `preset` gives a client id), PKCE and the loopback address. Blocking.
pub fn begin(mcp_url: &str, challenge: Option<&Challenge>, client_name: &str, preset: Option<ClientReg>) -> Result<Pending, McpError> {
    let probed;
    let challenge = match challenge {
        Some(c) => Some(c),
        None => {
            probed = probe_challenge(mcp_url);
            probed.as_ref()
        }
    };
    let t = std::time::Instant::now();
    folio_log::info("mcp: oauth: se empieza el inicio de sesión", &[("host", host_for_log(mcp_url)), ("con_desafio", challenge.is_some().into()), ("client_id_dado", preset.as_ref().is_some_and(|p| !p.client_id.is_empty()).into())]);
    let d = discover(mcp_url, challenge).inspect_err(|e| folio_log::warn("mcp: oauth: no se encontró el servidor de inicio de sesión", &[("host", host_for_log(mcp_url)), ("mensaje", folio_log::text(&e.message))]))?;
    if !d.server.s256 {
        folio_log::warn("mcp: oauth: el servidor no admite PKCE S256", &[("emisor", host_for_log(&d.server.issuer))]);
        return Err(McpError::new(ErrorKind::Auth, "El servidor de inicio de sesión no admite PKCE (S256), que Folio exige por seguridad."));
    }
    let lb = Loopback::bind().map_err(|_| McpError::new(ErrorKind::Transport, "No se pudo preparar la vuelta del navegador."))?;
    let redirect = lb.redirect_uri();
    let reg = match preset.filter(|p| !p.client_id.is_empty()) {
        Some(p) => p,
        None => register(&d.server, &redirect, client_name).inspect_err(|e| folio_log::warn("mcp: oauth: no se pudo registrar Folio como cliente", &[("emisor", host_for_log(&d.server.issuer)), ("mensaje", folio_log::text(&e.message))]))?,
    };
    folio_log::info("mcp: oauth: listo para abrir el navegador", &[("emisor", host_for_log(&d.server.issuer)), ("metodo_cliente", folio_log::text(&reg.auth_method)), ("tiempo_ms", folio_log::since(t))]);
    let pkce = Pkce::new();
    let state = random_b64(16);
    let url = authorize_url(&d, &reg.client_id, &redirect, &state, &pkce.challenge);
    Ok(Pending { url, lb, redirect, state, pkce, d, reg })
}

impl Pending {
    /// The second half: wait for the browser (until `stop` or `limit`), check the answer and exchange the code.
    pub fn finish(self, stop: &dyn Fn() -> bool, limit: Duration) -> Result<StoredAuth, McpError> {
        let waited = std::time::Instant::now();
        let code = self.lb.wait(&self.state, &self.d.server.issuer, self.d.server.iss_parameter_supported, stop, limit).inspect_err(|e| {
            folio_log::warn("mcp: oauth: el navegador no devolvió un código", &[("tipo", folio_log::text(format!("{:?}", e.kind))), ("mensaje", folio_log::text(&e.message)), ("espera_ms", folio_log::since(waited))]);
        })?;
        let t = exchange_code(&self.d, &self.reg, &code, &self.pkce.verifier, &self.redirect)?;
        folio_log::info("mcp: oauth: sesión iniciada", &[("emisor", host_for_log(&self.d.server.issuer)), ("con_renovacion", t.refresh.is_some().into()), ("espera_ms", folio_log::since(waited))]);
        let mut s = StoredAuth {
            issuer: self.d.server.issuer.clone(),
            token_endpoint: self.d.server.token_endpoint.clone(),
            resource: self.d.resource.clone(),
            client: self.reg,
            refresh: None,
            access: None,
            expires_at_ms: None,
        };
        s.apply(t);
        Ok(s)
    }
}

/// The whole browser sign-in: [`begin`], `open_browser(url)`, [`Pending::finish`]. Blocking.
pub fn sign_in(
    mcp_url: &str,
    challenge: Option<&Challenge>,
    client_name: &str,
    preset: Option<ClientReg>,
    open_browser: &dyn Fn(&str),
    stop: &dyn Fn() -> bool,
    limit: Duration,
) -> Result<StoredAuth, McpError> {
    let p = begin(mcp_url, challenge, client_name, preset)?;
    open_browser(&p.url);
    p.finish(stop, limit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn challenges_are_parsed() {
        let c = Challenge::parse(r#"Bearer resource_metadata="https://mcp.example.com/.well-known/oauth-protected-resource", scope="files:read files:write""#).unwrap();
        assert_eq!(c.resource_metadata.as_deref(), Some("https://mcp.example.com/.well-known/oauth-protected-resource"));
        assert_eq!(c.scope.as_deref(), Some("files:read files:write"));
        let c = Challenge::parse(r#"Bearer error="insufficient_scope", scope="a", error_description="x \"y\"""#).unwrap();
        assert_eq!(c.error.as_deref(), Some("insufficient_scope"));
        assert_eq!(c.scope.as_deref(), Some("a"));
        let c = Challenge::parse("Bearer realm=example").unwrap();
        assert_eq!(c, Challenge::default());
        assert!(Challenge::parse("Basic realm=x").is_none());
    }

    #[test]
    fn well_known_urls_follow_the_spec_order() {
        assert_eq!(
            resource_metadata_urls("https://example.com/public/mcp", None),
            vec!["https://example.com/.well-known/oauth-protected-resource/public/mcp", "https://example.com/.well-known/oauth-protected-resource"]
        );
        assert_eq!(resource_metadata_urls("https://example.com", None), vec!["https://example.com/.well-known/oauth-protected-resource"]);
        assert_eq!(
            auth_server_metadata_urls("https://auth.example.com/tenant1"),
            vec![
                "https://auth.example.com/.well-known/oauth-authorization-server/tenant1",
                "https://auth.example.com/.well-known/openid-configuration/tenant1",
                "https://auth.example.com/tenant1/.well-known/openid-configuration"
            ]
        );
        assert_eq!(
            auth_server_metadata_urls("https://auth.example.com"),
            vec!["https://auth.example.com/.well-known/oauth-authorization-server", "https://auth.example.com/.well-known/openid-configuration"]
        );
        assert_eq!(canonical_resource("HTTPS://MCP.Example.com/mcp/"), "https://mcp.example.com/mcp");
    }

    #[test]
    fn the_answer_is_checked() {
        let q = |s: &str| parse_query(s);
        assert!(read_answer(&q("code=c&state=other"), "st", "https://as", false).is_none());
        assert_eq!(read_answer(&q("code=c%2B1&state=st"), "st", "https://as", false).unwrap().unwrap().as_str(), "c+1");
        assert!(read_answer(&q("code=c&state=st&iss=https%3A%2F%2Fevil"), "st", "https://as", false).unwrap().is_err());
        assert!(read_answer(&q("code=c&state=st"), "st", "https://as", true).unwrap().is_err());
        assert!(read_answer(&q("code=c&state=st&iss=https%3A%2F%2Fas"), "st", "https://as", true).unwrap().is_ok());
        assert_eq!(read_answer(&q("error=access_denied&state=st"), "st", "https://as", false).unwrap().unwrap_err().kind, ErrorKind::Cancelled);
    }

    #[test]
    fn loopback_and_https_rules() {
        assert!(is_loopback_url("http://127.0.0.1:8080/x"));
        assert!(is_loopback_url("http://localhost/x"));
        assert!(is_loopback_url("http://[::1]:9/"));
        assert!(!is_loopback_url("http://127.example.com/"));
        assert!(check_url("http://example.com/token").is_err());
        assert!(check_url("https://example.com/token").is_ok());
    }

    #[test]
    fn stored_auth_round_trips() {
        let s = StoredAuth {
            issuer: "https://as".into(),
            token_endpoint: "https://as/token".into(),
            resource: "https://mcp/mcp".into(),
            client: ClientReg { client_id: "c".into(), client_secret: Some(Zeroizing::new("s".into())), auth_method: "client_secret_post".into() },
            refresh: Some(Zeroizing::new("r".into())),
            access: None,
            expires_at_ms: Some(5),
        };
        assert_eq!(StoredAuth::from_json(&s.to_json()), Some(s));
    }
}
