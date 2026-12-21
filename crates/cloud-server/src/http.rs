//! The HTTP API (docs/PLAN_FOLIO_CLOUD.md 7.5), C2 subset:
//!
//! | Route | |
//! |---|---|
//! | `GET /status` | service status (JSON) |
//! | `GET /ws` | the device's WebSocket (`ws.rs`) |
//! | `POST /notebooks` | `{ "id": … }`: register a notebook, the caller as owner (JSON) |
//! | `GET /notebooks` | the caller's notebooks with role and head (JSON) |
//! | `GET /notebooks/{id}/roster` | members and their devices' public keys (CBOR) |
//! | `GET /notebooks/{id}/batches?after=N&limit=M` | polling fallback (CBOR [`BatchPage`]) |
//! | `PUT/GET /notebooks/{id}/snapshots/{doc_key}` | the latest sealed snapshot of a document |
//! | `PUT/GET /blobs/{notebook}/{blob}` | sealed attachments |
//! | `POST /dev/login`, `POST /dev/notebooks/{id}/members` | only with `--dev` |
//!
//! Every route but `/status` and `/dev/login` needs `Authorization: Bearer <session>`. Errors are
//! JSON [`ApiError`] with the typed refusal when there is one.

use std::sync::Arc;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Query, State, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use folio_cloud_proto::wire::{self, ApiError, BatchPage, DevAddMember, DevLogin, DevSession, Reject, Status};
use folio_cloud_proto::{Kind, Uuid};
use serde::Deserialize;

use crate::App;
use crate::db::Authed;
use crate::hub::Fwd;

pub struct HttpErr(StatusCode, ApiError);

impl IntoResponse for HttpErr {
    fn into_response(self) -> Response {
        (self.0, axum::Json(self.1)).into_response()
    }
}

impl From<Reject> for HttpErr {
    fn from(r: Reject) -> HttpErr {
        let status = match &r {
            Reject::TooLarge { .. } => StatusCode::PAYLOAD_TOO_LARGE,
            Reject::RateLimited { .. } => StatusCode::TOO_MANY_REQUESTS,
            Reject::QuotaExceeded { .. } => StatusCode::INSUFFICIENT_STORAGE,
            Reject::NotMember | Reject::ReadOnly | Reject::WrongDevice | Reject::BadSignature => StatusCode::FORBIDDEN,
            Reject::UnknownNotebook => StatusCode::NOT_FOUND,
            Reject::BadHeader { .. } | Reject::WrongEpoch { .. } => StatusCode::BAD_REQUEST,
            Reject::CounterReplay { .. } | Reject::StaleSnapshot { .. } => StatusCode::CONFLICT,
            Reject::Internal => StatusCode::INTERNAL_SERVER_ERROR,
        };
        HttpErr(status, ApiError { message: r.to_string(), reject: Some(r) })
    }
}

impl From<anyhow::Error> for HttpErr {
    fn from(e: anyhow::Error) -> HttpErr {
        folio_log::error("cloud: request failed", &[("error", folio_log::err(&e))]);
        HttpErr(StatusCode::INTERNAL_SERVER_ERROR, ApiError { reject: Some(Reject::Internal), message: "server error".into() })
    }
}

fn plain(status: StatusCode, message: &str) -> HttpErr {
    HttpErr(status, ApiError { reject: None, message: message.into() })
}

fn cbor(bytes: Vec<u8>) -> Response {
    ([(header::CONTENT_TYPE, "application/cbor")], bytes).into_response()
}

fn octets(bytes: Vec<u8>) -> Response {
    ([(header::CONTENT_TYPE, "application/octet-stream")], bytes).into_response()
}

type Res = Result<Response, HttpErr>;

