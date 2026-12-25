use crdt_spike::automerge_impl::{AmNb, AmPage};
use crdt_spike::data::*;
use crdt_spike::loro_impl::{LoroNb, LoroPage};
use crdt_spike::scenarios::*;
use crdt_spike::yrs_impl::{YNb, YPage};
use crdt_spike::*;
use proptest::prelude::*;
use rand::Rng;

fn conv<P: PageDoc>() {
    let c = converge_same_paragraph::<P>();
    assert_eq!(c.text_a, c.text_b, "{}", P::NAME);
    assert_eq!(c.marks_a, c.marks_b, "{}", P::NAME);
    assert_eq!(c.text_a, "hello big brave world!!", "{}", P::NAME);
    assert!(c.marks_a.iter().any(|m| m.key == "link" && (m.start, m.end) == (10, 15)), "{} {:?}", P::NAME, c.marks_a);
    assert!(c.marks_a.iter().any(|m| m.key == "highlight" && (m.start, m.end) == (16, 21)), "{} {:?}", P::NAME, c.marks_a);
}

fn markup_risk<P: PageDoc>() {
    let cases = markup_cases::<P>();
    for c in &cases {
        assert!(c.converged, "{}: {}", P::NAME, c.name);
        assert!(c.native_check.is_ok(), "{}: {}: {:?} {:?}", P::NAME, c.name, c.merged_native, c.native_check);
    }
    // Con el marcado como texto, los tres primeros casos dejan el marcado roto.
    for c in cases.iter().take(3) {
        assert!(c.plain_check.is_err(), "{}: {} -> {:?}", P::NAME, c.name, c.merged_plain);
    }
}

fn undo<P: PageDoc>() {
    let u = undo_insert::<P>();
    assert_eq!(u.after_undo, "BBBbase", "{}", P::NAME);
    assert_eq!(u.on_b, "BBBbase", "{}", P::NAME);
    let u = undo_delete::<P>();
    assert_eq!(u.after_undo, "baseXX", "{}", P::NAME);
    assert_eq!(u.on_b, "baseXX", "{}", P::NAME);
}

fn moves<P: PageDoc>() {
    let m = move_blocks::<P>();
    assert_eq!(m.a, m.b, "{}", P::NAME);
    let set: std::collections::BTreeSet<u64> = m.a.iter().copied().collect();
    assert_eq!(set.len(), m.a.len(), "duplicados en {}", P::NAME);
    assert_eq!(set, m.expected_ids, "{}", P::NAME);
}

fn trees<T: TreeDoc>() {
    let t = tree_cycle::<T>();
    assert_eq!(t.a, t.b, "{}", T::NAME);
    assert_eq!(t.a.len(), 6, "{}", T::NAME);
    tree_valid(&t.a).unwrap();
    if T::NATIVE_TREE {
        assert_eq!(t.repaired, 0);
    } else {
        assert!(t.repaired >= 1);
    }
    let t = tree_move_into_deleted::<T>();
    assert_eq!(t.a, t.b, "{}", T::NAME);
    tree_valid(&t.a).unwrap();
}

fn del_vs_edit<P: PageDoc>() {
    let d = delete_vs_edit::<P>(false);
    assert_eq!(d.order_ids, vec![2], "{}", P::NAME);
    // El bloque salió del orden pero su texto con la edición sigue en los datos: se puede detectar.
    assert_eq!(d.texts[&1], "alpha text EDITED-OFFLINE", "{}", P::NAME);
    assert_ne!(d.texts[&1], d.base_text);
    // Borrado duro: no debe romper la convergencia (lo que queda se imprime en el informe).
    let h = delete_vs_edit::<P>(true);
    assert_eq!(h.order_ids, vec![2], "{}", P::NAME);
}

// ---------------------------------------------------------------- convergencia aleatoria

