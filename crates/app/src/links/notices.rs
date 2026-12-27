//! Notices to a channel: a task is due, is new or is done, or something failed. One device sends them, the one where
//! the channel was connected last: two computers with the same notebook would say everything twice. What is said is
//! decided in `folio_connect::desk`.

use folio_connect::desk::{self, Chan};
use folio_connect::notice::Event;
use gpui::{AppContext as _, Context};

use super::{CHANNEL, Links, now_ms};
use crate::clock::Clock;
use crate::diag;

pub fn keep(c: &Chan) {
    crate::notebook_prefs::set_own(CHANNEL, &c.id, Some(c.to_json()));
}

/// It is this device that sends.
pub fn here(c: &Chan) -> bool {
    c.device == crate::meetings_glue::this_device()
}

pub fn channels() -> Vec<Chan> {
    crate::notebook_prefs::own(CHANNEL).into_iter().filter_map(|(id, v)| Chan::of(id, &v)).collect()
}

#[derive(Default)]
pub struct Channels {
    running: bool,
    /// The last thing a channel did not take, by its id.
    pub errors: std::collections::HashMap<String, String>,
}

impl Links {
    pub(super) fn look_channels(&mut self, cx: &mut Context<Self>) {
        let Some(ctx) = self.ctx.clone() else { return };
        let mine: Vec<Chan> = channels().into_iter().filter(here).collect();
        if mine.is_empty() || std::mem::replace(&mut self.channels.running, true) {
            return;
        }
        let stop = self.stop.clone();
        cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { {
                let clock = Clock::now();
                let minute = (clock.now_ms + clock.offset_ms).rem_euclid(24 * 3_600_000) / 60_000;
                desk::tell(&ctx, &mine, &desk::Now { ms: clock.now_ms, today: clock.today_iso(), minute })
            } }).await;
            this.update(cx, |this, cx| {
                if stop.load(std::sync::atomic::Ordering::Relaxed) {
                    return;
                }
                this.channels.running = false;
                match r {
                    Ok(list) => this.sent(list, cx),
                    Err(e) => diag::warn("links: could not look at the tasks", &[("error", diag::err(&e))]),
                }
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn sent(&mut self, list: Vec<(String, Option<String>)>, cx: &mut Context<Self>) {
        for (id, error) in list {
            match error {
                Some(e) => drop(self.channels.errors.insert(id, e)),
                None => drop(self.channels.errors.remove(&id)),
            }
            cx.notify();
        }
    }

    /// A copy or the sync failed: `text` says which, without names nor paths. Once a day.
    pub fn trouble(&mut self, text: String, cx: &mut Context<Self>) {
        let Some(ctx) = self.ctx.clone() else { return };
        let mine: Vec<Chan> = channels().into_iter().filter(|c| here(c) && c.events.contains(&Event::Trouble)).collect();
        if mine.is_empty() || !crate::notified::first(&format!("links-trouble {} {text}", Clock::now().today()), now_ms()) {
            return;
        }
        cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { mine.iter().map(|c| (c.id.clone(), desk::send(&ctx, c, std::slice::from_ref(&text)))).collect() }).await;
            this.update(cx, |this, cx| this.sent(r, cx)).ok();
        })
        .detach();
    }
}
