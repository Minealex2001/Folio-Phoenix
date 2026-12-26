//! Ajustes › Integraciones, «Tareas» and «Avisos»: a card for each service. The key is pasted in the card itself,
//! tried at once and kept in the keyring (mockup `crates/ui/mockup/conectar/`). A channel has a page of its own with
//! what is told and from where.

use std::collections::HashSet;

use folio_connect::notice::{Channel, Event};
use folio_connect::{Service, http};
use folio_i18n::tr;
use folio_ui::forms::{SettingsGroup, SettingsRow, SettingsSection};
use folio_ui::motion::{Edge, fade_in, replay_id, slide_in, stagger};
use folio_ui::prelude::*;
use folio_ui::primitives::Switch;
use folio_ui::{Tokens, tokens};
use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, EventEmitter, FontWeight, SharedString, Subscription, Window, div, px};
use web_time::Duration;
use zeroize::Zeroizing;

use super::notices::{self, Chan};
use super::{CHANNEL, CONN, Conn, Ctx, conns};
use crate::field::{FieldEvent, TextField};
use crate::quill::mcp_glue::McpGlue;

/// One card.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Tasks(Service),
    Notices(Channel),
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Tasks(s) => s.name(),
            Kind::Notices(c) => c.name(),
        }
    }

    fn id(self) -> &'static str {
        match self {
            Kind::Tasks(s) => s.id(),
            Kind::Notices(c) => c.id(),
        }
    }

    fn icon(self) -> IconName {
        match self {
            Kind::Tasks(Service::GitHub | Service::GitLab) => IconName::GitBranch,
            Kind::Tasks(_) => IconName::LayoutGrid,
            Kind::Notices(_) => IconName::Bell,
        }
    }

    fn about(self) -> String {
        match self {
            Kind::Tasks(Service::Jira) => tr!("connect-card-jira"),
            Kind::Tasks(Service::GitHub) => tr!("connect-card-github"),
            Kind::Tasks(Service::GitLab) => tr!("connect-card-gitlab"),
            Kind::Tasks(Service::Trello) => tr!("connect-card-trello"),
            Kind::Tasks(Service::YouTrack) => tr!("connect-card-youtrack"),
            Kind::Notices(Channel::Teams) => tr!("connect-card-teams"),
            Kind::Notices(_) => tr!("connect-card-channel"),
        }
    }

    /// Where its key is made. `user`: what was typed in the first field (Trello's key gives the token's page).
    fn key_page(self, user: &str) -> String {
        match self {
            Kind::Tasks(Service::Jira) => "https://id.atlassian.com/manage-profile/security/api-tokens".into(),
            Kind::Tasks(Service::GitHub) => "https://github.com/settings/personal-access-tokens/new".into(),
            Kind::Tasks(Service::GitLab) => "https://gitlab.com/-/user_settings/personal_access_tokens".into(),
            Kind::Tasks(Service::Trello) if user.len() >= 16 && user.chars().all(|c| c.is_ascii_alphanumeric()) => {
                format!("https://trello.com/1/authorize?expiration=never&scope=read,write&response_type=token&name=Folio&key={user}")
            }
            Kind::Tasks(Service::Trello) => "https://trello.com/apps/admin".into(),
            Kind::Tasks(Service::YouTrack) => "https://www.jetbrains.com/help/youtrack/server/manage-permanent-token.html".into(),
            Kind::Notices(Channel::Slack) => "https://docs.slack.dev/messaging/sending-messages-using-incoming-webhooks/".into(),
            Kind::Notices(Channel::Teams) => "https://learn.microsoft.com/microsoftteams/platform/webhooks-and-connectors/how-to/add-incoming-webhook".into(),
            Kind::Notices(Channel::Discord) => "https://support.discord.com/hc/articles/228383668".into(),
        }
    }
}

/// The card that is asking for its key.
struct Form {
    kind: Kind,
    /// The key of a connection that is already there: this device does not have it.
    again: Option<String>,
    base: Option<Entity<TextField>>,
    user: Option<Entity<TextField>>,
    secret: Entity<TextField>,
    busy: bool,
    error: Option<String>,
    epoch: usize,
    _subs: Vec<Subscription>,
}

