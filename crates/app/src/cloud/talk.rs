//! What the people of a shared notebook say to each other (`folio_store::talk`; mockup `crates/ui/mockup/conectar/`):
//! the comments of the page and the chat of the notebook, in the right panel, and the words commented on in the page.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use folio_i18n::tr;
use folio_store::{About, QUOTE_MAX, Said, Store, TALK_MAX, Thread, Unread};
use folio_ui::forms::Segmented;
use folio_ui::motion::fade_in;
use folio_ui::prelude::*;
use folio_ui::primitives::{Avatar, Button, Counter, IconButton};
use folio_ui::{Tokens, tokens, touch};
use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, FontWeight, Hsla, Render, ScrollHandle, SharedString, Subscription, Task, WeakEntity, Window, div, px};
use web_time::Duration;

use super::share::called;
use super::share_dialog::person_color;
use crate::app::{Dest, FolioApp};
use crate::clock::{Clock, relative};
use crate::remarks::Remark;
use crate::textarea::{FieldEvent, TextArea};

/// The right panel's comments and chat.
pub const TAB_TALK: usize = 5;
/// Messages of the chat that are shown.
const CHAT_MAX: usize = 300;
/// Names of the people who were ever here, to say who wrote something with no connection, or after they left.
const KV_NAMES: &str = "local.people";
const WAIT: Duration = Duration::from_secs(20);

#[derive(Default)]
pub struct TalkUi {
    panel: Option<Entity<TalkPanel>>,
    data: Rc<Data>,
    /// What `data` was read for: the notebook's file, and the page.
    of: Option<(std::path::PathBuf, Option<String>)>,
    /// Being read; and something changed meanwhile.
    task: Option<Task<()>>,
    again: bool,
    /// Where the cursor was when its words were looked for a comment.
    caret: Option<(String, usize, usize)>,
    /// The last thing told with a notice (unix ms), so each is told once.
    told: i64,
    toast: Option<u64>,
}

/// What is known of the open notebook.
#[derive(Default)]
struct Data {
    me: String,
    names: HashMap<String, String>,
    page: Option<String>,
    threads: Vec<Thread>,
    chat: Vec<Said>,
    unread: Unread,
    /// The last thing another said, and whether it was in the chat.
    last: Option<(Said, Option<String>)>,
}

impl Data {
    fn read(s: &Store, page: Option<String>) -> anyhow::Result<Self> {
        let me = s.actor().member;
        let threads = page.as_deref().map(|p| s.talk_threads(p)).transpose()?.unwrap_or_default();
        let last = s.talk_last_of_others()?;
        Ok(Self { me, names: names(s), page, threads, chat: s.talk_chat(CHAT_MAX)?, unread: s.talk_unread()?, last })
    }

    fn any(&self) -> bool {
        !self.chat.is_empty() || !self.threads.is_empty() || self.last.is_some()
    }

    fn news(&self) -> usize {
        self.unread.chat + self.unread.pages.values().sum::<usize>()
    }
}

