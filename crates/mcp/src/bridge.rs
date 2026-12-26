//! «Dejar que otras apps envíen páginas»: the local contract of the Folio before this one (its
//! `docs/integrations/LOCAL_HTTP_API.md`), so that the apps that already spoke it still work. An app of this computer
//! says who it is, the user allows it once, and it gets a session of five minutes with which it can send a page and
//! change the ones it sent. It is served at `127.0.0.1:45831`, the same port as `/mcp`.
//!
//! Nothing here knows about a notebook: [`Folio`] is who asks the user and who writes.

use std::sync::{Arc, Mutex};

use aes_gcm::aead::{Aead, KeyInit};
use base64::Engine as _;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use web_time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::{ClientInfo, DEFAULT_PORT, McpHost, ToolDescriptor, ToolResult};

pub const MAX_BODY: usize = 2 * 1024 * 1024;
const TTL: Duration = Duration::from_secs(300);
/// An app that was told no is not asked about again for a while.
const REST: Duration = Duration::from_secs(60);

/// Who calls, by its headers. Any program of this computer can say any name: that is why the user is asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct App {
    pub id: String,
    pub name: String,
    pub version: String,
    /// Version of the contract: `1` (plain) or `2` (the content comes sealed).
    pub speaks: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    New,
    /// Instead of what the page has.
    Replace,
    Append,
}

