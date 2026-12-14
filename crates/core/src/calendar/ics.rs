//! iCalendar (RFC 5545) reading and writing, pure and forgiving.
//!
//! Reading: folded lines, escaped text, `VEVENT` and `VTODO`, all-day dates, floating times,
//! UTC (`Z`) and `TZID` times (see `tz.rs` for how zones are resolved and what is not
//! supported), `DTEND` or `DURATION`, `RRULE`/`EXDATE`, overridden occurrences
//! (`RECURRENCE-ID`) and cancelled events (skipped). Malformed lines and events are skipped
//! with a warning, never an error; only text that is not an iCalendar at all is an error.
//! Not read: `RDATE`, alarms, attendees, attachments, `VJOURNAL`, `VFREEBUSY`.

use super::date::{days_from_civil, valid_civil};
use super::model::{ExternalItem, ItemData, ItemKind, SyncStatus, Wall, When};
use super::tz::{TzComp, TzDef, builtin_offset, known_builtin};

/// What went wrong reading a feed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IcsError {
    /// The text has no `BEGIN:VCALENDAR`.
    NotCalendar,
}

impl std::fmt::Display for IcsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            IcsError::NotCalendar => write!(f, "the address does not hold an iCalendar file"),
        }
    }
}

/// A parsed feed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IcsDoc {
    /// `X-WR-CALNAME`, when the feed names itself.
    pub name: Option<String>,
    pub items: Vec<ExternalItem>,
    /// Things that were skipped or approximated.
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct Line {
    pub(crate) name: String,
    pub(crate) params: Vec<(String, String)>,
    pub(crate) value: String,
}

impl Line {
    pub(crate) fn param(&self, k: &str) -> Option<&str> {
        self.params.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
    }
}

#[derive(Debug, Default)]
struct Comp {
    name: String,
    props: Vec<Line>,
    children: Vec<Comp>,
}

impl Comp {
    fn prop(&self, k: &str) -> Option<&Line> {
        self.props.iter().find(|l| l.name == k)
    }
    fn text(&self, k: &str) -> String {
        self.prop(k).map(|l| unescape(&l.value)).unwrap_or_default()
    }
}

/// The people of an event (`ATTENDEE`, RFC 5545 §3.8.4.1): each one's common name (`CN`), else the
/// address without `mailto:`. Resources and rooms (`CUTYPE=RESOURCE|ROOM`) are left out; no repeats.
fn attendee_names(props: &[Line]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for l in props.iter().filter(|l| l.name == "ATTENDEE") {
        if l.param("CUTYPE").is_some_and(|c| c.eq_ignore_ascii_case("RESOURCE") || c.eq_ignore_ascii_case("ROOM")) {
            continue;
        }
        let cn = l.param("CN").map(|c| c.trim().trim_matches('"').trim().to_string()).filter(|c| !c.is_empty());
        let name = cn.unwrap_or_else(|| {
            let v = l.value.trim();
            v.get(..7).filter(|p| p.eq_ignore_ascii_case("mailto:")).map(|_| &v[7..]).unwrap_or(v).to_string()
        });
        if !name.is_empty() && !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

/// Undo RFC 5545 line folding: a line starting with a space or tab continues the previous one.
pub fn unfold(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in text.split('\n') {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        // a lone CR also ends a line in some old feeds
        for piece in line.split('\r') {
            if let Some(rest) = piece.strip_prefix([' ', '\t'])
                && let Some(last) = out.last_mut()
            {
                last.push_str(rest);
            } else {
                out.push(piece.to_string());
            }
        }
    }
    out.retain(|l| !l.is_empty());
    out
}

/// Text values: `\n` `\N` newline, `\,` `\;` `\\`.
pub fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() {
                Some('n' | 'N') => out.push('\n'),
                Some(o) => out.push(o),
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Escape a text value for writing.
pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            ';' => out.push_str("\\;"),
            ',' => out.push_str("\\,"),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            c => out.push(c),
        }
    }
    out
}

pub(crate) fn parse_line(l: &str) -> Option<Line> {
    // The name and parameters end at the first `:` that is not inside quotes.
    let mut in_q = false;
    let mut colon = None;
    for (i, c) in l.char_indices() {
        match c {
            '"' => in_q = !in_q,
            ':' if !in_q => {
                colon = Some(i);
                break;
            }
            _ => {}
        }
    }
    let colon = colon?;
    let (head, value) = (&l[..colon], &l[colon + 1..]);
    let mut parts: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut q = false;
    for c in head.chars() {
        match c {
            '"' => {
                q = !q;
                cur.push(c);
            }
            ';' if !q => parts.push(std::mem::take(&mut cur)),
            c => cur.push(c),
        }
    }
    parts.push(cur);
    let name = parts.remove(0).trim().to_ascii_uppercase();
    if name.is_empty() {
        return None;
    }
    let params = parts
        .into_iter()
        .filter_map(|p| {
            let (k, v) = p.split_once('=')?;
            Some((k.trim().to_ascii_uppercase(), v.trim().trim_matches('"').to_string()))
        })
        .collect();
    Some(Line { name, params, value: value.to_string() })
}