fn names(s: &Store) -> HashMap<String, String> {
    s.kv_get(KV_NAMES).ok().flatten().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

impl FolioApp {
    /// There is somebody to talk to in the open notebook, or something was said in it.
    pub(crate) fn can_talk(&self, cx: &gpui::App) -> bool {
        self.can_share(cx) && self.talk_here()
    }

    pub(crate) fn talk_here(&self) -> bool {
        !self.is_locked() && (self.cloud_people_names().len() > 1 || self.cloud_ui.talk.data.any())
    }

    pub(crate) fn talk_news(&self) -> bool {
        self.cloud_ui.talk.data.news() > 0
    }

    pub(crate) fn talk_panel(&self) -> Option<Entity<TalkPanel>> {
        self.cloud_ui.talk.panel.clone()
    }

    /// Open the panel. `about`: words to comment on (their block, and what they say).
    pub(crate) fn talk_open(&mut self, chat: Option<bool>, about: Option<(String, String)>, cx: &mut Context<Self>) {
        if !self.can_talk(cx) {
            return;
        }
        let panel = self.cloud_ui.talk.panel.clone().unwrap_or_else(|| {
            let app = cx.weak_entity();
            cx.new(|cx| TalkPanel::new(app, cx))
        });
        self.cloud_ui.talk.panel = Some(panel.clone());
        let data = self.cloud_ui.talk.data.clone();
        // With no news of the page, the news of the chat are what is wanted.
        let here = data.page.as_ref().is_some_and(|p| data.unread.pages.contains_key(p));
        let chat = if about.is_some() { Some(false) } else { chat.or((data.unread.chat > 0 && !here).then_some(true)) };
        panel.update(cx, |p, cx| {
            p.told(data, cx);
            if let Some(c) = chat.or((!self.page_chrome()).then_some(true)) {
                p.chat = c;
            }
            if let (Some(a), Some(page)) = (about, p.data.page.clone()) {
                p.write_about(page, a.0, a.1, cx);
            }
            p.settle_down(cx);
            // (on a phone the keyboard would cover what is to be read)
            p.focus |= p.chat && tokens(cx).phone.is_none();
        });
        self.set_panel_tab(TAB_TALK, cx);
        if !self.panel.is_open() {
            self.set_panel(true, cx);
        }
        if let Some(id) = self.cloud_ui.talk.toast.take() {
            self.dismiss_toast(id, cx);
        }
        self.talk_seen(cx);
        cx.notify();
    }

    /// The panel shows what is being read now.
    fn talk_on_screen(&self) -> bool {
        self.panel.is_open() && self.panel_tab == TAB_TALK && self.side_panel_shown()
    }

    /// Called with every frame of the window: cheap unless the notebook or the page is another.
    pub(crate) fn talk_follow(&mut self, cx: &mut Context<Self>) {
        let of = self.db.clone().filter(|_| !self.is_locked() && !self.in_memory).map(|d| (d, self.current_page_id().map(str::to_string)));
        if of == self.cloud_ui.talk.of {
            self.talk_caret(cx);
            return;
        }
        let same = of.as_ref().map(|o| &o.0) == self.cloud_ui.talk.of.as_ref().map(|o| &o.0);
        if !same {
            self.talk_leave(cx);
        }
        self.cloud_ui.talk.of = of;
        self.talk_reload(cx);
    }

    /// Nothing of a notebook stays on screen.
    pub(super) fn talk_leave(&mut self, cx: &mut Context<Self>) {
        let toast = self.cloud_ui.talk.toast.take();
        self.cloud_ui.talk = TalkUi::default();
        if self.panel_tab == TAB_TALK {
            self.set_panel_tab(0, cx);
        }
        if let Some(id) = toast {
            self.dismiss_toast(id, cx);
        }
        self.page.update(cx, |p, cx| p.set_remarks(HashMap::new(), cx));
    }

    /// Read again what is said.
    pub(crate) fn talk_reload(&mut self, cx: &mut Context<Self>) {
        let Some((db, page)) = self.cloud_ui.talk.of.clone() else { return };
        let Some(w) = self.writer.clone() else { return };
        if self.cloud_ui.talk.task.is_some() {
            self.cloud_ui.talk.again = true;
            return;
        }
        self.cloud_ui.talk.task = Some(cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { w.run_job_now("talk", move |s| Data::read(s, page)).recv_timeout(WAIT) }).await;
            this.update(cx, |this, cx| {
                this.cloud_ui.talk.task = None;
                if this.cloud_ui.talk.of.as_ref().is_none_or(|o| o.0 != db) {
                    return;
                }
                match r {
                    Ok(Ok(d)) => this.talk_came(d, cx),
                    Ok(Err(e)) => crate::diag::warn("talk: could not be read", &[("error", crate::diag::text(&e))]),
                    Err(_) => {}
                }
                if std::mem::take(&mut this.cloud_ui.talk.again) {
                    this.talk_reload(cx);
                }
            })
            .ok();
        }));
    }

    fn talk_came(&mut self, d: Data, cx: &mut Context<Self>) {
        let last = d.last.as_ref().map_or(1, |l| l.0.at.max(1));
        self.cloud_ui.talk.data = Rc::new(d);
        let data = self.cloud_ui.talk.data.clone();
        if let Some(p) = self.cloud_ui.talk.panel.clone() {
            p.update(cx, |p, cx| p.told(data.clone(), cx));
        }
        self.talk_marks(cx);
        let news = last > self.cloud_ui.talk.told;
        self.cloud_ui.talk.told = self.cloud_ui.talk.told.max(last);
        if news && data.news() > 0 {
            self.talk_notice(cx);
        }
        self.talk_seen(cx);
        cx.notify();
    }

    /// Somebody said something: a notice with who, not what; outside Folio only if nobody is looking at it.
    fn talk_notice(&mut self, cx: &mut Context<Self>) {
        let data = self.cloud_ui.talk.data.clone();
        let Some((said, page)) = data.last.clone() else { return };
        let looking = cx.active_window().is_some();
        let chat = page.is_none();
        let shown = self.talk_on_screen() && self.cloud_ui.talk.panel.as_ref().is_some_and(|p| p.read(cx).chat == chat) && (chat || page == data.page);
        if looking && shown {
            return;
        }
        // Who it is may not be known yet, just after opening it: it is told then.
        if !self.cloud_people_names().contains_key(&said.member) && !data.names.contains_key(&said.member) {
            self.cloud_ui.talk.told = 0;
            return;
        }
        // (when a notebook opens, only what was not told in another run)
        if !crate::notified::first(&format!("talk {}", said.id), Clock::now().now_ms) {
            return;
        }
        let who = self.talk_name(&said.member);
        let text = if chat { tr!("cloud-talk-new-chat", who = who.as_str()) } else { tr!("cloud-talk-new-comment", who = who.as_str()) };
        if !looking {
            crate::tray::notify("Folio", &text);
        }
        if let Some(id) = self.cloud_ui.talk.toast.take() {
            self.dismiss_toast(id, cx);
        }
        let go: crate::toasts::ToastFn = Rc::new(move |this: &mut Self, cx: &mut Context<Self>| {
            if let Some(p) = page.clone().filter(|p| this.current_page_id() != Some(p.as_str())) {
                this.go_to(&p, Dest::Current, None, false, cx);
            }
            this.talk_open(Some(chat), None, cx);
        });
        self.cloud_ui.talk.toast = Some(self.toast_sticky(text, IconName::MessageSquare, tr!("cloud-share-see"), go, Duration::from_secs(10), cx));
    }

    fn talk_name(&self, member: &str) -> String {
        self.cloud_people_names().remove(member).or_else(|| self.cloud_ui.talk.data.names.get(member).cloned()).unwrap_or_else(|| tr!("cloud-share-somebody"))
    }

    /// What is on screen has been read.
    pub(crate) fn talk_seen(&mut self, cx: &mut Context<Self>) {
        let ui = &self.cloud_ui.talk;
        let (Some(p), Some(w)) = (ui.panel.as_ref().filter(|_| self.talk_on_screen() && cx.active_window().is_some()), self.writer.clone()) else { return };
        let page = if p.read(cx).chat { None } else { ui.data.page.clone() };
        let new = match &page {
            None if p.read(cx).chat => ui.data.unread.chat > 0,
            None => false,
            Some(p) => ui.data.unread.pages.contains_key(p),
        };
        if new {
            let rx = w.run_job_now("talk read", move |s| s.talk_mark_read(page.as_deref()));
            self.talk_after(rx, cx);
        }
    }

    fn talk_after<T: Send + 'static>(&mut self, rx: crate::threads::Receiver<Result<T, String>>, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { rx.recv_timeout(WAIT) }).await;
            this.update(cx, |this, cx| {
                if let Ok(Err(e)) = r {
                    crate::diag::warn("talk: could not be kept", &[("error", crate::diag::text(&e))]);
                    this.toast_error(tr!("cloud-talk-failed"), cx);
                }
                if let Some(e) = this.cloud.read(cx).engine() {
                    e.nudge();
                }
                this.talk_reload(cx);
            })
            .ok();
        })
        .detach();
    }

    fn talk_do(&mut self, f: impl FnOnce(&mut Store) -> anyhow::Result<()> + Send + 'static, cx: &mut Context<Self>) {
        let Some(w) = self.writer.clone() else { return };
        let rx = w.run_job_now("talk", f);
        self.talk_after(rx, cx);
    }

    /// The words of the page that have a comment.
    fn talk_marks(&mut self, cx: &mut Context<Self>) {
        let ui = &self.cloud_ui.talk;
        let on = ui.panel.as_ref().filter(|p| self.talk_on_screen() && !p.read(cx).chat).and_then(|p| p.read(cx).sel.clone());
        let mut out: HashMap<String, Vec<Remark>> = HashMap::new();
        for t in ui.data.threads.iter().filter(|t| !t.done && !t.quote.is_empty()) {
            out.entry(t.block.clone()).or_default().push(Remark { thread: t.first.id.clone(), quote: t.quote.clone(), on: on.as_ref() == Some(&t.first.id) });
        }
        let can = self.can_talk(cx);
        self.page.update(cx, |p, cx| {
            p.set_remarks(out, cx);
            p.set_commentable(can, cx);
        });
    }

    /// The cursor went into words with a comment: it is the one read.
    fn talk_caret(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.cloud_ui.talk.panel.clone().filter(|_| self.talk_on_screen()) else { return };
        let caret = self.page.read(cx).caret(cx);
        if caret == self.cloud_ui.talk.caret {
            return;
        }
        self.cloud_ui.talk.caret = caret;
        if let Some(id) = self.page.read(cx).remark_here(cx).filter(|id| p.read(cx).sel.as_ref() != Some(id)) {
            p.update(cx, |p, cx| p.select(Some(id), cx));
            self.talk_marks(cx);
        }
    }

    /// Who is here changed: their names are kept with the notebook.
    pub(super) fn talk_people(&mut self, cx: &mut Context<Self>) {
        let now = self.cloud_people_names();
        if now.iter().all(|(k, v)| self.cloud_ui.talk.data.names.get(k) == Some(v)) {
            self.talk_marks(cx);
            return;
        }
        self.talk_do(
            move |s| {
                let mut all = names(s);
                all.extend(now);
                s.kv_set(KV_NAMES, &serde_json::to_vec(&all)?)
            },
            cx,
        );
    }
}