impl Mode {
    pub fn id(self) -> &'static str {
        match self {
            Mode::New => "newPage",
            Mode::Replace => "replaceCurrentPage",
            Mode::Append => "appendToCurrentPage",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Content {
    Markdown(String),
    /// Blocks as the notebook keeps them.
    Blocks(Vec<Value>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Import {
    pub app: App,
    pub title: String,
    pub content: Content,
    pub mode: Mode,
    /// The page to change. Without one, `Replace` and `Append` are for the page on screen.
    pub page: Option<String>,
    pub parent: Option<String>,
    /// `sourceApp`, `sourceUrl` and `metadata`, as they came.
    pub from: serde_json::Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Imported {
    pub page: String,
    pub title: String,
    pub blocks: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    Locked,
    /// There is no such page.
    Missing,
    /// It is not a page of this app.
    NotYours,
    /// The user said no, or there is nothing on screen to change.
    Rejected,
    Failed,
}

pub trait Folio: Send + Sync {
    /// The user already allowed it. A new version of the app counts; a new version of the contract does not.
    fn knows(&self, app: &App) -> bool;
    /// Ask the user. It may take as long as they do.
    fn ask(&self, app: &App) -> bool;
    /// What `/app` tells about Folio.
    fn about(&self) -> Value;
    fn import(&self, i: Import) -> Result<Imported, Refusal>;
    /// The pages this app sent.
    fn pages(&self, app: &App) -> Result<Vec<Value>, Refusal>;
}

struct Session {
    id: String,
    nonce: String,
    until: Instant,
    app: App,
}

pub struct Bridge {
    folio: Arc<dyn Folio>,
    session: Mutex<Option<Session>>,
    /// The last app that was refused, and when.
    refused: Mutex<Option<(String, Instant)>>,
    /// One question at a time.
    asking: Mutex<()>,
}

static CURRENT: Mutex<Option<Arc<Bridge>>> = Mutex::new(None);

/// Open or close the door. It is served by whichever server of Folio has the port.
pub fn set(folio: Option<Arc<dyn Folio>>) {
    *CURRENT.lock().unwrap_or_else(|e| e.into_inner()) = folio.map(|f| Arc::new(Bridge::new(f)));
}

pub(crate) fn current() -> Option<Arc<Bridge>> {
    CURRENT.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// An error, as the contract writes them.
pub(crate) fn no(error: &str, message: &str) -> Value {
    json!({"ok": false, "error": error, "message": message})
}

type Answer = (u16, Value);

fn refuse(status: u16, error: &str, message: &str) -> Answer {
    (status, no(error, message))
}

impl From<Refusal> for Answer {
    fn from(r: Refusal) -> Answer {
        match r {
            Refusal::Locked => refuse(423, "VAULT_LOCKED", "Unlock Folio before importing."),
            Refusal::Missing => refuse(404, "PAGE_NOT_FOUND", "PAGE_NOT_FOUND"),
            Refusal::NotYours => refuse(403, "FORBIDDEN", "App did not import this page."),
            Refusal::Rejected => refuse(409, "IMPORT_REJECTED", "The change was not allowed, or there is no page open."),
            Refusal::Failed => refuse(500, "IMPORT_FAILED", "Folio could not write the page."),
        }
    }
}

impl Bridge {
    pub fn new(folio: Arc<dyn Folio>) -> Self {
        Self { folio, session: Mutex::new(None), refused: Mutex::new(None), asking: Mutex::new(()) }
    }

    fn live(&self) -> Option<(String, String, App)> {
        let mut s = self.session.lock().unwrap_or_else(|e| e.into_inner());
        if s.as_ref().is_some_and(|s| s.until <= Instant::now()) {
            *s = None;
        }
        s.as_ref().map(|s| (s.id.clone(), s.nonce.clone(), s.app.clone()))
    }

    /// One request, whole.
    pub fn answer<'a>(&self, method: &str, path: &str, query: &str, header: &dyn Fn(&str) -> Option<&'a str>, body: &[u8]) -> Answer {
        self.run(method, path, query, header, body).unwrap_or_else(|e| e)
    }

    fn run<'a>(&self, method: &str, path: &str, query: &str, header: &dyn Fn(&str) -> Option<&'a str>, body: &[u8]) -> Result<Answer, Answer> {
        let page = path.strip_prefix("/pages/").filter(|p| !p.is_empty() && !p.contains('/'));
        let start = matches!(path, "/session/start" | "/session/new" | "/start");
        let known = matches!(
            (method, path),
            ("GET", "/health" | "/app" | "/status" | "/pages") | ("POST", "/imports/markdown" | "/imports/json" | "/session/start" | "/session/new" | "/start")
        ) || (method == "PATCH" && page.is_some());
        if !known {
            return Err(refuse(404, "NOT_FOUND", "Unsupported endpoint."));
        }
        let app = who(header)?;
        let approved = self.folio.knows(&app) || (start && self.ask(&app));
        if !approved {
            return Err(refuse(403, "APP_NOT_APPROVED", "This app has not been approved in Folio yet."));
        }
        let live = self.live();
        match path {
            "/health" => {
                return Ok((
                    200,
                    json!({
                        "ok": true, "appRunning": true, "port": DEFAULT_PORT, "importSessionActive": live.is_some(),
                        "sessionId": live.as_ref().filter(|l| l.2.id == app.id).map(|l| &l.0),
                        "state": if live.is_some() { "ready" } else { "idle" }, "clientApproved": true,
                        "integrationVersion": "2", "supportedIntegrationVersions": ["1", "2"],
                    }),
                ));
            }
            "/app" | "/status" => {
                return Ok((
                    200,
                    json!({
                        "ok": true, "appRunning": true, "bridgePort": DEFAULT_PORT, "importSessionActive": live.is_some(),
                        "sessionId": live.as_ref().filter(|l| l.2.id == app.id).map(|l| &l.0), "clientApproved": true,
                        "client": {"appId": app.id, "appName": app.name, "appVersion": app.version, "integrationVersion": app.speaks},
                        "integrationVersion": "2", "supportedIntegrationVersions": ["1", "2"], "app": self.folio.about(),
                    }),
                ));
            }
            _ => {}
        }
        if start {
            return Ok(self.open(app));
        }
        // From here on, with the session.
        let Some((id, nonce, owner)) = live else { return Err(refuse(503, "NO_ACTIVE_SESSION", "No active Integrations import session.")) };
        let token = header("authorization").and_then(|h| h.trim().split_once(' ')).filter(|(s, _)| s.eq_ignore_ascii_case("bearer")).map_or("", |(_, t)| t.trim());
        if Sha256::digest(token.as_bytes()) != Sha256::digest(nonce.as_bytes()) {
            return Err(refuse(401, "UNAUTHORIZED", "Invalid session token."));
        }
        if owner.id != app.id {
            return Err(refuse(401, "CLIENT_MISMATCH", "Request app does not match the active session client."));
        }
        let mismatch = || refuse(401, "SESSION_MISMATCH", "Request sessionId does not match the active session.");
        if path == "/pages" {
            if !query.split('&').any(|p| p.strip_prefix("sessionId=") == Some(id.as_str())) {
                return Err(mismatch());
            }
            let pages = self.folio.pages(&app).map_err(Answer::from)?;
            return Ok((200, json!({"ok": true, "sessionId": id, "pages": pages})));
        }
        let v = open_body(&app, &nonce, body)?;
        if text(&v, "sessionId") != Some(id.as_str()) {
            return Err(mismatch());
        }
        let import = read_import(app, &v, path == "/imports/json", page)?;
        let mode = import.mode;
        let done = self.folio.import(import).map_err(Answer::from)?;
        let message = if page.is_some() { "Updated successfully" } else { "Imported successfully" };
        Ok((200, json!({"ok": true, "sessionId": id, "pageId": done.page, "title": done.title, "blockCount": done.blocks, "mode": mode.id(), "message": message})))
    }

    fn ask(&self, app: &App) -> bool {
        let _one = self.asking.lock().unwrap_or_else(|e| e.into_inner());
        if self.folio.knows(app) {
            return true;
        }
        let resting = self.refused.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|(id, at)| *id == app.id && at.elapsed() < REST);
        if resting {
            return false;
        }
        let yes = self.folio.ask(app);
        *self.refused.lock().unwrap_or_else(|e| e.into_inner()) = (!yes).then(|| (app.id.clone(), Instant::now()));
        yes
    }

    fn open(&self, app: App) -> Answer {
        let (id, nonce) = (crate::new_token()[..24].to_string(), crate::new_token());
        let link = format!("folio://import?session={id}&nonce={nonce}&appId={}&appName={}&appVersion={}&integrationVersion={}", enc(&app.id), enc(&app.name), enc(&app.version), app.speaks);
        let until = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64) + TTL.as_millis() as i64;
        let v = json!({
            "ok": true, "sessionId": id, "nonce": nonce, "port": DEFAULT_PORT, "appId": app.id, "appName": app.name, "appVersion": app.version,
            "integrationVersion": app.speaks, "expiresAtUtc": iso(until), "expiresInSeconds": TTL.as_secs(), "deepLink": link,
        });
        *self.session.lock().unwrap_or_else(|e| e.into_inner()) = Some(Session { id, nonce, until: Instant::now() + TTL, app });
        (200, v)
    }
}

fn iso(ms: i64) -> String {
    let (days, rest) = (ms.div_euclid(86_400_000), ms.rem_euclid(86_400_000));
    // Howard Hinnant's `civil_from_days`.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z", rest / 3_600_000, rest / 60_000 % 60, rest / 1000 % 60, rest % 1000)
}

fn enc(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

fn who<'a>(header: &dyn Fn(&str) -> Option<&'a str>) -> Result<App, Answer> {
    // It is shown in a question: a line of plain text, not too long.
    let read = |name: &str, max: usize| -> Result<String, Answer> {
        let v: String = header(name).unwrap_or("").chars().filter(|c| !c.is_control()).take(max).collect();
        let v = v.trim().to_string();
        if v.is_empty() { Err(refuse(400, "INVALID_CLIENT", &format!("Header \"{name}\" is required."))) } else { Ok(v) }
    };
    let app = App { id: read("X-Folio-App-Id", 128)?, name: read("X-Folio-App-Name", 60)?, version: read("X-Folio-App-Version", 40)?, speaks: read("X-Folio-Integration-Version", 8)? };
    if !matches!(app.speaks.as_str(), "1" | "2") {
        return Err(refuse(400, "UNSUPPORTED_INTEGRATION_VERSION", "Unsupported X-Folio-Integration-Version."));
    }
    Ok(app)
}

fn text<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty())
}

