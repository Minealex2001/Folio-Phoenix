//! Development wiring: what the desktop app does behind its debug-only `FOLIO_SYNC_*` variables,
//! kept here (no UI, no GPUI) so it can be tested against the real server.
//!
//! [`DevAccount::enter`] signs this data folder in to a server started with `--dev`, with the real
//! account system (`account.rs`): it reuses the saved session if the server still knows it; else it
//! asks for a code, reads it from the dev server's `GET /dev/last-code` (only a `--dev` server has
//! it: a real one mails the code) and signs in with the password given, creating the account if the
//! address has none. The keys are the real ones (account key from the OPAQUE slot, notebook keys
//! from HPKE envelopes); only the code delivery is a development shortcut. The password always comes
//! from the caller: there is no default.

use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use folio_cloud_proto::api::DevCode;

use crate::account::{self, Account, Place};
use crate::engine::EngineConfig;
use crate::transport::WsTransport;

/// This data folder signed in to a dev server.
#[derive(Debug)]
pub struct DevAccount {
    pub account: Account,
}

/// The last code the dev server "mailed" to `email`.
pub async fn last_code(base: &str, email: &str) -> Result<String> {
    let path = format!("/dev/last-code?email={}", account::url_escape(&email.trim().to_lowercase()));
    let (status, body) = WsTransport::new(base, "").call("GET", &path, None, false).await?;
    WsTransport::check(status, &body).context("asking the dev server for the code (is it started with --dev?)")?;
    let c: DevCode = serde_json::from_slice(&body).context("the dev code answer does not parse")?;
    Ok(c.code)
}

impl DevAccount {
    /// Sign `data_dir` in to the dev server at `base` as `email` with `password` (keychain service
    /// `service`; a file with `FOLIO_TEST_NO_KEYRING`). `label`: the device's name on the server.
    pub async fn enter(data_dir: &Path, service: &str, base: &str, email: &str, password: &[u8], label: &str) -> Result<DevAccount> {
        let base = base.trim().trim_end_matches('/').to_string();
        if !(base.starts_with("http://") || base.starts_with("https://")) {
            bail!("the sync server address must start with http:// or https://");
        }
        if password.is_empty() {
            bail!("an encryption password is required");
        }
        let place = Place::new(data_dir, service);
        if let Some(a) = Account::resume(&place, &base).await? {
            if a.email == email.trim().to_lowercase() {
                folio_log::info("sync: dev session reused", &[("account", folio_log::text(a.account.to_string())), ("device", folio_log::text(a.device.id().to_string()))]);
                return Ok(DevAccount { account: a });
            }
        }
        account::request_code(&base, email).await.context("asking for a sign-in code")?;
        let code = last_code(&base, email).await?;
        let (a, created) = account::sign_in_or_create(&base, email, &code, password, &place, label).await?;
        folio_log::info("sync: dev sign-in", &[("account", folio_log::text(a.account.to_string())), ("device", folio_log::text(a.device.id().to_string())), ("created", created.into())]);
        Ok(DevAccount { account: a })
    }

    /// The engine settings for an app: the writer already waits ~300 ms after typing, so the
    /// engine waits less before sending what reached the store.
    pub fn engine_config(&self) -> EngineConfig {
        let mut c = self.account.engine_config();
        c.batch_delay = Duration::from_millis(150);
        c
    }
}