/// What the field of the comments is for.
#[derive(Clone, PartialEq)]
enum Writing {
    New { page: String, block: String, quote: String },
    Answer(String),
    /// Changing what was said.
    Again(String),
}

pub struct TalkPanel {
    app: WeakEntity<FolioApp>,
    data: Rc<Data>,
    chat: bool,
    /// Those resolved.
    done: bool,
    sel: Option<String>,
    writing: Option<Writing>,
    area: Entity<TextArea>,
    say: Entity<TextArea>,
    /// A message of the chat being changed.
    again: Option<String>,
    /// Give the keys to a field with the next frame.
    focus: bool,
    pub(crate) scroll: ScrollHandle,
    epoch: usize,
    _subs: Vec<Subscription>,
}

impl TalkPanel {
    fn new(app: WeakEntity<FolioApp>, cx: &mut Context<Self>) -> Self {
        let area = cx.new(|cx| TextArea::new("talk-comment", &tr!("cloud-talk-comment-hint"), cx).max_chars(TALK_MAX).max_lines(8).chat());
        let say = cx.new(|cx| TextArea::new("talk-say", &tr!("cloud-talk-say-hint"), cx).max_chars(TALK_MAX).max_lines(8).chat());
        let subs = vec![
            cx.subscribe(&area, |this, _, ev: &FieldEvent, cx| match ev {
                FieldEvent::Submit => this.send_comment(cx),
                FieldEvent::Escape => this.stop_writing(cx),
                FieldEvent::Changed => cx.notify(),
            }),
            cx.subscribe(&say, |this, _, ev: &FieldEvent, cx| match ev {
                FieldEvent::Submit => this.send_chat(cx),
                FieldEvent::Escape if this.again.take().is_some() => {
                    this.say.update(cx, |a, cx| a.clear(cx));
                    cx.notify();
                }
                FieldEvent::Escape => {}
                FieldEvent::Changed => cx.notify(),
            }),
        ];
        Self { app, data: Default::default(), chat: false, done: false, sel: None, writing: None, area, say, again: None, focus: false, scroll: ScrollHandle::new(), epoch: 0, _subs: subs }
    }

