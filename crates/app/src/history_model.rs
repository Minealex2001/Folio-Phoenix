//! Pure logic behind the history panel and the version preview: local-time labels,
//! grouping by day, size hints, diff summaries, and the merged row list of the diff view.
//! No GPUI here, so everything is unit-tested.

use folio_i18n::tr;
use std::collections::{HashMap, HashSet};

use folio_core::Block;
use folio_store::{BlockChange, SnapshotInfo, SnapshotReason, diff_blocks};

const DAY_MS: i64 = 86_400_000;

// ---------------------------------------------------------------- dates

/// Days since 1970-01-01 of a civil date (proleptic Gregorian).
pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// (year, month 1..=12, day 1..=31) of a day number since 1970-01-01.
pub fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// Offset of local time from UTC in milliseconds at the UTC instant `utc_ms` (DST included).
pub fn local_offset_ms(utc_ms: i64) -> i64 {
    #[cfg(windows)]
    {
        #[repr(C)]
        #[derive(Default, Clone, Copy)]
        struct SystemTime {
            year: u16,
            month: u16,
            day_of_week: u16,
            day: u16,
            hour: u16,
            minute: u16,
            second: u16,
            ms: u16,
        }
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn SystemTimeToTzSpecificLocalTime(tz: *const core::ffi::c_void, utc: *const SystemTime, local: *mut SystemTime) -> i32;
        }
        let secs = utc_ms.div_euclid(1000);
        let days = secs.div_euclid(86_400);
        let rem = secs.rem_euclid(86_400);
        let (y, m, d) = civil_from_days(days);
        if !(1601..=30_000).contains(&y) {
            return 0;
        }
        let utc = SystemTime {
            year: y as u16,
            month: m as u16,
            day_of_week: 0,
            day: d as u16,
            hour: (rem / 3600) as u16,
            minute: (rem % 3600 / 60) as u16,
            second: (rem % 60) as u16,
            ms: 0,
        };
        let mut local = SystemTime::default();
        // SAFETY: both pointers refer to live, properly laid out SYSTEMTIME values; a null time zone means "current".
        let ok = unsafe { SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local) };
        if ok == 0 {
            return 0;
        }
        let lsecs = days_from_civil(local.year as i64, local.month as i64, local.day as i64) * 86_400
            + local.hour as i64 * 3600
            + local.minute as i64 * 60
            + local.second as i64;
        (lsecs - secs) * 1000
    }
    #[cfg(not(windows))]
    {
        crate::clock::unix_offset_ms(utc_ms)
    }
}

#[cfg(test)]
const MONTHS: [&str; 12] = ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic"];
#[cfg(test)]
const WEEKDAYS: [&str; 7] = ["lun", "mar", "mié", "jue", "vie", "sáb", "dom"];

/// The local calendar day number (days since 1970-01-01) of `ts_ms`.
pub fn local_day(ts_ms: i64, off: &dyn Fn(i64) -> i64) -> i64 {
    (ts_ms + off(ts_ms)).div_euclid(DAY_MS)
}

/// "09:42" in local time.
pub fn clock_label(ts_ms: i64, off: &dyn Fn(i64) -> i64) -> String {
    let t = (ts_ms + off(ts_ms)).rem_euclid(DAY_MS) / 1000;
    format!("{:02}:{:02}", t / 3600, t % 3600 / 60)
}

/// "10 dic" (or "10 dic 2025" when `with_year`).
pub fn date_label(day: i64, with_year: bool) -> String {
    let (y, m, d) = civil_from_days(day);
    let month = folio_i18n::tr(&format!("common-month-short-{m}"));
    if with_year { tr!("views-history-date-year", day = d, month = month.as_str(), year = y) } else { tr!("views-history-date", day = d, month = month.as_str()) }
}

/// Heading of a day group: "Hoy", "Ayer", "mié 10 dic", "10 dic 2025".
pub fn day_heading(day: i64, today: i64) -> String {
    if day == today {
        return tr!("common-today");
    }
    if day == today - 1 {
        return tr!("common-yesterday");
    }
    let (y, ..) = civil_from_days(day);
    let (ty, ..) = civil_from_days(today);
    let wd = folio_i18n::tr(&format!("common-weekday-short-{}", (day + 3).rem_euclid(7) + 1));
    if y == ty { format!("{wd} {}", date_label(day, false)) } else { date_label(day, true) }
}

