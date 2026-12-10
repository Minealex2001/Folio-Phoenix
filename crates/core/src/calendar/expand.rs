//! Turn an item (possibly a recurring series) into the occurrences that touch a window of days.

use super::model::{DAY_MIN, ItemData, Wall};
use super::recur::{occurrences, parse_rrule};

/// One drawn instance of an item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Occurrence {
    pub start: Wall,
    /// All-day: midnight of the day after the last day. Timed: the end (at least the start).
    pub end: Wall,
    pub all_day: bool,
    /// Part of a recurring series.
    pub recurring: bool,
}

impl Occurrence {
    /// The last day (inclusive) this occurrence touches.
    pub fn last_day(&self) -> i64 {
        if self.all_day || (self.end > self.start && self.end.min == 0) { self.end.day - 1 } else { self.end.day }.max(self.start.day)
    }
}

/// Occurrences of `data` that touch any day of `[from_day, to_day)`. `offset_at(utc_ms)` is the
/// local zone's UTC offset (ms) used to place instants on the local clock.
pub fn expand(data: &ItemData, from_day: i64, to_day: i64, offset_at: &dyn Fn(i64) -> i64) -> Vec<Occurrence> {
    let start = data.start.to_wall(offset_at);
    let dur = data.duration_min(offset_at);
    let all_day = data.all_day();
    let make = |s: Wall, recurring: bool| {
        let end = if all_day { Wall { day: s.day + (dur / i64::from(DAY_MIN)).max(1), min: 0 } } else { s.plus_minutes(dur) };
        Occurrence { start: s, end, all_day, recurring }
    };
    let touches = |o: &Occurrence| o.start.day < to_day && o.last_day() >= from_day;
    let rule = data.rrule.as_deref().and_then(|r| parse_rrule(r).ok());
    let Some(rule) = rule else {
        let o = make(start, false);
        return if touches(&o) { vec![o] } else { vec![] };
    };
    let span_days = dur / i64::from(DAY_MIN) + 1;
    let ex: Vec<i64> = data.exdates.iter().map(|w| w.to_wall(offset_at).day).collect();
    occurrences(&rule, start, from_day - span_days, to_day, &ex)
        .into_iter()
        .map(|s| make(s, true))
        .filter(|o| touches(o))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calendar::date::days_from_civil;
    use crate::calendar::model::When;

    fn day(m: i64, d: i64) -> i64 {
        days_from_civil(2026, m, d)
    }
    const OFF: &dyn Fn(i64) -> i64 = &|_| 0;

    #[test]
    fn single_items_in_and_out_of_the_window() {
        let d = ItemData::new("a", When::Floating(Wall::new(day(12, 10), 600)), Some(When::Floating(Wall::new(day(12, 10), 660))));
        assert_eq!(expand(&d, day(12, 7), day(12, 14), OFF).len(), 1);
        assert!(expand(&d, day(12, 11), day(12, 14), OFF).is_empty());
        assert!(expand(&d, day(12, 1), day(12, 10), OFF).is_empty());
    }

    #[test]
    fn multi_day_all_day_touches_every_day() {
        let d = ItemData::new("x", When::Date(day(12, 24)), Some(When::Date(day(12, 27))));
        let o = expand(&d, day(12, 26), day(12, 30), OFF);
        assert_eq!(o.len(), 1);
        assert_eq!(o[0].last_day(), day(12, 26));
        assert!(expand(&d, day(12, 27), day(12, 30), OFF).is_empty());
    }

    #[test]
    fn timed_event_ending_at_midnight_does_not_touch_the_next_day() {
        let d = ItemData::new("x", When::Floating(Wall::new(day(12, 10), 22 * 60)), Some(When::Floating(Wall::new(day(12, 11), 0))));
        assert_eq!(expand(&d, day(12, 11), day(12, 12), OFF).len(), 0);
        let d = ItemData::new("x", When::Floating(Wall::new(day(12, 10), 23 * 60)), Some(When::Floating(Wall::new(day(12, 11), 60))));
        assert_eq!(expand(&d, day(12, 11), day(12, 12), OFF).len(), 1);
    }

    #[test]
    fn recurring_with_exdate() {
        let mut d = ItemData::new("x", When::Floating(Wall::new(day(12, 1), 540)), Some(When::Floating(Wall::new(day(12, 1), 600))));
        d.rrule = Some("FREQ=DAILY;COUNT=5".into());
        d.exdates = vec![When::Floating(Wall::new(day(12, 2), 540))];
        let o = expand(&d, day(12, 1), day(12, 31), OFF);
        assert_eq!(o.iter().map(|o| o.start.day - day(12, 1)).collect::<Vec<_>>(), vec![0, 2, 3, 4]);
        assert!(o.iter().all(|o| o.recurring && o.end.minutes_since(o.start) == 60));
    }

    #[test]
    fn instants_land_on_the_local_clock() {
        let utc = crate::calendar::model::utc_ms(2026, 12, 10, 23, 30);
        let d = ItemData::new("x", When::Instant(utc), Some(When::Instant(utc + 3_600_000)));
        let o = expand(&d, day(12, 11), day(12, 12), &|_| 2 * 3_600_000);
        assert_eq!(o.len(), 1);
        assert_eq!((o[0].start.day, o[0].start.min), (day(12, 11), 90));
    }

    #[test]
    fn broken_rule_shows_the_first_occurrence_only() {
        let mut d = ItemData::new("x", When::Date(day(12, 10)), None);
        d.rrule = Some("FREQ=MONTHLY;BYSETPOS=1".into());
        assert_eq!(expand(&d, day(12, 1), day(12, 31), OFF).len(), 1);
        assert!(expand(&d, day(1, 1), day(2, 1), OFF).is_empty());
    }

    #[test]
    fn long_running_weekly_series_is_cheap_in_a_far_window() {
        let mut d = ItemData::new("x", When::Floating(Wall::new(days_from_civil(2012, 1, 2), 600)), None);
        d.rrule = Some("FREQ=WEEKLY;BYDAY=MO,FR".into());
        let o = expand(&d, day(12, 7), day(12, 14), OFF);
        assert_eq!(o.len(), 2);
    }
}
