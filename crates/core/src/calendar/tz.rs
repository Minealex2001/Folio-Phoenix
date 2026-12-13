//! Time zones for ICS feeds without a zone database.
//!
//! A `TZID` is resolved, in this order, from (1) the feed's own `VTIMEZONE` block (its
//! STANDARD/DAYLIGHT components with a yearly `BYMONTH`+`BYDAY` rule, or a fixed offset),
//! (2) a small built-in table of common IANA and Windows zone names with the EU and US
//! daylight-saving rules. Anything else is *not supported*: the time is read as floating
//! (the user's local time) and the parser reports a warning. Historical rule changes are not
//! modelled (today's rules are applied to every year).

use super::date::{days_from_civil, nth_weekday, civil_from_days};
use super::model::Wall;

/// One STANDARD or DAYLIGHT component of a `VTIMEZONE`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TzComp {
    /// Local wall time of the first transition (`DTSTART`).
    pub start: Wall,
    /// UTC offset in effect after the transition, seconds.
    pub offset_to: i32,
    /// Yearly rule: (month, ordinal, weekday Monday = 0).
    pub rule: Option<(u32, i32, u32)>,
}

/// A zone defined by a feed.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct TzDef {
    pub comps: Vec<TzComp>,
}

impl TzDef {
    /// UTC offset in seconds in effect at the local wall time `w`.
    pub fn offset_at(&self, w: Wall) -> Option<i32> {
        if self.comps.is_empty() {
            return None;
        }
        let year = civil_from_days(w.day).0;
        let mut best: Option<(Wall, i32)> = None;
        let mut earliest: Option<(Wall, i32)> = None;
        let mut consider = |t: Wall, off: i32| {
            if t <= w && best.is_none_or(|(b, _)| t > b) {
                best = Some((t, off));
            }
            if earliest.is_none_or(|(e, _)| t < e) {
                earliest = Some((t, off));
            }
        };
        for c in &self.comps {
            match c.rule {
                Some((m, n, wd)) => {
                    for y in [year - 1, year] {
                        if y < civil_from_days(c.start.day).0 {
                            continue;
                        }
                        if let Some(d) = nth_weekday(y, m, wd, n) {
                            consider(Wall { day: d, min: c.start.min }, c.offset_to);
                        }
                    }
                }
                None => consider(c.start, c.offset_to),
            }
        }
        // Before every transition: the earliest component's offset is the best guess.
        best.or(earliest).map(|(_, o)| o)
    }
}

#[derive(Clone, Copy)]
enum Dst {
    None,
    Eu,
    Us,
}

fn builtin(name: &str) -> Option<(i32, Dst)> {
    let n = name.trim().trim_matches('"');
    if let Some(z) = lookup(n) {
        return Some(z);
    }
    // Some feeds prefix the Olson name: /softwarestudio.org/Olson_20011030_5/Europe/Madrid
    let parts: Vec<&str> = n.split('/').filter(|p| !p.is_empty()).collect();
    if parts.len() > 2 {
        return lookup(&parts[parts.len() - 2..].join("/")).or_else(|| lookup(parts[parts.len() - 1]));
    }
    None
}

