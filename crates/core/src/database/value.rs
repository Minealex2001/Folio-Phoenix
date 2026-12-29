//! Cell values: what a property keeps (`sanitizedValue`), how it reads as text, how two values
//! compare, and the small date parser the formulas, filters and views share.

use folio_i18n::tr;
use std::cmp::Ordering;

use serde_json::{Number, Value};

use super::model::{PropType, Property};

pub const DAY_MS: i64 = 86_400_000;

/// What "now" is for formulas (`now()`): Unix milliseconds and the local offset.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ctx {
    pub now_ms: i64,
    pub offset_ms: i64,
}

impl Ctx {
    pub fn now(self) -> DateTime {
        DateTime(self.now_ms + self.offset_ms)
    }

    pub fn today(self) -> DateTime {
        DateTime::from_day(self.now().day())
    }
}

/// A number as text: whole numbers without decimals, the rest with up to 10 (trailing zeros cut).
pub fn fmt_num(f: f64) -> String {
    if !f.is_finite() {
        return if f.is_nan() { "NaN".into() } else if f > 0. { "∞".into() } else { "-∞".into() };
    }
    if f.fract() == 0. && f.abs() < 1e15 {
        return format!("{}", f as i64);
    }
    let s = format!("{f:.10}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.to_string() }
}

/// A number to be read, not written: `1.204,50 €`, `1,204.5`. With a currency, its cents are two.
pub fn pretty_num(f: f64, unit: Option<&str>) -> String {
    pretty_with(f, unit, false)
}

/// The same, with that many decimals (`None`: those it needs).
pub fn pretty_digits(f: f64, unit: Option<&str>, digits: Option<usize>) -> String {
    match digits {
        None => pretty_num(f, unit),
        Some(d) => pretty_of(f, unit, d, d),
    }
}

/// The same; `cents`: also when it has none, next to others that do.
pub(super) fn pretty_with(f: f64, unit: Option<&str>, cents: bool) -> String {
    let money = unit.map(str::trim).is_none_or(|u| u != "%");
    let digits = if !cents && f.fract().abs() < 1e-9 { 0 } else { 2 };
    pretty_of(f, unit, digits, if money { digits } else { 0 })
}

/// With `digits` decimals, of which those after `least` are not said if they are zeros.
fn pretty_of(f: f64, unit: Option<&str>, digits: usize, least: usize) -> String {
    let unit = unit.map(str::trim).filter(|u| !u.is_empty());
    if !f.is_finite() {
        return fmt_num(f);
    }
    let s = format!("{:.digits$}", f.abs());
    let (whole, mut cents) = s.split_once('.').unwrap_or((&s, ""));
    while cents.len() > least && cents.ends_with('0') {
        cents = &cents[..cents.len() - 1];
    }
    let (dot, comma) = folio_i18n::pick((".", ","), (",", "."));
    let mut out = String::new();
    if f < 0. && s.chars().any(|c| c.is_ascii_digit() && c != '0') {
        out.push('-');
    }
    let ahead = folio_i18n::pick(false, unit.is_some_and(|u| u.ends_with(['$', '£', '€', '¥', '₹', '₩'])));
    if let Some(u) = unit.filter(|_| ahead) {
        out.push_str(u);
    }
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
            out.push_str(dot);
        }
        out.push(c);
    }
    if !cents.is_empty() {
        out.push_str(comma);
        out.push_str(cents);
    }
    if let Some(u) = unit.filter(|_| !ahead) {
        if folio_i18n::pick(true, u != "%") {
            out.push('\u{a0}');
        }
        out.push_str(u);
    }
    out
}

