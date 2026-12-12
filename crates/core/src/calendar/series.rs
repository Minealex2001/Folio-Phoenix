//! Changing one occurrence of a recurring series: only this one, this and the following ones, or all
//! of them. Pure functions over [`ItemData`]; the caller stores what they return.

use super::date::{civil_from_days, weekday, weekday_ordinal};
use super::model::{ItemData, Wall, When};
use super::recur::{occurrences, parse_rrule};

/// Which part of a series a change applies to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Scope {
    /// Only the occurrence acted on: it leaves the series (an `EXDATE`) and becomes its own event.
    One,
    /// That occurrence and every later one: the series ends the day before, and a new series starts there.
    Following,
    /// The whole series.
    All,
}

/// What to store after a change to a series.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeriesEdit {
    /// The series as it must be stored; `None`: delete it (nothing of it is left).
    pub master: Option<ItemData>,
    /// A new event to create (the detached occurrence, or the new series from that day on); `None`: nothing.
    pub extra: Option<ItemData>,
}

/// A moment of the same kind as `like` (a date, a floating time or an instant) at the local `wall` time.
fn when_like(like: When, wall: Wall, offset_at: &dyn Fn(i64) -> i64) -> When {
    match like {
        When::Date(_) => When::Date(wall.day),
        When::Floating(_) => When::Floating(wall),
        When::Instant(_) => {
            let ms = wall.to_ms();
            let guess = ms - offset_at(ms);
            When::Instant(ms - offset_at(guess))
        }
    }
}

fn shift_when(w: When, days: i64, offset_at: &dyn Fn(i64) -> i64) -> When {
    let wall = w.to_wall(offset_at);
    when_like(w, Wall { day: wall.day + days, min: wall.min }, offset_at)
}

fn parts_of(rule: &str) -> Vec<(String, String)> {
    let r = rule.trim();
    let r = r.strip_prefix("RRULE:").or_else(|| r.strip_prefix("rrule:")).unwrap_or(r);
    r.split(';')
        .filter(|p| !p.trim().is_empty())
        .map(|p| match p.split_once('=') {
            Some((k, v)) => (k.trim().to_ascii_uppercase(), v.trim().to_string()),
            None => (p.trim().to_string(), String::new()),
        })
        .collect()
}

fn join_parts(parts: &[(String, String)]) -> String {
    parts.iter().map(|(k, v)| if v.is_empty() { k.clone() } else { format!("{k}={v}") }).collect::<Vec<_>>().join(";")
}

fn count_of(rule: &str) -> Option<u32> {
    parts_of(rule).iter().find(|(k, _)| k == "COUNT").and_then(|(_, v)| v.parse().ok())
}

fn has_end(rule: &str) -> bool {
    parts_of(rule).iter().any(|(k, _)| k == "COUNT" || k == "UNTIL")
}

enum End {
    Count(u32),
    Until(i64),
}

/// The rule with its `COUNT`/`UNTIL` replaced by `end`.
fn with_end(rule: &str, end: End) -> String {
    let mut p: Vec<_> = parts_of(rule).into_iter().filter(|(k, _)| k != "COUNT" && k != "UNTIL").collect();
    p.push(match end {
        End::Count(c) => ("COUNT".into(), c.to_string()),
        End::Until(d) => {
            let (y, m, day) = civil_from_days(d);
            ("UNTIL".into(), format!("{y:04}{m:02}{day:02}"))
        }
    });
    join_parts(&p)
}

