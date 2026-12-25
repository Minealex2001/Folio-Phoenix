//! Small building blocks of the account and key formats (docs/FOLIO_CLOUD_CRIPTO.md): HKDF with
//! domain labels, wrapping a 32-byte secret with XChaCha20-Poly1305, HPKE (RFC 9180) to an X25519
//! key, Ed25519 signatures with a context, and constant-time comparison. Nothing here is a new
//! construction: each function is one call of a RustCrypto or `hpke` primitive with fixed labels.

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use ed25519_dalek::{Signature, Signer as _, SigningKey, VerifyingKey};
use hkdf::Hkdf;
use hpke::{Deserializable as _, Kem as _, OpModeR, OpModeS, Serializable as _};
use sha2::Sha256;
use subtle::ConstantTimeEq as _;
use zeroize::Zeroizing;

/// HPKE suite: DHKEM(X25519, HKDF-SHA256), HKDF-SHA256, ChaCha20-Poly1305 (RFC 9180 7.1–7.3).
pub type HpkeKem = hpke::kem::X25519HkdfSha256;
type HpkeKdf = hpke::kdf::HkdfSha256;
type HpkeAead = hpke::aead::ChaCha20Poly1305;

/// Bytes HPKE adds to a plaintext: the encapsulated key (32) and the AEAD tag (16).
pub const HPKE_OVERHEAD: usize = 32 + 16;
/// Bytes [`wrap`] adds to a plaintext: version byte, nonce (24) and tag (16).
pub const WRAP_OVERHEAD: usize = 1 + 24 + 16;
const WRAP_VERSION: u8 = 1;

/// Why a key operation failed. Never says more than that (no oracle about which byte was wrong).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyError {
    /// The bytes do not have the expected shape or size.
    Malformed,
    /// Authentication failed: wrong key, wrong context, or tampered.
    Open,
    /// A signature does not verify.
    Signature,
}

impl std::fmt::Display for KeyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            KeyError::Malformed => "malformed key material",
            KeyError::Open => "does not open (wrong key or tampered)",
            KeyError::Signature => "signature does not verify",
        })
    }
}

impl std::error::Error for KeyError {}

/// Fresh random bytes from the operating system.
pub fn random<const N: usize>() -> Zeroizing<[u8; N]> {
    let mut b = Zeroizing::new([0u8; N]);
    getrandom::fill(&mut b[..]).expect("operating system random generator failed");
    b
}

/// HKDF-SHA256 with a salt naming the use and an `info` binding the context.
pub fn hkdf32(ikm: &[u8], salt: &[u8], info: &[&[u8]]) -> Zeroizing<[u8; 32]> {
    let mut out = Zeroizing::new([0u8; 32]);
    let info: Vec<u8> = info.concat();
    Hkdf::<Sha256>::new(Some(salt), ikm).expand(&info, &mut out[..]).expect("32 bytes is a valid HKDF-SHA256 length");
    out
}

/// Wrap a secret with a 32-byte key: `version (1) || nonce (24) || XChaCha20-Poly1305(key, nonce,
/// secret, AD = ad)`. The AD names what is wrapped and for whom, so a wrap moved to another slot,
/// account or notebook does not open.
pub fn wrap(key: &[u8; 32], ad: &[u8], secret: &[u8]) -> Vec<u8> {
    let nonce = random::<24>();
    let ct = XChaCha20Poly1305::new(key.into())
        .encrypt(&XNonce::from(*nonce), Payload { msg: secret, aad: ad })
        .expect("XChaCha20-Poly1305 encryption of a small secret cannot fail");
    let mut out = Vec::with_capacity(WRAP_OVERHEAD + secret.len());
    out.push(WRAP_VERSION);
    out.extend_from_slice(&nonce[..]);
    out.extend_from_slice(&ct);
    out
}

/// Open what [`wrap`] made. `expect_len`: the secret's size (anything else is refused).
pub fn unwrap(key: &[u8; 32], ad: &[u8], wrapped: &[u8], expect_len: usize) -> Result<Zeroizing<Vec<u8>>, KeyError> {
    if wrapped.len() != WRAP_OVERHEAD + expect_len || wrapped[0] != WRAP_VERSION {
        return Err(KeyError::Malformed);
    }
    let nonce: [u8; 24] = wrapped[1..25].try_into().expect("24 bytes");
    let pt = XChaCha20Poly1305::new(key.into()).decrypt(&XNonce::from(nonce), Payload { msg: &wrapped[25..], aad: ad }).map_err(|_| KeyError::Open)?;
    Ok(Zeroizing::new(pt))
}

/// [`unwrap`] of a 32-byte secret.
pub fn unwrap32(key: &[u8; 32], ad: &[u8], wrapped: &[u8]) -> Result<Zeroizing<[u8; 32]>, KeyError> {
    let v = unwrap(key, ad, wrapped, 32)?;
    let mut out = Zeroizing::new([0u8; 32]);
    out.copy_from_slice(&v);
    Ok(out)
}