/// The sign of a currency, by its name in Notion or its code (`eur`).
pub fn currency(name: &str) -> Option<&'static str> {
    Some(match name.trim().to_lowercase().as_str() {
        "percent" => "%",
        "dollar" | "usd" => "$",
        "euro" | "eur" => "€",
        "pound" | "gbp" => "£",
        "yen" | "jpy" => "¥",
        "ruble" | "rub" => "₽",
        "rupee" | "inr" => "₹",
        "won" | "krw" => "₩",
        "yuan" | "cny" => "CN¥",
        "real" | "brl" => "R$",
        "lira" | "try" => "₺",
        "rupiah" | "idr" => "Rp",
        "franc" | "chf" => "CHF",
        "krona" | "norwegian_krone" | "danish_krone" | "sek" | "nok" | "dkk" => "kr",
        "zloty" | "pln" => "zł",
        "baht" | "thb" => "฿",
        "forint" | "huf" => "Ft",
        "koruna" | "czk" => "Kč",
        "shekel" | "ils" => "₪",
        "philippine_peso" | "php" => "₱",
        "dirham" | "aed" => "AED",
        "riyal" | "sar" => "SAR",
        "ringgit" | "myr" => "RM",
        "leu" | "ron" => "lei",
        "rand" | "zar" => "R",
        "canadian_dollar" | "cad" => "CA$",
        "australian_dollar" | "aud" => "A$",
        "singapore_dollar" | "sgd" => "S$",
        "hong_kong_dollar" | "hkd" => "HK$",
        "new_zealand_dollar" | "nzd" => "NZ$",
        "new_taiwan_dollar" | "twd" => "NT$",
        "mexican_peso" | "mxn" => "MX$",
        "chilean_peso" | "clp" => "CLP$",
        "colombian_peso" | "cop" => "COP$",
        "argentine_peso" | "ars" => "ARS$",
        "uruguayan_peso" | "uyu" => "UYU$",
        "peruvian_sol" | "pen" => "S/",
        _ => return None,
    })
}

pub fn num_value(f: f64) -> Value {
    if f.fract() == 0. && f.abs() < 9e15 {
        return Value::from(f as i64);
    }
    Number::from_f64(f).map(Value::Number).unwrap_or(Value::Null)
}

/// `'$v'` in Dart: what the old app compared in filters and stored as text.
pub fn dart_string(v: &Value) -> String {
    match v {
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => {
            if n.is_i64() || n.is_u64() {
                n.to_string()
            } else {
                let f = n.as_f64().unwrap_or(0.);
                if f.fract() == 0. && f.abs() < 1e21 { format!("{f:.1}") } else { format!("{f}") }
            }
        }
        Value::String(s) => s.clone(),
        Value::Array(a) => format!("[{}]", a.iter().map(dart_string).collect::<Vec<_>>().join(", ")),
        Value::Object(_) => v.to_string(),
    }
}

/// A value as the user reads it: empty for nothing, lists joined by commas, numbers tidy.
pub fn display(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::Bool(b) => if *b { tr!("editor-header-yes") } else { tr!("editor-header-no") },
        Value::Number(n) => fmt_num(n.as_f64().unwrap_or(0.)),
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().map(display).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", "),
        Value::Object(_) => v.to_string(),
    }
}

/// A plain number in a string (Dart's `num.tryParse`, decimal forms only).
pub fn parse_num(s: &str) -> Option<f64> {
    let t = s.trim();
    if t.is_empty() {
        return None;
    }
    let b = t.as_bytes();
    let mut i = 0;
    if matches!(b.first(), Some(b'+' | b'-')) {
        i += 1;
    }
    let digits = |i: &mut usize| {
        let s = *i;
        while *i < b.len() && b[*i].is_ascii_digit() {
            *i += 1;
        }
        *i - s
    };
    let mut n = digits(&mut i);
    if i < b.len() && b[i] == b'.' {
        i += 1;
        n += digits(&mut i);
    }
    if n == 0 {
        return None;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        i += 1;
        if matches!(b.get(i), Some(b'+' | b'-')) {
            i += 1;
        }
        if digits(&mut i) == 0 {
            return None;
        }
    }
    if i != b.len() {
        return None;
    }
    t.parse::<f64>().ok()
}

