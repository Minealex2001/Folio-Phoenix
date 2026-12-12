//! From a CalDAV calendar object resource to items, and back.
//!
//! Reading uses the shared parser (`ics::parse`). One resource holds one `UID`: a single event, or a
//! recurring series (the "master", with `RRULE`/`EXDATE`) and its overridden occurrences
//! (`RECURRENCE-ID`) — RFC 4791 §4.1. Folio's model has one row per series (`rrule` + `exdates`),
//! so:
//! - the master becomes the item `<href>`; it carries the whole resource in `ItemData::raw`, its
//!   reminders (`VALARM` with a relative trigger) in `alarms`, and is editable when the calendar is;
//! - each override becomes an extra item `<href>#<recurrence id>` and its original date is excluded
//!   from the master (what the ICS reader already does). Overrides are **read-only** in Folio: a
//!   warning says so. Changing the whole series still works and keeps the overrides as they are.
//!
//! Writing an update does not regenerate the resource: it edits the master `VEVENT` of the stored
//! copy, replacing only the properties whose value Folio changed, so attendees, `X-` properties,
//! time zones, unknown alarms and the overrides survive (RFC 4791 §5.3.3 asks clients to keep
//! what they do not understand). `DTSTAMP`, `LAST-MODIFIED` and `SEQUENCE` (RFC 5545 §3.8.7) are
//! updated. A new resource is written from scratch, without `METHOD` (RFC 4791 §4.1 forbids it in a
//! calendar collection, so the export's `write_calendar` is not used as is).

use super::super::ics::{self, Line, escape, fold_line, parse_duration_min, parse_line, stamp, unfold};
use super::super::model::{ExternalItem, ItemData, ItemKind, Wall, When};
use super::super::provider::Change;
use super::super::tz::{builtin_offset, builtin_vtimezone, known_builtin};

/// The items of one resource, as changes: first a `Remove` of the resource (so items gone from it
/// go), then one `Upsert` per item.
pub(crate) fn resource_changes(path: &str, etag: Option<&str>, text: &str, writable: bool, warnings: &mut Vec<String>) -> Vec<Change> {
    let mut out = vec![Change::Remove { external_id: path.to_string() }];
    let doc = match ics::parse(text) {
        Ok(d) => d,
        Err(_) => {
            push_warn(warnings, format!("un evento del servidor no es iCalendar válido y se omitió ({})", last_segment(path)));
            return out;
        }
    };
    for w in doc.warnings {
        push_warn(warnings, w);
    }
    let master_alarms = master_block(&unfold(text)).map(|(a, b)| read_alarms(&unfold(text)[a..=b])).unwrap_or_default();
    let has_master = doc.items.iter().any(|i| !i.external_id.contains('#'));
    for mut item in doc.items {
        let is_override = item.external_id.contains('#');
        // `UID` → path; `UID#rid` → `path#rid`.
        item.external_id = match item.external_id.split_once('#') {
            Some((_, rid)) => format!("{path}#{rid}"),
            None => path.to_string(),
        };
        if is_override {
            item.editable = false;
            push_warn(warnings, format!("\"{}\": las ocurrencias cambiadas de una serie se ven pero no se editan desde Folio", item.data.title));
        } else {
            item.editable = writable && item.kind == ItemKind::Event;
            item.data.alarms = master_alarms.clone();
            item.data.raw = Some(text.to_string());
        }
        if !has_master {
            item.editable = false;
        }
        out.push(Change::Upsert { item, etag: etag.map(str::to_string) });
    }
    out
}

fn push_warn(w: &mut Vec<String>, s: String) {
    if w.len() < 50 && !w.contains(&s) {
        w.push(s);
    }
}

fn last_segment(p: &str) -> &str {
    p.trim_end_matches('/').rsplit('/').next().unwrap_or(p)
}

/// The master item of a resource as the reader sees it (what the user edited from).
pub(crate) fn read_master(text: &str) -> Option<ExternalItem> {
    let mut w = Vec::new();
    resource_changes("/x", None, text, true, &mut w).into_iter().find_map(|c| match c {
        Change::Upsert { item, .. } if !item.external_id.contains('#') => Some(item),
        _ => None,
    })
}

