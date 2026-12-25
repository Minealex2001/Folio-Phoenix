//! El marcado en línea de Folio escrito como texto: enlace `[texto](destino)` y resaltado `==texto==`.
//! `check` dice si una cadena sigue bien formada. Se usa para enseñar qué pasa cuando el CRDT trata
//! el marcado como texto plano.
use crate::model::Mark;

pub fn check(s: &str) -> Result<(), String> {
    // Resaltado: los `==` van en parejas y no vacías.
    let parts: Vec<&str> = s.split("==").collect();
    if parts.len() % 2 == 0 {
        return Err("resaltado sin cerrar".into());
    }
    for (i, p) in parts.iter().enumerate() {
        if i % 2 == 1 && p.is_empty() {
            return Err("resaltado vacío".into());
        }
    }
    // Enlaces.
    let c: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < c.len() {
        match c[i] {
            '[' => {
                let Some(j) = c[i + 1..].iter().position(|&x| x == ']').map(|x| x + i + 1) else {
                    return Err("corchete sin cerrar".into());
                };
                let inner: String = c[i + 1..j].iter().collect();
                if inner.contains('[') {
                    return Err("enlace dentro de enlace".into());
                }
                if inner.trim().is_empty() {
                    return Err("enlace con texto vacío".into());
                }
                if c.get(j + 1) != Some(&'(') {
                    return Err("enlace sin destino".into());
                }
                let Some(k) = c[j + 2..].iter().position(|&x| x == ')').map(|x| x + j + 2) else {
                    return Err("destino sin cerrar".into());
                };
                if k == j + 2 {
                    return Err("destino vacío".into());
                }
                i = k + 1;
            }
            ']' => return Err("corchete suelto".into()),
            _ => i += 1,
        }
    }
    Ok(())
}

/// Escribe texto + marcas nativas como cadena con marcado (solo marcas que no se cruzan).
pub fn to_markup(text: &str, marks: &[Mark]) -> String {
    let c: Vec<char> = text.chars().collect();
    let mut opens: Vec<(usize, String)> = vec![];
    let mut closes: Vec<(usize, String)> = vec![];
    for m in marks {
        match m.key.as_str() {
            "link" | "mention" => {
                opens.push((m.start, "[".into()));
                closes.push((m.end, format!("]({})", m.val)));
            }
            "highlight" => {
                opens.push((m.start, "==".into()));
                closes.push((m.end, "==".into()));
            }
            _ => {}
        }
    }
    let mut out = String::new();
    for i in 0..=c.len() {
        for (p, t) in &closes {
            if *p == i {
                out.push_str(t);
            }
        }
        for (p, t) in &opens {
            if *p == i {
                out.push_str(t);
            }
        }
        if i < c.len() {
            out.push(c[i]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn validator() {
        assert!(check("see [word](http://x) and ==hi== ok").is_ok());
        assert!(check("see [](http://x)").is_err());
        assert!(check("see [a [b](u) c](u2)").is_err());
        assert!(check("a ==== b").is_err());
        assert!(check("a [b](").is_err());
    }
}