/// What property `p` keeps when given `raw` (the old app's `sanitizedValue`).
pub fn sanitize(p: &Property, raw: Option<&Value>) -> Value {
    let raw = raw.filter(|v| !v.is_null());
    match p.ty {
        PropType::Number => match raw {
            Some(Value::Number(n)) => Value::Number(n.clone()),
            Some(Value::String(s)) => parse_num(s).map(num_value).unwrap_or(Value::Null),
            _ => Value::Null,
        },
        PropType::Checkbox => match raw {
            Some(Value::Bool(b)) => Value::Bool(*b),
            Some(Value::String(s)) => Value::Bool(matches!(s.trim().to_lowercase().as_str(), "true" | "1" | "yes")),
            _ => Value::Bool(false),
        },
        PropType::MultiSelect | PropType::Files | PropType::Relation | PropType::Person => match raw {
            Some(Value::Array(a)) => Value::Array(a.iter().map(|e| Value::String(super::model::elem_string(e))).collect()),
            None => Value::Array(Vec::new()),
            Some(Value::String(s)) if s.trim().is_empty() => Value::Array(Vec::new()),
            Some(v) => Value::Array(vec![Value::String(super::model::elem_string(v))]),
        },
        _ => match raw {
            None => Value::String(String::new()),
            Some(Value::String(s)) => Value::String(s.clone()),
            Some(v) => Value::String(dart_string(v)),
        },
    }
}

pub fn is_empty_value(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::String(s) => s.trim().is_empty(),
        Value::Array(a) => a.is_empty(),
        _ => false,
    }
}

/// The list items of a value (lists, or one non-empty string).
pub fn list_of(v: &Value) -> Vec<String> {
    match v {
        Value::Array(a) => a.iter().map(super::model::elem_string).collect(),
        Value::Null => Vec::new(),
        Value::String(s) if s.trim().is_empty() => Vec::new(),
        other => vec![super::model::elem_string(other)],
    }
}

// ------------------------------------------------------------------------------------ dates

/// Days since 1970-01-01 of a civil date (proleptic Gregorian; month may overflow either way).
pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    // Normalise the month first (Dart's DateTime(y, m + n, d) does).
    let y = y + (m - 1).div_euclid(12);
    let m = (m - 1).rem_euclid(12) + 1;
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468 + (d - 1)
}

/// (year, month, day) of a day number.
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// A date and time without a zone: milliseconds since 1970-01-01 00:00 (local reading).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct DateTime(pub i64);

impl DateTime {
    pub fn day(self) -> i64 {
        self.0.div_euclid(DAY_MS)
    }

    pub fn ms_of_day(self) -> i64 {
        self.0.rem_euclid(DAY_MS)
    }

    pub fn ymd(self) -> (i64, u32, u32) {
        civil_from_days(self.day())
    }

    pub fn from_day(day: i64) -> Self {
        DateTime(day * DAY_MS)
    }

    /// `YYYY-MM-DD`.
    pub fn iso_date(self) -> String {
        let (y, m, d) = self.ymd();
        format!("{y:04}-{m:02}-{d:02}")
    }