/// `[begin, end]` line indexes of the first `VEVENT` without `RECURRENCE-ID` (the master).
fn master_block(lines: &[String]) -> Option<(usize, usize)> {
    let mut depth = 0usize;
    let mut start: Option<usize> = None;
    let mut is_override = false;
    for (i, l) in lines.iter().enumerate() {
        let Some(p) = parse_line(l) else { continue };
        match p.name.as_str() {
            "BEGIN" => {
                depth += 1;
                if depth == 2 && p.value.trim().eq_ignore_ascii_case("VEVENT") {
                    start = Some(i);
                    is_override = false;
                }
            }
            "END" => {
                if depth == 2
                    && let Some(s) = start.take()
                    && !is_override
                {
                    return Some((s, i));
                }
                depth = depth.saturating_sub(1);
            }
            "RECURRENCE-ID" if depth == 2 && start.is_some() => is_override = true,
            _ => {}
        }
    }
    None
}

/// Whether a `VALARM` block (its lines, `BEGIN` to `END`) is one Folio understands, and its minutes.
fn alarm_minutes(block: &[String]) -> Option<u32> {
    let props: Vec<Line> = block.iter().filter_map(|l| parse_line(l)).collect();
    let action = props.iter().find(|p| p.name == "ACTION")?.value.trim().to_ascii_uppercase();
    if action != "DISPLAY" && action != "AUDIO" {
        return None;
    }
    let trig = props.iter().find(|p| p.name == "TRIGGER")?;
    if trig.param("VALUE").is_some_and(|v| v.eq_ignore_ascii_case("DATE-TIME")) || trig.param("RELATED").is_some_and(|v| v.eq_ignore_ascii_case("END")) {
        return None;
    }
    let m = parse_duration_min(&trig.value)?;
    (m <= 0).then(|| (-m) as u32)
}

/// `(begin, end)` of each `VALARM` directly inside the block given.
fn alarm_blocks(block: &[String]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut open: Option<usize> = None;
    for (i, l) in block.iter().enumerate() {
        let Some(p) = parse_line(l) else { continue };
        let v = p.value.trim().to_ascii_uppercase();
        match (p.name.as_str(), v.as_str()) {
            ("BEGIN", "VALARM") => open = Some(i),
            ("END", "VALARM") => {
                if let Some(s) = open.take() {
                    out.push((s, i));
                }
            }
            _ => {}
        }
    }
    out
}

fn read_alarms(master: &[String]) -> Vec<u32> {
    let mut v: Vec<u32> = alarm_blocks(master).into_iter().filter_map(|(a, b)| alarm_minutes(&master[a..=b])).collect();
    v.sort_unstable();
    v.dedup();
    v
}

// ------------------------------------------------------------------ writing

/// A time zone to write times in: the one the original used, else the user's, when the built-in
/// table knows it (`tz.rs`); otherwise times are written in UTC (`Z`), which is always valid.
fn usable_zone(z: Option<&str>) -> Option<String> {
    z.filter(|z| known_builtin(z)).map(str::to_string)
}

/// Local wall time of `ms` in a built-in zone.
fn wall_in(zone: &str, ms: i64) -> Wall {
    let guess = Wall::from_ms(ms);
    let off = builtin_offset(zone, guess).unwrap_or(0);
    let w = Wall::from_ms(ms + i64::from(off) * 1000);
    let off2 = builtin_offset(zone, w).unwrap_or(off);
    Wall::from_ms(ms + i64::from(off2) * 1000)
}

/// One date or date-time property (`DTSTART`, `DTEND`, `EXDATE`) in the chosen zone.
fn when_prop(name: &str, w: When, zone: Option<&str>) -> String {
    match (w, zone) {
        (When::Instant(ms), Some(z)) => format!("{name};TZID={}:{}", z.replace(['"', ';', ':'], ""), wall_in(z, ms).ics()),
        _ => ics::when_line(name, w),
    }
}

fn exdate_lines(data: &ItemData, skip: &[When], zone: Option<&str>) -> Vec<String> {
    data.exdates.iter().filter(|e| !skip.contains(e)).map(|e| when_prop("EXDATE", *e, if e.is_date() { None } else { zone })).collect()
}

fn alarm_lines(title: &str, alarms: &[u32]) -> Vec<String> {
    let mut out = Vec::new();
    for m in alarms {
        out.push("BEGIN:VALARM".into());
        out.push("ACTION:DISPLAY".into());
        out.push(if *m == 0 { "TRIGGER:-PT0S".into() } else { format!("TRIGGER:-PT{m}M") });
        out.push(format!("DESCRIPTION:{}", escape(title)));
        out.push("END:VALARM".into());
    }
    out
}

