//! `FOLIO_TRACE=1` prints what the editor and the list are doing to stderr
//! (used to check behaviour through the real window without screenshots).

use std::sync::OnceLock;
use std::time::Instant;

static START: OnceLock<Instant> = OnceLock::new();
static ON: OnceLock<bool> = OnceLock::new();

pub fn enabled() -> bool {
    *ON.get_or_init(|| std::env::var_os("FOLIO_TRACE").is_some_and(|v| v != "0" && !v.is_empty()))
}

pub fn log(msg: std::fmt::Arguments) {
    let t = START.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.0;
    eprintln!("[trace {t:9.1}] {msg}");
}

#[macro_export]
macro_rules! trace {
    ($($arg:tt)*) => {
        if $crate::trace::enabled() {
            $crate::trace::log(format_args!($($arg)*));
        }
    };
}
