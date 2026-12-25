//! `GET /metrics` in Prometheus' text format, on its own address (`--metrics-listen`, off unless given): it is
//! for the internal network. Counts and sizes only: no account, notebook, device or address.
//! Format: <https://prometheus.io/docs/instrumenting/exposition_formats/>.

use std::fmt::Write as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;

use crate::App;

/// Since the server started.
#[derive(Default)]
pub struct Metrics {
    batches: AtomicU64,
    batch_bytes: AtomicU64,
    sent: AtomicU64,
    refused: AtomicU64,
    errors: AtomicU64,
}

impl Metrics {
    pub(crate) fn stored(&self, bytes: usize) {
        self.batches.fetch_add(1, Ordering::Relaxed);
        self.batch_bytes.fetch_add(bytes as u64, Ordering::Relaxed);
    }

    pub(crate) fn sent(&self) {
        self.sent.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn refused(&self) {
        self.refused.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn error(&self) {
        self.errors.fetch_add(1, Ordering::Relaxed);
    }
}

pub(crate) fn router(app: Arc<App>) -> axum::Router {
    axum::Router::new().route("/metrics", get(metrics)).with_state(app)
}

async fn metrics(State(app): State<Arc<App>>) -> Response {
    let counts = match app.db(|db| Ok((db.live_counts()?, db.stored()?))).await {
        Ok(v) => v,
        Err(e) => {
            folio_log::error("cloud: the metrics could not be read", &[("error", folio_log::err(&e))]);
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
    };
    let ((accounts, notebooks), stored) = counts;
    let m = &app.metrics;
    let n = |a: &AtomicU64| a.load(Ordering::Relaxed);
    let mut out = String::new();
    for (name, kind, help, v) in [
        ("connections", "gauge", "Devices connected.", app.connections()),
        ("accounts", "gauge", "Accounts.", accounts),
        ("notebooks", "gauge", "Notebooks.", notebooks),
        ("notebook_bytes", "gauge", "Bytes stored of notebooks, without attachments.", stored.notebooks),
        ("attachment_bytes", "gauge", "Bytes stored of attachments.", stored.attachments),
        ("resident_memory_bytes", "gauge", "Memory of the process.", memory_stats::memory_stats().map_or(0, |m| m.physical_mem as u64)),
        ("batches_stored_total", "counter", "Batches stored.", n(&m.batches)),
        ("batch_bytes_total", "counter", "Bytes of the batches stored.", n(&m.batch_bytes)),
        ("batches_sent_total", "counter", "Batches sent to devices.", n(&m.sent)),
        ("batches_refused_total", "counter", "Batches refused.", n(&m.refused)),
        ("errors_total", "counter", "Requests that failed inside the server or were too large.", n(&m.errors)),
    ] {
        let _ = write!(out, "# HELP folio_cloud_{name} {help}\n# TYPE folio_cloud_{name} {kind}\nfolio_cloud_{name} {v}\n");
    }
    ([(header::CONTENT_TYPE, "text/plain; version=0.0.4; charset=utf-8")], out).into_response()
}