    fn told(&mut self, d: Rc<Data>, cx: &mut Context<Self>) {
        if d.page != self.data.page {
            (self.sel, self.done) = (None, false);
            // (what was being written stays: it says which page it is about)
        }
        let more = d.chat.last().map(|m| &m.id) != self.data.chat.last().map(|m| &m.id);
        self.data = d;
        if more && self.chat {
            self.settle_down(cx);
        }
        cx.notify();
    }

    /// The chat is read from its end.
    fn settle_down(&mut self, cx: &mut Context<Self>) {
        if self.chat {
            self.scroll.scroll_to_bottom();
            cx.notify();
        }
    }

    fn select(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        self.sel = id;
        self.chat = false;
        cx.notify();
    }

    fn write(&mut self, w: Writing, text: &str, cx: &mut Context<Self>) {
        let hint = match &w {
            Writing::New { .. } => tr!("cloud-talk-comment-hint"),
            _ => tr!("cloud-talk-answer"),
        };
        self.area.update(cx, |a, cx| {
            a.set_placeholder(&hint, cx);
            a.set_value(text, cx);
        });
        self.writing = Some(w);
        self.focus = true;
        cx.notify();
    }

    fn write_about(&mut self, page: String, block: String, quote: String, cx: &mut Context<Self>) {
        self.done = false;
        let quote: String = quote.trim().chars().take(QUOTE_MAX).collect();
        self.write(Writing::New { page, block, quote }, "", cx);
        self.scroll.set_offset(gpui::Point::default());
    }

