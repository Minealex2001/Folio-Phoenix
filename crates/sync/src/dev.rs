//! Development wiring (Folio Cloud C2b): what the desktop app does behind its debug-only
//! `FOLIO_SYNC_*` variables, kept here (no UI, no GPUI) so it can be tested against the real server.
//!
//! - [`DevAccount::login`]: this device (`<data>/cloud/device.json`) logs into a server started with
//!   `--dev` with an email, and the session is kept in `<data>/cloud/account.json` for later starts
//!   (logged in again when the server no longer knows it).
//! - [`dev_notebook_keys`]: a notebook's keys from a passphrase every device of the test knows.
//! - [`publish_if_needed`], [`join`], [`attach`]: `bootstrap` and `Engine::attach` with those keys.
//!
//! **INSECURE, FOR DEVELOPMENT ONLY.** The notebook secret is derived from a passphrase (default
//! `folio-dev`) and the notebook's cloud id, which travels in the clear: anyone who knows the
//! passphrase opens every notebook made this way. It stands in for C3's key distribution (HPKE
//! envelopes for each member's devices, OPAQUE, passkey PRF), which replaces it entirely; nothing
//! here may reach a release build (the app reads the variables only with `debug_assertions`).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use folio_cloud_proto::{NotebookKeys, Uuid};
use folio_store::{Store, StoreOptions};
use serde::{Deserialize, Serialize};
use sha2::Digest as _;
use zeroize::{Zeroize as _, Zeroizing};

use crate::device::{Device, FileKeyStore};
use crate::engine::{Engine, EngineConfig, KV_NOTEBOOK, NotebookSync};
use crate::transport::WsTransport;

/// The account used when no email is given.
pub const DEFAULT_EMAIL: &str = "dev@folio.test";
/// The passphrase used when none is given (see the module comment: insecure on purpose).
pub const DEFAULT_PASSPHRASE: &str = "folio-dev";
/// Domain label of the dev secret, so it can never equal a hash made for anything else.
const SECRET_LABEL: &[u8] = b"folio-dev-notebook-secret-v1\0";
/// The epoch a new notebook has on the server (C2 never rotates keys).
const EPOCH: u32 = 1;

/// The keys of `notebook` from `passphrase`: secret = SHA-256(label || passphrase || 0 || notebook id
/// bytes), then `NotebookKeys::derive` at epoch 1. **Insecure, development only** (module comment).
pub fn dev_notebook_keys(passphrase: &str, notebook: Uuid) -> NotebookKeys {
    let mut h = sha2::Sha256::new();
    h.update(SECRET_LABEL);
    h.update(passphrase.as_bytes());
    h.update([0u8]);
    h.update(notebook.as_bytes());
    let out = h.finalize();
    let mut secret = [0u8; 32];
    secret.copy_from_slice(&out);
    let keys = NotebookKeys::derive(&secret, notebook, EPOCH);
    secret.zeroize();
    keys
}

/// The cloud notebook a local notebook file is synced with (kv `local.sync.notebook`), if any.
pub fn cloud_notebook(store: &Store) -> Result<Option<Uuid>> {
    let Some(v) = store.kv_get(KV_NOTEBOOK)? else { return Ok(None) };
    let s = String::from_utf8(v).context("the cloud notebook id is not text")?;
    Ok(Some(s.parse().context("the cloud notebook id is not a uuid")?))
}

/// This device logged into a dev server.
pub struct DevAccount {
    pub base: String,
    pub email: String,
    pub account: Uuid,
    pub session: String,
    pub device: Arc<Device>,
}

#[derive(Serialize, Deserialize)]
struct AccountFile {
    format: u32,
    base: String,
    email: String,
    device: Uuid,
    account: Uuid,
    session: String,
}

fn account_path(data_dir: &Path) -> PathBuf {
    data_dir.join("cloud").join("account.json")
}

fn read_account(path: &Path) -> Option<AccountFile> {
    let text = Zeroizing::new(std::fs::read_to_string(path).ok()?);
    let f: AccountFile = serde_json::from_str(&text).ok()?;
    (f.format == 1).then_some(f)
}

/// Written next to the device file, atomically, private to the user where the system allows it.
fn write_account(path: &Path, f: &AccountFile) -> Result<()> {
    let dir = path.parent().context("account file has no folder")?;
    std::fs::create_dir_all(dir)?;
    let body = Zeroizing::new(serde_json::to_string(f)?);
    let tmp = dir.join(format!(".account-{}.tmp", Uuid::new_v4().simple()));
    {
        use std::io::Write as _;
        let mut o = std::fs::OpenOptions::new();
        o.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            o.mode(0o600);
        }
        let mut file = o.open(&tmp)?;
        file.write_all(body.as_bytes())?;
        file.sync_all()?;
    }
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e).with_context(|| format!("writing {}", path.display()));
    }
    Ok(())
}

