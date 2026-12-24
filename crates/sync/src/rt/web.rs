use std::cell::Cell;
use std::future::Future;
use std::time::Duration;

use tokio::sync::oneshot;
use wasm_bindgen::prelude::*;
use web_time::Instant;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_name = setTimeout)]
    fn set_timeout(f: &JsValue, ms: i32) -> JsValue;

    type MessageChannel;
    #[wasm_bindgen(constructor)]
    fn new() -> MessageChannel;
    #[wasm_bindgen(method, getter)]
    fn port1(this: &MessageChannel) -> Port;
    #[wasm_bindgen(method, getter)]
    fn port2(this: &MessageChannel) -> Port;

    #[wasm_bindgen(js_name = MessagePort)]
    #[derive(Clone)]
    type Port;
    #[wasm_bindgen(method, setter)]
    fn set_onmessage(this: &Port, f: &JsValue);
    #[wasm_bindgen(method, js_name = postMessage)]
    fn post_message(this: &Port, v: &JsValue);
    #[wasm_bindgen(method)]
    fn close(this: &Port);
}

pub fn spawn(f: impl Future<Output = ()> + 'static) {
    wasm_bindgen_futures::spawn_local(f);
}

pub use spawn as try_spawn;

/// Never happens: a panic ends the whole worker.
#[derive(Debug)]
pub enum Stopped {}

impl std::fmt::Display for Stopped {
    fn fmt(&self, _: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match *self {}
    }
}

impl std::error::Error for Stopped {}

/// First the page draws and hears whoever uses it, if it has not for a while: a notebook that comes down is thousands of
/// these in a row.
pub async fn spawn_blocking<R>(f: impl FnOnce() -> R) -> Result<R, Stopped> {
    breathe().await;
    Ok(f())
}

/// Longer than this without letting go shows.
const BREATH: Duration = Duration::from_millis(8);

thread_local! {
    static BREATHED: Cell<Option<Instant>> = const { Cell::new(None) };
}

async fn breathe() {
    if BREATHED.get().is_some_and(|b| b.elapsed() < BREATH) {
        return;
    }
    turn().await;
    BREATHED.set(Some(Instant::now()));
}

/// The browser's next turn. By a message: its timers take a second each when the page is not the one looked at.
fn turn() -> impl Future<Output = ()> + Send {
    let (tx, rx) = oneshot::channel::<()>();
    let ways = MessageChannel::new();
    let near = ways.port1();
    near.set_onmessage(&Closure::once_into_js({
        let near = near.clone();
        move || {
            near.close();
            drop(tx);
        }
    }));
    ways.port2().post_message(&JsValue::NULL);
    async move { drop(rx.await) }
}

/// What JavaScript gives stays out of the future, which has to be `Send` like tokio's.
pub fn sleep(d: Duration) -> impl Future<Output = ()> + Send {
    let (tx, rx) = oneshot::channel::<()>();
    let done = Closure::once_into_js(move || drop(tx));
    set_timeout(&done, i32::try_from(d.as_millis()).unwrap_or(i32::MAX));
    async move { drop(rx.await) }
}

#[derive(Debug)]
pub struct Elapsed;

impl std::fmt::Display for Elapsed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("it took too long")
    }
}

impl std::error::Error for Elapsed {}

pub async fn timeout<F: Future>(d: Duration, f: F) -> Result<F::Output, Elapsed> {
    tokio::select! {
        biased;
        r = f => Ok(r),
        _ = sleep(d) => Err(Elapsed),
    }
}

/// The only one used.
pub enum MissedTickBehavior {
    Delay,
}

pub struct Interval {
    next: Instant,
    every: Duration,
}

/// The first tick comes at once.
pub fn interval(every: Duration) -> Interval {
    Interval { next: Instant::now(), every }
}

impl Interval {
    pub fn set_missed_tick_behavior(&mut self, _: MissedTickBehavior) {}

    pub async fn tick(&mut self) {
        let wait = self.next.saturating_duration_since(Instant::now());
        if !wait.is_zero() {
            sleep(wait).await;
        }
        self.next = Instant::now() + self.every;
    }
}
