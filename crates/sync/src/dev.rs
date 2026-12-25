//! For development and tests: the sign-in code of a server started with `--dev`, which keeps it instead of
//! mailing it. Everything else is the real account system (`account.rs`).

use anyhow::{Context, Result};
use folio_cloud_proto::api::DevCode;

use crate::account;
use crate::transport::WsTransport;

/// The last code the dev server "mailed" to `email` (`GET /dev/last-code`; a real server has no such route).
pub async fn last_code(base: &str, email: &str) -> Result<String> {
    let path = format!("/dev/last-code?email={}", account::url_escape(&email.trim().to_lowercase()));
    let (status, body) = WsTransport::new(base, "").call("GET", &path, None, false).await?;
    WsTransport::check(status, &body).context("asking the dev server for the code (is it started with --dev?)")?;
    let c: DevCode = serde_json::from_slice(&body).context("the dev code answer does not parse")?;
    Ok(c.code)
}

/// What the dev server "mailed" to `email`, oldest first: (kind, subject and body).
pub async fn mails(base: &str, email: &str) -> Result<Vec<(String, String)>> {
    #[derive(serde::Deserialize)]
    struct Sent {
        kind: String,
        subject: String,
        body: String,
    }
    let (status, body) = WsTransport::new(base, "").call("GET", &format!("/dev/mails?email={}", account::url_escape(email)), None, false).await?;
    WsTransport::check(status, &body)?;
    let v: Vec<Sent> = serde_json::from_slice(&body)?;
    Ok(v.into_iter().map(|m| (m.kind, format!("{}\n{}", m.subject, m.body))).collect())
}