/// The rule of a series that moves from starting on `old_day` to starting on `new_day`: weekdays move
/// with it, an ordinal weekday («2TH») is recomputed for the new start, and a day of month or month
/// that was the start's follows it.
fn shift_rule(rule: &str, old_day: i64, new_day: i64) -> String {
    if old_day == new_day {
        return rule.to_string();
    }
    let delta = new_day - old_day;
    let (_, om, od) = civil_from_days(old_day);
    let (_, nm, nd) = civil_from_days(new_day);
    let mut p = parts_of(rule);
    let monthly_like = p.iter().any(|(k, v)| k == "FREQ" && (v.eq_ignore_ascii_case("MONTHLY") || v.eq_ignore_ascii_case("YEARLY")));
    for (k, v) in p.iter_mut() {
        match k.as_str() {
            "BYDAY" => {
                let toks: Vec<String> = v
                    .split(',')
                    .map(|t| {
                        let t = t.trim().to_ascii_uppercase();
                        let (num, code) = t.split_at(t.len().saturating_sub(2));
                        let Some(wd) = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"].iter().position(|c| *c == code) else { return t };
                        let ord: i32 = if num.is_empty() { 0 } else { num.parse().unwrap_or(0) };
                        let codes = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"];
                        if ord != 0 && monthly_like {
                            let last = weekday_ordinal(new_day) == -1;
                            let n = if ord == -1 && last { -1 } else { (nd as i32 - 1) / 7 + 1 };
                            format!("{n}{}", codes[weekday(new_day) as usize])
                        } else {
                            format!("{num}{}", codes[(wd as i64 + delta).rem_euclid(7) as usize])
                        }
                    })
                    .collect();
                *v = toks.join(",");
            }
            "BYMONTHDAY" if v.trim() == od.to_string() => *v = nd.to_string(),
            "BYMONTH" if v.trim() == om.to_string() => *v = nm.to_string(),
            _ => {}
        }
    }
    join_parts(&p)
}

fn strip_prefix_rule(rule: &str) -> String {
    join_parts(&parts_of(rule))
}

fn same_rule(a: &Option<String>, b: &Option<String>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => strip_prefix_rule(a) == strip_prefix_rule(b),
        _ => false,
    }
}

/// How many occurrences of the series come before `day` (the `COUNT` of what stays behind).
fn occurrences_before(master: &ItemData, start: Wall, day: i64) -> u32 {
    let Some(rule) = master.rrule.as_deref().and_then(|r| parse_rrule(r).ok()) else { return 1 };
    (occurrences(&rule, start, start.day, day, &[]).len() as u32).max(1)
}

fn add_exdate(d: &mut ItemData, occ_start: Wall, offset_at: &dyn Fn(i64) -> i64) {
    if !d.exdates.iter().any(|e| e.to_wall(offset_at).day == occ_start.day) {
        d.exdates.push(when_like(d.start, occ_start, offset_at));
    }
}

/// The series cut so it ends the day before `occ_start`.
fn cut_before(master: &ItemData, start: Wall, occ_start: Wall, offset_at: &dyn Fn(i64) -> i64) -> ItemData {
    let mut m = master.clone();
    let rule = master.rrule.as_deref().unwrap_or("");
    let end = if count_of(rule).is_some() { End::Count(occurrences_before(master, start, occ_start.day)) } else { End::Until(occ_start.day - 1) };
    m.rrule = Some(with_end(rule, end));
    m.exdates.retain(|e| e.to_wall(offset_at).day < occ_start.day);
    m
}

fn is_first(master: &ItemData, occ_start: Wall, offset_at: &dyn Fn(i64) -> i64) -> bool {
    occ_start.day <= master.start.to_wall(offset_at).day
}

