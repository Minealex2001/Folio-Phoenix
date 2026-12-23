use std::future::Future;
use std::time::Duration;

use tokio::sync::oneshot;
use wasm_bindgen::prelude::*;
use web_time::Instant;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_name = setTimeout)]
    fn set_timeout(f: &JsValue, ms: i32) -> JsValue;
}

pub(crate) fn spawn(f: impl Future<Output = ()> + 'static) {
    wasm_bindgen_futures::spawn_local(f);
}

pub(crate) use spawn as try_spawn;

/// Never happens: a panic ends the whole worker.
#[derive(Debug)]
pub(crate) enum Stopped {}

impl std::fmt::Display for Stopped {
    fn fmt(&self, _: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match *self {}
    }
}

impl std::error::Error for Stopped {}

pub(crate) async fn spawn_blocking<R>(f: impl FnOnce() -> R) -> Result<R, Stopped> {
    Ok(f())
}

/// What JavaScript gives stays out of the future, which has to be `Send` like tokio's.
pub(crate) fn sleep(d: Duration) -> impl Future<Output = ()> + Send {
    let (tx, rx) = oneshot::channel::<()>();
    let done = Closure::once_into_js(move || drop(tx));
    set_timeout(&done, i32::try_from(d.as_millis()).unwrap_or(i32::MAX));
    async move { drop(rx.await) }
}

#[derive(Debug)]
pub(crate) struct Elapsed;

impl std::fmt::Display for Elapsed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("it took too long")
    }
}

impl std::error::Error for Elapsed {}

pub(crate) async fn timeout<F: Future>(d: Duration, f: F) -> Result<F::Output, Elapsed> {
    tokio::select! {
        biased;
        r = f => Ok(r),
        _ = sleep(d) => Err(Elapsed),
    }
}

/// The only one used.
pub(crate) enum MissedTickBehavior {
    Delay,
}

pub(crate) struct Interval {
    next: Instant,
    every: Duration,
}

/// The first tick comes at once.
pub(crate) fn interval(every: Duration) -> Interval {
    Interval { next: Instant::now(), every }
}

impl Interval {
    pub(crate) fn set_missed_tick_behavior(&mut self, _: MissedTickBehavior) {}

    pub(crate) async fn tick(&mut self) {
        let wait = self.next.saturating_duration_since(Instant::now());
        if !wait.is_zero() {
            sleep(wait).await;
        }
        self.next = Instant::now() + self.every;
    }
}