impl DevAccount {
    /// Log this device (`<data_dir>/cloud/device.json`, made if missing) into the dev server at
    /// `base` as `email`, reusing the session kept in `<data_dir>/cloud/account.json` while the
    /// server still accepts it. `label`: the device's name on the server.
    pub async fn login(data_dir: &Path, base: &str, email: &str, label: &str) -> Result<DevAccount> {
        let base = base.trim().trim_end_matches('/').to_string();
        if !(base.starts_with("http://") || base.starts_with("https://")) {
            bail!("the sync server address must start with http:// or https://");
        }
        let email = email.trim().to_string();
        let device = Arc::new(Device::load_or_create(Box::new(FileKeyStore::in_data_dir(data_dir)))?);
        let path = account_path(data_dir);
        if let Some(f) = read_account(&path).filter(|f| f.base == base && f.email == email && f.device == device.id()) {
            match WsTransport::new(&base, &f.session).session_valid().await {
                Ok(true) => {
                    folio_log::info("sync: dev session reused", &[("account", folio_log::text(f.account.to_string())), ("device", folio_log::text(device.id().to_string()))]);
                    return Ok(DevAccount { base, email, account: f.account, session: f.session, device });
                }
                Ok(false) => folio_log::info("sync: dev session no longer valid; logging in again", &[]),
                Err(e) => return Err(e.context("reaching the sync server")),
            }
        }
        let (account, session) = WsTransport::dev_login(&base, &email, &device, label).await?;
        write_account(&path, &AccountFile { format: 1, base: base.clone(), email: email.clone(), device: device.id(), account, session: session.clone() })?;
        folio_log::info("sync: dev login", &[("account", folio_log::text(account.to_string())), ("device", folio_log::text(device.id().to_string()))]);
        Ok(DevAccount { base, email, account, session, device })
    }

    pub fn transport(&self) -> WsTransport {
        WsTransport::new(&self.base, &self.session)
    }

    /// The engine settings for an app: the writer already waits ~300 ms after typing, so the
    /// engine waits less before sending what reached the store.
    pub fn engine_config(&self) -> EngineConfig {
        let mut c = EngineConfig::new(self.account, &self.session);
        c.batch_delay = Duration::from_millis(150);
        c
    }

    /// A running engine for this account (call inside a tokio runtime).
    pub fn start_engine(&self) -> Engine {
        Engine::start(self.transport(), self.device.clone(), self.engine_config())
    }
}

/// Put the notebook in the cloud if it is not there yet, with a new cloud id. Returns the cloud id
/// and whether it was published now. The store must act as the default member or the account.
pub async fn publish_if_needed(acc: &DevAccount, passphrase: &str, store: Arc<Mutex<Store>>) -> Result<(Uuid, bool)> {
    let s = store.clone();
    let known = tokio::task::spawn_blocking(move || cloud_notebook(&s.lock().unwrap_or_else(|e| e.into_inner()))).await??;
    if let Some(id) = known {
        return Ok((id, false));
    }
    let id = Uuid::new_v4();
    let cfg = acc.engine_config();
    crate::bootstrap::publish(&acc.transport(), &acc.device, &cfg, NotebookSync { notebook: id, keys: dev_notebook_keys(passphrase, id), store }).await?;
    Ok((id, true))
}

/// Build the cloud notebook `notebook` as a new local notebook file at `path` (which must not exist).
pub async fn join(acc: &DevAccount, passphrase: &str, notebook: Uuid, path: &Path, opts: StoreOptions) -> Result<Arc<Mutex<Store>>> {
    let cfg = acc.engine_config();
    crate::bootstrap::join(&acc.transport(), &acc.device, &cfg, notebook, dev_notebook_keys(passphrase, notebook), path, opts).await
}

/// Keep a published or joined notebook in sync with `engine`. Returns its cloud id.
pub async fn attach(engine: &Engine, passphrase: &str, store: Arc<Mutex<Store>>) -> Result<Uuid> {
    let s = store.clone();
    let id = tokio::task::spawn_blocking(move || cloud_notebook(&s.lock().unwrap_or_else(|e| e.into_inner())))
        .await??
        .context("this notebook was never published or joined")?;
    engine.attach(NotebookSync { notebook: id, keys: dev_notebook_keys(passphrase, id), store }).await?;
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dev_keys_depend_on_passphrase_and_notebook() {
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        let plain = b"x".to_vec();
        let td = tempfile::tempdir().unwrap();
        let dev = Device::load_or_create(Box::new(FileKeyStore::in_data_dir(td.path()))).unwrap();
        let sealed = folio_cloud_proto::seal::seal(folio_cloud_proto::Kind::Batch, &dev_notebook_keys("p", a), dev.signer(), 1, &[], &plain).unwrap();
        let open = |k: &NotebookKeys| folio_cloud_proto::seal::parse(&sealed).unwrap().open(k, 1024).ok();
        assert_eq!(open(&dev_notebook_keys("p", a)).as_deref(), Some(&plain[..]), "same passphrase and notebook: same keys");
        assert!(open(&dev_notebook_keys("q", a)).is_none());
        assert!(open(&dev_notebook_keys("p", b)).is_none());
    }
}