fn build_tree(lines: &[String]) -> Option<Comp> {
    const MAX_DEPTH: usize = 12;
    let mut stack: Vec<Comp> = Vec::new();
    let mut root: Option<Comp> = None;
    for l in lines {
        let Some(line) = parse_line(l) else { continue };
        match line.name.as_str() {
            "BEGIN" => {
                if stack.len() < MAX_DEPTH {
                    stack.push(Comp { name: line.value.trim().to_ascii_uppercase(), ..Default::default() });
                }
            }
            "END" => {
                let want = line.value.trim().to_ascii_uppercase();
                // An END that matches nothing open is ignored; one that closes an outer component
                // also closes the unfinished inner ones (truncated or sloppy feeds).
                if let Some(pos) = stack.iter().rposition(|c| c.name == want) {
                    while stack.len() > pos {
                        let c = stack.pop().unwrap();
                        match stack.last_mut() {
                            Some(parent) => parent.children.push(c),
                            None => {
                                if c.name == "VCALENDAR" && root.is_none() {
                                    root = Some(c);
                                }
                            }
                        }
                    }
                }
            }
            _ => {
                if let Some(top) = stack.last_mut() {
                    top.props.push(line);
                }
            }
        }
    }
    // A feed cut short: close what is still open.
    while let Some(c) = stack.pop() {
        match stack.last_mut() {
            Some(parent) => parent.children.push(c),
            None => {
                if c.name == "VCALENDAR" && root.is_none() {
                    root = Some(c);
                }
            }
        }
    }
    root
}

// ------------------------------------------------------------------ dates

struct Zones {
    defs: Vec<(String, TzDef)>,
}

fn num(s: &str, a: usize, l: usize) -> Option<i64> {
    s.get(a..a + l).filter(|t| t.bytes().all(|c| c.is_ascii_digit())).and_then(|t| t.parse().ok())
}

/// Parse a date or date-time value. `warn` collects approximations.
fn parse_when(l: &Line, zones: &Zones, warn: &mut Vec<String>) -> Option<When> {
    let v = l.value.trim();
    let date_only = l.param("VALUE").is_some_and(|x| x.eq_ignore_ascii_case("DATE")) || (v.len() == 8 && !v.contains('T'));
    let (y, m, d) = (num(v, 0, 4)?, num(v, 4, 2)?, num(v, 6, 2)?);
    if !valid_civil(y, m, d) {
        return None;
    }
    let day = days_from_civil(y, m, d);
    if date_only {
        return Some(When::Date(day));
    }
    if v.as_bytes().get(8) != Some(&b'T') {
        return None;
    }
    let (hh, mm) = (num(v, 9, 2)?, num(v, 11, 2)?);
    let ss = num(v, 13, 2).unwrap_or(0);
    if hh > 24 || mm > 59 || ss > 60 {
        return None;
    }
    let wall = Wall::from_ms(day * 86_400_000 + (hh * 60 + mm) * 60_000);
    if v.ends_with('Z') || v.ends_with('z') {
        return Some(When::Instant(wall.to_ms() + ss * 1000));
    }
    if let Some(tzid) = l.param("TZID") {
        let off = zones
            .defs
            .iter()
            .find(|(n, _)| n == tzid)
            .and_then(|(_, def)| def.offset_at(wall))
            .or_else(|| builtin_offset(tzid, wall));
        return Some(match off {
            Some(o) => When::Instant(wall.to_ms() + ss * 1000 - i64::from(o) * 1000),
            None => {
                let w = format!("time zone \"{tzid}\" is not supported; its times are read as local time");
                if !warn.contains(&w) {
                    warn.push(w);
                }
                When::Floating(wall)
            }
        });
    }
    Some(When::Floating(wall))
}

/// `P1DT2H30M`, `PT45M`, `P2W` to minutes.
pub(crate) fn parse_duration_min(s: &str) -> Option<i64> {
    let s = s.trim();
    let (neg, s) = match s.as_bytes().first()? {
        b'-' => (true, &s[1..]),
        b'+' => (false, &s[1..]),
        _ => (false, s),
    };
    let s = s.strip_prefix('P')?;
    let mut total = 0i64;
    let mut n = String::new();
    let mut in_time = false;
    for c in s.chars() {
        match c {
            'T' => in_time = true,
            '0'..='9' => n.push(c),
            'W' | 'D' | 'H' | 'M' | 'S' => {
                let k: i64 = n.parse().ok()?;
                n.clear();
                total += match (c, in_time) {
                    ('W', _) => k * 7 * 1440,
                    ('D', _) => k * 1440,
                    ('H', true) => k * 60,
                    ('M', true) => k,
                    ('S', true) => k / 60,
                    _ => return None,
                };
            }
            _ => return None,
        }
    }
    n.is_empty().then_some(if neg { -total } else { total })
}

