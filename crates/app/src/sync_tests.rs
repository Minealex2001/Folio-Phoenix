//! Random editor operations applied to the in-memory document and, through
//! the writer, to a temp store; the reloaded store must equal the document.

use std::time::Duration;

use folio_core::Block;
use folio_store::{Store, StoreOptions};
use serde_json::{Map, Value, json};
use tempfile::TempDir;

use crate::doc::Doc;
use crate::model::{Kind, prepare_blocks};
use crate::shortcuts::Shortcut;
use crate::writer::{SaveState, WriterHandle, WriterOptions};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

fn seed_store(path: &std::path::Path) -> String {
    let mut s = Store::create(path, StoreOptions::default()).unwrap();
    let page = s.create_page(None, "p").unwrap().id;
    let first = format!("{page}_b0");
    let kinds = ["paragraph", "bullet", "numbered", "todo", "h2", "quote", "divider", "code", "table", "toggle"];
    let mut prev = first.clone();
    for (i, k) in kinds.iter().enumerate() {
        let mut extra = Map::new();
        if i % 3 == 0 {
            extra.insert("color".into(), json!("blue"));
        }
        if *k == "table" {
            extra.insert("rows".into(), Value::from(2));
        }
        let b = Block {
            id: format!("{page}_{i}"),
            kind: (*k).into(),
            text: format!("block {i} text é日本"),
            depth: (i % 2) as u32,
            checked: (*k == "todo").then_some(false),
            extra,
        };
        s.insert_block_between(&page, Some(&prev), None, &b).unwrap();
        prev = b.id.clone();
    }
    page
}

