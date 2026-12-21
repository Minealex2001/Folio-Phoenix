//! «Usar un equipo con sesión» (docs/FOLIO_CLOUD_CRIPTO.md): a signed-in device gives the account key
//! to a new one through the server, with a code the person reads on the first and types on the second.
//!
//! The code is 12 Crockford base32 characters, `LLLL-SSSS-SSSS`: 4 that find the attempt (the server
//! sees them) and 8 that are the secret (40 bits, never sent). A 40-bit secret cannot be used as a
//! key: it goes into **SPAKE2** (Ed25519 group, the `spake2` crate), where each run lets whoever sits in
//! the middle try one guess and nothing can be tried offline.
//!
//! 1. The host (signed-in device, side A) shows the code and sends `pA`.
//! 2. The guest (new device, side B), given the code, answers `pB` and its confirmation `cB`.
//! 3. The host checks `cB`. Only then it sends its confirmation `cA` and the account key wrapped with
//!    a key from the exchange. The guest checks `cA` and opens it.
//!
//! A wrong code costs one run; the host starts another with a fresh `pA`, [`MAX_TRIES`] in all.
//!
//! **Bound context** ([`LinkContext`]): account, attempt id, run number, locator and both devices' ids and
//! Ed25519 keys are the identities of SPAKE2 and the AD of the wrap. If the server tells the two sides
//! different things (another device key, another account), their keys differ and nothing opens.
//!
//! **Key confirmation** is ours because the crate has none (RFC 9382 section 4 requires it): HMAC-SHA256
//! of context and both messages, with one key per side, both from HKDF of the SPAKE2 output.

use spake2::{Ed25519Group, Identity, Password, Spake2};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::account::AccountKey;
use crate::crypto::{self, KeyError};

const LINK_SALT: &[u8] = b"folio-cloud/link/v1";
const LINK_CTX: &[u8] = b"folio-cloud/link/v1\0";
const B32: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
/// Wrong codes before the attempt is over.
pub const MAX_TRIES: u32 = 3;
pub const LOCATOR_LEN: usize = 4;
const SECRET_LEN: usize = 8;
/// Size of a SPAKE2 message (side byte and point).
pub const PAKE_LEN: usize = 33;

/// The code: a locator and a secret.
#[derive(Clone, PartialEq, Eq)]
pub struct LinkCode {
    text: Zeroizing<String>,
}

impl std::fmt::Debug for LinkCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("LinkCode(..)")
    }
}

impl LinkCode {
    pub fn generate() -> LinkCode {
        // 32 symbols: 5 bits of each byte, uniform.
        let r = crypto::random::<{ LOCATOR_LEN + SECRET_LEN }>();
        LinkCode { text: Zeroizing::new(r.iter().map(|b| B32[(b & 31) as usize] as char).collect()) }
    }

    /// What someone typed: any case, spaces and dashes ignored, `O` as `0`, `I` and `L` as `1`.
    pub fn parse(s: &str) -> Result<LinkCode, KeyError> {
        if s.len() > 100 {
            return Err(KeyError::Malformed);
        }
        let mut t = Zeroizing::new(String::with_capacity(LOCATOR_LEN + SECRET_LEN));
        for c in s.chars().filter(|c| *c != '-' && !c.is_whitespace()) {
            let c = match c.to_ascii_uppercase() {
                'O' => '0',
                'I' | 'L' => '1',
                x => x,
            };
            if !c.is_ascii() || !B32.contains(&(c as u8)) || t.len() == LOCATOR_LEN + SECRET_LEN {
                return Err(KeyError::Malformed);
            }
            t.push(c);
        }
        if t.len() != LOCATOR_LEN + SECRET_LEN {
            return Err(KeyError::Malformed);
        }
        Ok(LinkCode { text: t })
    }

    /// `LLLL-SSSS-SSSS`, to show.
    pub fn to_text(&self) -> Zeroizing<String> {
        Zeroizing::new(format!("{}-{}-{}", &self.text[..4], &self.text[4..8], &self.text[8..]))
    }

    /// The part the server may see.
    pub fn locator(&self) -> &str {
        &self.text[..LOCATOR_LEN]
    }

    fn password(&self) -> Password {
        Password::new(&self.text.as_bytes()[LOCATOR_LEN..])
    }
}

/// One of the two devices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Party {
    pub device: Uuid,
    pub key: [u8; 32],
}