fn random_convergence<P: PageDoc>(seed: u64, rounds: usize, reorder: bool) -> Result<(), String> {
    let base = base_page::<P>(&["one two three", "four five", "six"]);
    let mut reps: Vec<P> = (0..3).map(|i| base.fork(2000 + i as u64)).collect();
    let mut sent: Vec<Vec<u8>> = reps.iter().map(|r| r.version()).collect();
    let mut inbox: Vec<Vec<(usize, Vec<u8>)>> = vec![vec![], vec![], vec![]]; // por destinatario
    let mut r = rng(seed);
    let mut next_id = 100u64;
    for _ in 0..rounds {
        for i in 0..3 {
            for _ in 0..r.random_range(1..5) {
                let p = &mut reps[i];
                let n = p.len();
                match r.random_range(0..7) {
                    0 => {
                        next_id += 1;
                        let id = next_id * 10 + i as u64;
                        let idx = r.random_range(0..=n);
                        p.insert_block(idx, id, "paragraph", 0);
                        p.insert_text(idx, 0, "new");
                    }
                    1 if n > 1 => p.delete_block(r.random_range(0..n), false),
                    2 if n > 1 => {
                        let (f, t) = (r.random_range(0..n), r.random_range(0..n));
                        p.move_block(f, t);
                    }
                    3 if n > 0 => p.set_checked(r.random_range(0..n), r.random_bool(0.5)),
                    4 | 5 if n > 0 => {
                        let b = r.random_range(0..n);
                        let len = p.text(b).chars().count();
                        if r.random_bool(0.7) || len == 0 {
                            let s = sentence(&mut r, 1);
                            p.insert_text(b, r.random_range(0..=len), &s[..3]);
                        } else {
                            let at = r.random_range(0..len);
                            p.delete_text(b, at, r.random_range(1..=(len - at).min(4)));
                        }
                    }
                    6 if n > 0 => {
                        let b = r.random_range(0..n);
                        let len = p.text(b).chars().count();
                        if len > 2 {
                            let s = r.random_range(0..len - 1);
                            let e = r.random_range(s + 1..=len);
                            let key = if r.random_bool(0.5) { "link" } else { "highlight" };
                            p.mark(b, s, e, key, "v");
                        }
                    }
                    _ => {}
                }
                p.commit();
            }
            // Manda lo nuevo a los otros dos.
            let upd = reps[i].updates_since(&sent[i]);
            sent[i] = reps[i].version();
            for j in 0..3 {
                if j != i {
                    if reorder {
                        inbox[j].push((i, upd.clone()));
                    } else {
                        reps[j].apply(&upd);
                    }
                }
            }
        }
        // Entrega parcial, en orden aleatorio.
        for j in 0..3 {
            let k = inbox[j].len();
            for _ in 0..r.random_range(0..=k) {
                if inbox[j].is_empty() {
                    break;
                }
                let q = r.random_range(0..inbox[j].len());
                let m = inbox[j].swap_remove(q);
                reps[j].apply(&m.1);
            }
        }
    }
    for j in 0..3 {
        while !inbox[j].is_empty() {
            let q = r.random_range(0..inbox[j].len());
            let m = inbox[j].swap_remove(q);
            reps[j].apply(&m.1);
        }
    }
    let m0 = reps[0].materialize();
    for k in 1..3 {
        let mk = reps[k].materialize();
        if m0 != mk {
            return Err(format!("{}: réplica 0 y {k} difieren (semilla {seed})\n{:?}\n{:?}", P::NAME, m0, mk));
        }
    }
    Ok(())
}

macro_rules! suite {
    ($m:ident, $page:ty, $nb:ty, $ign:meta) => {
        mod $m {
            use super::*;
            #[test]
            fn t4_converge_marks() {
                conv::<$page>()
            }
            #[test]
            fn t5_markup_risk() {
                markup_risk::<$page>()
            }
            #[test]
            fn t6_undo() {
                undo::<$page>()
            }
            #[test]
            fn t7_moves_blocks() {
                moves::<$page>()
            }
            #[test]
            fn t7_moves_pages() {
                trees::<$nb>()
            }
            #[test]
            fn t9_delete_vs_edit() {
                del_vs_edit::<$page>()
            }
            proptest! {
                #![proptest_config(ProptestConfig { cases: 64, ..ProptestConfig::default() })]
                #[test]
                fn random_converges(seed in any::<u64>(), rounds in 2usize..6) {
                    random_convergence::<$page>(seed, rounds, false).map_err(TestCaseError::fail)?;
                }
                // Entrega fuera de orden causal (los mensajes de otros llegan cuando sea).
                #[$ign]
                #[test]
                fn random_converges_reordered(seed in any::<u64>(), rounds in 2usize..6) {
                    random_convergence::<$page>(seed, rounds, true).map_err(TestCaseError::fail)?;
                }
            }
        }
    };
}

suite!(loro, LoroPage, LoroNb, cfg(all()));
suite!(automerge, AmPage, AmNb, cfg(all()));
// Yrs 0.28.2: con entrega fuera de orden, tras entregarlo todo las réplicas no convergen
// (a veces falta el mapa de un bloque que sí está en la lista). Ver el informe.
suite!(yrs, YPage, YNb, ignore = "Yrs 0.28.2 no converge con entrega fuera de orden: ver docs/INFORME_CRDT.md");
