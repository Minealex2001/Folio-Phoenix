//! Mediciones del spike C0 y volcado de lo que pasa en cada escenario (para `docs/INFORME_CRDT.md`).
//! Uso: crdt-spike bench [loro|automerge|yrs|all]   crdt-spike report [loro|automerge|yrs|all]
use crdt_spike::automerge_impl::{AmNb, AmPage};
use crdt_spike::data::*;
use crdt_spike::loro_impl::{LoroNb, LoroPage};
use crdt_spike::scenarios::*;
use crdt_spike::yrs_impl::{YNb, YPage};
use crdt_spike::*;
use rand::Rng;
use std::time::{Duration, Instant};

const BLOCKS: usize = 5000;

fn build_page<P: PageDoc>(n: usize) -> P {
    let mut r = rng(SEED);
    let mut p = P::new(1);
    for i in 0..n {
        let g = gen_block(&mut r);
        p.insert_block(i, i as u64 + 1, g.kind, g.depth);
        p.insert_text(i, 0, &g.text);
        let len = g.text.chars().count();
        if r.random_bool(0.25) {
            let s = r.random_range(0..len - 6);
            p.mark(i, s, s + 5, "link", "https://example.com/p/1");
        }
        if r.random_bool(0.05) {
            let s = r.random_range(0..len - 6);
            p.mark(i, s, s + 4, "highlight", "1");
        }
        if i % 50 == 49 {
            p.commit();
        }
    }
    p.commit();
    P::load(&p.snapshot(), 1)
}

struct Stats(Vec<Duration>);
impl Stats {
    fn med_p99_max(&mut self) -> (f64, f64, f64) {
        self.0.sort();
        let n = self.0.len();
        let ms = |d: Duration| d.as_secs_f64() * 1000.0;
        (ms(self.0[n / 2]), ms(self.0[(n * 99 / 100).min(n - 1)]), ms(self.0[n - 1]))
    }
}

fn kb(n: usize) -> String {
    format!("{:.1} KB", n as f64 / 1024.0)
}

/// Una ráfaga de edición: devuelve el número de operaciones. Mezcla de escribir, borrar y estructura.
fn edit_mix<P: PageDoc>(p: &mut P, r: &mut impl Rng, next_id: &mut u64, per_op_commit: bool, total: usize) {
    let mut done = 0;
    while done < total {
        let n = p.len();
        let roll = r.random_range(0..100);
        if roll < 80 {
            // Ráfaga de escritura en un bloque: 3 a 15 letras seguidas.
            let b = r.random_range(0..n);
            let len = p.text(b).chars().count();
            let mut at = r.random_range(0..=len);
            let k = r.random_range(3..16).min(total - done);
            for _ in 0..k {
                p.insert_text(b, at, "x");
                at += 1;
                done += 1;
                if per_op_commit {
                    p.commit();
                }
            }
        } else if roll < 92 {
            // Borrar hacia atrás 1 a 6 letras.
            let b = r.random_range(0..n);
            let len = p.text(b).chars().count();
            if len > 8 {
                let mut at = r.random_range(6..len);
                for _ in 0..r.random_range(1..7) {
                    p.delete_text(b, at - 1, 1);
                    at -= 1;
                    done += 1;
                    if per_op_commit {
                        p.commit();
                    }
                }
            }
        } else if roll < 96 {
            *next_id += 1;
            let idx = r.random_range(0..=n);
            p.insert_block(idx, *next_id, "paragraph", 0);
            p.insert_text(idx, 0, "nuevo bloque");
            done += 2;
        } else if roll < 99 {
            p.move_block(r.random_range(0..n), r.random_range(0..n));
            done += 1;
        } else {
            p.delete_block(r.random_range(0..n), r.random_bool(0.5));
            done += 1;
        }
        p.commit();
    }
}