    fn stop_writing(&mut self, cx: &mut Context<Self>) {
        self.writing = None;
        self.area.update(cx, |a, cx| a.clear(cx));
        cx.notify();
    }

    fn run(&self, f: impl FnOnce(&mut Store) -> anyhow::Result<()> + Send + 'static, cx: &mut Context<Self>) {
        self.app.update(cx, |app, cx| app.talk_do(f, cx)).ok();
    }

    fn delete(&self, id: String, cx: &mut Context<Self>) {
        // What it was; undoing waits its turn behind the deletion, so it finds it.
        let was: Arc<Mutex<Option<String>>> = Default::default();
        let (keep, gone) = (was.clone(), id.clone());
        self.run(
            move |s| {
                *keep.lock().unwrap() = s.talk_delete(&gone)?;
                Ok(())
            },
            cx,
        );
        let undo: crate::toasts::ToastFn = Rc::new(move |app: &mut FolioApp, cx: &mut Context<FolioApp>| {
            let (was, id) = (was.clone(), id.clone());
            app.talk_do(
                move |s| match was.lock().unwrap().take() {
                    Some(w) => s.talk_put_back(&id, &w),
                    None => Ok(()),
                },
                cx,
            )
        });
        self.app.update(cx, |app, cx| app.toast(tr!("cloud-talk-deleted"), folio_ui::overlays::ToastTone::Neutral, Some((folio_i18n::tr_static!("common-undo"), undo)), cx)).ok();
    }

    fn send_comment(&mut self, cx: &mut Context<Self>) {
        let text = self.area.read(cx).value().trim().to_string();
        let Some(w) = self.writing.clone().filter(|_| !text.is_empty()) else { return };
        self.run(
            move |s| {
                match w {
                    Writing::New { page, block, quote } => s.talk_say(About::Page { page, block, quote }, &text).map(drop)?,
                    Writing::Answer(to) => {
                        s.talk_say(About::Answer { to: to.clone() }, &text)?;
                        // Something else to say of what was resolved: it is open again.
                        if s.talk_is_settled(&to)? {
                            s.talk_settle(&to, false)?;
                        }
                    }
                    Writing::Again(id) => s.talk_edit(&id, &text).map(drop)?,
                }
                Ok(())
            },
            cx,
        );
        self.stop_writing(cx);
    }

