//! Desbloqueo rápido on macOS: the wrapping key is a generic-password item of the login keychain
//! (SecItem API), and Folio reads it only after LocalAuthentication has checked the user with
//! `LAPolicyDeviceOwnerAuthentication`: Touch ID (or a paired Apple Watch) and, as fallback, the Mac's
//! password. Apple: https://developer.apple.com/documentation/localauthentication/lapolicy/deviceownerauthentication
//!
//! Why not a keychain item with an access control that requires biometry (`SecAccessControl` with
//! `.userPresence`)? That needs the data protection keychain, whose access groups come from entitlements
//! authorised by a provisioning profile (TN3137, «On Mac keychain APIs and implementations»): Folio is not
//! signed yet (docs/FIRMA.md). The file-based login keychain protects the item with its own access list
//! (only the app that made it reads it without the system asking) and is encrypted with the login
//! password. Once Folio is signed with a team identifier, the item moves to the data protection keychain
//! with an access control (docs/DESBLOQUEO_RAPIDO.md).

use std::sync::mpsc;

use block2::RcBlock;
use folio_store::crypto::random_bytes;
use objc2::runtime::Bool;
use objc2_foundation::{NSError, NSString};
use objc2_local_authentication::{LABiometryType, LAContext, LAPolicy};
use security_framework::passwords::{delete_generic_password, get_generic_password, set_generic_password};
use zeroize::Zeroizing;

use super::{Availability, Method, QuickError, SecureStore, WrapKey, namespace};

pub struct Keychain;

static STORE: Keychain = Keychain;

pub fn store() -> &'static dyn SecureStore {
    &STORE
}

/// `errSecItemNotFound`.
const NOT_FOUND: i32 = -25300;
/// `errSecUserCanceled` and `errSecAuthFailed`: the keychain's own dialog was dismissed.
const USER_CANCELED: i32 = -128;
/// LAError codes: user cancel, system cancel, app cancel.
const LA_CANCELS: [isize; 3] = [-2, -4, -9];
/// LAError: passcode / password not set.
const LA_NO_PASSCODE: isize = -5;

fn service() -> String {
    folio_i18n::tr_name!("names-quick-unlock-mac", ns = namespace())
}

fn method(ctx: &LAContext) -> Method {
    // biometryType is only meaningful after canEvaluatePolicy.
    let _ = unsafe { ctx.canEvaluatePolicy_error(LAPolicy::DeviceOwnerAuthenticationWithBiometrics) };
    if unsafe { ctx.biometryType() } == LABiometryType::TouchID { Method::TouchId } else { Method::MacPassword }
}

/// Ask the user (Touch ID or the Mac password). Blocks this (background) thread until they answer.
fn ask(reason: &str) -> Result<(), QuickError> {
    let ctx = unsafe { LAContext::new() };
    let (tx, rx) = mpsc::channel::<Result<(), (isize, String)>>();
    let block = RcBlock::new(move |ok: Bool, err: *mut NSError| {
        let r = if ok.as_bool() {
            Ok(())
        } else if let Some(e) = unsafe { err.as_ref() } {
            Err((e.code(), e.localizedDescription().to_string()))
        } else {
            Err((0, String::new()))
        };
        let _ = tx.send(r);
    });
    let reason = NSString::from_str(reason);
    unsafe { ctx.evaluatePolicy_localizedReason_reply(LAPolicy::DeviceOwnerAuthentication, &reason, &block) };
    // The context must live until the reply comes (Apple: "keep a strong reference to the context").
    let r = rx.recv().unwrap_or(Err((0, "no answer".into())));
    drop(ctx);
    match r {
        Ok(()) => Ok(()),
        Err((code, _)) if LA_CANCELS.contains(&code) => Err(QuickError::Cancelled),
        Err((code, _)) if code == LA_NO_PASSCODE => Err(QuickError::Unavailable(crate::wording::quick_mac_no_password().into())),
        Err((_, text)) => Err(QuickError::Failed(folio_i18n::tr!("data-security-quick-mac-verify-failed", text = text.as_str()))),
    }
}

fn keychain_error(e: security_framework::base::Error) -> QuickError {
    match e.code() {
        NOT_FOUND => QuickError::Missing,
        USER_CANCELED => QuickError::Cancelled,
        _ => QuickError::Failed(folio_i18n::tr!("data-security-quick-mac-keychain-error", error = e.to_string().as_str())),
    }
}

/// The keychain half of `create`, without asking the user (tested on CI, where nobody can answer Touch ID).
pub(super) fn put(reference: &str, key: &WrapKey) -> Result<(), QuickError> {
    set_generic_password(&service(), reference, &key[..]).map_err(keychain_error)
}

/// The keychain half of `release`, without asking the user.
pub(super) fn take(reference: &str) -> Result<WrapKey, QuickError> {
    let bytes = Zeroizing::new(get_generic_password(&service(), reference).map_err(keychain_error)?);
    if bytes.len() != 32 {
        return Err(QuickError::Missing);
    }
    let mut out = Zeroizing::new([0u8; 32]);
    out.copy_from_slice(&bytes);
    Ok(out)
}

impl SecureStore for Keychain {
    fn availability(&self) -> Availability {
        let ctx = unsafe { LAContext::new() };
        let m = method(&ctx);
        match unsafe { ctx.canEvaluatePolicy_error(LAPolicy::DeviceOwnerAuthentication) } {
            Ok(()) => Availability::Ready(m),
            Err(_) => Availability::Unavailable(m, crate::wording::quick_mac_no_password().into()),
        }
    }

    fn create(&self, reference: &str, reason: &str) -> Result<WrapKey, QuickError> {
        ask(reason)?;
        let key = Zeroizing::new(random_bytes::<32>());
        put(reference, &key)?;
        Ok(key)
    }

    fn release(&self, reference: &str, reason: &str) -> Result<WrapKey, QuickError> {
        if !self.exists(reference) {
            return Err(QuickError::Missing);
        }
        ask(reason)?;
        take(reference)
    }

    fn delete(&self, reference: &str) -> Result<(), QuickError> {
        match delete_generic_password(&service(), reference) {
            Ok(()) => Ok(()),
            Err(e) if e.code() == NOT_FOUND => Ok(()),
            Err(e) => Err(keychain_error(e)),
        }
    }

    fn exists(&self, reference: &str) -> bool {
        // Attributes only (no data): never shows the keychain's access dialog.
        use security_framework::item::{ItemClass, ItemSearchOptions, Limit};
        ItemSearchOptions::new()
            .class(ItemClass::generic_password())
            .service(&service())
            .account(reference)
            .load_attributes(true)
            .limit(Limit::Max(1))
            .search()
            .map(|v| !v.is_empty())
            .unwrap_or(false)
    }
}
