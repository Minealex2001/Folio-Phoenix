//! Natural-language parsing of a quick-captured task line (Spanish and English, and the words Catalan, Basque,
//! Galician and Portuguese have for the same, which [`canon`] turns into the Spanish ones):
//! date, time, priority, status and `#tags`. A pure module (the caller passes
//! today as a day count), so it is unit-tested with a fixed "today".
//!
//! It ports the old app's `TaskQuickCaptureParser` (`due:`/`vence:`/`para:` ISO dates, hoy/mañana/
//! pasado mañana, esta/próxima semana, times, `p1`/`!`/`!!`, `en progreso`, `#tags`) and
//! widens the date vocabulary (see [`parse`]).
//!
//! Every recognised piece is a [`Part`] with the byte range it occupies in the input, so the UI can show
//! it as a chip and, when the user removes the chip, put the words back into the title: pass the
//! chip's [`Part::key`] in `skip` and parse again.

use std::ops::Range;

use crate::TaskPriority;
use crate::queries::{civil_from_days, days_from_civil, iso_date};
use serde_json::{Map, Value, json};


/// 0 = Monday.
fn weekday(day: i64) -> usize {
    (day + 3).rem_euclid(7) as usize
}

/// What a recognised piece of the line means.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PartKind {
    /// Due day (days since 1970-01-01).
    Date(i64),
    /// Time of day, 24 h.
    Time(u32, u32),
    Priority(TaskPriority),
    /// `en progreso`, `wip`...
    InProgress,
    /// `#tag` (without the `#`, original case).
    Tag(String),
}

/// A recognised piece of the line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub kind: PartKind,
    /// Byte range in the input (always on char boundaries).
    pub range: Range<usize>,
    /// The words as typed.
    pub text: String,
}

impl Part {
    /// Identifies this piece across re-parses of a growing line (what a dismissed chip is remembered by).
    pub fn key(&self) -> String {
        let tag = match self.kind {
            PartKind::Date(_) => "date",
            PartKind::Time(..) => "time",
            PartKind::Priority(_) => "prio",
            PartKind::InProgress => "wip",
            PartKind::Tag(_) => "tag",
        };
        format!("{tag}:{}", fold(&self.text))
    }
}

/// The result of parsing a line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parsed {
    /// The line without the recognised words, whitespace collapsed (empty if nothing else was typed).
    pub title: String,
    /// Recognised pieces in order of appearance. Dismissed ones are not here (their words stay in the title).
    pub parts: Vec<Part>,
    /// Due day: the date part, or today when only a time was typed.
    pub due_day: Option<i64>,
    pub time: Option<(u32, u32)>,
    pub priority: Option<TaskPriority>,
    pub in_progress: bool,
    /// Tags without `#`, deduplicated case-insensitively.
    pub tags: Vec<String>,
}

impl Parsed {
    /// `YYYY-MM-DD`, or `YYYY-MM-DDTHH:MM` when a time was given (as the old app stores `dueDate`).
    pub fn due(&self) -> Option<String> {
        let d = iso_date(self.due_day?);
        Some(match self.time {
            Some((h, m)) => format!("{d}T{h:02}:{m:02}"),
            None => d,
        })
    }

    /// Whether anything was recognised.
    pub fn is_plain(&self) -> bool {
        self.parts.is_empty()
    }

    /// The JSON the old app keeps in a `task` block's text (`FolioTaskData.encode`: version 4, only
    /// the fields that are set; the column follows the status).
    pub fn task_json(&self, title: &str) -> String {
        let mut m = Map::new();
        m.insert("v".into(), json!(4));
        m.insert("title".into(), json!(title));
        m.insert("status".into(), json!(if self.in_progress { "in_progress" } else { "todo" }));
        if let Some(p) = self.priority {
            m.insert("priority".into(), json!(priority_name(p)));
        }
        if let Some(d) = self.due() {
            m.insert("dueDate".into(), json!(d));
        }
        if !self.tags.is_empty() {
            m.insert("tags".into(), Value::Array(self.tags.iter().map(|t| json!(t)).collect()));
        }
        Value::Object(m).to_string()
    }
}

/// The name the old app stores for a priority.
pub fn priority_name(p: TaskPriority) -> &'static str {
    match p {
        TaskPriority::Highest => "highest",
        TaskPriority::High => "high",
        TaskPriority::Medium => "medium",
        TaskPriority::Low => "low",
        TaskPriority::Lowest => "lowest",
    }
}

/// Lowercase without accents (and ñ as n), for matching.
pub fn fold(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' | 'ã' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            c => c,
        })
        .collect()
}

// ------------------------------------------------------------------ tokens

struct Tok {
    start: usize,
    end: usize,
    /// The token as typed.
    raw: String,
    /// Folded, trailing `, ; . :` removed.
    core: String,
}

fn tokenize(s: &str) -> Vec<Tok> {
    let mut out = Vec::new();
    let mut start = None;
    for (i, c) in s.char_indices().chain(std::iter::once((s.len(), ' '))) {
        match (c.is_whitespace(), start) {
            (false, None) => start = Some(i),
            (true, Some(st)) => {
                let raw = &s[st..i];
                out.push(Tok {
                    start: st,
                    end: i,
                    raw: raw.to_string(),
                    core: fold(raw.trim_end_matches([',', ';', '.', ':'])),
                });
                start = None;
            }
            _ => {}
        }
    }
    settle(&mut out);
    out
}

/// The Spanish word for one of Catalan, Basque, Galician or Portuguese that says the same (`raw`, in lowercase, tells
/// apart what is the same without accents). Only words that are nothing else in Spanish or English.
fn canon(core: &str, raw: &str) -> Option<&'static str> {
    // «d'abril», «d'aquí»
    let core = core.strip_prefix("d'").or_else(|| core.strip_prefix("d’")).unwrap_or(core);
    let basque = |s: &str| {
        Some(match s {
            "urtarrila" => "enero",
            "otsaila" => "febrero",
            "martxoa" => "marzo",
            "apirila" => "abril",
            "maiatza" => "mayo",
            "ekaina" => "junio",
            "uztaila" => "julio",
            "abuztua" => "agosto",
            "iraila" => "septiembre",
            "urria" => "octubre",
            "azaroa" => "noviembre",
            "abendua" => "diciembre",
            _ => return None,
        })
    };
    Some(match core {
        "avui" | "hoxe" | "hoje" | "gaur" => "hoy",
        "dema" | "amanha" | "bihar" => "manana",
        "mana" if raw.starts_with("mañá") => "manana",
        "ahir" | "onte" | "ontem" | "atzo" => "ayer",
        "as" if matches!(raw, "ás" | "às") => "las",
        "aquesta" => "esta",
        "aquest" => "este",
        "propera" => "proxima",
        "vinent" => "proximo",
        "setmana" => "semana",
        "setmanes" => "semanas",
        "dies" => "dias",
        "mesos" => "meses",
        "any" | "anys" => "anos",
        "em" => "en",
        "fim" => "fin",
        "asteburua" | "asteburuan" => "finde",
        "dilluns" | "luns" | "segunda-feira" | "astelehena" | "astelehenean" => "lunes",
        "dimarts" | "terça-feira" | "asteartea" | "asteartean" => "martes",
        "dimecres" | "mercores" | "quarta-feira" | "asteazkena" | "asteazkenean" => "miercoles",
        "dijous" | "xoves" | "quinta-feira" | "osteguna" | "ostegunean" => "jueves",
        "divendres" | "venres" | "sexta-feira" | "ostirala" | "ostiralean" => "viernes",
        "dissabte" | "larunbata" | "larunbatean" => "sabado",
        "diumenge" | "igandea" | "igandean" => "domingo",
        "gener" | "xaneiro" | "janeiro" => "enero",
        "febrer" | "febreiro" | "fevereiro" => "febrero",
        "març" | "março" => "marzo",
        "maig" | "maio" => "mayo",
        "juny" | "xuño" | "junho" => "junio",
        "xuno" if raw.starts_with("xuño") => "junio",
        "juliol" | "xullo" | "julho" => "julio",
        "agost" => "agosto",
        "abril" => "abril",
        "setembre" | "setembro" => "septiembre",
        "octubre" => "octubre",
        "outubro" => "octubre",
        "novembre" | "novembro" => "noviembre",
        "desembre" | "decembro" | "dezembro" => "diciembre",
        "quatre" | "catro" | "quatro" => "cuatro",
        "cinc" => "cinco",
        "duas" | "dues" | "dous" | "dois" => "dos",
        "sis" => "seis",
        "dez" => "diez",
        "urxente" | "premiazkoa" => "urgente",
        "mitjana" => "media",
        "baixa" => "baja",
        "progres" | "progresso" | "andamento" => "progreso",
        c => return basque(c).or_else(|| c.strip_suffix("ren").and_then(basque)),
    })
}