pub fn router(app: Arc<App>) -> Router {
    let limit = app.cfg.max_snapshot_bytes.max(app.cfg.max_blob_bytes) as usize + 64 * 1024;
    let mut r = Router::new()
        .route("/status", get(status))
        .route("/ws", get(ws))
        .route("/notebooks", post(create_notebook).get(list_notebooks))
        .route("/notebooks/{id}/roster", get(roster))
        .route("/notebooks/{id}/batches", get(batches))
        .route("/notebooks/{id}/snapshots/{doc_key}", put(put_snapshot).get(get_snapshot))
        .route("/blobs/{notebook}/{blob}", put(put_blob).get(get_blob));
    if app.cfg.dev {
        r = r.route("/dev/login", post(dev_login)).route("/dev/notebooks/{id}/members", post(dev_add_member));
    }
    r.layer(DefaultBodyLimit::max(limit)).with_state(app)
}

pub(crate) async fn auth(app: &Arc<App>, headers: &HeaderMap) -> Result<Authed, HttpErr> {
    let token = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .ok_or_else(|| plain(StatusCode::UNAUTHORIZED, "missing session"))?
        .to_string();
    app.db(move |db| db.session(&token)).await?.ok_or_else(|| plain(StatusCode::UNAUTHORIZED, "unknown or expired session"))
}

async fn status(State(app): State<Arc<App>>) -> Response {
    axum::Json(Status {
        service: "folio-cloud".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        proto_major: wire::PROTO_MAJOR,
        proto_minor: wire::PROTO_MINOR,
        dev: app.cfg.dev,
        connections: app.connections(),
        rss_bytes: memory_stats::memory_stats().map(|m| m.physical_mem as u64),
    })
    .into_response()
}

async fn ws(State(app): State<Arc<App>>, up: WebSocketUpgrade) -> Response {
    let max = app.cfg.max_batch_bytes as usize + 64 * 1024;
    up.max_message_size(max).max_frame_size(max).on_upgrade(move |socket| crate::ws::run(app, socket))
}

#[derive(Deserialize)]
struct CreateNotebook {
    id: Uuid,
}

async fn create_notebook(State(app): State<Arc<App>>, headers: HeaderMap, axum::Json(req): axum::Json<CreateNotebook>) -> Res {
    let who = auth(&app, &headers).await?;
    let ok = app.db(move |db| db.create_notebook(req.id, who.account)).await?;
    if !ok {
        return Err(plain(StatusCode::CONFLICT, "notebook id taken"));
    }
    folio_log::info("cloud: notebook registered", &[("notebook", folio_log::text(req.id.to_string()))]);
    Ok(StatusCode::OK.into_response())
}

async fn list_notebooks(State(app): State<Arc<App>>, headers: HeaderMap) -> Res {
    let who = auth(&app, &headers).await?;
    let v = app.db(move |db| db.notebooks_of(who.account)).await?;
    let out: Vec<serde_json::Value> = v.into_iter().map(|(id, role, head)| serde_json::json!({ "id": id, "role": role, "head": head })).collect();
    Ok(axum::Json(out).into_response())
}

async fn roster(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<Uuid>) -> Res {
    let who = auth(&app, &headers).await?;
    let r = app
        .db(move |db| {
            if let Err(r) = crate::check_member(db, id, who.account) {
                return Ok(Err(r));
            }
            Ok(Ok(db.roster(id)?))
        })
        .await??;
    Ok(cbor(wire::encode(&r.ok_or(Reject::UnknownNotebook)?)))
}

#[derive(Deserialize)]
struct After {
    after: Option<u64>,
    limit: Option<usize>,
}

async fn batches(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<Uuid>, Query(q): Query<After>) -> Res {
    let who = auth(&app, &headers).await?;
    let after = q.after.unwrap_or(0);
    let limit = q.limit.unwrap_or(500).clamp(1, 2000);
    let page = app
        .db(move |db| {
            if let Err(r) = crate::check_member(db, id, who.account) {
                return Ok(Err(r));
            }
            let nb = db.notebook(id)?.unwrap_or_default();
            Ok(Ok(BatchPage { batches: db.batches_after(id, after, limit)?, head: nb.head, compacted_upto: nb.compacted_upto }))
        })
        .await??;
    Ok(cbor(wire::encode(&page)))
}

