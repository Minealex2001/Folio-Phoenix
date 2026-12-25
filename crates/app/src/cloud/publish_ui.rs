//! «Publicar», in the right panel, and Ajustes › Folio Cloud › «Publicado» (C8; mockup `crates/ui/mockup/publicar/`).

use std::sync::Arc;

use folio_cloud_proto::Uuid;
use folio_cloud_proto::page::{is_slug, slug_of};
use folio_i18n::tr;
use folio_sync::{Published, PublishedPages};
use folio_ui::forms::SettingsGroup;
use folio_ui::motion::fade_in;
use folio_ui::prelude::*;
use folio_ui::primitives::{Button, IconButton, ProgressBar, Switch, Tooltip};
use folio_ui::surfaces::EmptyState;
use folio_ui::{Tokens, tokens};
use gpui::prelude::*;
use gpui::{AnyElement, App, ClipboardItem, Context, Entity, FontWeight, Render, SharedString, Subscription, Task, WeakEntity, Window, div, px};
use web_time::Duration;

use super::Cloud;
use super::publish::Want;
use super::sync_dialog::error_line;
use crate::app::FolioApp;
use crate::ask::ask_row;
use crate::field::{FieldEvent, TextField};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Asked {
    /// Anybody will read it.
    Open,
    /// Not published any more.
    Stop,
}

/// The switches.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Opt {
    Auto,
    Kids,
    Copy,
    Name,
    Find,
}

pub struct PublishPanel {
    app: WeakEntity<FolioApp>,
    nb: Uuid,
    page: String,
    title: String,
    /// Subpages, at any depth.
    kids: usize,
    want: Want,
    name_on: bool,
    f_slug: Entity<TextField>,
    f_name: Entity<TextField>,
    list: Option<Arc<PublishedPages>>,
    list_error: Option<String>,
    /// `None`: not known yet.
    same: Option<bool>,
    sending: Option<(u64, u64)>,
    /// This account decides on the notebook.
    leads: Option<bool>,
    /// The options were taken from what is published.
    taken: Option<Uuid>,
    asking: Option<Asked>,
    error: Option<SharedString>,
    busy: bool,
    copied: bool,
    task: Option<Task<()>>,
    copied_task: Option<Task<()>>,
    _leads: Task<()>,
    _subs: Vec<Subscription>,
}

/// Lower case, no accents, hyphens: while it is typed (one may still be at the end).
fn typed_slug(s: &str) -> String {
    let t = s.trim_start();
    let end = t.ends_with(|c: char| c == '-' || c.is_whitespace());
    let s = if t.trim().is_empty() { String::new() } else { slug_of(t) };
    if end && !s.is_empty() && s.len() < 48 { s + "-" } else { s }
}

fn host_of(base: &str) -> &str {
    base.split_once("://").map_or(base, |(_, h)| h)
}

impl PublishPanel {
    pub(super) fn new(app: WeakEntity<FolioApp>, cloud: Entity<Cloud>, nb: Uuid, page: String, title: String, cx: &mut Context<Self>) -> Self {
        let f_slug = cx.new(|cx| TextField::plain("cpub-slug", "", cx).max_chars(48));
        let slug = slug_of(&title);
        f_slug.update(cx, |f, cx| f.set_value(&slug, cx));
        let f_name = cx.new(|cx| TextField::plain("cpub-name", &tr!("cloud-pub-name-hint"), cx).icon(IconName::User).max_chars(60));
        let subs = vec![
            cx.subscribe(&f_slug, |this, f, ev: &FieldEvent, cx| {
                if matches!(ev, FieldEvent::Changed) {
                    let (now, good) = (f.read(cx).value().to_string(), typed_slug(f.read(cx).value()));
                    if now != good {
                        f.update(cx, |f, cx| f.set_value(&good, cx));
                    }
                    this.want.slug = good.trim_end_matches('-').to_string();
                    this.error = None;
                    cx.notify();
                }
            }),
            cx.subscribe(&f_name, |this, f, ev: &FieldEvent, cx| {
                if matches!(ev, FieldEvent::Changed) {
                    this.want.author = Some(f.read(cx).value().trim().to_string()).filter(|n| !n.is_empty() && this.name_on);
                    cx.notify();
                }
            }),
        ];
        let t = cloud.update(cx, |c, cx| c.with_account(move |a| async move { Ok(a.sharing(nb, None).await?.owned) }, cx));
        let leads = cx.spawn(async move |this, cx| {
            // Not known: the server says when it is tried.
            let owned = t.await.unwrap_or(true);
            this.update(cx, |this, cx| {
                this.leads = Some(owned);
                cx.notify();
            })
            .ok();
        });
        Self {
            app,
            nb,
            page,
            title,
            kids: 0,
            want: Want { open: false, slug, find: false, subpages: true, copy: true, author: None, auto: false },
            name_on: false,
            f_slug,
            f_name,
            list: None,
            list_error: None,
            same: None,
            sending: None,
            leads: None,
            taken: None,
            asking: None,
            error: None,
            busy: false,
            copied: false,
            task: None,
            copied_task: None,
            _leads: leads,
            _subs: subs,
        }
    }