fn lookup(n: &str) -> Option<(i32, Dst)> {
    let eq = |a: &str| a.eq_ignore_ascii_case(n);
    const EU1: &[&str] = &[
        "Europe/Madrid", "Europe/Paris", "Europe/Berlin", "Europe/Rome", "Europe/Amsterdam", "Europe/Brussels", "Europe/Vienna",
        "Europe/Zurich", "Europe/Stockholm", "Europe/Oslo", "Europe/Copenhagen", "Europe/Prague", "Europe/Warsaw", "Europe/Budapest",
        "W. Europe Standard Time", "Romance Standard Time", "Central Europe Standard Time", "Central European Standard Time",
    ];
    const EU0: &[&str] = &["Europe/London", "Europe/Dublin", "Europe/Lisbon", "Atlantic/Canary", "GMT Standard Time"];
    const EU2: &[&str] = &["Europe/Athens", "Europe/Helsinki", "Europe/Kiev", "Europe/Kyiv", "Europe/Bucharest", "GTB Standard Time", "FLE Standard Time"];
    const UTC: &[&str] = &["UTC", "Etc/UTC", "GMT", "Etc/GMT", "Z"];
    if UTC.iter().any(|z| eq(z)) {
        return Some((0, Dst::None));
    }
    if EU1.iter().any(|z| eq(z)) {
        return Some((3600, Dst::Eu));
    }
    if EU0.iter().any(|z| eq(z)) {
        return Some((0, Dst::Eu));
    }
    if EU2.iter().any(|z| eq(z)) {
        return Some((7200, Dst::Eu));
    }
    let us: &[(&str, i32)] = &[
        ("America/New_York", -5), ("America/Toronto", -5), ("Eastern Standard Time", -5), ("America/Chicago", -6),
        ("Central Standard Time", -6), ("America/Denver", -7), ("Mountain Standard Time", -7), ("America/Los_Angeles", -8),
        ("Pacific Standard Time", -8),
    ];
    if let Some((_, h)) = us.iter().find(|(z, _)| eq(z)) {
        return Some((h * 3600, Dst::Us));
    }
    let fixed: &[(&str, i32)] = &[
        ("America/Mexico_City", -6), ("America/Bogota", -5), ("America/Lima", -5), ("America/Argentina/Buenos_Aires", -3),
        ("America/Sao_Paulo", -3), ("Asia/Tokyo", 9), ("Asia/Shanghai", 8), ("Asia/Dubai", 4), ("Asia/Singapore", 8),
    ];
    if let Some((_, h)) = fixed.iter().find(|(z, _)| eq(z)) {
        return Some((h * 3600, Dst::None));
    }
    if eq("Asia/Kolkata") || eq("India Standard Time") {
        return Some((19_800, Dst::None));
    }
    None
}

/// Wall time in a built-in zone at the UTC instant `ms` (UTC when the zone is unknown).
pub fn wall_in(zone: &str, ms: i64) -> Wall {
    let guess = Wall::from_ms(ms);
    let off = builtin_offset(zone, guess).unwrap_or(0);
    let w = Wall::from_ms(ms + i64::from(off) * 1000);
    let off2 = builtin_offset(zone, w).unwrap_or(off);
    Wall::from_ms(ms + i64::from(off2) * 1000)
}

/// The Windows name of a built-in zone (CLDR `windowsZones`), which is what Microsoft Graph documents
/// for `dateTimeTimeZone.timeZone`. A Windows name is returned as it is.
pub fn windows_name(zone: &str) -> Option<&'static str> {
    const MAP: &[(&str, &str)] = &[
        ("Europe/Madrid", "Romance Standard Time"), ("Europe/Paris", "Romance Standard Time"),
        ("Europe/Brussels", "Romance Standard Time"), ("Europe/Copenhagen", "Romance Standard Time"),
        ("Europe/Berlin", "W. Europe Standard Time"), ("Europe/Rome", "W. Europe Standard Time"),
        ("Europe/Amsterdam", "W. Europe Standard Time"), ("Europe/Vienna", "W. Europe Standard Time"),
        ("Europe/Zurich", "W. Europe Standard Time"), ("Europe/Stockholm", "W. Europe Standard Time"),
        ("Europe/Oslo", "W. Europe Standard Time"), ("Europe/Prague", "Central Europe Standard Time"),
        ("Europe/Budapest", "Central Europe Standard Time"), ("Europe/Warsaw", "Central European Standard Time"),
        ("Europe/London", "GMT Standard Time"), ("Europe/Dublin", "GMT Standard Time"), ("Europe/Lisbon", "GMT Standard Time"),
        ("Atlantic/Canary", "GMT Standard Time"), ("Europe/Athens", "GTB Standard Time"), ("Europe/Bucharest", "GTB Standard Time"),
        ("Europe/Helsinki", "FLE Standard Time"), ("Europe/Kiev", "FLE Standard Time"), ("Europe/Kyiv", "FLE Standard Time"),
        ("UTC", "UTC"), ("Etc/UTC", "UTC"), ("America/New_York", "Eastern Standard Time"), ("America/Toronto", "Eastern Standard Time"),
        ("America/Chicago", "Central Standard Time"), ("America/Denver", "Mountain Standard Time"),
        ("America/Los_Angeles", "Pacific Standard Time"), ("America/Mexico_City", "Central Standard Time (Mexico)"),
        ("America/Bogota", "SA Pacific Standard Time"), ("America/Lima", "SA Pacific Standard Time"),
        ("America/Argentina/Buenos_Aires", "Argentina Standard Time"), ("America/Sao_Paulo", "E. South America Standard Time"),
        ("Asia/Tokyo", "Tokyo Standard Time"), ("Asia/Shanghai", "China Standard Time"), ("Asia/Dubai", "Arabian Standard Time"),
        ("Asia/Singapore", "Singapore Standard Time"), ("Asia/Kolkata", "India Standard Time"),
    ];
    let z = zone.trim();
    if let Some((_, w)) = MAP.iter().find(|(i, _)| i.eq_ignore_ascii_case(z)) {
        return Some(w);
    }
    MAP.iter().map(|(_, w)| *w).find(|w| w.eq_ignore_ascii_case(z))
}

