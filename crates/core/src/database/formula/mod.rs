//! Formulas. The language is that of Notion's formulas over the one of the previous Folio: operators, texts, lists, dates,
//! people, variables (`let`), what is in the pages of a relation (`Tareas.map(current.prop("Horas")).sum()`), and the
//! properties by their name, bare (`Precio * 2`) or as `prop("Precio")`. Function names ignore case. Mistakes are
//! reported (an unknown function or property, a missing parenthesis, a wrong number of arguments, a division by zero).
//!
//! Three functions are not called as in Notion, because here their names were already of something else; what comes from
//! there is translated ([`from_notion`]): `day` is the day of the month (`weekday`, that of the week), `date` reads a
//! date, and `replace` replaces the text as it is, all the times (`replaceFirst` and `replaceAll`, by a pattern).

mod notion;
mod read;
mod run;

pub use notion::{Names, bare, from_notion, rename};
pub use read::{Expr, Op, read};
pub(crate) use run::add_units;
pub use run::{FVal, evaluate, property};

/// The usage text of a function in the current language: the function names never change, only the
/// words of its arguments («texto» → «text»).
pub fn usage_text(usage: &str) -> String {
    if folio_i18n::lang() == folio_i18n::Lang::Es {
        return usage.to_string();
    }
    const WORDS: &[(&str, &str)] = &[
        ("condición", "condition"),
        ("sí", "then"),
        ("no", "else"),
        ("texto", "text"),
        ("buscado", "search"),
        ("decimales", "decimals"),
        ("exponente", "exponent"),
        ("inicio", "start"),
        ("fin", "end"),
        ("buscar", "find"),
        ("poner", "replacement"),
        ("desde", "from"),
        ("hasta", "to"),
        ("fecha", "date"),
        ("unidad", "unit"),
        ("lista", "list"),
        ("valor", "value"),
        ("patrón", "pattern"),
        ("nombre", "name"),
        ("persona", "person"),
        ("dirección", "address"),
        ("moneda", "currency"),
        ("veces", "times"),
        ("separador", "separator"),
        ("página", "page"),
        ("orden", "order"),
    ];
    let mut out = String::new();
    let mut word = String::new();
    let mut quoted = false;
    let flush = |word: &mut String, out: &mut String| {
        if !word.is_empty() {
            match WORDS.iter().find(|(es, _)| es == word) {
                Some((_, en)) => out.push_str(en),
                None => out.push_str(word),
            }
            word.clear();
        }
    };
    for ch in usage.chars() {
        if ch == '"' {
            flush(&mut word, &mut out);
            quoted = !quoted;
            out.push(ch);
        } else if !quoted && ch.is_alphabetic() {
            word.push(ch);
        } else {
            flush(&mut word, &mut out);
            out.push(ch);
        }
    }
    flush(&mut word, &mut out);
    out
}