/// "10 dic, 09:42" (with the year when it is not this year).
pub fn moment_label(ts_ms: i64, now_ms: i64, off: &dyn Fn(i64) -> i64) -> String {
    let day = local_day(ts_ms, off);
    let (y, ..) = civil_from_days(day);
    let (ty, ..) = civil_from_days(local_day(now_ms, off));
    format!("{}, {}", date_label(day, y != ty), clock_label(ts_ms, off))
}

/// A group of consecutive entries that share a local day.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DayGroup {
    pub heading: String,
    /// Indices into the input list.
    pub indices: Vec<usize>,
}

/// Group a newest-first list of timestamps by local day.
pub fn group_by_day(ts: &[i64], now_ms: i64, off: &dyn Fn(i64) -> i64) -> Vec<DayGroup> {
    let today = local_day(now_ms, off);
    let mut out: Vec<(i64, DayGroup)> = Vec::new();
    for (i, &t) in ts.iter().enumerate() {
        let day = local_day(t, off);
        match out.last_mut() {
            Some((d, g)) if *d == day => g.indices.push(i),
            _ => out.push((day, DayGroup { heading: day_heading(day, today), indices: vec![i] })),
        }
    }
    out.into_iter().map(|(_, g)| g).collect()
}

// ---------------------------------------------------------------- snapshot rows

/// folio_i18n::tr_static!("views-history-reason-auto"), folio_i18n::tr_static!("views-history-reason-manual"), folio_i18n::tr_static!("views-history-reason-restore").
pub fn reason_label(r: SnapshotReason) -> &'static str {
    match r {
        SnapshotReason::Auto => folio_i18n::tr_static!("views-history-reason-auto"),
        SnapshotReason::Manual => folio_i18n::tr_static!("views-history-reason-manual"),
        SnapshotReason::Quill => folio_i18n::tr_static!("views-history-reason-quill"),
        SnapshotReason::BeforeRestore => folio_i18n::tr_static!("views-history-reason-restore"),
    }
}

/// Net block count change against the previous (older) snapshot: "+3 bloques", "−1 bloque", "sin cambio de tamaño".
/// `None` for the oldest snapshot.
pub fn size_hint(n_blocks: usize, older_n_blocks: Option<usize>) -> Option<String> {
    let old = older_n_blocks?;
    let d = n_blocks as i64 - old as i64;
    Some(match d {
        0 => tr!("views-history-size-same"),
        d if d > 0 => tr!("views-history-size-plus", count = d),
        d => tr!("views-history-size-minus", count = -d),
    })
}

/// How many blocks of each kind of change a diff has.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DiffCounts {
    pub added: usize,
    pub removed: usize,
    pub changed: usize,
    pub moved: usize,
}

impl DiffCounts {
    pub fn total(&self) -> usize {
        self.added + self.removed + self.changed + self.moved
    }

    /// Compact form for a list row: "+3 −1 ~2 ↕1", empty when nothing differs.
    pub fn short(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        if self.added > 0 {
            parts.push(format!("+{}", self.added));
        }
        if self.removed > 0 {
            parts.push(format!("−{}", self.removed));
        }
        if self.changed > 0 {
            parts.push(format!("~{}", self.changed));
        }
        if self.moved > 0 {
            parts.push(format!("↕{}", self.moved));
        }
        parts.join(" ")
    }

    /// Sentence for the preview bar: "3 añadidos, 1 eliminado, 2 modificados" or folio_i18n::tr!("views-history-no-changes").
    pub fn summary(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        if self.added > 0 {
            parts.push(tr!("views-history-sum-added", count = self.added));
        }
        if self.removed > 0 {
            parts.push(tr!("views-history-sum-removed", count = self.removed));
        }
        if self.changed > 0 {
            parts.push(tr!("views-history-sum-changed", count = self.changed));
        }
        if self.moved > 0 {
            parts.push(tr!("views-history-sum-moved", count = self.moved));
        }
        if parts.is_empty() { folio_i18n::tr!("views-history-no-changes").into() } else { parts.join(", ") }
    }
}