fn valid_doc_key(k: &str) -> bool {
    !k.is_empty() && k.len() <= 128 && k.bytes().all(|b| b.is_ascii_alphanumeric() || b"*:_-".contains(&b))
}

/// A short hex key for a document key in the blob store.
fn doc_key_hex(k: &str) -> String {
    use sha2::Digest as _;
    sha2::Sha256::digest(k.as_bytes())[..8].iter().map(|b| format!("{b:02x}")).collect()
}

async fn put_snapshot(State(app): State<Arc<App>>, headers: HeaderMap, Path((id, doc_key)): Path<(Uuid, String)>, body: Bytes) -> Res {
    let who = auth(&app, &headers).await?;
    if !valid_doc_key(&doc_key) {
        return Err(plain(StatusCode::BAD_REQUEST, "invalid document key"));
    }
    let app2 = app.clone();
    let len = body.len() as u64;
    let res = app
        .db(move |db| {
            let (h, nb) = match crate::check_sealed(db, &app2.cfg, &who, id, Kind::Snapshot, Some(doc_key.as_bytes()), &body, app2.cfg.max_snapshot_bytes) {
                Ok(v) => v,
                Err(r) => return Ok(Err(r)),
            };
            if h.counter > nb.head {
                return Ok(Err(Reject::BadHeader { detail: format!("snapshot covers up to {} but the notebook is at {}", h.counter, nb.head) }));
            }
            if let Some((stored, _, _)) = db.snapshot(id, &doc_key)? {
                if h.counter < stored {
                    return Ok(Err(Reject::StaleSnapshot { stored_upto: stored }));
                }
            }
            let key = format!("snap/{id}/{}-{}", doc_key_hex(&doc_key), Uuid::new_v4().simple());
            app2.blobs.put(&key, &body)?;
            let old = db.put_snapshot(id, &doc_key, h.counter, &key, len)?;
            if let Some(old) = old {
                app2.blobs.delete(&old)?;
            }
            Ok(Ok(h.counter))
        })
        .await??;
    folio_log::info("cloud: snapshot stored", &[("notebook", folio_log::text(id.to_string())), ("upto", (res as i64).into()), ("bytes", len.into())]);
    Ok(StatusCode::OK.into_response())
}

async fn get_snapshot(State(app): State<Arc<App>>, headers: HeaderMap, Path((id, doc_key)): Path<(Uuid, String)>) -> Res {
    let who = auth(&app, &headers).await?;
    let app2 = app.clone();
    let got = app
        .db(move |db| {
            if let Err(r) = crate::check_member(db, id, who.account) {
                return Ok(Err(r));
            }
            let Some((_, key, _)) = db.snapshot(id, &doc_key)? else { return Ok(Ok(None)) };
            Ok(Ok(app2.blobs.get(&key)?))
        })
        .await??;
    match got {
        Some(b) => Ok(octets(b)),
        None => Err(plain(StatusCode::NOT_FOUND, "no snapshot")),
    }
}

async fn put_blob(State(app): State<Arc<App>>, headers: HeaderMap, Path((id, blob)): Path<(Uuid, String)>, body: Bytes) -> Res {
    let who = auth(&app, &headers).await?;
    if !folio_cloud_proto::keys::is_blob_id(&blob) {
        return Err(plain(StatusCode::BAD_REQUEST, "invalid blob id"));
    }
    let app2 = app.clone();
    let len = body.len() as u64;
    let created = app
        .db(move |db| {
            if let Err(r) = crate::check_sealed(db, &app2.cfg, &who, id, Kind::Attachment, Some(blob.as_bytes()), &body, app2.cfg.max_blob_bytes) {
                return Ok(Err(r));
            }
            if db.has_blob(id, &blob)? {
                return Ok(Ok(false));
            }
            app2.blobs.put(&format!("blob/{id}/{blob}"), &body)?;
            db.put_blob(id, &blob, len)?;
            Ok(Ok(true))
        })
        .await??;
    if created {
        folio_log::info("cloud: attachment stored", &[("notebook", folio_log::text(id.to_string())), ("bytes", len.into())]);
    }
    Ok(StatusCode::OK.into_response())
}

