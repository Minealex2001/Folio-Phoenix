//! A passkey authenticator in software (1Password's `passkey-*` crates) for the tests: no system dialog,
//! nothing kept. It serves as the app's [`PasskeyProvider`] and as the browser of the server's page.

#![allow(dead_code)]

use std::sync::{Arc, Mutex};

use folio_cloud_proto::account::CredId;
use folio_cloud_proto::crypto::{b64url, hex, unb64url};
use folio_cloud_proto::prf::{self, PrfOutput};
use folio_cloud_proto::Uuid;
use folio_sync::{PasskeyAnswer, PasskeyError, PasskeyProvider, PasskeyRequest};
use passkey_authenticator::extensions::HmacSecretConfig;
use passkey_authenticator::{Authenticator, UiHint, UserCheck, UserValidationMethod};
use passkey_client::{Client, DefaultClientData, Origin, UnverifiedAssetLink, WebauthnError};
use passkey_crypto::AvailableBackend;
use passkey_types::Passkey;
use passkey_types::ctap2::{Aaguid, Ctap2Error};
use serde_json::{Value, json};
use webauthn_rs::prelude::Url;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Prf {
    No,
    /// Only when the passkey is used, like many authenticators.
    OnUse,
    OnCreate,
}

/// The tests are at `localhost`, which no list of domains has.
struct AnyDomain;

impl public_suffix::EffectiveTLDProvider for AnyDomain {
    fn effective_tld_plus_one<'a>(&self, domain: &'a str) -> Result<&'a str, public_suffix::Error> {
        Ok(domain)
    }
}

/// Someone who always says yes.
struct Person;

#[async_trait::async_trait]
impl UserValidationMethod for Person {
    type PasskeyItem = Passkey;

    async fn check_user<'a>(&self, hint: UiHint<'a, Passkey>, presence: bool, verification: bool) -> Result<UserCheck, Ctap2Error> {
        // The library leaves it to the interface to stop here.
        if matches!(hint, UiHint::InformExcludedCredentialFound(_)) {
            return Err(Ctap2Error::CredentialExcluded);
        }
        Ok(UserCheck { presence, verification })
    }

    fn is_presence_enabled(&self) -> bool {
        true
    }

    fn is_verification_enabled(&self) -> Option<bool> {
        Some(true)
    }
}

/// One device with room for one passkey.
pub struct Soft {
    prf: Prf,
    key: Mutex<Option<Passkey>>,
    /// Every PRF output given, to look for later where it must not be.
    pub outputs: Mutex<Vec<Vec<u8>>>,
    pub uses: Mutex<u32>,
}

impl Soft {
    pub fn new(prf: Prf) -> Arc<Soft> {
        Arc::new(Soft { prf, key: Mutex::default(), outputs: Mutex::default(), uses: Mutex::default() })
    }

    pub fn provider(self: &Arc<Soft>) -> Arc<dyn PasskeyProvider> {
        self.clone()
    }

    /// Use the passkey for `options`, on a page of `origin`: the whole answer.
    #[allow(dead_code)] // (each test file uses some of this)
    pub fn sign(&self, options: &Value, origin: &str) -> Value {
        self.run(&PasskeyRequest { options: options.to_string(), origin: origin.into(), window: 0 }, false).unwrap()
    }