    /// `YYYY-MM-DDTHH:MM:SS.mmm` (Dart's `toIso8601String` of a local time).
    pub fn iso(self) -> String {
        let ms = self.ms_of_day();
        format!("{}T{:02}:{:02}:{:02}.{:03}", self.iso_date(), ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
    }

    /// ISO weekday, Monday = 1 … Sunday = 7.
    pub fn weekday(self) -> u32 {
        ((self.day() + 3).rem_euclid(7) + 1) as u32
    }
}

/// Dates the old app's `DateTime.tryParse` reads: `YYYY-MM-DD`, optionally followed by `T` or
/// a space and `HH:MM[:SS[.fff]]`, optionally `Z` or `±HH[:MM]` (converted to UTC).
/// Of a range (`start/end`), its start.
pub fn parse_date(s: &str) -> Option<DateTime> {
    let s = s.split('/').next()?.trim();
    let b = s.as_bytes();
    let num = |from: usize, len: usize| -> Option<i64> {
        let part = s.get(from..from + len)?;
        if part.bytes().all(|c| c.is_ascii_digit()) { part.parse().ok() } else { None }
    };
    if b.len() < 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let (y, m, d) = (num(0, 4)?, num(5, 2)?, num(8, 2)?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let mut ms = 0i64;
    let mut i = 10;
    if i < b.len() {
        if !matches!(b[i], b'T' | b't' | b' ') {
            return None;
        }
        i += 1;
        let h = num(i, 2)?;
        if b.get(i + 2) != Some(&b':') {
            return None;
        }
        let mi = num(i + 3, 2)?;
        i += 5;
        let mut sec = 0;
        let mut frac = 0;
        if b.get(i) == Some(&b':') {
            sec = num(i + 1, 2)?;
            i += 3;
            if matches!(b.get(i), Some(b'.' | b',')) {
                i += 1;
                let st = i;
                while i < b.len() && b[i].is_ascii_digit() {
                    i += 1;
                }
                let digits = &s[st..i];
                if digits.is_empty() {
                    return None;
                }
                let mut f = digits.chars().take(3).collect::<String>();
                while f.len() < 3 {
                    f.push('0');
                }
                frac = f.parse().ok()?;
            }
        }
        if h > 24 || mi > 59 || sec > 59 {
            return None;
        }
        ms = ((h * 60 + mi) * 60 + sec) * 1000 + frac;
        if i < b.len() {
            match b[i] {
                b'Z' | b'z' if i + 1 == b.len() => {}
                b'+' | b'-' => {
                    let sign = if b[i] == b'+' { 1 } else { -1 };
                    let oh = num(i + 1, 2)?;
                    let rest = &s[i + 3..];
                    let om = match rest.len() {
                        0 => 0,
                        2 => num(i + 3, 2)?,
                        3 if rest.starts_with(':') => num(i + 4, 2)?,
                        _ => return None,
                    };
                    ms -= sign * (oh * 60 + om) * 60_000;
                }
                _ => return None,
            }
        }
    }
    Some(DateTime(days_from_civil(y, m, d) * DAY_MS + ms))
}

/// A date as a cell keeps it: `2026-01-02`, with its time (`2026-01-02T10:30`), or from one to another
/// (`2026-01-02/2026-01-05`, as in ISO 8601).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct When {
    pub at: DateTime,
    /// It says the time, not only the day.
    pub timed: bool,
    /// Never before `at`.
    pub end: Option<DateTime>,
}

impl When {
    pub fn day(at: DateTime) -> Self {
        Self { at: DateTime::from_day(at.day()), timed: false, end: None }
    }

    pub fn time(at: DateTime) -> Self {
        Self { at, timed: true, end: None }
    }

    pub fn parse(s: &str) -> Option<Self> {
        let (a, b) = s.split_once('/').map_or((s, None), |(a, b)| (a, Some(b)));
        let at = parse_date(a)?;
        let timed = a.trim().len() > 10;
        let end = b.and_then(parse_date).filter(|e| *e >= at);
        Some(Self { at, timed, end })
    }

    /// As it is kept.
    pub fn iso(self) -> String {
        let one = |d: DateTime| if self.timed { d.iso()[..16].to_string() } else { d.iso_date() };
        match self.end {
            Some(e) => format!("{}/{}", one(self.at), one(e)),
            None => one(self.at),
        }
    }

    /// As it is shown where it is written: [`When::parse`] reads it back.
    pub fn written(self) -> String {
        self.iso().replace('T', " ").replace('/', " / ")
    }

    /// The last day it takes.
    pub fn last_day(self) -> i64 {
        self.end.unwrap_or(self.at).day()
    }

