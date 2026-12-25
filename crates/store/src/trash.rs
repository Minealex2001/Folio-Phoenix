//! Trash retention. `trash_page` only marks pages (`trashed_at` = the JSON text
//! of an ISO-8601 UTC string, as the v1 format has it); this adds the purge
//! after a retention period (30 days in the app).

use crate::roles::Action;
use std::time::Duration;

use anyhow::Result;
use rusqlite::TransactionBehavior;
use serde_json::Value;

use crate::history::{purge_page_history, sweep_unreferenced_chunks};
use crate::store::{Store, log_op, now_ms};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PurgeReport {
    pub pages: usize,
    pub blocks: usize,
    pub snapshots: usize,
}

/// Days since 1970-01-01 of a civil date (proleptic Gregorian).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// `2026-02-03T04:05:06[.789][Z|+HH:MM|-HH:MM]` to unix milliseconds. A string
/// without an offset (Dart prints local times that way) is taken as UTC.
pub fn parse_iso8601_ms(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    let num = |a: usize, n: usize| -> Option<i64> {
        let t = s.get(a..a + n)?;
        t.bytes().all(|c| c.is_ascii_digit()).then(|| t.parse().ok()).flatten()
    };
    if b.len() < 19 || b[4] != b'-' || b[7] != b'-' || !(b[10] == b'T' || b[10] == b' ') || b[13] != b':' || b[16] != b':' {
        return None;
    }
    let (y, mo, d, h, mi, sec) = (num(0, 4)?, num(5, 2)?, num(8, 2)?, num(11, 2)?, num(14, 2)?, num(17, 2)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || sec > 60 {
        return None;
    }
    let mut i = 19;
    let mut ms = 0i64;
    if b.get(i) == Some(&b'.') {
        i += 1;
        let mut scale = 100;
        while let Some(c) = b.get(i).filter(|c| c.is_ascii_digit()) {
            ms += (c - b'0') as i64 * scale;
            scale /= 10;
            i += 1;
        }
    }
    let mut offset_min = 0i64;
    match b.get(i) {
        None | Some(b'Z') | Some(b'z') => {}
        Some(&sign @ (b'+' | b'-')) => {
            let oh = num(i + 1, 2)?;
            let om = if b.get(i + 3) == Some(&b':') { num(i + 4, 2)? } else { num(i + 3, 2).unwrap_or(0) };
            offset_min = (oh * 60 + om) * if sign == b'-' { -1 } else { 1 };
        }
        _ => return None,
    }
    let secs = days_from_civil(y, mo, d) * 86_400 + h * 3600 + mi * 60 + sec - offset_min * 60;
    Some(secs * 1000 + ms)
}

impl Store {
    /// [`Store::purge_trash_at`] with the current time.
    pub fn purge_trash(&mut self, older_than: Duration) -> Result<PurgeReport> {
        self.require(Action::DeleteForever)?;
        self.purge_trash_at(now_ms(), older_than)
    }

    /// Permanently delete pages that have been in the trash for at least
    /// `older_than` (their blocks, attachment references and snapshots too; the
    /// ops log is kept, and attachment files are freed by `gc_attachments`).
    /// Pages whose `trashed_at` is not an ISO-8601 string are never purged.
    /// Each page of a trashed subtree is judged by its own stamp (they share one).
    pub fn purge_trash_at(&mut self, now_ms: i64, older_than: Duration) -> Result<PurgeReport> {
        self.require(Action::DeleteForever)?;
        let cutoff = now_ms.saturating_sub(older_than.as_millis().min(i64::MAX as u128) as i64);
        let actor = self.actor.clone();
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let doomed: Vec<String> = {
            let mut st = tx.prepare("SELECT id, trashed_at FROM pages WHERE trashed_at IS NOT NULL")?;
            let mut q = st.query([])?;
            let mut v = Vec::new();
            while let Some(r) = q.next()? {
                let stamp: String = r.get(1)?;
                let ms = match serde_json::from_str::<Value>(&stamp) {
                    Ok(Value::String(s)) => parse_iso8601_ms(&s),
                    _ => None,
                };
                if ms.is_some_and(|t| t <= cutoff) {
                    v.push(r.get::<_, String>(0)?);
                }
            }
            v
        };
        let mut rep = PurgeReport::default();
        for id in &doomed {
            let n = tx.execute("DELETE FROM blocks WHERE page_id = ?1", [id])?; // FTS triggers fire
            tx.execute("DELETE FROM attachment_refs WHERE page_id = ?1", [id])?;
            rep.snapshots += purge_page_history(&tx, id)?;
            tx.execute("DELETE FROM pages WHERE id = ?1", [id])?;
            rep.blocks += n;
            rep.pages += 1;
            log_op(&tx, &actor, Some(id), None, "page.purge", Some(&serde_json::json!({"blocks": n}).to_string()))?;
        }
        if rep.snapshots > 0 {
            sweep_unreferenced_chunks(&tx)?;
        }
        crate::crdt::commit(tx, &mut self.crdt)?;
        Ok(rep)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_parse() {
        assert_eq!(parse_iso8601_ms("1970-01-01T00:00:00.000Z"), Some(0));
        assert_eq!(parse_iso8601_ms("1970-01-02T00:00:00Z"), Some(86_400_000));
        assert_eq!(parse_iso8601_ms("2026-02-03T04:05:06.789Z"), Some(1_770_091_506_789));
        assert_eq!(parse_iso8601_ms("2026-02-03T05:05:06.789+01:00"), Some(1_770_091_506_789));
        assert_eq!(parse_iso8601_ms("2024-02-29T12:00:00"), Some(1_709_208_000_000)); // leap day, no offset = UTC
        assert_eq!(parse_iso8601_ms("garbage"), None);
        assert_eq!(parse_iso8601_ms("2026-13-03T04:05:06Z"), None);
    }
}