    /// The whole answer, as a browser gives it (PRF output included).
    fn run(&self, req: &PasskeyRequest, create: bool) -> Result<Value, PasskeyError> {
        *self.uses.lock().unwrap() += 1;
        let web;
        // What Android itself writes when an app asks: the certificate of the app.
        let origin = match req.origin.strip_prefix("android:apk-key-hash:") {
            Some(h) => {
                let cert: Vec<String> = unb64url(h).unwrap().iter().map(|b| format!("{b:02X}")).collect();
                let links = Url::parse("https://localhost/.well-known/assetlinks.json").unwrap();
                Origin::Android(UnverifiedAssetLink::new("app.folio", &cert.join(":"), "localhost", links).unwrap())
            }
            None => {
                web = Url::parse(&req.origin).unwrap();
                Origin::Web(std::borrow::Cow::Borrowed(&web))
            }
        };
        let mut a = Authenticator::new(Aaguid::new_empty(), self.key.lock().unwrap().clone(), Person, AvailableBackend);
        a = match self.prf {
            Prf::No => a,
            Prf::OnUse => a.hmac_secret(HmacSecretConfig::new_with_uv_only()),
            Prf::OnCreate => a.hmac_secret(HmacSecretConfig::new_with_uv_only().enable_on_make_credential()),
        };
        let mut c = Client::new_with_custom_tld_provider(a, AnyDomain, None::<()>).allows_insecure_localhost(true);
        let rt = tokio::runtime::Builder::new_current_thread().build().unwrap();
        let fail = |e: WebauthnError| match e {
            WebauthnError::CredentialNotFound => PasskeyError::Cancelled,
            WebauthnError::AuthenticatorError(c) if c == u8::from(Ctap2Error::CredentialExcluded) => PasskeyError::AlreadyThere,
            e => PasskeyError::Failed(format!("{e:?}")),
        };
        let v = if create {
            let o = serde_json::from_str(&req.options).unwrap();
            serde_json::to_value(rt.block_on(c.register(origin, o, DefaultClientData)).map_err(fail)?).unwrap()
        } else {
            let o = serde_json::from_str(&req.options).unwrap();
            serde_json::to_value(rt.block_on(c.authenticate(origin, o, DefaultClientData)).map_err(fail)?).unwrap()
        };
        *self.key.lock().unwrap() = c.authenticator().store().clone();
        if let Some(o) = output(&v) {
            self.outputs.lock().unwrap().push(o);
        }
        Ok(v)
    }

    fn answer(&self, req: &PasskeyRequest, create: bool) -> Result<PasskeyAnswer, PasskeyError> {
        let mut v = self.run(req, create)?;
        let prf = output(&v).map(|o| PrfOutput::from_slice(&o).unwrap());
        let prf_enabled = v.pointer("/clientExtensionResults/prf/enabled") == Some(&Value::Bool(true));
        v["clientExtensionResults"] = json!({});
        Ok(PasskeyAnswer { id: CredId::parse(v["id"].as_str().unwrap()).unwrap(), credential: v.to_string(), prf_enabled, prf })
    }
}

fn output(v: &Value) -> Option<Vec<u8>> {
    v.pointer("/clientExtensionResults/prf/results/first").and_then(Value::as_str).and_then(unb64url)
}

impl PasskeyProvider for Soft {
    fn create(&self, req: &PasskeyRequest) -> Result<PasskeyAnswer, PasskeyError> {
        self.answer(req, true)
    }

    fn get(&self, req: &PasskeyRequest) -> Result<PasskeyAnswer, PasskeyError> {
        self.answer(req, false)
    }
}

// ------------------------------------------------------------------ HTTP by hand

pub fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().http_status_as_error(false).max_redirects(0).build().new_agent()
}

/// A POST with a CBOR body: status and answer.
pub async fn post(base: &str, path: &str, session: Option<&str>, body: Vec<u8>) -> (u16, Vec<u8>) {
    let (url, session) = (format!("{base}{path}"), session.map(str::to_string));
    tokio::task::spawn_blocking(move || {
        let mut r = agent().post(&url).header("Content-Type", "application/cbor");
        if let Some(s) = session {
            r = r.header("Authorization", &format!("Bearer {s}"));
        }
        let r = r.send(&body[..]).unwrap();
        (r.status().as_u16(), r.into_body().read_to_vec().unwrap())
    })
    .await
    .unwrap()
}

// ------------------------------------------------------------------ the page, without a browser

pub fn split(url: &str) -> (String, Uuid) {
    let (origin, flow) = url.split_once("/auth/desktop?flow=").expect("the page's address");
    (origin.to_string(), flow.parse().unwrap())
}

/// A call of the page's own (JSON).
pub fn page_call(origin: &str, what: &str, body: Value) -> (u16, Value) {
    page_call_from(origin, origin, what, body)
}

pub fn page_call_from(origin: &str, claims: &str, what: &str, body: Value) -> (u16, Value) {
    let r = agent().post(&format!("{origin}/auth/desktop/{what}")).header("Origin", claims).header("Content-Type", "application/json").send(body.to_string()).unwrap();
    let s = r.status().as_u16();
    (s, serde_json::from_str(&r.into_body().read_to_string().unwrap()).unwrap_or(Value::Null))
}