/// The page of a channel.
struct ChannelPage {
    id: String,
    sending: bool,
    sent: Option<Result<(), String>>,
    /// The list of pages is open.
    pick: bool,
    epoch: usize,
}

pub struct LinkCards {
    ctx: Ctx,
    form: Option<Form>,
    page: Option<ChannelPage>,
    /// «Quitar» was pressed on this one.
    leaving: Option<String>,
    /// Its key is not on this device.
    missing: HashSet<String>,
    pages: Vec<(String, String, u32)>,
    /// How many pages of the notebook each app sent.
    sent: std::collections::HashMap<String, usize>,
    glue: Option<(Entity<McpGlue>, Subscription)>,
    filter: Entity<TextField>,
    epoch: usize,
    _sub: Subscription,
}

pub enum LinkCardsEvent {
    /// A channel's page opened or closed: the pane is only it.
    Moved,
}

impl EventEmitter<LinkCardsEvent> for LinkCards {}

impl LinkCards {
    pub fn new(ctx: Ctx, cx: &mut Context<Self>) -> Self {
        let filter = cx.new(|cx| TextField::plain("lc-filter", &tr!("connect-panel-search"), cx).icon(IconName::Search).compact());
        let sub = cx.subscribe(&filter, |_: &mut Self, _, _: &FieldEvent, cx| cx.notify());
        let glue = McpGlue::held(cx).map(|g| {
            let sub = cx.observe(&g, |_, _, cx| cx.notify());
            (g, sub)
        });
        let mut me = Self { ctx, form: None, page: None, leaving: None, missing: HashSet::new(), pages: Vec::new(), sent: Default::default(), glue, filter, epoch: 0, _sub: sub };
        me.reload(cx);
        me
    }

