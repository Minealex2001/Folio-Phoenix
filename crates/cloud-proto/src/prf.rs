//! Passkeys that open the account key (docs/FOLIO_CLOUD_CRIPTO.md, «Passkeys»): WebAuthn's PRF
//! extension gives 32 bytes only the passkey can compute (<https://www.w3.org/TR/webauthn-3/#prf-extension>).
//!
//! - **Slot** `prf:<credential id>`: the account key wrapped with HKDF-SHA256(PRF output, salt
//!   `folio-cloud/prf-wrap/v1`, info = purpose, owner, credential id).
//! - **One fixed PRF input** ([`PRF_INPUT`]) for every passkey: the sign-in is discoverable (the account
//!   is known only after the passkey answers), so the input cannot depend on the account. The output
//!   already differs per credential, and the slot key binds account and credential.
//! - **Relay**: when the passkey is used in the server's page, the page seals the PRF output with
//!   HPKE to a one-use X25519 key of the app; the server only carries it. The page seals with
//!   WebCrypto, hence AES-128-GCM and not the ChaCha20-Poly1305 of the rest.

use uuid::Uuid;
use zeroize::Zeroizing;

use crate::account::{CredId, Purpose, SlotKind, slot_ad};
use crate::crypto::{self, HPKE_OVERHEAD, KeyError, X25519Pair};

/// `prf.eval.first`, as given to WebAuthn (the browser or Windows hashes it with the extension's own
/// prefix). Changing it orphans every PRF slot.
pub const PRF_INPUT: &[u8] = b"folio-cloud/prf/v1";
const PRF_WRAP_SALT: &[u8] = b"folio-cloud/prf-wrap/v1";
/// HPKE `info` of the relay. The page has the same text (`desktop.js`).
pub const RELAY_INFO: &[u8] = b"folio-cloud/prf-relay/v1";
/// Size of a sealed PRF output.
pub const RELAY_LEN: usize = HPKE_OVERHEAD + 32;

/// What a passkey's PRF gave. Wiped on drop, never printed.
#[derive(Clone)]
pub struct PrfOutput(Zeroizing<[u8; 32]>);

impl PrfOutput {
    pub fn from_slice(b: &[u8]) -> Result<PrfOutput, KeyError> {
        let mut o = Zeroizing::new([0u8; 32]);
        if b.len() != 32 {
            return Err(KeyError::Malformed);
        }
        o.copy_from_slice(b);
        Ok(PrfOutput(o))
    }

    pub fn bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl std::fmt::Debug for PrfOutput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PrfOutput(..)")
    }
}

pub(crate) fn slot_key(prf: &PrfOutput, cred: &CredId, purpose: Purpose, owner: &str) -> Zeroizing<[u8; 32]> {
    crypto::hkdf32(&prf.0[..], PRF_WRAP_SALT, &[purpose.label(), b"\0", owner.as_bytes(), b"\0", cred.as_str().as_bytes()])
}

pub fn seal_prf_slot(prf: &PrfOutput, cred: &CredId, purpose: Purpose, owner: &str, secret: &[u8; 32]) -> Vec<u8> {
    crypto::wrap(&slot_key(prf, cred, purpose, owner), &slot_ad(purpose, &SlotKind::Prf(cred.clone()), owner), secret)
}

pub fn open_prf_slot(prf: &PrfOutput, cred: &CredId, purpose: Purpose, owner: &str, slot: &[u8]) -> Result<Zeroizing<[u8; 32]>, KeyError> {
    crypto::unwrap32(&slot_key(prf, cred, purpose, owner), &slot_ad(purpose, &SlotKind::Prf(cred.clone()), owner), slot)
}

fn relay_aad(flow: Uuid, cred: &CredId) -> Vec<u8> {
    [flow.to_string().as_bytes(), b"\0", cred.as_str().as_bytes()].concat()
}

/// What the page does (here for tests and for clients that are not a page).
pub fn seal_relay(recipient: &[u8; 32], flow: Uuid, cred: &CredId, prf: &PrfOutput) -> Result<Vec<u8>, KeyError> {
    crypto::hpke_seal_aes(recipient, RELAY_INFO, &relay_aad(flow, cred), prf.bytes())
}

/// Open the PRF output the page sealed for this app, flow and passkey.
pub fn open_relay(recipient: &X25519Pair, flow: Uuid, cred: &CredId, sealed: &[u8]) -> Result<PrfOutput, KeyError> {
    if sealed.len() != RELAY_LEN {
        return Err(KeyError::Malformed);
    }
    PrfOutput::from_slice(&crypto::hpke_open_aes(recipient, RELAY_INFO, &relay_aad(flow, cred), sealed)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cred(b: u8) -> CredId {
        CredId::from_bytes(&[b; 20]).unwrap()
    }

    fn output() -> PrfOutput {
        PrfOutput::from_slice(&crypto::random::<32>()[..]).unwrap()
    }

    #[test]
    fn prf_slot_binds_passkey_owner_and_purpose() {
        let (p, ak) = (output(), crypto::random::<32>());
        let s = seal_prf_slot(&p, &cred(1), Purpose::AccountKey, "acct:a", &ak);
        assert_eq!(*open_prf_slot(&p, &cred(1), Purpose::AccountKey, "acct:a", &s).unwrap(), *ak);
        assert_eq!(open_prf_slot(&p, &cred(2), Purpose::AccountKey, "acct:a", &s).unwrap_err(), KeyError::Open);
        assert_eq!(open_prf_slot(&p, &cred(1), Purpose::AccountKey, "acct:b", &s).unwrap_err(), KeyError::Open);
        assert_eq!(open_prf_slot(&p, &cred(1), Purpose::MemberKey, "acct:a", &s).unwrap_err(), KeyError::Open);
        assert_eq!(open_prf_slot(&output(), &cred(1), Purpose::AccountKey, "acct:a", &s).unwrap_err(), KeyError::Open);
    }

    #[test]
    fn relay_opens_only_for_its_app_flow_and_passkey() {
        let (app, other) = (X25519Pair::generate(), X25519Pair::generate());
        let (f, p) = (Uuid::new_v4(), output());
        let s = seal_relay(&app.public(), f, &cred(1), &p).unwrap();
        assert_eq!(s.len(), RELAY_LEN);
        assert_eq!(open_relay(&app, f, &cred(1), &s).unwrap().bytes(), p.bytes());
        assert!(open_relay(&other, f, &cred(1), &s).is_err());
        assert!(open_relay(&app, Uuid::new_v4(), &cred(1), &s).is_err());
        assert!(open_relay(&app, f, &cred(2), &s).is_err());
        let mut t = s.clone();
        t[40] ^= 1;
        assert!(open_relay(&app, f, &cred(1), &t).is_err());
        assert!(open_relay(&app, f, &cred(1), &s[1..]).is_err());
    }
}
