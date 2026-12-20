//! Desbloqueo rápido on Linux: the wrapping key is an item of the session's Secret Service (GNOME
//! Keyring, KWallet 6, KeePassXC...) reached over D-Bus with `oo7` (the same crate and features gpui uses).
//! Spec: https://specifications.freedesktop.org/secret-service-spec/latest/
//!
//! There is no biometry here: the item is protected by the keyring, which is unlocked with the session.
//! While the session is open any program running as this user can read it. Ajustes says so (wording.rs).

use futures::executor::block_on;
use folio_store::crypto::random_bytes;
use zeroize::Zeroizing;

use super::{Availability, Method, QuickError, SecureStore, WrapKey, namespace};

pub struct Keyring;

static STORE: Keyring = Keyring;

pub fn store() -> &'static dyn SecureStore {
    &STORE
}

fn attrs<'a>(ns: &'a str, reference: &'a str) -> [(&'static str, &'a str); 3] {
    [("xdg:schema", "app.folio.QuickUnlock"), ("application", ns), ("folio-ref", reference)]
}

fn fail(e: oo7::Error) -> QuickError {
    match e {
        oo7::Error::DBus(oo7::dbus::Error::Dismissed) => QuickError::Cancelled,
        oo7::Error::DBus(oo7::dbus::Error::ZBus(_)) => QuickError::Unavailable(crate::wording::quick_no_keyring().into()),
        other => QuickError::Failed(folio_i18n::tr!("data-security-quick-keyring-error", error = other.to_string().as_str())),
    }
}

async fn keyring() -> Result<oo7::Keyring, QuickError> {
    let k = oo7::Keyring::new().await.map_err(fail)?;
    // A locked collection asks for the keyring password (the system's own dialog).
    if k.is_locked().await.map_err(fail)? {
        k.unlock().await.map_err(fail)?;
    }
    Ok(k)
}

impl SecureStore for Keyring {
    fn availability(&self) -> Availability {
        // Only whether a Secret Service answers on the session bus: never creates or unlocks anything.
        match block_on(oo7::dbus::Service::new()) {
            Ok(_) => Availability::Ready(Method::Keyring),
            Err(_) => Availability::Unavailable(Method::Keyring, crate::wording::quick_no_keyring().into()),
        }
    }

    fn create(&self, reference: &str, _reason: &str) -> Result<WrapKey, QuickError> {
        let key = Zeroizing::new(random_bytes::<32>());
        block_on(async {
            let k = keyring().await?;
            k.create_item(&folio_i18n::tr_name!("names-quick-unlock-keyring-item"), &attrs(namespace(), reference), &key[..], true)
                .await
                .map_err(fail)
        })?;
        Ok(key)
    }

    fn release(&self, reference: &str, _reason: &str) -> Result<WrapKey, QuickError> {
        block_on(async {
            let k = keyring().await?;
            let items = k.search_items(&attrs(namespace(), reference)).await.map_err(fail)?;
            let item = items.into_iter().next().ok_or(QuickError::Missing)?;
            if item.is_locked().await.map_err(fail)? {
                item.unlock().await.map_err(fail)?;
            }
            let secret = item.secret().await.map_err(fail)?;
            let bytes = secret.as_bytes();
            if bytes.len() != 32 {
                return Err(QuickError::Missing);
            }
            let mut out = Zeroizing::new([0u8; 32]);
            out.copy_from_slice(bytes);
            Ok(out)
        })
    }

    fn delete(&self, reference: &str) -> Result<(), QuickError> {
        block_on(async {
            let k = oo7::Keyring::new().await.map_err(fail)?;
            k.delete(&attrs(namespace(), reference)).await.map_err(fail)
        })
    }

    fn exists(&self, reference: &str) -> bool {
        // Searching does not need the collection unlocked; if the service is gone we cannot tell: say yes,
        // so the unlock screen still offers the button and reports what happens.
        block_on(async {
            let Ok(k) = oo7::Keyring::new().await else { return true };
            match k.search_items(&attrs(namespace(), reference)).await {
                Ok(items) => !items.is_empty(),
                Err(_) => true,
            }
        })
    }
}
