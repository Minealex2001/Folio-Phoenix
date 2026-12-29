//! Reading a formula: text to [`Expr`]. Two ways of writing are read. The one of the previous Folio (only calls,
//! literals and the names of the properties as they are, `concat(Nombre, " · ", Fecha límite)`), first, when all its
//! names exist; and the whole language: operators, `prop("Nombre")`, `x.f(…)`, lists, `let`.

use folio_i18n::tr;

use super::super::model::Database;
use super::super::value;
use super::FUNCTIONS;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Pow,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
    Not,
    Neg,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Str(String),
    Num(f64),
    Bool(bool),
    List(Vec<Expr>),
    /// `name` as it was written; what is before a dot is the first of `args`.
    Call { name: String, args: Vec<Expr> },
    /// A variable or a property.
    Name(String),
    One(Op, Box<Expr>),
    Two(Op, Box<Expr>, Box<Expr>),
}

const DEEPEST: usize = 64;

/// A piece of the text.
#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    Str(String),
    Num(f64),
    Word(String),
    Sign(&'static str),
}

const SIGNS: [&str; 27] = ["===", "!==", "==", "!=", "<=", ">=", "&&", "||", "(", ")", "[", "]", ",", ".", "+", "-", "*", "/", "%", "^", "<", ">", "!", "?", ":", "=", "≠"];

/// The pieces of `src`, each with where it is.
pub fn tokens(src: &str) -> Result<Vec<(Tok, std::ops::Range<usize>)>, String> {
    let mut out = Vec::new();
    let mut i = 0;
    'next: while let Some(c) = src[i..].chars().next() {
        let from = i;
        if c.is_whitespace() || c == '\u{200b}' || c == '\u{feff}' {
            i += c.len_utf8();
            continue;
        }
        if src[i..].starts_with("/*") {
            i = src[i..].find("*/").map_or(src.len(), |e| i + e + 2);
            continue;
        }
        if matches!(c, '"' | '“' | '”') {
            i += c.len_utf8();
            let mut s = String::new();
            while let Some(c) = src[i..].chars().next() {
                i += c.len_utf8();
                match c {
                    '"' | '“' | '”' => {
                        out.push((Tok::Str(s), from..i));
                        continue 'next;
                    }
                    '\\' => {
                        let Some(e) = src[i..].chars().next() else { break };
                        i += e.len_utf8();
                        match e {
                            'n' => s.push('\n'),
                            't' => s.push('\t'),
                            '"' | '\\' => s.push(e),
                            // (`\d`, of a regular expression)
                            e => s.extend(['\\', e]),
                        }
                    }
                    c => s.push(c),
                }
            }
            return Err(tr!("editor-db-fx-open-quote"));
        }
        if c.is_ascii_digit() || c == '.' && src[i + 1..].starts_with(|c: char| c.is_ascii_digit()) {
            let mut to = i + src[i..].find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(src.len() - i);
            let e = &src[to..];
            if e.starts_with(['e', 'E']) && e[1..].trim_start_matches(['+', '-']).starts_with(|c: char| c.is_ascii_digit()) {
                let sign = usize::from(e[1..].starts_with(['+', '-']));
                let digits = &e[1 + sign..];
                to += 1 + sign + digits.find(|c: char| !c.is_ascii_digit()).unwrap_or(digits.len());
            }
            // `[1].first()`: the dot is not of the number. `2024Q1` is a word.
            let mut n = &src[i..to];
            if n.ends_with('.') {
                n = &n[..n.len() - 1];
                to -= 1;
            }
            if let Some(v) = value::parse_num(n).filter(|_| !src[to..].starts_with(|c: char| c.is_alphabetic() || c == '_')) {
                out.push((Tok::Num(v), i..to));
                i = to;
                continue;
            }
        }
        if c.is_alphanumeric() || c == '_' || c == '$' || !c.is_ascii() && !matches!(c, '≠') {
            let to = i + src[i..].find(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '$' | '#') || !c.is_ascii() && !c.is_whitespace() && !matches!(c, '≠' | '“' | '”'))).unwrap_or(src.len() - i);
            out.push((Tok::Word(src[i..to].to_string()), i..to));
            i = to;
            continue;
        }
        match SIGNS.iter().find(|s| src[i..].starts_with(**s)) {
            Some(s) => {
                i += s.len();
                out.push((Tok::Sign(s), from..i));
            }
            None => return Err(tr!("editor-db-fx-unexpected", text = c.to_string())),
        }
    }
    Ok(out)
}

struct Reader {
    toks: Vec<Tok>,
    at: usize,
    depth: usize,
}

type Read<T> = Result<T, String>;

impl Reader {
    fn sign(&self, s: &str) -> bool {
        matches!(self.toks.get(self.at), Some(Tok::Sign(t)) if *t == s)
    }

