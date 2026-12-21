//! Windows' passkey dialog: `webauthn.dll` (Windows Hello, security keys, a phone).
//! <https://github.com/microsoft/webauthn/blob/master/webauthn.h> is the reference for everything here.
//!
//! The functions are looked up when needed, so Folio also starts on a Windows without them. PRF for a new
//! credential exists since API version 6 (`bEnablePrf`); the page is used below version 8, the first where
//! the header lets a passkey give its PRF output on creation, i.e. where Windows itself treats PRF as a
//! whole. The header does not say which authenticators support it: a passkey without PRF signs in and
//! opens no keys.

use std::ffi::c_void;
use std::ptr::{null, null_mut};

use folio_cloud_proto::account::CredId;
use folio_cloud_proto::prf::PrfOutput;
use windows_sys::Win32::Foundation::{FreeLibrary, HMODULE, HWND};
use windows_sys::Win32::Networking::WindowsWebServices::*;
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows_sys::core::{HRESULT, PCWSTR, w};

use super::{Parsed, PasskeyAnswer, PasskeyError, PasskeyProvider, PasskeyRequest, assertion_json, client_data, registration_json};

const MIN_API: u32 = 8;

// HRESULTs of the header's table over `WebAuthNGetErrorName`.
const NTE_EXISTS: HRESULT = 0x8009_000F_u32 as HRESULT;
const NTE_NOT_FOUND: HRESULT = 0x8009_0011_u32 as HRESULT;
const NTE_DEVICE_NOT_FOUND: HRESULT = 0x8009_0035_u32 as HRESULT;
const NTE_USER_CANCELLED: HRESULT = 0x8009_0036_u32 as HRESULT;
const CANCELLED: HRESULT = 0x8007_04C7_u32 as HRESULT;
const TIMEOUT: HRESULT = 0x8007_05B4_u32 as HRESULT;

type Make = unsafe extern "system" fn(
    HWND,
    *const WEBAUTHN_RP_ENTITY_INFORMATION,
    *const WEBAUTHN_USER_ENTITY_INFORMATION,
    *const WEBAUTHN_COSE_CREDENTIAL_PARAMETERS,
    *const WEBAUTHN_CLIENT_DATA,
    *const WEBAUTHN_AUTHENTICATOR_MAKE_CREDENTIAL_OPTIONS,
    *mut *mut WEBAUTHN_CREDENTIAL_ATTESTATION,
) -> HRESULT;
type Get = unsafe extern "system" fn(HWND, PCWSTR, *const WEBAUTHN_CLIENT_DATA, *const WEBAUTHN_AUTHENTICATOR_GET_ASSERTION_OPTIONS, *mut *mut WEBAUTHN_ASSERTION) -> HRESULT;

pub(super) struct WebAuthn {
    dll: HMODULE,
    make: Make,
    get: Get,
    free_attestation: unsafe extern "system" fn(*const WEBAUTHN_CREDENTIAL_ATTESTATION),
    free_assertion: unsafe extern "system" fn(*const WEBAUTHN_ASSERTION),
}

// SAFETY: a module handle and functions of a DLL that may be called from any thread.
unsafe impl Send for WebAuthn {}
unsafe impl Sync for WebAuthn {}

impl Drop for WebAuthn {
    fn drop(&mut self) {
        // SAFETY: loaded by `load`, and nothing of it is used after this.
        unsafe { FreeLibrary(self.dll) };
    }
}