/// What both sides must agree on besides the code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkContext {
    pub account: Uuid,
    pub link: Uuid,
    /// The run: 1, then 2 and 3 after a wrong code.
    pub run: u32,
    pub locator: String,
    pub host: Party,
    pub guest: Party,
}

impl LinkContext {
    /// Every field has a fixed size but the locator, which is last.
    fn bytes(&self) -> Vec<u8> {
        [
            LINK_CTX,
            self.account.as_bytes(),
            self.link.as_bytes(),
            &self.run.to_be_bytes(),
            self.host.device.as_bytes(),
            &self.host.key,
            self.guest.device.as_bytes(),
            &self.guest.key,
            self.locator.as_bytes(),
        ]
        .concat()
    }

    fn identities(&self) -> (Identity, Identity) {
        let c = self.bytes();
        (Identity::new(&[&c[..], b"\0host"].concat()), Identity::new(&[&c[..], b"\0guest"].concat()))
    }
}

struct Keys {
    confirm_host: Zeroizing<[u8; 32]>,
    confirm_guest: Zeroizing<[u8; 32]>,
    wrap: Zeroizing<[u8; 32]>,
    transcript: Vec<u8>,
}

fn keys(shared: Vec<u8>, ctx: &LinkContext, pa: &[u8], pb: &[u8]) -> Keys {
    let shared = Zeroizing::new(shared);
    let c = ctx.bytes();
    let k = |label: &[u8]| crypto::hkdf32(&shared, LINK_SALT, &[label, b"\0", &c]);
    Keys { confirm_host: k(b"confirm-host"), confirm_guest: k(b"confirm-guest"), wrap: k(b"wrap"), transcript: [&c[..], pa, pb].concat() }
}

/// The host's side of one run, waiting for the guest's answer.
pub struct HostRun {
    state: Spake2<Ed25519Group>,
    ctx: LinkContext,
    pa: Vec<u8>,
}

impl HostRun {
    pub fn start(code: &LinkCode, ctx: LinkContext) -> HostRun {
        let (a, b) = ctx.identities();
        let (state, pa) = Spake2::<Ed25519Group>::start_a(&code.password(), &a, &b);
        HostRun { state, ctx, pa }
    }

    /// `pA`.
    pub fn message(&self) -> &[u8] {
        &self.pa
    }

    /// Check the guest's confirmation; if it knew the code, the host's own and the wrapped account key.
    /// `Err(Open)`: a wrong code (or a tampered message). Nothing about the code leaves in that case.
    pub fn finish(self, pb: &[u8], confirm_guest: &[u8], ak: &AccountKey) -> Result<(Vec<u8>, Vec<u8>), KeyError> {
        let shared = self.state.finish(pb).map_err(|_| KeyError::Open)?;
        let k = keys(shared, &self.ctx, &self.pa, pb);
        if !crypto::ct_eq(&crypto::hmac(&k.confirm_guest, &k.transcript), confirm_guest) {
            return Err(KeyError::Open);
        }
        Ok((crypto::hmac(&k.confirm_host, &k.transcript).to_vec(), crypto::wrap(&k.wrap, &self.ctx.bytes(), ak.bytes())))
    }
}

/// The guest's side after answering, waiting for the account key.
pub struct GuestRun {
    keys: Keys,
    ctx: LinkContext,
}

impl GuestRun {
    /// Answer `pA` with the typed code: (state, `pB`, `cB`).
    pub fn answer(code: &LinkCode, ctx: LinkContext, pa: &[u8]) -> Result<(GuestRun, Vec<u8>, Vec<u8>), KeyError> {
        let (a, b) = ctx.identities();
        let (state, pb) = Spake2::<Ed25519Group>::start_b(&code.password(), &a, &b);
        let keys = keys(state.finish(pa).map_err(|_| KeyError::Malformed)?, &ctx, pa, &pb);
        let confirm = crypto::hmac(&keys.confirm_guest, &keys.transcript).to_vec();
        Ok((GuestRun { keys, ctx }, pb, confirm))
    }