    pub(super) fn is_of(&self, nb: Uuid, page: &str) -> bool {
        self.nb == nb && self.page == page
    }

    pub(super) fn page(&self) -> &str {
        &self.page
    }

    pub(super) fn told(&mut self, list: Option<Arc<PublishedPages>>, error: Option<String>, same: Option<(Uuid, bool)>, sending: Option<(u64, u64)>, kids: usize, cx: &mut Context<Self>) {
        self.list = list;
        self.list_error = error;
        self.kids = kids;
        self.sending = sending;
        if sending.is_some() {
            self.error = None;
        }
        let now = self.published();
        self.same = same.filter(|s| now.as_ref().is_some_and(|p| p.id == s.0)).map(|s| s.1);
        match (&now, self.taken) {
            (Some(p), t) if t != Some(p.id) => {
                self.taken = Some(p.id);
                self.asking = None;
                if let Some(a) = &p.about {
                    self.want = Want::of(p, a);
                    self.name_on = a.author.is_some();
                    if let Some(n) = &a.author {
                        self.f_name.update(cx, |f, cx| f.set_value(n, cx));
                    }
                }
            }
            (None, Some(_)) => {
                self.taken = None;
                self.asking = None;
                self.want.auto = false;
                self.want.slug = self.f_slug.read(cx).value().trim_end_matches('-').to_string();
            }
            _ => {}
        }
        // The name somebody signs with is the one of last time.
        if self.f_name.read(cx).is_empty()
            && let Some(n) = self.list.as_ref().and_then(|l| l.pages.iter().find_map(|p| p.about.as_ref()?.author.clone()))
        {
            self.f_name.update(cx, |f, cx| f.set_value(&n, cx));
        }
        cx.notify();
    }

    pub(super) fn failed(&mut self, e: String, cx: &mut Context<Self>) {
        self.error = Some(e.into());
        self.asking = None;
        cx.notify();
    }

    fn published(&self) -> Option<Published> {
        self.list.as_ref()?.pages.iter().find(|p| p.notebook == self.nb && p.about.as_ref().is_some_and(|a| a.page == self.page)).cloned()
    }

    /// The options are not those it was published with.
    fn chosen_anew(&self, p: &Published) -> bool {
        p.about.as_ref().is_some_and(|a| Want { auto: a.auto, ..self.want.clone() } != Want::of(p, a))
    }

    fn send(&mut self, cx: &mut Context<Self>) {
        if self.sending.is_some() {
            return;
        }
        let now = self.published();
        if now.is_none() && self.want.open {
            if !is_slug(&self.want.slug) {
                self.f_slug.update(cx, |f, cx| f.fail(cx));
                return;
            }
            if self.asking != Some(Asked::Open) {
                self.asking = Some(Asked::Open);
                cx.notify();
                return;
            }
        }
        self.asking = None;
        self.error = None;
        let (app, page, id, want) = (self.app.clone(), self.page.clone(), now.map(|p| p.id), self.want.clone());
        cx.defer(move |cx| {
            app.update(cx, |a, cx| a.cloud_publish(page, id, want, false, cx)).ok();
        });
    }

    fn stop(&mut self, id: Uuid, cx: &mut Context<Self>) {
        self.asking = None;
        self.act(move |a| async move { a.unpublish_page(id).await }, cx);
    }

