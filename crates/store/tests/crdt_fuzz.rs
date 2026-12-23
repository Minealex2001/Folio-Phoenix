//! Damaged and hostile changes: whoever has a notebook's key can seal anything, so what arrives after
//! opening a batch is not trusted. Whatever it says, the store must not panic, must not stop at it (the batch
//! would come again for ever) and must stay in step with its documents.
//!
//! `FOLIO_FUZZ_CASES` changes how many are tried.

use folio_core::Block;
use folio_store::{Store, StoreOptions, Synchronous};
use loro::{Container, ContainerID, ExportMode, LoroDoc, LoroValue};
use proptest::prelude::*;
use tempfile::TempDir;

fn store(dir: &TempDir, name: &str) -> Store {
    Store::create(dir.path().join(format!("{name}.db")), StoreOptions { synchronous: Synchronous::Off, device: Some(name.into()), ..Default::default() }).unwrap()
}

fn cases() -> u32 {
    std::env::var("FOLIO_FUZZ_CASES").ok().and_then(|v| v.parse().ok()).unwrap_or(128)
}

/// XXH32 (<https://github.com/Cyan4973/xxHash/blob/dev/doc/xxhash_spec.md>), the sum Loro puts in its updates.
fn xxh32(b: &[u8], seed: u32) -> u32 {
    const P: [u32; 5] = [0x9E3779B1, 0x85EBCA77, 0xC2B2AE3D, 0x27D4EB2F, 0x165667B1];
    let word = |b: &[u8]| u32::from_le_bytes(b[..4].try_into().unwrap());
    let mut rest = b;
    let mut h = if b.len() >= 16 {
        let mut v = [seed.wrapping_add(P[0]).wrapping_add(P[1]), seed.wrapping_add(P[1]), seed, seed.wrapping_sub(P[0])];
        while rest.len() >= 16 {
            for (i, x) in v.iter_mut().enumerate() {
                *x = x.wrapping_add(word(&rest[i * 4..]).wrapping_mul(P[1])).rotate_left(13).wrapping_mul(P[0]);
            }
            rest = &rest[16..];
        }
        v[0].rotate_left(1).wrapping_add(v[1].rotate_left(7)).wrapping_add(v[2].rotate_left(12)).wrapping_add(v[3].rotate_left(18))
    } else {
        seed.wrapping_add(P[4])
    };
    h = h.wrapping_add(b.len() as u32);
    while rest.len() >= 4 {
        h = h.wrapping_add(word(rest).wrapping_mul(P[2])).rotate_left(17).wrapping_mul(P[3]);
        rest = &rest[4..];
    }
    for x in rest {
        h = h.wrapping_add((*x as u32).wrapping_mul(P[4])).rotate_left(11).wrapping_mul(P[0]);
    }
    h = (h ^ (h >> 15)).wrapping_mul(P[1]);
    h = (h ^ (h >> 13)).wrapping_mul(P[2]);
    h ^ (h >> 16)
}

/// Where each of Loro's updates is inside the envelope: every "loro" with a good sum up to some length field.
fn updates(env: &[u8]) -> Vec<(usize, usize)> {
    let mut v = Vec::new();
    for i in 4..env.len().saturating_sub(22) {
        if &env[i..i + 4] == b"loro" {
            let n = u32::from_le_bytes(env[i - 4..i].try_into().unwrap()) as usize;
            if i + n <= env.len() && n >= 22 && sum(&env[i..i + n]) == env[i + 16..i + 20] {
                v.push((i, n));
            }
        }
    }
    v
}

fn sum(update: &[u8]) -> [u8; 4] {
    xxh32(&update[20..], u32::from_le_bytes(*b"LORO")).to_le_bytes()
}

fn block(id: &str, kind: &str, text: &str) -> Block {
    Block { id: id.into(), kind: kind.into(), text: text.into(), depth: 0, checked: None, extra: Default::default() }
}