fn b64(s: &str) -> Option<Vec<u8>> {
    let s = s.trim_end_matches('=').replace('+', "-").replace('/', "_");
    base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(s).ok()
}

/// The JSON that was sent: as it is in version 1, sealed with the session's key in version 2.
fn open_body(app: &App, nonce: &str, body: &[u8]) -> Result<Value, Answer> {
    let bad = |m: &str| refuse(400, "INVALID_PAYLOAD", m);
    let v: Value = serde_json::from_slice(body).ok().filter(Value::is_object).ok_or_else(|| bad("JSON object expected."))?;
    if app.speaks != "2" {
        return Ok(v);
    }
    let envelope = |m: &str| refuse(400, "INVALID_ENCRYPTION_ENVELOPE", m);
    let id = text(&v, "sessionId").ok_or_else(|| envelope("Field \"sessionId\" is required for encrypted payload."))?;
    let e = v.get("encryptedPayload").filter(|e| e.is_object()).ok_or_else(|| refuse(400, "ENCRYPTION_REQUIRED", "Integration version 2 requires encryptedPayload envelope."))?;
    if text(e, "alg") != Some("AES-256-GCM") {
        return Err(refuse(400, "UNSUPPORTED_ENCRYPTION_ALGORITHM", "Only AES-256-GCM is supported."));
    }
    let part = |k: &str| text(e, k).and_then(b64).ok_or_else(|| envelope("encryptedPayload must include alg, iv, tag, and ciphertext."));
    let (iv, tag, mut sealed) = (part("iv")?, part("tag")?, part("ciphertext")?);
    let Ok(iv) = <[u8; 12]>::try_from(iv) else { return Err(envelope("Invalid iv, tag, or ciphertext length.")) };
    if tag.len() != 16 {
        return Err(envelope("Invalid iv, tag, or ciphertext length."));
    }
    sealed.extend_from_slice(&tag);
    let key: [u8; 32] = Sha256::digest(format!("folio-integrations-v2|{id}|{nonce}").as_bytes()).into();
    let clear = aes_gcm::Aes256Gcm::new(&key.into()).decrypt(&iv.into(), sealed.as_slice()).map_err(|_| refuse(400, "DECRYPTION_FAILED", "Could not decrypt the payload."))?;
    let mut inner: Value = serde_json::from_slice(&clear).ok().filter(Value::is_object).ok_or_else(|| bad("JSON object expected."))?;
    // (it may be only outside)
    if inner.get("sessionId").is_none() {
        inner["sessionId"] = json!(id);
    }
    Ok(inner)
}

