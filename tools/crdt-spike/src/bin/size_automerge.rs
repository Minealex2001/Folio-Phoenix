//! Binario mínimo que usa solo automerge, para medir cuánto añade al ejecutable.
use crdt_spike::automerge_impl::{AmPage, AmNb};
use crdt_spike::{PageDoc, TreeDoc};

fn main() {
    let mut p = AmPage::new(1);
    p.insert_block(0, 1, "paragraph", 0);
    p.insert_text(0, 0, "hello world");
    p.mark(0, 0, 5, "link", "u");
    p.enable_undo();
    let s = p.snapshot();
    let mut q = AmPage::load(&s, 2);
    q.insert_text(0, 5, "!");
    let u = q.updates_since(&p.version());
    p.apply(&u);
    p.delete_block(0, false);
    p.undo();
    let mut t = AmNb::new(1);
    t.create(1, None);
    t.create(2, Some(1));
    t.move_page(2, None);
    let mut t2 = AmNb::load(&t.snapshot(), 2);
    t2.delete(1);
    t.apply(&t2.updates_since(&t.version()));
    println!("{} {} {:?}", p.materialize().len(), p.text(0), t.parents());
}
