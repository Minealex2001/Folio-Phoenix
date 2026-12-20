//! Recurrence as people say it: «Cada semana el jueves», «Cada 2 semanas, lunes y miércoles, hasta el
//! 31 de marzo». [`Repeat`] is what the event sheet edits; it converts to and from the `RRULE` the item
//! stores, and words itself in Spanish. Only what [`super::recur`] can expand is representable; any
//! other rule reads as `None` and is kept untouched.

use super::date::{civil_from_days, weekday, weekday_ordinal};
use folio_i18n::tr;
use super::recur::{Freq, parse_rrule};

/// How a monthly (or yearly) series picks its day.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MonthDay {
    /// The same day number as the start (`BYMONTHDAY`, or nothing).
    SameDay,
    /// The `n`-th weekday of the month (`BYDAY=2TH`; `n == -1` for the last one). Weekday Monday = 0.
    NthWeekday(i32, u32),
}

/// When a series stops.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ends {
    Never,
    /// Last day (inclusive) an occurrence may start on.
    Until(i64),
    /// This many occurrences in all.
    Count(u32),
}

/// A recurrence the sheet can show and edit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Repeat {
    pub freq: Freq,
    /// Every `interval` days/weeks/months/years (at least 1).
    pub interval: u32,
    /// Weekly: the weekdays it happens on (Monday = 0), sorted, never empty (the start's weekday by default).
    pub weekdays: Vec<u32>,
    /// Monthly and yearly.
    pub month_day: MonthDay,
    pub ends: Ends,
}

/// The quick choices of the sheet's menu, for a series starting on `start_day`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Preset {
    None,
    Daily,
    /// Every week on the start's weekday.
    Weekly,
    /// Monday to Friday.
    Weekdays,
    /// Every month on the start's day number.
    MonthlyDay,
    /// Every month on the start's n-th weekday («el segundo jueves»; the last one when it is).
    MonthlyNth,
    Yearly,
    /// Anything else the editor can represent.
    Custom(Repeat),
}

const DAY_CODES: [&str; 7] = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"];
fn ordinal_es(n: i32) -> String {
    if n == -1 { tr!("cal-repeat-ord-last") } else { tr(&format!("cal-repeat-ord-{}", n.clamp(1, 5))) }
}

fn weekday_name(wd: impl Into<i64>) -> String {
    tr(&format!("common-weekday-{}", wd.into().rem_euclid(7) + 1))
}

fn month_name(m: impl Into<i64>) -> String {
    tr(&format!("common-month-{}", m.into().clamp(1, 12)))
}

/// `a, b y c` / `a, b and c`.
fn list_es(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [head @ .., last] => tr!("cal-repeat-and", head = head.join(", "), last = last.as_str()),
    }
}

fn date_text(m: impl Into<i64>, d: impl Into<i64>) -> String {
    tr!("common-date-day-month", day = d.into(), month = month_name(m))
}

fn day_text(day: i64, start_day: i64) -> String {
    let (y, m, d) = civil_from_days(day);
    if y != civil_from_days(start_day).0 {
        tr!("common-date-day-month-year", day = d, month = month_name(m), year = y)
    } else {
        date_text(m, d)
    }
}

/// «Cada semana el jueves» and the like: the head («Cada semana») plus what follows.
fn on_weekday(head: &str, wd: impl Into<i64>) -> String {
    tr!("cal-repeat-on-weekday", head = head, weekday = weekday_name(wd))
}