fn read_import(app: App, v: &Value, only_blocks: bool, page: Option<&str>) -> Result<Import, Answer> {
    let bad = |m: &str| refuse(400, "INVALID_PAYLOAD", m);
    let blocks = v.get("blocks").and_then(Value::as_array).filter(|_| only_blocks || page.is_some());
    let content = match (blocks, text(v, "markdown")) {
        (Some(b), _) if b.is_empty() || b.iter().any(|b| text(b, "type").is_none()) => return Err(bad("Field \"blocks\" must be a non-empty array of blocks with a type.")),
        (Some(b), _) => Content::Blocks(b.clone()),
        (None, _) if only_blocks => return Err(bad("Field \"blocks\" is required.")),
        (None, Some(_)) => Content::Markdown(v["markdown"].as_str().unwrap_or_default().to_string()),
        (None, None) => return Err(bad("Field \"markdown\" is required.")),
    };
    let mode = match text(v, "importMode") {
        Some("replaceCurrentPage") => Mode::Replace,
        Some("appendToCurrentPage") => Mode::Append,
        Some("newPage") if page.is_some() => return Err(bad("importMode \"newPage\" is not accepted here.")),
        _ if page.is_some() => Mode::Replace,
        _ => Mode::New,
    };
    let from = ["sourceApp", "sourceUrl", "metadata"].into_iter().filter_map(|k| Some((k.to_string(), v.get(k).filter(|x| !x.is_null())?.clone()))).collect();
    Ok(Import {
        app,
        title: text(v, "title").unwrap_or_default().chars().take(300).collect(),
        content,
        mode: if only_blocks && page.is_none() { Mode::New } else { mode },
        page: page.map(str::to_string),
        parent: text(v, "parentPageId").map(str::to_string),
        from,
    })
}