/// Apply `changed` (the occurrence that originally started at `occ_start`, as it must now be: moved,
/// resized, retitled, with another rule…) to the series `master` with `scope`. With `Scope::All`, a move
/// shifts the whole series by the same amount (and its weekdays with it) and other fields replace the
/// series' own. `offset_at` as in [`super::expand`].
pub fn edit_occurrence(master: &ItemData, occ_start: Wall, changed: &ItemData, scope: Scope, offset_at: &dyn Fn(i64) -> i64) -> SeriesEdit {
    // Something that does not repeat has nothing to split.
    let scope = if master.rrule.is_none() { Scope::All } else { scope };
    match scope {
        Scope::One => {
            let mut m = master.clone();
            add_exdate(&mut m, occ_start, offset_at);
            let mut extra = changed.clone();
            extra.rrule = None;
            extra.exdates.clear();
            SeriesEdit { master: Some(m), extra: Some(extra) }
        }
        Scope::Following if !is_first(master, occ_start, offset_at) => {
            let start = master.start.to_wall(offset_at);
            let old_rule = master.rrule.as_deref().unwrap_or("");
            let cut = cut_before(master, start, occ_start, offset_at);
            let moved_by = changed.start.to_wall(offset_at).day - occ_start.day;
            let mut extra = changed.clone();
            // Unchanged rule: it follows a move of the start. A rule edited by the user is taken as it is.
            let untouched = same_rule(&changed.rrule, &master.rrule);
            if untouched {
                extra.rrule = changed.rrule.as_deref().map(|r| shift_rule(r, occ_start.day, occ_start.day + moved_by));
            }
            if let (Some(total), Some(rule)) = (count_of(old_rule), extra.rrule.clone()) {
                if untouched || !has_end(&rule) {
                    let left = total.saturating_sub(occurrences_before(master, start, occ_start.day)).max(1);
                    extra.rrule = Some(with_end(&rule, End::Count(left)));
                }
            }
            extra.exdates = master.exdates.iter().filter(|e| e.to_wall(offset_at).day >= occ_start.day).map(|e| shift_when(*e, moved_by, offset_at)).collect();
            if extra.rrule.is_none() {
                extra.exdates.clear();
            }
            SeriesEdit { master: Some(cut), extra: Some(extra) }
        }
        Scope::Following | Scope::All => {
            let mw = master.start.to_wall(offset_at);
            let cw = changed.start.to_wall(offset_at);
            let day_delta = cw.day - occ_start.day;
            let new_wall = Wall { day: mw.day + day_delta, min: cw.min };
            let start = when_like(changed.start, new_wall, offset_at);
            let end = changed.end.map(|e| {
                let ew = e.to_wall(offset_at);
                if changed.start.is_date() {
                    when_like(e, Wall { day: new_wall.day + (ew.day - cw.day).max(1), min: 0 }, offset_at)
                } else {
                    when_like(e, new_wall.plus_minutes(ew.minutes_since(cw).max(0)), offset_at)
                }
            });
            let mut m = changed.clone();
            m.start = start;
            m.end = end;
            if same_rule(&changed.rrule, &master.rrule) {
                m.rrule = master.rrule.as_deref().map(|r| shift_rule(r, mw.day, new_wall.day));
            }
            m.exdates = if m.rrule.is_some() { master.exdates.iter().map(|e| shift_when(*e, day_delta, offset_at)).collect() } else { Vec::new() };
            SeriesEdit { master: Some(m), extra: None }
        }
    }
}