impl Repeat {
    /// Read a stored rule (with or without `RRULE:`) for a series starting on `start_day`. `None` if
    /// the rule uses anything the editor cannot show (it is then kept as it is).
    pub fn from_rrule(rule: &str, start_day: i64) -> Option<Repeat> {
        let text = rule.trim();
        let text = text.strip_prefix("RRULE:").or_else(|| text.strip_prefix("rrule:")).unwrap_or(text);
        // Anything the editor would drop on writing back makes the rule "not representable".
        for part in text.split(';').filter(|p| !p.trim().is_empty()) {
            let (k, v) = part.split_once('=')?;
            match k.trim().to_ascii_uppercase().as_str() {
                "FREQ" | "INTERVAL" | "COUNT" | "UNTIL" | "BYDAY" | "BYMONTHDAY" | "BYMONTH" => {}
                "WKST" if v.trim().eq_ignore_ascii_case("MO") => {}
                _ => return None,
            }
        }
        let r = parse_rrule(text).ok()?;
        let (_, sm, sd) = civil_from_days(start_day);
        let ends = match (r.count, r.until) {
            (Some(_), Some(_)) => return None,
            (Some(0), None) => return None,
            (Some(c), None) => Ends::Count(c),
            (None, Some(u)) => Ends::Until(u),
            (None, None) => Ends::Never,
        };
        let mut weekdays = Vec::new();
        let mut month_day = MonthDay::SameDay;
        match r.freq {
            Freq::Daily => {
                if !(r.by_day.is_empty() && r.by_month_day.is_empty() && r.by_month.is_empty()) {
                    return None;
                }
            }
            Freq::Weekly => {
                if !(r.by_month_day.is_empty() && r.by_month.is_empty()) || r.by_day.iter().any(|(n, _)| *n != 0) {
                    return None;
                }
                weekdays = r.by_day.iter().map(|(_, w)| *w).collect();
                weekdays.sort_unstable();
                weekdays.dedup();
                if weekdays.is_empty() {
                    weekdays.push(weekday(start_day));
                }
                // One weekday is written without BYDAY (the start's), so another one cannot round-trip.
                if weekdays.len() == 1 && weekdays[0] != weekday(start_day) {
                    return None;
                }
            }
            Freq::Monthly => {
                if !r.by_month.is_empty() {
                    return None;
                }
                match (r.by_day.as_slice(), r.by_month_day.as_slice()) {
                    ([], []) => {}
                    ([], [d]) if *d == sd as i32 => {}
                    ([(n, wd)], []) if matches!(*n, -1 | 1..=4) => month_day = MonthDay::NthWeekday(*n, *wd),
                    _ => return None,
                }
            }
            Freq::Yearly => {
                if !r.by_day.is_empty() {
                    return None;
                }
                if !(r.by_month.is_empty() || r.by_month == [sm]) {
                    return None;
                }
                if !(r.by_month_day.is_empty() || r.by_month_day == [sd as i32]) {
                    return None;
                }
            }
        }
        Some(Repeat { freq: r.freq, interval: r.interval, weekdays, month_day, ends })
    }

    /// The rule to store (no `RRULE:` prefix). `UNTIL` as a date (`UNTIL=20270331`).
    ///
    /// The start's own weekday / day of month are implicit: a weekly rule with a single weekday writes
    /// no `BYDAY` (so «Cada semana» is `FREQ=WEEKLY`), which therefore must be the start's weekday
    /// (the sheet keeps the start on one of the chosen days).
    pub fn to_rrule(&self) -> String {
        let mut parts = vec![format!(
            "FREQ={}",
            match self.freq {
                Freq::Daily => "DAILY",
                Freq::Weekly => "WEEKLY",
                Freq::Monthly => "MONTHLY",
                Freq::Yearly => "YEARLY",
            }
        )];
        if self.interval > 1 {
            parts.push(format!("INTERVAL={}", self.interval));
        }
        match self.freq {
            Freq::Weekly if self.weekdays.len() > 1 => {
                let mut w = self.weekdays.clone();
                w.sort_unstable();
                w.dedup();
                parts.push(format!("BYDAY={}", w.iter().map(|d| DAY_CODES[*d as usize % 7]).collect::<Vec<_>>().join(",")));
            }
            Freq::Monthly | Freq::Yearly => {
                if let (Freq::Monthly, MonthDay::NthWeekday(n, wd)) = (self.freq, self.month_day) {
                    parts.push(format!("BYDAY={n}{}", DAY_CODES[wd as usize % 7]));
                }
            }
            _ => {}
        }
        match self.ends {
            Ends::Never => {}
            Ends::Until(d) => {
                let (y, m, day) = civil_from_days(d);
                parts.push(format!("UNTIL={y:04}{m:02}{day:02}"));
            }
            Ends::Count(c) => parts.push(format!("COUNT={c}")),
        }
        parts.join(";")
    }

