//! Notices to a channel: a task is due, is new or is done, or something failed. One device sends them, the one where
//! the channel was connected last: two computers with the same notebook would say everything twice.

use folio_connect::notice::{Channel, Event, Task as Note, Watch};
use folio_i18n::tr;
use gpui::{AppContext as _, Context};
use serde_json::{Value, json};
use web_time::Duration;

use super::{CHANNEL, Ctx, Links, now_ms};
use crate::clock::Clock;
use crate::diag;

/// What was already told, in the notebook and only on this device.
const KV: &str = "local.links.told";
/// The comments of the last days already told.
const KV_SAID: &str = "local.links.said";
/// A task without a time is told from this hour of its day.
const MORNING: i64 = 9;
/// More than these of the same kind at once are one message.
const FEW: usize = 3;

#[derive(Clone, Debug, PartialEq)]
pub struct Chan {
    pub id: String,
    pub channel: Channel,
    pub events: Vec<Event>,
    /// Only this page and those under it.
    pub page: Option<String>,
    /// The device that sends.
    pub device: String,
}

impl Chan {
    pub fn new(channel: Channel) -> Self {
        Self { id: crate::ids::uuid_v4(), channel, events: vec![Event::Due, Event::Done], page: None, device: crate::meetings_glue::this_device() }
    }

    fn of(id: String, v: &Value) -> Option<Self> {
        let s = |k: &str| v.get(k).and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string);
        Some(Self {
            id,
            channel: Channel::parse(&s("channel")?)?,
            events: v.get("events").and_then(Value::as_array).map(|a| a.iter().filter_map(|e| Event::parse(e.as_str()?)).collect()).unwrap_or_default(),
            page: s("page"),
            device: s("device").unwrap_or_default(),
        })
    }

    pub fn keep(&self) {
        let events: Vec<&str> = self.events.iter().map(|e| e.id()).collect();
        crate::notebook_prefs::set_own(CHANNEL, &self.id, Some(json!({"channel": self.channel.id(), "events": events, "page": self.page, "device": self.device})));
    }

    pub fn here(&self) -> bool {
        self.device == crate::meetings_glue::this_device()
    }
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

/// What to say of `list`, tasks of one kind.
fn lines(event: Event, list: &[(&str, &str)]) -> Vec<String> {
    let one = |title: &str, page: &str| match event {
        Event::Due => tr!("connect-say-due", title = title, page = page),
        Event::New => tr!("connect-say-new", title = title, page = page),
        _ => tr!("connect-say-done", title = title, page = page),
    };
    if list.len() <= FEW {
        return list.iter().map(|(t, p)| one(t, p)).collect();
    }
    vec![match event {
        Event::Due => tr!("connect-say-due-many", n = list.len()),
        Event::New => tr!("connect-say-new-many", n = list.len()),
        _ => tr!("connect-say-done-many", n = list.len()),
    }]
}

/// Look at the tasks and say what happened. Blocking. The channels that failed, with why.
fn tell(ctx: &Ctx, chans: &[Chan]) -> anyhow::Result<Vec<(String, Option<String>)>> {
    let s = crate::opener::open_reader(&ctx.db)?;
    let clock = Clock::now();
    let today = clock.today_iso();
    let minute = (clock.now_ms + clock.offset_ms).rem_euclid(24 * 3_600_000) / 60_000;
    let rows = s.tasks(folio_store::TaskFilter::All, &today, None)?;
    let tasks: Vec<Note> = rows
        .iter()
        .map(|t| {
            let time = t.raw.as_deref().and_then(folio_interop::task_block::parse).and_then(|d| d.due_time().map(str::to_string));
            let at = time.and_then(|x| Some(x.get(..2)?.parse::<i64>().ok()? * 60 + x.get(3..5)?.parse::<i64>().ok()?)).unwrap_or(MORNING * 60);
            let late = t.due.as_deref().and_then(|d| d.get(..10)).is_some_and(|d| d < today.as_str() || d == today && minute >= at);
            Note { id: t.block_id.clone(), page: t.page_id.clone(), title: t.text.clone(), done: t.done, late }
        })
        .collect();
    let kept = s.kv_get(KV)?.and_then(|b| String::from_utf8(b).ok());
    let mut watch = kept.as_deref().and_then(Watch::read).unwrap_or_default();
    let before = watch.clone();
    let happened = watch.look(&tasks, kept.is_none());
    let mut out = Vec::new();
    // Kept before anything is sent: told once at most, whatever happens meanwhile.
    if kept.is_none() || watch != before {
        let text = watch.write();
        super::job(ctx, "links: told", move |s| s.kv_set(KV, text.as_bytes())).map_err(|_| anyhow::anyhow!("not kept"))?;
    }
    let comments = new_comments(ctx, &s, clock.now_ms)?;
    if happened.is_empty() && comments.is_empty() {
        return Ok(out);
    }
    for c in chans {
        let under = c.page.as_deref().map(|p| s.quill_live_subtree(p)).transpose()?;
        let mut say = Vec::new();
        for e in [Event::Due, Event::New, Event::Done] {
            let list: Vec<(&str, &str)> = happened
                .iter()
                .filter(|(x, n)| *x == e && c.events.contains(x) && under.as_ref().is_none_or(|u| u.contains(&tasks[*n].page)))
                .map(|(_, n)| (tasks[*n].title.trim(), rows[*n].page_title.trim()))
                .collect();
            if !list.is_empty() {
                say.extend(lines(e, &list));
            }
        }
        if c.events.contains(&Event::Comment) {
            let mut pages: Vec<(&str, usize)> = Vec::new();
            for (_, _, title) in comments.iter().filter(|(_, p, _)| under.as_ref().is_none_or(|u| u.contains(p))) {
                match pages.iter_mut().find(|(t, _)| *t == title.trim()) {
                    Some((_, n)) => *n += 1,
                    None => pages.push((title.trim(), 1)),
                }
            }
            say.extend(pages.into_iter().map(|(page, n)| tr!("connect-say-comment", n = n, page = page)));
        }
        if !say.is_empty() {
            out.push((c.id.clone(), send(ctx, c, &say)));
        }
    }
    Ok(out)
}

