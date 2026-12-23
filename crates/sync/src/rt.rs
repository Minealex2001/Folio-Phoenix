//! Time and tasks: tokio's on a computer; in a browser, the worker's own (`rt/web.rs`), with the same calls. There
//! everything happens in that one thread, so "blocking" work is simply done.

#[cfg(target_arch = "wasm32")]
mod web;

#[cfg(target_arch = "wasm32")]
pub(crate) use web::*;

#[cfg(not(target_arch = "wasm32"))]
pub(crate) use tokio::{
    spawn,
    task::spawn_blocking,
    time::{MissedTickBehavior, interval, sleep, timeout},
};

/// [`spawn`], or nothing where there is no runtime (Folio is closing).
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn try_spawn(f: impl Future<Output = ()> + Send + 'static) {
    if let Ok(rt) = tokio::runtime::Handle::try_current() {
        rt.spawn(f);
    }
}