    /// As it is read: «2 – 5 ene 2026».
    pub fn pretty(self) -> String {
        let day = |d: DateTime, month: bool, year: bool| {
            let (y, m, day) = d.ymd();
            let mut s = day.to_string();
            if month {
                s = format!("{s} {}", months_short()[(m - 1) as usize]);
            }
            if year { format!("{s} {y}") } else { s }
        };
        let time = |d: DateTime| format!("{:02}:{:02}", d.ms_of_day() / 3_600_000, d.ms_of_day() / 60_000 % 60);
        let one = |d: DateTime| if self.timed { format!("{}, {}", day(d, true, true), time(d)) } else { day(d, true, true) };
        let Some(end) = self.end.filter(|e| *e != self.at) else { return one(self.at) };
        let ((y, m, _), (y2, m2, _)) = (self.at.ymd(), end.ymd());
        match self.timed {
            true if self.at.day() == end.day() => format!("{} – {}", one(self.at), time(end)),
            true => format!("{} – {}", one(self.at), one(end)),
            false => format!("{} – {}", day(self.at, (y, m) != (y2, m2), y != y2), day(end, true, true)),
        }
    }
}

/// Day number of a date-like value (`YYYY-MM-DD…`).
pub fn day_of(v: &Value) -> Option<i64> {
    match v {
        Value::String(s) => parse_date(s).map(DateTime::day),
        _ => None,
    }
}

/// The old app's `_compareValues`: nothing first, numbers, booleans, dates, then text (no case).
pub fn compare(a: &Value, b: &Value) -> Ordering {
    match (a, b) {
        (Value::Null, Value::Null) => return Ordering::Equal,
        (Value::Null, _) => return Ordering::Less,
        (_, Value::Null) => return Ordering::Greater,
        (Value::Number(x), Value::Number(y)) => return x.as_f64().unwrap_or(0.).partial_cmp(&y.as_f64().unwrap_or(0.)).unwrap_or(Ordering::Equal),
        (Value::Bool(x), Value::Bool(y)) => return x.cmp(y),
        _ => {}
    }
    let (sa, sb) = (display(a), display(b));
    if let (Some(x), Some(y)) = (parse_date(&sa), parse_date(&sb)) {
        return x.cmp(&y);
    }
    sa.to_lowercase().cmp(&sb.to_lowercase())
}

/// Spanish month names (short) for the views.
/// Short month names (current language), January first.
pub fn months_short() -> [&'static str; 12] {
    [folio_i18n::tr_static!("common-month-short-1"), folio_i18n::tr_static!("common-month-short-2"), folio_i18n::tr_static!("common-month-short-3"), folio_i18n::tr_static!("common-month-short-4"), folio_i18n::tr_static!("common-month-short-5"), folio_i18n::tr_static!("common-month-short-6"), folio_i18n::tr_static!("common-month-short-7"), folio_i18n::tr_static!("common-month-short-8"), folio_i18n::tr_static!("common-month-short-9"), folio_i18n::tr_static!("common-month-short-10"), folio_i18n::tr_static!("common-month-short-11"), folio_i18n::tr_static!("common-month-short-12")]
}

/// The days of the week (current language), Monday first.
pub fn weekdays() -> [&'static str; 7] {
    use folio_i18n::tr_static;
    [tr_static!("common-weekday-1"), tr_static!("common-weekday-2"), tr_static!("common-weekday-3"), tr_static!("common-weekday-4"), tr_static!("common-weekday-5"), tr_static!("common-weekday-6"), tr_static!("common-weekday-7")]
}

pub fn weekdays_short() -> [&'static str; 7] {
    use folio_i18n::tr_static;
    [tr_static!("common-weekday-short-1"), tr_static!("common-weekday-short-2"), tr_static!("common-weekday-short-3"), tr_static!("common-weekday-short-4"), tr_static!("common-weekday-short-5"), tr_static!("common-weekday-short-6"), tr_static!("common-weekday-short-7")]
}

/// Long month names (current language), January first.
pub fn months_long() -> [&'static str; 12] {
    [folio_i18n::tr_static!("common-month-1"), folio_i18n::tr_static!("common-month-2"), folio_i18n::tr_static!("common-month-3"), folio_i18n::tr_static!("common-month-4"), folio_i18n::tr_static!("common-month-5"), folio_i18n::tr_static!("common-month-6"), folio_i18n::tr_static!("common-month-7"), folio_i18n::tr_static!("common-month-8"), folio_i18n::tr_static!("common-month-9"), folio_i18n::tr_static!("common-month-10"), folio_i18n::tr_static!("common-month-11"), folio_i18n::tr_static!("common-month-12")]
}

/// "13 dic 2026" for a `YYYY-MM-DD` value, also with its time and its end; the text unchanged when it is not a date.
pub fn pretty_date(s: &str) -> String {
    match When::parse(s) {
        // (midnight says nothing: the old app wrote it in every date)
        Some(w) => When { timed: w.timed && (w.at.ms_of_day() != 0 || w.end.is_some_and(|e| e.ms_of_day() != 0)), ..w }.pretty(),
        None => s.to_string(),
    }
}

/// ISO week number of a day.
pub fn iso_week(day: i64) -> u32 {
    let wd = DateTime::from_day(day).weekday() as i64; // 1..7
    let thursday = day - wd + 4;
    let (y, _, _) = civil_from_days(thursday);
    let jan1 = days_from_civil(y, 1, 1);
    ((thursday - jan1) / 7 + 1) as u32
}