/// An X25519 key pair for HPKE (an account identity or a member key).
pub struct X25519Pair {
    secret: Zeroizing<[u8; 32]>,
    public: [u8; 32],
}

impl X25519Pair {
    pub fn generate() -> X25519Pair {
        let (sk, pk) = HpkeKem::gen_keypair();
        let mut secret = Zeroizing::new([0u8; 32]);
        secret.copy_from_slice(&sk.to_bytes());
        X25519Pair { secret, public: pk.to_bytes().into() }
    }

    /// From the 32 private bytes (as [`X25519Pair::secret`] gave them).
    pub fn from_secret(secret: &[u8; 32]) -> Result<X25519Pair, KeyError> {
        let sk = <HpkeKem as hpke::Kem>::PrivateKey::from_bytes(secret).map_err(|_| KeyError::Malformed)?;
        let pk = HpkeKem::sk_to_pk(&sk);
        Ok(X25519Pair { secret: Zeroizing::new(*secret), public: pk.to_bytes().into() })
    }

    pub fn secret(&self) -> &[u8; 32] {
        &self.secret
    }

    pub fn public(&self) -> [u8; 32] {
        self.public
    }
}

impl std::fmt::Debug for X25519Pair {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "X25519Pair(public {})", hex(&self.public[..8]))
    }
}

/// HPKE base mode, single shot: `enc (32) || ciphertext`. `info` names the use; `aad` binds the
/// context (notebook, epoch, recipient…).
pub fn hpke_seal(recipient: &[u8; 32], info: &[u8], aad: &[u8], plaintext: &[u8]) -> Result<Vec<u8>, KeyError> {
    let pk = <HpkeKem as hpke::Kem>::PublicKey::from_bytes(recipient).map_err(|_| KeyError::Malformed)?;
    let (enc, ct) = hpke::single_shot_seal::<HpkeAead, HpkeKdf, HpkeKem>(&OpModeS::Base, &pk, info, plaintext, aad).map_err(|_| KeyError::Malformed)?;
    let mut out = enc.to_bytes().to_vec();
    out.extend_from_slice(&ct);
    Ok(out)
}

/// Open what [`hpke_seal`] made with the recipient's private key.
pub fn hpke_open(recipient: &X25519Pair, info: &[u8], aad: &[u8], sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>, KeyError> {
    if sealed.len() < HPKE_OVERHEAD {
        return Err(KeyError::Malformed);
    }
    let sk = <HpkeKem as hpke::Kem>::PrivateKey::from_bytes(recipient.secret()).map_err(|_| KeyError::Malformed)?;
    let enc = <HpkeKem as hpke::Kem>::EncappedKey::from_bytes(&sealed[..32]).map_err(|_| KeyError::Malformed)?;
    let pt = hpke::single_shot_open::<HpkeAead, HpkeKdf, HpkeKem>(&OpModeR::Base, &sk, &enc, info, &sealed[32..], aad).map_err(|_| KeyError::Open)?;
    Ok(Zeroizing::new(pt))
}

/// HPKE base mode with AES-128-GCM instead of ChaCha20-Poly1305 (same KEM and KDF; RFC 9180 A.1): what
/// a browser page can seal with WebCrypto alone, which has no ChaCha20. Only for `prf.rs`.
pub(crate) fn hpke_seal_aes(recipient: &[u8; 32], info: &[u8], aad: &[u8], plaintext: &[u8]) -> Result<Vec<u8>, KeyError> {
    let pk = <HpkeKem as hpke::Kem>::PublicKey::from_bytes(recipient).map_err(|_| KeyError::Malformed)?;
    let (enc, ct) = hpke::single_shot_seal::<hpke::aead::AesGcm128, HpkeKdf, HpkeKem>(&OpModeS::Base, &pk, info, plaintext, aad).map_err(|_| KeyError::Malformed)?;
    let mut out = enc.to_bytes().to_vec();
    out.extend_from_slice(&ct);
    Ok(out)
}

/// Open what [`hpke_seal_aes`] (or the page) made.
pub(crate) fn hpke_open_aes(recipient: &X25519Pair, info: &[u8], aad: &[u8], sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>, KeyError> {
    if sealed.len() < HPKE_OVERHEAD {
        return Err(KeyError::Malformed);
    }
    let sk = <HpkeKem as hpke::Kem>::PrivateKey::from_bytes(recipient.secret()).map_err(|_| KeyError::Malformed)?;
    let enc = <HpkeKem as hpke::Kem>::EncappedKey::from_bytes(&sealed[..32]).map_err(|_| KeyError::Malformed)?;
    let pt = hpke::single_shot_open::<hpke::aead::AesGcm128, HpkeKdf, HpkeKem>(&OpModeR::Base, &sk, &enc, info, &sealed[32..], aad).map_err(|_| KeyError::Open)?;
    Ok(Zeroizing::new(pt))
}

/// An Ed25519 signing key (an account identity).
pub struct Ed25519Pair {
    key: SigningKey,
}

impl Ed25519Pair {
    pub fn generate() -> Ed25519Pair {
        Ed25519Pair { key: SigningKey::from_bytes(&random::<32>()) }
    }

    pub fn from_seed(seed: &[u8; 32]) -> Ed25519Pair {
        Ed25519Pair { key: SigningKey::from_bytes(seed) }
    }

    pub fn seed(&self) -> Zeroizing<[u8; 32]> {
        Zeroizing::new(self.key.to_bytes())
    }

    pub fn public(&self) -> [u8; 32] {
        self.key.verifying_key().to_bytes()
    }

    /// Sign `context || msg` (the context ends in a NUL byte, so no context is a prefix of another).
    pub fn sign(&self, context: &[u8], msg: &[u8]) -> [u8; 64] {
        self.key.sign(&[context, msg].concat()).to_bytes()
    }
}

impl std::fmt::Debug for Ed25519Pair {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Ed25519Pair(public {})", hex(&self.public()[..8]))
    }
}

/// Verify an Ed25519 signature made by [`Ed25519Pair::sign`] (strict verification).
pub fn verify(public: &[u8; 32], context: &[u8], msg: &[u8], sig: &[u8]) -> Result<(), KeyError> {
    let key = VerifyingKey::from_bytes(public).map_err(|_| KeyError::Malformed)?;
    let sig: [u8; 64] = sig.try_into().map_err(|_| KeyError::Malformed)?;
    key.verify_strict(&[context, msg].concat(), &Signature::from_bytes(&sig)).map_err(|_| KeyError::Signature)
}

/// Constant-time equality of two byte strings (lengths are not secret).
pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && bool::from(a.ct_eq(b))
}

