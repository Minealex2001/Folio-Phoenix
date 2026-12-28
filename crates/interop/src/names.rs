//! File names that are valid on Windows, macOS and Linux, and deterministic de-duplication.

use std::collections::HashSet;

/// Longest file-name stem we write (characters). Keeps paths short enough for Windows' 260 limit
/// in ordinary folder depths and far below the 255-byte limit of Linux and macOS.
pub const MAX_STEM: usize = 80;

const RESERVED: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT1", "LPT2",
    "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// A file-name stem safe on the three systems: no path separators, no `<>:"|?*`, no control
/// characters, no trailing dots or spaces, not a Windows device name, at most [`MAX_STEM`]
/// characters. Empty input becomes `fallback`.
pub fn safe_stem(name: &str, fallback: &str) -> String {
    let mapped: String = name
        .chars()
        .map(|c| if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() { '-' } else { c })
        .collect();
    let mut s: String = mapped.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() > MAX_STEM {
        s = s.chars().take(MAX_STEM).collect();
    }
    let s = s.trim_end_matches(['.', ' ']).trim_start_matches([' ']);
    let mut s = if s.is_empty() || s.chars().all(|c| c == '.') { fallback.to_string() } else { s.to_string() };
    let upper = s.to_ascii_uppercase();
    let base = upper.split('.').next().unwrap_or("");
    if RESERVED.contains(&base) {
        s.push('_');
    }
    s
}

/// A safe full file name (`stem` + `ext`, ext with its dot or empty).
pub fn safe_file_name(name: &str, fallback: &str) -> String {
    let name = name.replace(['/', '\\'], "-");
    let (stem, ext) = split_ext(&name);
    let ext: String = ext.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '.').take(12).collect();
    format!("{}{}", safe_stem(stem, fallback), ext.to_ascii_lowercase())
}

/// `("informe", ".pdf")`; names without a dot, starting with one, or whose last dot is not
/// followed by letters and digits only have no extension.
pub fn split_ext(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(i) if i > 0 && i + 1 < name.len() && name[i + 1..].chars().all(|c| c.is_alphanumeric()) => (&name[..i], &name[i..]),
        _ => (name, ""),
    }
}

/// Names already used in one folder, compared without letter case (Windows and macOS are
/// case-insensitive by default).
#[derive(Default)]
pub struct Taken(HashSet<String>);

impl Taken {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reserve(&mut self, name: &str) {
        self.0.insert(name.to_lowercase());
    }

    /// `stem + ext`, or `stem (2) + ext`, `stem (3) + ext`… : the first one not taken (reserved).
    pub fn unique(&mut self, stem: &str, ext: &str) -> String {
        let mut n = 1;
        loop {
            let cand = if n == 1 { format!("{stem}{ext}") } else { format!("{stem} ({n}){ext}") };
            if self.0.insert(cand.to_lowercase()) {
                return cand;
            }
            n += 1;
        }
    }
}

/// Percent-encode what a Markdown link destination or an `href` cannot hold as is.
pub fn encode_path(rel: &str) -> String {
    let mut o = String::with_capacity(rel.len());
    for c in rel.chars() {
        match c {
            ' ' => o.push_str("%20"),
            '%' => o.push_str("%25"),
            '(' => o.push_str("%28"),
            ')' => o.push_str("%29"),
            '<' => o.push_str("%3C"),
            '>' => o.push_str("%3E"),
            '#' => o.push_str("%23"),
            '?' => o.push_str("%3F"),
            '[' => o.push_str("%5B"),
            ']' => o.push_str("%5D"),
            '\\' => o.push_str("%5C"),
            '"' => o.push_str("%22"),
            c if c.is_control() => {}
            c => o.push(c),
        }
    }
    o
}

/// Undo `%XX` escapes (invalid sequences stay as they are; invalid UTF-8 is replaced).
pub fn decode_percent(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let h = |c: u8| (c as char).to_digit(16);
            if let (Some(a), Some(c)) = (h(b[i + 1]), h(b[i + 2])) {
                out.push((a * 16 + c) as u8);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Relative path from folder `from` to file `to` (both `/`-separated, relative to the same root).
pub fn relative(from_dir: &[String], to: &[String]) -> String {
    let common = from_dir.iter().zip(to).take_while(|(a, b)| a == b).count();
    let mut parts: Vec<&str> = vec![".."; from_dir.len() - common];
    parts.extend(to[common..].iter().map(String::as_str));
    parts.join("/")
}

/// A file name safe on every system, and as a link (`%`, `#`).
pub fn link_safe_name(name: &str) -> String {
    let (stem, ext) = split_ext(name.trim());
    let clean = |s: &str| s.chars().map(|c| if c.is_control() || r#"\/:*?"<>|%#"#.contains(c) { '_' } else { c }).collect::<String>();
    let stem: String = clean(stem).chars().take(80).collect();
    format!("{}{}", safe_stem(stem.trim().trim_matches('.'), "file"), clean(ext).chars().take(12).collect::<String>())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_safe_on_every_system() {
        assert_eq!(safe_stem("a/b\\c:d*e?f\"g<h>i|j", "x"), "a-b-c-d-e-f-g-h-i-j");
        assert_eq!(safe_stem("CON", "x"), "CON_");
        assert_eq!(safe_stem("nul.txt", "x"), "nul.txt_");
        assert_eq!(safe_stem("Lpt9", "x"), "Lpt9_");
        assert_eq!(safe_stem("CONSOLA", "x"), "CONSOLA");
        assert_eq!(safe_stem("  ...  ", "Sin título"), "Sin título");
        assert_eq!(safe_stem("fin. ", "x"), "fin");
        assert_eq!(safe_stem("", "Sin título"), "Sin título");
        assert_eq!(safe_stem("línea\nnueva\ttab", "x"), "línea-nueva-tab");
        let long = "ñ".repeat(300);
        assert_eq!(safe_stem(&long, "x").chars().count(), MAX_STEM);
        assert_eq!(safe_stem("🌱 Jardín 日本", "x"), "🌱 Jardín 日本");
        assert_eq!(safe_file_name("Foto.JPG", "archivo"), "Foto.jpg");
        assert_eq!(safe_file_name("../../etc/passwd", "archivo"), "..-..-etc-passwd"); // ggignore
        assert_eq!(link_safe_name(" 50% #1/a?.png"), "50_ _1_a_.png");
        assert_eq!(link_safe_name("con.txt"), "con_.txt");
        assert_eq!(link_safe_name(""), "file");
    }

    #[test]
    fn duplicates_get_numbers_ignoring_case() {
        let mut t = Taken::new();
        t.reserve("adjuntos");
        assert_eq!(t.unique("Notas", ".md"), "Notas.md");
        assert_eq!(t.unique("notas", ".md"), "notas (2).md");
        assert_eq!(t.unique("NOTAS", ".md"), "NOTAS (3).md");
        assert_eq!(t.unique("Adjuntos", ""), "Adjuntos (2)");
    }

    #[test]
    fn paths_encode_and_decode() {
        assert_eq!(encode_path("Mi página (1)/a b.md"), "Mi%20página%20%281%29/a%20b.md");
        assert_eq!(decode_percent("Mi%20p%C3%A1gina%2"), "Mi página%2");
        assert_eq!(decode_percent("100%"), "100%");
        let d = |s: &str| s.split('/').map(String::from).collect::<Vec<_>>();
        assert_eq!(relative(&d("a/b"), &d("a/c/x.md")), "../c/x.md");
        assert_eq!(relative(&[], &d("x.md")), "x.md");
    }
}