    /// One line in the interface language, as in the mockup: «Cada 2 semanas, lunes y miércoles, hasta el
    /// 31 de marzo».
    pub fn summary(&self, start_day: i64) -> String {
        let n = self.interval.max(1);
        let (_, sm, sd) = civil_from_days(start_day);
        let mut s = match self.freq {
            Freq::Daily => tr!("cal-repeat-days", n = n),
            Freq::Weekly => {
                let mut days = self.weekdays.clone();
                days.sort_unstable();
                days.dedup();
                if days.is_empty() {
                    days.push(weekday(start_day));
                }
                if n == 1 && days == [0, 1, 2, 3, 4] {
                    tr!("cal-repeat-weekday-range")
                } else if n == 1 && days.len() == 7 {
                    tr!("cal-repeat-days", n = 1)
                } else {
                    let head = tr!("cal-repeat-weeks", n = n);
                    if days.len() == 1 {
                        on_weekday(&head, days[0])
                    } else {
                        let names: Vec<String> = days.iter().map(|d| weekday_name(*d)).collect();
                        tr!("cal-repeat-on-weekdays", head = head.as_str(), days = list_es(&names))
                    }
                }
            }
            Freq::Monthly => {
                let head = tr!("cal-repeat-months", n = n);
                match self.month_day {
                    MonthDay::SameDay => tr!("cal-repeat-month-day", head = head.as_str(), day = sd),
                    MonthDay::NthWeekday(o, wd) => {
                        tr!("cal-repeat-month-nth", head = head.as_str(), ordinal = ordinal_es(o), weekday = weekday_name(wd))
                    }
                }
            }
            Freq::Yearly => {
                let head = tr!("cal-repeat-years", n = n);
                tr!("cal-repeat-on-date", head = head.as_str(), date = date_text(sm, sd))
            }
        };
        match self.ends {
            Ends::Never => {}
            Ends::Until(d) => s = tr!("cal-repeat-until", text = s.as_str(), date = day_text(d, start_day)),
            Ends::Count(c) => s = tr!("cal-repeat-count", text = s.as_str(), count = c),
        }
        s
    }
}

impl Preset {
    /// The preset that a stored rule (or none) is, for a series starting on `start_day`.
    /// A rule the editor cannot represent gives `None`: the caller shows it as «Repetición avanzada».
    pub fn of(rule: Option<&str>, start_day: i64) -> Option<Preset> {
        let Some(rule) = rule.map(str::trim).filter(|r| !r.is_empty()) else { return Some(Preset::None) };
        let r = Repeat::from_rrule(rule, start_day)?;
        let plain = r.interval == 1 && r.ends == Ends::Never;
        let wd = weekday(start_day);
        Some(match r.freq {
            Freq::Daily if plain => Preset::Daily,
            Freq::Weekly if plain && r.weekdays == [wd] => Preset::Weekly,
            Freq::Weekly if plain && r.weekdays == [0, 1, 2, 3, 4] => Preset::Weekdays,
            Freq::Monthly if plain && r.month_day == MonthDay::SameDay => Preset::MonthlyDay,
            Freq::Monthly if plain && r.month_day == MonthDay::NthWeekday(weekday_ordinal(start_day), wd) => Preset::MonthlyNth,
            Freq::Yearly if plain => Preset::Yearly,
            _ => Preset::Custom(r),
        })
    }

    /// The menu, in order, with its labels for `start_day` («Cada semana el jueves», «Cada mes el
    /// segundo jueves», …); `Custom` is not in it (the sheet adds «Personalizada…»).
    pub fn menu(start_day: i64) -> Vec<(Preset, String)> {
        let (_, m, d) = civil_from_days(start_day);
        let wd = weekday(start_day);
        let week = tr!("cal-repeat-weeks", n = 1);
        let month = tr!("cal-repeat-months", n = 1);
        let year = tr!("cal-repeat-years", n = 1);
        vec![
            (Preset::None, tr!("cal-repeat-none")),
            (Preset::Daily, tr!("cal-repeat-days", n = 1)),
            (Preset::Weekly, on_weekday(&week, wd)),
            (Preset::Weekdays, tr!("cal-repeat-weekdays-menu")),
            (Preset::MonthlyDay, tr!("cal-repeat-month-day", head = month.as_str(), day = d)),
            (
                Preset::MonthlyNth,
                tr!("cal-repeat-month-nth", head = month.as_str(), ordinal = ordinal_es(weekday_ordinal(start_day)), weekday = weekday_name(wd)),
            ),
            (Preset::Yearly, tr!("cal-repeat-on-date", head = year.as_str(), date = date_text(m, d))),
        ]
    }