    fn send_chat(&mut self, cx: &mut Context<Self>) {
        let text = self.say.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }
        match self.again.take() {
            Some(id) => self.run(move |s| s.talk_edit(&id, &text).map(drop), cx),
            None => self.run(move |s| s.talk_say(About::Chat, &text).map(drop), cx),
        }
        self.say.update(cx, |a, cx| a.clear(cx));
        cx.notify();
    }

    fn who(&self, member: &str, cx: &gpui::App) -> (String, Hsla) {
        let t = tokens(cx);
        let app = self.app.upgrade();
        let people = app.as_ref().map(|a| a.read(cx).cloud_people()).unwrap_or_default();
        let at = people.iter().position(|p| p.account.to_string() == member);
        let name = at
            .filter(|i| people[*i].name.is_some() || people[*i].email.is_some())
            .map(|i| called(people[i].name.as_deref(), people[i].email.as_deref()))
            .or_else(|| self.data.names.get(member).cloned())
            .unwrap_or_else(|| tr!("cloud-share-somebody"));
        // Somebody who left keeps a colour of their own.
        let color = person_color(at.unwrap_or_else(|| member.bytes().map(usize::from).sum()), t);
        (name, color)
    }

    fn face(&self, member: &str, t: &Tokens, cx: &gpui::App) -> AnyElement {
        let (name, color) = self.who(member, cx);
        Avatar::new(name).size(ControlSize::Sm).diameter(t.icon_xl + px(2.)).color(color).into_any_element()
    }

    /// «Editar» and «Eliminar» of what this person said.
    fn own_tools(&self, m: &Said, chat: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        if m.member != self.data.me {
            return None;
        }
        let (id, text, gone) = (m.id.clone(), m.text.clone(), m.id.clone());
        let row = div()
            .flex()
            .flex_none()
            .child(IconButton::new(SharedString::from(format!("talk-edit-{id}")), IconName::Pencil).sm().tooltip(tr!("cloud-talk-edit")).on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                if chat {
                    this.again = Some(id.clone());
                    this.say.update(cx, |a, cx| a.set_value(&text, cx));
                    this.focus = true;
                    cx.notify();
                } else {
                    this.write(Writing::Again(id.clone()), &text, cx);
                }
            })))
            .child(IconButton::new(SharedString::from(format!("talk-del-{gone}")), IconName::Trash2).sm().tooltip(tr!("common-delete")).on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                let id = gone.clone();
                if matches!(&this.writing, Some(Writing::Again(w)) if *w == id) {
                    this.stop_writing(cx);
                }
                this.delete(id, cx);
            })));
        Some(touch::hidden(row).group_hover("talk-said", |d| d.visible()).into_any_element())
    }

    fn said(&self, m: &Said, t: &Tokens, clock: &Clock, cx: &mut Context<Self>) -> AnyElement {
        let mine = m.member == self.data.me;
        let name = if mine { tr!("cloud-talk-you") } else { self.who(&m.member, cx).0 };
        let mut when = relative(clock, m.at);
        if m.edited {
            when = format!("{when} · {}", tr!("cloud-talk-edited"));
        }
        div()
            .group("talk-said")
            .flex()
            .gap(t.space_2)
            .child(self.face(&m.member, t, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.space_1_5)
                            .min_h(t.icon_xl)
                            .child(div().flex_none().max_w(t.side_panel * 0.45).truncate().font_weight(FontWeight::MEDIUM).text_color(t.text_strong).child(name))
                            .child(div().flex_1().min_w_0().truncate().text_size(t.text_xs).text_color(t.text_muted).child(when))
                            .children(self.own_tools(m, false, cx)),
                    )
                    .child(div().w_full().whitespace_normal().child(m.text.clone())),
            )
            .into_any_element()
    }

    /// The field of the comments, with its two buttons.
    fn field(&self, go: String, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let empty = self.area.read(cx).value().trim().is_empty();
        fade_in(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(t.space_2)
                .id("talk-field")
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(self.area.clone())
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(t.space_2)
                        .child(Button::new("talk-cancel", tr!("common-cancel")).ghost().sm().on_click(cx.listener(|this, _, _, cx| this.stop_writing(cx))))
                        .child(Button::new("talk-go", go).primary().sm().disabled(empty).on_click(cx.listener(|this, _, _, cx| this.send_comment(cx)))),
                ),
            folio_ui::motion::replay_id("talk-field-in", self.epoch),
            t,
        )
        .into_any_element()
    }

    fn quote(&self, text: &str, t: &Tokens) -> Option<AnyElement> {
        (!text.is_empty()).then(|| {
            div().w_full().border_l_2().border_color(t.warning).pl(t.space_2).text_size(t.text_sm).text_color(t.text_muted).line_clamp(3).child(text.to_string()).into_any_element()
        })
    }

    fn card(&self, th: &Thread, t: &Tokens, clock: &Clock, cx: &mut Context<Self>) -> AnyElement {
        let id = th.first.id.clone();
        let on = self.sel.as_ref() == Some(&id);
        let own = |m: &Said| matches!(&self.writing, Some(Writing::Again(w)) if *w == m.id);
        let mut col = div()
            .id(SharedString::from(format!("talk-{id}")))
            .w_full()
            .flex_none()
            .flex()
            .flex_col()
            .gap(t.space_3)
            .p(t.space_3)
            .bg(t.surface)
            .border_1()
            .border_color(if on { t.accent } else { t.border })
            .rounded(t.radius_md)
            .cursor_pointer()
            .hover(|d| if on { d } else { d.border_color(t.border_strong) })
            .on_click(cx.listener({
                let (id, block) = (id.clone(), th.block.clone());
                move |this, _, _, cx| {
                    this.select(Some(id.clone()), cx);
                    let block = block.clone();
                    this.app
                        .update(cx, |app, cx| {
                            app.page.update(cx, |p, cx| {
                                if !block.is_empty() && !p.shows_block(&block) {
                                    p.scroll_to_block_id(&block);
                                    p.mark_landed(&block, cx);
                                }
                            });
                        })
                        .ok();
                    this.marks_later(cx);
                }
            }))
            .children(self.quote(&th.quote, t));
        for m in std::iter::once(&th.first).chain(&th.answers) {
            col = col.child(if own(m) { self.field(tr!("common-save"), t, cx) } else { self.said(m, t, clock, cx) });
        }
        let settle = |label: String, icon: IconName, to: bool, cx: &mut Context<Self>| {
            let id = id.clone();
            IconButton::new(SharedString::from(format!("talk-done-{id}")), icon).sm().tooltip(label).on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                let id = id.clone();
                if this.sel.as_ref() == Some(&id) {
                    this.sel = None;
                }
                this.run(move |s| s.talk_settle(&id, to), cx);
            }))
        };
        if self.writing == Some(Writing::Answer(id.clone())) {
            col = col.child(self.field(tr!("cloud-talk-answer"), t, cx));
        } else {
            let to = id.clone();
            col = col.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(Button::new(SharedString::from(format!("talk-answer-{id}")), tr!("cloud-talk-answer")).ghost().sm().on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.sel = Some(to.clone());
                        this.epoch += 1;
                        this.write(Writing::Answer(to.clone()), "", cx);
                    })))
                    .child(if th.done { settle(tr!("cloud-talk-reopen"), IconName::Undo2, false, cx) } else { settle(tr!("cloud-talk-resolve"), IconName::Check, true, cx) }),
            );
        }
        fade_in(col, SharedString::from(format!("talk-in-{id}")), t).into_any_element()
    }

    fn marks_later(&self, cx: &mut Context<Self>) {
        let app = self.app.clone();
        cx.defer(move |cx| drop(app.update(cx, |app, cx| app.talk_marks(cx))));
    }

    fn comments(&self, t: &Tokens, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let clock = Clock::now();
        let mut out = Vec::new();
        if let Some(Writing::New { quote, .. }) = &self.writing {
            out.push(
                div()
                    .w_full()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap(t.space_3)
                    .p(t.space_3)
                    .bg(t.surface)
                    .border_1()
                    .border_color(t.accent)
                    .rounded(t.radius_md)
                    .children(self.quote(quote, t))
                    .child(self.field(tr!("cloud-talk-comment"), t, cx))
                    .into_any_element(),
            );
        }
        let (open, done): (Vec<&Thread>, Vec<&Thread>) = self.data.threads.iter().partition(|t| !t.done);
        let nothing = |s: String| div().text_size(t.text_sm).text_color(t.text_muted).child(s).into_any_element();
        if open.is_empty() && self.writing.is_none() && self.data.page.is_some() {
            out.push(nothing(tr!("cloud-talk-nothing")));
        }
        out.extend(open.iter().map(|th| self.card(th, t, &clock, cx)));
        let mut foot = div().flex().flex_wrap().gap(t.space_2);
        if !matches!(self.writing, Some(Writing::New { .. })) && self.data.page.is_some() {
            foot = foot.child(Button::new("talk-page", tr!("cloud-talk-page")).icon(IconName::MessageSquare).sm().on_click(cx.listener(|this, _, _, cx| {
                if let Some(p) = this.data.page.clone() {
                    this.epoch += 1;
                    this.write_about(p, String::new(), String::new(), cx);
                }
            })));
        }
        if !done.is_empty() {
            let label = if self.done { tr!("cloud-talk-hide-done") } else { tr!("cloud-talk-see-done", count = done.len()) };
            foot = foot.child(Button::new("talk-see-done", label).ghost().sm().on_click(cx.listener(|this, _, _, cx| {
                this.done = !this.done;
                cx.notify();
            })));
        }
        out.push(foot.into_any_element());
        if self.done {
            out.extend(done.iter().map(|th| div().w_full().opacity(0.75).child(self.card(th, t, &clock, cx)).into_any_element()));
        }
        out.extend(self.elsewhere(t, cx));
        out
    }

    /// Other pages where somebody said something not read yet.
    fn elsewhere(&self, t: &Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        let app = self.app.upgrade()?;
        let rows: Vec<(String, String, usize)> = {
            let app = app.read(cx);
            let of = |id: &str| app.rows.iter().find(|r| r.id == id).map(|r| r.display_title().to_string());
            self.data.unread.pages.iter().filter(|(p, _)| Some(*p) != self.data.page.as_ref()).filter_map(|(p, n)| Some((p.clone(), of(p)?, *n))).collect()
        };
        if rows.is_empty() {
            return None;
        }
        Some(
            div()
                .w_full()
                .flex_none()
                .flex()
                .flex_col()
                .gap(t.space_1)
                .pt(t.space_2)
                .child(div().text_size(t.text_xs).text_color(t.text_muted).child(tr!("cloud-talk-elsewhere")))
                .children(rows.into_iter().map(|(id, title, n)| {
                    folio_ui::tap(SharedString::from(format!("talk-at-{id}")))
                        .w_full()
                        .flex()
                        .items_center()
                        .gap(t.space_2)
                        .min_h(t.control_md)
                        .px(t.space_2)
                        .rounded(t.radius_sm)
                        .hover(|d| d.bg(t.surface_hover))
                        .child(div().flex_1().min_w_0().truncate().child(title))
                        .child(Counter::new(n.to_string()))
                        .on_click(cx.listener(move |this, _, _, cx| drop(this.app.update(cx, |app, cx| app.go_to(&id, Dest::Current, None, false, cx)))))
                }))
                .into_any_element(),
        )
    }

    fn messages(&self, t: &Tokens, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let clock = Clock::now();
        if self.data.chat.is_empty() {
            return vec![div().text_size(t.text_sm).text_color(t.text_muted).child(tr!("cloud-talk-chat-empty")).into_any_element()];
        }
        let mut out = Vec::new();
        let mut before: Option<&Said> = None;
        for m in &self.data.chat {
            let mine = m.member == self.data.me;
            // Several in a row of the same person, one after the other: who and when are said once.
            let follows = before.is_some_and(|b| b.member == m.member && m.at - b.at < 5 * 60_000);
            before = Some(m);
            let mut when = relative(&clock, m.at);
            if m.edited {
                when = format!("{when} · {}", tr!("cloud-talk-edited"));
            }
            let head = (!follows || m.edited).then(|| {
                let text = if mine { when } else { format!("{} · {when}", self.who(&m.member, cx).0) };
                div().text_size(t.text_xs).text_color(t.text_muted).child(text)
            });
            let bubble = div()
                .max_w(t.side_panel * 0.72)
                .px(t.space_3)
                .py(t.space_2)
                .rounded(t.radius_lg)
                .bg(if mine { t.accent_soft } else { t.surface })
                .text_color(t.text_strong)
                .whitespace_normal()
                .child(m.text.clone());
            let row = div().group("talk-said").w_full().flex_none().flex().items_end().gap(t.space_2);
            let row = if mine {
                row.justify_end().children(self.own_tools(m, true, cx)).child(div().flex().flex_col().items_end().gap(t.space_1).children(head).child(bubble))
            } else {
                let face = if follows { div().w(t.icon_xl + px(2.)).flex_none().into_any_element() } else { self.face(&m.member, t, cx) };
                row.items_start().child(face).child(div().flex().flex_col().items_start().gap(t.space_1).children(head).child(bubble))
            };
            out.push(fade_in(row, SharedString::from(format!("talk-msg-{}", m.id)), t).into_any_element());
        }
        out
    }

    /// Below the chat: where it is written.
    pub(crate) fn foot(&self, me: Entity<Self>, t: &Tokens, cx: &gpui::App) -> Option<AnyElement> {
        if !self.chat {
            return None;
        }
        let empty = self.say.read(cx).value().trim().is_empty();
        Some(
            div()
                .pt(t.space_2)
                .flex()
                .items_end()
                .gap(t.space_2)
                .child(div().flex_1().min_w_0().child(self.say.clone()))
                .child(IconButton::new("talk-send", IconName::ArrowUp).filled().disabled(empty).tooltip(tr!("cloud-talk-send")).on_click(move |_, _, cx| me.update(cx, |p, cx| p.send_chat(cx))))
                .into_any_element(),
        )
    }
}

