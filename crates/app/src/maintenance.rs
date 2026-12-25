//! Automatic maintenance that runs on the writer thread: version snapshots of the
//! pages being edited, snapshot pruning, trash purge and attachment GC.
//!
//! The *policy* (when something is due) is pure and takes the clock as an argument:
//! [`Tracker`]. The [`Runner`] applies it to a `Store` (always from the writer thread,
//! so it never races a save). Rules:
//!
//! * A page edited in this session is snapshotted at most every `auto_interval` of
//!   editing, in a quiet moment (`quiet` after the last edit; or at twice the
//!   interval regardless), and never while a change for that page is still queued.
//! * The first edit of a page in a session first snapshots the page as it was
//!   (unless a recent snapshot exists), so the version from before the editing is kept.
//! * When the page is closed (tab closed, another page opened, notebook switched, quit)
//!   and it changed since its last snapshot, it is snapshotted once more.
//! * Startup (after `startup_delay`) and then every `sweep_every`: prune snapshots by
//!   the store's retention, purge pages older than `trash_retention` from the trash, and
//!   free unreferenced attachments. Only when nothing is queued.
//!
//! Everything is logged under `FOLIO_TRACE`; a failure is kept in [`Runner::last_error`]
//! (the status bar shows it) and never blocks editing.

use std::collections::HashMap;
use web_time::{Duration, Instant};

use folio_store::{Retention, Store};

#[derive(Clone, Debug)]
pub struct MaintenanceConfig {
    pub enabled: bool,
    /// Longest span of editing without an automatic snapshot of the page.
    pub auto_interval: Duration,
    /// How long after the last edit the page counts as "at rest".
    pub quiet: Duration,
    /// Delay of the first sweep after the notebook opened.
    pub startup_delay: Duration,
    pub sweep_every: Duration,
    /// Pages stay in the trash this long.
    pub trash_retention: Duration,
    /// Unreferenced attachments are kept this long before they are deleted.
    pub attachment_grace: Duration,
    pub retention: Retention,
}

impl Default for MaintenanceConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            auto_interval: Duration::from_secs(10 * 60),
            quiet: Duration::from_secs(2),
            startup_delay: Duration::from_secs(20),
            sweep_every: Duration::from_secs(6 * 3600),
            trash_retention: Duration::from_secs(30 * 86_400),
            attachment_grace: Duration::from_secs(7 * 86_400),
            retention: Retention::default(),
        }
    }
}

/// What is due.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Take an automatic snapshot of this page.
    Snapshot(String),
    /// Prune snapshots, purge the trash, collect attachments.
    Sweep,
}

#[derive(Debug, Clone, Default)]
struct PageTrack {
    dirty: bool,
    first_dirty_ms: i64,
    last_edit_ms: i64,
    last_snapshot_ms: Option<i64>,
}

/// The pure policy: which pages are dirty and when work is due. No I/O, no clock of its own.
#[derive(Debug, Clone)]
pub struct Tracker {
    cfg: MaintenanceConfig,
    pages: HashMap<String, PageTrack>,
    next_sweep_ms: i64,
}

fn ms(d: Duration) -> i64 {
    d.as_millis().min(i64::MAX as u128 / 4) as i64
}

impl Tracker {
    /// A tracker created at `now_ms` (the first sweep is due `startup_delay` later).
    pub fn new(cfg: MaintenanceConfig, now_ms: i64) -> Self {
        let next_sweep_ms = now_ms.saturating_add(ms(cfg.startup_delay));
        Self { cfg, pages: HashMap::new(), next_sweep_ms }
    }

    pub fn config(&self) -> &MaintenanceConfig {
        &self.cfg
    }

    /// The page has not been edited in this session yet.
    pub fn is_untouched(&self, page: &str) -> bool {
        !self.pages.contains_key(page)
    }

    /// A change to `page` was queued. Returns true for the first edit of the page in this session.
    pub fn note_edit(&mut self, page: &str, now_ms: i64) -> bool {
        let first = !self.pages.contains_key(page);
        let t = self.pages.entry(page.to_string()).or_default();
        if !t.dirty {
            t.dirty = true;
            t.first_dirty_ms = now_ms;
        }
        t.last_edit_ms = now_ms;
        first
    }

    /// A snapshot of `page` was taken (or found unnecessary) at `now_ms`: it is clean.
    pub fn note_snapshot(&mut self, page: &str, now_ms: i64) {
        let t = self.pages.entry(page.to_string()).or_default();
        t.dirty = false;
        t.last_snapshot_ms = Some(now_ms);
    }

