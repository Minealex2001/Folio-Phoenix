//! Well-made objects with bytes changed, cut or swapped: they reach further into the parsers than loose bytes do
//! (those are tried next to each parser). `FOLIO_FUZZ_CASES` changes how many are tried.

use folio_cloud_proto::keys::NotebookKeys;
use folio_cloud_proto::seal::{self, SigningKeyPair};
use folio_cloud_proto::wire::{self, ClientMsg, Reject, ServerMsg, Sub};
use folio_cloud_proto::{DeviceSigner, Kind, Uuid};
use proptest::prelude::*;

type Edits = Vec<(prop::sample::Index, u8, u8)>;

fn edits() -> impl Strategy<Value = Edits> {
    proptest::collection::vec((any::<prop::sample::Index>(), 0u8..5, any::<u8>()), 1..8)
}

fn damage(b: &mut Vec<u8>, e: &Edits) {
    for (i, how, x) in e {
        if b.is_empty() {
            return;
        }
        let i = i.index(b.len());
        match how {
            0 => b[i] ^= x | 1,
            1 => b[i] = [0, 1, 0x7f, 0x80, 0xff][*x as usize % 5],
            2 => b.truncate(i),
            3 => b.insert(i, *x),
            _ => {
                b.remove(i);
            }
        }
    }
}

fn cases() -> u32 {
    std::env::var("FOLIO_FUZZ_CASES").ok().and_then(|v| v.parse().ok()).unwrap_or(256)
}

proptest! {
    #![proptest_config(ProptestConfig { cases: cases(), failure_persistence: None, ..ProptestConfig::default() })]

    /// Nothing altered passes for what the device signed, and the ciphertext says nothing either.
    #[test]
    fn an_altered_batch_is_never_taken(e in edits(), snapshot in any::<bool>(), plain in proptest::collection::vec(any::<u8>(), 0..3000)) {
        let keys = NotebookKeys::derive(&[1; 32], Uuid::from_bytes([4; 16]), 1);
        let device = SigningKeyPair::from_seed(Uuid::from_bytes([5; 16]), &[2; 32]);
        let kind = if snapshot { Kind::Snapshot } else { Kind::Batch };
        let good = seal::seal(kind, &keys, &device, 7, b"*", &plain).unwrap();
        let mut bad = good.clone();
        damage(&mut bad, &e);
        if let Ok(p) = seal::parse(&bad) {
            let _ = p.header.aux_str();
            let opened = p.open(&keys, 1 << 20);
            if bad != good {
                prop_assert!(p.verify(&device.public_key()).is_err());
            }
            if let Ok(o) = opened {
                prop_assert_eq!(o, plain);
            }
        }
    }

    #[test]
    fn altered_frames_never_panic(e in edits(), n in any::<u64>(), b in proptest::collection::vec(any::<u8>(), 0..200)) {
        let nb = Uuid::from_bytes([1; 16]);
        for m in [
            ClientMsg::Hello { minor: 1, device: nb, session: "s".into(), subs: vec![Sub { notebook: nb, cursor: n }] },
            ClientMsg::Push { notebook: nb, batch: b.clone() },
            ClientMsg::Subscribe { subs: vec![Sub { notebook: nb, cursor: n }; 3] },
        ] {
            let mut f = wire::encode(&m);
            damage(&mut f, &e);
            // What is understood can be said again.
            if let Ok(m) = wire::decode::<ClientMsg>(&f) {
                prop_assert_eq!(wire::decode::<ClientMsg>(&wire::encode(&m)).unwrap(), m);
            }
        }
        for m in [ServerMsg::Batch { notebook: nb, seq: n, batch: b }, ServerMsg::Rejected { notebook: nb, counter: n, reason: Reject::QuotaExceeded { quota: n, used: 1 } }] {
            let mut f = wire::encode(&m);
            damage(&mut f, &e);
            if let Ok(m) = wire::decode::<ServerMsg>(&f) {
                prop_assert_eq!(wire::decode::<ServerMsg>(&wire::encode(&m)).unwrap(), m);
            }
        }
    }
}

/// Lengths that promise what is not there: refused without asking for the memory, and nesting without an end.
#[test]
fn huge_lengths_and_depths_are_refused() {
    for head in [0x5bu8, 0x7b, 0x9b, 0xbb] {
        let mut f = vec![wire::PROTO_MAJOR, head];
        f.extend((u64::MAX / 2).to_be_bytes());
        assert!(wire::decode::<ClientMsg>(&f).is_err());
    }
    for byte in [0x81u8, 0xa1, 0xc1, 0x9f] {
        let mut f = vec![wire::PROTO_MAJOR];
        f.extend(vec![byte; 1 << 20]);
        assert!(wire::decode::<ClientMsg>(&f).is_err());
    }
}