fn parse_tz(c: &Comp) -> Option<(String, TzDef)> {
    let id = c.text("TZID");
    if id.is_empty() {
        return None;
    }
    let mut def = TzDef::default();
    for sub in c.children.iter().filter(|s| s.name == "STANDARD" || s.name == "DAYLIGHT") {
        let dummy = Zones { defs: vec![] };
        let mut w = Vec::new();
        let Some(start) = sub.prop("DTSTART").and_then(|l| parse_when(l, &dummy, &mut w)) else { continue };
        let When::Floating(start) = start else { continue };
        let off = sub.prop("TZOFFSETTO").and_then(|l| parse_offset(&l.value));
        let Some(offset_to) = off else { continue };
        let rule = sub.prop("RRULE").and_then(|l| {
            let mut month = None;
            let mut byday = None;
            let mut yearly = false;
            for p in l.value.split(';') {
                let (k, v) = p.split_once('=')?;
                match k.to_ascii_uppercase().as_str() {
                    "FREQ" => yearly = v.eq_ignore_ascii_case("YEARLY"),
                    "BYMONTH" => month = v.parse::<u32>().ok(),
                    "BYDAY" => {
                        let up = v.to_ascii_uppercase();
                        let (n, wd) = up.split_at(up.len().checked_sub(2)?);
                        let wd = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"].iter().position(|d| *d == wd)? as u32;
                        byday = Some((n.parse::<i32>().ok()?, wd));
                    }
                    _ => {}
                }
            }
            let (n, wd) = byday?;
            (yearly && n != 0).then_some((month?, n, wd))
        });
        def.comps.push(TzComp { start, offset_to, rule });
    }
    (!def.comps.is_empty()).then_some((id, def))
}

/// `+0100`, `-0530`, `+013000` to seconds.
fn parse_offset(s: &str) -> Option<i32> {
    let s = s.trim();
    let sign = match s.as_bytes().first()? {
        b'-' => -1,
        b'+' => 1,
        _ => return None,
    };
    let h = num(s, 1, 2)? as i32;
    let m = num(s, 3, 2)? as i32;
    let sec = num(s, 5, 2).unwrap_or(0) as i32;
    Some(sign * (h * 3600 + m * 60 + sec))
}

// ------------------------------------------------------------------ reading

