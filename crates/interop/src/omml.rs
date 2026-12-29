//! Word's equations (Office Math, ECMA-376 part 1, § 22.1) as LaTeX, which is what Folio's equations are written in.

use crate::word::Node;

/// `el` (an `oMath`) as LaTeX.
pub(crate) fn latex(el: &Node) -> String {
    let mut out = String::new();
    for k in &el.kids {
        one(k, &mut out);
    }
    out.trim().to_string()
}

fn part(el: &Node, name: &str) -> String {
    el.child(name).map(latex).unwrap_or_default()
}

/// The value of a property of `el` (`<m:naryPr><m:chr m:val="…"/>`).
fn prop<'a>(el: &'a Node, pr: &str, name: &str) -> Option<&'a str> {
    Some(el.child(pr)?.child(name)?.attr("val").unwrap_or(""))
}

fn on(v: Option<&str>) -> bool {
    v.is_some_and(|v| !matches!(v, "0" | "false" | "off"))
}

/// What a letter is raised on: one sign alone, or in braces.
fn base(s: String) -> String {
    if s.chars().count() <= 1 { s } else { format!("{{{s}}}") }
}

fn one(el: &Node, out: &mut String) {
    match el.name.as_str() {
        "r" => {
            let plain = el.child("rPr").is_some_and(|p| p.child("nor").is_some() || p.child("sty").is_some_and(|s| s.attr("val") == Some("p")));
            let mut t = String::new();
            for k in el.kids.iter().filter(|k| k.name == "t") {
                t.push_str(&k.text());
            }
            let face = match el.child("rPr").and_then(|p| p.child("scr")).and_then(|s| s.attr("val")) {
                Some("double-struck") => "mathbb",
                Some("script") => "mathcal",
                Some("fraktur") => "mathfrak",
                _ => "",
            };
            if !face.is_empty() && t.chars().all(|c| c.is_ascii_alphanumeric()) {
                out.push_str(&format!("\\{face}{{{t}}}"));
            } else if KNOWN.contains(&t.trim()) {
                out.push_str(&format!("\\{} ", t.trim()));
            } else if plain && t.chars().filter(|c| c.is_alphabetic()).count() > 1 {
                out.push_str("\\text{");
                for c in t.chars().filter(|c| !matches!(c, '{' | '}' | '\\' | '^' | '~')) {
                    if matches!(c, '%' | '#' | '$' | '&' | '_') {
                        out.push('\\');
                    }
                    out.push(c);
                }
                out.push('}');
            } else {
                signs(&t, out);
            }
        }
        "f" => {
            let (n, d) = (part(el, "num"), part(el, "den"));
            match prop(el, "fPr", "type") {
                Some("noBar") => out.push_str(&format!("\\genfrac{{}}{{}}{{0pt}}{{}}{{{n}}}{{{d}}}")),
                Some("lin") => out.push_str(&format!("{n}/{d}")),
                _ => out.push_str(&format!("\\frac{{{n}}}{{{d}}}")),
            }
        }
        "sSup" => out.push_str(&format!("{}^{{{}}}", base(part(el, "e")), part(el, "sup"))),
        "sSub" => out.push_str(&format!("{}_{{{}}}", base(part(el, "e")), part(el, "sub"))),
        "sSubSup" => out.push_str(&format!("{}_{{{}}}^{{{}}}", base(part(el, "e")), part(el, "sub"), part(el, "sup"))),
        "sPre" => out.push_str(&format!("{{}}_{{{}}}^{{{}}}{}", part(el, "sub"), part(el, "sup"), part(el, "e"))),
        "rad" => {
            let deg = part(el, "deg");
            if deg.is_empty() || on(prop(el, "radPr", "degHide")) {
                out.push_str(&format!("\\sqrt{{{}}}", part(el, "e")));
            } else {
                out.push_str(&format!("\\sqrt[{deg}]{{{}}}", part(el, "e")));
            }
        }
        "nary" => {
            // (without a sign, it is an integral)
            signs(prop(el, "naryPr", "chr").unwrap_or("∫"), out);
            let (sub, sup) = (part(el, "sub"), part(el, "sup"));
            if !sub.is_empty() {
                out.push_str(&format!("_{{{sub}}}"));
            }
            if !sup.is_empty() {
                out.push_str(&format!("^{{{sup}}}"));
            }
            out.push_str(&format!(" {}", part(el, "e")));
        }
        "d" => {
            let open = prop(el, "dPr", "begChr").unwrap_or("(");
            let close = prop(el, "dPr", "endChr").unwrap_or(")");
            let sep = prop(el, "dPr", "sepChr").unwrap_or("|");
            // A fraction without its bar in round brackets.
            let parts: Vec<&Node> = el.kids.iter().filter(|k| k.name == "e").collect();
            if let ("(", ")", [e]) = (open, close, &parts[..])
                && let Some(f) = e.child("f").filter(|f| prop(f, "fPr", "type") == Some("noBar") && e.kids.iter().all(|k| k.name == "f" || k.name.ends_with("Pr")))
            {
                out.push_str(&format!("\\binom{{{}}}{{{}}}", part(f, "num"), part(f, "den")));
                return;
            }
            let inner: Vec<String> = el.kids.iter().filter(|k| k.name == "e").map(latex).collect();
            out.push_str(&format!("\\left{}{}\\right{}", fence(open), inner.join(sep), fence(close)));
        }
        "func" => {
            out.push_str(&format!("{} {{{}}}", part(el, "fName"), part(el, "e")));
        }
        "limLow" | "limUpp" => {
            let low = el.name == "limLow";
            let (e, lim) = (part(el, "e"), part(el, "lim"));
            let (at, brace, stack) = if low { ('_', "underbrace", "underset") } else { ('^', "overbrace", "overset") };
            if matches!(lim.as_str(), "⏟" | "⏞") {
                out.push_str(&format!("\\{brace}{{{e}}}"));
            } else if e.starts_with(&format!("\\{brace}{{")) || (low && matches!(e.as_str(), "\\lim" | "\\max" | "\\min" | "\\sup" | "\\inf")) {
                out.push_str(&format!("{e}{at}{{{lim}}}"));
            } else {
                out.push_str(&format!("\\{stack}{{{lim}}}{{{e}}}"));
            }
        }
        "bar" => {
            let c = if prop(el, "barPr", "pos") == Some("top") { "overline" } else { "underline" };
            out.push_str(&format!("\\{c}{{{}}}", part(el, "e")));
        }
        "acc" => {
            let c = match prop(el, "accPr", "chr").unwrap_or("\u{302}") {
                "\u{303}" | "~" => "tilde",
                "\u{304}" | "\u{305}" | "¯" => "bar",
                "\u{307}" | "˙" => "dot",
                "\u{308}" | "¨" => "ddot",
                "\u{20d7}" | "→" => "vec",
                "\u{30c}" | "ˇ" => "check",
                _ => "hat",
            };
            out.push_str(&format!("\\{c}{{{}}}", part(el, "e")));
        }
        "groupChr" => {
            let c = if prop(el, "groupChrPr", "pos") == Some("top") { "overbrace" } else { "underbrace" };
            out.push_str(&format!("\\{c}{{{}}}", part(el, "e")));
        }
        "m" => {
            let rows: Vec<String> = el.kids.iter().filter(|k| k.name == "mr").map(|r| r.kids.iter().filter(|k| k.name == "e").map(latex).collect::<Vec<_>>().join(" & ")).collect();
            out.push_str(&format!("\\begin{{matrix}}{}\\end{{matrix}}", rows.join(" \\\\ ")));
        }
        "eqArr" => {
            // (an `&` of Word's marks where the lines meet)
            let rows: Vec<String> = el.kids.iter().filter(|k| k.name == "e").map(|e| latex(e).replace("\\&", "&")).collect();
            out.push_str(&format!("\\begin{{aligned}}{}\\end{{aligned}}", rows.join(" \\\\ ")));
        }
        "phant" => out.push_str(&part(el, "e")),
        n if n.ends_with("Pr") => {}
        // `box`, `borderBox`, tracked changes…: what they hold.
        "del" => {}
        _ => out.push_str(&latex(el)),
    }
}

