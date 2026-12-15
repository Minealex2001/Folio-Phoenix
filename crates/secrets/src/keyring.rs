use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use keyring_core::{CredentialStore, Entry, Error as KrError};
use zeroize::Zeroizing;

use crate::chunked::{Chunked, Raw};
use crate::{Place, SecretError, SecretErrorKind, SecretStore};

/// Linux without a Secret Service daemon must fail instead of hanging (D-Bus activation can wait).
const PROBE_TIMEOUT: Duration = Duration::from_secs(10);
/// Longer for real operations: unlocking a locked keyring can show a prompt the user has to answer.
const OP_TIMEOUT: Duration = Duration::from_secs(60);

/// What the system said, without anything the caller put in (only the variants that carry a system error).
fn system_detail(e: &KrError) -> folio_log::Value {
    match e {
        KrError::NoStorageAccess(inner) | KrError::PlatformFailure(inner) => folio_log::err_chain(inner.as_ref()),
        KrError::NoEntry => "sin entrada".into(),
        KrError::NoDefaultStore => "sin almacén".into(),
        KrError::NotSupportedByStore(_) => "no soportado por el almacén".into(),
        KrError::TooLong(..) => "nombre demasiado largo".into(),
        KrError::Invalid(..) => "nombre rechazado".into(),
        _ => "otro".into(),
    }
}

fn map_err(e: KrError) -> SecretError {
    // Built per variant: `Display` of some variants embeds data we do not want in messages.
    let (kind, msg) = match e {
        KrError::NoStorageAccess(_) => (SecretErrorKind::NotAllowed, "the keyring is locked or access was denied"),
        KrError::PlatformFailure(_) => (SecretErrorKind::Unavailable, "the system keyring failed or is not running"),
        KrError::NoDefaultStore | KrError::NotSupportedByStore(_) => (SecretErrorKind::Unavailable, "no system keyring on this system"),
        KrError::TooLong(..) | KrError::Invalid(..) => (SecretErrorKind::Other, "the keyring rejected the entry name"),
        _ => (SecretErrorKind::Other, "unexpected keyring answer"),
    };
    SecretError::new(kind, msg)
}

fn make_store() -> Result<Arc<CredentialStore>, SecretError> {
    #[cfg(windows)]
    let s: Arc<CredentialStore> = windows_native_keyring_store::Store::new().map_err(map_err)?;
    #[cfg(target_os = "macos")]
    let s: Arc<CredentialStore> = apple_native_keyring_store::keychain::Store::new().map_err(map_err)?;
    #[cfg(target_os = "linux")]
    let s: Arc<CredentialStore> = zbus_secret_service_keyring_store::Store::new().map_err(map_err)?;
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    let s: Arc<CredentialStore> = return Err(SecretError::new(SecretErrorKind::Unavailable, "no system keyring on this system"));
    #[allow(unreachable_code)]
    Ok(s)
}

/// Runs `f` on its own thread and gives up after `t`; the thread is left to finish by itself.
fn with_timeout<T: Send + 'static>(t: Duration, f: impl FnOnce() -> Result<T, SecretError> + Send + 'static) -> Result<T, SecretError> {
    let (tx, rx) = mpsc::channel();
    let _ = std::thread::Builder::new().name("llavero".into()).spawn(move || {
        let _ = tx.send(f());
    });
    rx.recv_timeout(t)
        .unwrap_or_else(|_| Err(SecretError::new(SecretErrorKind::Unavailable, "the system keyring did not answer in time")))
}

/// The store is created lazily, inside the worker thread (connecting to the Secret Service is what can hang).
#[derive(Clone)]
struct Slot(Arc<Mutex<Option<Arc<CredentialStore>>>>);

impl Slot {
    fn get(&self) -> Result<Arc<CredentialStore>, SecretError> {
        let mut g = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(s) = &*g {
            return Ok(s.clone());
        }
        let s = make_store()?;
        *g = Some(s.clone());
        Ok(s)
    }
}

struct KeyringRaw {
    service: String,
    slot: Slot,
    timeout: Duration,
}

impl KeyringRaw {
    fn run<T: Send + 'static>(
        &self,
        key: &str,
        f: impl FnOnce(Entry) -> Result<T, KrError> + Send + 'static,
    ) -> Result<T, SecretError> {
        let (service, key, slot) = (self.service.clone(), key.to_string(), self.slot.clone());
        let log_service = service.clone();
        // Only the kind of entry (`account`, `quill`…), never the rest of the key.
        let area = key.split('/').next().unwrap_or("").to_string();
        let t0 = std::time::Instant::now();
        let r = with_timeout(self.timeout, move || {
            let store = slot.get()?;
            let entry = Entry::new_in_store(&store, &service, &key).map_err(|e| {
                folio_log::warn("llavero: no se pudo crear la entrada", &[("servicio", folio_log::text(&service)), ("detalle", system_detail(&e))]);
                map_err(e)
            })?;
            f(entry).map_err(|e| {
                folio_log::warn("llavero: la operación del sistema falló", &[("servicio", folio_log::text(&service)), ("detalle", system_detail(&e))]);
                map_err(e)
            })
        });
        match &r {
            Ok(_) => folio_log::debug("llavero: operación hecha", &[("servicio", folio_log::text(&log_service)), ("tipo", folio_log::text(&area)), ("ms", folio_log::since(t0))]),
            Err(e) => folio_log::warn("llavero: operación fallida", &[("servicio", folio_log::text(&log_service)), ("tipo", folio_log::text(&area)), ("clase", folio_log::Value::Word(match e.kind { SecretErrorKind::Unavailable => "no disponible", SecretErrorKind::NotAllowed => "sin permiso", SecretErrorKind::TooLarge => "demasiado grande", SecretErrorKind::Other => "otro" })), ("error", folio_log::err(e)), ("ms", folio_log::since(t0))]),
        }
        r
    }
}

