//! Escenarios de concurrencia, iguales para las tres librerías. Los usan las pruebas (que
//! afirman) y el informe (que imprime lo que pasó).
use crate::markup;
use crate::model::*;
use std::collections::BTreeSet;

/// Dos réplicas a partir del mismo estado base.
pub fn pair<P: PageDoc>(base: &P) -> (P, P, Vec<u8>) {
    let v = base.version();
    (base.fork(1001), base.fork(1002), v)
}

/// Cada lado manda al otro lo hecho desde `since`.
pub fn sync<P: PageDoc>(a: &mut P, b: &mut P, since: &[u8]) {
    let ua = a.updates_since(since);
    let ub = b.updates_since(since);
    b.apply(&ua);
    a.apply(&ub);
}

pub fn base_page<P: PageDoc>(texts: &[&str]) -> P {
    let mut p = P::new(1);
    for (i, t) in texts.iter().enumerate() {
        p.insert_block(i, i as u64 + 1, "paragraph", 0);
        p.insert_text(i, 0, t);
    }
    p.commit();
    // El estado base lo comparten todos: se pasa por bytes para que sea idéntico.
    P::load(&p.snapshot(), 1)
}

// ---------------------------------------------------------------- 4. convergencia con marcas

pub struct Conv {
    pub text_a: String,
    pub text_b: String,
    pub marks_a: Vec<Mark>,
    pub marks_b: Vec<Mark>,
}

pub fn converge_same_paragraph<P: PageDoc>() -> Conv {
    let base = base_page::<P>(&["hello brave new world"]);
    let (mut a, mut b, v) = pair(&base);
    // A: escribe en medio y pone enlace a «brave»; B: borra «new », resalta «world» y escribe al final.
    a.insert_text(0, 5, " big");
    a.mark(0, 10, 15, "link", "http://a"); // «brave» tras la inserción
    b.delete_text(0, 12, 4);
    b.mark(0, 12, 17, "highlight", "1"); // «world» tras borrar «new »
    let n = b.text(0).chars().count();
    b.insert_text(0, n, "!!");
    a.commit();
    b.commit();
    sync(&mut a, &mut b, &v);
    Conv { text_a: a.text(0), text_b: b.text(0), marks_a: a.marks(0), marks_b: b.marks(0) }
}

// ---------------------------------------------------------------- 5. marcado en línea

pub struct MarkupCase {
    pub name: &'static str,
    pub merged_plain: String,
    pub plain_check: Result<(), String>,
    pub merged_native: String,
    pub native_marks: Vec<Mark>,
    pub native_check: Result<(), String>,
    pub converged: bool,
}

fn native_ok(text: &str, marks: &[Mark]) -> Result<(), String> {
    let n = text.chars().count();
    for m in marks {
        if m.start >= m.end || m.end > n {
            return Err(format!("marca fuera de rango o vacía: {m:?}"));
        }
    }
    markup::check(&markup::to_markup(text, marks))
}