/// Remove the occurrence that started at `occ_start` with `scope`.
pub fn delete_occurrence(master: &ItemData, occ_start: Wall, scope: Scope, offset_at: &dyn Fn(i64) -> i64) -> SeriesEdit {
    if master.rrule.is_none() {
        return SeriesEdit { master: None, extra: None };
    }
    match scope {
        Scope::One => {
            let mut m = master.clone();
            add_exdate(&mut m, occ_start, offset_at);
            SeriesEdit { master: Some(m), extra: None }
        }
        Scope::Following if !is_first(master, occ_start, offset_at) => {
            let start = master.start.to_wall(offset_at);
            SeriesEdit { master: Some(cut_before(master, start, occ_start, offset_at)), extra: None }
        }
        Scope::Following | Scope::All => SeriesEdit { master: None, extra: None },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calendar::date::days_from_civil;
    use crate::calendar::expand::expand;
    use crate::calendar::model::utc_ms;

    const OFF: &dyn Fn(i64) -> i64 = &|_| 0;

    fn day(m: i64, d: i64) -> i64 {
        days_from_civil(2026, m, d)
    }
    fn timed(title: &str, d: i64, from: u32, to: u32, rule: &str) -> ItemData {
        let mut i = ItemData::new(title, When::Floating(Wall::new(d, from)), Some(When::Floating(Wall::new(d, to))));
        i.rrule = Some(rule.into());
        i
    }
    fn all_day(title: &str, d: i64, rule: &str) -> ItemData {
        let mut i = ItemData::new(title, When::Date(d), Some(When::Date(d + 1)));
        i.rrule = Some(rule.into());
        i
    }
    /// Every occurrence of the given items in 2026-2027 as (days since 1 Dec 2026, start minute, length in minutes).
    fn shape(items: &[&ItemData], off: &dyn Fn(i64) -> i64) -> Vec<(i64, u32, i64)> {
        let mut v: Vec<_> = items
            .iter()
            .flat_map(|i| expand(i, day(1, 1), day(1, 1) + 800, off))
            .map(|o| (o.start.day - day(12, 1), o.start.min, o.end.minutes_since(o.start)))
            .collect();
        v.sort_unstable();
        v
    }
    fn edit_shape(e: &SeriesEdit, off: &dyn Fn(i64) -> i64) -> Vec<(i64, u32, i64)> {
        let items: Vec<&ItemData> = e.master.iter().chain(e.extra.iter()).collect();
        shape(&items, off)
    }
    fn with(m: &ItemData, f: impl FnOnce(&mut ItemData)) -> ItemData {
        let mut c = m.clone();
        f(&mut c);
        c
    }
    fn wall(d: i64, min: u32) -> Wall {
        Wall::new(d, min)
    }
    /// The occurrence of `m` on day `d` as `changed` for [`edit_occurrence`], then altered by `f`.
    fn at_day(m: &ItemData, d: i64, f: impl FnOnce(&mut ItemData)) -> ItemData {
        let shift = d - m.start.to_wall(OFF).day;
        let mut c = m.clone();
        c.start = shift_when(m.start, shift, OFF);
        c.end = m.end.map(|e| shift_when(e, shift, OFF));
        f(&mut c);
        c
    }

    // ---- DAILY, COUNT=6, 09:00-10:00 from 1 December ----

    fn daily() -> ItemData {
        timed("Diario", day(12, 1), 540, 600, "FREQ=DAILY;COUNT=6")
    }
    fn plain() -> Vec<(i64, u32, i64)> {
        (0..6).map(|i| (i, 540, 60)).collect()
    }
    fn moved(m: &ItemData, _unused: i64, d: i64, from: u32, to: u32) -> ItemData {
        with(m, |c| {
            c.start = When::Floating(wall(d, from));
            c.end = Some(When::Floating(wall(d, to)));
        })
    }

    #[test]
    fn daily_one() {
        let m = daily();
        let occ = wall(day(12, 3), 540);
        // move
        let e = edit_occurrence(&m, occ, &moved(&m, 0, day(12, 3), 840, 900), Scope::One, OFF);
        assert_eq!(edit_shape(&e, OFF), vec![(0, 540, 60), (1, 540, 60), (2, 840, 60), (3, 540, 60), (4, 540, 60), (5, 540, 60)]);
        let x = e.extra.unwrap();
        assert!(x.rrule.is_none() && x.exdates.is_empty());
        assert_eq!(e.master.unwrap().exdates, vec![When::Floating(occ)]);
        // stretch
        let e = edit_occurrence(&m, occ, &moved(&m, 0, day(12, 3), 540, 660), Scope::One, OFF);
        let mut want = plain();
        want[2] = (2, 540, 120);
        assert_eq!(edit_shape(&e, OFF), want);
        // rename
        let e = edit_occurrence(&m, occ, &at_day(&m, day(12, 3), |c| c.title = "Otro".into()), Scope::One, OFF);
        assert_eq!(edit_shape(&e, OFF), plain());
        assert_eq!(e.extra.unwrap().title, "Otro");
        assert_eq!(e.master.unwrap().title, "Diario");
        // delete
        let e = delete_occurrence(&m, occ, Scope::One, OFF);
        let mut want = plain();
        want.remove(2);
        assert_eq!(edit_shape(&e, OFF), want);
        assert!(e.extra.is_none());
    }

    #[test]
    fn daily_following() {
        let m = daily();
        let occ = wall(day(12, 4), 540);
        // move one day later and an hour later: 1,2,3 stay; 5,6,7 at 10:00
        let e = edit_occurrence(&m, occ, &moved(&m, 0, day(12, 5), 600, 660), Scope::Following, OFF);
        assert_eq!(edit_shape(&e, OFF), vec![(0, 540, 60), (1, 540, 60), (2, 540, 60), (4, 600, 60), (5, 600, 60), (6, 600, 60)]);
        assert_eq!(e.master.as_ref().unwrap().rrule.as_deref(), Some("FREQ=DAILY;COUNT=3"));
        assert_eq!(e.extra.as_ref().unwrap().rrule.as_deref(), Some("FREQ=DAILY;COUNT=3"));
        // stretch
        let e = edit_occurrence(&m, occ, &moved(&m, 0, day(12, 4), 540, 720), Scope::Following, OFF);
        assert_eq!(edit_shape(&e, OFF), vec![(0, 540, 60), (1, 540, 60), (2, 540, 60), (3, 540, 180), (4, 540, 180), (5, 540, 180)]);
        // rename
        let e = edit_occurrence(&m, occ, &at_day(&m, day(12, 4), |c| c.title = "Nuevo".into()), Scope::Following, OFF);
        assert_eq!(edit_shape(&e, OFF), plain());
        assert_eq!(e.master.unwrap().title, "Diario");
        assert_eq!(e.extra.unwrap().title, "Nuevo");
        // delete
        let e = delete_occurrence(&m, occ, Scope::Following, OFF);
        assert_eq!(edit_shape(&e, OFF), vec![(0, 540, 60), (1, 540, 60), (2, 540, 60)]);
        assert!(e.extra.is_none());
        // the user changes the rule itself (never ends): that rule is used as it is
        let e = edit_occurrence(&m, occ, &at_day(&m, day(12, 4), |c| c.rrule = Some("FREQ=DAILY;INTERVAL=2;COUNT=2".into())), Scope::Following, OFF);
        assert_eq!(edit_shape(&e, OFF), vec![(0, 540, 60), (1, 540, 60), (2, 540, 60), (3, 540, 60), (5, 540, 60)]);
    }

    #[test]
    fn following_on_the_first_occurrence_is_all() {
        let m = daily();
        let occ = wall(day(12, 1), 540);
        let c = moved(&m, 0, day(12, 2), 540, 600);
        assert_eq!(edit_occurrence(&m, occ, &c, Scope::Following, OFF), edit_occurrence(&m, occ, &c, Scope::All, OFF));
        assert_eq!(delete_occurrence(&m, occ, Scope::Following, OFF), delete_occurrence(&m, occ, Scope::All, OFF));
        assert_eq!(delete_occurrence(&m, occ, Scope::Following, OFF).master, None);
    }

    #[test]
    fn daily_all() {
        let m = daily();
        let occ = wall(day(12, 3), 540);
        // move a middle occurrence one day later: the whole series shifts
        let e = edit_occurrence(&m, occ, &moved(&m, 0, day(12, 4), 540, 600), Scope::All, OFF);
        assert_eq!(edit_shape(&e, OFF), (1..7).map(|i| (i, 540, 60)).collect::<Vec<_>>());
        assert!(e.extra.is_none());
        // change the time
        let e = edit_occurrence(&m, occ, &moved(&m, 0, day(12, 3), 480, 570), Scope::All, OFF);
        assert_eq!(edit_shape(&e, OFF), (0..6).map(|i| (i, 480, 90)).collect::<Vec<_>>());
        // stretch
        let e = edit_occurrence(&m, occ, &moved(&m, 0, day(12, 3), 540, 660), Scope::All, OFF);
        assert_eq!(edit_shape(&e, OFF), (0..6).map(|i| (i, 540, 120)).collect::<Vec<_>>());
        // rename keeps everything else; alarms and place come from `changed`
        let c = at_day(&m, day(12, 3), |c| {
            c.title = "Nuevo".into();
            c.alarms = vec![10];
            c.location = "Sala".into();
        });
        let e = edit_occurrence(&m, occ, &c, Scope::All, OFF);
        assert_eq!(edit_shape(&e, OFF), plain());
        let mm = e.master.unwrap();
        assert_eq!((mm.title.as_str(), mm.alarms.clone(), mm.location.as_str()), ("Nuevo", vec![10], "Sala"));
        // delete
        let e = delete_occurrence(&m, occ, Scope::All, OFF);
        assert_eq!((e.master, e.extra), (None, None));
    }

    #[test]
    fn all_keeps_and_moves_exdates() {
        let mut m = daily();
        m.exdates = vec![When::Floating(wall(day(12, 3), 540))];
        let e = edit_occurrence(&m, wall(day(12, 2), 540), &moved(&m, 0, day(12, 3), 540, 600), Scope::All, OFF);
        assert_eq!(edit_shape(&e, OFF), vec![(1, 540, 60), (2, 540, 60), (4, 540, 60), (5, 540, 60), (6, 540, 60)]);
        assert_eq!(e.master.unwrap().exdates, vec![When::Floating(wall(day(12, 4), 540))]);
    }

    #[test]
    fn following_splits_exdates_around_the_cut() {
        let mut m = timed("D", day(12, 1), 540, 600, "FREQ=DAILY");
        m.exdates = vec![When::Floating(wall(day(12, 2), 540)), When::Floating(wall(day(12, 8), 540))];
        let e = edit_occurrence(&m, wall(day(12, 5), 540), &at_day(&m, day(12, 5), |c| c.title = "N".into()), Scope::Following, OFF);
        assert_eq!(e.master.as_ref().unwrap().exdates, vec![When::Floating(wall(day(12, 2), 540))]);
        assert_eq!(e.extra.as_ref().unwrap().exdates, vec![When::Floating(wall(day(12, 8), 540))]);
        assert_eq!(e.master.as_ref().unwrap().rrule.as_deref(), Some("FREQ=DAILY;UNTIL=20261204"));
        let got = shape(&[&m], OFF).into_iter().filter(|o| o.0 < 20).collect::<Vec<_>>();
        let after = edit_shape(&e, OFF).into_iter().filter(|o| o.0 < 20).collect::<Vec<_>>();
        assert_eq!(got, after);
    }

    // ---- WEEKLY, Monday and Wednesday, 6 occurrences from Monday 7 December ----

    fn weekly() -> ItemData {
        timed("Semanal", day(12, 7), 600, 660, "FREQ=WEEKLY;BYDAY=MO,WE;COUNT=6")
    }
    fn at(days: &[i64], min: u32, len: i64) -> Vec<(i64, u32, i64)> {
        days.iter().map(|d| (*d, min, len)).collect()
    }

    #[test]
    fn weekly_all_move_shifts_weekdays() {
        let m = weekly();
        // Mon 7, Wed 9, Mon 14, Wed 16, Mon 21, Wed 23 => offsets from 1 Dec: 6, 8, 13, 15, 20, 22
        assert_eq!(shape(&[&m], OFF), at(&[6, 8, 13, 15, 20, 22], 600, 60));
        let e = edit_occurrence(&m, wall(day(12, 14), 600), &moved(&m, 0, day(12, 15), 600, 660), Scope::All, OFF);
        assert_eq!(edit_shape(&e, OFF), at(&[7, 9, 14, 16, 21, 23], 600, 60));
        assert_eq!(e.master.unwrap().rrule.as_deref(), Some("FREQ=WEEKLY;BYDAY=TU,TH;COUNT=6"));
        // two days back from a Wednesday: Mon,Wed -> Sat,Mon (new start is the Saturday before)
        let e = edit_occurrence(&m, wall(day(12, 9), 600), &moved(&m, 0, day(12, 7), 600, 660), Scope::All, OFF);
        assert_eq!(e.master.as_ref().unwrap().start, When::Floating(wall(day(12, 5), 600)));
        assert_eq!(e.master.unwrap().rrule.as_deref(), Some("FREQ=WEEKLY;BYDAY=SA,MO;COUNT=6"));
    }

    #[test]
    fn weekly_all_other_changes() {
        let m = weekly();
        let occ = wall(day(12, 16), 600);
        let e = edit_occurrence(&m, occ, &moved(&m, 0, day(12, 16), 600, 720), Scope::All, OFF);
        assert_eq!(edit_shape(&e, OFF), at(&[6, 8, 13, 15, 20, 22], 600, 120));
        let e = edit_occurrence(&m, occ, &at_day(&m, day(12, 16), |c| c.rrule = Some("FREQ=WEEKLY;BYDAY=MO,WE;COUNT=2".into())), Scope::All, OFF);
        assert_eq!(edit_shape(&e, OFF), at(&[6, 8], 600, 60));
    }

    #[test]
    fn weekly_one_and_following() {
        let m = weekly();
        let occ = wall(day(12, 16), 600);
        let e = delete_occurrence(&m, occ, Scope::One, OFF);
        assert_eq!(edit_shape(&e, OFF), at(&[6, 8, 13, 20, 22], 600, 60));
        let e = edit_occurrence(&m, occ, &moved(&m, 0, day(12, 18), 840, 900), Scope::One, OFF);
        let mut want = at(&[6, 8, 13, 20, 22], 600, 60);
        want.push((17, 840, 60));
        want.sort_unstable();
        assert_eq!(edit_shape(&e, OFF), want);
        // from Wed 16: master keeps 7, 9, 14 (COUNT 3); the new series is the old tail moved a day: 17, 22, 24
        let e = edit_occurrence(&m, occ, &moved(&m, 0, day(12, 17), 600, 660), Scope::Following, OFF);
        assert_eq!(edit_shape(&e, OFF), at(&[6, 8, 13, 16, 21, 23], 600, 60));
        assert_eq!(e.master.as_ref().unwrap().rrule.as_deref(), Some("FREQ=WEEKLY;BYDAY=MO,WE;COUNT=3"));
        assert_eq!(e.extra.as_ref().unwrap().rrule.as_deref(), Some("FREQ=WEEKLY;BYDAY=TU,TH;COUNT=3"));
        // ... and the same cut without moving
        let e = edit_occurrence(&m, occ, &at_day(&m, day(12, 16), |c| c.title = "x".into()), Scope::Following, OFF);
        assert_eq!(edit_shape(&e, OFF), at(&[6, 8, 13, 15, 20, 22], 600, 60));
        let e = delete_occurrence(&m, occ, Scope::Following, OFF);
        assert_eq!(edit_shape(&e, OFF), at(&[6, 8, 13], 600, 60));
    }

    // ---- MONTHLY, second Thursday, all day, 4 occurrences from Thursday 10 December ----

    fn monthly() -> ItemData {
        all_day("Mensual", day(12, 10), "FREQ=MONTHLY;BYDAY=2TH;COUNT=4")
    }
    fn dshape(e: &SeriesEdit) -> Vec<(i64, u32, i64)> {
        edit_shape(e, OFF).into_iter().map(|(d, m, l)| (d + day(12, 1) - day(12, 10), m, l)).collect()
    }
    fn dates(v: &[(i64, u32, i64)]) -> Vec<(i64, u32)> {
        v.iter().map(|(d, _, _)| civil_from_days(d + day(12, 10)).1).zip(v.iter().map(|(d, _, _)| civil_from_days(d + day(12, 10)).2)).map(|(m, d)| (i64::from(m), d)).collect()
    }

    #[test]
    fn monthly_nth() {
        let m = monthly();
        let jan14 = days_from_civil(2027, 1, 14);
        let feb11 = days_from_civil(2027, 2, 11);
        let all = |e: &SeriesEdit| dates(&dshape(e));
        // One: delete January
        let e = delete_occurrence(&m, wall(jan14, 0), Scope::One, OFF);
        assert_eq!(all(&e), vec![(12, 10), (2, 11), (3, 11)]);
        assert_eq!(e.master.unwrap().exdates, vec![When::Date(jan14)]);
        // One: move January's to the 15th
        let c = at_day(&m, jan14, |c| {
            c.start = When::Date(jan14 + 1);
            c.end = Some(When::Date(jan14 + 2));
        });
        let e = edit_occurrence(&m, wall(jan14, 0), &c, Scope::One, OFF);
        assert_eq!(all(&e), vec![(12, 10), (1, 15), (2, 11), (3, 11)]);
        // Following from February: renamed, count split 2 + 2
        let e = edit_occurrence(&m, wall(feb11, 0), &at_day(&m, feb11, |c| c.title = "Otro".into()), Scope::Following, OFF);
        assert_eq!(all(&e), vec![(12, 10), (1, 14), (2, 11), (3, 11)]);
        assert_eq!(e.master.as_ref().unwrap().rrule.as_deref(), Some("FREQ=MONTHLY;BYDAY=2TH;COUNT=2"));
        assert_eq!(e.extra.as_ref().unwrap().rrule.as_deref(), Some("FREQ=MONTHLY;BYDAY=2TH;COUNT=2"));
        assert_eq!(e.extra.unwrap().start, When::Date(feb11));
        // Following delete
        let e = delete_occurrence(&m, wall(feb11, 0), Scope::Following, OFF);
        assert_eq!(all(&e), vec![(12, 10), (1, 14)]);
        // All: one day later -> second Friday
        let c = at_day(&m, day(12, 10), |c| {
            c.start = When::Date(day(12, 11));
            c.end = Some(When::Date(day(12, 12)));
        });
        let e = edit_occurrence(&m, wall(day(12, 10), 0), &c, Scope::All, OFF);
        assert_eq!(all(&e), vec![(12, 11), (1, 8), (2, 12), (3, 12)]);
        assert_eq!(e.master.unwrap().rrule.as_deref(), Some("FREQ=MONTHLY;BYDAY=2FR;COUNT=4"));
        // All: stretch to two days
        let c = at_day(&m, feb11, |c| c.end = Some(When::Date(feb11 + 2)));
        let e = edit_occurrence(&m, wall(feb11, 0), &c, Scope::All, OFF);
        assert!(dshape(&e).iter().all(|o| o.2 == 2 * 1440));
        // All: a week later keeps the weekday but is the third one
        let c = at_day(&m, day(12, 10), |c| {
            c.start = When::Date(day(12, 17));
            c.end = Some(When::Date(day(12, 18)));
        });
        let e = edit_occurrence(&m, wall(day(12, 10), 0), &c, Scope::All, OFF);
        assert_eq!(e.master.unwrap().rrule.as_deref(), Some("FREQ=MONTHLY;BYDAY=3TH;COUNT=4"));
    }

    #[test]
    fn until_series_and_all_day_following() {
        let m = all_day("Hasta", day(12, 1), "FREQ=DAILY;UNTIL=20261210");
        let e = edit_occurrence(&m, wall(day(12, 6), 0), &at_day(&m, day(12, 6), |c| c.title = "N".into()), Scope::Following, OFF);
        assert_eq!(e.master.as_ref().unwrap().rrule.as_deref(), Some("FREQ=DAILY;UNTIL=20261205"));
        assert_eq!(e.extra.as_ref().unwrap().rrule.as_deref(), Some("FREQ=DAILY;UNTIL=20261210"));
        let n = |e: &SeriesEdit| edit_shape(e, OFF).len();
        assert_eq!(n(&e), 10);
    }

    #[test]
    fn instants_use_the_offset_for_exdates() {
        let off: &dyn Fn(i64) -> i64 = &|_| 2 * 3_600_000;
        let start = utc_ms(2026, 12, 1, 8, 0); // 10:00 local
        let mut m = ItemData::new("x", When::Instant(start), Some(When::Instant(start + 3_600_000)));
        m.rrule = Some("FREQ=DAILY;COUNT=4".into());
        let e = delete_occurrence(&m, wall(day(12, 3), 600), Scope::One, off);
        assert_eq!(e.master.as_ref().unwrap().exdates, vec![When::Instant(utc_ms(2026, 12, 3, 8, 0))]);
        let days: Vec<i64> = edit_shape(&e, off).iter().map(|o| o.0).collect();
        assert_eq!(days, vec![0, 1, 3]);
        // all: a move of one day and a later hour
        let c = with(&m, |c| {
            c.start = When::Instant(utc_ms(2026, 12, 3, 10, 30));
            c.end = Some(When::Instant(utc_ms(2026, 12, 3, 11, 30)));
        });
        let e = edit_occurrence(&m, wall(day(12, 2), 600), &c, Scope::All, off);
        assert_eq!(edit_shape(&e, off), (1..5).map(|i| (i, 750, 60)).collect::<Vec<_>>());
        assert_eq!(e.master.unwrap().start, When::Instant(utc_ms(2026, 12, 2, 10, 30)));
    }

    #[test]
    fn a_single_event_edits_as_all() {
        let m = ItemData::new("x", When::Floating(wall(day(12, 1), 600)), None);
        let e = edit_occurrence(&m, wall(day(12, 1), 600), &with(&m, |c| c.title = "y".into()), Scope::One, OFF);
        assert_eq!((e.master.map(|m| m.title), e.extra), (Some("y".into()), None));
        assert_eq!(delete_occurrence(&m, wall(day(12, 1), 600), Scope::One, OFF).master, None);
    }
}
