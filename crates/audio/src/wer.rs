//! Normalised word error rate (with small digit -> word expansion for en / es).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    En,
    Es,
}

#[derive(Debug, Clone, Default)]
pub struct WerReport {
    pub ref_words: usize,
    pub hyp_words: usize,
    pub substitutions: usize,
    pub insertions: usize,
    pub deletions: usize,
}

impl WerReport {
    pub fn errors(&self) -> usize {
        self.substitutions + self.insertions + self.deletions
    }
    pub fn wer(&self) -> f64 {
        if self.ref_words == 0 {
            return if self.hyp_words == 0 { 0.0 } else { 1.0 };
        }
        self.errors() as f64 / self.ref_words as f64
    }
}

fn strip_accent(c: char) -> char {
    match c {
        'á' | 'à' | 'ä' | 'â' => 'a',
        'é' | 'è' | 'ë' | 'ê' => 'e',
        'í' | 'ì' | 'ï' | 'î' => 'i',
        'ó' | 'ò' | 'ö' | 'ô' => 'o',
        'ú' | 'ù' | 'ü' | 'û' => 'u',
        'ñ' => 'n',
        _ => c,
    }
}

/// Lowercase, strip accents/punctuation, unify number formats, expand digits to words.
pub fn normalize(text: &str, lang: Lang) -> Vec<String> {
    let chars: Vec<char> = text.to_lowercase().chars().map(strip_accent).collect();
    let mut s = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let prev_digit = i > 0 && chars[i - 1].is_ascii_digit();
        if (c == '.' || c == ',') && prev_digit {
            // thousands separator: followed by exactly three digits then non-digit
            let d3 = i + 4 <= chars.len()
                && chars[i + 1..i + 4].iter().all(|x| x.is_ascii_digit())
                && chars.get(i + 4).map_or(true, |x| !x.is_ascii_digit());
            if d3 {
                i += 1;
                continue;
            }
            s.push(' ');
        } else if c == '%' {
            s.push_str(if lang == Lang::Es { " por ciento " } else { " percent " });
        } else if c == '€' {
            s.push_str(" euros ");
        } else if c == '$' {
            // "$48,000" -> "48000 dollars": move word after the number by emitting a marker
            s.push_str(" $ ");
        } else if c.is_alphanumeric() || c == '\'' {
            s.push(c);
        } else {
            s.push(' ');
        }
        i += 1;
    }
    let toks: Vec<&str> = s.split_whitespace().collect();
    let mut out: Vec<String> = Vec::new();
    let mut k = 0;
    while k < toks.len() {
        let t = toks[k];
        if t == "$" {
            // currency sign precedes the number: emit number words then "dollars"/"dolares"
            if let Some(n) = toks.get(k + 1).and_then(|n| n.parse::<u64>().ok()) {
                out.extend(num_words(n, lang));
                out.push(if lang == Lang::Es { "dolares".into() } else { "dollars".into() });
                k += 2;
                continue;
            }
            k += 1;
            continue;
        }
        let t = t.trim_end_matches(|c: char| c.is_alphabetic()); // 15th, 2nd, 3rd -> 15
        let was_ordinal = t.len() != toks[k].len();
        if let Ok(n) = t.parse::<u64>() {
            if !was_ordinal || ["th", "st", "nd", "rd", "o", "a"].contains(&&toks[k][t.len()..]) {
                out.extend(num_words(n, lang));
                k += 1;
                continue;
            }
        }
        out.push(toks[k].to_string());
        k += 1;
    }
    out
}

fn num_words(n: u64, lang: Lang) -> Vec<String> {
    let s = match lang {
        Lang::En => en_words(n),
        Lang::Es => es_words(n),
    };
    s.split_whitespace().map(|w| w.to_string()).collect()
}

