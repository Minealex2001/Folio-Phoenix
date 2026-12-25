//! A provider of models that is not one: it speaks Chat Completions, and what it does is the name of the model asked for.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::Body;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde_json::{Value, json};

#[derive(Default)]
pub struct Heard {
    pub key: String,
    pub body: Value,
}

pub struct Model {
    pub url: String,
    heard: Arc<Mutex<Vec<Heard>>>,
}

impl Model {
    pub async fn start() -> Model {
        let heard: Arc<Mutex<Vec<Heard>>> = Default::default();
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/v1", l.local_addr().unwrap());
        let (h, h2, h3) = (heard.clone(), heard.clone(), heard.clone());
        let app = axum::Router::new()
            .route("/v1/models", get(|headers: HeaderMap| async move {
                if bearer(&headers) == "bad-key-0001" { StatusCode::UNAUTHORIZED.into_response() } else { axum::Json(json!({ "data": [{ "id": "small" }, { "id": "large" }] })).into_response() }
            }))
            .route("/v1/chat/completions", post(move |headers: HeaderMap, axum::Json(body): axum::Json<Value>| async move {
                let model = body["model"].as_str().unwrap().to_string();
                let key = bearer(&headers);
                let bad = key.starts_with("bad-key");
                // As some do: what it refuses, it repeats.
                let echo = format!("cannot answer {body}");
                h.lock().unwrap().push(Heard { key, body });
                if bad {
                    return (StatusCode::UNAUTHORIZED, echo).into_response();
                }
                answer(&model, echo)
            }))
            // What it is told goes back, as text: that must not stay either.
            .route("/v1/audio/transcriptions", post(move |headers: HeaderMap, body: axum::body::Bytes| async move {
                let body = String::from_utf8_lossy(&body).into_owned();
                let model = body.split("name=\"model\"\r\n\r\n").nth(1).and_then(|m| m.split("\r\n").next()).unwrap().to_string();
                h2.lock().unwrap().push(Heard { key: bearer(&headers), body: Value::from(body.clone()) });
                if model == "slow" {
                    tokio::time::sleep(Duration::from_secs(30)).await;
                }
                if model == "down" {
                    return (StatusCode::INTERNAL_SERVER_ERROR, body).into_response();
                }
                let said = "my grandmother's recipe for quince";
                axum::Json(json!({ "text": said, "segments": [{ "start": 0.5, "end": 2.0, "text": said, "speaker_id": "speaker_1" }], "usage": { "prompt_audio_seconds": if model == "longer" { 120 } else { 1 } } })).into_response()
            }))
            .route("/v1/images/generations", post(move |headers: HeaderMap, axum::Json(body): axum::Json<Value>| async move {
                let model = body["model"].as_str().unwrap().to_string();
                let echo = body.to_string();
                h3.lock().unwrap().push(Heard { key: bearer(&headers), body });
                if model == "slow" {
                    tokio::time::sleep(Duration::from_secs(30)).await;
                }
                if model == "prude" { (StatusCode::BAD_REQUEST, echo).into_response() } else { axum::Json(json!({ "data": [{ "b64_json": "iVBORw0KGgo=" }] })).into_response() }
            }))
            .layer(axum::extract::DefaultBodyLimit::disable());
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        Model { url, heard }
    }

    /// What it was asked since the last time.
    pub fn heard(&self) -> Vec<Heard> {
        std::mem::take(&mut *self.heard.lock().unwrap())
    }
}

fn bearer(h: &HeaderMap) -> String {
    h.get("authorization").and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer ")).unwrap_or_default().to_string()
}

fn word(t: &str) -> String {
    format!("data: {}\n\n", json!({ "choices": [{ "delta": { "content": t } }] }))
}

fn answer(model: &str, echo: String) -> Response {
    let sse = |b: Body| ([("content-type", "text/event-stream")], b).into_response();
    let end = |why: &str| format!("data: {}\n\ndata: {}\n\ndata: [DONE]\n\n", json!({ "choices": [{ "delta": {}, "finish_reason": why }] }), json!({ "choices": [], "usage": { "prompt_tokens": 1000, "completion_tokens": 100, "prompt_tokens_details": { "cached_tokens": 400 } } }));
    match model {
        "down" => (StatusCode::INTERNAL_SERVER_ERROR, echo).into_response(),
        "full" => (StatusCode::TOO_MANY_REQUESTS, echo).into_response(),
        "cut" => sse(Body::from(word("half a"))),
        "tool" => sse(Body::from(format!("data: {}\n\n{}", json!({ "choices": [{ "delta": { "tool_calls": [{ "index": 0, "id": "c1", "function": { "name": "search", "arguments": "{\"q\":\"folio\"}" } }] } }] }), end("tool_calls")))),
        "endless" => sse(Body::from_stream(futures_util::stream::unfold(0, |n| async move {
            tokio::time::sleep(Duration::from_millis(20)).await;
            Some((Ok::<_, std::convert::Infallible>(word("and on ")), n + 1))
        }))),
        m => sse(Body::from(format!("{}{}{}", word("I am "), word(m), end("stop")))),
    }
}
