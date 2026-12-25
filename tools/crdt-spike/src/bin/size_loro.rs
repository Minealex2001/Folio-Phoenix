//! Binario mínimo que usa solo loro, para medir cuánto añade al ejecutable.
use crdt_spike::loro_impl::{LoroPage, LoroNb};
use crdt_spike::{PageDoc, TreeDoc};

fn main() {
    let mut p = LoroPage::new(1);
    p.insert_block(0, 1, "paragraph", 0);
    p.insert_text(0, 0, "hello world");
    p.mark(0, 0, 5, "link", "u");
    p.enable_undo();
    let s = p.snapshot();
    let mut q = LoroPage::load(&s, 2);
    q.insert_text(0, 5, "!");
    let u = q.updates_since(&p.version());
    p.apply(&u);
    p.delete_block(0, false);
    p.undo();
    let mut t = LoroNb::new(1);
    t.create(1, None);
    t.create(2, Some(1));
    t.move_page(2, None);
    let mut t2 = LoroNb::load(&t.snapshot(), 2);
    t2.delete(1);
    t.apply(&t2.updates_since(&t.version()));
    println!("{} {} {:?}", p.materialize().len(), p.text(0), t.parents());
}