/// Whether the built-in table knows this zone name.
pub fn known_builtin(name: &str) -> bool {
    builtin(name).is_some()
}

/// UTC offset (seconds) of a built-in zone at local wall time `w`.
pub fn builtin_offset(name: &str, w: Wall) -> Option<i32> {
    let (std, dst) = builtin(name)?;
    let year = civil_from_days(w.day).0;
    let utc_std = w.to_ms() / 1000 - i64::from(std); // the instant if it were standard time
    let (start, end) = match dst {
        Dst::None => return Some(std),
        // last Sunday of March 01:00 UTC to last Sunday of October 01:00 UTC
        Dst::Eu => (
            nth_weekday(year, 3, 6, -1).map(|d| d * 86_400 + 3600)?,
            nth_weekday(year, 10, 6, -1).map(|d| d * 86_400 + 3600)?,
        ),
        // second Sunday of March 02:00 local standard to first Sunday of November 02:00 local daylight
        Dst::Us => (
            nth_weekday(year, 3, 6, 2).map(|d| d * 86_400 + 7200 - i64::from(std))?,
            nth_weekday(year, 11, 6, 1).map(|d| d * 86_400 + 7200 - i64::from(std) - 3600)?,
        ),
    };
    Some(if utc_std >= start && utc_std < end { std + 3600 } else { std })
}

/// A `VTIMEZONE` block (unfolded lines, `BEGIN` to `END`) describing a built-in zone with today's
/// rules, for writing times with `TZID=name` (RFC 5545 §3.6.5: every `TZID` used needs one).
pub fn builtin_vtimezone(name: &str) -> Option<Vec<String>> {
    let (std, dst) = builtin(name)?;
    let off = |s: i32| format!("{}{:02}{:02}", if s < 0 { '-' } else { '+' }, s.abs() / 3600, (s.abs() % 3600) / 60);
    let tzid = name.replace(['\r', '\n', ';', ':', '"'], "");
    let mut l = vec!["BEGIN:VTIMEZONE".to_string(), format!("TZID:{tzid}")];
    let mut comp = |kind: &str, start: String, rule: Option<&str>, from: i32, to: i32| {
        l.push(format!("BEGIN:{kind}"));
        l.push(format!("DTSTART:{start}"));
        if let Some(r) = rule {
            l.push(format!("RRULE:{r}"));
        }
        l.push(format!("TZOFFSETFROM:{}", off(from)));
        l.push(format!("TZOFFSETTO:{}", off(to)));
        l.push(format!("END:{kind}"));
    };
    match dst {
        Dst::None => comp("STANDARD", "19700101T000000".into(), None, std, std),
        // EU: last Sunday of March and of October at 01:00 UTC (local wall time of the change).
        Dst::Eu => {
            let h_on = (3600 + std) / 3600;
            let h_off = (3600 + std + 3600) / 3600;
            comp("DAYLIGHT", format!("19700329T{h_on:02}0000"), Some("FREQ=YEARLY;BYMONTH=3;BYDAY=-1SU"), std, std + 3600);
            comp("STANDARD", format!("19701025T{h_off:02}0000"), Some("FREQ=YEARLY;BYMONTH=10;BYDAY=-1SU"), std + 3600, std);
        }
        // US: second Sunday of March and first Sunday of November at 02:00 local.
        Dst::Us => {
            comp("DAYLIGHT", "19700308T020000".into(), Some("FREQ=YEARLY;BYMONTH=3;BYDAY=2SU"), std, std + 3600);
            comp("STANDARD", "19701101T020000".into(), Some("FREQ=YEARLY;BYMONTH=11;BYDAY=1SU"), std + 3600, std);
        }
    }
    l.push("END:VTIMEZONE".into());
    Some(l)
}