/// Read a feed.
pub fn parse(text: &str) -> Result<IcsDoc, IcsError> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let root = build_tree(&unfold(text)).ok_or(IcsError::NotCalendar)?;
    let mut doc = IcsDoc { name: root.prop("X-WR-CALNAME").map(|l| unescape(&l.value)).filter(|s| !s.trim().is_empty()), ..Default::default() };
    let zones = Zones { defs: root.children.iter().filter(|c| c.name == "VTIMEZONE").filter_map(parse_tz).collect() };
    let mut skipped = 0usize;
    // (uid, original start of an overridden occurrence)
    let mut overrides: Vec<(String, When)> = Vec::new();
    for c in root.children.iter().filter(|c| c.name == "VEVENT" || c.name == "VTODO") {
        let is_todo = c.name == "VTODO";
        if c.text("STATUS").eq_ignore_ascii_case("CANCELLED") {
            continue;
        }
        let uid = c.text("UID");
        let start = c
            .prop("DTSTART")
            .and_then(|l| parse_when(l, &zones, &mut doc.warnings))
            // a task may have only a due date
            .or_else(|| if is_todo { c.prop("DUE").and_then(|l| parse_when(l, &zones, &mut doc.warnings)) } else { None });
        let Some(start) = start else {
            skipped += 1;
            continue;
        };
        let mut end = if is_todo { None } else { c.prop("DTEND").and_then(|l| parse_when(l, &zones, &mut doc.warnings)) };
        if end.is_none() && !is_todo {
            if let Some(mins) = c.prop("DURATION").and_then(|l| parse_duration_min(&l.value)) {
                end = Some(match start {
                    When::Date(d) => When::Date(d + (mins / 1440).max(1)),
                    When::Floating(w) => When::Floating(w.plus_minutes(mins)),
                    When::Instant(ms) => When::Instant(ms + mins * 60_000),
                });
            } else if let When::Date(d) = start {
                end = Some(When::Date(d + 1));
            }
        }
        // An end before the start is a broken feed: ignore the end rather than draw backwards.
        let before = match (start, end) {
            (When::Date(a), Some(When::Date(b))) => b <= a,
            (When::Floating(a), Some(When::Floating(b))) => b < a,
            (When::Instant(a), Some(When::Instant(b))) => b < a,
            _ => false,
        };
        if before {
            end = if let When::Date(d) = start { Some(When::Date(d + 1)) } else { None };
        }
        let rrule = c.prop("RRULE").map(|l| l.value.trim().to_string()).filter(|s| !s.is_empty());
        let mut exdates = Vec::new();
        for l in c.props.iter().filter(|l| l.name == "EXDATE") {
            for part in l.value.split(',') {
                let one = Line { value: part.to_string(), ..l.clone() };
                if let Some(w) = parse_when(&one, &zones, &mut doc.warnings) {
                    exdates.push(w);
                }
            }
        }
        let mut external_id = if uid.is_empty() { format!("anon-{}", doc.items.len()) } else { uid.clone() };
        if let Some(rid) = c.prop("RECURRENCE-ID").and_then(|l| parse_when(l, &zones, &mut doc.warnings)) {
            overrides.push((uid.clone(), rid));
            external_id = format!("{external_id}#{}", rid_key(rid));
        }
        let url = c.prop("URL").map(|l| l.value.trim().to_string()).filter(|s| !s.is_empty());
        let attendees = attendee_names(&c.props);
        doc.items.push(ExternalItem {
            external_id,
            kind: if is_todo { ItemKind::Task } else { ItemKind::Event },
            data: ItemData {
                title: c.text("SUMMARY").trim().to_string(),
                notes: c.text("DESCRIPTION"),
                location: c.text("LOCATION"),
                start,
                end,
                rrule,
                exdates,
                url,
                // Reminders of a subscribed calendar are its owner's, not ours.
                alarms: Vec::new(),
                attendees,
                raw: None,
            },
            editable: false,
            sync: SyncStatus::Synced,
        });
    }
    // The series an override belongs to must not also show the replaced occurrence.
    for (uid, rid) in overrides {
        if let Some(master) = doc.items.iter_mut().find(|i| i.external_id == uid) {
            master.data.exdates.push(rid);
        }
    }
    if skipped > 0 {
        doc.warnings.push(format!("{skipped} entries without a readable start were skipped"));
    }
    for item in &doc.items {
        if let Some(r) = &item.data.rrule
            && let Err(e) = super::recur::parse_rrule(r)
        {
            let w = match e {
                super::recur::RuleError::Unsupported(what) => format!("recurrence of \"{}\" not supported ({what}): only its first occurrence is shown", item.data.title),
                super::recur::RuleError::Malformed => format!("recurrence of \"{}\" is malformed: only its first occurrence is shown", item.data.title),
            };
            if doc.warnings.len() < 50 {
                doc.warnings.push(w);
            }
        }
    }
    doc.warnings.dedup();
    Ok(doc)
}

fn rid_key(w: When) -> String {
    match w {
        When::Date(d) => format!("d{d}"),
        When::Floating(w) => format!("f{}", w.to_ms()),
        When::Instant(ms) => format!("i{ms}"),
    }
}

/// Whether a time zone name resolves without the feed defining it.
pub fn zone_supported(name: &str) -> bool {
    known_builtin(name)
}

// ------------------------------------------------------------------ writing

/// An event to write.
#[derive(Clone, Debug)]
pub struct ExportEvent {
    pub uid: String,
    pub title: String,
    pub notes: String,
    pub location: String,
    pub start: When,
    pub end: Option<When>,
    pub rrule: Option<String>,
    /// `CONFIRMED`, `TENTATIVE`, `COMPLETED`...
    pub status: Option<&'static str>,
    /// A display alarm nine hours before the start (the old export's reminder).
    pub alarm: bool,
    /// Display alarms of an own event, in minutes before the start (0 = at the start); one `VALARM` each.
    pub alarms: Vec<u32>,
}

/// Fold a content line to 75 octets, continuation lines starting with a space.
pub fn fold_line(line: &str) -> String {
    let mut out = String::with_capacity(line.len() + 8);
    let mut width = 0usize;
    for c in line.chars() {
        let w = c.len_utf8();
        if width + w > 75 {
            out.push_str("\r\n ");
            width = 1;
        }
        out.push(c);
        width += w;
    }
    out
}

pub(crate) fn stamp(ms: i64) -> String {
    let w = Wall::from_ms(ms);
    format!("{}Z", w.ics())
}

pub(crate) fn when_line(name: &str, w: When) -> String {
    match w {
        When::Date(d) => {
            let (y, m, day) = super::date::civil_from_days(d);
            format!("{name};VALUE=DATE:{y:04}{m:02}{day:02}")
        }
        When::Floating(w) => format!("{name}:{}", w.ics()),
        When::Instant(ms) => format!("{name}:{}", stamp(ms)),
    }
}

