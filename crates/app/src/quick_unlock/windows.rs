//! Desbloqueo rápido on Windows: a Windows Hello key credential per notebook (KeyCredentialManager).
//! The private key lives in the Hello container (the TPM when there is one) and signs only after the user
//! shows their face, finger or PIN. Folio signs a fixed challenge and derives the wrapping key from the
//! signature: Hello keys are RSA and RSASSA-PKCS1-v1_5 signatures are deterministic (RFC 8017, 8.2), so the
//! same challenge gives the same key every time, and nothing secret is stored anywhere but in Hello.
//!
//! Microsoft: https://learn.microsoft.com/uwp/api/windows.security.credentials.keycredentialmanager and
//! https://learn.microsoft.com/uwp/api/windows.security.credentials.keycredential.requestsignasync
//!
//! «Solo compila»: nobody has seen this run (the CI runners have no Hello). Manual steps in
//! docs/DESBLOQUEO_RAPIDO.md.

use sha2::{Digest, Sha256};
use windows::Security::Credentials::{KeyCredential, KeyCredentialCreationOption, KeyCredentialManager, KeyCredentialStatus};
use windows::Security::Cryptography::CryptographicBuffer;
use windows::core::{Array, HSTRING};
use zeroize::Zeroizing;

use super::{Availability, Method, QuickError, SecureStore, WrapKey, namespace};

pub struct Hello;

static STORE: Hello = Hello;

pub fn store() -> &'static dyn SecureStore {
    &STORE
}

fn name(reference: &str) -> HSTRING {
    HSTRING::from(folio_i18n::tr_name!("names-quick-unlock-win", ns = namespace(), reference = reference))
}

fn os_error(e: windows::core::Error) -> QuickError {
    QuickError::Failed(format!("{}: {e}", crate::wording::quick_hello_error()))
}

fn status_error(s: KeyCredentialStatus) -> QuickError {
    match s {
        KeyCredentialStatus::UserCanceled | KeyCredentialStatus::UserPrefersPassword => QuickError::Cancelled,
        KeyCredentialStatus::NotFound => QuickError::Missing,
        KeyCredentialStatus::SecurityDeviceLocked => QuickError::Unavailable(crate::wording::quick_hello_locked().into()),
        other => QuickError::Failed(folio_i18n::tr!("data-security-quick-hello-status", error = crate::wording::quick_hello_error().as_str(), status = other.0 as i64)),
    }
}

/// Sign the notebook's challenge (Hello asks the user) and turn the signature into the wrapping key.
fn derive(cred: &KeyCredential, reference: &str) -> Result<WrapKey, QuickError> {
    let challenge = format!("folio-quick-unlock/v1|{}|{reference}", namespace());
    let data = CryptographicBuffer::CreateFromByteArray(challenge.as_bytes()).map_err(os_error)?;
    let res = cred.RequestSignAsync(&data).map_err(os_error)?.join().map_err(os_error)?;
    let st = res.Status().map_err(os_error)?;
    if st != KeyCredentialStatus::Success {
        return Err(status_error(st));
    }
    let buf = res.Result().map_err(os_error)?;
    let mut sig = Array::<u8>::new();
    CryptographicBuffer::CopyToByteArray(&buf, &mut sig).map_err(os_error)?;
    let sig = Zeroizing::new(sig.to_vec());
    if sig.len() < 128 {
        return Err(QuickError::Failed(crate::wording::quick_hello_error().into()));
    }
    let mut h = Sha256::new();
    h.update(b"folio-quick-unlock/hello-signature/v1");
    h.update(&sig[..]);
    let mut out = Zeroizing::new([0u8; 32]);
    out.copy_from_slice(&h.finalize());
    Ok(out)
}

impl SecureStore for Hello {
    fn availability(&self) -> Availability {
        let ok = KeyCredentialManager::IsSupportedAsync().and_then(|op| op.join()).unwrap_or(false);
        if ok {
            Availability::Ready(Method::WindowsHello)
        } else {
            Availability::Unavailable(Method::WindowsHello, crate::wording::quick_hello_missing().into())
        }
    }

    fn create(&self, reference: &str, _reason: &str) -> Result<WrapKey, QuickError> {
        let res = KeyCredentialManager::RequestCreateAsync(&name(reference), KeyCredentialCreationOption::ReplaceExisting)
            .map_err(os_error)?
            .join()
            .map_err(os_error)?;
        let st = res.Status().map_err(os_error)?;
        if st != KeyCredentialStatus::Success {
            return Err(status_error(st));
        }
        let cred = res.Credential().map_err(os_error)?;
        derive(&cred, reference).inspect_err(|_| {
            let _ = self.delete(reference);
        })
    }

    fn release(&self, reference: &str, _reason: &str) -> Result<WrapKey, QuickError> {
        let res = KeyCredentialManager::OpenAsync(&name(reference)).map_err(os_error)?.join().map_err(os_error)?;
        let st = res.Status().map_err(os_error)?;
        if st != KeyCredentialStatus::Success {
            return Err(status_error(st));
        }
        derive(&res.Credential().map_err(os_error)?, reference)
    }

    fn delete(&self, reference: &str) -> Result<(), QuickError> {
        match KeyCredentialManager::DeleteAsync(&name(reference)).and_then(|op| op.join()) {
            Ok(()) => Ok(()),
            // Deleting a credential that is not there fails; it is gone either way.
            Err(_) if !self.exists(reference) => Ok(()),
            Err(e) => Err(os_error(e)),
        }
    }

    fn exists(&self, reference: &str) -> bool {
        // Opening does not prompt; only signing does.
        match KeyCredentialManager::OpenAsync(&name(reference)).and_then(|op| op.join()).and_then(|r| r.Status()) {
            Ok(KeyCredentialStatus::NotFound) => false,
            _ => true,
        }
    }
}