fn rrule_line(r: &str) -> Option<String> {
    let r = r.replace(['\r', '\n'], " ");
    let r = r.trim();
    let r = r.strip_prefix("RRULE:").or_else(|| r.strip_prefix("rrule:")).unwrap_or(r).trim();
    (!r.is_empty()).then(|| format!("RRULE:{r}"))
}

fn finish(lines: Vec<String>) -> String {
    let mut out = String::new();
    for l in lines {
        out.push_str(&fold_line(&l));
        out.push_str("\r\n");
    }
    out
}

fn uses_zone(d: &ItemData) -> bool {
    matches!(d.start, When::Instant(_)) || matches!(d.end, Some(When::Instant(_))) || d.exdates.iter().any(|e| matches!(e, When::Instant(_)))
}

/// A new resource for `data` with this `UID`. `zone`: the user's time zone name, if known.
pub(crate) fn new_resource(uid: &str, data: &ItemData, zone: Option<&str>, prodid: &str, now_ms: i64) -> String {
    let zone = usable_zone(zone).filter(|_| uses_zone(data));
    let mut l = vec!["BEGIN:VCALENDAR".to_string(), "VERSION:2.0".into(), format!("PRODID:{prodid}"), "CALSCALE:GREGORIAN".into()];
    if let Some(z) = &zone {
        l.extend(builtin_vtimezone(z).unwrap_or_default());
    }
    l.push("BEGIN:VEVENT".into());
    l.push(format!("UID:{}", uid.replace(['\r', '\n'], "")));
    l.push(format!("DTSTAMP:{}", stamp(now_ms)));
    l.push(format!("CREATED:{}", stamp(now_ms)));
    l.push(format!("LAST-MODIFIED:{}", stamp(now_ms)));
    l.push(when_prop("DTSTART", data.start, zone.as_deref()));
    if let Some(e) = data.end {
        l.push(when_prop("DTEND", e, zone.as_deref()));
    }
    l.push(format!("SUMMARY:{}", escape(&data.title)));
    if !data.notes.trim().is_empty() {
        l.push(format!("DESCRIPTION:{}", escape(data.notes.trim())));
    }
    if !data.location.trim().is_empty() {
        l.push(format!("LOCATION:{}", escape(data.location.trim())));
    }
    if let Some(r) = data.rrule.as_deref().and_then(rrule_line) {
        l.push(r);
    }
    l.extend(exdate_lines(data, &[], zone.as_deref()));
    if let Some(u) = &data.url {
        l.push(format!("URL:{}", u.replace(['\r', '\n'], "")));
    }
    l.extend(alarm_lines(&data.title, &data.alarms));
    l.push("END:VEVENT".into());
    l.push("END:VCALENDAR".into());
    finish(l)
}