pub fn count_changes(changes: &[BlockChange]) -> DiffCounts {
    let mut c = DiffCounts::default();
    for ch in changes {
        match ch {
            BlockChange::Added { .. } => c.added += 1,
            BlockChange::Removed { .. } => c.removed += 1,
            BlockChange::Changed { .. } => c.changed += 1,
            BlockChange::Moved { .. } => c.moved += 1,
        }
    }
    c
}

/// Summary of a snapshot against its predecessor, for the list row.
#[cfg(test)]
pub fn diff_summary(older: &[Block], newer: &[Block]) -> DiffCounts {
    count_changes(&diff_blocks(older, newer))
}

/// The newest-first list: for each entry, its older neighbour's block count.
pub fn older_counts(list: &[SnapshotInfo]) -> Vec<Option<usize>> {
    (0..list.len()).map(|i| list.get(i + 1).map(|o| o.n_blocks)).collect()
}

// ---------------------------------------------------------------- diff view rows

/// How a row of the diff view differs from the version being previewed.
#[derive(Debug, Clone, PartialEq)]
pub enum RowMark {
    /// Identical in both.
    Same,
    /// In the current page only (added since the version).
    Added,
    /// In the version only (removed since): shown struck through where it was.
    Removed,
    /// Same block, different content: the row shows the current content; `before` is the version's text.
    Changed { before: String, fields: Vec<&'static str> },
    /// Same block, in another place now.
    Moved,
}

impl RowMark {
    pub fn is_change(&self) -> bool {
        !matches!(self, RowMark::Same)
    }
}

/// The rows of the diff view: the current page's blocks in order, with the blocks that only the
/// version has (removed since) put back right after the block that preceded them in the version.
/// `old` is the version, `new` the current page.
pub fn merged_rows(old: &[Block], new: &[Block]) -> (Vec<Block>, Vec<RowMark>) {
    let changes = diff_blocks(old, new);
    let mut changed: HashMap<&str, (&Block, &Vec<&'static str>)> = HashMap::new();
    let mut moved: HashSet<&str> = HashSet::new();
    let mut removed: HashSet<&str> = HashSet::new();
    let mut added: HashSet<&str> = HashSet::new();
    for c in &changes {
        match c {
            BlockChange::Changed { id, before, fields, .. } => {
                changed.insert(id.as_str(), (before, fields));
            }
            BlockChange::Moved { id, .. } => {
                moved.insert(id.as_str());
            }
            BlockChange::Removed { block, .. } => {
                removed.insert(block.id.as_str());
            }
            BlockChange::Added { block, .. } => {
                added.insert(block.id.as_str());
            }
        }
    }
    // removed blocks, keyed by the last version block before them that still exists
    let mut head: Vec<&Block> = Vec::new();
    let mut after: HashMap<&str, Vec<&Block>> = HashMap::new();
    let mut anchor: Option<&str> = None;
    for b in old {
        if removed.contains(b.id.as_str()) {
            match anchor {
                None => head.push(b),
                Some(a) => after.entry(a).or_default().push(b),
            }
        } else {
            anchor = Some(b.id.as_str());
        }
    }
    let mut blocks = Vec::with_capacity(new.len() + removed.len());
    let mut marks = Vec::with_capacity(new.len() + removed.len());
    for b in head {
        blocks.push(b.clone());
        marks.push(RowMark::Removed);
    }
    for b in new {
        let id = b.id.as_str();
        blocks.push(b.clone());
        marks.push(if added.contains(id) {
            RowMark::Added
        } else if let Some((before, fields)) = changed.get(id) {
            RowMark::Changed { before: before.text.clone(), fields: (*fields).clone() }
        } else if moved.contains(id) {
            RowMark::Moved
        } else {
            RowMark::Same
        });
        for r in after.get(id).into_iter().flatten() {
            blocks.push((*r).clone());
            marks.push(RowMark::Removed);
        }
    }
    (blocks, marks)
}

/// Indices of the rows that differ.
pub fn change_rows(marks: &[RowMark]) -> Vec<usize> {
    marks.iter().enumerate().filter(|(_, m)| m.is_change()).map(|(i, _)| i).collect()
}

/// Next change after (or before) `current` (a row index of the selected change, or None), wrapping around.
pub fn step_change(changes: &[usize], current: Option<usize>, forward: bool) -> Option<usize> {
    if changes.is_empty() {
        return None;
    }
    let n = changes.len();
    Some(match (current, forward) {
        (None, true) => 0,
        (None, false) => n - 1,
        (Some(c), true) => (c + 1) % n,
        (Some(c), false) => (c + n - 1) % n,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(id: &str, t: &str) -> Block {
        serde_json::from_value(serde_json::json!({"id": id, "type": "paragraph", "text": t})).unwrap()
    }

    #[test]
    fn civil_round_trip_and_weekdays() {
        for d in [-1000, 0, 1, 365, 19_000, 20_800, 30_000] {
            let (y, m, dd) = civil_from_days(d);
            assert_eq!(days_from_civil(y, m, dd), d);
        }
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        // 2026-12-10 is a Thursday
        let day = days_from_civil(2026, 12, 10);
        assert_eq!(WEEKDAYS[(day + 3).rem_euclid(7) as usize], "jue");
        // 1970-01-01 was a Thursday too
        assert_eq!(WEEKDAYS[3usize], "jue");
    }

    #[test]
    fn labels() {
        let utc = |_: i64| 0;
        let now = (days_from_civil(2026, 12, 10) * 86_400 + 15 * 3600) * 1000;
        let at = |y: i64, m: i64, d: i64, h: i64, mi: i64| (days_from_civil(y, m, d) * 86_400 + h * 3600 + mi * 60) * 1000;
        assert_eq!(clock_label(at(2026, 12, 10, 9, 42), &utc), "09:42");
        assert_eq!(moment_label(at(2026, 12, 10, 9, 42), now, &utc), "10 dic, 09:42");
        assert_eq!(moment_label(at(2025, 3, 2, 18, 5), now, &utc), "2 mar 2025, 18:05");
        let today = local_day(now, &utc);
        assert_eq!(day_heading(today, today), "Hoy");
        assert_eq!(day_heading(today - 1, today), "Ayer");
        assert_eq!(day_heading(today - 2, today), "mar 8 dic");
        assert_eq!(day_heading(days_from_civil(2025, 12, 31), today), "31 dic 2025");
    }

    #[test]
    fn local_offset_moves_the_day_boundary() {
        let plus2 = |_: i64| 2 * 3_600_000;
        // 23:30 UTC is already the next day at UTC+2
        let t = (days_from_civil(2026, 12, 9) * 86_400 + 23 * 3600 + 30 * 60) * 1000;
        assert_eq!(local_day(t, &plus2), days_from_civil(2026, 12, 10));
        assert_eq!(clock_label(t, &plus2), "01:30");
        let minus5 = |_: i64| -5 * 3_600_000;
        let t = (days_from_civil(2026, 12, 10) * 86_400 + 2 * 3600) * 1000;
        assert_eq!(local_day(t, &minus5), days_from_civil(2026, 12, 9));
        assert_eq!(clock_label(t, &minus5), "21:00");
    }

    #[test]
    fn the_real_offset_is_sane() {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
        let off = local_offset_ms(now);
        assert!(off.abs() <= 15 * 3_600_000, "{off}");
    }

    #[test]
    fn grouping_by_day() {
        let utc = |_: i64| 0;
        let day = days_from_civil(2026, 12, 10);
        let t = |d: i64, h: i64| ((day + d) * 86_400 + h * 3600) * 1000;
        let now = t(0, 20);
        let ts = [t(0, 18), t(0, 9), t(-1, 23), t(-1, 1), t(-5, 12)];
        let g = group_by_day(&ts, now, &utc);
        assert_eq!(g.len(), 3);
        assert_eq!((g[0].heading.as_str(), g[0].indices.clone()), ("Hoy", vec![0, 1]));
        assert_eq!((g[1].heading.as_str(), g[1].indices.clone()), ("Ayer", vec![2, 3]));
        assert_eq!((g[2].heading.as_str(), g[2].indices.clone()), ("sáb 5 dic", vec![4]));
        assert!(group_by_day(&[], now, &utc).is_empty());
    }

    #[test]
    fn size_hints_and_counts() {
        assert_eq!(size_hint(10, None), None);
        assert_eq!(size_hint(10, Some(10)).as_deref(), Some("mismo tamaño"));
        assert_eq!(size_hint(13, Some(10)).as_deref(), Some("+3 bloques"));
        assert_eq!(size_hint(11, Some(10)).as_deref(), Some("+1 bloque"));
        assert_eq!(size_hint(9, Some(10)).as_deref(), Some("−1 bloque"));
        assert_eq!(size_hint(5, Some(10)).as_deref(), Some("−5 bloques"));
        let c = DiffCounts { added: 3, removed: 1, changed: 2, moved: 0 };
        assert_eq!(c.short(), "+3 −1 ~2");
        assert_eq!(c.summary(), "3 añadidos, 1 eliminado, 2 modificados");
        assert_eq!(c.total(), 6);
        assert_eq!(DiffCounts::default().summary(), folio_i18n::tr!("views-history-no-changes"));
        assert_eq!(DiffCounts::default().short(), "");
        let old = vec![b("a", "1"), b("b", "2"), b("c", "3")];
        let new = vec![b("a", "1"), b("c", "three"), b("d", "4")];
        assert_eq!(diff_summary(&old, &new), DiffCounts { added: 1, removed: 1, changed: 1, moved: 0 });
        assert_eq!(diff_summary(&old, &old), DiffCounts::default());
    }

    #[test]
    fn merged_rows_put_removed_blocks_back_in_place() {
        // version: a b c d e ; current: a c(changed) X e d  (b removed, X added, d moved after e)
        let old = vec![b("a", "A"), b("b", "B"), b("c", "C"), b("d", "D"), b("e", "E")];
        let new = vec![b("a", "A"), b("c", "C2"), b("x", "X"), b("e", "E"), b("d", "D")];
        let (blocks, marks) = merged_rows(&old, &new);
        let ids: Vec<&str> = blocks.iter().map(|b| b.id.as_str()).collect();
        assert_eq!(ids, ["a", "b", "c", "x", "e", "d"]);
        assert_eq!(marks[0], RowMark::Same);
        assert_eq!(marks[1], RowMark::Removed);
        assert_eq!(marks[2], RowMark::Changed { before: "C".into(), fields: vec!["text"] });
        assert_eq!(marks[3], RowMark::Added);
        assert_eq!(marks[4], RowMark::Same);
        assert_eq!(marks[5], RowMark::Moved);
        assert_eq!(blocks[2].text, "C2", "a changed row shows the current content");
        assert_eq!(change_rows(&marks), vec![1, 2, 3, 5]);
    }

    #[test]
    fn merged_rows_edge_cases() {
        // removed at the very start and the very end; nothing else
        let old = vec![b("a", "A"), b("b", "B"), b("c", "C")];
        let new = vec![b("b", "B")];
        let (blocks, marks) = merged_rows(&old, &new);
        assert_eq!(blocks.iter().map(|b| b.id.as_str()).collect::<Vec<_>>(), ["a", "b", "c"]);
        assert_eq!(marks, vec![RowMark::Removed, RowMark::Same, RowMark::Removed]);
        // identical pages have no changes; empty on either side works
        let (_, m) = merged_rows(&old, &old);
        assert!(change_rows(&m).is_empty());
        let (blocks, marks) = merged_rows(&[], &old);
        assert_eq!(blocks.len(), 3);
        assert!(marks.iter().all(|m| *m == RowMark::Added));
        let (blocks, marks) = merged_rows(&old, &[]);
        assert_eq!(blocks.len(), 3);
        assert!(marks.iter().all(|m| *m == RowMark::Removed));
        assert!(merged_rows(&[], &[]).0.is_empty());
    }

    #[test]
    fn stepping_through_changes_wraps() {
        let ch = [3usize, 9, 20];
        assert_eq!(step_change(&ch, None, true), Some(0));
        assert_eq!(step_change(&ch, None, false), Some(2));
        assert_eq!(step_change(&ch, Some(2), true), Some(0));
        assert_eq!(step_change(&ch, Some(0), false), Some(2));
        assert_eq!(step_change(&ch, Some(1), true), Some(2));
        assert_eq!(step_change(&[], None, true), None);
    }
}