fn random_run(seed: u64, steps: usize, empty_start: bool) {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("nb.db");
    let page = seed_store(&path);
    if empty_start {
        let mut s = Store::open(&path, StoreOptions::default()).unwrap();
        let ids: Vec<String> = s.load_blocks(&page).unwrap().into_iter().map(|b| b.id).collect();
        for id in ids {
            s.delete_block(&page, &id).unwrap();
        }
    }
    let w = WriterHandle::spawn(
        &path,
        WriterOptions { debounce: Duration::from_millis(5), max_delay: Duration::from_millis(30), ..Default::default() },
    )
    .unwrap();
    let loaded = Store::open(&path, StoreOptions::default()).unwrap().load_blocks(&page).unwrap();
    let mut doc = Doc::new(prepare_blocks(loaded), Some(&page));
    let mut rng = Rng(seed);
    let mut now = 0u64;
    for step in 0..steps {
        now += 10 + rng.below(2000) as u64;
        let n = doc.blocks.len();
        let ix = rng.below(n.max(1));
        let len = doc.blocks.get(ix).map(|b| b.source.len()).unwrap_or(0);
        let mut at = rng.below(len + 1);
        while !doc.blocks.get(ix).is_none_or(|b| b.source.is_char_boundary(at)) {
            at -= 1;
        }
        // Block selection operations act on a few random roots.
        let roots: Vec<usize> = (0..1 + rng.below(3)).map(|_| rng.below(n.max(1))).collect();
        match rng.below(20) {
            0 | 1 => {
                doc.enter(ix, at..at, now);
            }
            2 => {
                doc.backspace_at_start(ix, ix.checked_sub(1), now);
            }
            3 => {
                doc.delete_at_end(ix, Some(ix + 1), now);
            }
            4..=6 => {
                if let Some(b) = doc.blocks.get(ix) {
                    let mut t = b.source.clone();
                    if rng.below(3) == 0 && !t.is_empty() {
                        let cut = t.char_indices().last().map(|(i, _)| i).unwrap();
                        t.truncate(cut);
                    } else {
                        t.insert_str(at, ["a", "é", "x y", "日", "**"][rng.below(5)]);
                    }
                    doc.edit_text(ix, &t, at..at, at..at, rng.below(4) != 0, now);
                }
            }
            7 => {
                doc.indent(ix, if rng.below(2) == 0 { 1 } else { -1 }, 0..0, now);
            }
            8 => {
                doc.toggle_todo(ix, now);
            }
            9 => {
                let sc = [Shortcut::Bullet, Shortcut::Heading(1), Shortcut::Todo { checked: true }, Shortcut::Quote]
                    [rng.below(4)];
                if doc.blocks.get(ix).is_some_and(|b| b.kind.is_text() && !b.kind.same_family(&sc.kind())) {
                    doc.apply_shortcut(ix, sc, 0, now);
                }
            }
            10 => {
                doc.undo();
            }
            11 => {
                doc.redo();
            }
            12 => {
                doc.delete_roots(&roots, now);
            }
            13 => {
                doc.indent_roots(&roots, if rng.below(2) == 0 { 1 } else { -1 }, now);
            }
            14 => {
                let kinds = [Kind::H1, Kind::Bullet, Kind::Todo, Kind::Paragraph];
                doc.convert_roots(&roots, &kinds[rng.below(4)], now);
            }
            15 => {
                let to = rng.below(n + 1);
                doc.move_roots(&roots, to, rng.below(3) as u32, now);
            }
            16 => {
                doc.move_run(&roots, rng.below(2) == 0, 0..0, now);
            }
            17 => {
                doc.duplicate_blocks(&roots, 0..0, now);
            }
            18 => {
                if let Some(b) = doc.blocks.get(ix) {
                    let items = vec![b.to_core()];
                    doc.insert_copies(rng.below(n + 1), rng.below(2), &items, rng.below(3) as u32, now);
                }
            }
            _ => {
                doc.move_subtree(ix, rng.below(n + 1), rng.below(3) as u32, now);
            }
        }
        w.send_ops(&page, doc.take_ops());
        // sometimes check mid-way, after the writer has caught up
        if step % 37 == 0 {
            assert!(w.flush(Duration::from_secs(10)));
        }
    }
    // a few more undos / redos at the end
    for _ in 0..20 {
        doc.undo();
        w.send_ops(&page, doc.take_ops());
    }
    for _ in 0..10 {
        doc.redo();
        w.send_ops(&page, doc.take_ops());
    }
    assert!(w.flush(Duration::from_secs(10)));
    assert_eq!(w.state(), SaveState::Saved);
    assert_eq!(w.misses(), 0, "seed {seed}");
    let stored = Store::open(&path, StoreOptions::default()).unwrap().load_blocks(&page).unwrap();
    let want = doc.blocks_snapshot();
    assert_eq!(stored.len(), want.len(), "seed {seed}: block count");
    for (i, (a, b)) in stored.iter().zip(&want).enumerate() {
        assert_eq!(a, b, "seed {seed}: block {i} differs (id, kind, text, depth, checked, extra)");
    }
    let _ = Kind::Divider;
}

#[test]
fn random_edit_sequences_reach_the_store_unchanged() {
    for seed in 1..=40 {
        random_run(seed, 150, false);
    }
}

#[test]
fn random_edits_on_an_empty_page() {
    for seed in 100..110 {
        random_run(seed, 80, true);
    }
}

#[test]
fn undo_all_the_way_restores_the_stored_original() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("nb.db");
    let page = seed_store(&path);
    let original = Store::open(&path, StoreOptions::default()).unwrap().load_blocks(&page).unwrap();
    let w = WriterHandle::spawn(&path, WriterOptions::default()).unwrap();
    let mut doc = Doc::new(prepare_blocks(original.clone()), Some(&page));
    for i in 0..6 {
        doc.enter(i, 3..3, i as u64 * 5000);
        doc.edit_text(i, "changed", 0..0, 0..0, false, i as u64 * 5000 + 1);
    }
    w.send_ops(&page, doc.take_ops());
    while doc.undo().is_some() {}
    w.send_ops(&page, doc.take_ops());
    assert!(w.flush(Duration::from_secs(10)));
    let stored = Store::open(&path, StoreOptions::default()).unwrap().load_blocks(&page).unwrap();
    assert_eq!(stored, original);
}