/// The MCP host of a server that has no `/mcp`.
pub(crate) struct Nobody;

impl McpHost for Nobody {
    fn approve_client(&self, _: &ClientInfo) -> bool {
        false
    }
    fn list_tools(&self, _: &ClientInfo) -> Vec<ToolDescriptor> {
        Vec::new()
    }
    fn call_tool(&self, _: &ClientInfo, _: &str, _: Value) -> ToolResult {
        ToolResult::error("")
    }
    fn on_request(&self, _: &crate::RequestEvent) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake {
        known: Mutex<Vec<String>>,
        yes: bool,
        asked: Mutex<usize>,
        got: Mutex<Vec<Import>>,
    }

    impl Folio for Fake {
        fn knows(&self, app: &App) -> bool {
            self.known.lock().unwrap().contains(&app.id)
        }
        fn ask(&self, app: &App) -> bool {
            *self.asked.lock().unwrap() += 1;
            if self.yes {
                self.known.lock().unwrap().push(app.id.clone());
            }
            self.yes
        }
        fn about(&self) -> Value {
            json!({"name": "Folio"})
        }
        fn import(&self, i: Import) -> Result<Imported, Refusal> {
            if i.page.as_deref() == Some("ajena") {
                return Err(Refusal::NotYours);
            }
            self.got.lock().unwrap().push(i.clone());
            Ok(Imported { page: "p1".into(), title: i.title, blocks: 1 })
        }
        fn pages(&self, _: &App) -> Result<Vec<Value>, Refusal> {
            Ok(vec![json!({"pageId": "p1"})])
        }
    }

    fn fake(yes: bool) -> (Arc<Fake>, Bridge) {
        let f = Arc::new(Fake { known: Mutex::default(), yes, asked: Mutex::default(), got: Mutex::default() });
        (f.clone(), Bridge::new(f))
    }

    fn call(b: &Bridge, speaks: &'static str, app: &str, token: &str, method: &str, path: &str, body: &Value) -> Answer {
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        let auth = format!("Bearer {token}");
        let h = |n: &str| match n.to_ascii_lowercase().as_str() {
            "x-folio-app-id" | "x-folio-app-name" => Some(app),
            "x-folio-app-version" => Some("1.0"),
            "x-folio-integration-version" => Some(speaks),
            "authorization" if !token.is_empty() => Some(auth.as_str()),
            _ => None,
        };
        b.answer(method, path, query, &h, body.to_string().as_bytes())
    }

    fn session(b: &Bridge, speaks: &'static str) -> (String, String) {
        let (st, v) = call(b, speaks, "uno", "", "POST", "/session/start", &json!({}));
        assert_eq!(st, 200, "{v}");
        (v["sessionId"].as_str().unwrap().into(), v["nonce"].as_str().unwrap().into())
    }

    #[test]
    fn an_app_is_asked_about_once_and_sends_a_page() {
        let (f, b) = fake(true);
        assert_eq!(call(&b, "1", "uno", "", "GET", "/health", &json!({})).0, 403, "nobody is asked by a health check");
        assert_eq!(*f.asked.lock().unwrap(), 0);
        let (id, key) = session(&b, "1");
        let page = json!({"sessionId": id, "title": " Acta ", "markdown": "# Hola", "sourceUrl": "https://ejemplo.es"});
        let (st, v) = call(&b, "1", "uno", &key, "POST", "/imports/markdown", &page);
        assert_eq!((st, v["pageId"].as_str(), v["mode"].as_str()), (200, Some("p1"), Some("newPage")));
        let got = f.got.lock().unwrap()[0].clone();
        assert_eq!((got.title.as_str(), got.content, got.mode), ("Acta", Content::Markdown("# Hola".into()), Mode::New));
        assert_eq!(got.from["sourceUrl"], json!("https://ejemplo.es"));
        assert_eq!(call(&b, "1", "uno", &key, "GET", &format!("/pages?sessionId={id}"), &json!({})).1["pages"][0]["pageId"], json!("p1"));
        session(&b, "1");
        assert_eq!(*f.asked.lock().unwrap(), 1);
    }

