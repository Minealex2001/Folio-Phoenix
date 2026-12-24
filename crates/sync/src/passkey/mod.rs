//! Using a passkey from the app (docs/FOLIO_CLOUD_CRIPTO.md, «Passkeys»). Two ways:
//!
//! - **The system's own dialog**, behind [`PasskeyProvider`]. [`native`] gives the one of this system, or
//!   `None` when it has none that can also give the PRF output:
//!   - Windows: `webauthn.dll` from API version 8 on (`windows.rs`).
//!   - macOS: none. `ASAuthorization` answers with an error unless the app is signed with the Associated
//!     Domains entitlement for the server's domain
//!     (<https://developer.apple.com/documentation/authenticationservices/supporting-passkeys>), and Folio is
//!     not signed yet.
//!   - Linux: none; there is no system service for it.
//!   - Folio in the browser: the browser's (`web.rs`).
//! - **The server's page in the browser** ([`page`]), on every computer.
//!
//! The PRF output never leaves this process in clear: it is taken out of the credential before that goes
//! to the server.

#[cfg_attr(target_arch = "wasm32", path = "page_web.rs")]
pub mod page;
#[cfg(target_arch = "wasm32")]
pub(crate) mod web;
#[cfg(windows)]
mod windows;

use std::sync::Arc;

use anyhow::{Context, Result, bail};
use folio_cloud_proto::account::CredId;
use folio_cloud_proto::api::PasskeyOptions;
use folio_cloud_proto::crypto::{b64url, random, unb64url};
use folio_cloud_proto::prf::PrfOutput;
use serde_json::{Value, json};

use crate::account::AccountError;

/// One ceremony for the system.
#[derive(Clone, Debug)]
pub struct PasskeyRequest {
    /// The options as WebAuthn's JSON (`{"publicKey": …}`).
    pub options: String,
    /// The origin to put in `clientDataJSON`: the server's.
    pub origin: String,
    /// The window the dialog belongs to (Windows: its `HWND`; 0 elsewhere).
    pub window: isize,
}

pub struct PasskeyAnswer {
    pub id: CredId,
    /// WebAuthn's JSON for the server, without extension results.
    pub credential: String,
    /// A new passkey can do PRF (the output may still need one use).
    pub prf_enabled: bool,
    pub prf: Option<PrfOutput>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PasskeyError {
    /// Closed, timed out, or no passkey to use.
    Cancelled,
    /// This device already has a passkey of the account.
    AlreadyThere,
    Failed(String),
}

impl From<PasskeyError> for AccountError {
    fn from(e: PasskeyError) -> AccountError {
        match e {
            PasskeyError::Cancelled => AccountError::PasskeyCancelled,
            PasskeyError::AlreadyThere => AccountError::PasskeyAlreadyThere,
            PasskeyError::Failed(m) => {
                folio_log::warn("sync: the system's passkey dialog failed", &[("error", folio_log::text(m))]);
                AccountError::PasskeyFailed
            }
        }
    }
}

/// The system's passkey dialog. Calls block while the person answers it.
pub trait PasskeyProvider: Send + Sync {
    fn create(&self, req: &PasskeyRequest) -> Result<PasskeyAnswer, PasskeyError>;
    fn get(&self, req: &PasskeyRequest) -> Result<PasskeyAnswer, PasskeyError>;
}

/// This system's provider, if it has one that works here (asked each time: it depends on the version of
/// the system). `None`: use [`page`].
pub fn native() -> Option<Arc<dyn PasskeyProvider>> {
    #[cfg(windows)]
    return windows::WebAuthn::load().map(|w| Arc::new(w) as Arc<dyn PasskeyProvider>);
    #[cfg(target_arch = "wasm32")]
    return Some(Arc::new(web::Browser));
    #[cfg(not(any(windows, target_arch = "wasm32")))]
    None
}

/// Whether passkeys of the server at `base` can be used from here. On a computer, always; a page can only use those of its
/// own domain.
pub fn usable(base: &str) -> bool {
    #[cfg(target_arch = "wasm32")]
    return web::usable(base);
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = base;
        true
    }
}

// ------------------------------------------------------------------ options and credentials

/// `scheme`, `host`, `port` of an address.
fn origin_of(url: &str) -> Option<(String, String, u16)> {
    let (scheme, rest) = url.split_once("://")?;
    let auth = rest.split(['/', '?', '#']).next()?;
    let scheme = scheme.to_ascii_lowercase();
    let default = match scheme.as_str() {
        "http" => 80,
        "https" => 443,
        _ => return None,
    };
    if auth.is_empty() || auth.contains(['@', '\\', ' ']) {
        return None;
    }
    let (host, port) = match auth.rsplit_once(':') {
        Some((h, p)) if !p.ends_with(']') => (h, p.parse().ok()?),
        _ => (auth, default),
    };
    Some((scheme, host.to_ascii_lowercase(), port))
}