/// [`canon`] on every word, and what depends on the ones around it.
fn settle(t: &mut [Tok]) {
    let mut foreign = vec![false; t.len()];
    for (i, x) in t.iter_mut().enumerate() {
        let raw = x.raw.to_lowercase();
        let raw = raw.trim_end_matches([',', ';', '.', ':']);
        if let Some(c) = canon(&x.core, raw).filter(|c| *c != x.core) {
            x.core = c.to_string();
            foreign[i] = true;
        }
        // «10:30etan»
        if x.core.contains(':')
            && let Some(cut) = x.core.strip_suffix("etan").or_else(|| x.core.strip_suffix("ean")).map(str::to_string)
        {
            x.core = cut;
        }
    }
    for i in 0..t.len() {
        // «urtarrilaren 15ean»
        if i > 0 && foreign[i - 1] && month_of(&t[i - 1].core).is_some() {
            let day = ["ean", "an", "a"].iter().find_map(|s| t[i].core.strip_suffix(s)).filter(|d| day_num(d).is_some()).map(str::to_string);
            if let Some(d) = day {
                t[i].core = d;
            }
        }
        // «o luns», «na sexta-feira», «o 15 de xaneiro»: the article goes with the date, as «el».
        if matches!(t[i].core.as_str(), "o" | "no" | "na" | "ao" | "ata" | "ate") {
            let day = foreign.get(i + 1).copied().unwrap_or(false) && t.get(i + 1).is_some_and(|n| weekday_of(&n.core).is_some());
            let month = t.get(i + 1).is_some_and(|n| day_num(&n.core).is_some()) && foreign.get(i + 3).copied().unwrap_or(false) && t.get(i + 3).is_some_and(|n| month_of(&n.core).is_some());
            if day || month {
                t[i].core = "el".to_string();
            }
        }
    }
}

fn num(s: &str) -> Option<u32> {
    (!s.is_empty() && s.len() <= 4 && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse().ok()).flatten()
}

/// `15`, `15th`, `1st`: a day of the month.
fn day_num(s: &str) -> Option<u32> {
    let base = ["st", "nd", "rd", "th"].iter().find_map(|suf| s.strip_suffix(suf)).unwrap_or(s);
    num(base).filter(|&d| (1..=31).contains(&d) && base.len() <= 2)
}

fn has_ordinal(s: &str) -> bool {
    ["st", "nd", "rd", "th"].iter().any(|suf| s.len() > suf.len() && s.ends_with(suf))
}

fn month_of(s: &str) -> Option<u32> {
    Some(match s {
        "enero" | "ene" | "january" | "jan" => 1,
        "febrero" | "feb" | "february" => 2,
        "marzo" | "mar" | "march" => 3,
        "abril" | "abr" | "april" | "apr" => 4,
        "mayo" | "may" => 5,
        "junio" | "jun" | "june" => 6,
        "julio" | "jul" | "july" => 7,
        "agosto" | "ago" | "august" | "aug" => 8,
        "septiembre" | "setiembre" | "sep" | "sept" | "september" => 9,
        "octubre" | "oct" | "october" => 10,
        "noviembre" | "nov" | "november" => 11,
        "diciembre" | "dic" | "december" | "dec" => 12,
        _ => return None,
    })
}

fn weekday_of(s: &str) -> Option<usize> {
    Some(match s {
        "lunes" | "monday" => 0,
        "martes" | "tuesday" => 1,
        "miercoles" | "wednesday" => 2,
        "jueves" | "thursday" => 3,
        "viernes" | "friday" => 4,
        "sabado" | "saturday" => 5,
        "domingo" | "sunday" => 6,
        _ => return None,
    })
}

fn small_number(s: &str) -> Option<i64> {
    if let Some(n) = num(s) {
        return Some(n as i64);
    }
    Some(match s {
        "un" | "una" | "uno" | "one" | "a" | "an" => 1,
        "dos" | "two" => 2,
        "tres" | "three" => 3,
        "cuatro" | "four" => 4,
        "cinco" | "five" => 5,
        "seis" | "six" => 6,
        "siete" | "seven" => 7,
        "ocho" | "eight" => 8,
        "nueve" | "nine" => 9,
        "diez" | "ten" => 10,
        _ => return None,
    })
}

fn days_in_month(y: i64, m: u32) -> u32 {
    let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m as i64 + 1) };
    (days_from_civil(ny, nm, 1) - days_from_civil(y, m as i64, 1)) as u32
}

/// The day count of a valid civil date.
fn civil(y: i64, m: u32, d: u32) -> Option<i64> {
    ((1..=12).contains(&m) && d >= 1 && y >= 1 && d <= days_in_month(y, m)).then(|| days_from_civil(y, m as i64, d as i64))
}

/// The first `d`/`m` on or after `today` (this year or a following one).
fn next_occurrence(today: i64, m: u32, d: u32) -> Option<i64> {
    let y0 = civil_from_days(today).0;
    (y0..y0 + 9).filter_map(|y| civil(y, m, d)).find(|&day| day >= today)
}

fn add_months(day: i64, n: i64) -> i64 {
    let (y, m, d) = civil_from_days(day);
    let idx = y * 12 + (m as i64 - 1) + n;
    let (ny, nm) = (idx.div_euclid(12), idx.rem_euclid(12) as u32 + 1);
    civil(ny, nm, d.min(days_in_month(ny, nm))).unwrap_or(day)
}

fn year_tok(s: &str) -> Option<i64> {
    (s.len() == 4).then(|| num(s)).flatten().filter(|y| (1970..=2200).contains(y)).map(i64::from)
}

// ------------------------------------------------------------------ dates

const PREP: [&str; 7] = ["para", "el", "the", "on", "by", "hasta", "for"];