    /// A channel's page is what is shown.
    pub fn in_page(&self) -> bool {
        self.page.is_some()
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let ctx = self.ctx.clone();
        let ids: Vec<String> = conns().into_iter().map(|c| c.id).chain(notices::channels().into_iter().filter(Chan::here).map(|c| c.id)).collect();
        cx.spawn(async move |this, cx| {
            let (missing, pages, sent) = cx
                .background_spawn(async move {
                    let missing: HashSet<String> = ids.into_iter().filter(|id| ctx.secret(id).is_none()).collect();
                    let pages = crate::opener::open_reader(&ctx.db).and_then(|s| s.page_tree()).unwrap_or_default();
                    let mut sent = std::collections::HashMap::new();
                    for p in &pages {
                        if let Some(a) = super::apps::maker(&p.meta.extra) {
                            *sent.entry(a.to_string()).or_insert(0) += 1;
                        }
                    }
                    (missing, pages.into_iter().map(|p| (p.meta.id, p.meta.title, p.depth)).collect(), sent)
                })
                .await;
            this.update(cx, |this, cx| {
                (this.missing, this.pages, this.sent) = (missing, pages, sent);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn open_form(&mut self, kind: Kind, again: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.epoch += 1;
        self.leaving = None;
        let mut subs = Vec::new();
        let mut field = |id: &str, hint: String, secret: bool, cx: &mut Context<Self>| {
            let f = cx.new(|cx| if secret { TextField::secret(id, &hint, cx).compact() } else { TextField::plain(id, &hint, cx).compact() });
            subs.push(cx.subscribe(&f, |this: &mut Self, _, ev: &FieldEvent, cx| match ev {
                FieldEvent::Submit => this.connect(cx),
                FieldEvent::Escape => this.close_form(cx),
                FieldEvent::Changed => {
                    if let Some(f) = &mut this.form {
                        f.error = None;
                    }
                    cx.notify();
                }
            }));
            f
        };
        let old = again.as_deref().and_then(super::conn);
        let user = match kind {
            Kind::Tasks(Service::Jira) => Some(field("lc-user", tr!("connect-field-email"), false, cx)),
            Kind::Tasks(Service::Trello) => Some(field("lc-user", tr!("connect-field-key"), false, cx)),
            _ => None,
        };
        let secret = field("lc-secret", if matches!(kind, Kind::Notices(_)) { tr!("connect-field-webhook") } else { tr!("connect-field-token") }, true, cx);
        let base = match kind {
            Kind::Tasks(Service::Jira) => Some(tr!("connect-field-address-of", example = "empresa.atlassian.net")),
            Kind::Tasks(Service::YouTrack) => Some(tr!("connect-field-address-of", example = "empresa.youtrack.cloud")),
            Kind::Tasks(s @ (Service::GitHub | Service::GitLab)) => s.home().map(|h| tr!("connect-field-address-own", home = h.trim_start_matches("https://"))),
            _ => None,
        }
        .map(|hint| field("lc-base", hint, false, cx));
        if let Some(c) = &old {
            if let Some(b) = base.as_ref().filter(|_| Some(c.base.as_str()) != c.service.home()) {
                b.update(cx, |f, cx| f.set_value(&c.base, cx));
            }
            if let Some(u) = &user {
                u.update(cx, |f, cx| f.set_value(&c.user, cx));
            }
        }
        // The first one that has to be filled in.
        let must_address = matches!(kind, Kind::Tasks(Service::Jira | Service::YouTrack));
        let first = [base.as_ref().filter(|_| must_address), user.as_ref(), Some(&secret)].into_iter().flatten().find(|f| f.read(cx).is_empty()).cloned();
        if let Some(f) = first {
            f.update(cx, |f, cx| f.focus(window, cx));
        }
        self.form = Some(Form { kind, again, base, user, secret, busy: false, error: None, epoch: self.epoch, _subs: subs });
        cx.notify();
    }

    fn close_form(&mut self, cx: &mut Context<Self>) {
        self.form = None;
        cx.notify();
    }

    /// «Listo»: try the key and keep it.
    fn connect(&mut self, cx: &mut Context<Self>) {
        let Some(f) = &mut self.form else { return };
        if f.busy {
            return;
        }
        let read = |e: &Option<Entity<TextField>>, cx: &gpui::App| e.as_ref().map(|e| e.read(cx).value().trim().to_string()).unwrap_or_default();
        let (base, user) = (read(&f.base, cx), read(&f.user, cx));
        let secret = Zeroizing::new(f.secret.read(cx).value().trim().to_string());
        let (kind, again) = (f.kind, f.again.clone());
        // (a Jira of one's own has no email: only its token)
        let fault = |f: &mut Form, field: &Option<Entity<TextField>>, text: String, cx: &mut Context<Self>| {
            f.error = Some(text);
            if let Some(e) = field {
                e.update(cx, |e, cx| e.fail(cx));
            }
            cx.notify();
        };
        if secret.is_empty() {
            let field = Some(f.secret.clone());
            return fault(f, &field, tr!("connect-field-missing"), cx);
        }
        if kind == Kind::Tasks(Service::Trello) && user.is_empty() {
            let field = f.user.clone();
            return fault(f, &field, tr!("connect-field-missing"), cx);
        }
        let ctx = self.ctx.clone();
        let work: Box<dyn FnOnce() -> Result<String, String> + Send> = match kind {
            Kind::Tasks(service) => {
                let base = match if base.is_empty() { service.home().map(str::to_string).ok_or(folio_connect::Error::Address) } else { http::base(&base) } {
                    Ok(b) => b,
                    Err(e) => {
                        let field = f.base.clone();
                        return fault(f, &field, e.message(), cx);
                    }
                };
                let mut conn = Conn { id: again.unwrap_or_else(|| crate::ids::uuid_v4()), service, name: String::new(), base, user };
                Box::new(move || {
                    conn.name = folio_connect::tracker::of(&conn.login(secret.clone())).who().map_err(|e| {
                        crate::diag::warn("links: could not connect", &[("service", crate::diag::Value::Word(conn.service.id())), ("error", crate::diag::err(&e))]);
                        e.message()
                    })?;
                    ctx.keep_secret(&conn.id, &secret)?;
                    crate::notebook_prefs::set_own(CONN, &conn.id, Some(conn.to_json()));
                    Ok(conn.id)
                })
            }
            Kind::Notices(channel) => {
                let address = match channel.address(&secret) {
                    Ok(a) => a,
                    Err(e) => {
                        let field = Some(f.secret.clone());
                        return fault(f, &field, e.message(), cx);
                    }
                };
                let mut chan = again.and_then(|id| notices::channels().into_iter().find(|c| c.id == id)).unwrap_or_else(|| Chan::new(channel));
                chan.device = crate::meetings_glue::this_device();
                Box::new(move || {
                    // The first message is the proof, and says to the channel what is going to come.
                    channel.send(&address, &tr!("connect-say-hello"), None).map_err(|e| {
                        crate::diag::warn("links: could not connect the channel", &[("channel", crate::diag::Value::Word(channel.id())), ("error", crate::diag::err(&e))]);
                        e.message()
                    })?;
                    ctx.keep_secret(&chan.id, &address)?;
                    chan.keep();
                    notices::forget_told(&ctx);
                    Ok(chan.id)
                })
            }
        };
        f.busy = true;
        f.error = None;
        let epoch = f.epoch;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { work() }).await;
            this.update(cx, |this, cx| {
                let asked = this.form.as_ref().is_some_and(|f| f.epoch == epoch);
                match r {
                    Ok(id) => {
                        this.missing.remove(&id);
                        if asked {
                            this.form = None;
                        }
                        if let Some(l) = super::links(cx) {
                            l.update(cx, |l, cx| l.changed(cx));
                        }
                        if matches!(kind, Kind::Notices(_)) && asked {
                            this.open_page(id, cx);
                        }
                    }
                    Err(e) => {
                        if let Some(f) = this.form.as_mut().filter(|_| asked) {
                            f.busy = false;
                            f.error = Some(e);
                            f.secret.update(cx, |f, cx| f.fail(cx));
                        }
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn remove(&mut self, id: String, field: &'static str, cx: &mut Context<Self>) {
        self.leaving = None;
        crate::notebook_prefs::set_own(field, &id, None);
        if self.page.as_ref().is_some_and(|p| p.id == id) {
            self.close_page(cx);
        }
        let ctx = self.ctx.clone();
        cx.background_spawn(async move { ctx.forget_secret(&id) }).detach();
        cx.notify();
    }

    // -------------------------------------------------------------- the page of a channel

    fn open_page(&mut self, id: String, cx: &mut Context<Self>) {
        self.epoch += 1;
        self.form = None;
        self.leaving = None;
        self.page = Some(ChannelPage { id, sending: false, sent: None, pick: false, epoch: self.epoch });
        cx.emit(LinkCardsEvent::Moved);
        cx.notify();
    }

    pub fn close_page(&mut self, cx: &mut Context<Self>) {
        self.epoch += 1;
        self.page = None;
        cx.emit(LinkCardsEvent::Moved);
        cx.notify();
    }

    fn try_channel(&mut self, chan: Chan, cx: &mut Context<Self>) {
        let Some(p) = self.page.as_mut().filter(|p| !p.sending) else { return };
        p.sending = true;
        p.sent = None;
        cx.notify();
        let ctx = self.ctx.clone();
        cx.spawn(async move |this, cx| {
            let id = chan.id.clone();
            let r = cx.background_spawn(async move { notices::send(&ctx, &chan, &[tr!("connect-say-test")]) }).await;
            this.update(cx, |this, cx| {
                if let Some(p) = this.page.as_mut().filter(|p| p.id == id) {
                    p.sending = false;
                    p.sent = Some(r.clone().map_or(Ok(()), Err));
                }
                if let Some(l) = super::links(cx) {
                    l.update(cx, |l, cx| l.sent(vec![(id, r)], cx));
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn change(&mut self, mut c: Chan, f: impl FnOnce(&mut Chan), cx: &mut Context<Self>) {
        f(&mut c);
        c.keep();
        cx.notify();
    }

    // -------------------------------------------------------------- drawing

    fn chip(t: &Tokens, text: String, on: bool) -> gpui::Div {
        div()
            .flex_none()
            .px(t.space_2)
            .py(px(1.))
            .rounded(t.radius_full)
            .bg(if on { t.accent_soft } else { t.chip })
            .text_size(t.text_xs)
            .text_color(if on { t.accent_text } else { t.text_muted })
            .child(text)
    }

    fn form_el(&self, t: &Tokens, f: &Form, cx: &mut Context<Self>) -> AnyElement {
        let kind = f.kind;
        let user = f.user.as_ref().map(|u| u.read(cx).value().trim().to_string()).unwrap_or_default();
        let must_address = matches!(kind, Kind::Tasks(Service::Jira | Service::YouTrack));
        let (first, last) = if must_address { (f.base.clone(), None) } else { (None, f.base.clone()) };
        let col = div()
            .flex()
            .flex_col()
            .gap(t.space_2)
            // (in a form, Tab goes to the next field)
            .on_key_down(|e: &gpui::KeyDownEvent, window, cx| {
                if e.keystroke.key == "tab" {
                    if e.keystroke.modifiers.shift { window.focus_prev(cx) } else { window.focus_next(cx) }
                    cx.stop_propagation();
                }
            })
            .children(first)
            .children(f.user.clone())
            .child(f.secret.clone())
            .children(last)
            .children(f.error.clone().map(|e| div().text_size(t.text_xs).text_color(t.danger_text).child(e)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .child(Button::new("lc-where", if matches!(kind, Kind::Notices(_)) { tr!("connect-where-webhook") } else { tr!("connect-where-key") }).ghost().sm().icon(IconName::ExternalLink).on_click(move |_, _, cx| {
                        crate::kinds::open_url(cx, &kind.key_page(&user));
                    }))
                    .child(div().flex_1())
                    .child(Button::new("lc-cancel", tr!("common-cancel")).ghost().sm().on_click(cx.listener(|this, _, _, cx| this.close_form(cx))))
                    .child(Button::new("lc-ok", tr!("connect-done")).primary().sm().busy(f.busy).disabled(f.busy).on_click(cx.listener(|this, _, _, cx| this.connect(cx)))),
            );
        slide_in(col, replay_id("lc-form", f.epoch), t, Edge::Top, px(6.), t.motion_base).into_any_element()
    }

    fn quit_row(&self, t: &Tokens, id: &str, name: String, field: &'static str, cx: &mut Context<Self>) -> AnyElement {
        let what = if field == CONN { tr!("connect-quit-tasks-stay") } else { String::new() };
        let rid = id.to_string();
        crate::ask::ask_row(
            format!("lc-ask-{id}"),
            tr!("connect-quit", name = name.as_str()),
            what,
            Button::new("lc-no", tr!("common-cancel")).ghost().sm().on_click(cx.listener(|this, _, _, cx| {
                this.leaving = None;
                cx.notify();
            })),
            Button::new("lc-yes", tr!("connect-remove")).danger().sm().on_click(cx.listener(move |this, _, _, cx| this.remove(rid.clone(), field, cx))),
            true,
            t,
        )
    }

    fn line(&self, t: &Tokens, id: &str, name: String, field: &'static str, kind: Kind, note: Option<String>, cx: &mut Context<Self>) -> AnyElement {
        if self.leaving.as_deref() == Some(id) {
            return self.quit_row(t, id, name, field, cx);
        }
        let no_key = self.missing.contains(id);
        let (rid, pid) = (id.to_string(), id.to_string());
        div()
            .flex()
            .items_center()
            .gap(t.space_2)
            .min_h(t.control_md)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().text_size(t.text_sm).text_color(t.text_strong).child(name))
                    .children(note.map(|n| div().text_size(t.text_xs).text_color(t.danger_text).child(n)).or_else(|| no_key.then(|| div().text_size(t.text_xs).text_color(t.warning).child(tr!("connect-key-missing"))))),
            )
            .children(no_key.then(|| Button::new(SharedString::from(format!("lc-key-{id}")), tr!("connect-put-key")).outline().sm().on_click(cx.listener(move |this, _, window, cx| this.open_form(kind, Some(pid.clone()), window, cx)))))
            .children((field == CHANNEL && !no_key).then(|| {
                let id = rid.clone();
                Button::new(SharedString::from(format!("lc-open-{id}")), tr!("cal-integ-configure")).outline().sm().on_click(cx.listener(move |this, _, _, cx| this.open_page(id.clone(), cx)))
            }))
            .child(Button::new(SharedString::from(format!("lc-rm-{rid}")), tr!("connect-remove")).ghost().sm().on_click(cx.listener(move |this, _, _, cx| {
                this.leaving = Some(rid.clone());
                cx.notify();
            })))
            .into_any_element()
    }

    fn card(&self, t: &Tokens, kind: Kind, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let errors = super::links(cx).map(|l| l.read(cx).channels.errors.clone()).unwrap_or_default();
        let lines: Vec<AnyElement> = match kind {
            Kind::Tasks(s) => conns()
                .into_iter()
                .filter(|c| c.service == s)
                .map(|c| {
                    let name = if c.name.is_empty() { s.name().to_string() } else { c.name.clone() };
                    self.line(t, &c.id, name, CONN, kind, None, cx)
                })
                .collect(),
            Kind::Notices(ch) => notices::channels()
                .into_iter()
                .filter(|c| c.channel == ch)
                .map(|c| {
                    let page = c.page.as_ref().and_then(|p| self.pages.iter().find(|x| x.0 == *p)).map(|x| page_name(&x.1));
                    let name = page.unwrap_or_else(|| tr!("connect-scope-all"));
                    self.line(t, &c.id, name, CHANNEL, kind, errors.get(&c.id).cloned(), cx)
                })
                .collect(),
        };
        let on = !lines.is_empty();
        let form = self.form.as_ref().filter(|f| f.kind == kind);
        let foot = match form {
            Some(f) => self.form_el(t, f, cx),
            None => {
                let id = SharedString::from(format!("lc-add-{}", kind.id()));
                let b = if on { Button::new(id, if matches!(kind, Kind::Notices(_)) { tr!("connect-add-channel") } else { tr!("cal-integ-add-another") }).ghost().sm().icon(IconName::Plus) } else { Button::new(id, tr!("cal-acct-connect")).primary().sm() };
                div().flex().when(!on, |d| d.justify_end()).child(b.on_click(cx.listener(move |this, _, window, cx| this.open_form(kind, None, window, cx)))).into_any_element()
            }
        };
        let tint = if on { t.accent } else { t.text_secondary };
        let card = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(t.space_3)
            .p(t.space_3_5)
            .rounded(t.radius_lg)
            .border_1()
            .border_color(t.border)
            .bg(t.surface)
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(t.space_3)
                    .child(
                        div()
                            .flex_none()
                            .size(px(38.))
                            .rounded(t.radius_md)
                            .bg(tint.opacity(0.12))
                            .border_1()
                            .border_color(tint.opacity(0.24))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(Icon::new(kind.icon()).size(px(19.)).color(tint)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(t.space_0_5)
                            .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(kind.name()))
                            .child(div().text_size(t.text_xs).line_height(gpui::relative(t.line_normal)).text_color(t.text_muted).child(kind.about())),
                    )
                    .child(Self::chip(t, if on { tr!("cal-integ-connected") } else { tr!("cal-integ-not-connected") }, on)),
            )
            .children(on.then(|| div().flex().flex_col().gap(t.space_1).children(lines)))
            .child(div().flex_1())
            .child(foot);
        stagger(div().flex_1().min_w_0().flex().child(card), replay_id(format!("lc-card-{}", kind.id()), 0), t, index, Duration::from_millis(40), t.motion_slow).into_any_element()
    }

    fn grid(&self, t: &Tokens, title: String, kinds: &[Kind], from: usize, cx: &mut Context<Self>) -> AnyElement {
        let mut col = div().flex().flex_col().gap(t.space_3).child(div().text_size(t.text_md).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(title));
        let wide = if t.phone.is_some() { 1 } else { 2 };
        for (r, pair) in kinds.chunks(wide).enumerate() {
            let mut row = div().flex().items_stretch().gap(t.space_3);
            for (i, k) in pair.iter().enumerate() {
                row = row.child(self.card(t, *k, from + r * wide + i, cx));
            }
            if pair.len() < wide {
                row = row.child(div().flex_1());
            }
            col = col.child(row);
        }
        col.into_any_element()
    }

    /// «Apps de este equipo».
    fn apps_el(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (glue, _) = self.glue.as_ref()?;
        let apps = glue.read(cx).prefs().apps;
        let g = glue.clone();
        let mut row = SettingsRow::new(tr!("connect-apps-allow")).control(Switch::new("lc-apps", apps.on).on_change(move |on, _, cx| g.update(cx, |g, cx| g.change(|p| p.apps.on = on, cx))));
        row = match super::apps::trouble().filter(|_| apps.on) {
            Some(e) => row.description(e).badge(Icon::new(IconName::CircleAlert).size(tokens(cx).icon_sm).color(tokens(cx).danger)),
            None => row.description(tr!("connect-apps-ask")),
        };
        let mut group = SettingsGroup::new().row(crate::cloud::prefs_sync::only_here(row, cx));
        for (id, k) in apps.known {
            let (g, n) = (glue.clone(), self.sent.get(&id).copied().unwrap_or(0));
            group = group.row(SettingsRow::new(k.name).description(tr!("connect-apps-sent", n = n)).control(
                Button::new(SharedString::from(format!("lc-app-{id}")), tr!("connect-apps-revoke")).outline().sm().on_click(move |_, _, cx| {
                    let id = id.clone();
                    g.update(cx, |g, cx| g.change(|p| drop(p.apps.known.remove(&id)), cx));
                }),
            ));
        }
        Some(SettingsSection::new(tr!("connect-apps")).child(group).into_any_element())
    }

    fn channel_page(&self, t: &Tokens, p: &ChannelPage, cx: &mut Context<Self>) -> AnyElement {
        let Some(c) = notices::channels().into_iter().find(|c| c.id == p.id) else { return div().into_any_element() };
        let me = cx.weak_entity();
        let error = match &p.sent {
            Some(Err(e)) => Some(e.clone()),
            Some(Ok(())) => None,
            None => super::links(cx).and_then(|l| l.read(cx).channels.errors.get(&c.id).cloned()),
        };
        let back = folio_ui::tap("lc-back")
            .flex()
            .items_center()
            .gap(t.space_1)
            .text_size(t.text_sm)
            .text_color(t.text_muted)
            .cursor_pointer()
            .hover(|s| s.text_color(t.text_strong))
            .child(Icon::new(IconName::ArrowLeft).size(t.icon_sm).color(t.text_muted))
            .child(tr!("cal-integ-title"))
            .on_click(cx.listener(|this, _, _, cx| this.close_page(cx)));
        let here = c.here();
        let state = match (&error, here) {
            (_, false) => tr!("connect-chan-elsewhere"),
            (Some(e), _) => e.clone(),
            _ => tr!("cal-integ-connected"),
        };
        let test = if here {
            let (text, icon) = match &p.sent {
                Some(Ok(())) => (tr!("connect-chan-sent"), Some(IconName::Check)),
                _ => (tr!("connect-chan-test"), None),
            };
            let chan = c.clone();
            let mut b = Button::new("lc-test", text).outline().sm().busy(p.sending).disabled(p.sending);
            if let Some(i) = icon {
                b = b.icon(i);
            }
            b.on_click(cx.listener(move |this, _, _, cx| this.try_channel(chan.clone(), cx)))
        } else {
            let (id, kind) = (c.id.clone(), Kind::Notices(c.channel));
            Button::new("lc-here", tr!("connect-chan-from-here")).outline().sm().on_click(cx.listener(move |this, _, window, cx| {
                this.close_page(cx);
                this.open_form(kind, Some(id.clone()), window, cx);
            }))
        };
        let mut row = SettingsRow::new(tr!("connect-chan-channel")).description(state).control(test);
        if error.is_some() {
            row = row.badge(Icon::new(IconName::CircleAlert).size(t.icon_sm).color(t.danger));
        }
        let mut events = SettingsGroup::new();
        // (comments are told when there are comments)
        for e in Event::ALL.into_iter().filter(|e| *e != Event::Comment) {
            let text = match e {
                Event::Due => tr!("connect-event-due"),
                Event::New => tr!("connect-event-new"),
                Event::Done => tr!("connect-event-done"),
                Event::Comment => tr!("connect-event-comment"),
                Event::Trouble => tr!("connect-event-trouble"),
            };
            let (chan, me) = (c.clone(), me.clone());
            events = events.row(SettingsRow::new(text).control(Switch::new(e.id(), c.events.contains(&e)).on_change(move |on, _, cx| {
                let chan = chan.clone();
                me.update(cx, |this, cx| {
                    this.change(
                        chan,
                        |c| {
                            c.events.retain(|x| *x != e);
                            if on {
                                c.events.push(e);
                            }
                        },
                        cx,
                    )
                })
                .ok();
            })));
        }
        let scope = match &c.page {
            None => tr!("connect-scope-all"),
            Some(id) => self.pages.iter().find(|p| p.0 == *id).map_or_else(|| tr!("connect-scope-gone"), |p| tr!("connect-scope-page", name = page_name(&p.1))),
        };
        let mut where_ = SettingsRow::new(tr!("connect-scope")).control(Button::new("lc-scope", scope).outline().sm().trailing_icon(IconName::ChevronDown).on_click(cx.listener(|this, _, window, cx| {
            this.filter.update(cx, |f, cx| {
                f.clear(cx);
                f.focus(window, cx);
            });
            if let Some(p) = &mut this.page {
                p.pick = !p.pick;
            }
            cx.notify();
        })));
        if p.pick {
            let q = crate::drive_data::fold(self.filter.read(cx).value().trim());
            let hover = t.surface_raised_hover;
            let item = |id: String, text: String, depth: u32, on: bool, page: Option<String>, cx: &mut Context<Self>| {
                let chan = c.clone();
                folio_ui::tap(SharedString::from(id))
                    .min_h(t.tree_row)
                    .pl(t.space_2 + t.space_3 * depth.min(6) as f32)
                    .pr(t.space_2)
                    .flex()
                    .flex_none()
                    .items_center()
                    .rounded(t.radius_sm)
                    .text_size(t.text_sm)
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .child(div().flex_1().min_w_0().truncate().child(text))
                    .children(on.then(|| Icon::new(IconName::Check).size(t.icon_sm).color(t.accent)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let page = page.clone();
                        this.change(chan.clone(), |c| c.page = page, cx);
                        if let Some(p) = &mut this.page {
                            p.pick = false;
                        }
                    }))
            };
            let mut list = Vec::new();
            if q.is_empty() {
                list.push(item("lc-scope-all".into(), tr!("connect-scope-all"), 0, c.page.is_none(), None, cx));
            }
            for (id, title, depth) in self.pages.iter().filter(|p| q.is_empty() || crate::drive_data::fold(&p.1).contains(&q)).take(200) {
                list.push(item(format!("lc-scope-{id}"), page_name(title), if q.is_empty() { *depth } else { 0 }, c.page.as_deref() == Some(id), Some(id.clone()), cx));
            }
            let body = div()
                .flex()
                .flex_col()
                .gap(t.space_1)
                .child(self.filter.clone())
                .child(div().id("lc-scope-list").max_h(px(260.)).overflow_y_scroll().flex().flex_col().child(div().flex_none().flex().flex_col().children(list)));
            where_ = where_.below(slide_in(body, "lc-scope-in", t, Edge::Top, px(6.), t.motion_base));
        }
        let quit = if self.leaving.as_deref() == Some(c.id.as_str()) {
            self.quit_row(t, &c.id, c.channel.name().into(), CHANNEL, cx)
        } else {
            let id = c.id.clone();
            div()
                .flex()
                .child(Button::new("lc-quit", tr!("connect-remove")).ghost().sm().icon(IconName::Unlink).on_click(cx.listener(move |this, _, _, cx| {
                    this.leaving = Some(id.clone());
                    cx.notify();
                })))
                .into_any_element()
        };
        let col = div()
            .flex()
            .flex_col()
            .gap(t.space_5)
            .child(div().flex().child(back))
            .child(SettingsSection::new(c.channel.name()).child(SettingsGroup::new().row(row)))
            .child(SettingsSection::new(tr!("connect-chan-what")).child(events))
            .child(SettingsSection::new(tr!("connect-chan-where")).child(SettingsGroup::new().row(where_)))
            .child(quit);
        fade_in(col, replay_id("lc-page", p.epoch), t).into_any_element()
    }
}

fn page_name(title: &str) -> String {
    if title.trim().is_empty() { tr!("common-untitled") } else { title.trim().to_string() }
}

impl gpui::Render for LinkCards {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        if let Some(p) = &self.page {
            return self.channel_page(&t, p, cx);
        }
        let tasks: Vec<Kind> = Service::ALL.into_iter().map(Kind::Tasks).collect();
        let says: Vec<Kind> = Channel::ALL.into_iter().map(Kind::Notices).collect();
        div()
            .flex()
            .flex_col()
            .gap(t.space_5)
            .child(self.grid(&t, tr!("connect-tasks"), &tasks, 0, cx))
            .child(self.grid(&t, tr!("connect-notices"), &says, 5, cx))
            .children(self.apps_el(cx))
            .into_any_element()
    }
}