    pub fn is_dirty(&self, page: &str) -> bool {
        self.pages.get(page).is_some_and(|t| t.dirty)
    }

    /// Pages changed since their last snapshot (sorted, for a stable order).
    pub fn dirty_pages(&self) -> Vec<String> {
        let mut v: Vec<String> = self.pages.iter().filter(|(_, t)| t.dirty).map(|(p, _)| p.clone()).collect();
        v.sort();
        v
    }

    /// When the dirty page is due for an automatic snapshot (ms), if it is dirty.
    fn due_at(&self, t: &PageTrack) -> Option<i64> {
        if !t.dirty {
            return None;
        }
        let baseline = t.last_snapshot_ms.unwrap_or(t.first_dirty_ms);
        let interval = ms(self.cfg.auto_interval);
        let at_rest = baseline.saturating_add(interval).max(t.last_edit_ms.saturating_add(ms(self.cfg.quiet)));
        let forced = baseline.saturating_add(interval.saturating_mul(2));
        Some(at_rest.min(forced))
    }

    /// What to do now. `queue_empty`: nothing is waiting to be written; `pending(page)`:
    /// a change for that page is still queued (its snapshot waits).
    pub fn due(&self, now_ms: i64, queue_empty: bool, pending: &dyn Fn(&str) -> bool) -> Vec<Action> {
        if !self.cfg.enabled {
            return Vec::new();
        }
        let mut out: Vec<Action> = Vec::new();
        let mut pages: Vec<(&String, i64)> =
            self.pages.iter().filter_map(|(p, t)| self.due_at(t).map(|d| (p, d))).collect();
        pages.sort();
        for (p, due) in pages {
            if now_ms >= due && !pending(p) {
                out.push(Action::Snapshot(p.clone()));
            }
        }
        if queue_empty && now_ms >= self.next_sweep_ms {
            out.push(Action::Sweep);
        }
        out
    }

    /// The sweep ran (or was attempted) at `now_ms`.
    pub fn sweep_done(&mut self, now_ms: i64) {
        self.next_sweep_ms = now_ms.saturating_add(ms(self.cfg.sweep_every));
    }

    /// Time until something may be due (at least 250 ms, so a blocked action cannot spin the loop).
    pub fn next_wake(&self, now_ms: i64) -> Option<Duration> {
        if !self.cfg.enabled {
            return None;
        }
        let soonest = self
            .pages
            .values()
            .filter_map(|t| self.due_at(t))
            .chain(std::iter::once(self.next_sweep_ms))
            .min()?;
        Some(Duration::from_millis((soonest - now_ms).max(250) as u64))
    }
}

/// Result of one sweep.
#[derive(Debug, Clone, Default)]
pub struct SweepReport {
    pub snapshots_pruned: usize,
    pub chunks_freed: usize,
    pub bytes_freed: u64,
    pub trash_pages_purged: usize,
    pub attachments_removed: usize,
    pub elapsed: Duration,
}

/// Applies the policy to a store. Lives on the writer thread.
pub struct Runner {
    pub tracker: Tracker,
    last_error: Option<String>,
}

impl Runner {
    pub fn new(cfg: MaintenanceConfig, now_ms: i64) -> Self {
        Self { tracker: Tracker::new(cfg, now_ms), last_error: None }
    }

    /// The message of the latest failure, until a later run succeeds.
    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    pub fn next_wake(&self, now_ms: i64) -> Option<Duration> {
        self.tracker.next_wake(now_ms)
    }

    fn fail(&mut self, what: &str, e: impl std::fmt::Display) {
        // `what` is the English key of the task (the log); the status bar shows the translated one.
        let ui = match what {
            "could not save a version" => folio_i18n::tr!("data-notebooks-maint-snapshot"),
            "could not prune old versions" => folio_i18n::tr!("data-notebooks-maint-prune"),
            "could not empty the old trash" => folio_i18n::tr!("data-notebooks-maint-trash"),
            _ => folio_i18n::tr!("data-notebooks-maint-gc"),
        };
        let msg = format!("{ui}: {e}");
        crate::diag::warn("maintenance: a notebook task failed", &[("task", crate::diag::text(what)), ("error", crate::diag::text(e.to_string()))]);
        self.last_error = Some(msg);
    }