/// The functions, with their minimum and maximum number of arguments (`usize::MAX`: any).
pub const FUNCTIONS: &[(&str, usize, usize, &str)] = &[
    ("if", 3, 3, "if(condición, sí, no)"),
    ("concat", 0, usize::MAX, "concat(a, b, …)"),
    ("upper", 1, 1, "upper(texto)"),
    ("lower", 1, 1, "lower(texto)"),
    ("contains", 2, 2, "contains(texto, buscado)"),
    ("add", 2, 2, "add(a, b)"),
    ("sub", 2, 2, "sub(a, b)"),
    ("mul", 2, 2, "mul(a, b)"),
    ("div", 2, 2, "div(a, b)"),
    ("floor", 1, 1, "floor(n)"),
    ("ceil", 1, 1, "ceil(n)"),
    ("round", 1, 2, "round(n, decimales)"),
    ("abs", 1, 1, "abs(n)"),
    ("mod", 2, 2, "mod(a, b)"),
    ("power", 2, 2, "power(base, exponente)"),
    ("not", 1, 1, "not(a)"),
    ("and", 2, usize::MAX, "and(a, b)"),
    ("or", 2, usize::MAX, "or(a, b)"),
    ("isempty", 1, 1, "isEmpty(a)"),
    ("isnotempty", 1, 1, "isNotEmpty(a)"),
    ("length", 1, 1, "length(texto)"),
    ("trim", 1, 1, "trim(texto)"),
    ("replace", 3, 3, "replace(texto, buscar, poner)"),
    ("slice", 1, 3, "slice(texto, inicio, fin)"),
    ("prop", 1, 2, "prop(\"nombre\")"),
    ("ifs", 2, usize::MAX, "ifs(condición, valor, …, valor)"),
    ("let", 3, 3, "let(x, valor, x + 1)"),
    ("lets", 3, usize::MAX, "lets(x, valor, y, valor, x + y)"),
    ("empty", 0, 1, "empty(a)"),
    ("equal", 2, 2, "equal(a, b)"),
    ("unequal", 2, 2, "unequal(a, b)"),
    ("substring", 2, 3, "substring(texto, inicio, fin)"),
    ("replacefirst", 3, 3, "replaceFirst(texto, patrón, poner)"),
    ("replaceall", 3, 3, "replaceAll(texto, patrón, poner)"),
    ("test", 2, 2, "test(texto, patrón)"),
    ("match", 2, 2, "match(texto, patrón)"),
    ("repeat", 2, 2, "repeat(texto, veces)"),
    ("padstart", 2, 3, "padStart(texto, n, texto)"),
    ("padend", 2, 3, "padEnd(texto, n, texto)"),
    ("split", 1, 2, "split(texto, separador)"),
    ("format", 1, 1, "format(valor)"),
    ("formatnumber", 1, 3, "formatNumber(n, \"€\", decimales)"),
    ("tonumber", 1, 1, "toNumber(valor)"),
    ("link", 2, 2, "link(texto, dirección)"),
    ("style", 2, usize::MAX, "style(texto, \"b\", \"red\")"),
    ("unstyle", 1, usize::MAX, "unstyle(texto)"),
    ("sum", 1, usize::MAX, "sum(lista)"),
    ("mean", 1, usize::MAX, "mean(lista)"),
    ("median", 1, usize::MAX, "median(lista)"),
    ("min", 1, usize::MAX, "min(lista)"),
    ("max", 1, usize::MAX, "max(lista)"),
    ("count", 1, 2, "count(lista)"),
    ("subtract", 2, 2, "subtract(a, b)"),
    ("multiply", 2, 2, "multiply(a, b)"),
    ("divide", 2, 2, "divide(a, b)"),
    ("pow", 2, 2, "pow(base, exponente)"),
    ("sqrt", 1, 1, "sqrt(n)"),
    ("cbrt", 1, 1, "cbrt(n)"),
    ("exp", 1, 1, "exp(n)"),
    ("ln", 1, 1, "ln(n)"),
    ("log10", 1, 1, "log10(n)"),
    ("log2", 1, 1, "log2(n)"),
    ("sign", 1, 1, "sign(n)"),
    ("pi", 0, 0, "pi()"),
    ("e", 0, 0, "e()"),
    ("at", 2, 2, "at(lista, n)"),
    ("first", 1, 1, "first(lista)"),
    ("last", 1, 1, "last(lista)"),
    ("map", 2, 2, "map(lista, current)"),
    ("filter", 2, 2, "filter(lista, condición)"),
    ("find", 2, 2, "find(lista, condición)"),
    ("findindex", 2, 2, "findIndex(lista, condición)"),
    ("some", 2, 2, "some(lista, condición)"),
    ("every", 2, 2, "every(lista, condición)"),
    ("includes", 2, 2, "includes(lista, valor)"),
    ("sort", 1, 2, "sort(lista, orden)"),
    ("reverse", 1, 1, "reverse(lista)"),
    ("unique", 1, 1, "unique(lista)"),
    ("flat", 1, 1, "flat(lista)"),
    ("join", 1, 2, "join(lista, separador)"),
    ("name", 1, 1, "name(persona)"),
    ("email", 1, 1, "email(persona)"),
    ("id", 0, 1, "id(página)"),
    ("today", 0, 0, "today()"),
    ("now", 0, 0, "now()"),
    ("date", 1, 1, "date(texto)"),
    ("daysbetween", 2, 2, "daysBetween(desde, hasta)"),
    ("dateadd", 3, 3, "dateAdd(fecha, n, \"day|week|month|year\")"),
    ("datesubtract", 3, 3, "dateSubtract(fecha, n, unidad)"),
    ("dateformat", 1, 2, "dateFormat(fecha, \"DD/MM/YYYY\")"),
    ("year", 1, 1, "year(fecha)"),
    ("month", 1, 1, "month(fecha)"),
    ("day", 1, 1, "day(fecha)"),
    ("weekday", 1, 1, "weekday(fecha)"),
    ("week", 1, 1, "week(fecha)"),
    ("hour", 1, 1, "hour(fecha)"),
    ("minute", 1, 1, "minute(fecha)"),
    ("datebetween", 3, 3, "dateBetween(fecha, fecha, unidad)"),
    ("daterange", 2, 2, "dateRange(inicio, fin)"),
    ("datestart", 1, 1, "dateStart(fecha)"),
    ("dateend", 1, 1, "dateEnd(fecha)"),
    ("parsedate", 1, 1, "parseDate(texto)"),
    ("formatdate", 2, 2, "formatDate(fecha, \"D MMMM YYYY\")"),
    ("timestamp", 1, 1, "timestamp(fecha)"),
    ("fromtimestamp", 1, 1, "fromTimestamp(n)"),
];


pub const MAX_DEPTH: usize = 12;