/// Cada caso: A y B parten de «see the word here» y editan a la vez.
/// `plain`: el marcado es parte de la cadena (A escribe los signos, B borra/edita).
/// `native`: A pone una marca nativa; B hace lo mismo que antes.
pub fn markup_cases<P: PageDoc>() -> Vec<MarkupCase> {
    const BASE: &str = "see the word here"; // «the» 4..7, «word» 8..12, «here» 13..17
    type Edit<P> = Box<dyn Fn(&mut P)>;
    struct Case<P: PageDoc> {
        name: &'static str,
        a_plain: Edit<P>,
        a_native: Edit<P>,
        b: Edit<P>,
        b_plain: Option<Edit<P>>,
    }
    let cases: Vec<Case<P>> = vec![
        Case {
            name: "A enlaza «word»; B borra «word»",
            a_plain: Box::new(|p| {
                p.insert_text(0, 8, "[");
                p.insert_text(0, 12, "](http://x)");
            }),
            a_native: Box::new(|p| p.mark(0, 8, 12, "link", "http://x")),
            b: Box::new(|p| p.delete_text(0, 8, 4)),
            b_plain: None,
        },
        Case {
            name: "A enlaza «the word»; B enlaza «word here» (se cruzan)",
            a_plain: Box::new(|p| {
                p.insert_text(0, 4, "[");
                p.insert_text(0, 12, "](http://u1)");
            }),
            a_native: Box::new(|p| p.mark(0, 4, 12, "link", "http://u1")),
            b: Box::new(|p| p.mark(0, 8, 17, "link", "http://u2")),
            b_plain: Some(Box::new(|p| {
                p.insert_text(0, 8, "[");
                p.insert_text(0, 17, "](http://u2)");
            })),
        },
        Case {
            name: "A resalta «word»; B borra «the word»",
            a_plain: Box::new(|p| {
                p.insert_text(0, 8, "==");
                p.insert_text(0, 12, "==");
            }),
            a_native: Box::new(|p| p.mark(0, 8, 12, "highlight", "1")),
            b: Box::new(|p| p.delete_text(0, 4, 8)),
            b_plain: None,
        },
        Case {
            name: "A enlaza «word»; B escribe «XY» dentro de «word»",
            a_plain: Box::new(|p| {
                p.insert_text(0, 8, "[");
                p.insert_text(0, 12, "](http://x)");
            }),
            a_native: Box::new(|p| p.mark(0, 8, 12, "link", "http://x")),
            b: Box::new(|p| p.insert_text(0, 10, "XY")),
            b_plain: None,
        },
        Case {
            name: "A enlaza «word»; B escribe «s» justo detrás de «word»",
            a_plain: Box::new(|p| {
                p.insert_text(0, 8, "[");
                p.insert_text(0, 12, "](http://x)");
            }),
            a_native: Box::new(|p| p.mark(0, 8, 12, "link", "http://x")),
            b: Box::new(|p| p.insert_text(0, 12, "s")),
            b_plain: None,
        },
        Case {
            name: "A enlaza «word»; B borra los signos de A que ya vio y reescribe (edita «word» y su vecino)",
            a_plain: Box::new(|p| {
                p.insert_text(0, 8, "[");
                p.insert_text(0, 12, "](http://x)");
            }),
            a_native: Box::new(|p| p.mark(0, 8, 12, "link", "http://x")),
            b: Box::new(|p| {
                p.delete_text(0, 7, 6); // « word »
                p.insert_text(0, 7, " term ");
            }),
            b_plain: None,
        },
    ];
    let mut out = vec![];
    for c in cases {
        let run = |native: bool| {
            let base = base_page::<P>(&[BASE]);
            let (mut a, mut b, v) = pair(&base);
            if native { (c.a_native)(&mut a) } else { (c.a_plain)(&mut a) }
            match (&c.b_plain, native) {
                (Some(f), false) => f(&mut b),
                _ => (c.b)(&mut b),
            }
            a.commit();
            b.commit();
            sync(&mut a, &mut b, &v);
            let same = a.materialize() == b.materialize();
            (a.text(0), a.marks(0), same)
        };
        let (pt, _, s1) = run(false);
        let (nt, nm, s2) = run(true);
        out.push(MarkupCase {
            name: c.name,
            plain_check: markup::check(&pt),
            merged_plain: pt,
            native_check: native_ok(&nt, &nm),
            merged_native: nt,
            native_marks: nm,
            converged: s1 && s2,
        });
    }
    out
}

// ---------------------------------------------------------------- 6. deshacer local

pub struct UndoOut {
    pub after_undo: String,
    pub on_b: String,
}

/// A escribe «AAA» al final; B escribe «BBB» al principio; A deshace: solo desaparece «AAA».
pub fn undo_insert<P: PageDoc>() -> UndoOut {
    let base = base_page::<P>(&["base"]);
    let (mut a, mut b, v) = pair(&base);
    a.enable_undo();
    a.insert_text(0, 4, "AAA");
    a.commit();
    b.insert_text(0, 0, "BBB");
    b.commit();
    sync(&mut a, &mut b, &v);
    let v2 = a.version();
    assert!(a.undo());
    a.commit();
    let u = a.updates_since(&v2);
    b.apply(&u);
    UndoOut { after_undo: a.text(0), on_b: b.text(0) }
}

/// A borra «ba»; B escribe «XX» al final; A deshace: vuelve «ba» y se queda «XX».
pub fn undo_delete<P: PageDoc>() -> UndoOut {
    let base = base_page::<P>(&["base"]);
    let (mut a, mut b, v) = pair(&base);
    a.enable_undo();
    a.delete_text(0, 0, 2);
    a.commit();
    b.insert_text(0, 4, "XX");
    b.commit();
    sync(&mut a, &mut b, &v);
    let v2 = a.version();
    assert!(a.undo());
    a.commit();
    let u = a.updates_since(&v2);
    b.apply(&u);
    UndoOut { after_undo: a.text(0), on_b: b.text(0) }
}

/// Deshacer de estructura: A inserta un bloque, B edita otro; A deshace. `None` si no está hecho.
pub fn undo_block_insert<P: PageDoc>() -> Option<Vec<u64>> {
    let base = base_page::<P>(&["one", "two"]);
    let (mut a, mut b, v) = pair(&base);
    a.enable_undo();
    a.insert_block(1, 77, "paragraph", 0);
    a.commit();
    b.insert_text(0, 3, "!");
    b.commit();
    sync(&mut a, &mut b, &v);
    if !a.undo() {
        return None;
    }
    a.commit();
    Some(a.materialize().iter().map(|x| x.id).collect())
}

// ---------------------------------------------------------------- 7. mover a la vez

pub struct MoveOut {
    pub a: Vec<u64>,
    pub b: Vec<u64>,
    pub raw_len: usize,
    pub expected_ids: BTreeSet<u64>,
}

