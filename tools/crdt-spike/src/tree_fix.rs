//! Reparación de ciclos para las librerías sin árbol con mover (Automerge, Yrs).
//! Cada página guarda su padre en un campo que gana el último escritor. Dos mudanzas a la vez
//! pueden dejar un ciclo (A bajo B y B bajo A). Al leer, el ciclo se rompe igual en todas las
//! réplicas: la página con el id menor del ciclo vuelve a la raíz.
use std::collections::{BTreeMap, BTreeSet};

pub fn repair(parents: &mut BTreeMap<u64, Option<u64>>) -> usize {
    let mut fixed = 0;
    // Un padre que ya no existe (borrado) manda la página a la raíz.
    let alive: BTreeSet<u64> = parents.keys().copied().collect();
    for p in parents.values_mut() {
        if let Some(x) = *p {
            if !alive.contains(&x) {
                *p = None;
            }
        }
    }
    loop {
        let mut cycle: Option<Vec<u64>> = None;
        'outer: for &start in parents.keys() {
            let mut seen = vec![start];
            let mut cur = start;
            while let Some(Some(p)) = parents.get(&cur) {
                if let Some(i) = seen.iter().position(|x| x == p) {
                    cycle = Some(seen[i..].to_vec());
                    break 'outer;
                }
                seen.push(*p);
                cur = *p;
            }
        }
        match cycle {
            None => return fixed,
            Some(c) => {
                let min = *c.iter().min().unwrap();
                parents.insert(min, None);
                fixed += 1;
            }
        }
    }
}