/// A date that starts exactly at `t[j]`: (tokens used, day).
fn date_core(t: &[Tok], j: usize, today: i64, had_el: bool) -> Option<(usize, i64)> {
    let c = |k: usize| t.get(j + k).map(|x| x.core.as_str());
    let a = c(0)?;
    let b = c(1);
    let wd_today = weekday(today);

    match (a, b) {
        ("pasado", Some("manana")) | ("day", Some("after")) if a == "pasado" || c(2) == Some("tomorrow") => {
            return Some((if a == "pasado" { 2 } else { 3 }, today + 2));
        }
        // The old app: next week = today + 14, this week = today + 7.
        ("proxima", Some("semana")) | ("next", Some("week")) => return Some((2, today + 14)),
        ("semana", Some("proximo")) => return Some((2, today + 14)),
        ("semana", Some("que")) if matches!(c(2), Some("viene" | "ve" | "vem" | "ven")) => return Some((3, today + 14)),
        ("la" | "a", Some("semana")) if c(2) == Some("que") && matches!(c(3), Some("viene" | "ve" | "vem" | "ven")) => return Some((4, today + 14)),
        // «demà passat», «depois de amanhã», «etzi»
        ("manana", Some("passat")) => return Some((2, today + 2)),
        ("depois" | "despois", Some("de")) if c(2) == Some("manana") => return Some((3, today + 2)),
        ("etzi", _) => return Some((1, today + 2)),
        ("cap", Some("de")) if c(2) == Some("semana") => return Some((3, weekend(today))),
        ("fi", Some("de")) if c(2) == Some("mes") => return Some((3, end_of_month(today))),
        ("esta", Some("semana")) | ("this", Some("week")) => return Some((2, today + 7)),
        _ => {}
    }
    match a {
        "manana" | "tomorrow" => {
            // "por la mañana" is the morning, not tomorrow.
            let prev = j.checked_sub(1).map(|p| t[p].core.as_str());
            if a == "manana" && matches!(prev, Some("la" | "esta" | "de" | "por" | "en" | "cada" | "toda" | "esa" | "pola" | "a" | "à" | "á")) {
                return None;
            }
            return Some((1, today + 1));
        }
        "hoy" | "today" => return Some((1, today)),
        "ayer" | "yesterday" => return Some((1, today - 1)),
        "finde" | "weekend" => return Some((1, weekend(today))),
        "eom" => return Some((1, end_of_month(today))),
        "fin" if b == Some("de") && c(2) == Some("semana") => return Some((3, weekend(today))),
        "fin" if b == Some("de") && c(2) == Some("mes") => return Some((3, end_of_month(today))),
        "end" if b == Some("of") && c(2) == Some("month") => return Some((3, end_of_month(today))),
        _ => {}
    }
    // this/next weekend
    if matches!(a, "este" | "this" | "proximo" | "next") {
        match (b, c(2), c(3)) {
            (Some("finde" | "weekend"), ..) => return Some((2, weekend(today))),
            (Some("fin"), Some("de"), Some("semana")) => return Some((4, weekend(today))),
            _ => {}
        }
    }
    // in N units
    let (lead, rest) = match (a, b) {
        ("en" | "in", _) => (1, 1),
        ("dentro", Some("de")) => (2, 2),
        // «d'aquí a 3 dies», «daqui a 3 dias»
        ("d'aqui" | "d’aqui" | "daqui", Some("a")) => (2, 2),
        _ => (0, 0),
    };
    if lead > 0 {
        let n = small_number(c(rest)?)?;
        let unit = c(rest + 1)?;
        let day = match unit {
            "dia" | "dias" | "day" | "days" => today + n,
            "semana" | "semanas" | "week" | "weeks" => today + 7 * n,
            "mes" | "meses" | "month" | "months" => add_months(today, n),
            "ano" | "anos" | "year" | "years" => add_months(today, 12 * n),
            _ => return None,
        };
        return (n <= 999).then_some((rest + 2, day));
    }
    // weekday, with an optional qualifier
    let (qual, w_at) = if matches!(a, "este" | "esta" | "this" | "proximo" | "proxima" | "next") { (Some(a), 1) } else { (None, 0) };
    if let Some(w) = c(w_at).and_then(weekday_of) {
        let delta = (w as i64 - wd_today as i64).rem_euclid(7);
        let delta = match qual {
            Some("este" | "esta" | "this") => delta,
            _ if delta == 0 => 7,
            _ => delta,
        };
        return Some((w_at + 1, today + delta));
    }
    if qual.is_some() {
        return None;
    }
    // "15 de enero [de 2027]", "15 jan 2027"
    if let Some(d) = day_num(a) {
        let mut k = 1;
        if matches!(c(k), Some("de" | "of")) {
            k += 1;
        }
        if let Some(m) = c(k).and_then(month_of) {
            k += 1;
            let mut year = None;
            let mut kk = k;
            if matches!(c(kk), Some("de")) {
                kk += 1;
            }
            if let Some(y) = c(kk).and_then(year_tok) {
                year = Some(y);
                k = kk + 1;
            }
            let day = match year {
                Some(y) => civil(y, m, d)?,
                None => next_occurrence(today, m, d)?,
            };
            return Some((k, day));
        }
    }
    // "enero 15", "jan 15th, 2027"
    if let Some(m) = month_of(a)
        && let Some(d) = c(1).and_then(day_num)
    {
        let mut k = 2;
        let mut year = None;
        if let Some(y) = c(2).and_then(year_tok) {
            year = Some(y);
            k = 3;
        }
        let day = match year {
            Some(y) => civil(y, m, d)?,
            None => next_occurrence(today, m, d)?,
        };
        return Some((k, day));
    }
    // numeric: 15/01, 15/01/2027, 15-01-2027, 15.01.2027, 2027-01-15
    if let Some(day) = numeric_date(a, today) {
        return Some((1, day));
    }
    // "el 15", "the 15th", "15th"
    if let Some(d) = day_num(a)
        && (had_el || has_ordinal(a))
    {
        let (y, m, _) = civil_from_days(today);
        let first = days_from_civil(y, m as i64, 1);
        let day = (0..=13).find_map(|n| {
            let (y2, m2, _) = civil_from_days(add_months(first, n));
            civil(y2, m2, d).filter(|&day| day >= today)
        })?;
        return Some((1, day));
    }
    None
}

fn numeric_date(s: &str, today: i64) -> Option<i64> {
    let sep = s.chars().find(|c| matches!(c, '/' | '-' | '.'))?;
    let parts: Vec<&str> = s.split(sep).collect();
    if parts.iter().any(|p| num(p).is_none()) {
        return None;
    }
    let n: Vec<u32> = parts.iter().map(|p| num(p).unwrap()).collect();
    match (n.len(), sep) {
        (3, _) if parts[0].len() == 4 && sep == '-' => civil(n[0] as i64, n[1], n[2]),
        (3, _) if parts[2].len() == 4 || (parts[2].len() == 2 && sep == '/') => {
            let y = if parts[2].len() == 2 { 2000 + n[2] as i64 } else { n[2] as i64 };
            civil(y, n[1], n[0])
        }
        (2, '/') if parts[0].len() <= 2 && parts[1].len() <= 2 => next_occurrence(today, n[1], n[0]),
        _ => None,
    }
}

/// Saturday of this week (today when it is Saturday or Sunday).
fn weekend(today: i64) -> i64 {
    match weekday(today) {
        5 | 6 => today,
        w => today + (5 - w as i64),
    }
}

fn end_of_month(today: i64) -> i64 {
    let (y, m, _) = civil_from_days(today);
    days_from_civil(y, m as i64, days_in_month(y, m) as i64)
}

/// Date at `t[i]`, with the leading "para el", "on"... words it eats: (tokens used, day).
fn date_at(t: &[Tok], i: usize, today: i64) -> Option<(usize, i64)> {
    let mut kmax = 0;
    while kmax < 2 && t.get(i + kmax).is_some_and(|x| PREP.contains(&x.core.as_str())) {
        kmax += 1;
    }
    (0..=kmax).rev().find_map(|k| {
        let had_el = t[i..i + k].iter().any(|x| x.core == "el" || x.core == "the");
        date_core(t, i + k, today, had_el).map(|(n, d)| (k + n, d))
    })
}