/// Whether `url` is on the server the app talks to (`base`). A development server is reached by its
/// address but serves passkeys as `localhost`, the only plain-http name browsers allow.
pub(crate) fn same_server(base: &str, url: &str) -> bool {
    let local = |h: &str| matches!(h, "localhost" | "127.0.0.1" | "[::1]");
    match (origin_of(base), origin_of(url)) {
        (Some(a), Some(b)) => a == b || (a.0 == "http" && b.0 == "http" && a.2 == b.2 && local(&a.1) && local(&b.1)),
        _ => false,
    }
}

/// What a browser would check before showing its dialog: the options are for this server. Without it a
/// server could have the system sign in somewhere else with the person's passkey.
fn check_server(base: &str, origin: &str, rp_id: &str) -> Result<()> {
    if !same_server(base, origin) {
        bail!("the server gave another server's origin for the passkey");
    }
    let host = origin_of(origin).context("origin")?.1;
    if !(rp_id == host || (rp_id.contains('.') && host.ends_with(&format!(".{rp_id}")))) {
        bail!("the server asked for a passkey of another domain");
    }
    Ok(())
}

/// Whether the Android app `package`, signed with the certificate `cert` (its SHA-256), may use the passkeys of the server
/// at `base`: the server takes them from it, and the domain they are of says so to Android.
#[cfg(not(target_arch = "wasm32"))]
pub async fn for_android(base: &str, package: &str, cert: &[u8]) -> bool {
    let Ok(s) = crate::manage::probe_server(base).await else { return false };
    let (Some(at), Some((_, host, _))) = (s.passkeys_at.filter(|_| s.passkeys && s.android.contains(&b64url(cert))), origin_of(base)) else { return false };
    // A development server is at `localhost`, however it is reached.
    if at == host || at == "localhost" {
        return true;
    }
    if !(at.contains('.') && host.ends_with(&format!(".{at}"))) {
        return false;
    }
    let print: Vec<String> = cert.iter().map(|b| format!("{b:02X}")).collect();
    let links = crate::transport::public(&format!("https://{at}"), "/.well-known/assetlinks.json", 64 * 1024, std::time::Duration::from_secs(10)).await;
    matches!(links, Ok((200, Some(l))) if String::from_utf8_lossy(&l).contains(&print.join(":")) && String::from_utf8_lossy(&l).contains(&format!("\"{package}\"")))
}

pub(crate) fn request(base: &str, o: &PasskeyOptions, window: isize) -> Result<PasskeyRequest> {
    let p = Parsed::new(&o.options)?;
    check_server(base, &o.origin, &p.rp_id)?;
    Ok(PasskeyRequest { options: o.options.clone(), origin: o.origin.clone(), window })
}

/// A new passkey often gives its PRF output only when it is used. This asks for one use of `id`; the
/// signature goes nowhere, so the challenge is made here.
pub(crate) fn follow_up(req: &PasskeyRequest, id: &CredId) -> Result<PasskeyRequest> {
    let p = Parsed::new(&req.options)?;
    let options = json!({ "publicKey": {
        "challenge": b64url(&random::<32>()[..]),
        "rpId": p.rp_id,
        "timeout": p.timeout_ms,
        "userVerification": "required",
        "allowCredentials": [{ "type": "public-key", "id": id.as_str() }],
        "extensions": { "prf": { "eval": { "first": b64url(&p.prf_first.context("no PRF input")?) } } },
    }});
    Ok(PasskeyRequest { options: options.to_string(), ..req.clone() })
}

/// The parts of the options a system API needs.
#[derive(Debug)]
#[cfg_attr(not(windows), allow(dead_code))]
struct Parsed {
    challenge: String,
    rp_id: String,
    rp_name: String,
    /// Id, name, display name (registrations).
    user: Option<(Vec<u8>, String, String)>,
    algs: Vec<i32>,
    exclude: Vec<Vec<u8>>,
    allow: Vec<Vec<u8>>,
    prf_first: Option<Vec<u8>>,
    timeout_ms: u32,
}