/// What `desktop.js` does up to the redirect, with `soft` as the authenticator (blocking).
pub fn play_page(soft: &Soft, url: &str) -> Result<String, u16> {
    let (origin, flow) = split(url);
    let (s, o) = page_call(&origin, "options", json!({ "flow": flow }));
    if s != 200 {
        return Err(s);
    }
    let create = o.pointer("/options/publicKey/rp").is_some();
    let req = PasskeyRequest { options: o["options"].to_string(), origin: origin.clone(), window: 0 };
    let mut c = soft.run(&req, create).map_err(|_| 0u16)?;
    let id = CredId::parse(c["id"].as_str().unwrap()).unwrap();
    let mut out = output(&c);
    if out.is_none() && c.pointer("/clientExtensionResults/prf/enabled") == Some(&Value::Bool(true)) {
        let options = json!({ "publicKey": { "challenge": b64url(&[0; 32]), "rpId": o.pointer("/options/publicKey/rp/id"), "userVerification": "required",
            "allowCredentials": [{ "type": "public-key", "id": id.as_str() }], "extensions": o.pointer("/options/publicKey/extensions") } });
        out = output(&soft.run(&PasskeyRequest { options: options.to_string(), ..req }, false).map_err(|_| 0u16)?);
    }
    let recipient: [u8; 32] = unb64url(o["recipient"].as_str().unwrap()).unwrap().try_into().unwrap();
    let sealed = out.map(|p| b64url(&prf::seal_relay(&recipient, flow, &id, &PrfOutput::from_slice(&p).unwrap()).unwrap()));
    c["clientExtensionResults"] = json!({});
    let (s, r) = page_call(&origin, "finish", json!({ "flow": flow, "credential": c.to_string(), "sealed_prf": sealed }));
    if s != 200 { Err(s) } else { Ok(r["redirect"].as_str().unwrap().to_string()) }
}

/// Follow the redirect to the app's port, as the browser does, and on to the server's last page.
pub fn go_back(redirect: &str) -> String {
    let r = agent().get(redirect).call().unwrap();
    assert_eq!(r.status().as_u16(), 303, "the app takes it");
    let to = r.headers().get("location").unwrap().to_str().unwrap().to_string();
    let r = agent().get(&to).call().unwrap();
    assert_eq!(r.status().as_u16(), 200);
    r.into_body().read_to_string().unwrap()
}

/// A browser with `soft`: opens the page, uses the passkey and comes back.
pub fn browser(soft: &Arc<Soft>) -> impl Fn(&str) -> anyhow::Result<()> + Send + Sync + use<> {
    let soft = soft.clone();
    move |url| {
        let (soft, url) = (soft.clone(), url.to_string());
        std::thread::spawn(move || {
            assert!(agent().get(&url).call().unwrap().status().is_success());
            let back = play_page(&soft, &url).unwrap_or_else(|e| {
                eprintln!("the page failed: {e}");
                let (origin, flow) = split(&url);
                page_call(&origin, "cancel", json!({ "flow": flow })).1["redirect"].as_str().unwrap().to_string()
            });
            go_back(&back);
        });
        Ok(())
    }
}

// ------------------------------------------------------------------ nothing secret on the server

/// Look for `secrets` (name, bytes) in every file the server keeps, its log included, raw and as text.
pub fn assert_not_stored(dir: &std::path::Path, secrets: &[(&str, Vec<u8>)]) {
    fn files(d: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for e in std::fs::read_dir(d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() { files(&p, out) } else { out.push(p) }
        }
    }
    let mut all = Vec::new();
    files(dir, &mut all);
    let (mut db, mut log) = (false, false);
    for f in all {
        let Ok(content) = std::fs::read(&f) else { continue };
        db |= content.starts_with(b"SQLite format 3");
        log |= find(&content, b"auth: device signed in") || find(&content, b"admin: signed in") || find(&content, b"web: signed in");
        for (name, s) in secrets {
            for form in [s.clone(), hex(s).into_bytes(), hex(s).to_uppercase().into_bytes(), b64url(s).into_bytes(), b64url(s).replace('-', "+").replace('_', "/").into_bytes()] {
                assert!(!find(&content, &form), "{name} is in {}", f.display());
            }
        }
    }
    assert!(db && log, "the database and the log were read (db {db}, log {log})");
}

fn find(hay: &[u8], needle: &[u8]) -> bool {
    let Some(first) = needle.first() else { return false };
    let mut from = 0;
    while let Some(i) = hay[from..].iter().position(|b| b == first) {
        if hay[from + i..].starts_with(needle) {
            return true;
        }
        from += i + 1;
    }
    false
}