fn bench<P: PageDoc>() {
    println!("\n## {}", P::NAME);
    // ---- 1. abrir y escribir
    let t = Instant::now();
    let page = build_page::<P>(BLOCKS);
    println!("- construir {BLOCKS} bloques (con marcas): {:.0} ms", t.elapsed().as_secs_f64() * 1000.0);
    let bytes = page.snapshot();
    println!("- estado guardado inicial: {} ({} bytes)", kb(bytes.len()), bytes.len());
    if let Some(c) = page.compact() {
        println!("- estado guardado inicial, compactado: {} ({} bytes)", kb(c.len()), c.len());
    }
    let mut open = Stats(vec![]);
    for _ in 0..5 {
        let t = Instant::now();
        let p = P::load(&bytes, 5);
        open.0.push(t.elapsed());
        std::hint::black_box(p.len());
    }
    let (m, _, mx) = open.med_p99_max();
    println!("- abrir desde bytes (5 veces): mediana {m:.1} ms, máx {mx:.1} ms");
    let mut p = P::load(&bytes, 7);
    let mid = BLOCKS / 2;
    let t = Instant::now();
    p.insert_text(mid, 5, "a");
    p.commit();
    println!("- primera pulsación tras abrir (fría): {:.2} ms", t.elapsed().as_secs_f64() * 1000.0);
    let mut local = Stats(vec![]);
    let mut full = Stats(vec![]);
    let mut last = p.version();
    let mut r = rng(SEED + 1);
    for _ in 0..300 {
        let b = mid + r.random_range(0..20);
        let at = r.random_range(0..10);
        let t = Instant::now();
        p.insert_text(b, at, "e");
        p.commit();
        local.0.push(t.elapsed());
        let t = Instant::now();
        p.insert_text(b, at, "e");
        p.commit();
        let upd = p.updates_since(&last);
        last = p.version();
        full.0.push(t.elapsed());
        std::hint::black_box(upd);
    }
    let (m, p99, mx) = local.med_p99_max();
    println!("- 1 carácter en el bloque del medio, solo aplicar: mediana {m:.3} ms, p99 {p99:.3} ms, máx {mx:.3} ms");
    let (m, p99, mx) = full.med_p99_max();
    println!("- 1 carácter + cerrar cambio + sacar la actualización para enviar: mediana {m:.3} ms, p99 {p99:.3} ms, máx {mx:.3} ms");
    let mut mat = Stats(vec![]);
    for _ in 0..5 {
        let t = Instant::now();
        let v = p.materialize();
        mat.0.push(t.elapsed());
        std::hint::black_box(v.len());
    }
    let (m, _, mx) = mat.med_p99_max();
    println!("- materializar la página entera a Vec<Block> (5 veces): mediana {m:.1} ms, máx {mx:.1} ms");

    // ---- 3. tamaño de actualizaciones
    let mut p = P::load(&bytes, 9);
    let mut sizes1 = vec![];
    let mut last = p.version();
    for i in 0..100 {
        p.insert_text(mid + (i % 10), 3, "k");
        p.commit();
        let u = p.updates_since(&last);
        last = p.version();
        sizes1.push(u.len());
    }
    sizes1.sort();
    println!("- actualización de 1 pulsación (100 muestras, cada una un cambio): mediana {} B, máx {} B", sizes1[50], sizes1[99]);
    for (label, n) in [("lote de 300 ms (5 letras seguidas)", 5usize), ("lote de 300 ms (12 letras seguidas)", 12)] {
        let mut sizes = vec![];
        for rep in 0..20 {
            let last = p.version();
            for k in 0..n {
                p.insert_text(mid + 30 + rep, 4 + k, "q");
            }
            p.commit();
            sizes.push(p.updates_since(&last).len());
        }
        sizes.sort();
        println!("- actualización de un {label}: mediana {} B", sizes[10]);
    }
    {
        let last = p.version();
        p.delete_text(mid + 60, 2, 1);
        p.commit();
        println!("- actualización de borrar 1 carácter: {} B", p.updates_since(&last).len());
        let last = p.version();
        p.insert_block(mid + 61, 999_999, "paragraph", 0);
        p.insert_text(mid + 61, 0, "nuevo");
        p.commit();
        println!("- actualización de insertar un bloque con 5 letras: {} B", p.updates_since(&last).len());
        let last = p.version();
        p.move_block(mid + 70, mid + 10);
        p.commit();
        println!("- actualización de mover un bloque: {} B", p.updates_since(&last).len());
    }

    // ---- 2. tamaño tras 10.000 ediciones
    let small = build_page::<P>(200).snapshot();
    let small_len = small.len();
    for (page_label, base_bytes, label, per_op) in [
        ("página de 5.000 bloques", &bytes, "cambio cerrado por ráfaga", false),
        ("página de 5.000 bloques", &bytes, "cambio cerrado en cada pulsación", true),
        ("página de 200 bloques", &small, "cambio cerrado por ráfaga", false),
        ("página de 200 bloques", &small, "cambio cerrado en cada pulsación", true),
    ] {
        let mut p = P::load(base_bytes, 11);
        let mut r = rng(SEED + 2);
        let mut next_id = 1_000_000;
        let t = Instant::now();
        edit_mix(&mut p, &mut r, &mut next_id, per_op, 10_000);
        let el = t.elapsed();
        let small_len_or_big = if base_bytes.len() == small_len { small_len } else { bytes.len() };
        let snap = p.snapshot();
        let reopened = Instant::now();
        let q = P::load(&snap, 12);
        let open_ms = reopened.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(q.materialize(), p.materialize());
        print!(
            "- 10.000 ediciones, {page_label} (parte de {small_len_or_big} B), {label}, {:.1} s: estado completo {} ({} B), abrir {:.0} ms",
            el.as_secs_f64(),
            kb(snap.len()),
            snap.len(),
            open_ms
        );
        match p.compact() {
            Some(c) => {
                let q = P::load(&c, 13);
                assert_eq!(q.materialize(), p.materialize(), "la compactación cambió el contenido");
                println!(", compactado {} ({} B), abrir {:.0} ms", kb(c.len()), c.len(), {
                    let t = Instant::now();
                    let _ = P::load(&c, 14);
                    t.elapsed().as_secs_f64() * 1000.0
                });
            }
            None => println!(", compactado: no hay"),
        }
    }
    let text_bytes: usize = page.materialize().iter().map(|b| b.text.len()).sum();
    println!("- referencia: el texto plano de la página inicial pesa {} ({} B)", kb(text_bytes), text_bytes);
}