    fn act<F: Future<Output = anyhow::Result<()>> + Send + 'static>(&mut self, f: impl FnOnce(Arc<folio_sync::Account>) -> F + 'static, cx: &mut Context<Self>) {
        self.busy = true;
        let app = self.app.clone();
        self.task = Some(cx.spawn(async move |this, cx| {
            let Ok(t) = app.update(cx, |a, cx| a.cloud_pages_do(f, cx)) else { return };
            let e = t.await;
            this.update(cx, |this, cx| {
                this.busy = false;
                this.error = e.map(Into::into);
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn set(&mut self, o: Opt, on: bool, cx: &mut Context<Self>) {
        self.asking = None;
        match o {
            Opt::Auto => self.want.auto = on,
            Opt::Kids => self.want.subpages = on,
            Opt::Copy => self.want.copy = on,
            Opt::Find => self.want.find = on,
            Opt::Name => {
                self.name_on = on;
                self.want.author = Some(self.f_name.read(cx).value().trim().to_string()).filter(|n| on && !n.is_empty());
            }
        }
        cx.notify();
        let Some(p) = self.published() else { return };
        if o == Opt::Auto && let Some(mut a) = p.about.clone() {
            a.auto = on;
            self.act(move |acc| async move { acc.put_page_about(p.id, &a).await }, cx);
            if on && (self.same == Some(false) || self.chosen_anew(&p)) {
                self.send(cx);
            }
        } else if self.want.auto && o != Opt::Name {
            self.send(cx);
        }
    }

    fn copy_link(&mut self, link: &str, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(link.to_string()));
        self.copied = true;
        self.copied_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(2600)).await;
            this.update(cx, |this, cx| {
                this.copied = false;
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    // ---------------------------------------------------------------- drawing

    fn choice(&self, id: &'static str, icon: IconName, title: String, sub: String, open: bool, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let on = self.want.open == open;
        folio_ui::tap(id)
            .w_full()
            .flex()
            .items_center()
            .gap(t.space_3)
            .p(t.space_3)
            .rounded(t.radius_lg)
            .border_1()
            .cursor_pointer()
            .border_color(if on { t.accent } else { t.border })
            .bg(if on { t.accent_faint } else { t.surface })
            .when(!on, |d| d.hover(|s| s.bg(t.surface_hover)))
            .child(Icon::new(icon).size(t.icon_md).color(if on { t.accent_text } else { t.text_muted }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().text_size(t.text_sm).font_weight(FontWeight::MEDIUM).text_color(t.text_strong).child(title))
                    .child(div().text_size(t.text_xs).text_color(t.text_muted).child(sub)),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.want.open = open;
                this.asking = None;
                this.error = None;
                cx.notify();
            }))
            .into_any_element()
    }

    fn switch(&self, id: &'static str, o: Opt, on: bool, title: String, sub: Option<String>, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let me = cx.entity();
        div()
            .w_full()
            .flex()
            .items_center()
            .gap(t.space_3)
            .px(t.space_3)
            .py(t.space_2_5)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().text_size(t.text_sm).text_color(t.text_strong).child(title))
                    .children(sub.map(|s| div().text_size(t.text_xs).text_color(t.text_muted).child(s))),
            )
            .child(Switch::new(id, on).disabled(self.sending.is_some() || self.busy).on_change(move |v, _, cx| me.update(cx, |this, cx| this.set(o, v, cx))))
            .into_any_element()
    }

    fn options(&self, live: bool, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let mut g = SettingsGroup::new();
        if live {
            g = g.row(self.switch("cpub-auto", Opt::Auto, self.want.auto, tr!("cloud-pub-auto"), Some(tr!("cloud-pub-auto-sub")), t, cx));
        }
        if self.kids > 0 {
            g = g.row(self.switch("cpub-kids", Opt::Kids, self.want.subpages, tr!("cloud-pub-kids", count = self.kids as i64), None, t, cx));
        }
        g = g.row(self.switch("cpub-copy", Opt::Copy, self.want.copy, tr!("cloud-pub-copy"), Some(tr!("cloud-pub-copy-sub")), t, cx));
        g = g.row(self.switch("cpub-who", Opt::Name, self.name_on, tr!("cloud-pub-name"), None, t, cx));
        if self.name_on {
            g = g.row(fade_in(div().px(t.space_3).py(t.space_2).child(self.f_name.clone()), "cpub-name-in", t));
        }
        if self.want.open {
            g = g.row(self.switch("cpub-find", Opt::Find, self.want.find, tr!("cloud-pub-find"), None, t, cx));
        }
        g.into_any_element()
    }

    fn going(&self) -> Option<AnyElement> {
        let (a, b) = self.sending?;
        Some(ProgressBar::new(if b == 0 { 0. } else { (a as f64 / b as f64) as f32 }).animated("cpub-bar").into_any_element())
    }

    /// Not published: how it will be.
    fn new_one(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let base = self.list.as_ref().map(|l| host_of(&l.base).to_string()).unwrap_or_default();
        let n = if self.want.subpages { self.kids + 1 } else { 1 };
        let last = if self.asking == Some(Asked::Open) {
            ask_row(
                "cpub-ask",
                tr!("cloud-pub-open-ask"),
                tr!("cloud-pub-open-ask-sub", count = n as i64),
                Button::new("cpub-no", tr!("common-cancel")).sm().on_click(cx.listener(|this, _, _, cx| {
                    this.asking = None;
                    cx.notify();
                })),
                Button::new("cpub-yes", tr!("cloud-pub-go")).sm().danger().on_click(cx.listener(|this, _, _, cx| this.send(cx))),
                true,
                t,
            )
        } else {
            let ok = self.sending.is_none() && (!self.want.open || is_slug(&self.want.slug));
            Button::new("cpub-go", tr!("cloud-pub-go")).primary().icon(IconName::Globe).busy(self.sending.is_some()).disabled(!ok).on_click(cx.listener(|this, _, _, cx| this.send(cx))).into_any_element()
        };
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(t.space_3)
            .child(div().truncate().text_size(t.text_sm).text_color(t.text_muted).child(if self.title.trim().is_empty() { tr!("common-untitled") } else { self.title.clone() }))
            .child(self.choice("cpub-link", IconName::Link, tr!("cloud-pub-link"), tr!("cloud-pub-link-sub"), false, t, cx))
            .child(self.choice("cpub-open", IconName::Globe, tr!("cloud-pub-anyone"), tr!("cloud-pub-anyone-sub"), true, t, cx))
            .children(self.want.open.then(|| {
                fade_in(
                    div()
                        .flex()
                        .flex_col()
                        .gap(t.space_1)
                        .child(div().text_size(t.text_xs).text_color(t.text_muted).child(base))
                        .child(self.f_slug.clone()),
                    "cpub-address",
                    t,
                )
            }))
            .child(self.options(false, t, cx))
            .children(self.error.clone().map(|e| error_line(e, t)))
            .children(self.going())
            .child(last)
            .into_any_element()
    }

    fn live_one(&self, p: &Published, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let link = p.link.clone().unwrap_or_default();
        let shown = host_of(&link).to_string();
        let (l1, l2) = (link.clone(), link.clone());
        let anew = self.chosen_anew(p);
        let (state, sub) = match (self.same, anew) {
            (Some(false), _) | (_, true) => (tr!("cloud-pub-dirty"), when(p.at_ms)),
            (Some(true), _) => (tr!("cloud-pub-same"), when(p.at_ms)),
            (None, _) => (tr!("cloud-pub-live"), when(p.at_ms)),
        };
        let address = div()
            .flex()
            .items_center()
            .gap(t.space_2)
            .px(t.space_3)
            .py(t.space_2_5)
            .rounded(t.radius_md)
            .bg(t.surface_sunken)
            .child(Icon::new(if p.open { IconName::Globe } else { IconName::Link }).size(t.icon_sm).color(t.accent_text))
            .child(div().id("cpub-at").flex_1().min_w_0().truncate().text_size(t.text_sm).text_color(t.text_strong).child(shown.clone()).tooltip(Tooltip::text(shown)));
        let (icon, text) = if self.copied { (IconName::Check, tr!("cloud-share-link-copied")) } else { (IconName::Copy, tr!("cloud-pub-copy-link")) };
        let buttons = div()
            .flex()
            .flex_wrap()
            .gap(t.space_2)
            .child(Button::new("cpub-cp", text).sm().primary().icon(icon).on_click(cx.listener(move |this, _, _, cx| this.copy_link(&l1, cx))))
            .child(Button::new("cpub-see", tr!("common-open")).sm().outline().icon(IconName::ExternalLink).on_click(move |_, _, cx| crate::kinds::open_url(cx, &l2)));
        let id = p.id;
        let update = div()
            .flex()
            .items_center()
            .gap(t.space_3)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().text_size(t.text_sm).font_weight(FontWeight::MEDIUM).text_color(t.text_strong).child(state))
                    .child(div().text_size(t.text_xs).text_color(t.text_muted).child(sub)),
            )
            .child(
                Button::new("cpub-up", tr!("cloud-pub-update"))
                    .sm()
                    .busy(self.sending.is_some())
                    .disabled(self.sending.is_some() || (self.same == Some(true) && !anew))
                    .on_click(cx.listener(|this, _, _, cx| this.send(cx))),
            );
        let foot = if self.asking == Some(Asked::Stop) {
            ask_row(
                "cpub-ask-stop",
                tr!("cloud-pub-stop-ask"),
                tr!("cloud-pub-stop-ask-sub"),
                Button::new("cpub-stay", tr!("common-cancel")).sm().on_click(cx.listener(|this, _, _, cx| {
                    this.asking = None;
                    cx.notify();
                })),
                Button::new("cpub-out", tr!("cloud-pub-stop")).sm().danger().on_click(cx.listener(move |this, _, _, cx| this.stop(id, cx))),
                true,
                t,
            )
        } else {
            div()
                .flex()
                .child(Button::new("cpub-stop", tr!("cloud-pub-stop")).ghost().sm().icon(IconName::X).disabled(self.busy || self.sending.is_some()).on_click(cx.listener(|this, _, _, cx| {
                    this.asking = Some(Asked::Stop);
                    cx.notify();
                })))
                .into_any_element()
        };
        let d = div().w_full().flex().flex_col().gap(t.space_3).child(address);
        let d = if p.withdrawn {
            d.child(error_line(tr!("cloud-pub-withdrawn").into(), t))
        } else {
            d.child(buttons).child(update).children(self.going()).child(self.options(true, t, cx)).children(self.error.clone().map(|e| error_line(e, t)))
        };
        d.child(foot).into_any_element()
    }

    fn body(&self, t: &Tokens, cx: &mut Context<Self>) -> (&'static str, AnyElement) {
        let wait = || {
            div().flex().items_center().justify_center().h(px(120.)).child(Icon::new(IconName::LoaderCircle).size(t.icon_md).color(t.text_muted).spin(true)).into_any_element()
        };
        let Some(l) = &self.list else {
            return match &self.list_error {
                Some(e) => {
                    let app = self.app.clone();
                    let again = Button::new("cpub-retry", tr!("common-retry")).icon(IconName::RefreshCw).on_click(move |_, _, cx| {
                        app.update(cx, |a, cx| a.cloud_pages_load(cx)).ok();
                    });
                    ("cpub-none", EmptyState::new(IconName::CircleAlert, e.clone()).action(again).into_any_element())
                }
                None => ("cpub-wait", wait()),
            };
        };
        if let Some(p) = self.published() {
            return ("cpub-live", self.live_one(&p, t, cx));
        }
        if !l.allowed {
            return ("cpub-plan", EmptyState::new(IconName::Globe, tr!("cloud-pub-no-plan")).into_any_element());
        }
        match self.leads {
            None => ("cpub-wait", wait()),
            Some(false) if !l.editors.contains(&self.nb) => ("cpub-may-not", EmptyState::new(IconName::Globe, tr!("cloud-pub-err-may-not")).into_any_element()),
            _ => ("cpub-new", self.new_one(t, cx)),
        }
    }
}