/// HMAC-SHA256 (key confirmation of `link.rs`).
pub fn hmac(key: &[u8; 32], msg: &[u8]) -> [u8; 32] {
    use hmac::{KeyInit as _, Mac as _};
    let mut m = <hmac::Hmac<Sha256>>::new_from_slice(key).expect("HMAC takes any key length");
    m.update(msg);
    m.finalize().into_bytes().into()
}

/// Unpadded base64url (WebAuthn's text form of byte strings).
pub fn b64url(b: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b)
}

pub fn b64url_decode(s: &str) -> Result<Vec<u8>, KeyError> {
    use base64::Engine as _;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(s).map_err(|_| KeyError::Malformed)
}

pub fn unb64url(s: &str) -> Option<Vec<u8>> {
    use base64::Engine as _;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(s).ok()
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(s: &str) -> Vec<u8> {
        unhex(s).unwrap()
    }

    /// RFC 9180, A.2.1 (DHKEM(X25519, HKDF-SHA256), HKDF-SHA256, ChaCha20-Poly1305, base mode):
    /// the receiver key derived from ikmR, and the first encryption (sequence 0) opened with it.
    #[test]
    fn hpke_rfc9180_a2_vector() {
        let (sk, pk) = HpkeKem::derive_keypair(&h("1ac01f181fdf9f352797655161c58b75c656a6cc2716dcb66372da835542e1df"));
        assert_eq!(pk.to_bytes().to_vec(), h("4310ee97d88cc1f088a5576c77ab0cf5c3ac797f3d95139c6c84b5429c59662a"), "pkRm");
        // skRm as the RFC prints it, with X25519 clamping applied (the crate stores it clamped; the
        // last byte's top bit is cleared).
        let mut sk_rfc = h("8057991eef8f1f1af18f4a9491d16a1ce333f695d4db8e38da75975c4478e0fb");
        sk_rfc[31] &= 0x7f;
        assert_eq!(sk.to_bytes().to_vec(), sk_rfc, "skRm");
        let pair = X25519Pair::from_secret(&sk.to_bytes().into()).unwrap();
        let mut sealed = h("1afa08d3dec047a643885163f1180476fa7ddb54c6a8029ea33f95796bf2ac4a");
        sealed.extend(h("1c5250d8034ec2b784ba2cfd69dbdb8af406cfe3ff938e131f0def8c8b60b4db21993c62ce81883d2dd1b51a28"));
        let info = h("4f6465206f6e2061204772656369616e2055726e");
        let pt = hpke_open(&pair, &info, &h("436f756e742d30"), &sealed).unwrap();
        assert_eq!(pt.to_vec(), h("4265617574792069732074727574682c20747275746820626561757479"));
        // Another AAD or info: refused.
        assert_eq!(hpke_open(&pair, &info, b"Count-1", &sealed).unwrap_err(), KeyError::Open);
        assert_eq!(hpke_open(&pair, b"other", &h("436f756e742d30"), &sealed).unwrap_err(), KeyError::Open);
    }

    /// RFC 9180, A.1.1 and A.1.1.1 (sequence number 0): the suite of the browser page.
    #[test]
    fn hpke_rfc9180_a1_vector() {
        let mut sk: [u8; 32] = h("4612c550263fc8ad58375df3f557aac531d26850903e55a9f23f21d8534e8ac8").try_into().unwrap();
        sk[0] &= 0xf8;
        sk[31] = sk[31] & 0x7f | 0x40;
        let pair = X25519Pair::from_secret(&sk).unwrap();
        assert_eq!(pair.public().to_vec(), h("3948cfe0ad1ddb695d780e59077195da6c56506b027329794ab02bca80815c4d"), "pkRm");
        let mut sealed = h("37fda3567bdbd628e88668c3c8d7e97d1d1253b6d4ea6d44c150f741f1bf4431");
        sealed.extend(h("f938558b5d72f1a23810b4be2ab4f84331acc02fc97babc53a52ae8218a355a96d8770ac83d07bea87e13c512a"));
        let pt = hpke_open_aes(&pair, &h("4f6465206f6e2061204772656369616e2055726e"), &h("436f756e742d30"), &sealed).unwrap();
        assert_eq!(pt.to_vec(), h("4265617574792069732074727574682c20747275746820626561757479"));
    }

    /// RFC 8032, 7.1, TEST 1 (empty message), through ed25519-dalek's API.
    #[test]
    fn ed25519_rfc8032_test1() {
        let seed: [u8; 32] = h("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60").try_into().unwrap();
        let k = SigningKey::from_bytes(&seed);
        assert_eq!(k.verifying_key().to_bytes().to_vec(), h("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a"));
        let sig = k.sign(b"").to_bytes();
        assert_eq!(sig.to_vec(), h("e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901555fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b"));
    }

    /// RFC 5869, A.1 (HKDF-SHA256, basic test case), through the hkdf crate this module uses.
    #[test]
    fn hkdf_rfc5869_case1() {
        let mut okm = [0u8; 42];
        Hkdf::<Sha256>::new(Some(&h("000102030405060708090a0b0c")), &h("0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b"))
            .expand(&h("f0f1f2f3f4f5f6f7f8f9"), &mut okm)
            .unwrap();
        assert_eq!(okm.to_vec(), h("3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf34007208d5b887185865"));
    }

    #[test]
    fn hpke_round_trip_and_binding() {
        let r = X25519Pair::generate();
        let s = hpke_seal(&r.public(), b"info", b"aad", b"secret").unwrap();
        assert_eq!(s.len(), HPKE_OVERHEAD + 6);
        assert_eq!(hpke_open(&r, b"info", b"aad", &s).unwrap().to_vec(), b"secret");
        assert_eq!(hpke_open(&X25519Pair::generate(), b"info", b"aad", &s).unwrap_err(), KeyError::Open);
        assert_eq!(hpke_open(&r, b"info", b"aad", &s[..10]).unwrap_err(), KeyError::Malformed);
        let again = X25519Pair::from_secret(r.secret()).unwrap();
        assert_eq!(again.public(), r.public());
    }

    #[test]
    fn wrap_round_trip_and_binding() {
        let k = [7u8; 32];
        let w = wrap(&k, b"ad", &[1u8; 32]);
        assert_eq!(w.len(), WRAP_OVERHEAD + 32);
        assert_eq!(*unwrap32(&k, b"ad", &w).unwrap(), [1u8; 32]);
        assert_eq!(unwrap32(&k, b"other ad", &w).unwrap_err(), KeyError::Open);
        assert_eq!(unwrap32(&[8u8; 32], b"ad", &w).unwrap_err(), KeyError::Open);
        assert_eq!(unwrap(&k, b"ad", &w, 31).unwrap_err(), KeyError::Malformed);
        let mut t = w.clone();
        t[0] = 2;
        assert_eq!(unwrap32(&k, b"ad", &t).unwrap_err(), KeyError::Malformed);
    }

    #[test]
    fn signatures_bind_the_context() {
        let k = Ed25519Pair::generate();
        let s = k.sign(b"ctx-a\0", b"msg");
        verify(&k.public(), b"ctx-a\0", b"msg", &s).unwrap();
        assert_eq!(verify(&k.public(), b"ctx-b\0", b"msg", &s).unwrap_err(), KeyError::Signature);
        assert_eq!(verify(&k.public(), b"ctx-a\0", b"msg", &s[..63]).unwrap_err(), KeyError::Malformed);
        assert!(ct_eq(b"abc", b"abc") && !ct_eq(b"abc", b"abd") && !ct_eq(b"ab", b"abc"));
    }
}
