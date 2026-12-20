//! Datos de prueba deterministas (semilla fija). Nada de datos reales.
use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha8Rng;

pub const SEED: u64 = 0xF0110;

pub fn rng(seed: u64) -> ChaCha8Rng {
    ChaCha8Rng::seed_from_u64(seed)
}

const WORDS: &[&str] = &[
    "alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "golf", "hotel", "india", "juliet", "kilo", "lima",
    "mike", "november", "oscar", "papa", "quebec", "romeo", "sierra", "tango", "uniform", "victor", "whiskey",
    "xray", "yankee", "zulu", "folio", "page", "block", "notebook",
];

pub fn sentence(r: &mut impl Rng, words: usize) -> String {
    let mut s = String::new();
    for i in 0..words {
        if i > 0 {
            s.push(' ');
        }
        s.push_str(WORDS[r.random_range(0..WORDS.len())]);
    }
    s
}

pub const KINDS: &[&str] = &["paragraph", "paragraph", "paragraph", "heading", "todo", "bullet"];

/// Bloque generado: tipo, profundidad, texto de 6 a 14 palabras.
pub struct GenBlock {
    pub kind: &'static str,
    pub depth: u32,
    pub text: String,
}

pub fn gen_block(r: &mut impl Rng) -> GenBlock {
    let kind = KINDS[r.random_range(0..KINDS.len())];
    let n = r.random_range(6..15);
    GenBlock { kind, depth: r.random_range(0..3), text: sentence(r, n) }
}