fn fence(c: &str) -> &str {
    match c {
        "" => ".",
        "{" => "\\{",
        "}" => "\\}",
        "‖" => "\\|",
        "⟨" | "〈" => "\\langle ",
        "⟩" | "〉" => "\\rangle ",
        "⌊" => "\\lfloor ",
        "⌋" => "\\rfloor ",
        "⌈" => "\\lceil ",
        "⌉" => "\\rceil ",
        c => c,
    }
}

/// Names LaTeX has a command for.
const KNOWN: [&str; 25] = [
    "sin", "cos", "tan", "cot", "sec", "csc", "arcsin", "arccos", "arctan", "sinh", "cosh", "tanh", "log", "ln", "lg", "exp", "lim", "max", "min", "sup", "inf", "det", "dim", "ker", "gcd",
];

const SIGNS: [(char, &str); 78] = [
    ('α', "alpha"), ('β', "beta"), ('γ', "gamma"), ('δ', "delta"), ('ε', "varepsilon"), ('ϵ', "epsilon"), ('ζ', "zeta"), ('η', "eta"), ('θ', "theta"), ('ϑ', "vartheta"),
    ('ι', "iota"), ('κ', "kappa"), ('λ', "lambda"), ('μ', "mu"), ('ν', "nu"), ('ξ', "xi"), ('π', "pi"), ('ρ', "rho"), ('σ', "sigma"), ('ς', "varsigma"),
    ('τ', "tau"), ('υ', "upsilon"), ('φ', "varphi"), ('ϕ', "phi"), ('χ', "chi"), ('ψ', "psi"), ('ω', "omega"),
    ('Γ', "Gamma"), ('Δ', "Delta"), ('Θ', "Theta"), ('Λ', "Lambda"), ('Ξ', "Xi"), ('Π', "Pi"), ('Σ', "Sigma"), ('Φ', "Phi"), ('Ψ', "Psi"), ('Ω', "Omega"),
    ('∑', "sum"), ('∏', "prod"), ('∐', "coprod"), ('∫', "int"), ('∬', "iint"), ('∭', "iiint"), ('∮', "oint"), ('⋃', "bigcup"), ('⋂', "bigcap"),
    ('×', "times"), ('÷', "div"), ('·', "cdot"), ('⋅', "cdot"), ('±', "pm"), ('∓', "mp"), ('≤', "leq"), ('≥', "geq"), ('≠', "neq"), ('≈', "approx"), ('≡', "equiv"), ('∼', "sim"), ('∝', "propto"),
    ('∞', "infty"), ('∂', "partial"), ('∇', "nabla"), ('∈', "in"), ('∉', "notin"), ('⊂', "subset"), ('⊆', "subseteq"), ('∪', "cup"), ('∩', "cap"), ('∀', "forall"), ('∃', "exists"),
    ('→', "to"), ('←', "leftarrow"), ('⇒', "Rightarrow"), ('⇔', "Leftrightarrow"), ('↔', "leftrightarrow"), ('…', "ldots"), ('⋯', "cdots"), ('∅', "emptyset"),
];