    /// Snapshot `page` if it changed since its last snapshot. Returns whether one was written.
    fn snapshot(&mut self, store: &mut Store, page: &str, now_ms: i64, why: &str, interval: Duration) -> bool {
        let t0 = Instant::now();
        match store.maybe_auto_snapshot_at(page, now_ms, interval) {
            Ok(info) => {
                self.tracker.note_snapshot(page, now_ms);
                self.last_error = None;
                crate::trace!(
                    "maintenance: snapshot ({why}) page {page}: {} in {:.1} ms",
                    match &info {
                        Some(i) => format!("written, {} blocks", i.n_blocks),
                        None => "nothing new".to_string(),
                    },
                    t0.elapsed().as_secs_f64() * 1e3
                );
                info.is_some()
            }
            Err(e) => {
                // A page that vanished (trashed and purged) is not a failure worth showing.
                if store.page_exists(page) {
                    self.fail("could not save a version", format!("{e:#}"));
                } else {
                    self.tracker.note_snapshot(page, now_ms);
                }
                false
            }
        }
    }

    /// The first change to `page` in this session is about to be applied: keep the page as it
    /// is now (unless a snapshot younger than the interval exists). Call before it is applied.
    pub fn before_first_edit(&mut self, store: &mut Store, page: &str, now_ms: i64) {
        if !self.tracker.config().enabled || !self.tracker.is_untouched(page) {
            return;
        }
        let interval = self.tracker.config().auto_interval;
        self.snapshot(store, page, now_ms, "before first edit", interval);
    }

    /// The page was closed: snapshot it if it changed. Everything queued for it must be written.
    pub fn page_closed(&mut self, store: &mut Store, page: &str, now_ms: i64) {
        if self.tracker.config().enabled && self.tracker.is_dirty(page) {
            self.snapshot(store, page, now_ms, "page closed", Duration::ZERO);
        }
    }

    /// Run what is due.
    pub fn poll(&mut self, store: &mut Store, now_ms: i64, queue_empty: bool, pending: &dyn Fn(&str) -> bool) {
        for action in self.tracker.due(now_ms, queue_empty, pending) {
            match action {
                Action::Snapshot(p) => {
                    self.snapshot(store, &p, now_ms, "interval", Duration::ZERO);
                }
                Action::Sweep => {
                    let rep = self.sweep(store, now_ms);
                    self.tracker.sweep_done(now_ms);
                    if let Some(r) = rep {
                        crate::trace!(
                            "maintenance: sweep in {:.1} ms: {} snapshots pruned ({} chunks, {} bytes), {} trashed pages purged, {} attachments removed",
                            r.elapsed.as_secs_f64() * 1e3,
                            r.snapshots_pruned,
                            r.chunks_freed,
                            r.bytes_freed,
                            r.trash_pages_purged,
                            r.attachments_removed
                        );
                    }
                }
            }
        }
    }

    /// Prune snapshots, purge the trash, collect attachments (each step on its own, so one
    /// failure does not stop the others).
    pub fn sweep(&mut self, store: &mut Store, now_ms: i64) -> Option<SweepReport> {
        let t0 = Instant::now();
        let cfg = self.tracker.config().clone();
        let mut rep = SweepReport::default();
        // A notebook that is only to read is tidied by those who write in it.
        if !store.may(folio_store::roles::Action::DeleteForever) {
            return Some(rep);
        }
        let mut failed = false;
        match store.prune_snapshots_at(None, now_ms, &cfg.retention) {
            Ok(r) => {
                rep.snapshots_pruned = r.snapshots_deleted;
                rep.chunks_freed = r.chunks_deleted;
                rep.bytes_freed = r.bytes_freed;
            }
            Err(e) => {
                failed = true;
                self.fail("could not prune old versions", format!("{e:#}"));
            }
        }
        match store.purge_trash_at(now_ms, cfg.trash_retention) {
            Ok(r) => rep.trash_pages_purged = r.pages,
            Err(e) => {
                failed = true;
                self.fail("could not empty the old trash", format!("{e:#}"));
            }
        }
        match store.gc_attachments_at(now_ms, cfg.attachment_grace) {
            Ok(r) => rep.attachments_removed = r.removed,
            Err(e) => {
                failed = true;
                self.fail("could not free unused files", format!("{e:#}"));
            }
        }
        rep.elapsed = t0.elapsed();
        if failed {
            return None;
        }
        self.last_error = None;
        Some(rep)
    }

