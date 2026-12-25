//! Run a render on a thread of its own with a deadline.
//!
//! A thread cannot be killed: one that overruns its deadline is abandoned (it finishes on its own
//! and its result is dropped). To keep a hostile source from piling up abandoned threads, only
//! [`MAX_STUCK`] may be outstanding; past that, renders are refused until one of them ends.
//! A panic in the render is caught and reported as [`ProblemKind::Crashed`].

use folio_i18n::tr;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};
use std::sync::mpsc;
use web_time::Duration;

use crate::{Problem, ProblemKind};

/// Abandoned renders allowed at once.
pub const MAX_STUCK: usize = 3;
/// Stack of a render thread: deep but bounded recursion in the parsers has room, and an
/// overflow (which would abort the process) needs absurd nesting the size caps already refuse.
const STACK: usize = 64 * 1024 * 1024;

static STUCK: AtomicUsize = AtomicUsize::new(0);

/// Renders abandoned and still running.
pub fn stuck() -> usize {
    STUCK.load(Ordering::SeqCst)
}

/// In a browser there are no threads and a panic closes Folio: `f` runs here, and what is being drawn is written down
/// first. If it is still written the next time, that drawing closed Folio, and it is not tried again.
#[cfg(target_arch = "wasm32")]
pub fn run_here<T>(what: u64, f: impl FnOnce() -> T) -> Result<T, Problem> {
    const DRAWING: &str = "folio-drawing";
    const BROKE: &str = "folio-drawing-broke";
    let kept = web_sys::window().and_then(|w| w.local_storage().ok().flatten());
    let what = format!("{what:x}");
    if let Some(k) = &kept {
        if let Ok(Some(last)) = k.get_item(DRAWING) {
            let _ = k.set_item(BROKE, &last);
            let _ = k.remove_item(DRAWING);
        }
        if k.get_item(BROKE).ok().flatten().as_deref() == Some(what.as_str()) {
            return Err(Problem::new(ProblemKind::Crashed, tr!("editor-formula-err-guard-engine")));
        }
        let _ = k.set_item(DRAWING, &what);
    }
    let out = f();
    if let Some(k) = &kept {
        let _ = k.remove_item(DRAWING);
    }
    Ok(out)
}

/// `f` on a new thread, waiting at most `deadline` for it.
pub fn run<T: Send + 'static>(deadline: Duration, f: impl FnOnce() -> T + Send + 'static) -> Result<T, Problem> {
    if stuck() >= MAX_STUCK {
        return Err(Problem::new(ProblemKind::TimedOut, tr!("editor-formula-err-guard-busy")));
    }
    let (tx, rx) = mpsc::sync_channel(1);
    // 0: running, 1: finished, 2: abandoned by the caller.
    let state = Arc::new(AtomicU8::new(0));
    let flag = state.clone();
    let spawned = std::thread::Builder::new().name("folio-formula".into()).stack_size(STACK).spawn(move || {
        let out = catch_unwind(AssertUnwindSafe(f));
        if flag.swap(1, Ordering::SeqCst) == 2 {
            STUCK.fetch_sub(1, Ordering::SeqCst);
        }
        let _ = tx.send(out);
    });
    if spawned.is_err() {
        return Err(Problem::new(ProblemKind::Crashed, tr!("editor-formula-err-guard-start")));
    }
    match rx.recv_timeout(deadline) {
        Ok(Ok(v)) => Ok(v),
        Ok(Err(_)) => Err(Problem::new(ProblemKind::Crashed, tr!("editor-formula-err-guard-engine"))),
        Err(mpsc::RecvTimeoutError::Timeout) => {
            // Counted before the thread can see it abandoned, so its decrement never comes first.
            STUCK.fetch_add(1, Ordering::SeqCst);
            if state.compare_exchange(0, 2, Ordering::SeqCst, Ordering::SeqCst).is_err() {
                // It finished right at the deadline: take its result after all.
                STUCK.fetch_sub(1, Ordering::SeqCst);
                if let Ok(Ok(v)) = rx.recv() {
                    return Ok(v);
                }
                return Err(Problem::new(ProblemKind::Crashed, tr!("editor-formula-err-guard-engine")));
            }
            Err(Problem::new(ProblemKind::TimedOut, tr!("editor-formula-err-guard-slow", secs = deadline.as_secs() as i64)))
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => Err(Problem::new(ProblemKind::Crashed, tr!("editor-formula-err-guard-engine"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn results_panics_and_overruns() {
        assert_eq!(run(Duration::from_secs(2), || 7).unwrap(), 7);
        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(|_| {}));
        let e = run(Duration::from_secs(2), || -> u8 { panic!("boom") }).unwrap_err();
        std::panic::set_hook(prev);
        assert_eq!(e.kind, ProblemKind::Crashed);
        let e = run(Duration::from_millis(50), || std::thread::sleep(Duration::from_millis(400))).unwrap_err();
        assert_eq!(e.kind, ProblemKind::TimedOut);
        // The abandoned thread ends on its own and stops counting.
        std::thread::sleep(Duration::from_millis(700));
        assert_eq!(stuck(), 0);
    }
}