/// `due:2026-12-30` / `vence:...` / `para:...` (the old app's explicit form): (tokens used, day).
fn explicit_due(t: &[Tok], i: usize) -> Option<(usize, i64)> {
    let r = fold(&t[i].raw);
    let rest = ["due", "vence", "para"].iter().find_map(|k| r.strip_prefix(k).and_then(|x| x.strip_prefix(':')))?;
    if rest.is_empty() {
        let next = t.get(i + 1)?;
        return iso(&next.core).map(|d| (2, d));
    }
    iso(rest.trim_end_matches([',', ';', '.'])).map(|d| (1, d))
}

fn iso(s: &str) -> Option<i64> {
    let p: Vec<&str> = s.split('-').collect();
    (p.len() == 3 && p[0].len() == 4 && p[1].len() == 2 && p[2].len() == 2).then_some(())?;
    civil(num(p[0])? as i64, num(p[1])?, num(p[2])?)
}

// ------------------------------------------------------------------ times

/// A time that starts at `t[j]`: (tokens used, h, m). `loose` allows `14h` without a prefix.
fn time_core(t: &[Tok], j: usize, loose: bool) -> Option<(usize, u32, u32)> {
    let tok = t.get(j)?.core.strip_prefix('@').unwrap_or(&t.get(j)?.core).to_string();
    let next = t.get(j + 1).map(|x| x.core.as_str());
    let twelve = |h: u32, m: u32, pm: bool| -> Option<(u32, u32)> {
        ((1..=12).contains(&h) && m < 60).then(|| (if pm { h % 12 + 12 } else { h % 12 }, m))
    };
    let hm = |s: &str| -> Option<(u32, u32)> {
        match s.split_once(':') {
            Some((h, m)) if m.len() == 2 => Some((num(h).filter(|_| h.len() <= 2)?, num(m)?)),
            Some(_) => None,
            None => Some((num(s).filter(|_| s.len() <= 2)?, 0)),
        }
    };
    // 5pm, 5:30pm
    for (suf, pm) in [("pm", true), ("am", false)] {
        if let Some(body) = tok.strip_suffix(suf).filter(|b| !b.is_empty()) {
            let (h, m) = hm(body)?;
            return twelve(h, m, pm).map(|(h, m)| (1, h, m));
        }
    }
    // 5 pm, 5:30 pm
    if let Some(ap) = next.filter(|n| matches!(*n, "am" | "pm"))
        && let Some((h, m)) = hm(&tok)
    {
        return twelve(h, m, ap == "pm").map(|(h, m)| (2, h, m));
    }
    // 14:00
    if tok.contains(':')
        && let Some((h, m)) = hm(&tok)
        && h < 24
        && m < 60
    {
        return Some((1, h, m));
    }
    // 14h, 14h30, 14hs
    if loose && let Some((h, rest)) = tok.split_once('h').filter(|(h, _)| !h.is_empty() && h.len() <= 2 && num(h).is_some()) {
        let m = match rest {
            "" | "s" | "rs" => 0,
            r if r.len() == 2 => num(r)?,
            _ => return None,
        };
        let h = num(h)?;
        return (h < 24 && m < 60).then_some((1, h, m));
    }
    None
}

/// Time at `t[i]` with its "a las"/"at"/"@" lead: (tokens used, h, m).
fn time_at(t: &[Tok], i: usize, date_found: bool) -> Option<(usize, u32, u32)> {
    let c = |k: usize| t.get(i + k).map(|x| x.core.as_str());
    let lead = match (c(0), c(1)) {
        (Some("a"), Some("las" | "la" | "les")) => 2,
        (Some("las" | "at"), _) => 1,
        (Some("@"), _) => 1,
        _ => 0,
    };
    if lead > 0
        && let Some((n, h, m)) = time_core(t, i + lead, true)
    {
        return Some((lead + n, h, m));
    }
    // «mañana a las 10»: the hour alone, when the line says a day too.
    if lead > 0
        && date_found
        && c(0) != Some("@")
        && let Some(h) = c(lead).filter(|s| s.len() <= 2).and_then(num)
        && h < 24
    {
        return Some((lead + 1, h, 0));
    }
    let (n, h, m) = time_core(t, i, true)?;
    // Without a date or a lead word, `2h` is a duration: only `13h` and later are clearly a clock hour.
    if !date_found && t[i].core.contains('h') && !t[i].core.contains(':') && h < 13 {
        return None;
    }
    Some((n, h, m))
}

// ------------------------------------------------------------------ priority and the rest

fn word_priority(c: &str) -> Option<TaskPriority> {
    Some(match c {
        "p1" | "urgente" | "urgent" | "alta" | "high" => TaskPriority::High,
        "p2" | "media" | "medium" | "normal" => TaskPriority::Medium,
        "p3" | "baja" | "low" => TaskPriority::Low,
        _ => return None,
    })
}

fn priority_rank(p: TaskPriority) -> u8 {
    match p {
        TaskPriority::Highest => 0,
        TaskPriority::High => 1,
        TaskPriority::Medium => 2,
        TaskPriority::Low => 3,
        TaskPriority::Lowest => 4,
    }
}

