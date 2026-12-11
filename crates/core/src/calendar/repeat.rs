//! Recurrence as people say it: «Cada semana el jueves», «Cada 2 semanas, lunes y miércoles, hasta el
//! 31 de marzo». [`Repeat`] is what the event sheet edits; it converts to and from the `RRULE` the item
//! stores, and words itself in Spanish. Only what [`super::recur`] can expand is representable; any
//! other rule reads as `None` and is kept untouched.

use super::recur::Freq;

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

impl Repeat {
    /// Read a stored rule (with or without `RRULE:`) for a series starting on `start_day`. `None` if
    /// the rule uses anything the editor cannot show (it is then kept as it is).
    pub fn from_rrule(rule: &str, start_day: i64) -> Option<Repeat> {
        unimplemented!("{rule} {start_day}")
    }

    /// The rule to store (no `RRULE:` prefix). `UNTIL` as a date (`UNTIL=20270331`).
    pub fn to_rrule(&self) -> String {
        unimplemented!()
    }

    /// One line in Spanish, as in the mockup: «Cada 2 semanas, lunes y miércoles, hasta el 31 de marzo».
    pub fn summary(&self, start_day: i64) -> String {
        unimplemented!("{start_day}")
    }
}

impl Preset {
    /// The preset that a stored rule (or none) is, for a series starting on `start_day`.
    /// A rule the editor cannot represent gives `None`: the caller shows it as «Repetición avanzada».
    pub fn of(rule: Option<&str>, start_day: i64) -> Option<Preset> {
        unimplemented!("{rule:?} {start_day}")
    }

    /// The menu, in order, with its labels for `start_day` («Cada semana el jueves», «Cada mes el
    /// segundo jueves», …); `Custom` is not in it (the sheet adds «Personalizada…»).
    pub fn menu(start_day: i64) -> Vec<(Preset, String)> {
        unimplemented!("{start_day}")
    }

    /// The rule to store; `None` for [`Preset::None`].
    pub fn rrule(&self, start_day: i64) -> Option<String> {
        unimplemented!("{start_day}")
    }
}
