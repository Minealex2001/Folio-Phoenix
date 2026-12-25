//! Keeping the calendars of accounts and the subscriptions up to date while a notebook is open,
//! whatever screen is showing.
//!
//! The notebook opens (or is unlocked): everything that refreshes by itself is fetched at once, then
//! what is due is looked at every minute. Closing or locking the notebook stops it. The calendar
//! screen asks here too: its «Sincronizar» button, a calendar of the list, and the changes made
//! there, which are sent at once. One sync per calendar at a time (a second one waits in
//! `cal_accounts`).

use folio_i18n::tr;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use web_time::Duration;

use folio_core::calendar::{Registry, Source};
use gpui::{AppContext as _, Context, EventEmitter, Task};

use crate::clock::Clock;
use crate::writer::WriterHandle;

/// How often what is due is looked at.
const TICK: Duration = Duration::from_secs(60);
/// The first sync after opening waits this long, so the notebook's own first reads go first.
const SETTLE: Duration = Duration::from_millis(1500);

pub enum CalSyncEvent {
    /// A calendar has new data (or a new state): what shows it reloads.
    Changed,
    /// The answer to a sync asked by hand.
    Report { ok: bool, message: String },
}

#[derive(Clone)]
struct Ctx {
    db: PathBuf,
    writer: WriterHandle,
    registry: Arc<Registry>,
}

/// A sync asked by hand: one message once all its calendars are done.
struct Batch {
    left: HashSet<String>,
    failed: Vec<(String, String)>,
    /// Only one calendar: the message names it.
    single: Option<String>,
}

#[derive(Clone)]
enum Which {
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

pub struct CalSync {
    ctx: Option<Ctx>,
    /// Bumped on every start and stop: answers for a notebook that closed are dropped.
    round: u64,
    running: HashSet<String>,
    /// Calendars to sync again when their running sync ends (a change was queued meanwhile).
    again: HashSet<String>,
    batch: Option<Batch>,
    _loop: Option<Task<()>>,
}

impl EventEmitter<CalSyncEvent> for CalSync {}

impl CalSync {
    pub fn new(_: &mut Context<Self>) -> Self {
        Self {
            ctx: None,
            round: 0,
            running: HashSet::new(),
            again: HashSet::new(),
            batch: None,
            _loop: None,
        }
    }