impl WebAuthn {
    /// The system's DLL, if it is there and new enough. Shows nothing.
    pub(super) fn load() -> Option<WebAuthn> {
        // SAFETY: the name is a constant; the search is limited to System32; each function gets the
        // signature the header declares for it.
        unsafe {
            let dll = LoadLibraryExW(w!("webauthn.dll"), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
            if dll.is_null() {
                return None;
            }
            let found = (|| {
                let version = std::mem::transmute::<unsafe extern "system" fn() -> isize, unsafe extern "system" fn() -> u32>(GetProcAddress(dll, c"WebAuthNGetApiVersionNumber".as_ptr().cast())?);
                let v = version();
                if v < MIN_API {
                    folio_log::info("sync: this Windows is too old for its own passkey dialog with PRF; using the page", &[("api", v.into())]);
                    return None;
                }
                Some((
                    std::mem::transmute::<unsafe extern "system" fn() -> isize, Make>(GetProcAddress(dll, c"WebAuthNAuthenticatorMakeCredential".as_ptr().cast())?),
                    std::mem::transmute::<unsafe extern "system" fn() -> isize, Get>(GetProcAddress(dll, c"WebAuthNAuthenticatorGetAssertion".as_ptr().cast())?),
                    std::mem::transmute::<unsafe extern "system" fn() -> isize, unsafe extern "system" fn(*const WEBAUTHN_CREDENTIAL_ATTESTATION)>(GetProcAddress(dll, c"WebAuthNFreeCredentialAttestation".as_ptr().cast())?),
                    std::mem::transmute::<unsafe extern "system" fn() -> isize, unsafe extern "system" fn(*const WEBAUTHN_ASSERTION)>(GetProcAddress(dll, c"WebAuthNFreeAssertion".as_ptr().cast())?),
                ))
            })();
            match found {
                Some((make, get, free_attestation, free_assertion)) => Some(WebAuthn { dll, make, get, free_attestation, free_assertion }),
                None => {
                    FreeLibrary(dll);
                    None
                }
            }
        }
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn failed(what: &str, hr: HRESULT) -> PasskeyError {
    match hr {
        NTE_EXISTS => PasskeyError::AlreadyThere,
        NTE_NOT_FOUND | NTE_DEVICE_NOT_FOUND | NTE_USER_CANCELLED | CANCELLED | TIMEOUT => PasskeyError::Cancelled,
        _ => PasskeyError::Failed(format!("{what}: {hr:#010x}")),
    }
}

fn bad(e: impl std::fmt::Display) -> PasskeyError {
    PasskeyError::Failed(e.to_string())
}

/// Bytes the DLL gave (empty for a null pointer).
///
/// # Safety
/// `p` is null or points at `n` readable bytes.
unsafe fn bytes(p: *const u8, n: u32) -> Vec<u8> {
    // SAFETY: the caller's promise.
    if p.is_null() { Vec::new() } else { unsafe { std::slice::from_raw_parts(p, n as usize) }.to_vec() }
}

/// A list of credential ids in the DLL's shape. The pointers go into its own vectors, which are never
/// changed after `new`.
struct Ids {
    _ids: Vec<Vec<u8>>,
    _items: Vec<WEBAUTHN_CREDENTIAL_EX>,
    _pointers: Vec<*mut WEBAUTHN_CREDENTIAL_EX>,
    list: WEBAUTHN_CREDENTIAL_LIST,
}

impl Ids {
    fn new(mut ids: Vec<Vec<u8>>) -> Ids {
        let mut items: Vec<_> = ids
            .iter_mut()
            .map(|id| WEBAUTHN_CREDENTIAL_EX { dwVersion: WEBAUTHN_CREDENTIAL_EX_CURRENT_VERSION, cbId: id.len() as u32, pbId: id.as_mut_ptr(), pwszCredentialType: WEBAUTHN_CREDENTIAL_TYPE_PUBLIC_KEY, dwTransports: 0 })
            .collect();
        let mut pointers: Vec<_> = items.iter_mut().map(|i| i as *mut _).collect();
        let list = WEBAUTHN_CREDENTIAL_LIST { cCredentials: pointers.len() as u32, ppCredentials: pointers.as_mut_ptr() };
        Ids { _ids: ids, _items: items, _pointers: pointers, list }
    }

    fn pointer(&mut self) -> *mut WEBAUTHN_CREDENTIAL_LIST {
        if self.list.cCredentials == 0 { null_mut() } else { &mut self.list }
    }
}

fn hashed(json: &mut [u8]) -> WEBAUTHN_CLIENT_DATA {
    WEBAUTHN_CLIENT_DATA { dwVersion: WEBAUTHN_CLIENT_DATA_CURRENT_VERSION, cbClientDataJSON: json.len() as u32, pbClientDataJSON: json.as_mut_ptr(), pwszHashAlgId: WEBAUTHN_HASH_ALGORITHM_SHA_256 }
}

fn transport(t: u32) -> &'static [&'static str] {
    match t {
        WEBAUTHN_CTAP_TRANSPORT_USB => &["usb"],
        WEBAUTHN_CTAP_TRANSPORT_NFC => &["nfc"],
        WEBAUTHN_CTAP_TRANSPORT_BLE => &["ble"],
        WEBAUTHN_CTAP_TRANSPORT_INTERNAL => &["internal"],
        WEBAUTHN_CTAP_TRANSPORT_HYBRID => &["hybrid"],
        _ => &[],
    }
}

impl PasskeyProvider for WebAuthn {
    fn create(&self, req: &PasskeyRequest) -> Result<PasskeyAnswer, PasskeyError> {
        let p = Parsed::new(&req.options).map_err(bad)?;
        let (mut user_id, name, display) = p.user.ok_or_else(|| bad("no user in the options"))?;
        let (rp_id, rp_name, name, display) = (wide(&p.rp_id), wide(&p.rp_name), wide(&name), wide(&display));
        let rp = WEBAUTHN_RP_ENTITY_INFORMATION { dwVersion: WEBAUTHN_RP_ENTITY_INFORMATION_CURRENT_VERSION, pwszId: rp_id.as_ptr(), pwszName: rp_name.as_ptr(), pwszIcon: null() };
        let user = WEBAUTHN_USER_ENTITY_INFORMATION {
            dwVersion: WEBAUTHN_USER_ENTITY_INFORMATION_CURRENT_VERSION,
            cbId: user_id.len() as u32,
            pbId: user_id.as_mut_ptr(),
            pwszName: name.as_ptr(),
            pwszIcon: null(),
            pwszDisplayName: display.as_ptr(),
        };
        let mut algs: Vec<_> = p
            .algs
            .iter()
            .map(|a| WEBAUTHN_COSE_CREDENTIAL_PARAMETER { dwVersion: WEBAUTHN_COSE_CREDENTIAL_PARAMETER_CURRENT_VERSION, pwszCredentialType: WEBAUTHN_CREDENTIAL_TYPE_PUBLIC_KEY, lAlg: *a })
            .collect();
        let params = WEBAUTHN_COSE_CREDENTIAL_PARAMETERS { cCredentialParameters: algs.len() as u32, pCredentialParameters: algs.as_mut_ptr() };
        let mut json = client_data("webauthn.create", &p.challenge, &req.origin);
        let cd = hashed(&mut json);
        let mut exclude = Ids::new(p.exclude);
        let options = WEBAUTHN_AUTHENTICATOR_MAKE_CREDENTIAL_OPTIONS {
            dwVersion: WEBAUTHN_AUTHENTICATOR_MAKE_CREDENTIAL_OPTIONS_VERSION_6,
            dwTimeoutMilliseconds: p.timeout_ms,
            dwAuthenticatorAttachment: WEBAUTHN_AUTHENTICATOR_ATTACHMENT_ANY,
            bRequireResidentKey: 1,
            dwUserVerificationRequirement: WEBAUTHN_USER_VERIFICATION_REQUIREMENT_REQUIRED,
            dwAttestationConveyancePreference: WEBAUTHN_ATTESTATION_CONVEYANCE_PREFERENCE_NONE,
            pExcludeCredentialList: exclude.pointer(),
            bEnablePrf: p.prf_first.is_some().into(),
            ..Default::default()
        };
        let mut out = null_mut();
        // SAFETY: every pointer is to a local that outlives the call; the structs say their version.
        let hr = unsafe { (self.make)(req.window as *mut c_void, &rp, &user, &params, &cd, &options, &mut out) };
        if hr < 0 || out.is_null() {
            return Err(failed("create", hr));
        }
        // SAFETY: a successful call gives a structure of `dwVersion`; newer fields are read only from the
        // version that has them; everything is copied before it is freed.
        let (id, attestation, used, prf_enabled) = unsafe {
            let a = &raw const *out;
            let v = (*a).dwVersion;
            let r = (
                bytes((*a).pbCredentialId, (*a).cbCredentialId),
                bytes((*a).pbAttestationObject, (*a).cbAttestationObject),
                if v >= WEBAUTHN_CREDENTIAL_ATTESTATION_VERSION_3 { (*a).dwUsedTransport } else { 0 },
                v >= WEBAUTHN_CREDENTIAL_ATTESTATION_VERSION_5 && (*a).bPrfEnabled != 0,
            );
            (self.free_attestation)(out);
            r
        };
        let id = CredId::from_bytes(&id).ok_or_else(|| bad("bad credential id"))?;
        let credential = registration_json(&id, &json, &attestation, transport(used));
        Ok(PasskeyAnswer { id, credential, prf_enabled, prf: None })
    }

    fn get(&self, req: &PasskeyRequest) -> Result<PasskeyAnswer, PasskeyError> {
        let p = Parsed::new(&req.options).map_err(bad)?;
        let rp_id = wide(&p.rp_id);
        let mut json = client_data("webauthn.get", &p.challenge, &req.origin);
        let cd = hashed(&mut json);
        let mut allow = Ids::new(p.allow);
        // Windows hashes the input as the PRF extension says, unless a flag says it is raw.
        let mut first = p.prf_first.unwrap_or_default();
        let mut salt = WEBAUTHN_HMAC_SECRET_SALT { cbFirst: first.len() as u32, pbFirst: first.as_mut_ptr(), cbSecond: 0, pbSecond: null_mut() };
        let mut salts = WEBAUTHN_HMAC_SECRET_SALT_VALUES { pGlobalHmacSalt: &mut salt, cCredWithHmacSecretSaltList: 0, pCredWithHmacSecretSaltList: null_mut() };
        let options = WEBAUTHN_AUTHENTICATOR_GET_ASSERTION_OPTIONS {
            dwVersion: WEBAUTHN_AUTHENTICATOR_GET_ASSERTION_OPTIONS_VERSION_6,
            dwTimeoutMilliseconds: p.timeout_ms,
            dwAuthenticatorAttachment: WEBAUTHN_AUTHENTICATOR_ATTACHMENT_ANY,
            dwUserVerificationRequirement: WEBAUTHN_USER_VERIFICATION_REQUIREMENT_REQUIRED,
            pAllowCredentialList: allow.pointer(),
            pHmacSecretSaltValues: if first.is_empty() { null_mut() } else { &mut salts },
            ..Default::default()
        };
        let mut out = null_mut();
        // SAFETY: as in `create`.
        let hr = unsafe { (self.get)(req.window as *mut c_void, rp_id.as_ptr(), &cd, &options, &mut out) };
        if hr < 0 || out.is_null() {
            return Err(failed("get", hr));
        }
        // SAFETY: as in `create`. The DLL's own copy of the output is wiped before it is freed.
        let (id, auth_data, signature, user, prf) = unsafe {
            let a = &raw const *out;
            let mut prf = None;
            if (*a).dwVersion >= WEBAUTHN_ASSERTION_VERSION_3 && !(*a).pHmacSecret.is_null() {
                let s = &*(*a).pHmacSecret;
                if !s.pbFirst.is_null() {
                    let b = std::slice::from_raw_parts_mut(s.pbFirst, s.cbFirst as usize);
                    prf = PrfOutput::from_slice(b).ok();
                    zeroize::Zeroize::zeroize(b);
                }
            }
            let c = &(*a).Credential;
            let r = (bytes(c.pbId, c.cbId), bytes((*a).pbAuthenticatorData, (*a).cbAuthenticatorData), bytes((*a).pbSignature, (*a).cbSignature), bytes((*a).pbUserId, (*a).cbUserId), prf);
            (self.free_assertion)(out);
            r
        };
        let id = CredId::from_bytes(&id).ok_or_else(|| bad("bad credential id"))?;
        let credential = assertion_json(&id, &json, &auth_data, &signature, &user);
        Ok(PasskeyAnswer { id, credential, prf_enabled: prf.is_some(), prf })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Loads the DLL and asks its version: no dialog.
    #[test]
    fn loads_or_says_no() {
        let _ = WebAuthn::load();
    }

    #[test]
    fn errors_are_told_apart() {
        assert_eq!(failed("x", NTE_EXISTS), PasskeyError::AlreadyThere);
        assert_eq!(failed("x", CANCELLED), PasskeyError::Cancelled);
        assert_eq!(failed("x", TIMEOUT), PasskeyError::Cancelled);
        assert!(matches!(failed("x", 0x8007_0057_u32 as i32), PasskeyError::Failed(m) if m.contains("0x80070057")));
    }

    #[test]
    fn id_lists_point_at_their_ids() {
        let mut l = Ids::new(vec![vec![1, 2, 3], vec![4]]);
        // SAFETY: the list was just built.
        unsafe {
            let list = &*l.pointer();
            assert_eq!(list.cCredentials, 2);
            let second = &**list.ppCredentials.add(1);
            assert_eq!(bytes(second.pbId, second.cbId), [4]);
        }
        assert!(Ids::new(vec![]).pointer().is_null());
    }
}