/// The stored resource `raw` with its master event changed to `new`. `None` when `raw` has no
/// master event to edit (the caller then refuses the write).
pub(crate) fn update_resource(raw: &str, new: &ItemData, zone: Option<&str>, now_ms: i64) -> Option<String> {
    let old = read_master(raw)?.data;
    let lines = unfold(raw);
    let (b, e) = master_block(&lines)?;
    let master: Vec<String> = lines[b..=e].to_vec();
    let props: Vec<Option<Line>> = master.iter().map(|l| parse_line(l)).collect();
    let prop = |n: &str| props.iter().flatten().find(|p| p.name == n);
    // Write times in the zone the event already used, if Folio knows it; else the user's.
    let orig_zone = prop("DTSTART").and_then(|p| p.param("TZID")).map(str::to_string);
    let zone = usable_zone(orig_zone.as_deref()).or_else(|| usable_zone(zone));
    let zone_needed = zone.is_some() && uses_zone(new);

    let mut drop: Vec<&str> = vec!["DTSTAMP", "LAST-MODIFIED", "SEQUENCE"];
    let mut add: Vec<String> = Vec::new();
    if new.title != old.title {
        drop.push("SUMMARY");
        add.push(format!("SUMMARY:{}", escape(&new.title)));
    }
    if new.notes != old.notes {
        drop.push("DESCRIPTION");
        if !new.notes.trim().is_empty() {
            add.push(format!("DESCRIPTION:{}", escape(new.notes.trim())));
        }
    }
    if new.location != old.location {
        drop.push("LOCATION");
        if !new.location.trim().is_empty() {
            add.push(format!("LOCATION:{}", escape(new.location.trim())));
        }
    }
    if new.start != old.start || new.end != old.end {
        drop.extend(["DTSTART", "DTEND", "DURATION"]);
        add.push(when_prop("DTSTART", new.start, zone.as_deref()));
        if let Some(e) = new.end {
            add.push(when_prop("DTEND", e, zone.as_deref()));
        }
    }
    if new.rrule != old.rrule {
        drop.push("RRULE");
        if let Some(r) = new.rrule.as_deref().and_then(rrule_line) {
            add.push(r);
        }
    }
    if new.exdates != old.exdates {
        // Dates excluded because an override replaces them are not EXDATEs in the file.
        let own = master_only_exdates(&lines, b, e);
        let overridden: Vec<When> = old.exdates.iter().filter(|x| !own.contains(x)).copied().collect();
        drop.push("EXDATE");
        add.extend(exdate_lines(new, &overridden, zone.as_deref()));
    }
    if new.url != old.url {
        drop.push("URL");
        if let Some(u) = &new.url {
            add.push(format!("URL:{}", u.replace(['\r', '\n'], "")));
        }
    }
    let seq = prop("SEQUENCE").and_then(|p| p.value.trim().parse::<i64>().ok()).unwrap_or(0) + 1;
    add.push(format!("DTSTAMP:{}", stamp(now_ms)));
    add.push(format!("LAST-MODIFIED:{}", stamp(now_ms)));
    add.push(format!("SEQUENCE:{seq}"));

    // Rebuild the master: its own lines minus the replaced properties (only at the event's own
    // level: an alarm's DESCRIPTION stays) and, when reminders changed, minus the alarms Folio
    // understands; then the new lines before END:VEVENT.
    let alarms_changed = new.alarms != old.alarms;
    let alarm_ranges = alarm_blocks(&master);
    let mut out_master: Vec<String> = Vec::new();
    let mut i = 0;
    while i < master.len() {
        if let Some(&(a, z)) = alarm_ranges.iter().find(|(a, _)| *a == i) {
            if !(alarms_changed && alarm_minutes(&master[a..=z]).is_some()) {
                out_master.extend(master[a..=z].iter().cloned());
            }
            i = z + 1;
            continue;
        }
        let keep = match &props[i] {
            Some(p) if i != 0 && i != master.len() - 1 => !drop.contains(&p.name.as_str()),
            _ => true,
        };
        if keep && i != master.len() - 1 {
            out_master.push(master[i].clone());
        }
        i += 1;
    }
    out_master.extend(add);
    if alarms_changed {
        out_master.extend(alarm_lines(&new.title, &new.alarms));
    }
    out_master.push(master[master.len() - 1].clone());

    let mut out: Vec<String> = Vec::new();
    let has_tz = |name: &str| {
        lines.iter().any(|l| parse_line(l).is_some_and(|p| p.name == "TZID" && p.value.trim() == name))
    };
    for (i, l) in lines.iter().enumerate() {
        if i == b {
            if zone_needed
                && let Some(z) = &zone
                && !has_tz(z)
            {
                out.extend(builtin_vtimezone(z).unwrap_or_default());
            }
            out.extend(out_master.iter().cloned());
        }
        if i >= b && i <= e {
            continue;
        }
        out.push(l.clone());
    }
    Some(finish(out))
}