fn show_marks(m: &[Mark]) -> String {
    if m.is_empty() {
        return "(ninguna)".into();
    }
    m.iter().map(|m| format!("{}[{}..{}]={}", m.key, m.start, m.end, m.val)).collect::<Vec<_>>().join(", ")
}

fn report<P: PageDoc, T: TreeDoc>() {
    println!("\n## {}", P::NAME);
    let c = converge_same_paragraph::<P>();
    println!("### 4. Convergencia en el mismo párrafo\n- A: {:?}  B: {:?}  iguales: {}\n- marcas A: {}\n- marcas B: {}", c.text_a, c.text_b, c.text_a == c.text_b, show_marks(&c.marks_a), show_marks(&c.marks_b));
    println!("### 5. Marcado en línea (texto base «see the word here»)");
    for m in markup_cases::<P>() {
        println!("- {}\n  - marcado como texto: {:?} -> {}", m.name, m.merged_plain, match &m.plain_check { Ok(()) => "BIEN FORMADO".to_string(), Err(e) => format!("ROTO ({e})") });
        println!("  - marcas nativas: {:?} marcas {} -> {} (convergen: {})", m.merged_native, show_marks(&m.native_marks), match &m.native_check { Ok(()) => "bien formado".to_string(), Err(e) => format!("ROTO ({e})") }, m.converged);
    }
    println!("### 6. Deshacer local");
    let u = undo_insert::<P>();
    println!("- A escribe «AAA» al final, B «BBB» al principio, A deshace: A={:?} B={:?}", u.after_undo, u.on_b);
    let u = undo_delete::<P>();
    println!("- A borra «ba», B añade «XX», A deshace: A={:?} B={:?}", u.after_undo, u.on_b);
    let res = std::panic::catch_unwind(undo_block_insert::<P>);
    println!("- deshacer insertar un bloque (con edición ajena en otro bloque): {:?}", res.map_err(|_| "pánico"));
    println!("### 7. Mover a la vez");
    let m = move_blocks::<P>();
    println!("- bloques: A={:?} B={:?} longitud cruda de la lista={} (esperados {:?})", m.a, m.b, m.raw_len, m.expected_ids);
    let t = tree_cycle::<T>();
    println!("- páginas, ciclo (2 bajo 3 y 3 bajo 2): A={:?}\n  B igual: {}; ciclos reparados al leer: {}; árbol válido: {:?}", t.a, t.a == t.b, t.repaired, tree_valid(&t.a));
    let t = tree_move_into_deleted::<T>();
    println!("- páginas, mover la 4 bajo la 5 mientras otro borra la 5: {:?}\n  B igual: {}; válido: {:?}", t.a, t.a == t.b, tree_valid(&t.a));
    println!("### 9. Borrar contra editar");
    for hard in [false, true] {
        let d = delete_vs_edit::<P>(hard);
        println!("- borrado {}: bloques en el orden {:?}; textos que existen en los datos {:?} (base del bloque 1: {:?})", if hard { "duro (se borra el mapa del bloque)" } else { "blando (solo sale de la lista)" }, d.order_ids, d.texts, d.base_text);
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let cmd = args.get(1).map(String::as_str).unwrap_or("help");
    let which = args.get(2).map(String::as_str).unwrap_or("all");
    let on = |n: &str| which == "all" || which == n;
    match cmd {
        "bench" => {
            if on("loro") { bench::<LoroPage>(); }
            if on("automerge") { bench::<AmPage>(); }
            if on("yrs") { bench::<YPage>(); }
        }
        "report" => {
            if on("loro") { report::<LoroPage, LoroNb>(); }
            if on("automerge") { report::<AmPage, AmNb>(); }
            if on("yrs") { report::<YPage, YNb>(); }
        }
        _ => println!("uso: crdt-spike bench|report [loro|automerge|yrs|all]"),
    }
}