/// Write a calendar. `now_ms` stamps `DTSTAMP`. Lines end with CRLF and are folded.
pub fn write_calendar(prodid: &str, events: &[ExportEvent], now_ms: i64) -> String {
    let mut lines: Vec<String> = vec![
        "BEGIN:VCALENDAR".into(),
        "VERSION:2.0".into(),
        format!("PRODID:{prodid}"),
        "CALSCALE:GREGORIAN".into(),
        "METHOD:PUBLISH".into(),
    ];
    let dtstamp = stamp(now_ms);
    for e in events {
        lines.push("BEGIN:VEVENT".into());
        lines.push(format!("UID:{}", e.uid.replace(['\r', '\n'], "")));
        lines.push(format!("DTSTAMP:{dtstamp}"));
        lines.push(when_line("DTSTART", e.start));
        if let Some(end) = e.end {
            lines.push(when_line("DTEND", end));
        }
        lines.push(format!("SUMMARY:{}", escape(&e.title)));
        if !e.notes.trim().is_empty() {
            lines.push(format!("DESCRIPTION:{}", escape(e.notes.trim())));
        }
        if !e.location.trim().is_empty() {
            lines.push(format!("LOCATION:{}", escape(e.location.trim())));
        }
        if let Some(r) = &e.rrule {
            // A rule is a property line, not TEXT: only stop an embedded newline from injecting lines.
            let r = r.replace(['\r', '\n'], " ");
            let r = r.trim();
            if !r.is_empty() {
                lines.push(if r.to_ascii_uppercase().starts_with("RRULE:") { r.to_string() } else { format!("RRULE:{r}") });
            }
        }
        if e.alarm {
            lines.push("BEGIN:VALARM".into());
            lines.push("TRIGGER:-PT9H".into());
            lines.push("ACTION:DISPLAY".into());
            lines.push(format!("DESCRIPTION:{}", escape(&e.title)));
            lines.push("END:VALARM".into());
        }
        for m in &e.alarms {
            lines.push("BEGIN:VALARM".into());
            lines.push("ACTION:DISPLAY".into());
            lines.push(if *m == 0 { "TRIGGER:-PT0S".into() } else { format!("TRIGGER:-PT{m}M") });
            lines.push(format!("DESCRIPTION:{}", escape(&e.title)));
            lines.push("END:VALARM".into());
        }
        if let Some(s) = e.status {
            lines.push(format!("STATUS:{s}"));
        }
        lines.push("END:VEVENT".into());
    }
    lines.push("END:VCALENDAR".into());
    let mut out = String::new();
    for l in lines {
        out.push_str(&fold_line(&l));
        out.push_str("\r\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calendar::model::utc_ms;

    fn day(y: i64, m: i64, d: i64) -> i64 {
        days_from_civil(y, m, d)
    }

    fn one(text: &str) -> ExternalItem {
        let doc = parse(text).unwrap();
        assert_eq!(doc.items.len(), 1, "{:?}", doc.warnings);
        doc.items.into_iter().next().unwrap()
    }

    fn wrap(body: &str) -> String {
        format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\n{body}END:VCALENDAR\r\n")
    }

    #[test]
    fn folded_lines_and_escaped_text() {
        let it = one(&wrap(
            "BEGIN:VEVENT\r\nUID:a@x\r\nDTSTART:20261210T100000\r\nSUMMARY:Reunión\\, con \\;comas\\;\r\n y un título larg\r\n\to\r\nDESCRIPTION:Línea 1\\nLínea 2 \\\\ fin\r\nLOCATION:Sala 2\\, planta 3\r\nEND:VEVENT\r\n",
        ));
        assert_eq!(it.data.title, "Reunión, con ;comas;y un título largo");
        assert_eq!(it.data.notes, "Línea 1\nLínea 2 \\ fin");
        assert_eq!(it.data.location, "Sala 2, planta 3");
        assert_eq!(it.external_id, "a@x");
        assert!(!it.editable);
        assert_eq!(it.sync, SyncStatus::Synced);
    }

    #[test]
    fn accepts_lf_cr_and_bom() {
        let text = "\u{feff}BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:1\nDTSTART:20261210T100000\nSUMMARY:Hola\nEND:VEVENT\nEND:VCALENDAR";
        assert_eq!(one(text).data.title, "Hola");
        let text = "BEGIN:VCALENDAR\rBEGIN:VEVENT\rUID:1\rDTSTART:20261210T100000\rSUMMARY:Hola\rEND:VEVENT\rEND:VCALENDAR\r";
        assert_eq!(one(text).data.title, "Hola");
    }

    #[test]
    fn all_day_dates_and_exclusive_end() {
        let it = one(&wrap("BEGIN:VEVENT\r\nUID:1\r\nDTSTART;VALUE=DATE:20261224\r\nDTEND;VALUE=DATE:20261226\r\nSUMMARY:Fiesta\r\nEND:VEVENT\r\n"));
        assert_eq!(it.data.start, When::Date(day(2026, 12, 24)));
        assert_eq!(it.data.end, Some(When::Date(day(2026, 12, 26))));
        assert!(it.data.all_day());
        // no end: one day
        let it = one(&wrap("BEGIN:VEVENT\r\nUID:1\r\nDTSTART;VALUE=DATE:20261224\r\nSUMMARY:Fiesta\r\nEND:VEVENT\r\n"));
        assert_eq!(it.data.end, Some(When::Date(day(2026, 12, 25))));
        // bare 8-digit value without VALUE=DATE
        let it = one(&wrap("BEGIN:VEVENT\r\nUID:1\r\nDTSTART:20261224\r\nSUMMARY:x\r\nEND:VEVENT\r\n"));
        assert!(it.data.all_day());
    }

    #[test]
    fn utc_floating_and_duration() {
        let it = one(&wrap("BEGIN:VEVENT\r\nUID:1\r\nDTSTART:20261210T093000Z\r\nDURATION:PT1H30M\r\nSUMMARY:x\r\nEND:VEVENT\r\n"));
        assert_eq!(it.data.start, When::Instant(utc_ms(2026, 12, 10, 9, 30)));
        assert_eq!(it.data.end, Some(When::Instant(utc_ms(2026, 12, 10, 11, 0))));
        let it = one(&wrap("BEGIN:VEVENT\r\nUID:1\r\nDTSTART:20261210T093000\r\nDTEND:20261210T100000\r\nSUMMARY:x\r\nEND:VEVENT\r\n"));
        assert_eq!(it.data.start, When::Floating(Wall::new(day(2026, 12, 10), 570)));
        assert_eq!(it.data.end, Some(When::Floating(Wall::new(day(2026, 12, 10), 600))));
        assert_eq!(parse_duration_min("P1DT2H"), Some(26 * 60));
        assert_eq!(parse_duration_min("P2W"), Some(2 * 7 * 1440));
        assert_eq!(parse_duration_min("-PT15M"), Some(-15));
        assert_eq!(parse_duration_min("PT"), Some(0));
        assert_eq!(parse_duration_min("1H"), None);
        assert_eq!(parse_duration_min("PT1X"), None);
    }

    #[test]
    fn tzid_with_vtimezone_and_builtin_and_unknown() {
        let vtz = "BEGIN:VTIMEZONE\r\nTZID:Mi/Zona\r\nBEGIN:STANDARD\r\nDTSTART:19701025T030000\r\nTZOFFSETFROM:+0200\r\nTZOFFSETTO:+0100\r\nRRULE:FREQ=YEARLY;BYMONTH=10;BYDAY=-1SU\r\nEND:STANDARD\r\nBEGIN:DAYLIGHT\r\nDTSTART:19700329T020000\r\nTZOFFSETFROM:+0100\r\nTZOFFSETTO:+0200\r\nRRULE:FREQ=YEARLY;BYMONTH=3;BYDAY=-1SU\r\nEND:DAYLIGHT\r\nEND:VTIMEZONE\r\n";
        let ev = |tz: &str, date: &str| format!("BEGIN:VEVENT\r\nUID:1\r\nDTSTART;TZID={tz}:{date}T100000\r\nSUMMARY:x\r\nEND:VEVENT\r\n");
        // winter: 10:00 at +01:00 = 09:00 UTC; summer: 10:00 at +02:00 = 08:00 UTC
        let it = one(&wrap(&format!("{vtz}{}", ev("Mi/Zona", "20261210"))));
        assert_eq!(it.data.start, When::Instant(utc_ms(2026, 12, 10, 9, 0)));
        let it = one(&wrap(&format!("{vtz}{}", ev("Mi/Zona", "20260710"))));
        assert_eq!(it.data.start, When::Instant(utc_ms(2026, 7, 10, 8, 0)));
        // built-in, no VTIMEZONE in the feed
        let it = one(&wrap(&ev("Europe/Madrid", "20260710")));
        assert_eq!(it.data.start, When::Instant(utc_ms(2026, 7, 10, 8, 0)));
        // unknown zone: floating plus a warning
        let doc = parse(&wrap(&ev("Mars/Olympus", "20261210"))).unwrap();
        assert!(matches!(doc.items[0].data.start, When::Floating(_)));
        assert!(doc.warnings.iter().any(|w| w.contains("Mars/Olympus")));
    }

    #[test]
    fn recurrence_exdate_and_override() {
        let body = "BEGIN:VEVENT\r\nUID:s@x\r\nDTSTART:20261201T090000\r\nRRULE:FREQ=DAILY;COUNT=5\r\nEXDATE:20261202T090000\r\nSUMMARY:Serie\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:s@x\r\nRECURRENCE-ID:20261203T090000\r\nDTSTART:20261203T140000\r\nSUMMARY:Serie (movida)\r\nEND:VEVENT\r\n";
        let doc = parse(&wrap(body)).unwrap();
        assert_eq!(doc.items.len(), 2);
        let master = &doc.items[0];
        assert_eq!(master.data.rrule.as_deref(), Some("FREQ=DAILY;COUNT=5"));
        assert_eq!(master.data.exdates.len(), 2); // the explicit one and the overridden occurrence
        assert!(doc.items[1].external_id.starts_with("s@x#"));
        assert_ne!(doc.items[1].external_id, master.external_id);
    }

    #[test]
    fn cancelled_and_unreadable_events_are_skipped_with_a_warning() {
        let body = "BEGIN:VEVENT\r\nUID:1\r\nDTSTART:20261210T100000\r\nSTATUS:CANCELLED\r\nSUMMARY:no\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:2\r\nSUMMARY:sin fecha\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:3\r\nDTSTART:2026-12-10\r\nSUMMARY:fecha mala\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:4\r\nDTSTART:20261331T100000\r\nSUMMARY:mes 13\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:5\r\nDTSTART:20261210T100000\r\nSUMMARY:bien\r\nEND:VEVENT\r\n";
        let doc = parse(&wrap(body)).unwrap();
        assert_eq!(doc.items.len(), 1);
        assert_eq!(doc.items[0].data.title, "bien");
        assert!(doc.warnings.iter().any(|w| w.contains("3 entries")));
    }

    #[test]
    fn unsupported_rule_is_reported_not_fatal() {
        let it = parse(&wrap("BEGIN:VEVENT\r\nUID:1\r\nDTSTART:20261210T100000\r\nRRULE:FREQ=MONTHLY;BYSETPOS=1;BYDAY=MO\r\nSUMMARY:x\r\nEND:VEVENT\r\n")).unwrap();
        assert_eq!(it.items.len(), 1);
        assert!(it.warnings.iter().any(|w| w.contains("BYSETPOS")));
    }

    #[test]
    fn end_before_start_is_ignored() {
        let it = one(&wrap("BEGIN:VEVENT\r\nUID:1\r\nDTSTART:20261210T100000Z\r\nDTEND:20261210T080000Z\r\nSUMMARY:x\r\nEND:VEVENT\r\n"));
        assert_eq!(it.data.end, None);
    }

    #[test]
    fn malformed_input() {
        assert_eq!(parse("hello"), Err(IcsError::NotCalendar));
        assert_eq!(parse(""), Err(IcsError::NotCalendar));
        assert_eq!(parse("<html>404</html>"), Err(IcsError::NotCalendar));
        // truncated feed: the open VEVENT and VCALENDAR are closed
        let doc = parse("BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:1\r\nDTSTART:20261210T100000\r\nSUMMARY:cortado").unwrap();
        assert_eq!(doc.items.len(), 1);
        // garbage lines inside are ignored
        let doc = parse("BEGIN:VCALENDAR\r\n???\r\n:nothing\r\nBEGIN:VEVENT\r\nUID:1\r\nDTSTART:20261210T100000\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n").unwrap();
        assert_eq!(doc.items.len(), 1);
        // END without BEGIN is ignored; deep nesting does not overflow
        let deep = format!("BEGIN:VCALENDAR\r\n{}END:VEVENT\r\nEND:VCALENDAR\r\n", "BEGIN:X\r\n".repeat(500));
        assert!(parse(&deep).is_ok());
    }

    #[test]
    fn quoted_params_and_calendar_name() {
        let text = "BEGIN:VCALENDAR\r\nX-WR-CALNAME:Facultad\\, grupo 3B\r\nBEGIN:VEVENT\r\nUID:1\r\nDTSTART;TZID=\"Europe/Madrid\";X-FOO=\"a:b;c\":20261210T100000\r\nSUMMARY:x\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        let doc = parse(text).unwrap();
        assert_eq!(doc.name.as_deref(), Some("Facultad, grupo 3B"));
        assert_eq!(doc.items[0].data.start, When::Instant(utc_ms(2026, 12, 10, 9, 0)));
    }

    #[test]
    fn vtodo_becomes_a_task_item() {
        let it = one(&wrap("BEGIN:VTODO\r\nUID:t1\r\nDUE;VALUE=DATE:20261212\r\nSUMMARY:Entregar\r\nEND:VTODO\r\n"));
        assert_eq!(it.kind, ItemKind::Task);
        assert_eq!(it.data.start, When::Date(day(2026, 12, 12)));
    }

    #[test]
    fn folding_respects_utf8_and_round_trips() {
        let long = "ñ".repeat(100);
        let folded = fold_line(&format!("SUMMARY:{long}"));
        for l in folded.split("\r\n") {
            assert!(l.len() <= 75, "{} octets", l.len());
        }
        let ev = ExportEvent {
            uid: "folio-p-b@folio.local".into(),
            title: format!("Título; con, de todo\nsegunda línea {long}"),
            notes: "Notas".into(),
            location: "".into(),
            start: When::Date(day(2026, 12, 10)),
            end: Some(When::Date(day(2026, 12, 11))),
            rrule: Some("FREQ=WEEKLY".into()),
            status: Some("CONFIRMED"),
            alarm: true,
            alarms: vec![],
        };
        let out = write_calendar("-//Folio//Test//EN", &[ev.clone()], utc_ms(2026, 12, 10, 8, 0));
        assert!(out.starts_with("BEGIN:VCALENDAR\r\n") && out.ends_with("END:VCALENDAR\r\n"));
        assert!(out.contains("DTSTART;VALUE=DATE:20261210\r\n"));
        assert!(out.contains("DTSTAMP:20261210T080000Z\r\n"));
        assert!(out.contains("TRIGGER:-PT9H"));
        let back = parse(&out).unwrap();
        assert_eq!(back.items.len(), 1);
        assert_eq!(back.items[0].data.title, ev.title);
        assert_eq!(back.items[0].data.rrule.as_deref(), Some("FREQ=WEEKLY"));
        assert_eq!(back.items[0].data.end, ev.end);
        assert_eq!(back.items[0].external_id, "folio-p-b@folio.local");
    }

    #[test]
    fn own_event_alarms_are_written_and_the_file_reads_back() {
        let ev = ExportEvent {
            uid: "folio-event-1@folio.local".into(),
            title: "Reunión; de equipo".into(),
            notes: "Notas".into(),
            location: "Sala 2".into(),
            start: When::Floating(Wall::new(day(2026, 12, 10), 600)),
            end: Some(When::Floating(Wall::new(day(2026, 12, 10), 660))),
            rrule: Some("FREQ=WEEKLY".into()),
            status: Some("CONFIRMED"),
            alarm: false,
            alarms: vec![0, 10, 1440],
        };
        let out = write_calendar("-//Folio//Test//EN", &[ev.clone()], 0);
        assert_eq!(out.matches("BEGIN:VALARM\r\n").count(), 3);
        assert_eq!(out.matches("END:VALARM\r\n").count(), 3);
        assert_eq!(out.matches("ACTION:DISPLAY\r\n").count(), 3);
        for t in ["TRIGGER:-PT0S", "TRIGGER:-PT10M", "TRIGGER:-PT1440M"] {
            assert!(out.contains(&format!("{t}\r\n")), "{t}");
        }
        assert!(out.contains("DESCRIPTION:Reunión\\; de equipo\r\n"));
        let back = parse(&out).unwrap();
        assert_eq!(back.items.len(), 1, "{:?}", back.warnings);
        let d = &back.items[0].data;
        assert_eq!((d.title.as_str(), d.notes.as_str(), d.location.as_str()), ("Reunión; de equipo", "Notas", "Sala 2"));
        assert_eq!((d.start, d.end, d.rrule.as_deref()), (ev.start, ev.end, Some("FREQ=WEEKLY")));
        // no alarms: no VALARM at all
        let none = write_calendar("p", &[ExportEvent { alarms: vec![], ..ev }], 0);
        assert!(!none.contains("VALARM"));
    }

    #[test]
    fn writing_does_not_allow_line_injection() {
        let ev = ExportEvent {
            uid: "u\r\nEND:VEVENT".into(),
            title: "x\r\nBEGIN:VEVENT".into(),
            notes: String::new(),
            location: String::new(),
            start: When::Floating(Wall::new(day(2026, 12, 10), 600)),
            end: None,
            rrule: Some("FREQ=DAILY\r\nEND:VEVENT".into()),
            status: None,
            alarm: false,
            alarms: vec![],
        };
        let out = write_calendar("p", &[ev], 0);
        let lines: Vec<&str> = out.split("\r\n").collect();
        assert_eq!(lines.iter().filter(|l| **l == "BEGIN:VEVENT").count(), 1);
        assert_eq!(lines.iter().filter(|l| **l == "END:VEVENT").count(), 1);
        assert!(out.contains("DTSTART:20261210T100000\r\n"));
    }

    #[test]
    fn attendees_are_read_by_name_or_address() {
        let text = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:a\r\nDTSTART:20260616T100000Z\r\nSUMMARY:Revisión\r\n\
ATTENDEE;CN=\"Marta Ruiz\";ROLE=REQ-PARTICIPANT:mailto:marta@example.com\r\n\
ATTENDEE:MAILTO:luis@example.com\r\n\
ATTENDEE;CUTYPE=ROOM;CN=Sala 1:mailto:sala@example.com\r\n\
ATTENDEE;CN=Marta Ruiz:mailto:marta@example.com\r\n\
END:VEVENT\r\nEND:VCALENDAR\r\n";
        let doc = parse(text).unwrap();
        assert_eq!(doc.items[0].data.attendees, vec!["Marta Ruiz".to_string(), "luis@example.com".to_string()]);
    }
}