fn tag_of(raw: &str) -> Option<&str> {
    let body = raw.strip_prefix('#')?.trim_end_matches([',', ';', '.', ':']);
    (!body.is_empty() && body.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-')).then_some(body)
}

/// Parse a quick-capture line. `today` is a day count since 1970-01-01.
///
/// Grammar (Spanish and English, accents optional):
/// - dates: `hoy`, `mañana`, `pasado mañana`, `ayer`, `esta semana` (+7 d) / `próxima semana` (+14 d) as the old
///   app, weekdays (`lunes`, `el lunes`, `este viernes`, `próximo martes`; a bare weekday is the next one, `este`
///   keeps today), `en 3 días / 2 semanas / un mes / 1 año`, `dentro de 3 días`, `el 15`, `15 de enero [de 2027]`,
///   `enero 15`, `15/01`, `15/01/2027`, `15-01-2027`, `2027-01-15`, `fin de semana` / `finde`, `fin de mes`,
///   `due:2027-01-15` (also `vence:`, `para:`); English `today`, `tomorrow`, `yesterday`, `day after tomorrow`,
///   `next week`, `on monday`, `next friday`, `in 3 days`, `january 15th`, `15 jan`, `the 15th`, `weekend`, `end of month`.
///   A leading `para`, `el`, `on`, `by`, `hasta`, `for` is part of the date. Only the first date counts.
/// - times: `a las 14:00`, `14:00`, `5pm`, `5:30 pm`, `at 5pm`, `@5pm`, `14h`, `14h30` (a time alone means today).
/// - priority: `!!` highest; `!`, `p1`, `urgente`, `urgent`, `alta`, `high` high; `p2`, `media`, `medium`, `normal`
///   medium; `p3`, `baja`, `low` low. The strongest one wins; a `!` stuck to a word counts too.
/// - status: `en progreso`, `in progress`, `doing`, `wip`.
/// - tags: `#tag`.
///
/// `skip` holds [`Part::key`]s the user dismissed: those words stay in the title and fill their slot (no other
/// date/time/priority takes its place).
pub fn parse(input: &str, today: i64, skip: &[String]) -> Parsed {
    let t = tokenize(input);
    let n = t.len();
    let mut used = vec![false; n];
    let mut parts: Vec<Part> = Vec::new();
    let mut due_day = None;
    let mut time = None;
    let mut priority = None;
    let mut in_progress = false;
    let mut tags: Vec<String> = Vec::new();

    let add = |parts: &mut Vec<Part>, used: &mut [bool], from: usize, len: usize, kind: PartKind| -> bool {
        let range = t[from].start..t[from + len - 1].end;
        let text = input[range.clone()].to_string();
        used[from..from + len].iter_mut().for_each(|u| *u = true);
        let part = Part { kind, range, text };
        if skip.contains(&part.key()) {
            return false;
        }
        parts.push(part);
        true
    };

    // Dates: an explicit `due:` wins over words, otherwise the first date found.
    let found = (0..n).find_map(|i| explicit_due(&t, i).map(|(len, d)| (i, len, d))).or_else(|| {
        let mut i = 0;
        while i < n {
            if let Some((len, d)) = date_at(&t, i, today) {
                return Some((i, len, d));
            }
            i += 1;
        }
        None
    });
    let date_found = found.is_some();
    if let Some((i, len, d)) = found
        && add(&mut parts, &mut used, i, len, PartKind::Date(d))
    {
        due_day = Some(d);
    }

    // Time.
    let mut i = 0;
    while i < n {
        if !used[i]
            && let Some((len, h, m)) = time_at(&t, i, date_found)
            && !used[i..i + len].iter().any(|u| *u)
        {
            if add(&mut parts, &mut used, i, len, PartKind::Time(h, m)) {
                time = Some((h, m));
            }
            break;
        }
        i += 1;
    }

    // Priority: the strongest class wins, first occurrence of it.
    let bangs_ok = !t.iter().any(|x| x.raw.starts_with('¡'));
    let mut best: Option<(u8, usize, usize, usize, TaskPriority)> = None; // rank, token, byte start, byte end, priority
    for (i, x) in t.iter().enumerate() {
        if used[i] {
            continue;
        }
        let cand = if x.raw.bytes().all(|b| b == b'!') {
            Some((if x.raw.len() >= 2 { TaskPriority::Highest } else { TaskPriority::High }, x.start, x.end))
        } else if let Some(p) = word_priority(&x.core) {
            Some((p, x.start, x.end))
        } else if bangs_ok && x.raw.ends_with('!') && x.raw.len() > 1 {
            let bangs = x.raw.len() - x.raw.trim_end_matches('!').len();
            Some((if bangs >= 2 { TaskPriority::Highest } else { TaskPriority::High }, x.end - bangs, x.end))
        } else {
            None
        };
        if let Some((p, s, e)) = cand
            && best.is_none_or(|b| priority_rank(p) < b.0)
        {
            best = Some((priority_rank(p), i, s, e, p));
        }
    }
    if let Some((_, i, s, e, p)) = best {
        let range = s..e;
        let part = Part { kind: PartKind::Priority(p), text: input[range.clone()].to_string(), range };
        used[i] = true;
        if !skip.contains(&part.key()) {
            priority = Some(p);
            parts.push(part);
        }
    }

    // Status.
    for i in 0..n {
        if used[i] {
            continue;
        }
        let len = match (t[i].core.as_str(), t.get(i + 1).map(|x| x.core.as_str())) {
            ("en", Some("progreso")) | ("in", Some("progress")) => 2,
            ("doing" | "wip", _) => 1,
            _ => continue,
        };
        if add(&mut parts, &mut used, i, len, PartKind::InProgress) {
            in_progress = true;
        }
        break;
    }

    // Tags.
    for i in 0..n {
        if used[i] {
            continue;
        }
        if let Some(tag) = tag_of(&t[i].raw) {
            let tag = tag.to_string();
            if add(&mut parts, &mut used, i, 1, PartKind::Tag(tag.clone())) && !tags.iter().any(|x| x.to_lowercase() == tag.to_lowercase()) {
                tags.push(tag);
            }
        }
    }

    parts.sort_by_key(|p| p.range.start);
    if time.is_some() && due_day.is_none() {
        due_day = Some(today);
    }
    let title = clean(input, &parts);
    Parsed { title, parts, due_day, time, priority, in_progress, tags }
}

/// `input` with the parts' ranges removed and whitespace collapsed.
fn clean(input: &str, parts: &[Part]) -> String {
    let mut out = String::with_capacity(input.len());
    let mut at = 0;
    for p in parts {
        out.push_str(&input[at..p.range.start]);
        out.push(' ');
        at = p.range.end;
    }
    out.push_str(&input[at..]);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Thursday 2026-12-10.
    fn today() -> i64 {
        days_from_civil(2026, 12, 10)
    }

    fn d(y: i64, m: i64, dd: i64) -> Option<i64> {
        Some(days_from_civil(y, m, dd))
    }

    fn p(s: &str) -> Parsed {
        parse(s, today(), &[])
    }

    #[test]
    fn today_is_a_thursday() {
        assert_eq!(weekday(today()), 3);
    }

    #[test]
    fn plain_text_is_untouched() {
        let r = p("Comprar pan y leche");
        assert_eq!(r.title, "Comprar pan y leche");
        assert!(r.is_plain());
        assert_eq!((r.due_day, r.priority, r.time), (None, None, None));
        assert_eq!(p("").title, "");
        assert_eq!(p("   ").title, "");
    }

    #[test]
    fn relative_days_spanish_and_english() {
        for (s, off) in [
            ("hoy", 0),
            ("today", 0),
            ("mañana", 1),
            ("manana", 1),
            ("MAÑANA", 1),
            ("tomorrow", 1),
            ("pasado mañana", 2),
            ("pasado manana", 2),
            ("day after tomorrow", 2),
            ("ayer", -1),
            ("yesterday", -1),
        ] {
            let r = p(&format!("Llamar a Ana {s}"));
            assert_eq!(r.due_day, Some(today() + off), "{s}");
            assert_eq!(r.title, "Llamar a Ana", "{s}");
            assert_eq!(r.parts.len(), 1, "{s}");
        }
    }

    #[test]
    fn the_other_languages_say_the_same() {
        let t = today();
        for (s, day) in [
            // Catalan
            ("Trucar avui", t), ("Trucar demà", t + 1), ("Trucar demà passat", t + 2), ("Trucar ahir", t - 1), ("Trucar dilluns", t + 4), ("Trucar el dilluns", t + 4), ("Trucar d'aquí a 3 dies", t + 3),
            ("Trucar en 2 setmanes", t + 14), ("Trucar la setmana que ve", t + 14), ("Trucar aquesta setmana", t + 7), ("Trucar el 15 de gener", days_from_civil(2027, 1, 15)), ("Trucar 3 d'abril", days_from_civil(2027, 4, 3)),
            ("Trucar cap de setmana", t + 2), ("Trucar 20 de març", days_from_civil(2027, 3, 20)),
            // Galician
            ("Chamar hoxe", t), ("Chamar mañá", t + 1), ("Chamar pasado mañá", t + 2), ("Chamar onte", t - 1), ("Chamar o luns", t + 4), ("Chamar o 15 de xaneiro", days_from_civil(2027, 1, 15)), ("Chamar 2 de xuño", days_from_civil(2027, 6, 2)),
            ("Chamar en 3 días", t + 3), ("Chamar a semana que vén", t + 14),
            // Portuguese
            ("Ligar hoje", t), ("Ligar amanhã", t + 1), ("Ligar depois de amanhã", t + 2), ("Ligar ontem", t - 1), ("Ligar na terça-feira", t + 5), ("Ligar em 3 dias", t + 3), ("Ligar próxima semana", t + 14),
            ("Ligar 15 de janeiro", days_from_civil(2027, 1, 15)), ("Ligar 20 de março", days_from_civil(2027, 3, 20)), ("Ligar fim de semana", t + 2),
            // Basque
            ("Deitu gaur", t), ("Deitu bihar", t + 1), ("Deitu etzi", t + 2), ("Deitu atzo", t - 1), ("Deitu astelehenean", t + 4), ("Deitu urtarrilaren 15ean", days_from_civil(2027, 1, 15)), ("Deitu asteburuan", t + 2),
        ] {
            let r = p(s);
            assert_eq!(r.due_day, Some(day), "{s}");
            assert_eq!(r.title, s.split(' ').next().unwrap(), "{s}");
        }
        assert_eq!(p("Trucar demà a les 10").time, Some((10, 0)));
        assert_eq!(p("Chamar mañá ás 10:30").time, Some((10, 30)));
        assert_eq!(p("Deitu bihar 10:30etan").time, Some((10, 30)));
        assert_eq!(p("Correr pola mañá").due_day, None);
        // Words that only look like one.
        for s in ["As 10 páginas do relatório", "Leer o escribir", "Any idea", "Ver a segunda parte", "Llamar a Marc", "Sexta entrega"] {
            assert!(p(s).is_plain(), "{s}: {:?}", p(s));
        }
    }

    #[test]
    fn date_words_in_the_middle_and_start() {
        let r = p("mañana llamar a Ana");
        assert_eq!((r.title.as_str(), r.due_day), ("llamar a Ana", Some(today() + 1)));
        let r = p("Enviar informe hoy, urgente");
        assert_eq!(r.title, "Enviar informe");
        assert_eq!(r.due_day, Some(today()));
        assert_eq!(r.priority, Some(TaskPriority::High));
    }

    #[test]
    fn manana_as_morning_is_not_tomorrow() {
        let r = p("Correr por la mañana");
        assert_eq!(r.due_day, None);
        assert_eq!(r.title, "Correr por la mañana");
        let r = p("Correr mañana por la mañana");
        assert_eq!(r.due_day, Some(today() + 1));
        assert_eq!(r.title, "Correr por la mañana");
    }

    #[test]
    fn old_app_week_rules() {
        assert_eq!(p("Revisar esta semana").due_day, Some(today() + 7));
        assert_eq!(p("Revisar próxima semana").due_day, Some(today() + 14));
        assert_eq!(p("Revisar proxima semana").due_day, Some(today() + 14));
        assert_eq!(p("Review next week").due_day, Some(today() + 14));
        assert_eq!(p("Review this week").due_day, Some(today() + 7));
        assert_eq!(p("Revisar esta semana").title, "Revisar");
    }

    #[test]
    fn weekdays() {
        // Thursday: bare weekday = the next one, strictly after today.
        assert_eq!(p("x lunes").due_day, d(2026, 12, 14));
        assert_eq!(p("x el lunes").due_day, d(2026, 12, 14));
        assert_eq!(p("x el lunes").title, "x");
        assert_eq!(p("x viernes").due_day, d(2026, 12, 11));
        assert_eq!(p("x el jueves").due_day, d(2026, 12, 17));
        assert_eq!(p("x este jueves").due_day, d(2026, 12, 10));
        assert_eq!(p("x este viernes").due_day, d(2026, 12, 11));
        assert_eq!(p("x este lunes").due_day, d(2026, 12, 14));
        assert_eq!(p("x próximo martes").due_day, d(2026, 12, 15));
        assert_eq!(p("x proximo martes").title, "x");
        assert_eq!(p("x el próximo jueves").due_day, d(2026, 12, 17));
        assert_eq!(p("x miércoles").due_day, d(2026, 12, 16));
        assert_eq!(p("x sábado").due_day, d(2026, 12, 12));
        assert_eq!(p("x domingo").due_day, d(2026, 12, 13));
        assert_eq!(p("x para el viernes").due_day, d(2026, 12, 11));
        assert_eq!(p("x para el viernes").title, "x");
        assert_eq!(p("call on monday").due_day, d(2026, 12, 14));
        assert_eq!(p("call on monday").title, "call");
        assert_eq!(p("call next friday").due_day, d(2026, 12, 11));
        assert_eq!(p("call this thursday").due_day, d(2026, 12, 10));
        assert_eq!(p("call Friday").due_day, d(2026, 12, 11));
    }

    #[test]
    fn in_n_units() {
        assert_eq!(p("x en 3 días").due_day, Some(today() + 3));
        assert_eq!(p("x en 3 dias").title, "x");
        assert_eq!(p("x en 2 semanas").due_day, Some(today() + 14));
        assert_eq!(p("x en una semana").due_day, Some(today() + 7));
        assert_eq!(p("x en dos semanas").due_day, Some(today() + 14));
        assert_eq!(p("x dentro de 5 días").due_day, Some(today() + 5));
        assert_eq!(p("x dentro de 5 días").title, "x");
        assert_eq!(p("x en 1 mes").due_day, d(2027, 1, 10));
        assert_eq!(p("x en 2 meses").due_day, d(2027, 2, 10));
        assert_eq!(p("x en 1 año").due_day, d(2027, 12, 10));
        assert_eq!(p("x in 3 days").due_day, Some(today() + 3));
        assert_eq!(p("x in two weeks").due_day, Some(today() + 14));
        assert_eq!(p("x in a month").due_day, d(2027, 1, 10));
        // not a quantity of time: stays text
        assert_eq!(p("x en 3 casas").due_day, None);
        assert_eq!(p("x en casa").title, "x en casa");
    }

    #[test]
    fn month_end_clamps() {
        let jan31 = days_from_civil(2027, 1, 31);
        assert_eq!(parse("x en 1 mes", jan31, &[]).due_day, d(2027, 2, 28));
    }

    #[test]
    fn day_of_month() {
        // today is the 10th: "el 15" is this month, "el 5" next month
        assert_eq!(p("Pagar el 15").due_day, d(2026, 12, 15));
        assert_eq!(p("Pagar el 15").title, "Pagar");
        assert_eq!(p("Pagar el 10").due_day, d(2026, 12, 10));
        assert_eq!(p("Pagar el 5").due_day, d(2027, 1, 5));
        assert_eq!(p("Pagar el 31").due_day, d(2026, 12, 31));
        // a month without that day is skipped: from Jan 31's perspective, "el 30" is in March? no: Feb has 28 days
        assert_eq!(parse("x el 30", days_from_civil(2027, 1, 31), &[]).due_day, d(2027, 3, 30));
        assert_eq!(p("pay the 15th").due_day, d(2026, 12, 15));
        assert_eq!(p("pay 15th").due_day, d(2026, 12, 15));
        // a bare number is not a date
        assert_eq!(p("Leer capítulo 15").due_day, None);
        assert_eq!(p("Comprar 3 manzanas").due_day, None);
    }

    #[test]
    fn day_and_month_names() {
        assert_eq!(p("Cumple 15 de enero").due_day, d(2027, 1, 15));
        assert_eq!(p("Cumple 15 de enero").title, "Cumple");
        assert_eq!(p("Cumple el 15 de enero").title, "Cumple");
        assert_eq!(p("x 15 de diciembre").due_day, d(2026, 12, 15));
        // today itself counts, yesterday's date goes to next year
        assert_eq!(p("x 10 de diciembre").due_day, d(2026, 12, 10));
        assert_eq!(p("x 9 de diciembre").due_day, d(2027, 12, 9));
        assert_eq!(p("x 15 de enero de 2028").due_day, d(2028, 1, 15));
        assert_eq!(p("x 15 enero 2028").due_day, d(2028, 1, 15));
        assert_eq!(p("x 1 de marzo").due_day, d(2027, 3, 1));
        assert_eq!(p("x 3 sept").due_day, d(2027, 9, 3));
        assert_eq!(p("x 15 de septiembre").title, "x");
        // 29 Feb only exists in leap years: 2028
        assert_eq!(p("x 29 de febrero").due_day, d(2028, 2, 29));
        assert_eq!(p("x 31 de abril").due_day, None);
        assert_eq!(p("x 15 de enero").parts[0].text, "15 de enero");
    }

    #[test]
    fn english_month_dates() {
        assert_eq!(p("x january 15").due_day, d(2027, 1, 15));
        assert_eq!(p("x Jan 15th").due_day, d(2027, 1, 15));
        assert_eq!(p("x Jan 15th").title, "x");
        assert_eq!(p("x 15 jan").due_day, d(2027, 1, 15));
        assert_eq!(p("x 15th of january").due_day, d(2027, 1, 15));
        assert_eq!(p("x march 3, 2028").due_day, d(2028, 3, 3));
        assert_eq!(p("x march 3, 2028").title, "x");
        assert_eq!(p("x dec 25").due_day, d(2026, 12, 25));
        // a month name alone is just a word
        assert_eq!(p("Cumple de mayo").due_day, None);
    }

    #[test]
    fn numeric_dates() {
        assert_eq!(p("x 15/01").due_day, d(2027, 1, 15));
        assert_eq!(p("x 15/01").title, "x");
        assert_eq!(p("x 15/12").due_day, d(2026, 12, 15));
        assert_eq!(p("x 15/01/2027").due_day, d(2027, 1, 15));
        assert_eq!(p("x 15/01/27").due_day, d(2027, 1, 15));
        assert_eq!(p("x 15-01-2027").due_day, d(2027, 1, 15));
        assert_eq!(p("x 15.01.2027").due_day, d(2027, 1, 15));
        assert_eq!(p("x 2027-01-15").due_day, d(2027, 1, 15));
        assert_eq!(p("x 31/02").due_day, None);
        assert_eq!(p("x 32/01/2027").due_day, None);
        assert_eq!(p("x 15/13").due_day, None);
        assert_eq!(p("x versión 1.2.3").due_day, None);
        assert_eq!(p("x 1.5").due_day, None);
    }

    #[test]
    fn weekend_and_month_end() {
        assert_eq!(p("x fin de semana").due_day, d(2026, 12, 12));
        assert_eq!(p("x fin de semana").title, "x");
        assert_eq!(p("x finde").due_day, d(2026, 12, 12));
        assert_eq!(p("x este finde").due_day, d(2026, 12, 12));
        assert_eq!(p("x este fin de semana").title, "x");
        assert_eq!(p("x weekend").due_day, d(2026, 12, 12));
        assert_eq!(p("x this weekend").title, "x");
        // on a Sunday the weekend is today
        assert_eq!(parse("x finde", days_from_civil(2026, 12, 13), &[]).due_day, d(2026, 12, 13));
        assert_eq!(p("x fin de mes").due_day, d(2026, 12, 31));
        assert_eq!(p("x fin de mes").title, "x");
        assert_eq!(p("x end of month").due_day, d(2026, 12, 31));
        assert_eq!(parse("x fin de mes", days_from_civil(2027, 2, 3), &[]).due_day, d(2027, 2, 28));
        assert_eq!(parse("x fin de mes", days_from_civil(2028, 2, 3), &[]).due_day, d(2028, 2, 29));
    }

    #[test]
    fn explicit_due_wins() {
        let r = p("Pagar due:2027-03-04 mañana");
        assert_eq!(r.due_day, d(2027, 3, 4));
        assert_eq!(r.title, "Pagar mañana");
        assert_eq!(p("x vence: 2027-03-04").due_day, d(2027, 3, 4));
        assert_eq!(p("x vence: 2027-03-04").title, "x");
        assert_eq!(p("x para:2027-03-04").title, "x");
        assert_eq!(p("x due:nope").due_day, None);
    }

    #[test]
    fn only_the_first_date_counts() {
        let r = p("x hoy y mañana");
        assert_eq!(r.due_day, Some(today()));
        assert_eq!(r.title, "x y mañana");
        assert_eq!(r.parts.len(), 1);
    }

    #[test]
    fn times() {
        let t = |s: &str| p(s).time;
        assert_eq!(t("Reunión mañana a las 14:00"), Some((14, 0)));
        assert_eq!(p("Reunión mañana a las 14:00").title, "Reunión");
        assert_eq!(p("Reunión mañana a las 14:00").due().as_deref(), Some("2026-12-11T14:00"));
        assert_eq!(t("x mañana 9:30"), Some((9, 30)));
        assert_eq!(t("x mañana 14h"), Some((14, 0)));
        assert_eq!(t("x mañana 14h30"), Some((14, 30)));
        assert_eq!(t("x mañana a las 14h"), Some((14, 0)));
        assert_eq!(t("x mañana 5pm"), Some((17, 0)));
        assert_eq!(t("x mañana 5 pm"), Some((17, 0)));
        assert_eq!(t("x mañana 5:30pm"), Some((17, 30)));
        assert_eq!(t("x mañana at 5pm"), Some((17, 0)));
        assert_eq!(t("x mañana @5pm"), Some((17, 0)));
        assert_eq!(t("x mañana 12am"), Some((0, 0)));
        assert_eq!(t("x mañana 12pm"), Some((12, 0)));
        assert_eq!(t("x mañana 9am"), Some((9, 0)));
        assert_eq!(t("x mañana a las 5 pm"), Some((17, 0)));
        assert_eq!(p("x mañana a las 5 pm").title, "x");
        assert_eq!(t("x mañana 13pm"), None);
        assert_eq!(t("x mañana 25:00"), None);
        assert_eq!(t("x mañana 9:75"), None);
        assert_eq!(t("x mañana a las 14"), Some((14, 0)));
        assert_eq!(p("Llamar mañana a las 10").title, "Llamar");
        assert_eq!(t("dar a las 3 niñas un libro"), None, "with no day it may be anything");
    }

    #[test]
    fn a_time_alone_means_today() {
        let r = p("Llamar a las 18:30");
        assert_eq!(r.due().as_deref(), Some("2026-12-10T18:30"));
        assert_eq!(r.title, "Llamar");
        // but a duration is not a time
        assert_eq!(p("Estudiar 2h").time, None);
        assert_eq!(p("Estudiar 2h").title, "Estudiar 2h");
        // 24h-looking hours alone are a clock time
        assert_eq!(p("Cena 21h").time, Some((21, 0)));
    }

    #[test]
    fn date_and_time_keep_their_own_ranges() {
        let s = "Reunión mañana a las 14:00 #trabajo";
        let r = p(s);
        let texts: Vec<&str> = r.parts.iter().map(|x| x.text.as_str()).collect();
        assert_eq!(texts, ["mañana", "a las 14:00", "#trabajo"]);
        for part in &r.parts {
            assert_eq!(&s[part.range.clone()], part.text);
        }
    }

    #[test]
    fn priorities() {
        let pr = |s: &str| p(s).priority;
        assert_eq!(pr("x !!"), Some(TaskPriority::Highest));
        assert_eq!(pr("x !"), Some(TaskPriority::High));
        assert_eq!(pr("x p1"), Some(TaskPriority::High));
        assert_eq!(pr("x URGENTE"), Some(TaskPriority::High));
        assert_eq!(pr("x urgent"), Some(TaskPriority::High));
        assert_eq!(pr("x alta"), Some(TaskPriority::High));
        assert_eq!(pr("x high"), Some(TaskPriority::High));
        assert_eq!(pr("x p2"), Some(TaskPriority::Medium));
        assert_eq!(pr("x media"), Some(TaskPriority::Medium));
        assert_eq!(pr("x normal"), Some(TaskPriority::Medium));
        assert_eq!(pr("x p3"), Some(TaskPriority::Low));
        assert_eq!(pr("x baja"), Some(TaskPriority::Low));
        assert_eq!(pr("x low"), Some(TaskPriority::Low));
        assert_eq!(pr("x"), None);
        assert_eq!(p("Pagar luz p1").title, "Pagar luz");
        assert_eq!(p("Pagar luz !!").title, "Pagar luz");
        // strongest wins
        assert_eq!(pr("x p3 p1"), Some(TaskPriority::High));
        assert_eq!(pr("x p3 !!"), Some(TaskPriority::Highest));
        // a bang stuck to a word
        let r = p("Llamar ya!!");
        assert_eq!(r.priority, Some(TaskPriority::Highest));
        assert_eq!(r.title, "Llamar ya");
        // Spanish exclamations are not priorities
        assert_eq!(pr("¡Felicitar a Ana!"), None);
        assert_eq!(p("¡Felicitar a Ana!").title, "¡Felicitar a Ana!");
        // words that merely contain a marker
        assert_eq!(pr("x highway p10 alto"), None);
    }

    #[test]
    fn status_words() {
        let r = p("Escribir informe en progreso");
        assert!(r.in_progress);
        assert_eq!(r.title, "Escribir informe");
        assert!(p("Write report in progress").in_progress);
        assert!(p("Write report wip").in_progress);
        assert!(p("doing the dishes").in_progress);
        assert_eq!(p("doing the dishes").title, "the dishes");
        assert!(!p("Escribir progreso").in_progress);
    }

    #[test]
    fn tags() {
        let r = p("Comprar pan #casa #Compras mañana");
        assert_eq!(r.tags, ["casa", "Compras"]);
        assert_eq!(r.title, "Comprar pan");
        assert_eq!(p("x #a #A #b").tags, ["a", "b"]);
        assert_eq!(p("x #a #A #b").parts.len(), 3);
        assert_eq!(p("x # y").tags.len(), 0);
        assert_eq!(p("x # y").title, "x # y");
        assert_eq!(p("Equipo #c-sharp, ok").tags, ["c-sharp"]);
        assert_eq!(p("x a#b").tags.len(), 0);
        assert_eq!(p("x #niño").tags, ["niño"]);
    }

    #[test]
    fn english_friday_at_time_and_tomorrow() {
        let r = p("Send report Friday at 17:00");
        assert_eq!(r.title, "Send report");
        assert_eq!(r.due().as_deref(), Some("2026-12-11T17:00"));
        assert_eq!(p("Call Ana tomorrow").due_day, p("Llamar a Ana mañana").due_day);
    }

    #[test]
    fn everything_at_once() {
        let r = p("Entregar informe el viernes a las 17:00 p1 #trabajo en progreso");
        assert_eq!(r.title, "Entregar informe");
        assert_eq!(r.due().as_deref(), Some("2026-12-11T17:00"));
        assert_eq!(r.priority, Some(TaskPriority::High));
        assert_eq!(r.tags, ["trabajo"]);
        assert!(r.in_progress);
        assert_eq!(r.parts.len(), 5);
        let v: Value = serde_json::from_str(&r.task_json(&r.title)).unwrap();
        assert_eq!(v["v"], 4);
        assert_eq!(v["title"], "Entregar informe");
        assert_eq!(v["status"], "in_progress");
        assert_eq!(v["priority"], "high");
        assert_eq!(v["dueDate"], "2026-12-11T17:00");
        assert_eq!(v["tags"][0], "trabajo");
        assert!(v.get("columnId").is_none());
    }

    #[test]
    fn json_only_has_what_is_set() {
        let r = p("Comprar pan");
        let v: Value = serde_json::from_str(&r.task_json(&r.title)).unwrap();
        assert_eq!(v, json!({"v": 4, "title": "Comprar pan", "status": "todo"}));
        let r = p("Comprar pan mañana");
        let v: Value = serde_json::from_str(&r.task_json(&r.title)).unwrap();
        assert_eq!(v["dueDate"], "2026-12-11");
        assert!(v.get("tags").is_none() && v.get("priority").is_none());
    }

    #[test]
    fn json_is_read_back_by_the_store() {
        // The store's reader (`task_from_row`) must understand what we write.
        let r = p("Llamar a Ana mañana 9:00 !! #familia");
        let raw = r.task_json(&r.title);
        let v: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(v["priority"], "highest");
        assert_eq!(crate::queries::normalize_due(v["dueDate"].as_str().unwrap()).as_deref(), Some("2026-12-11"));
        assert_eq!(TaskPriority::parse(v["priority"].as_str().unwrap()), Some(TaskPriority::Highest));
    }

    #[test]
    fn dismissed_parts_stay_in_the_title() {
        let key = p("Llamar mañana").parts[0].key();
        let r = parse("Llamar mañana", today(), &[key.clone()]);
        assert_eq!(r.title, "Llamar mañana");
        assert_eq!(r.due_day, None);
        assert!(r.parts.is_empty());
        // keeps working as the line grows
        let r = parse("Llamar mañana a Ana p1", today(), &[key.clone()]);
        assert_eq!(r.title, "Llamar mañana a Ana");
        assert_eq!(r.priority, Some(TaskPriority::High));
        // another date word does not take the dismissed one's place
        let r = parse("Llamar mañana o el viernes", today(), &[key]);
        assert_eq!(r.due_day, None);
        assert_eq!(r.title, "Llamar mañana o el viernes");
        // dismissing a tag leaves the others
        let r = p("x #a #b");
        let key = r.parts[0].key();
        let r = parse("x #a #b", today(), &[key]);
        assert_eq!(r.tags, ["b"]);
        assert_eq!(r.title, "x #a");
        // dismissing the time leaves the date
        let r = p("x mañana 5pm");
        let tkey = r.parts.iter().find(|x| matches!(x.kind, PartKind::Time(..))).unwrap().key();
        let r = parse("x mañana 5pm", today(), &[tkey]);
        assert_eq!(r.due().as_deref(), Some("2026-12-11"));
        assert_eq!(r.title, "x 5pm");
    }

    #[test]
    fn unicode_ranges_stay_on_boundaries() {
        let s = "Añadir café ¿mañana? #niño";
        let r = p(s);
        for part in &r.parts {
            assert_eq!(&s[part.range.clone()], part.text);
        }
        let s = "Ñandú pasado mañana ñ";
        let r = p(s);
        assert_eq!(r.title, "Ñandú ñ");
        assert_eq!(r.due_day, Some(today() + 2));
    }

    #[test]
    fn punctuation_next_to_words() {
        let r = p("Llamar a Ana, mañana, urgente.");
        assert_eq!(r.due_day, Some(today() + 1));
        assert_eq!(r.priority, Some(TaskPriority::High));
        assert_eq!(r.title, "Llamar a Ana,");
    }

    #[test]
    fn nothing_left_gives_an_empty_title() {
        let r = p("mañana");
        assert_eq!(r.title, "");
        assert_eq!(r.due_day, Some(today() + 1));
    }

    #[test]
    fn never_panics_on_odd_input() {
        for s in ["", "  ", "!", "#", "@", "a las", "en", "dentro de", "el", "para el", "15/", "/15", "//", "::", "e:", "due:", "a  las  5  pm", "🙂 mañana 🙂", "5 pm pm", "pm", "h", "14hh", "1h2h"] {
            let r = p(s);
            for part in &r.parts {
                assert_eq!(&s[part.range.clone()], part.text);
            }
        }
    }
}