    /// The writer is stopping (quit, notebook switch): snapshot every page that changed.
    pub fn on_stop(&mut self, store: &mut Store, now_ms: i64) {
        if !self.tracker.config().enabled {
            return;
        }
        for p in self.tracker.dirty_pages() {
            self.snapshot(store, &p, now_ms, "closing", Duration::ZERO);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_store::{SnapshotReason, StoreOptions};
    use tempfile::TempDir;

    const MIN: i64 = 60_000;
    const SEC: i64 = 1_000;

    fn cfg() -> MaintenanceConfig {
        MaintenanceConfig { startup_delay: Duration::from_secs(20), ..Default::default() }
    }

    fn no_pending(_: &str) -> bool {
        false
    }

    #[test]
    fn nothing_is_due_without_edits_and_before_the_startup_delay() {
        let t = Tracker::new(cfg(), 1_000);
        assert!(t.due(1_000 + 19 * SEC, true, &no_pending).is_empty());
        assert_eq!(t.due(1_000 + 20 * SEC, true, &no_pending), vec![Action::Sweep]);
        // the sweep waits for an empty queue
        assert!(t.due(1_000 + 20 * SEC, false, &no_pending).is_empty());
    }

    #[test]
    fn a_page_is_snapshotted_after_the_interval_in_a_quiet_moment() {
        let mut t = Tracker::new(cfg(), 0);
        let t0 = 100 * MIN;
        t.note_edit("p", t0);
        assert!(t.is_dirty("p"));
        // too early
        assert!(t.due(t0 + 9 * MIN, false, &no_pending).iter().all(|a| *a != Action::Snapshot("p".into())));
        // interval passed and quiet since the last edit
        assert!(t.due(t0 + 10 * MIN, false, &no_pending).contains(&Action::Snapshot("p".into())));
        // still typing (last edit 1 s ago): waits for the quiet moment ...
        t.note_edit("p", t0 + 10 * MIN - SEC);
        assert!(!t.due(t0 + 10 * MIN, false, &no_pending).contains(&Action::Snapshot("p".into())));
        assert!(t.due(t0 + 10 * MIN + SEC, false, &no_pending).contains(&Action::Snapshot("p".into())));
        // ... unless it has gone on for twice the interval
        t.note_edit("p", t0 + 20 * MIN - 1);
        assert!(t.due(t0 + 20 * MIN, false, &no_pending).contains(&Action::Snapshot("p".into())));
    }

    #[test]
    fn a_pending_save_for_the_page_blocks_its_snapshot() {
        let mut t = Tracker::new(cfg(), 0);
        t.note_edit("p", 0);
        t.note_edit("q", 0);
        let pending = |p: &str| p == "p";
        let due = t.due(30 * MIN, false, &pending);
        assert_eq!(due, vec![Action::Snapshot("q".into())]);
    }

    #[test]
    fn a_snapshot_restarts_the_interval_and_cleans_the_page() {
        let mut t = Tracker::new(cfg(), 0);
        t.note_edit("p", 0);
        t.note_snapshot("p", 10 * MIN);
        assert!(!t.is_dirty("p"));
        assert!(t.dirty_pages().is_empty());
        assert!(t.due(60 * MIN, true, &no_pending).iter().all(|a| *a == Action::Sweep));
        // edited again: the next one is an interval after the last snapshot, not after the edit
        t.note_edit("p", 12 * MIN);
        assert!(!t.due(19 * MIN, false, &no_pending).contains(&Action::Snapshot("p".into())));
        assert!(t.due(20 * MIN, false, &no_pending).contains(&Action::Snapshot("p".into())));
    }

    #[test]
    fn first_edit_is_reported_once_per_session() {
        let mut t = Tracker::new(cfg(), 0);
        assert!(t.is_untouched("p"));
        assert!(t.note_edit("p", 1));
        assert!(!t.note_edit("p", 2));
        assert!(!t.is_untouched("p"));
    }

    #[test]
    fn sweep_repeats_and_disabled_does_nothing() {
        let mut t = Tracker::new(cfg(), 0);
        assert!(t.due(20 * SEC, true, &no_pending).contains(&Action::Sweep));
        t.sweep_done(20 * SEC);
        assert!(t.due(20 * SEC + 5 * 3600 * SEC, true, &no_pending).is_empty());
        assert!(t.due(20 * SEC + 6 * 3600 * SEC, true, &no_pending).contains(&Action::Sweep));
        let mut off = Tracker::new(MaintenanceConfig { enabled: false, ..cfg() }, 0);
        off.note_edit("p", 0);
        assert!(off.due(i64::MAX / 8, true, &no_pending).is_empty());
        assert_eq!(off.next_wake(0), None);
    }

    #[test]
    fn next_wake_points_at_the_earliest_due_time_and_never_spins() {
        let mut t = Tracker::new(cfg(), 0);
        // only the sweep: 20 s
        assert_eq!(t.next_wake(0), Some(Duration::from_secs(20)));
        t.note_edit("p", 0);
        // the page is due at 10 min but the sweep comes first
        assert_eq!(t.next_wake(0), Some(Duration::from_secs(20)));
        t.sweep_done(0);
        assert_eq!(t.next_wake(0), Some(Duration::from_secs(600)));
        // already overdue (blocked by a pending save): wait at least 250 ms
        assert_eq!(t.next_wake(2 * 3600 * SEC), Some(Duration::from_millis(250)));
    }

    fn store_with_page() -> (TempDir, Store, String) {
        let dir = TempDir::new().unwrap();
        let mut s = Store::create(dir.path().join("nb.folio"), StoreOptions::default()).unwrap();
        let p = s.create_page(None, "Doc").unwrap().id;
        (dir, s, p)
    }

    #[test]
    fn runner_snapshots_before_first_edit_on_close_and_on_interval() {
        let (_d, mut s, p) = store_with_page();
        let b0 = format!("{p}_b0");
        let now = 1_000 * MIN;
        let mut r = Runner::new(cfg(), now);
        // first edit: the page as it was is kept
        r.before_first_edit(&mut s, &p, now);
        assert_eq!(s.list_snapshots(&p).unwrap().len(), 1);
        s.update_block_text(&p, &b0, "edited").unwrap();
        r.tracker.note_edit(&p, now);
        // later edits of the same session do not snapshot again
        r.before_first_edit(&mut s, &p, now + SEC);
        assert_eq!(s.list_snapshots(&p).unwrap().len(), 1);
        // interval passed: an automatic snapshot with the edit
        r.poll(&mut s, now + 11 * MIN, true, &no_pending);
        let list = s.list_snapshots(&p).unwrap();
        assert_eq!(list.len(), 2);
        assert!(!r.tracker.is_dirty(&p));
        // closing a clean page does nothing
        r.page_closed(&mut s, &p, now + 12 * MIN);
        assert_eq!(s.list_snapshots(&p).unwrap().len(), 2);
        // edit, then close: snapshot right away (no interval)
        s.update_block_text(&p, &b0, "edited again").unwrap();
        r.tracker.note_edit(&p, now + 13 * MIN);
        r.page_closed(&mut s, &p, now + 13 * MIN + SEC);
        assert_eq!(s.list_snapshots(&p).unwrap().len(), 3);
        // quit with an unsnapshotted edit
        s.update_block_text(&p, &b0, "third").unwrap();
        r.tracker.note_edit(&p, now + 14 * MIN);
        r.on_stop(&mut s, now + 14 * MIN + SEC);
        assert_eq!(s.list_snapshots(&p).unwrap().len(), 4);
        assert!(r.last_error().is_none());
        assert!(s.list_snapshots(&p).unwrap().iter().all(|i| i.reason == SnapshotReason::Auto));
    }

    #[test]
    fn a_page_closed_without_real_changes_makes_no_snapshot() {
        let (_d, mut s, p) = store_with_page();
        let now = 1_000 * MIN;
        let mut r = Runner::new(cfg(), now);
        r.before_first_edit(&mut s, &p, now);
        // an edit that was undone: the content equals the snapshot
        r.tracker.note_edit(&p, now);
        r.page_closed(&mut s, &p, now + MIN);
        assert_eq!(s.list_snapshots(&p).unwrap().len(), 1);
        assert!(!r.tracker.is_dirty(&p));
    }

    #[test]
    fn sweep_prunes_purges_the_trash_and_reports_errors_without_panicking() {
        let (_d, mut s, p) = store_with_page();
        let old = s.create_page(None, "old").unwrap().id;
        s.create_snapshot_at(&p, SnapshotReason::Manual, None, 0).unwrap();
        s.trash_page(&old).unwrap();
        let mut r = Runner::new(cfg(), 0);
        let day = 86_400_000;
        // 31 days on: the trashed page is purged
        let real = web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).unwrap().as_millis() as i64;
        let rep = r.sweep(&mut s, real + 31 * day).unwrap();
        assert_eq!(rep.trash_pages_purged, 1);
        assert_eq!(s.counts().unwrap().pages, 1);
        assert!(r.last_error().is_none());
        // a snapshot of a page that does not exist is not reported as an error
        r.tracker.note_edit("gone", 0);
        r.page_closed(&mut s, "gone", real);
        assert!(r.last_error().is_none());
        assert!(!r.tracker.is_dirty("gone"));
    }
}
