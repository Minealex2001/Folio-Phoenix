//! How a server of one's own is found at home, without a name or a certificate anybody else vouches for: its
//! address and the fingerprint of its TLS key (`192.168.1.20:23650#K7QM-2XVD-9RTH-4WPA`). The app checks the
//! fingerprint every time, so nobody else in the network can take the server's place.

use sha2::{Digest, Sha256};

/// Without the letters and digits that look alike.
const ABC: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
/// Letters of a fingerprint: 80 bits, which nobody finds another key for.
const LEN: usize = 16;

/// The fingerprint of a certificate's public key (its `SubjectPublicKeyInfo`, DER).
pub fn fingerprint(spki: &[u8]) -> String {
    let h = Sha256::digest(spki);
    let mut n = u128::from_be_bytes(h[..16].try_into().expect("16 bytes"));
    let mut s = String::with_capacity(LEN + 3);
    for i in 0..LEN {
        if i > 0 && i % 4 == 0 {
            s.push('-');
        }
        n = n.rotate_left(5);
        s.push(ABC[(n & 31) as usize] as char);
    }
    s
}

/// A fingerprint as someone typed it, in its one way of being written.
pub fn parse_fingerprint(s: &str) -> Option<String> {
    let c: Vec<char> = s.chars().filter(|c| !matches!(c, '-' | ' ')).map(|c| c.to_ascii_uppercase()).collect();
    if c.len() != LEN || !c.iter().all(|c| c.is_ascii() && ABC.contains(&(*c as u8))) {
        return None;
    }
    Some(c.chunks(4).map(|c| c.iter().collect::<String>()).collect::<Vec<_>>().join("-"))
}

/// What the server's panel gives to paste in Folio: the address, and the fingerprint if it needs one.
/// `None`: it has a `#` and what follows is no fingerprint.
pub fn split_address(s: &str) -> Option<(&str, Option<String>)> {
    match s.trim().split_once('#') {
        None => Some((s.trim(), None)),
        Some((a, f)) => Some((a.trim(), Some(parse_fingerprint(f)?))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fingerprint_is_the_first_80_bits_and_survives_being_typed() {
        let f = fingerprint(b"a key");
        assert_eq!((f.len(), f.matches('-').count()), (19, 3));
        assert_ne!(f, fingerprint(b"another key"));
        let bits = f.chars().filter(|c| *c != '-').fold(0u128, |n, c| n << 5 | ABC.iter().position(|a| *a as char == c).unwrap() as u128);
        assert_eq!(bits.to_be_bytes()[6..], Sha256::digest(b"a key")[..10]);
        assert_eq!(parse_fingerprint(&f.to_lowercase().replace('-', " ")), Some(f.clone()));
        for bad in ["", "AAAA", "AAAA-AAAA-AAAA-AAA0", "AAAA-AAAA-AAAA-AAAAA", "ññññ-AAAA-AAAA-AAAA"] {
            assert_eq!(parse_fingerprint(bad), None, "{bad}");
        }
        assert_eq!(split_address(&format!(" 10.0.0.2:23650#{f} ")), Some(("10.0.0.2:23650", Some(f))));
        assert_eq!(split_address("folio.example.org"), Some(("folio.example.org", None)));
        assert_eq!(split_address("10.0.0.2#nonsense"), None);
    }
}