/// Two devices alike, and what the first one changed since.
fn scene(dir: &TempDir) -> (Store, Vec<u8>, Vec<u8>) {
    let (mut a, mut b) = (store(dir, "a"), store(dir, "b"));
    let page = a.create_page(None, "Uno").unwrap().id;
    a.insert_block(&page, None, None, &block("p1", "paragraph", "hola **mundo**")).unwrap();
    a.insert_block(&page, None, None, &block("t1", "task", r#"{"title":"Pan","status":"todo"}"#)).unwrap();
    b.crdt_import(&a.crdt_export_all().unwrap()).unwrap();
    let other = a.create_page(Some(&page), "Dos").unwrap().id;
    a.insert_block(&other, None, None, &block("p2", "paragraph", "texto nuevo con ==color==")).unwrap();
    a.delete_block(&page, "p1").unwrap();
    let bad = a.crdt_export_all().unwrap();
    let third = a.create_page(None, "Tres").unwrap().id;
    a.insert_block(&third, None, None, &block("p3", "paragraph", "después")).unwrap();
    (b, bad, a.crdt_export_all().unwrap())
}

#[test]
fn the_sums_are_found() {
    let dir = TempDir::new().unwrap();
    let (_, bad, _) = scene(&dir);
    assert!(updates(&bad).len() >= 3, "the notebook and its two pages");
}

/// Every container of a document.
fn containers(v: &LoroValue, out: &mut Vec<ContainerID>) {
    match v {
        LoroValue::Map(m) => {
            if let Some(LoroValue::String(s)) = m.get("cid") {
                out.extend(ContainerID::try_from(s.as_str()).ok());
            }
            m.values().for_each(|v| containers(v, out));
        }
        LoroValue::List(l) => l.iter().for_each(|v| containers(v, out)),
        _ => {}
    }
}

/// A value where another was expected.
fn odd(n: u8) -> LoroValue {
    match n % 9 {
        0 => LoroValue::Null,
        1 => true.into(),
        2 => i64::MIN.into(),
        3 => LoroValue::Double(f64::NAN),
        4 => "".into(),
        5 => "\u{0}\u{1f}{\"a\":[".into(),
        6 => "z".repeat(5000).into(),
        7 => LoroValue::List(vec![LoroValue::Null, 1i64.into()].into()),
        _ => LoroValue::Binary(vec![0, 255].into()),
    }
}

/// Well-made changes that make no sense, written as a member who may write.
fn nonsense(update: &[u8], what: &[(prop::sample::Index, prop::sample::Index, u8)]) -> Vec<u8> {
    let doc = LoroDoc::new();
    doc.import(update).unwrap();
    let peer = *doc.oplog_vv().iter().next().unwrap().0;
    doc.set_peer_id(peer).unwrap();
    for (c, k, n) in what {
        let mut all = Vec::new();
        containers(&doc.get_deep_value_with_id(), &mut all);
        let Some(Some(c)) = (!all.is_empty()).then(|| doc.get_container(c.get(&all).clone())) else { continue };
        // Refused by Loro itself: nothing to send.
        let _ = match c {
            Container::Map(m) => {
                let keys: Vec<String> = m.keys().map(|k| k.to_string()).chain(["zz".into(), String::new()]).collect();
                if n % 5 == 0 { m.delete(k.get(&keys)) } else { m.insert(k.get(&keys), odd(*n)) }
            }
            Container::List(l) => l.insert(k.index(l.len() + 1), odd(*n)),
            Container::MovableList(l) => l.insert(k.index(l.len() + 1), odd(*n)),
            Container::Text(t) if n % 2 == 0 && t.len_unicode() > 0 => t.mark(0..1 + k.index(t.len_unicode()), "bold", odd(*n)),
            Container::Text(t) => t.insert(k.index(t.len_unicode() + 1), "\u{0}\u{fffc}**`["),
            Container::Tree(t) => {
                let nodes = t.nodes();
                match (n % 4, nodes.is_empty()) {
                    (_, true) | (0, _) => t.create(None).map(|_| ()),
                    (1, _) => t.delete(*k.get(&nodes)),
                    (2, _) => t.mov(*k.get(&nodes), nodes[0]),
                    _ => t.create(*k.get(&nodes)).map(|_| ()),
                }
            }
            _ => Ok(()),
        };
    }
    doc.commit();
    doc.export(ExportMode::all_updates()).unwrap()
}

proptest! {
    #![proptest_config(ProptestConfig { cases: cases(), max_shrink_iters: 200, failure_persistence: None, ..ProptestConfig::default() })]

    /// Bytes changed inside the documents, with their sums right again.
    #[test]
    fn damaged_documents_do_not_stop_the_notebook(edits in proptest::collection::vec((any::<prop::sample::Index>(), any::<prop::sample::Index>(), any::<u8>()), 1..6)) {
        let dir = TempDir::new().unwrap();
        let (mut b, mut bad, good) = scene(&dir);
        let at = updates(&bad);
        for (d, i, x) in &edits {
            let (start, n) = *d.get(&at);
            bad[start + 20 + i.index(n - 20)] ^= x | 1;
        }
        for (start, n) in at {
            let s = sum(&bad[start..start + n]);
            bad[start + 16..start + 20].copy_from_slice(&s);
        }
        let r = b.crdt_import(&bad);
        prop_assert!(r.is_ok(), "the batch would come again for ever: {:#}", r.unwrap_err());
        let wrong = b.check_crdt_consistency().unwrap();
        prop_assert!(wrong.is_empty(), "{wrong:?}");
        // It goes on working, and good changes still come in.
        b.create_page(None, "Aquí").unwrap();
        prop_assert!(b.crdt_import(&good).is_ok());
        prop_assert!(b.page_tree().unwrap().iter().any(|e| e.meta.title == "Aquí"));
    }

    /// Changes Loro takes that no Folio would write.
    #[test]
    fn nonsense_does_not_stop_the_notebook(doc in any::<prop::sample::Index>(), what in proptest::collection::vec((any::<prop::sample::Index>(), any::<prop::sample::Index>(), any::<u8>()), 1..12)) {
        let dir = TempDir::new().unwrap();
        let (mut b, good, later) = scene(&dir);
        let (start, n) = *doc.get(&updates(&good));
        let new = nonsense(&good[start..start + n], &what);
        let mut bad = good[..start - 4].to_vec();
        bad.extend((new.len() as u32).to_le_bytes());
        bad.extend(new);
        bad.extend(&good[start + n..]);
        let r = b.crdt_import(&bad);
        prop_assert!(r.is_ok(), "the batch would come again for ever: {:#}", r.unwrap_err());
        let wrong = b.check_crdt_consistency().unwrap();
        prop_assert!(wrong.is_empty(), "after the import: {wrong:?}");
        // The notebook can still be read and written, page by page.
        for e in b.page_tree().unwrap() {
            b.load_blocks(&e.meta.id).unwrap();
        }
        let mine = b.create_page(None, "Aquí").unwrap().id;
        b.insert_block(&mine, None, None, &block("mine", "paragraph", "mío")).unwrap();
        let wrong = b.check_crdt_consistency().unwrap();
        prop_assert!(wrong.is_empty(), "after writing: {wrong:?}");
        prop_assert!(b.crdt_export_all().is_ok());
        prop_assert!(b.crdt_import(&later).is_ok());
        prop_assert!(b.page_tree().unwrap().iter().any(|e| e.meta.id == mine));
    }

    /// Any change in the envelope: refused whole or in part.
    #[test]
    fn damaged_envelopes_never_panic(edits in proptest::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 1..8), cut in proptest::option::of(any::<prop::sample::Index>())) {
        let dir = TempDir::new().unwrap();
        let (mut b, mut bad, good) = scene(&dir);
        for (i, x) in &edits {
            let i = i.index(bad.len());
            bad[i] ^= x;
        }
        if let Some(c) = cut {
            bad.truncate(c.index(bad.len()));
        }
        let _ = folio_store::crdt_envelope_sender(&bad);
        let _ = b.crdt_import(&bad);
        prop_assert!(b.check_crdt_consistency().unwrap().is_empty());
        prop_assert!(b.crdt_import(&good).is_ok());
    }
}

/// What it costs to take a change to a large page: `cargo test -p folio-store --test crdt_fuzz -- --ignored --nocapture`.
#[test]
#[ignore = "a measure, by hand"]
fn a_change_to_a_large_page() {
    let dir = TempDir::new().unwrap();
    let (mut a, mut b) = (store(&dir, "a"), store(&dir, "b"));
    let page = a.create_page(None, "Larga").unwrap().id;
    for i in 0..5000 {
        a.insert_block(&page, None, None, &block(&format!("b{i}"), "paragraph", &format!("línea {i} con **algo** de texto dentro"))).unwrap();
    }
    b.crdt_import(&a.crdt_export_all().unwrap()).unwrap();
    for i in 0..3 {
        a.insert_block(&page, None, None, &block(&format!("x{i}"), "paragraph", "una más")).unwrap();
        let bytes = a.crdt_export_all().unwrap();
        let t = std::time::Instant::now();
        b.crdt_import(&bytes).unwrap();
        println!("import: {:?}", t.elapsed());
    }
}