    fn word(&self, w: &str) -> bool {
        matches!(self.toks.get(self.at), Some(Tok::Word(t)) if t.eq_ignore_ascii_case(w))
    }

    fn take(&mut self, s: &str) -> bool {
        let is = self.sign(s);
        self.at += usize::from(is);
        is
    }

    fn odd<T>(&self) -> Read<T> {
        Err(match self.toks.get(self.at) {
            None => tr!("editor-db-fx-unfinished"),
            Some(Tok::Sign(")")) => tr!("editor-db-fx-extra-paren"),
            Some(Tok::Sign(s)) => tr!("editor-db-fx-unexpected", text = *s),
            Some(Tok::Word(s)) => tr!("editor-db-fx-unexpected", text = s.as_str()),
            Some(Tok::Num(n)) => tr!("editor-db-fx-unexpected", text = value::fmt_num(*n)),
            Some(Tok::Str(s)) => tr!("editor-db-fx-unexpected", text = format!("\"{s}\"")),
        })
    }

    fn deeper<T>(&mut self, f: impl FnOnce(&mut Self) -> Read<T>) -> Read<T> {
        self.depth += 1;
        if self.depth > DEEPEST {
            return Err(tr!("editor-db-fx-too-nested"));
        }
        let r = f(self);
        self.depth -= 1;
        r
    }

    fn whole(&mut self) -> Read<Expr> {
        self.deeper(|r| {
            let c = r.binary(0)?;
            if !r.take("?") {
                return Ok(c);
            }
            let yes = r.whole()?;
            if !r.take(":") {
                return r.odd();
            }
            let no = r.whole()?;
            Ok(Expr::Call { name: "if".into(), args: vec![c, yes, no] })
        })
    }

    /// The operator here, if it holds as much as `least`, and how much.
    fn op(&self, least: u8) -> Option<(Op, u8)> {
        let (op, p) = match self.toks.get(self.at)? {
            Tok::Word(w) => match w.to_ascii_lowercase().as_str() {
                "or" => (Op::Or, 1),
                "and" => (Op::And, 2),
                _ => return None,
            },
            Tok::Sign(s) => match *s {
                "||" => (Op::Or, 1),
                "&&" => (Op::And, 2),
                "==" | "===" | "=" => (Op::Eq, 3),
                "!=" | "!==" | "≠" => (Op::Ne, 3),
                "<" => (Op::Lt, 4),
                "<=" => (Op::Le, 4),
                ">" => (Op::Gt, 4),
                ">=" => (Op::Ge, 4),
                "+" => (Op::Add, 5),
                "-" => (Op::Sub, 5),
                "*" => (Op::Mul, 6),
                "/" => (Op::Div, 6),
                "%" => (Op::Mod, 6),
                "^" => (Op::Pow, 8),
                _ => return None,
            },
            _ => return None,
        };
        (p >= least).then_some((op, p))
    }

    fn binary(&mut self, least: u8) -> Read<Expr> {
        let mut a = self.unary()?;
        while let Some((op, p)) = self.op(least) {
            self.at += 1;
            // (`2 ^ 3 ^ 2` is `2 ^ (3 ^ 2)`)
            let b = self.deeper(|r| r.binary(if op == Op::Pow { p } else { p + 1 }))?;
            a = Expr::Two(op, Box::new(a), Box::new(b));
        }
        Ok(a)
    }

    fn unary(&mut self) -> Read<Expr> {
        let call = matches!(self.toks.get(self.at + 1), Some(Tok::Sign("(")));
        if self.take("!") || self.word("not") && !call && {
            self.at += 1;
            true
        } {
            // (`not a == b` is `not (a == b)`; `!a == b`, almost never meant otherwise)
            let e = self.deeper(|r| r.binary(3))?;
            return Ok(Expr::One(Op::Not, Box::new(e)));
        }
        if self.take("-") {
            let e = self.deeper(|r| r.binary(7))?;
            return Ok(match e {
                Expr::Num(n) => Expr::Num(-n),
                e => Expr::One(Op::Neg, Box::new(e)),
            });
        }
        if self.take("+") {
            return self.deeper(Self::unary);
        }
        self.dotted()
    }

    fn dotted(&mut self) -> Read<Expr> {
        let mut e = self.first()?;
        loop {
            if self.take(".") {
                let Some(Tok::Word(name)) = self.toks.get(self.at).cloned() else { return self.odd() };
                self.at += 1;
                let mut args = vec![e];
                if self.take("(") {
                    args.extend(self.list(")", &name)?);
                }
                e = Expr::Call { name, args };
            } else if self.sign("[") {
                self.at += 1;
                let i = self.whole()?;
                if !self.take("]") {
                    return self.odd();
                }
                e = Expr::Call { name: "at".into(), args: vec![e, i] };
            } else {
                return Ok(e);
            }
        }
    }

