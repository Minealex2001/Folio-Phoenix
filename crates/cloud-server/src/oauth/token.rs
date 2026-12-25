//! What the website's own server calls: tokens, who the person is, and the discovery documents.
//!
//! Tokens are `<kind>.<session>.<turn>.<mac>`, with a MAC of the server's own secret, so that nothing in the
//! database gives one and two renewals at once get the same answer. The `id_token` is signed with ES256; its
//! key comes from the same secret, so it is there after restoring a backup. (OpenID Connect Core, 15.1, asks
//! servers open to any client for RS256 too; ours are registered by hand and read the algorithm from the
//! discovery document.)

use std::sync::Arc;

use axum::Json;
use axum::extract::rejection::FormRejection;
use axum::extract::{Form, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use folio_cloud_proto::ink::DROP;
use folio_cloud_proto::Uuid;
use folio_cloud_proto::crypto::{b64url, ct_eq, hex, unb64url};
use hmac::{KeyInit as _, Mac as _};
use p256::ecdsa::signature::Signer as _;
use p256::ecdsa::{Signature, SigningKey};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

use super::db::{ACCESS_MS, Renewed, WebSession};
use super::{SCOPES, private};
use crate::App;
use crate::db::now_ms;
use crate::http::HttpErr;
use crate::passkey::enabled;
use crate::setup_key::SetupKey;

const ACCESS: &str = "a";
const REFRESH: &str = "r";

fn mac(setup: &SetupKey, what: &str) -> [u8; 32] {
    // Not the text of an email code's HMAC: those start with an address or «web:».
    let mut m = <hmac::Hmac<Sha256>>::new_from_slice(&setup.code_key[..]).expect("HMAC takes any key length");
    m.update(b"folio-cloud/oauth/v1\0");
    m.update(what.as_bytes());
    m.finalize().into_bytes().into()
}

fn signing_key(setup: &SetupKey) -> SigningKey {
    // All but one in 2^32 values are a key.
    (0u8..=255).find_map(|n| SigningKey::from_slice(&mac(setup, &format!("es256:{n}"))).ok()).expect("a P-256 key")
}

fn token(setup: &SetupKey, kind: &str, s: &WebSession) -> String {
    let what = format!("{kind}.{}.{}", s.id.simple(), s.turn);
    format!("{what}.{}", hex(&mac(setup, &what)))
}

/// The session and turn of a token this server made (it may be over).
fn read(setup: &SetupKey, kind: &str, t: &str) -> Option<(Uuid, i64)> {
    let (what, sum) = t.rsplit_once('.')?;
    let mut p = what.split('.');
    let (k, id, turn) = (p.next()?, p.next()?, p.next()?);
    (k == kind && p.next().is_none() && ct_eq(sum.as_bytes(), hex(&mac(setup, what)).as_bytes())).then_some(())?;
    Some((id.parse().ok()?, turn.parse().ok()?))
}

fn jwk(key: &SigningKey) -> Value {
    let p = key.verifying_key().to_sec1_point(false);
    let (x, y) = (b64url(p.x().expect("not the identity")), b64url(p.y().expect("uncompressed")));
    // RFC 7638: the key's own thumbprint names it.
    let kid = b64url(&Sha256::digest(format!(r#"{{"crv":"P-256","kty":"EC","x":"{x}","y":"{y}"}}"#).as_bytes()));
    json!({ "kty": "EC", "crv": "P-256", "alg": "ES256", "use": "sig", "kid": kid, "x": x, "y": y })
}

fn sign(setup: &SetupKey, claims: &Value) -> String {
    let key = signing_key(setup);
    let head = json!({ "alg": "ES256", "typ": "JWT", "kid": jwk(&key)["kid"] });
    let t = format!("{}.{}", b64url(head.to_string().as_bytes()), b64url(claims.to_string().as_bytes()));
    let s: Signature = key.sign(t.as_bytes());
    format!("{t}.{}", b64url(&s.to_bytes()))
}

// ------------------------------------------------------------------ errors

/// An error as OAuth writes it (RFC 6749, 5.2).
pub struct OAuthErr(StatusCode, &'static str, &'static str);

fn bad(code: &'static str, why: &'static str) -> OAuthErr {
    OAuthErr(StatusCode::BAD_REQUEST, code, why)
}

impl IntoResponse for OAuthErr {
    fn into_response(self) -> Response {
        let mut r = private((self.0, Json(json!({ "error": self.1, "error_description": self.2 }))));
        if self.0 == StatusCode::UNAUTHORIZED {
            r.headers_mut().insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Basic realm=\"folio-cloud\""));
        }
        r
    }
}

impl From<anyhow::Error> for OAuthErr {
    fn from(e: anyhow::Error) -> OAuthErr {
        let _ = HttpErr::from(e); // (it writes the log)
        OAuthErr(StatusCode::INTERNAL_SERVER_ERROR, "server_error", "server error")
    }
}

impl From<HttpErr> for OAuthErr {
    fn from(e: HttpErr) -> OAuthErr {
        OAuthErr(e.0, "temporarily_unavailable", "this server has no public address set")
    }
}

/// An error of the website's API (docs/FOLIO_CLOUD_WEB.md, 5).
pub struct ApiErr(pub(crate) StatusCode, pub(crate) &'static str, pub(crate) &'static str);

impl IntoResponse for ApiErr {
    fn into_response(self) -> Response {
        let mut r = private((self.0, Json(json!({ "error": { "code": self.1, "message": self.2 } }))));
        let auth = match self.1 {
            "invalid_token" => "Bearer error=\"invalid_token\"",
            "insufficient_scope" => "Bearer error=\"insufficient_scope\"",
            "rate_limited" => {
                r.headers_mut().insert(header::RETRY_AFTER, HeaderValue::from_static("600"));
                return r;
            }
            _ => return r,
        };
        r.headers_mut().insert(header::WWW_AUTHENTICATE, HeaderValue::from_static(auth));
        r
    }
}

impl From<anyhow::Error> for ApiErr {
    fn from(e: anyhow::Error) -> ApiErr {
        let _ = HttpErr::from(e); // (it writes the log)
        ApiErr(StatusCode::INTERNAL_SERVER_ERROR, "unavailable", "server error")
    }
}

// ------------------------------------------------------------------ tokens

#[derive(Deserialize)]
pub struct TokenForm {
    grant_type: Option<String>,
    code: Option<String>,
    redirect_uri: Option<String>,
    code_verifier: Option<String>,
    refresh_token: Option<String>,
    token: Option<String>,
    client_id: Option<String>,
    client_secret: Option<String>,
}

type Sent = Result<Form<TokenForm>, FormRejection>;

fn form(f: Sent) -> Result<TokenForm, OAuthErr> {
    f.map(|f| f.0).map_err(|_| bad("invalid_request", "a form with each parameter once is expected"))
}

/// The id and secret of `Authorization: Basic` (hexadecimal, so there is nothing to unescape).
fn basic(headers: &HeaderMap) -> Option<(String, String)> {
    let v = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, v) = v.split_once(' ')?;
    let v = scheme.eq_ignore_ascii_case("basic").then(|| v.trim().trim_end_matches('=').replace('+', "-").replace('/', "_"))?;
    let t = String::from_utf8(unb64url(&v)?).ok()?;
    t.split_once(':').map(|(a, b)| (a.to_string(), b.to_string()))
}

/// Which website calls, once it has shown its secret.
async fn client(app: &Arc<App>, headers: &HeaderMap, f: &TokenForm) -> Result<String, OAuthErr> {
    let refused = OAuthErr(StatusCode::UNAUTHORIZED, "invalid_client", "unknown client or wrong secret");
    let (id, secret) = match (headers.contains_key(header::AUTHORIZATION), &f.client_secret) {
        (true, Some(_)) => return Err(bad("invalid_request", "one way of authenticating, not two")),
        (true, None) => basic(headers).ok_or(refused)?,
        (false, Some(s)) => (f.client_id.clone().ok_or_else(|| bad("invalid_request", "client_id is missing"))?, s.clone()),
        (false, None) => return Err(refused),
    };
    let i2 = id.clone();
    if f.client_id.as_ref().is_some_and(|c| *c != id) || !app.db(move |db| db.web_client_secret(&i2, &secret)).await? {
        folio_log::warn("web: a client was refused", &[]);
        return Err(OAuthErr(StatusCode::UNAUTHORIZED, "invalid_client", "unknown client or wrong secret"));
    }
    Ok(id)
}

fn answer(app: &App, s: &WebSession, id_token: Option<String>) -> Response {
    let mut v = json!({
        "access_token": token(&app.setup, ACCESS, s),
        "token_type": "Bearer",
        "expires_in": ACCESS_MS / 1000,
        "refresh_token": token(&app.setup, REFRESH, s),
        "scope": s.scope,
    });
    if let Some(t) = id_token {
        v["id_token"] = t.into();
    }
    private(Json(v))
}

pub async fn exchange(State(app): State<Arc<App>>, headers: HeaderMap, f: Sent) -> Result<Response, OAuthErr> {
    let issuer = enabled(&app)?.origin.clone();
    let f = form(f)?;
    let client = client(&app, &headers, &f).await?;
    match f.grant_type.as_deref() {
        Some("authorization_code") => {
            let (Some(code), Some(back), Some(verifier)) = (f.code, f.redirect_uri, f.code_verifier) else {
                return Err(bad("invalid_request", "code, redirect_uri and code_verifier are needed"));
            };
            let no = || bad("invalid_grant", "the code is wrong, spent or expired");
            let given = match app.web.spend(&code, &client) {
                Ok(g) => g,
                Err(spent) => {
                    if let Some(session) = spent {
                        // Used twice: one of the two is not the website.
                        folio_log::warn("web: a code was used twice; its session ends", &[]);
                        app.db(move |db| db.end_web_session(session, &client)).await?;
                    }
                    return Err(no());
                }
            };
            let challenge: [u8; 32] = Sha256::digest(verifier.as_bytes()).into();
            if given.redirect_uri != back || !ct_eq(&challenge, &given.challenge) {
                return Err(no());
            }
            let (c, scope, account, session) = (client.clone(), given.scope.clone(), given.account, given.session);
            let made = app
                .db(move |db| {
                    if db.is_suspended(account)? {
                        return Ok(None);
                    }
                    let Some(email) = db.email_of(account)? else { return Ok(None) };
                    Ok(Some((db.new_web_session(session, &c, account, &scope)?, email)))
                })
                .await?;
            let (s, email) = made.ok_or_else(no)?;
            let now = now_ms() / 1000;
            let mut claims = json!({ "iss": issuer, "sub": account, "aud": client, "iat": now, "exp": now + ACCESS_MS / 1000, "auth_time": given.auth_time });
            if has(&s, "email") {
                claims["email"] = email.into();
                claims["email_verified"] = true.into();
            }
            if let Some(n) = given.nonce {
                claims["nonce"] = n.into();
            }
            folio_log::info("web: signed in", &[("account", folio_log::text(account.to_string()))]);
            Ok(answer(&app, &s, Some(sign(&app.setup, &claims))))
        }
        Some("refresh_token") => {
            let t = f.refresh_token.ok_or_else(|| bad("invalid_request", "refresh_token is missing"))?;
            let no = || bad("invalid_grant", "the refresh token is wrong, spent or expired");
            let (id, turn) = read(&app.setup, REFRESH, &t).ok_or_else(no)?;
            match app.db(move |db| db.renew_web_session(id, turn, &client)).await? {
                Renewed::Yes(s) => Ok(answer(&app, &s, None)),
                Renewed::No => Err(no()),
                Renewed::Stolen => {
                    folio_log::warn("web: a spent refresh token came back; its session ends", &[]);
                    Err(no())
                }
            }
        }
        Some(_) => Err(bad("unsupported_grant_type", "authorization_code or refresh_token")),
        None => Err(bad("invalid_request", "grant_type is missing")),
    }
}

/// Signing out of the website (RFC 7009): either token ends the session. The answer never says whether there was one.
pub async fn revoke(State(app): State<Arc<App>>, headers: HeaderMap, f: Sent) -> Result<Response, OAuthErr> {
    let f = form(f)?;
    let client = client(&app, &headers, &f).await?;
    let t = f.token.ok_or_else(|| bad("invalid_request", "token is missing"))?;
    if let Some((id, _)) = read(&app.setup, REFRESH, &t).or_else(|| read(&app.setup, ACCESS, &t)) {
        app.db(move |db| db.end_web_session(id, &client)).await?;
    }
    Ok(private(StatusCode::OK))
}

// ------------------------------------------------------------------ with the access token

fn has(s: &WebSession, scope: &str) -> bool {
    s.scope.split(' ').any(|x| x == scope)
}

/// Whose access token it is, if it reaches `scope`. A device's session is not one, nor the other way round.
pub(crate) async fn caller(app: &Arc<App>, headers: &HeaderMap, scope: &str) -> Result<WebSession, ApiErr> {
    let t = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer "));
    let s = match t.and_then(|t| read(&app.setup, ACCESS, t)) {
        Some((id, turn)) => app.db(move |db| db.web_access(id, turn)).await?,
        None => None,
    };
    let s = s.ok_or(ApiErr(StatusCode::UNAUTHORIZED, "invalid_token", "missing, wrong or expired access token"))?;
    if !has(&s, scope) {
        return Err(ApiErr(StatusCode::FORBIDDEN, "insufficient_scope", "the token does not reach this"));
    }
    Ok(s)
}

pub async fn userinfo(State(app): State<Arc<App>>, headers: HeaderMap) -> Result<Response, ApiErr> {
    let s = caller(&app, &headers, "openid").await?;
    let mut v = json!({ "sub": s.account });
    if has(&s, "email") {
        if let Some(e) = app.db(move |db| db.email_of(s.account)).await? {
            v["email"] = e.into();
            v["email_verified"] = true.into();
        }
    }
    Ok(private(Json(v)))
}

/// `GET /web/v1/account`.
pub async fn account(State(app): State<Arc<App>>, headers: HeaderMap) -> Result<Response, ApiErr> {
    let s = caller(&app, &headers, "account:read").await?;
    let (id, quota, a) = (s.account, app.cfg.quota_bytes, app.clone());
    let (space, ready, leaving, pays, ink) = app.db(move |db| Ok((db.space(id, quota)?, db.account_ready(id)?, db.leaving_at(id)?, crate::billing::web::account_plan(&a, db, id)?, if db.ink_setup()?.on { Some(db.ink_of(id)?) } else { None }))).await?;
    let space = space.ok_or(ApiErr(StatusCode::UNAUTHORIZED, "invalid_token", "the account is gone"))?;
    let mut v = json!({
        "id": id,
        "email": space.email,
        "state": if ready { "ready" } else { "new" },
        "space": { "used_bytes": space.used_bytes, "quota_bytes": space.quota_bytes },
        "deletes_ms": leaving,
        // In whole drops; `null`: there is no Quill Cloud here.
        "ink": ink.map(|i| json!({ "month": i.month / DROP, "month_left": i.month_left / DROP, "bought": i.bought / DROP, "renews_ms": i.renews_ms })),
    });
    for (k, x) in pays.as_object().into_iter().flatten() {
        v[k] = x.clone();
    }
    Ok(private(Json(v)))
}

// ------------------------------------------------------------------ discovery

pub async fn discovery(State(app): State<Arc<App>>) -> Result<Response, HttpErr> {
    let o = &enabled(&app)?.origin;
    Ok(Json(json!({
        "issuer": o,
        "authorization_endpoint": format!("{o}/oauth/authorize"),
        "token_endpoint": format!("{o}/oauth/token"),
        "userinfo_endpoint": format!("{o}/oauth/userinfo"),
        "revocation_endpoint": format!("{o}/oauth/revoke"),
        "jwks_uri": format!("{o}/oauth/jwks"),
        "scopes_supported": SCOPES,
        "response_types_supported": ["code"],
        "response_modes_supported": ["query"],
        "grant_types_supported": ["authorization_code", "refresh_token"],
        "subject_types_supported": ["public"],
        "id_token_signing_alg_values_supported": ["ES256"],
        "token_endpoint_auth_methods_supported": ["client_secret_basic", "client_secret_post"],
        "revocation_endpoint_auth_methods_supported": ["client_secret_basic", "client_secret_post"],
        "code_challenge_methods_supported": ["S256"],
        "claims_supported": ["iss", "sub", "aud", "exp", "iat", "auth_time", "nonce", "email", "email_verified"],
        "ui_locales_supported": ["es", "en"],
        "request_parameter_supported": false,
        "request_uri_parameter_supported": false,
        "authorization_response_iss_parameter_supported": true,
    }))
    .into_response())
}

pub async fn jwks(State(app): State<Arc<App>>) -> Response {
    Json(json!({ "keys": [jwk(&signing_key(&app.setup))] })).into_response()
}