/// What was said in the pages and not told yet. Some of it comes late, from a device that was not connected: it is known
/// by what it is, not by when it was.
fn new_comments(ctx: &Ctx, s: &folio_store::Store, now: i64) -> anyhow::Result<Vec<(String, String, String)>> {
    const DAYS: i64 = 3 * 24 * 3_600_000;
    let recent = s.talk_comments_since(now - DAYS)?;
    let kept: Option<Vec<String>> = s.kv_get(KV_SAID)?.and_then(|b| serde_json::from_slice(&b).ok());
    let ids: Vec<String> = recent.iter().map(|r| r.0.clone()).collect();
    if kept.as_ref() != Some(&ids) {
        let text = serde_json::to_vec(&ids)?;
        super::job(ctx, "links: told", move |s| s.kv_set(KV_SAID, &text)).map_err(|_| anyhow::anyhow!("not kept"))?;
    }
    let Some(kept) = kept else { return Ok(Vec::new()) };
    Ok(recent.into_iter().filter(|r| !kept.contains(&r.0)).collect())
}

/// Send some lines; why not, when it could not. Blocking.
pub fn send(ctx: &Ctx, c: &Chan, say: &[String]) -> Option<String> {
    let Some(address) = ctx.secret(&c.id) else { return Some(tr!("connect-no-key", name = c.channel.name())) };
    let r = c.channel.send(&address, &say.join("\n"), None);
    let r = match r {
        Err(folio_connect::Error::Busy(s)) if s <= 30 => {
            std::thread::sleep(Duration::from_secs(s.max(1)));
            c.channel.send(&address, &say.join("\n"), None)
        }
        r => r,
    };
    diag::info("links: notice", &[("channel", diag::Value::Word(c.channel.id())), ("lines", say.len().into()), ("sent", r.is_ok().into())]);
    r.err().map(|e| {
        diag::warn("links: notice not taken", &[("channel", diag::Value::Word(c.channel.id())), ("error", diag::err(&e))]);
        e.message()
    })
}

/// A channel was connected: what happened until now is not news.
pub fn forget_told(ctx: &Ctx) {
    if channels().iter().filter(|c| c.here()).count() <= 1 {
        let _ = ctx.writer.run_job("links: told", |s| {
            s.kv_delete(KV)?;
            s.kv_delete(KV_SAID)
        });
    }
}

impl Links {
    pub(super) fn look_channels(&mut self, cx: &mut Context<Self>) {
        let Some(ctx) = self.ctx.clone() else { return };
        let mine: Vec<Chan> = channels().into_iter().filter(Chan::here).collect();
        if mine.is_empty() || std::mem::replace(&mut self.channels.running, true) {
            return;
        }
        let stop = self.stop.clone();
        cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { tell(&ctx, &mine) }).await;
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
        let mine: Vec<Chan> = channels().into_iter().filter(|c| c.here() && c.events.contains(&Event::Trouble)).collect();
        if mine.is_empty() || !crate::notified::first(&format!("links-trouble {} {text}", Clock::now().today()), now_ms()) {
            return;
        }
        cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { mine.iter().map(|c| (c.id.clone(), send(&ctx, c, std::slice::from_ref(&text)))).collect() }).await;
            this.update(cx, |this, cx| this.sent(r, cx)).ok();
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn many_at_once_are_one_message() {
        assert_eq!(lines(Event::New, &[("a", "p"), ("b", "p")]).len(), 2);
        assert_eq!(lines(Event::Done, &[("a", "p"); 9]).len(), 1);
    }

    #[test]
    fn a_channel_is_kept_whole() {
        let c = Chan { id: "x".into(), channel: Channel::Teams, events: vec![Event::Due, Event::Trouble], page: Some("p".into()), device: "d".into() };
        let v = json!({"channel": "teams", "events": ["due", "trouble", "other"], "page": "p", "device": "d"});
        assert_eq!(Chan::of("x".into(), &v), Some(c));
        assert_eq!(Chan::of("x".into(), &json!({"channel": "irc"})), None);
    }
}