impl Raw for KeyringRaw {
    fn get(&self, key: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        self.run(key, |e| match e.get_secret() {
            Ok(v) => Ok(Some(Zeroizing::new(v))),
            Err(KrError::NoEntry) => Ok(None),
            Err(e) => Err(e),
        })
    }
    fn put(&self, key: &str, value: &[u8]) -> Result<(), SecretError> {
        let v = Zeroizing::new(value.to_vec());
        self.run(key, move |e| e.set_secret(&v))
    }
    fn delete(&self, key: &str) -> Result<(), SecretError> {
        self.run(key, |e| match e.delete_credential() {
            Ok(()) | Err(KrError::NoEntry) => Ok(()),
            Err(e) => Err(e),
        })
    }
}

/// The system keyring: Windows Credential Manager, macOS Keychain, Linux Secret Service.
/// `service` is the build identity (`app.folio`, `app.folio.nightly`), so editions never share entries.
/// Operations time out after 60 s (`probe`: 10 s) and then report `Unavailable`.
pub struct SystemKeyring {
    inner: Chunked<KeyringRaw>,
    service: String,
}

impl std::fmt::Debug for SystemKeyring {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SystemKeyring").field("service", &self.service).finish_non_exhaustive()
    }
}

impl SystemKeyring {
    pub fn new(service: &str) -> Self {
        Self {
            inner: Chunked {
                raw: KeyringRaw { service: service.to_string(), slot: Slot(Arc::new(Mutex::new(None))), timeout: OP_TIMEOUT },
                place: Place::Keyring,
            },
            service: service.to_string(),
        }
    }

    /// Tells whether a working keyring exists: put, get and delete of a throwaway entry (a multi-chunk
    /// value, so the chunk path is exercised too). Fails with `Unavailable` within 10 s when there is none.
    pub fn probe(&self) -> Result<(), SecretError> {
        let probe = SystemKeyring {
            inner: Chunked {
                raw: KeyringRaw {
                    service: self.service.clone(),
                    slot: self.inner.raw.slot.clone(),
                    timeout: PROBE_TIMEOUT,
                },
                place: Place::Keyring,
            },
            service: self.service.clone(),
        };
        let key = format!("probe/{:016x}", std::process::id() as u64 ^ now_nanos());
        let value = vec![0x5a_u8; crate::CHUNK_SIZE + 10];
        let r = probe.put(&key, &value).and_then(|()| match probe.get(&key)? {
            Some(v) if *v == value => Ok(()),
            _ => Err(SecretError::new(SecretErrorKind::Other, "the keyring returned a different value")),
        });
        let _ = probe.delete(&key);
        match &r {
            Ok(()) => folio_log::info("llavero: el llavero del sistema funciona", &[("servicio", folio_log::text(&self.service))]),
            Err(e) => folio_log::warn("llavero: el llavero del sistema no está disponible", &[("servicio", folio_log::text(&self.service)), ("error", folio_log::err(e))]),
        }
        r
    }
}

fn now_nanos() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0)
}

impl SecretStore for SystemKeyring {
    fn place(&self) -> Place {
        Place::Keyring
    }
    fn get(&self, key: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        self.inner.get(key)
    }
    fn put(&self, key: &str, value: &[u8]) -> Result<(), SecretError> {
        self.inner.put(key, value)
    }
    fn delete(&self, key: &str) -> Result<(), SecretError> {
        self.inner.delete(key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    /// macOS runners: the login keychain may be locked or prompt, so CI sets FOLIO_TEST_KEYRING=1 only
    /// where it is known to work. Windows and Linux run whenever probe() succeeds.
    fn enabled() -> bool {
        !cfg!(target_os = "macos") || std::env::var_os("FOLIO_TEST_KEYRING").is_some()
    }

    #[test]
    fn probe_fails_fast_without_keyring_or_works() {
        if !enabled() {
            eprintln!("SKIPPED: macOS keychain tests need FOLIO_TEST_KEYRING=1");
            return;
        }
        let t = Instant::now();
        let r = SystemKeyring::new("app.folio.test").probe();
        assert!(t.elapsed() < Duration::from_secs(15), "probe must not hang");
        match r {
            Ok(()) => eprintln!("keyring available"),
            Err(e) => {
                eprintln!("no keyring here: {e}");
                assert!(matches!(e.kind, SecretErrorKind::Unavailable | SecretErrorKind::NotAllowed), "{e:?}");
            }
        }
    }

    #[test]
    fn real_keyring_roundtrip_with_chunks() {
        if !enabled() {
            eprintln!("SKIPPED: macOS keychain tests need FOLIO_TEST_KEYRING=1");
            return;
        }
        let k = SystemKeyring::new("app.folio.test");
        if let Err(e) = k.probe() {
            eprintln!("SKIPPED: no working system keyring ({e})");
            return;
        }
        let key = crate::account_key("nb-test", &format!("acct-{}", now_nanos()));
        assert!(k.get(&key).unwrap().is_none());
        let big: Vec<u8> = (0..7000).map(|i| (i % 253) as u8).collect();
        k.put(&key, &big).unwrap();
        assert_eq!(&**k.get(&key).unwrap().unwrap(), &big[..]);
        k.put(&key, b"short").unwrap();
        assert_eq!(&**k.get(&key).unwrap().unwrap(), b"short");
        k.delete(&key).unwrap();
        assert!(k.get(&key).unwrap().is_none());
        k.delete(&key).unwrap();
    }
}