    #[test]
    fn only_the_session_s_app_with_its_key() {
        let (f, b) = fake(true);
        let page = json!({"sessionId": "x", "markdown": "a"});
        f.known.lock().unwrap().extend(["uno".to_string(), "dos".to_string()]);
        assert_eq!(call(&b, "1", "uno", "k", "POST", "/imports/markdown", &page).0, 503);
        let (id, key) = session(&b, "1");
        assert_eq!(call(&b, "1", "uno", "otra", "POST", "/imports/markdown", &page).0, 401);
        assert_eq!(call(&b, "1", "uno", &key, "POST", "/imports/markdown", &page).1["error"], json!("SESSION_MISMATCH"));
        let page = json!({"sessionId": id, "markdown": "a"});
        assert_eq!(call(&b, "1", "dos", &key, "POST", "/imports/markdown", &page).1["error"], json!("CLIENT_MISMATCH"));
        assert_eq!(call(&b, "1", "uno", &key, "PATCH", "/pages/ajena", &page).0, 403);
        assert_eq!(call(&b, "1", "uno", &key, "PATCH", "/pages/p1", &page).1["mode"], json!("replaceCurrentPage"));
        assert_eq!(call(&b, "3", "uno", &key, "GET", "/app", &json!({})).1["error"], json!("UNSUPPORTED_INTEGRATION_VERSION"));
        assert_eq!(call(&b, "1", "uno", &key, "GET", "/otra", &json!({})).0, 404);
    }

    #[test]
    fn a_no_is_not_asked_again_at_once() {
        let (f, b) = fake(false);
        for _ in 0..3 {
            assert_eq!(call(&b, "1", "uno", "", "POST", "/session/start", &json!({})).1["error"], json!("APP_NOT_APPROVED"));
        }
        assert_eq!(*f.asked.lock().unwrap(), 1);
    }

    #[test]
    fn version_two_comes_sealed() {
        let (f, b) = fake(true);
        let (id, nonce) = session(&b, "2");
        let plain = json!({"sessionId": id, "markdown": "a"});
        assert_eq!(call(&b, "2", "uno", &nonce, "POST", "/imports/markdown", &plain).1["error"], json!("ENCRYPTION_REQUIRED"));
        let key: [u8; 32] = Sha256::digest(format!("folio-integrations-v2|{id}|{nonce}").as_bytes()).into();
        let mut sealed = aes_gcm::Aes256Gcm::new(&key.into()).encrypt(&[7u8; 12].into(), json!({"sessionId": id, "blocks": [{"type": "h1", "text": "Hola"}]}).to_string().as_bytes()).unwrap();
        let tag = sealed.split_off(sealed.len() - 16);
        let e = |b: &[u8]| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b);
        let mut body = json!({"sessionId": id, "encryptedPayload": {"alg": "AES-256-GCM", "iv": e(&[7; 12]), "tag": e(&tag), "ciphertext": e(&sealed)}});
        assert_eq!(call(&b, "2", "uno", &nonce, "POST", "/imports/json", &body).0, 200);
        assert_eq!(f.got.lock().unwrap()[0].content, Content::Blocks(vec![json!({"type": "h1", "text": "Hola"})]));
        body["encryptedPayload"]["tag"] = json!(e(&[0; 16]));
        assert_eq!(call(&b, "2", "uno", &nonce, "POST", "/imports/json", &body).1["error"], json!("DECRYPTION_FAILED"));
    }

    #[test]
    fn dates() {
        assert_eq!(iso(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(iso(1_774_384_500_000), "2026-03-24T20:35:00.000Z");
    }
}