impl Render for TalkPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        if std::mem::take(&mut self.focus) {
            let f = if self.chat { self.say.clone() } else { self.area.clone() };
            f.update(cx, |a, cx| a.focus(window, cx));
        }
        let tabs = Segmented::new("talk-tabs", vec![(tr!("cloud-talk-comments").into(), None), (tr!("cloud-talk-chat").into(), None)], self.chat as usize).on_select({
            let me = cx.weak_entity();
            move |i, _, cx| {
                me.update(cx, |this, cx| {
                    this.chat = i == 1;
                    this.settle_down(cx);
                    this.focus = this.chat && tokens(cx).phone.is_none();
                    let app = this.app.clone();
                    cx.defer(move |cx| {
                        app.update(cx, |app, cx| {
                            app.talk_seen(cx);
                            app.talk_marks(cx);
                            cx.notify();
                        })
                        .ok();
                    });
                    cx.notify();
                })
                .ok();
            }
        });
        // News of the side that is not seen.
        let other = if self.chat { self.data.unread.pages.values().sum() } else { self.data.unread.chat };
        let body = if self.chat { self.messages(&t, cx) } else { self.comments(&t, cx) };
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(t.space_3)
            .child(div().flex().items_center().gap(t.space_2).child(tabs).children((other > 0).then(|| Counter::new(other.to_string()))))
            .child(fade_in(div().w_full().flex().flex_col().gap(t.space_3).children(body), if self.chat { "talk-body-chat" } else { "talk-body-comments" }, &t))
    }
}