fn en_words(n: u64) -> String {
    const ONES: [&str; 20] = [
        "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve",
        "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen",
    ];
    const TENS: [&str; 10] = ["", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"];
    match n {
        0..=19 => ONES[n as usize].to_string(),
        20..=99 => {
            let t = TENS[(n / 10) as usize];
            if n % 10 == 0 { t.into() } else { format!("{t} {}", ONES[(n % 10) as usize]) }
        }
        100..=999 => {
            let r = n % 100;
            if r == 0 { format!("{} hundred", ONES[(n / 100) as usize]) } else { format!("{} hundred {}", ONES[(n / 100) as usize], en_words(r)) }
        }
        1000..=999_999 => {
            let r = n % 1000;
            if r == 0 { format!("{} thousand", en_words(n / 1000)) } else { format!("{} thousand {}", en_words(n / 1000), en_words(r)) }
        }
        _ => n.to_string(),
    }
}

fn es_words(n: u64) -> String {
    const ONES: [&str; 30] = [
        "cero", "uno", "dos", "tres", "cuatro", "cinco", "seis", "siete", "ocho", "nueve", "diez", "once", "doce",
        "trece", "catorce", "quince", "dieciseis", "diecisiete", "dieciocho", "diecinueve", "veinte", "veintiuno",
        "veintidos", "veintitres", "veinticuatro", "veinticinco", "veintiseis", "veintisiete", "veintiocho", "veintinueve",
    ];
    const TENS: [&str; 10] = ["", "", "", "treinta", "cuarenta", "cincuenta", "sesenta", "setenta", "ochenta", "noventa"];
    const HUND: [&str; 10] = [
        "", "ciento", "doscientos", "trescientos", "cuatrocientos", "quinientos", "seiscientos", "setecientos",
        "ochocientos", "novecientos",
    ];
    match n {
        0..=29 => ONES[n as usize].to_string(),
        30..=99 => {
            let t = TENS[(n / 10) as usize];
            if n % 10 == 0 { t.into() } else { format!("{t} y {}", ONES[(n % 10) as usize]) }
        }
        100 => "cien".into(),
        101..=999 => {
            let r = n % 100;
            if r == 0 { HUND[(n / 100) as usize].to_string() } else { format!("{} {}", HUND[(n / 100) as usize], es_words(r)) }
        }
        1000..=999_999 => {
            let (th, r) = (n / 1000, n % 1000);
            let head = if th == 1 { "mil".to_string() } else {
                let w = es_words(th);
                let w = if w.ends_with(" uno") { format!("{}un", &w[..w.len() - 3]) } else if w == "uno" { "un".into() } else if w.ends_with("veintiuno") { w.replace("veintiuno", "veintiun") } else { w };
                format!("{w} mil")
            };
            if r == 0 { head } else { format!("{head} {}", es_words(r)) }
        }
        _ => n.to_string(),
    }
}

/// Word-level Levenshtein with S/I/D breakdown.
pub fn wer_tokens(reference: &[String], hypothesis: &[String]) -> WerReport {
    let (n, m) = (reference.len(), hypothesis.len());
    // dp over (cost, s, i, d)
    let mut prev: Vec<(usize, usize, usize, usize)> = (0..=m).map(|j| (j, 0, j, 0)).collect();
    for i in 1..=n {
        let mut cur = vec![(i, 0, 0, i)];
        for j in 1..=m {
            let sub = prev[j - 1];
            let sub = if reference[i - 1] == hypothesis[j - 1] { sub } else { (sub.0 + 1, sub.1 + 1, sub.2, sub.3) };
            let del = (prev[j].0 + 1, prev[j].1, prev[j].2, prev[j].3 + 1);
            let ins = (cur[j - 1].0 + 1, cur[j - 1].1, cur[j - 1].2 + 1, cur[j - 1].3);
            let best = [sub, del, ins].into_iter().min_by_key(|x| x.0).unwrap();
            cur.push(best);
        }
        prev = cur;
    }
    let (_, s, ins, d) = prev[m];
    WerReport { ref_words: n, hyp_words: m, substitutions: s, insertions: ins, deletions: d }
}

pub fn wer(reference: &str, hypothesis: &str, lang: Lang) -> WerReport {
    wer_tokens(&normalize(reference, lang), &normalize(hypothesis, lang))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_is_zero() {
        let r = wer("Hello, world!", "hello world", Lang::En);
        assert_eq!(r.errors(), 0);
        assert_eq!(r.wer(), 0.0);
    }

    #[test]
    fn counts_sub_ins_del() {
        let r = wer("the cat sat on the mat", "the dog sat on mat today", Lang::En);
        assert_eq!(r.errors(), 3);
        assert!((r.wer() - 3.0 / 6.0).abs() < 1e-9);
    }

    #[test]
    fn empty_cases() {
        assert_eq!(wer("", "", Lang::En).wer(), 0.0);
        assert_eq!(wer("a b c", "", Lang::En).wer(), 1.0);
    }

    #[test]
    fn accents_and_punctuation_ignored_es() {
        assert_eq!(wer("¿Cómo está usted? Sí.", "como esta usted si", Lang::Es).errors(), 0);
    }

    #[test]
    fn numbers_expand_en() {
        assert_eq!(normalize("70%", Lang::En), vec!["seventy", "percent"]);
        assert_eq!(wer("$31,500 total", "thirty one thousand five hundred dollars total", Lang::En).errors(), 0);
        assert_eq!(normalize("March 15th", Lang::En), vec!["march", "fifteen"]);
    }

    #[test]
    fn numbers_expand_es() {
        assert_eq!(normalize("48.000 euros", Lang::Es), vec!["cuarenta", "y", "ocho", "mil", "euros"]);
        assert_eq!(normalize("1200", Lang::Es), vec!["mil", "doscientos"]);
        assert_eq!(normalize("1.200", Lang::Es), vec!["mil", "doscientos"]);
        assert_eq!(normalize("31.500", Lang::Es), normalize("31500", Lang::Es));
    }
}