fn signs(t: &str, out: &mut String) {
    for c in t.chars() {
        // Letters of the mathematical alphabets (𝑥) are the plain ones: LaTeX slants them itself.
        let c = match c as u32 {
            n @ 0x1D434..=0x1D44D => char::from_u32(n - 0x1D434 + 65).unwrap_or(c),
            n @ 0x1D44E..=0x1D467 => char::from_u32(n - 0x1D44E + 97).unwrap_or(c),
            0x210E => 'h',
            0x2212 => '-',
            _ => c,
        };
        if let Some(i) = "ℝℕℤℚℂ".chars().position(|x| x == c) {
            out.push_str(&format!("\\mathbb{{{}}}", ["R", "N", "Z", "Q", "C"][i]));
            continue;
        }
        if let Some((_, n)) = SIGNS.iter().find(|(s, _)| *s == c) {
            out.push_str(&format!("\\{n} "));
            continue;
        }
        match c {
            '\\' => out.push_str("\\backslash "),
            '{' | '}' | '%' | '#' | '$' | '&' | '_' => {
                out.push('\\');
                out.push(c);
            }
            '^' => out.push_str("\\hat{}"),
            '~' => out.push_str("\\sim "),
            '\u{2061}'..='\u{2064}' | '\u{200b}' => {}
            c => out.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tex(xml: &str) -> String {
        latex(&crate::word::parse(&format!("<x xmlns:m=\"m\"><m:oMath>{xml}</m:oMath></x>")).0.kids[0].kids[0])
    }

    fn r(t: &str) -> String {
        format!("<m:r><m:t>{t}</m:t></m:r>")
    }

    #[test]
    fn what_word_writes() {
        let plain = |t: &str| format!(r#"<m:r><m:rPr><m:sty m:val="p"/></m:rPr><m:t>{t}</m:t></m:r>"#);
        assert_eq!(tex(&format!("<m:func><m:fName>{}</m:fName><m:e>{}</m:e></m:func>", plain("sin"), r("θ"))), "\\sin {\\theta}");
        assert_eq!(tex(&format!("<m:func><m:fName><m:limLow><m:e>{}</m:e><m:lim>{}</m:lim></m:limLow></m:fName><m:e>{}</m:e></m:func>", plain("lim"), r("x→0"), r("f"))), "\\lim_{x\\to 0} {f}");
        assert_eq!(tex(r#"<m:r><m:rPr><m:scr m:val="double-struck"/></m:rPr><m:t>R</m:t></m:r>"#), "\\mathbb{R}");
        assert_eq!(tex(&r("ℕ")), "\\mathbb{N}");
        assert_eq!(tex(&plain("si a&amp;b")), "\\text{si a\\&b}");
        let two = |a: &str, b: &str| format!(r#"<m:d><m:dPr><m:begChr m:val="{a}"/><m:endChr m:val="{b}"/></m:dPr><m:e><m:f><m:fPr><m:type m:val="noBar"/></m:fPr><m:num>{}</m:num><m:den>{}</m:den></m:f></m:e></m:d>"#, r("n"), r("k"));
        assert_eq!(tex(&two("(", ")")), "\\binom{n}{k}");
        assert_eq!(tex(&two("[", "]")), "\\left[\\genfrac{}{}{0pt}{}{n}{k}\\right]");
        assert_eq!(tex(&format!("<m:limLow><m:e><m:limLow><m:e>{}</m:e><m:lim>{}</m:lim></m:limLow></m:e><m:lim>{}</m:lim></m:limLow>", r("a+b"), r("⏟"), r("c"))), "\\underbrace{a+b}_{c}");
        assert_eq!(tex(&format!(r#"<m:groupChr><m:groupChrPr><m:pos m:val="top"/></m:groupChrPr><m:e>{}</m:e></m:groupChr>"#, r("x"))), "\\overbrace{x}");
        assert_eq!(tex(&format!("<m:eqArr><m:e>{}</m:e><m:e>{}</m:e></m:eqArr>", r("a&amp;=1"), r("b&amp;=2"))), "\\begin{aligned}a&=1 \\\\ b&=2\\end{aligned}");
    }
}