    /// The rule to store; `None` for [`Preset::None`].
    pub fn rrule(&self, start_day: i64) -> Option<String> {
        Some(match self {
            Preset::None => return None,
            Preset::Daily => "FREQ=DAILY".to_string(),
            Preset::Weekly => "FREQ=WEEKLY".to_string(),
            Preset::Weekdays => "FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR".to_string(),
            Preset::MonthlyDay => "FREQ=MONTHLY".to_string(),
            Preset::MonthlyNth => format!("FREQ=MONTHLY;BYDAY={}{}", weekday_ordinal(start_day), DAY_CODES[weekday(start_day) as usize]),
            Preset::Yearly => "FREQ=YEARLY".to_string(),
            Preset::Custom(r) => r.to_rrule(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calendar::date::days_from_civil;

    fn day(y: i64, m: i64, d: i64) -> i64 {
        days_from_civil(y, m, d)
    }
    /// Thursday 10 December 2026 (the second Thursday, not in the last week).
    fn thu() -> i64 {
        day(2026, 12, 10)
    }
    fn rt(rule: &str, start: i64) {
        let r = Repeat::from_rrule(rule, start).unwrap_or_else(|| panic!("{rule} should be representable"));
        assert_eq!(r.to_rrule(), rule, "to_rrule");
        assert_eq!(Repeat::from_rrule(&r.to_rrule(), start), Some(r));
    }

    #[test]
    fn round_trips() {
        for rule in [
            "FREQ=DAILY",
            "FREQ=DAILY;INTERVAL=3",
            "FREQ=DAILY;COUNT=10",
            "FREQ=WEEKLY",
            "FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,WE",
            "FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR",
            "FREQ=WEEKLY;UNTIL=20270331",
            "FREQ=MONTHLY",
            "FREQ=MONTHLY;INTERVAL=2;BYDAY=2TH",
            "FREQ=MONTHLY;BYDAY=-1FR;COUNT=4",
            "FREQ=YEARLY",
            "FREQ=YEARLY;INTERVAL=2;UNTIL=20301210",
        ] {
            rt(rule, thu());
        }
    }

    #[test]
    fn equivalent_spellings_normalise() {
        let s = thu();
        assert_eq!(Repeat::from_rrule("RRULE:FREQ=WEEKLY;BYDAY=TH;INTERVAL=1", s).unwrap().to_rrule(), "FREQ=WEEKLY");
        assert_eq!(Repeat::from_rrule("FREQ=MONTHLY;BYMONTHDAY=10", s).unwrap().to_rrule(), "FREQ=MONTHLY");
        assert_eq!(Repeat::from_rrule("FREQ=YEARLY;BYMONTH=12;BYMONTHDAY=10", s).unwrap().to_rrule(), "FREQ=YEARLY");
        assert_eq!(Repeat::from_rrule("FREQ=DAILY;UNTIL=20270331T000000Z", s).unwrap().ends, Ends::Until(day(2027, 3, 31)));
        assert_eq!(Repeat::from_rrule("FREQ=WEEKLY;BYDAY=FR,MO,FR", s).unwrap().weekdays, vec![0, 4]);
    }

    #[test]
    fn not_representable() {
        let s = thu();
        for rule in [
            "FREQ=DAILY;BYDAY=MO",
            "FREQ=WEEKLY;BYDAY=2MO",
            "FREQ=WEEKLY;BYDAY=MO", // a lone weekday that is not the start's
            "FREQ=WEEKLY;BYMONTH=3",
            "FREQ=MONTHLY;BYMONTHDAY=11",
            "FREQ=MONTHLY;BYMONTHDAY=10,20",
            "FREQ=MONTHLY;BYDAY=MO", // no ordinal
            "FREQ=MONTHLY;BYDAY=2TH,3TH",
            "FREQ=MONTHLY;BYDAY=-2TH",
            "FREQ=YEARLY;BYMONTH=3",
            "FREQ=YEARLY;BYDAY=TH",
            "FREQ=DAILY;COUNT=3;UNTIL=20270101",
            "FREQ=DAILY;COUNT=0",
            "FREQ=MONTHLY;BYSETPOS=1;BYDAY=MO",
            "FREQ=HOURLY",
            "FREQ=DAILY;WKST=SU",
            "FREQ=DAILY;X-FOO=1",
            "INTERVAL=2",
            "",
        ] {
            assert_eq!(Repeat::from_rrule(rule, s), None, "{rule}");
        }
    }

    #[test]
    fn summaries_in_spanish() {
        let s = thu();
        let sum = |rule: &str| Repeat::from_rrule(rule, s).unwrap().summary(s);
        assert_eq!(sum("FREQ=DAILY"), "Cada día");
        assert_eq!(sum("FREQ=DAILY;INTERVAL=3"), "Cada 3 días");
        assert_eq!(sum("FREQ=WEEKLY"), "Cada semana el jueves");
        assert_eq!(sum("FREQ=WEEKLY;BYDAY=MO,WE,TH"), "Cada semana, lunes, miércoles y jueves");
        assert_eq!(sum("FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,WE,TH"), "Cada 2 semanas, lunes, miércoles y jueves");
        assert_eq!(sum("FREQ=WEEKLY;BYDAY=MO,TH"), "Cada semana, lunes y jueves");
        assert_eq!(sum("FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR"), "De lunes a viernes");
        assert_eq!(sum("FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR,SA,SU"), "Cada día");
        assert_eq!(sum("FREQ=MONTHLY"), "Cada mes el día 10");
        assert_eq!(sum("FREQ=MONTHLY;INTERVAL=2"), "Cada 2 meses el día 10");
        assert_eq!(sum("FREQ=MONTHLY;BYDAY=2TH"), "Cada mes el segundo jueves");
        assert_eq!(sum("FREQ=MONTHLY;BYDAY=-1FR"), "Cada mes el último viernes");
        assert_eq!(sum("FREQ=YEARLY"), "Cada año el 10 de diciembre");
        assert_eq!(sum("FREQ=DAILY;UNTIL=20261231"), "Cada día, hasta el 31 de diciembre");
        assert_eq!(sum("FREQ=DAILY;UNTIL=20270331"), "Cada día, hasta el 31 de marzo de 2027");
        assert_eq!(sum("FREQ=DAILY;COUNT=10"), "Cada día, 10 veces");
        assert_eq!(sum("FREQ=WEEKLY;COUNT=1"), "Cada semana el jueves, 1 vez");
        assert_eq!(sum("FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,WE;UNTIL=20270331"), "Cada 2 semanas, lunes y miércoles, hasta el 31 de marzo de 2027");
    }

    #[test]
    fn menu_labels() {
        let labels: Vec<String> = Preset::menu(thu()).into_iter().map(|(_, l)| l).collect();
        assert_eq!(
            labels,
            [
                "No se repite",
                "Cada día",
                "Cada semana el jueves",
                "Días laborables (lun–vie)",
                "Cada mes el día 10",
                "Cada mes el segundo jueves",
                "Cada año el 10 de diciembre"
            ]
        );
        // 31 December 2026 is a Thursday in the last week; 1 January 2026 the first Thursday.
        let last: Vec<String> = Preset::menu(day(2026, 12, 31)).into_iter().map(|(_, l)| l).collect();
        assert_eq!(last[5], "Cada mes el último jueves");
        assert_eq!(Preset::menu(day(2026, 1, 1))[5].1, "Cada mes el primer jueves");
    }

    #[test]
    fn presets_are_recognised_and_written() {
        for start in [thu(), day(2026, 12, 31), day(2026, 1, 1), day(2024, 2, 29)] {
            for (p, _) in Preset::menu(start) {
                let rule = p.rrule(start);
                assert_eq!(rule.is_none(), p == Preset::None);
                assert_eq!(Preset::of(rule.as_deref(), start), Some(p.clone()), "{p:?} {rule:?} {start}");
            }
        }
        let s = thu();
        assert_eq!(Preset::Weekly.rrule(s).as_deref(), Some("FREQ=WEEKLY"));
        assert_eq!(Preset::MonthlyNth.rrule(s).as_deref(), Some("FREQ=MONTHLY;BYDAY=2TH"));
        assert_eq!(Preset::of(Some("FREQ=WEEKLY;BYDAY=TH"), s), Some(Preset::Weekly));
        assert_eq!(Preset::of(Some(""), s), Some(Preset::None));
        let custom = Preset::of(Some("FREQ=DAILY;COUNT=3"), s).unwrap();
        assert!(matches!(&custom, Preset::Custom(r) if r.ends == Ends::Count(3)));
        assert_eq!(custom.rrule(s).as_deref(), Some("FREQ=DAILY;COUNT=3"));
        assert!(matches!(Preset::of(Some("FREQ=WEEKLY;INTERVAL=2"), s), Some(Preset::Custom(_))));
        assert_eq!(Preset::of(Some("FREQ=MONTHLY;BYSETPOS=1;BYDAY=MO"), s), None);
    }

    #[test]
    fn rules_expand_the_way_they_read() {
        use crate::calendar::{ItemData, Wall, When, expand};
        let s = thu();
        for rule in ["FREQ=WEEKLY", "FREQ=MONTHLY;BYDAY=2TH", "FREQ=MONTHLY"] {
            let mut d = ItemData::new("x", When::Floating(Wall::new(s, 600)), None);
            d.rrule = Some(rule.into());
            let n = expand(&d, s, s + 90, &|_| 0).len();
            assert!(n >= 3, "{rule}");
        }
    }
}