/// The `EXDATE`s of the master alone (without the dates its overrides replace).
fn master_only_exdates(lines: &[String], b: usize, e: usize) -> Vec<When> {
    // The calendar with only its time zones and the master: what the reader makes of it.
    let mut only: Vec<String> = Vec::new();
    let mut depth = 0usize;
    let mut in_other = false;
    for (i, l) in lines.iter().enumerate() {
        if i >= b && i <= e {
            only.push(l.clone());
            continue;
        }
        let p = parse_line(l);
        let name = p.as_ref().map(|p| p.name.as_str()).unwrap_or("");
        let val = p.as_ref().map(|p| p.value.trim().to_ascii_uppercase()).unwrap_or_default();
        if name == "BEGIN" {
            depth += 1;
            if depth == 2 && val != "VTIMEZONE" {
                in_other = true;
            }
        }
        if !in_other {
            only.push(l.clone());
        }
        if name == "END" {
            if depth == 2 {
                in_other = false;
            }
            depth = depth.saturating_sub(1);
        }
    }
    ics::parse(&only.join("\r\n")).ok().and_then(|d| d.items.into_iter().next()).map(|i| i.data.exdates).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calendar::model::utc_ms;

    const SERIES: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Other//EN\r\nBEGIN:VTIMEZONE\r\nTZID:Europe/Madrid\r\nBEGIN:STANDARD\r\nDTSTART:19701025T030000\r\nRRULE:FREQ=YEARLY;BYMONTH=10;BYDAY=-1SU\r\nTZOFFSETFROM:+0200\r\nTZOFFSETTO:+0100\r\nEND:STANDARD\r\nBEGIN:DAYLIGHT\r\nDTSTART:19700329T020000\r\nRRULE:FREQ=YEARLY;BYMONTH=3;BYDAY=-1SU\r\nTZOFFSETFROM:+0100\r\nTZOFFSETTO:+0200\r\nEND:DAYLIGHT\r\nEND:VTIMEZONE\r\nBEGIN:VEVENT\r\nUID:abc\r\nDTSTAMP:20261201T000000Z\r\nDTSTART;TZID=Europe/Madrid:20261201T100000\r\nDTEND;TZID=Europe/Madrid:20261201T110000\r\nRRULE:FREQ=WEEKLY\r\nEXDATE;TZID=Europe/Madrid:20261215T100000\r\nSUMMARY:Reunión\r\nATTENDEE;CN=Ana:mailto:ana@example.org\r\nX-CUSTOM:keep me\r\nSEQUENCE:3\r\nBEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:-PT15M\r\nDESCRIPTION:Reunión\r\nEND:VALARM\r\nBEGIN:VALARM\r\nACTION:EMAIL\r\nTRIGGER:-PT1H\r\nDESCRIPTION:mail\r\nSUMMARY:x\r\nATTENDEE:mailto:a@b.c\r\nEND:VALARM\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:abc\r\nRECURRENCE-ID;TZID=Europe/Madrid:20261208T100000\r\nDTSTART;TZID=Europe/Madrid:20261208T120000\r\nDTEND;TZID=Europe/Madrid:20261208T130000\r\nSUMMARY:Reunión movida\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

    #[test]
    fn series_with_override_maps_to_master_and_read_only_override() {
        let mut w = Vec::new();
        let ch = resource_changes("/cal/abc.ics", Some("\"e1\""), SERIES, true, &mut w);
        assert!(matches!(&ch[0], Change::Remove { external_id } if external_id == "/cal/abc.ics"));
        let items: Vec<_> = ch.iter().filter_map(|c| if let Change::Upsert { item, etag } = c { Some((item, etag)) } else { None }).collect();
        assert_eq!(items.len(), 2);
        let (m, etag) = items[0];
        assert_eq!(m.external_id, "/cal/abc.ics");
        assert_eq!(etag.as_deref(), Some("\"e1\""));
        assert!(m.editable);
        assert_eq!(m.data.alarms, vec![15]); // the e-mail alarm is not Folio's
        assert_eq!(m.data.exdates.len(), 2); // EXDATE + the override's date
        assert!(m.data.raw.is_some());
        assert!(items[1].0.external_id.starts_with("/cal/abc.ics#"));
        assert!(!items[1].0.editable);
        assert!(w.iter().any(|x| x.contains("no se editan")));
        // read-only calendar: nothing editable
        let ch = resource_changes("/cal/abc.ics", None, SERIES, false, &mut w);
        assert!(ch.iter().all(|c| !matches!(c, Change::Upsert { item, .. } if item.editable)));
    }

    #[test]
    fn update_changes_only_what_changed_and_keeps_the_rest() {
        let m = read_master(SERIES).unwrap();
        let mut d = m.data.clone();
        d.title = "Reunión semanal".into();
        let out = update_resource(SERIES, &d, None, utc_ms(2026, 12, 12, 9, 0)).unwrap();
        for keep in ["ATTENDEE;CN=Ana", "X-CUSTOM:keep me", "DTSTART;TZID=Europe/Madrid:20261201T100000", "EXDATE;TZID=Europe/Madrid:20261215T100000", "RECURRENCE-ID", "ACTION:EMAIL", "TRIGGER:-PT15M", "BEGIN:VTIMEZONE"] {
            assert!(out.contains(keep), "{keep} lost:\n{out}");
        }
        assert!(out.contains("SUMMARY:Reunión semanal"));
        assert!(out.contains("SEQUENCE:4"));
        assert!(out.contains("DTSTAMP:20261212T090000Z"));
        assert!(out.contains("SUMMARY:Reunión movida"), "override untouched");
        assert_eq!(out.matches("SEQUENCE:").count(), 1);
        // reads back the same, with the new title
        let back = read_master(&out).unwrap().data;
        assert_eq!(back.title, "Reunión semanal");
        assert_eq!((back.start, back.end, back.rrule.clone(), back.exdates.clone(), back.alarms.clone()), (d.start, d.end, d.rrule.clone(), d.exdates.clone(), d.alarms.clone()));
    }

    #[test]
    fn update_times_exdates_and_alarms() {
        let m = read_master(SERIES).unwrap();
        let mut d = m.data.clone();
        d.start = When::Instant(utc_ms(2026, 12, 1, 10, 0)); // 11:00 Madrid
        d.end = Some(When::Instant(utc_ms(2026, 12, 1, 11, 0)));
        d.exdates.push(When::Instant(utc_ms(2026, 12, 22, 9, 0)));
        d.alarms = vec![0, 30];
        let out = update_resource(SERIES, &d, None, 0).unwrap();
        assert!(out.contains("DTSTART;TZID=Europe/Madrid:20261201T110000"), "{out}");
        assert!(out.contains("EXDATE;TZID=Europe/Madrid:20261222T100000"));
        assert_eq!(out.matches("EXDATE").count(), 2, "the override's date is not written as an EXDATE");
        assert!(out.contains("TRIGGER:-PT30M") && out.contains("TRIGGER:-PT0S") && !out.contains("TRIGGER:-PT15M"));
        assert!(out.contains("ACTION:EMAIL"), "an alarm Folio does not understand stays");
        let back = read_master(&out).unwrap().data;
        assert_eq!(back.start, d.start);
        assert_eq!(back.alarms, vec![0, 30]);
        let mut ex = back.exdates.clone();
        ex.sort_by_key(|w| w.rough_day());
        let mut want = d.exdates.clone();
        want.sort_by_key(|w| w.rough_day());
        assert_eq!(ex, want);
    }

    #[test]
    fn new_resource_has_no_method_and_reads_back() {
        let mut d = ItemData::new("Café; con \"amigos\"", When::Instant(utc_ms(2026, 7, 1, 8, 0)), Some(When::Instant(utc_ms(2026, 7, 1, 9, 0))));
        d.rrule = Some("FREQ=DAILY;COUNT=3".into());
        d.alarms = vec![10];
        d.notes = "línea 1\nlínea 2".into();
        let s = new_resource("u-1", &d, Some("Europe/Madrid"), "-//Folio//ES", 0);
        assert!(!s.contains("METHOD"));
        assert!(s.contains("DTSTART;TZID=Europe/Madrid:20260701T100000"), "{s}");
        assert!(s.contains("BEGIN:VTIMEZONE"));
        let back = read_master(&s).unwrap().data;
        assert_eq!((back.title.as_str(), back.start, back.end, back.alarms.clone(), back.notes.as_str()), (d.title.as_str(), d.start, d.end, vec![10], d.notes.as_str()));
        // no zone known: UTC, no VTIMEZONE
        let s = new_resource("u-2", &d, Some("Mars/Base"), "p", 0);
        assert!(s.contains("DTSTART:20260701T080000Z") && !s.contains("VTIMEZONE"));
        // all-day: no zone needed
        let s = new_resource("u-3", &ItemData::new("x", When::Date(100), Some(When::Date(101))), Some("Europe/Madrid"), "p", 0);
        assert!(s.contains("DTSTART;VALUE=DATE:") && !s.contains("VTIMEZONE"));
    }

    #[test]
    fn update_without_master_is_refused() {
        let only_override = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:a\r\nRECURRENCE-ID:20261208T100000Z\r\nDTSTART:20261208T120000Z\r\nSUMMARY:x\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        assert!(update_resource(only_override, &ItemData::new("y", When::Date(1), None), None, 0).is_none());
        let mut w = Vec::new();
        let ch = resource_changes("/c/a.ics", None, only_override, true, &mut w);
        assert!(ch.iter().all(|c| !matches!(c, Change::Upsert { item, .. } if item.editable)));
    }
}