    /// Check that the host knew the code too and open the account key.
    pub fn finish(self, confirm_host: &[u8], wrapped: &[u8]) -> Result<AccountKey, KeyError> {
        if !crypto::ct_eq(&crypto::hmac(&self.keys.confirm_host, &self.keys.transcript), confirm_host) {
            return Err(KeyError::Open);
        }
        Ok(AccountKey::from_bytes(&*crypto::unwrap32(&self.keys.wrap, &self.ctx.bytes(), wrapped)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn ctx(code: &LinkCode) -> LinkContext {
        let p = |b: u8| Party { device: Uuid::from_bytes([b; 16]), key: [b; 32] };
        LinkContext { account: Uuid::from_bytes([1; 16]), link: Uuid::from_bytes([2; 16]), run: 1, locator: code.locator().into(), host: p(3), guest: p(4) }
    }

    #[test]
    fn right_code_gives_the_account_key() {
        let (code, ak) = (LinkCode::generate(), AccountKey::generate());
        let h = HostRun::start(&code, ctx(&code));
        let typed = LinkCode::parse(&code.to_text().to_lowercase()).unwrap();
        let pa = h.message().to_vec();
        assert_eq!(pa.len(), PAKE_LEN);
        let (g, pb, cb) = GuestRun::answer(&typed, ctx(&code), &pa).unwrap();
        let (ca, w) = h.finish(&pb, &cb, &ak).unwrap();
        assert_eq!(g.finish(&ca, &w).unwrap().bytes(), ak.bytes());
    }

    #[test]
    fn wrong_code_and_altered_messages_open_nothing() {
        let ak = AccountKey::generate();
        let code = LinkCode::generate();
        // Another secret, same locator.
        let mut other = LinkCode::generate();
        other.text = Zeroizing::new(format!("{}{}", code.locator(), &other.text[4..]));
        let h = HostRun::start(&code, ctx(&code));
        let (_, pb, cb) = GuestRun::answer(&other, ctx(&code), &h.message().to_vec()).unwrap();
        assert_eq!(h.finish(&pb, &cb, &ak).unwrap_err(), KeyError::Open);
        // Each message altered in turn.
        for (what, i) in [("pa", 5), ("pb", 5), ("cb", 0), ("ca", 0), ("w", 40)] {
            let h = HostRun::start(&code, ctx(&code));
            let flip = |name: &str, v: &[u8]| {
                let mut v = v.to_vec();
                if name == what {
                    v[i] ^= 1;
                }
                v
            };
            let Ok((g, pb, cb)) = GuestRun::answer(&code, ctx(&code), &flip("pa", h.message())) else { continue };
            let Ok((ca, w)) = h.finish(&flip("pb", &pb), &flip("cb", &cb), &ak) else { continue };
            assert!(g.finish(&flip("ca", &ca), &flip("w", &w)).is_err(), "{what}");
        }
    }

    #[test]
    fn every_context_field_is_bound() {
        let (code, ak) = (LinkCode::generate(), AccountKey::generate());
        let base = ctx(&code);
        let x = Uuid::from_bytes([9; 16]);
        let changed = [
            LinkContext { account: x, ..base.clone() },
            LinkContext { link: x, ..base.clone() },
            LinkContext { run: 2, ..base.clone() },
            LinkContext { locator: "0000".into(), ..base.clone() },
            LinkContext { host: Party { key: [9; 32], ..base.host }, ..base.clone() },
            LinkContext { guest: Party { device: x, ..base.guest }, ..base.clone() },
            LinkContext { guest: Party { key: [9; 32], ..base.guest }, ..base.clone() },
        ];
        for c in changed {
            let h = HostRun::start(&code, base.clone());
            let (_, pb, cb) = GuestRun::answer(&code, c.clone(), &h.message().to_vec()).unwrap();
            assert_eq!(h.finish(&pb, &cb, &ak).unwrap_err(), KeyError::Open, "{c:?}");
        }
    }

    #[test]
    fn codes_parse_as_typed() {
        let c = LinkCode::parse("oil0 abcd-efgh").unwrap();
        assert_eq!(&*c.to_text(), "0110-ABCD-EFGH");
        for bad in ["", "0110-ABCD-EFG", "0110-ABCD-EFGHJ", "0110-ABCD-EFGU", "0110-ABCD-EFGñ"] {
            assert!(LinkCode::parse(bad).is_err(), "{bad}");
        }
        assert_eq!(format!("{c:?}"), "LinkCode(..)");
    }

    proptest! {
        #[test]
        fn garbage_never_panics(pa in proptest::collection::vec(any::<u8>(), 0..80), b in proptest::collection::vec(any::<u8>(), 0..80), s in ".{0,40}") {
            let _ = LinkCode::parse(&s);
            let code = LinkCode::generate();
            let _ = GuestRun::answer(&code, ctx(&code), &pa);
            prop_assert!(HostRun::start(&code, ctx(&code)).finish(&pa, &b, &AccountKey::generate()).is_err());
        }
    }
}
