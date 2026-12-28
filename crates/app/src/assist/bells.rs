//! Its timers and alarms: kept in `assist.json`, so that they sound also if Folio was closed and opened meanwhile.

use std::cell::RefCell;
use std::time::Duration;

use folio_i18n::tr;
use gpui::{App, Task};

use super::likes::{self, Bell};

/// One that should have sounded while Folio was closed is still told, up to here.
const LATE_MS: i64 = 12 * 3_600_000;

thread_local! {
    static WAIT: RefCell<Option<Task<()>>> = const { RefCell::new(None) };
}

fn now() -> i64 {
    crate::clock::Clock::now().now_ms
}

pub fn timer(seconds: u32, cx: &mut App) -> Bell {
    add(now() + i64::from(seconds) * 1000, false, cx)
}

/// At the next time it is that hour here.
pub fn alarm(hour: u32, minute: u32, cx: &mut App) -> Bell {
    let c = crate::clock::Clock::now();
    add(next_at(c.now_ms, c.offset_ms, hour, minute), true, cx)
}

fn next_at(now_ms: i64, offset_ms: i64, hour: u32, minute: u32) -> i64 {
    const DAY: i64 = 86_400_000;
    let local = now_ms + offset_ms;
    let at = local.div_euclid(DAY) * DAY + i64::from(hour * 60 + minute) * 60_000;
    (if at > local { at } else { at + DAY }) - offset_ms
}

fn add(at: i64, alarm: bool, cx: &mut App) -> Bell {
    let id = likes::get(cx).bells.iter().map(|b| b.id).max().unwrap_or(0) + 1;
    let b = Bell { id, at, alarm };
    let kept = b.clone();
    likes::change(cx, |l| l.bells.push(kept));
    crate::diag::info("assistant: timer set", &[("alarm", alarm.into()), ("in_s", ((at - now()) / 1000).into())]);
    wait(cx);
    b
}

pub fn stop(id: u64, cx: &mut App) {
    likes::change(cx, |l| l.bells.retain(|b| b.id != id));
    wait(cx);
}

/// Wait for the next one. (Not in one go: while the computer sleeps this clock stands still.)
pub fn wait(cx: &mut App) {
    let Some(next) = likes::get(cx).bells.iter().map(|b| b.at).min() else {
        WAIT.with(|w| drop(w.take()));
        return;
    };
    let task = cx.spawn(async move |cx| {
        loop {
            let left = next - now();
            if left <= 0 {
                break;
            }
            cx.background_executor().timer(Duration::from_millis(left.min(15_000) as u64)).await;
        }
        cx.update(ring);
    });
    WAIT.with(|w| drop(w.replace(Some(task))));
}

fn ring(cx: &mut App) {
    let t = now();
    let l = likes::get(cx);
    let due: Vec<Bell> = l.bells.iter().filter(|b| b.at <= t).cloned().collect();
    if !due.is_empty() {
        likes::change(cx, |l| l.bells.retain(|b| b.at > t));
    }
    for b in due.iter().filter(|b| t - b.at < LATE_MS) {
        crate::diag::info("assistant: timer over", &[("alarm", b.alarm.into()), ("late_s", ((t - b.at) / 1000).into())]);
        let (title, at) = if b.alarm { (tr!("assist-an-alarm"), hm(b.at)) } else { (tr!("assist-pc-timer-over"), hm(b.at)) };
        crate::tray::notify(&title, &at);
        // Three times: a notification may come in silence.
        cx.spawn(async move |cx| {
            let h = super::hands::hands();
            for _ in 0..3 {
                h.chime(folio_hands::Chime::Done);
                cx.background_executor().timer(Duration::from_millis(1400)).await;
            }
        })
        .detach();
    }
    // (outside this task: it is replaced)
    cx.defer(wait);
}

/// «7:00»
pub fn hm(at: i64) -> String {
    let c = crate::clock::Clock::now();
    let m = (at + c.offset_ms).rem_euclid(86_400_000) / 60_000;
    format!("{}:{:02}", m / 60, m % 60)
}

/// What is left: «9:58».
pub fn left(until: i64) -> String {
    let s = ((until - now()) as f64 / 1000.).ceil().max(0.) as i64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_alarm_is_the_next_time_it_is_that_hour() {
        const H: i64 = 3_600_000;
        // 10:00 in UTC, 12:00 here.
        let now = 20_000 * 24 * H + 10 * H;
        assert_eq!(next_at(now, 2 * H, 13, 30), now + H + H / 2);
        assert_eq!(next_at(now, 2 * H, 7, 0), now + 19 * H);
        assert_eq!(next_at(now, 2 * H, 12, 0), now + 24 * H);
    }
}
