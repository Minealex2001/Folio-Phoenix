//! Which calendars are to be read now, and what is said of it afterwards.

use folio_core::calendar::Source;
use folio_i18n::tr;

#[derive(Clone)]
pub enum Which {
    /// Opening: everything that refreshes by itself.
    Opening,
    /// The minute tick: what is due.
    Due,
    /// «Sincronizar»: every calendar shown.
    Shown,
    /// What came from another device and was never read here.
    New,
    One(String),
}

/// Whether `which` takes `s` at `now`. Hidden calendars only sync when asked by name.
pub fn pick(which: &Which, s: &Source, now: i64) -> bool {
    // Read by another device, or by whoever shows it to the notebook.
    if crate::is_far(&s.provider) || s.provider == folio_store::CAL_JOINT {
        return false;
    }
    match which {
        // A subscription refreshed only by hand is left alone once it has been read.
        Which::Opening => s.visible && (s.interval_min > 0 || s.last_attempt_ms.is_none()),
        Which::Due => s.visible && s.due(now),
        Which::Shown => s.visible,
        Which::New => s.visible && s.last_attempt_ms.is_none(),
        Which::One(id) => &s.id == id,
    }
}

/// What a sync asked by hand ended in: whether it went well, and how it is said. `single`: only that calendar was asked for.
pub fn report(single: Option<&str>, failed: &[(String, String)]) -> (bool, String) {
    match (single, failed.first()) {
        (Some(name), None) => (true, tr!("cal-sync-updated", name = name)),
        (Some(_), Some((name, why))) => (false, tr!("cal-sync-one-failed", name = name.as_str(), why = why.as_str())),
        (None, None) => (true, tr!("cal-sync-up-to-date")),
        (None, Some((name, why))) => {
            let tail = match failed.len() - 1 {
                0 => String::new(),
                1 => format!(" {}", tr!("cal-sync-and-one")),
                n => format!(" {}", tr!("cal-sync-and-more", n = n)),
            };
            (false, tr!("cal-sync-failed", name = name.as_str(), why = why.as_str(), tail = tail.as_str()))
        }
    }
}