/// «Publicada el 25 de diciembre».
fn when(ms: i64) -> String {
    tr!("cloud-pub-when", date = super::account_dialog::day(ms).as_str())
}

impl Render for PublishPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        let (key, body) = self.body(&t, cx);
        fade_in(div().w_full().child(body), key, &t).into_any_element()
    }
}

// ---------------------------------------------------------------- Ajustes › Folio Cloud › «Publicado»

pub struct PublishedPage {
    app: WeakEntity<FolioApp>,
    asking: Option<Uuid>,
    busy: Option<Uuid>,
    copied: Option<Uuid>,
    error: Option<SharedString>,
    task: Option<Task<()>>,
    copied_task: Option<Task<()>>,
}

impl PublishedPage {
    pub fn new(app: WeakEntity<FolioApp>) -> Self {
        Self { app, asking: None, busy: None, copied: None, error: None, task: None, copied_task: None }
    }

    fn stop(&mut self, id: Uuid, cx: &mut Context<Self>) {
        self.asking = None;
        self.busy = Some(id);
        let app = self.app.clone();
        self.task = Some(cx.spawn(async move |this, cx| {
            let Ok(t) = app.update(cx, |a, cx| a.cloud_pages_do(move |a| async move { a.unpublish_page(id).await }, cx)) else { return };
            let e = t.await;
            this.update(cx, |this, cx| {
                this.busy = None;
                this.error = e.map(Into::into);
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn row(&self, p: &Published, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let id = p.id;
        let name = match &p.about {
            Some(a) if !a.title.trim().is_empty() => a.title.clone(),
            Some(_) => tr!("common-untitled"),
            // Somebody else's: what it says is theirs.
            None if p.open => p.slug.clone(),
            None => tr!("cloud-pub-somebodys"),
        };
        if self.asking == Some(id) {
            return ask_row(
                format!("cpubl-ask-{id}"),
                tr!("cloud-pub-stop-ask-name", name = name.as_str()),
                tr!("cloud-pub-stop-ask-short"),
                Button::new("cpubl-no", tr!("common-cancel")).sm().on_click(cx.listener(|this, _, _, cx| {
                    this.asking = None;
                    cx.notify();
                })),
                Button::new("cpubl-yes", tr!("cloud-pub-stop")).sm().danger().on_click(cx.listener(move |this, _, _, cx| this.stop(id, cx))),
                false,
                t,
            );
        }
        let mut facts = vec![if p.withdrawn { tr!("cloud-pub-withdrawn-short") } else if p.open { tr!("cloud-pub-anyone") } else { tr!("cloud-pub-link") }];
        facts.extend(p.by.as_ref().map(|b| tr!("cloud-pub-by", who = b.as_str())));
        facts.push(super::sync_dialog::space_label(p.bytes));
        let link = p.link.clone().filter(|_| !p.withdrawn);
        let copied = self.copied == Some(id);
        let small = t.phone.is_some();
        let buttons = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(t.space_1)
            .children(link.map(|l| {
                let (icon, text) = if copied { (IconName::Check, tr!("cloud-share-link-copied")) } else { (IconName::Copy, tr!("cloud-pub-copy-link")) };
                let go = cx.listener(move |this: &mut Self, _: &gpui::ClickEvent, _: &mut Window, cx: &mut Context<Self>| {
                    cx.write_to_clipboard(ClipboardItem::new_string(l.clone()));
                    this.copied = Some(id);
                    this.copied_task = Some(cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(Duration::from_millis(2600)).await;
                        this.update(cx, |this, cx| {
                            this.copied = None;
                            cx.notify();
                        })
                        .ok();
                    }));
                    cx.notify();
                });
                if small {
                    IconButton::new(SharedString::from(format!("cpubl-cp-{id}")), icon).tooltip(text).on_click(go).into_any_element()
                } else {
                    Button::new(SharedString::from(format!("cpubl-cp-{id}")), text).sm().ghost().icon(icon).on_click(go).into_any_element()
                }
            }))
            .child(IconButton::new(SharedString::from(format!("cpubl-x-{id}")), IconName::X).tooltip(tr!("cloud-pub-stop")).disabled(self.busy.is_some()).on_click(cx.listener(move |this, _, _, cx| {
                this.asking = Some(id);
                cx.notify();
            })));
        div()
            .flex()
            .items_center()
            .gap(t.space_3)
            .px(t.space_4)
            .py(t.space_3)
            .child(super::notebooks_dialog::tile(if p.open { IconName::Globe } else { IconName::Link }, t))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().font_weight(FontWeight::MEDIUM).text_color(t.text_strong).child(name))
                    .child(div().truncate().text_size(t.text_sm).text_color(t.text_muted).child(facts.join(" · "))),
            )
            .child(buttons)
            .into_any_element()
    }
}

impl Render for PublishedPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        let (list, error) = self.app.read_with(cx as &App, |a, _| a.published_list()).unwrap_or_default();
        let mut g = SettingsGroup::new();
        match &list {
            Some(l) if l.pages.is_empty() => g = g.row(folio_ui::forms::SettingsRow::new(tr!("cloud-pub-nothing")).description(tr!("cloud-pub-nothing-sub"))),
            Some(l) => {
                for p in &l.pages {
                    g = g.row(self.row(p, &t, cx));
                }
            }
            None => g = g.row(folio_ui::forms::SettingsRow::new(error.unwrap_or_else(|| tr!("common-loading")))),
        }
        let s = folio_ui::forms::SettingsSection::new(tr!("cloud-pub-title"));
        match self.error.clone() {
            Some(e) => s.child(error_line(e, &t)).child(g),
            None => s.child(g),
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn an_address_is_put_right_while_it_is_typed() {
        for (a, b) in [("Viaje a Lisboa", "viaje-a-lisboa"), ("día ", "dia-"), ("  ", ""), ("a--b", "a-b"), ("a-", "a-")] {
            assert_eq!(super::typed_slug(a), b, "{a}");
        }
    }
}