async fn get_blob(State(app): State<Arc<App>>, headers: HeaderMap, Path((id, blob)): Path<(Uuid, String)>) -> Res {
    let who = auth(&app, &headers).await?;
    if !folio_cloud_proto::keys::is_blob_id(&blob) {
        return Err(plain(StatusCode::BAD_REQUEST, "invalid blob id"));
    }
    let app2 = app.clone();
    let got = app
        .db(move |db| {
            if let Err(r) = crate::check_member(db, id, who.account) {
                return Ok(Err(r));
            }
            if !db.has_blob(id, &blob)? {
                return Ok(Ok(None));
            }
            Ok(Ok(app2.blobs.get(&format!("blob/{id}/{blob}"))?))
        })
        .await??;
    match got {
        Some(b) => Ok(octets(b)),
        None => Err(plain(StatusCode::NOT_FOUND, "no such attachment")),
    }
}

fn hex32(s: &str) -> Option<[u8; 32]> {
    if s.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(s.get(i * 2..i * 2 + 2)?, 16).ok()?;
    }
    Some(out)
}

fn normalize_email(e: &str) -> Option<String> {
    let e = e.trim().to_lowercase();
    (e.len() <= 254 && e.contains('@') && !e.starts_with('@') && !e.ends_with('@')).then_some(e)
}

async fn dev_login(State(app): State<Arc<App>>, axum::Json(req): axum::Json<DevLogin>) -> Res {
    let email = normalize_email(&req.email).ok_or_else(|| plain(StatusCode::BAD_REQUEST, "invalid email"))?;
    let key = hex32(&req.public_key).ok_or_else(|| plain(StatusCode::BAD_REQUEST, "invalid public key"))?;
    let label: String = req.label.chars().take(64).collect();
    let device = req.device;
    let (session, account, notebooks) = app
        .db(move |db| {
            let (account, _) = db.account_for_email(&email)?;
            if !db.register_device(account, device, &key, &label)? {
                return Ok(Err(plain(StatusCode::CONFLICT, "device id belongs to another account or key")));
            }
            Ok(Ok((db.new_session(device)?, account, db.notebook_ids_of(account)?)))
        })
        .await??;
    folio_log::info("cloud: dev login", &[("account", folio_log::text(account.to_string())), ("device", folio_log::text(device.to_string()))]);
    // A new device of a member: its key goes into the roster of the account's notebooks.
    for nb in notebooks {
        app.hub.forward(nb, 0, Fwd::MemberChanged { notebook: nb });
    }
    Ok(axum::Json(DevSession { account, device, session }).into_response())
}

async fn dev_add_member(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<Uuid>, axum::Json(req): axum::Json<DevAddMember>) -> Res {
    let who = auth(&app, &headers).await?;
    let email = normalize_email(&req.email).ok_or_else(|| plain(StatusCode::BAD_REQUEST, "invalid email"))?;
    let role = req.role;
    app.db(move |db| {
        match crate::check_member(db, id, who.account) {
            Err(r) => return Ok(Err(HttpErr::from(r))),
            Ok(r) if r != wire::Role::Owner => return Ok(Err(plain(StatusCode::FORBIDDEN, "only the owner adds members"))),
            Ok(_) => {}
        }
        let Some(account) = db.account_by_email(&email)? else { return Ok(Err(plain(StatusCode::NOT_FOUND, "no account with that email"))) };
        if !db.set_member(id, account, role)? {
            return Ok(Err(plain(StatusCode::BAD_REQUEST, "the owner's role does not change here")));
        }
        Ok(Ok(()))
    })
    .await??;
    app.hub.forward(id, 0, Fwd::MemberChanged { notebook: id });
    Ok(StatusCode::OK.into_response())
}