    /// What is between commas up to `end`.
    fn list(&mut self, end: &str, name: &str) -> Read<Vec<Expr>> {
        let mut out = Vec::new();
        loop {
            // (a comma too many at the end says nothing)
            if self.take(end) {
                return Ok(out);
            }
            if self.at >= self.toks.len() {
                return Err(if end == ")" { tr!("editor-db-fx-missing-paren-in", name = name) } else { tr!("editor-db-fx-unfinished") });
            }
            out.push(self.whole()?);
            if !self.take(",") && !self.sign(end) {
                return match self.toks.get(self.at) {
                    None => Err(if end == ")" { tr!("editor-db-fx-missing-paren-in", name = name) } else { tr!("editor-db-fx-unfinished") }),
                    _ => self.odd(),
                };
            }
        }
    }

    fn first(&mut self) -> Read<Expr> {
        let Some(t) = self.toks.get(self.at).cloned() else { return self.odd() };
        match t {
            Tok::Num(n) => {
                self.at += 1;
                Ok(Expr::Num(n))
            }
            Tok::Str(s) => {
                self.at += 1;
                Ok(Expr::Str(s))
            }
            Tok::Sign("(") => {
                self.at += 1;
                let e = self.whole()?;
                if !self.take(")") {
                    return if self.at >= self.toks.len() { Err(tr!("editor-db-fx-missing-paren")) } else { self.odd() };
                }
                Ok(e)
            }
            Tok::Sign("[") => {
                self.at += 1;
                Ok(Expr::List(self.list("]", "")?))
            }
            Tok::Word(w) => {
                self.at += 1;
                if self.take("(") {
                    let args = self.list(")", &w)?;
                    return Ok(Expr::Call { name: w, args });
                }
                if let "true" | "false" = w.as_str() {
                    return Ok(Expr::Bool(w == "true"));
                }
                // The name of a property, with its spaces.
                let mut name = w;
                while let Some(Tok::Word(w)) = self.toks.get(self.at) {
                    let next_calls = matches!(self.toks.get(self.at + 1), Some(Tok::Sign("(")));
                    if next_calls || w.eq_ignore_ascii_case("and") || w.eq_ignore_ascii_case("or") {
                        break;
                    }
                    name = format!("{name} {w}");
                    self.at += 1;
                }
                Ok(Expr::Name(name))
            }
            Tok::Sign(_) => self.odd(),
        }
    }
}

/// The whole language.
fn whole(src: &str) -> Read<Expr> {
    let toks = tokens(src)?.into_iter().map(|t| t.0).collect();
    let mut r = Reader { toks, at: 0, depth: 0 };
    let e = r.whole()?;
    if r.at < r.toks.len() { r.odd() } else { Ok(e) }
}

// ---------------------------------------------------------------------------- the previous Folio's

fn split_args(body: &str) -> Option<Vec<String>> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let (mut depth, mut quote) = (0i32, false);
    for ch in body.chars() {
        if ch == '"' {
            quote = !quote;
        } else if !quote {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth < 0 {
                        return None;
                    }
                }
                ',' if depth == 0 => {
                    out.push(cur.trim().to_string());
                    cur.clear();
                    continue;
                }
                _ => {}
            }
        }
        cur.push(ch);
    }
    if quote || depth != 0 {
        return None;
    }
    let tail = cur.trim();
    if !tail.is_empty() {
        out.push(tail.to_string());
    }
    Some(out)
}

/// `None`: something of it is not of that language, or not a name of `db`.
fn plain(src: &str, db: &Database, depth: usize) -> Option<Expr> {
    if depth > DEEPEST {
        return None;
    }
    let s = src.trim();
    if s.is_empty() {
        return Some(Expr::Str(String::new()));
    }
    if db.properties.iter().any(|p| p.name == s || p.id == s) {
        return Some(Expr::Name(s.to_string()));
    }
    if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') && !s[1..s.len() - 1].contains(['"', '\\']) {
        return Some(Expr::Str(s[1..s.len() - 1].to_string()));
    }
    if let Some(n) = value::parse_num(s) {
        return Some(Expr::Num(n));
    }
    if s == "true" || s == "false" {
        return Some(Expr::Bool(s == "true"));
    }
    let name = s[..s.find('(')?].trim();
    let lower = name.to_lowercase();
    if !s.ends_with(')') || !FUNCTIONS.iter().any(|f| f.0 == lower) {
        return None;
    }
    let args = split_args(&s[s.find('(')? + 1..s.len() - 1])?.iter().map(|a| plain(a, db, depth + 1)).collect::<Option<Vec<_>>>()?;
    Some(Expr::Call { name: name.to_string(), args })
}

/// Read `src` for a database: the names in it are its own.
pub fn read(src: &str, db: &Database) -> Result<Expr, String> {
    match plain(src, db, 0) {
        Some(e) => Ok(e),
        None => whole(src),
    }
}