fn idx_of<P: PageDoc>(p: &P, id: u64) -> usize {
    (0..p.len()).find(|&i| p.block_id(i) == id).unwrap()
}

pub fn move_blocks<P: PageDoc>() -> MoveOut {
    let base = base_page::<P>(&["a", "b", "c", "d", "e", "f"]);
    let (mut a, mut b, v) = pair(&base);
    // El bloque 1 lo mueven los dos a sitios distintos; A mueve el 5 al principio; B borra el 6.
    let i = idx_of(&a, 1);
    a.move_block(i, 4);
    let i = idx_of(&a, 5);
    a.move_block(i, 0);
    let i = idx_of(&b, 1);
    b.move_block(i, 2);
    let i = idx_of(&b, 6);
    b.delete_block(i, false);
    a.commit();
    b.commit();
    sync(&mut a, &mut b, &v);
    let ids = |p: &P| p.materialize().iter().map(|x| x.id).collect::<Vec<_>>();
    MoveOut { a: ids(&a), b: ids(&b), raw_len: a.len(), expected_ids: [1, 2, 3, 4, 5].into() }
}

pub struct TreeOut {
    pub a: std::collections::BTreeMap<u64, Option<u64>>,
    pub b: std::collections::BTreeMap<u64, Option<u64>>,
    pub repaired: usize,
}

pub fn tree_base<T: TreeDoc>() -> T {
    let mut t = T::new(1);
    t.create(1, None);
    t.create(2, Some(1));
    t.create(3, Some(1));
    t.create(4, Some(2));
    t.create(5, Some(3));
    t.create(6, None);
    T::load(&t.snapshot(), 1)
}

pub fn tree_sync<T: TreeDoc>(a: &mut T, b: &mut T, since: &[u8]) {
    let ua = a.updates_since(since);
    let ub = b.updates_since(since);
    b.apply(&ua);
    a.apply(&ub);
}

/// Ciclo: A mete 2 dentro de 3 y B mete 3 dentro de 2.
pub fn tree_cycle<T: TreeDoc>() -> TreeOut {
    let base = tree_base::<T>();
    let v = base.version();
    let (mut a, mut b) = (base.fork(1001), base.fork(1002));
    // Para que haya ciclo hay que sacar antes 2 y 3 de 1 (hermanos en la raíz), sin sincronizar aún.
    a.move_page(2, None);
    a.move_page(3, None);
    // (se sincroniza este paso para que las dos partan de la raíz)
    let mut base2 = T::load(&a.snapshot(), 1);
    let v2 = base2.version();
    let (mut a, mut b) = (base2.fork(1001), base2.fork(1002));
    let _ = (&mut base2, v, &mut b);
    a.move_page(2, Some(3));
    b.move_page(3, Some(2));
    tree_sync(&mut a, &mut b, &v2);
    TreeOut { repaired: a.cycles_repaired(), a: a.parents(), b: b.parents() }
}

/// A mueve la página 4 bajo la 5; B borra la 5.
pub fn tree_move_into_deleted<T: TreeDoc>() -> TreeOut {
    let base = tree_base::<T>();
    let v = base.version();
    let (mut a, mut b) = (base.fork(1001), base.fork(1002));
    a.move_page(4, Some(5));
    b.delete(5);
    tree_sync(&mut a, &mut b, &v);
    TreeOut { repaired: a.cycles_repaired(), a: a.parents(), b: b.parents() }
}

/// Valida un árbol: todas las páginas llegan a la raíz, sin ciclos.
pub fn tree_valid(p: &std::collections::BTreeMap<u64, Option<u64>>) -> Result<(), String> {
    for &start in p.keys() {
        let mut cur = start;
        let mut n = 0;
        while let Some(Some(par)) = p.get(&cur) {
            cur = *par;
            n += 1;
            if n > p.len() {
                return Err(format!("ciclo desde {start}"));
            }
        }
        if !p.contains_key(&cur) {
            return Err(format!("padre inexistente desde {start}"));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- 9. borrar contra editar

pub struct DelEdit {
    pub order_ids: Vec<u64>,
    pub texts: std::collections::BTreeMap<u64, String>,
    pub base_text: String,
}

pub fn delete_vs_edit<P: PageDoc>(hard: bool) -> DelEdit {
    let base = base_page::<P>(&["alpha text", "keep me"]);
    let base_text = base.text(0);
    let (mut a, mut b, v) = pair(&base);
    a.delete_block(0, hard);
    b.insert_text(0, 10, " EDITED-OFFLINE");
    a.commit();
    b.commit();
    sync(&mut a, &mut b, &v);
    assert_eq!(a.materialize(), b.materialize());
    assert_eq!(a.all_texts(), b.all_texts());
    DelEdit { order_ids: a.materialize().iter().map(|x| x.id).collect(), texts: a.all_texts(), base_text }
}