/// Epoch-day of a civil date (re-exported for the parser's tests).
pub fn day_of(y: i64, m: i64, d: i64) -> i64 {
    days_from_civil(y, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eu_rules_around_the_changes() {
        let w = |m: i64, d: i64, h: u32| Wall::new(days_from_civil(2026, m, d), h * 60);
        assert_eq!(builtin_offset("Europe/Madrid", w(1, 15, 12)), Some(3600));
        assert_eq!(builtin_offset("Europe/Madrid", w(7, 15, 12)), Some(7200));
        // 2026: DST starts Sunday 29 March, ends Sunday 25 October
        assert_eq!(builtin_offset("Europe/Madrid", w(3, 28, 12)), Some(3600));
        assert_eq!(builtin_offset("Europe/Madrid", w(3, 29, 12)), Some(7200));
        assert_eq!(builtin_offset("Europe/Madrid", w(10, 24, 12)), Some(7200));
        assert_eq!(builtin_offset("Europe/Madrid", w(10, 25, 12)), Some(3600));
        assert_eq!(builtin_offset("Europe/London", w(7, 1, 12)), Some(3600));
        assert_eq!(builtin_offset("UTC", w(7, 1, 12)), Some(0));
    }

    #[test]
    fn us_rules() {
        let w = |m: i64, d: i64, h: u32| Wall::new(days_from_civil(2026, m, d), h * 60);
        // 2026: starts Sunday 8 March, ends Sunday 1 November
        assert_eq!(builtin_offset("America/New_York", w(3, 7, 12)), Some(-5 * 3600));
        assert_eq!(builtin_offset("America/New_York", w(3, 8, 12)), Some(-4 * 3600));
        assert_eq!(builtin_offset("America/New_York", w(10, 31, 12)), Some(-4 * 3600));
        assert_eq!(builtin_offset("America/New_York", w(11, 1, 12)), Some(-5 * 3600));
        assert_eq!(builtin_offset("Pacific Standard Time", w(7, 1, 12)), Some(-7 * 3600));
    }

    #[test]
    fn unknown_zones_are_unknown() {
        assert!(!known_builtin("Mars/Olympus"));
        assert_eq!(builtin_offset("Mars/Olympus", Wall::new(0, 0)), None);
        // a tzid with a path prefix (some feeds write /softwarestudio.org/Olson_20011030_5/Europe/Madrid)
        assert!(known_builtin("/softwarestudio.org/Olson_20011030_5/Europe/Madrid"));
    }

    #[test]
    fn vtimezone_rules() {
        // CET/CEST as feeds define them
        let def = TzDef {
            comps: vec![
                TzComp { start: Wall::new(days_from_civil(1970, 10, 25), 180), offset_to: 3600, rule: Some((10, -1, 6)) },
                TzComp { start: Wall::new(days_from_civil(1970, 3, 29), 120), offset_to: 7200, rule: Some((3, -1, 6)) },
            ],
        };
        let w = |m: i64, d: i64, h: u32| Wall::new(days_from_civil(2026, m, d), h * 60);
        assert_eq!(def.offset_at(w(1, 10, 9)), Some(3600));
        assert_eq!(def.offset_at(w(6, 10, 9)), Some(7200));
        assert_eq!(def.offset_at(w(12, 10, 9)), Some(3600));
        let fixed = TzDef { comps: vec![TzComp { start: Wall::new(0, 0), offset_to: -18_000, rule: None }] };
        assert_eq!(fixed.offset_at(w(6, 1, 0)), Some(-18_000));
        assert_eq!(TzDef::default().offset_at(w(6, 1, 0)), None);
    }
}

#[cfg(test)]
mod windows_names {
    use super::*;

    #[test]
    fn every_builtin_iana_zone_has_a_windows_name() {
        for z in ["Europe/Madrid", "Europe/London", "Europe/Kyiv", "America/New_York", "America/Los_Angeles", "Asia/Tokyo", "Asia/Kolkata", "UTC"] {
            assert!(known_builtin(z) && windows_name(z).is_some(), "{z}");
        }
        assert_eq!(windows_name("Romance Standard Time"), Some("Romance Standard Time"));
        assert_eq!(windows_name("Pacific/Fiji"), None);
    }
}