    /// A notebook is open: sync now and keep it up to date.
    pub fn start(&mut self, db: PathBuf, writer: WriterHandle, cx: &mut Context<Self>) {
        self.stop(cx);
        // A browser is not let into them: it shows what Folio read on a computer (`calendar/shared.rs` in the store).
        if cfg!(target_arch = "wasm32") || std::env::var_os("FOLIO_NO_CAL_SYNC").is_some() {
            return;
        }
        self.ctx = Some(Ctx {
            db,
            writer,
            registry: Arc::new(crate::cal_data::registry()),
        });
        self._loop = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SETTLE).await;
            if this
                .update(cx, |this, cx| this.run(Which::Opening, false, cx))
                .is_err()
            {
                return;
            }
            loop {
                cx.background_executor().timer(TICK).await;
                if this
                    .update(cx, |this, cx| this.run(Which::Due, false, cx))
                    .is_err()
                {
                    break;
                }
            }
        }));
    }

    /// The notebook closed or locked.
    pub fn stop(&mut self, cx: &mut Context<Self>) {
        self.round += 1;
        self.ctx = None;
        self._loop = None;
        self.running.clear();
        self.again.clear();
        self.batch = None;
        cx.notify();
    }

    /// Calendars syncing now.
    pub fn running(&self) -> &HashSet<String> {
        &self.running
    }

    /// A sync asked by hand is still going (the «Sincronizar» button turns).
    pub fn busy(&self) -> bool {
        self.batch.is_some()
    }

    /// «Sincronizar»: every calendar shown, with one message at the end.
    pub fn sync_shown(&mut self, cx: &mut Context<Self>) {
        if self.batch.is_some() {
            return;
        }
        self.run(Which::Shown, true, cx);
    }

    /// One calendar by hand («Actualizar ahora»), with a message.
    pub fn sync_one(&mut self, id: String, cx: &mut Context<Self>) {
        self.run(Which::One(id), true, cx);
    }

    /// Send a calendar's queued changes now, without a message (after a change made here). If it is
    /// syncing already, it syncs again when that ends.
    pub fn send_now(&mut self, id: String, cx: &mut Context<Self>) {
        if self.running.contains(&id) {
            self.again.insert(id);
            return;
        }
        self.run(Which::One(id), false, cx);
    }

    /// Another device brought calendars: read those never read here.
    pub fn read_new(&mut self, cx: &mut Context<Self>) {
        self.run(Which::New, false, cx);
    }

    fn run(&mut self, which: Which, by_hand: bool, cx: &mut Context<Self>) {
        let Some(ctx) = self.ctx.clone() else { return };
        let round = self.round;
        if by_hand {
            self.batch = Some(Batch {
                left: HashSet::new(),
                failed: Vec::new(),
                single: None,
            });
            cx.notify();
        }
        let db = ctx.db.clone();
        cx.spawn(async move |this, cx| {
            let sources = cx
                .background_spawn(async move {
                    crate::opener::open_reader(&db).and_then(|r| {
                        // Calendars of one's own are not allowed (any more) in this shared notebook.
                        if r.may(folio_store::Action::OwnCalendars) { r.cal_sources() } else { Ok(Vec::new()) }
                    })
                })
                .await;
            this.update(cx, |this, cx| {
                if this.round != round {
                    return;
                }
                let now = Clock::now().now_ms;
                let list: Vec<Source> = sources
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|s| pick(&which, s, now))
                    .collect();
                if by_hand {
                    let single = match &which {
                        Which::One(_) => list.first().map(|s| s.name.clone()),
                        _ => None,
                    };
                    if let Some(b) = &mut this.batch {
                        b.single = single;
                        b.left = list.iter().map(|s| s.id.clone()).collect();
                    }
                    if list.is_empty() {
                        this.batch = None;
                        let message = if matches!(which, Which::One(_)) {
                            tr!("cal-sync-gone")
                        } else {
                            tr!("cal-sync-nothing")
                        };
                        cx.emit(CalSyncEvent::Report {
                            ok: false,
                            message: message,
                        });
                        cx.notify();
                        return;
                    }
                }
                for src in list {
                    this.sync(ctx.clone(), src, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn sync(&mut self, ctx: Ctx, src: Source, cx: &mut Context<Self>) {
        if !self.running.insert(src.id.clone()) {
            // Already on its way: a sync by hand counts that one (it is in its list by id).
            return;
        }
        cx.notify();
        let round = self.round;
        let (id, name) = (src.id.clone(), src.name.clone());
        cx.spawn(async move |this, cx| {
            let Ctx {
                db,
                writer,
                registry,
            } = ctx.clone();
            let res = cx
                .background_spawn(async move {
                    crate::cal_accounts::refresh(&registry, &writer, &db, &src, Clock::now().now_ms)
                })
                .await;
            this.update(cx, |this, cx| {
                if this.round != round {
                    return;
                }
                this.running.remove(&id);
                if let Some(b) = &mut this.batch
                    && b.left.remove(&id)
                {
                    if let Err(e) = &res {
                        b.failed.push((name.clone(), e.message.clone()));
                    }
                    if b.left.is_empty() {
                        let b = this.batch.take().expect("batch");
                        cx.emit(report(&b));
                    }
                }
                cx.emit(CalSyncEvent::Changed);
                if this.again.remove(&id) {
                    this.send_now(id.clone(), cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

/// Can this event of an account be changed here? A browser has no way to send the change.
pub fn may_edit(it: &folio_core::calendar::ExternalItem) -> bool {
    it.editable && !cfg!(target_arch = "wasm32")
}

/// Whether `which` takes `s` at `now`. Hidden calendars only sync when asked by name.
fn pick(which: &Which, s: &Source, now: i64) -> bool {
    if crate::syscal::elsewhere(&s.provider) {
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

fn report(b: &Batch) -> CalSyncEvent {
    match (&b.single, b.failed.first()) {
        (Some(name), None) => CalSyncEvent::Report {
            ok: true,
            message: tr!("cal-sync-updated", name = name.as_str()),
        },
        (_, Some((name, why))) if b.single.is_some() => CalSyncEvent::Report {
            ok: false,
            message: tr!("cal-sync-one-failed", name = name.as_str(), why = why.as_str()),
        },
        (None, None) => CalSyncEvent::Report {
            ok: true,
            message: tr!("cal-sync-up-to-date"),
        },
        (_, Some((name, why))) => {
            let more = b.failed.len() - 1;
            let tail = match more {
                0 => String::new(),
                1 => format!(" {}", tr!("cal-sync-and-one")),
                n => format!(" {}", tr!("cal-sync-and-more", n = n)),
            };
            CalSyncEvent::Report {
                ok: false,
                message: tr!("cal-sync-failed", name = name.as_str(), why = why.as_str(), tail = tail.as_str()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn src(id: &str, visible: bool, every: u32, last: Option<i64>) -> Source {
        let mut s = crate::cal_data::new_source("ics", id, serde_json::json!({}), "blue", every, 0);
        s.id = id.into();
        s.visible = visible;
        s.last_attempt_ms = last;
        s
    }

    #[test]
    fn sync_opening_takes_everything_that_refreshes_by_itself() {
        let now = 10 * 60_000;
        // Synced a minute ago with a 15-minute interval: not due, but opening fetches it anyway.
        let recent = src("a", true, 15, Some(now - 60_000));
        assert!(!pick(&Which::Due, &recent, now));
        assert!(pick(&Which::Opening, &recent, now));
        // Hidden: not by itself, only when asked by name.
        let hidden = src("b", false, 15, None);
        assert!(!pick(&Which::Opening, &hidden, now));
        assert!(!pick(&Which::Shown, &hidden, now));
        assert!(pick(&Which::One("b".into()), &hidden, now));
        // «Solo a mano»: read once, then only by hand.
        let manual = src("c", true, 0, Some(1));
        assert!(!pick(&Which::Opening, &manual, now));
        assert!(pick(&Which::Shown, &manual, now));
        assert!(pick(&Which::Opening, &src("d", true, 0, None), now));
    }

    #[test]
    fn sync_reports_say_what_failed() {
        let msg = |b: Batch| match report(&b) {
            CalSyncEvent::Report { ok, message } => (ok, message),
            CalSyncEvent::Changed => unreachable!(),
        };
        let none = || HashSet::new();
        assert_eq!(
            msg(Batch {
                left: none(),
                failed: vec![],
                single: None
            }),
            (true, tr!("cal-sync-up-to-date"))
        );
        assert_eq!(
            msg(Batch {
                left: none(),
                failed: vec![],
                single: Some("Trabajo".into())
            }),
            (true, "«Trabajo» actualizado".into())
        );
        let two = vec![
            ("Trabajo".into(), "Sin conexión".into()),
            ("Casa".into(), "x".into()),
        ];
        assert_eq!(
            msg(Batch {
                left: none(),
                failed: two,
                single: None
            }),
            (
                false,
                "No se pudo sincronizar «Trabajo»: Sin conexión (y otro más)".into()
            )
        );
        let one = vec![("Casa".into(), "Sin conexión".into())];
        assert_eq!(
            msg(Batch {
                left: none(),
                failed: one,
                single: Some("Casa".into())
            }),
            (false, "«Casa»: Sin conexión".into())
        );
    }
}