impl Parsed {
    fn new(options: &str) -> Result<Parsed> {
        let v: Value = serde_json::from_str(options).context("passkey options")?;
        let pk = v.get("publicKey").context("passkey options without publicKey")?;
        let s = |p: &str| pk.pointer(p).and_then(Value::as_str).map(str::to_string);
        let ids = |k: &str| -> Result<Vec<Vec<u8>>> {
            let list = pk.get(k).and_then(Value::as_array).cloned().unwrap_or_default();
            list.iter().map(|c| c.get("id").and_then(Value::as_str).and_then(unb64url).context("bad credential id in the options")).collect()
        };
        let rp_id = s("/rp/id").or_else(|| s("/rpId")).context("passkey options without a domain")?;
        let user = match s("/user/id") {
            None => None,
            Some(id) => Some((unb64url(&id).context("bad user id")?, s("/user/name").unwrap_or_default(), s("/user/displayName").unwrap_or_default())),
        };
        Ok(Parsed {
            challenge: s("/challenge").context("passkey options without a challenge")?,
            rp_name: s("/rp/name").unwrap_or_else(|| rp_id.clone()),
            rp_id,
            user,
            algs: pk.get("pubKeyCredParams").and_then(Value::as_array).into_iter().flatten().filter_map(|p| p.get("alg")?.as_i64()?.try_into().ok()).collect(),
            exclude: ids("excludeCredentials")?,
            allow: ids("allowCredentials")?,
            prf_first: s("/extensions/prf/eval/first").and_then(|p| unb64url(&p)),
            timeout_ms: pk.get("timeout").and_then(Value::as_u64).map_or(300_000, |t| t.clamp(10_000, 600_000) as u32),
        })
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
fn client_data(kind: &str, challenge: &str, origin: &str) -> Vec<u8> {
    json!({ "type": kind, "challenge": challenge, "origin": origin, "crossOrigin": false }).to_string().into_bytes()
}

#[cfg_attr(not(windows), allow(dead_code))]
fn registration_json(id: &CredId, client_data: &[u8], attestation: &[u8], transports: &[&str]) -> String {
    json!({
        "id": id.as_str(), "rawId": id.as_str(), "type": "public-key", "clientExtensionResults": {},
        "response": { "clientDataJSON": b64url(client_data), "attestationObject": b64url(attestation), "transports": transports },
    })
    .to_string()
}

#[cfg_attr(not(windows), allow(dead_code))]
fn assertion_json(id: &CredId, client_data: &[u8], auth_data: &[u8], signature: &[u8], user: &[u8]) -> String {
    json!({
        "id": id.as_str(), "rawId": id.as_str(), "type": "public-key", "clientExtensionResults": {},
        "response": {
            "clientDataJSON": b64url(client_data), "authenticatorData": b64url(auth_data), "signature": b64url(signature), "userHandle": b64url(user),
        },
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_this_server() {
        assert!(same_server("https://api.example.org", "https://API.example.org:443/auth/desktop?flow=1"));
        assert!(same_server("http://127.0.0.1:23650", "http://localhost:23650/auth/desktop"));
        for (a, b) in [
            ("https://api.example.org", "http://api.example.org/"),
            ("https://api.example.org", "https://api.example.org.evil.test/"),
            ("https://api.example.org", "https://api.example.org@evil.test/"),
            ("https://api.example.org", "https://localhost/"),
            ("http://127.0.0.1:23650", "http://localhost:23651/"),
            ("http://127.0.0.1:23650", "file:///C:/x"),
        ] {
            assert!(!same_server(a, b), "{b}");
        }
        let b = "https://api.example.org";
        assert!(check_server(b, b, "example.org").is_ok() && check_server(b, b, "api.example.org").is_ok());
        for rp in ["org", "evil.test", "ple.org", ""] {
            assert!(check_server(b, b, rp).is_err(), "{rp}");
        }
        assert!(check_server(b, "https://evil.test", "evil.test").is_err());
    }

    #[test]
    fn follow_up_asks_only_for_the_new_passkey() {
        let first = b64url(folio_cloud_proto::prf::PRF_INPUT);
        let req = PasskeyRequest {
            options: json!({ "publicKey": { "challenge": "AAAA", "rp": { "id": "localhost", "name": "Folio" }, "user": { "id": "AAAA", "name": "a", "displayName": "a" },
                "pubKeyCredParams": [{ "type": "public-key", "alg": -7 }], "extensions": { "prf": { "eval": { "first": first } } } } })
            .to_string(),
            origin: "http://localhost:1".into(),
            window: 0,
        };
        let id = CredId::from_bytes(&[7; 16]).unwrap();
        let p = Parsed::new(&follow_up(&req, &id).unwrap().options).unwrap();
        assert_eq!((p.allow, p.rp_id.as_str(), p.prf_first.as_deref()), (vec![vec![7; 16]], "localhost", Some(folio_cloud_proto::prf::PRF_INPUT)));
        assert_ne!(p.challenge, "AAAA");
        assert_eq!(Parsed::new(&req.options).unwrap().algs, [-7]);
        assert!(Parsed::new("{}").is_err());
    }
}
