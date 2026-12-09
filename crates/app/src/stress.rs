//! Deterministic synthetic page for `--stress N`. Never touches any vault.

use folio_core::Block;
use serde_json::{Map, Value};

/// Small deterministic PRNG (SplitMix64) so every run renders the same page.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }
    fn range(&mut self, lo: u64, hi: u64) -> u64 {
        lo + self.below(hi - lo + 1)
    }
    fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }
}

const WORDS: &[&str] = &[
    "the", "of", "and", "a", "to", "in", "is", "that", "for", "it", "as", "with", "was", "on",
    "notes", "garden", "paper", "margin", "quiet", "ledger", "river", "lantern", "draft",
    "chapter", "index", "archive", "evening", "harbor", "compass", "orchard", "letter", "season",
    "thread", "window", "morning", "pattern", "measure", "stone", "signal", "journey", "folio",
    "folio", "ink", "binding", "sketch", "outline", "memory", "question", "answer", "reason",
    "slowly", "carefully", "between", "through", "under", "towards", "perhaps", "always",
    "rendering", "virtualized", "layout", "glyph", "kerning", "baseline", "frame", "scroll",
];

const CODE_SAMPLES: &[(&str, &str)] = &[
    (
        "rust",
        "fn fibonacci(n: u64) -> u64 {\n    match n {\n        0 | 1 => n,\n        _ => fibonacci(n - 1) + fibonacci(n - 2),\n    }\n}",
    ),
    (
        "python",
        "def word_count(path):\n    with open(path) as f:\n        return sum(len(line.split()) for line in f)",
    ),
    (
        "typescript",
        "export function debounce<T extends (...a: any[]) => void>(fn: T, ms = 200) {\n  let t: ReturnType<typeof setTimeout>;\n  return (...args: Parameters<T>) => {\n    clearTimeout(t);\n    t = setTimeout(() => fn(...args), ms);\n  };\n}",
    ),
    ("", "SELECT id, title FROM pages WHERE parent_id IS NULL ORDER BY title;"),
];

const OTHER_KINDS: &[(&str, &str)] = &[
    ("table", r#"{"rows":[["Name","Qty"],["Paper","12"],["Ink","3"]]}"#),
    ("image", r#"{"src":"assets/example.png","width":640}"#),
    ("mermaid", "graph TD; A-->B; B-->C;"),
    ("kanban", r#"{"columns":[{"title":"Todo","cards":[]}]}"#),
    ("canvas", r#"{"nodes":[],"edges":[]}"#),
    ("meeting_note", r#"{"attendees":[],"agenda":""}"#),
    ("equation", "e^{i\\pi} + 1 = 0"),
    ("task", r#"{"status":"open","due":null}"#),
];

fn word(rng: &mut Rng) -> &'static str {
    WORDS[rng.below(WORDS.len() as u64) as usize]
}

/// A sentence-ish run of `n` words with occasional inline Markdown.
fn prose(rng: &mut Rng, n: u64) -> String {
    let mut s = String::new();
    let mut i = 0;
    while i < n {
        if !s.is_empty() {
            s.push(' ');
        }
        let roll = rng.below(100);
        let len = rng.range(1, 3).min(n - i);
        let mut phrase = String::new();
        for j in 0..len {
            if j > 0 {
                phrase.push(' ');
            }
            phrase.push_str(word(rng));
        }
        match roll {
            0..=3 => s.push_str(&format!("**{phrase}**")),
            4..=6 => s.push_str(&format!("*{phrase}*")),
            7..=8 => s.push_str(&format!("`{phrase}`")),
            9 => s.push_str(&format!("~~{phrase}~~")),
            10 => s.push_str(&format!("<u>{phrase}</u>")),
            11 => s.push_str(&format!("[{phrase}](https://example.com/{})", rng.below(999))),
            _ => s.push_str(&phrase),
        }
        if rng.chance(8) {
            s.push_str(if rng.chance(50) { "," } else { "." });
        }
        i += len;
    }
    if let Some(first) = s.get(..1) {
        let upper = first.to_uppercase();
        s.replace_range(..1, &upper);
    }
    s.push('.');
    s
}

fn heading(rng: &mut Rng, n: u64) -> String {
    prose(rng, n).trim_end_matches(['.', ',']).to_string()
}

pub fn stress_blocks(n: usize) -> Vec<Block> {
    let mut rng = Rng(0x0C7A_70F0_1105_2026);
    let mut out = Vec::with_capacity(n);
    // State for list runs so nesting looks plausible.
    let mut list_kind: Option<&'static str> = None;
    let mut list_left = 0u64;
    let mut depth = 0u32;

    for i in 0..n {
        let mut extra = Map::new();
        let mut checked = None;
        let (kind, text): (&str, String) = if let Some(k) = list_kind {
            // Continue the current list.
            list_left -= 1;
            if list_left == 0 {
                list_kind = None;
            }
            if rng.chance(25) && depth < 3 {
                depth += 1;
            } else if depth > 0 && rng.chance(35) {
                depth -= 1;
            }
            if k == "todo" {
                checked = Some(rng.chance(40));
            }
            let words = rng.range(3, 22);
            (k, prose(&mut rng, words))
        } else {
            depth = 0;
            match rng.below(100) {
                0..=39 => {
                    let words = rng.range(12, 110);
                    ("paragraph", prose(&mut rng, words))
                }
                40..=51 => {
                    let (k, hi) = match rng.below(3) {
                        0 => ("h1", 6),
                        1 => ("h2", 7),
                        _ => ("h3", 8),
                    };
                    let words = rng.range(2, hi);
                    (k, heading(&mut rng, words))
                }
                52..=71 => {
                    let k = match rng.below(3) {
                        0 => "bullet",
                        1 => "numbered",
                        _ => "todo",
                    };
                    list_kind = Some(k);
                    list_left = rng.range(1, 7);
                    if k == "todo" {
                        checked = Some(rng.chance(40));
                    }
                    let words = rng.range(3, 22);
                    (k, prose(&mut rng, words))
                }
                72..=75 => {
                    let words = rng.range(10, 45);
                    ("quote", prose(&mut rng, words))
                }
                76..=79 => {
                    let icons = ["💡", "⚠️", "📌", "✨"];
                    if rng.chance(75) {
                        extra.insert(
                            "icon".into(),
                            Value::String(icons[rng.below(4) as usize].into()),
                        );
                    }
                    let words = rng.range(8, 40);
                    ("callout", prose(&mut rng, words))
                }
                80..=82 => ("divider", String::new()),
                83..=87 => {
                    let (lang, code) = CODE_SAMPLES[rng.below(CODE_SAMPLES.len() as u64) as usize];
                    if !lang.is_empty() {
                        extra.insert("codeLanguage".into(), Value::String(lang.into()));
                    }
                    ("code", code.to_string())
                }
                88..=90 => {
                    let words = rng.range(3, 12);
                    ("toggle", prose(&mut rng, words))
                }
                _ => {
                    let (k, payload) = OTHER_KINDS[rng.below(OTHER_KINDS.len() as u64) as usize];
                    (k, payload.to_string())
                }
            }
        };
        out.push(Block {
            id: format!("stress-{i:06}"),
            kind: kind.to_string(),
            text,
            depth,
            checked,
            extra,
        });
    }
    out
}
