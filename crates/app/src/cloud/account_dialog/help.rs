//! «Un equipo nuevo quiere entrar»: this computer, signed in, shows the code the new one asks for. It works with
//! the notebook locked and with none open: the account's keys are not the notebook's.

use std::sync::Arc;
use std::time::{Duration, Instant};

use folio_cloud_proto::Uuid;
use folio_cloud_proto::api::LinkRequest;
use folio_i18n::tr;
use folio_sync::LinkHost;
use folio_ui::forms::KeyGrid;
use folio_ui::motion::{Presence, glided};
use folio_ui::overlays::Dialog;
use folio_ui::prelude::*;
use folio_ui::primitives::ProgressBar;
use folio_ui::tokens;
use gpui::prelude::*;
use gpui::{Context, Entity, EventEmitter, FocusHandle, KeyDownEvent, Render, SharedString, Task, Window, div};
use tokio::sync::Mutex;
use zeroize::Zeroizing;

use super::errors::{Shown, clock, shown};
use super::{parts, passkey};
use crate::cloud::Cloud;

pub struct HelpClosed;

enum Phase {
    Preparing,
    Code { code: Zeroizing<String>, until: Instant, total: Duration },
    Done,
    Over(Shown),
}

pub struct HelpDialog {
    cloud: Entity<Cloud>,
    link: Uuid,
    phase: Phase,
    turn: usize,
    presence: Presence,
    focus: FocusHandle,
    before: Option<FocusHandle>,
    focus_request: bool,
    /// The task that waits for the other computer holds it.
    host: Arc<Mutex<Option<LinkHost>>>,
    task: Option<Task<()>>,
    _clock: Task<()>,
}

impl EventEmitter<HelpClosed> for HelpDialog {}

impl HelpDialog {
    pub fn new(req: LinkRequest, cloud: Entity<Cloud>, cx: &mut Context<Self>) -> Self {
        let mut presence = Presence::new(false);
        presence.set(true, tokens(cx).motion_base, cx);
        let clock = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(500)).await;
                let gone = this.update(cx, |this: &mut Self, cx| {
                    if matches!(this.phase, Phase::Code { .. }) {
                        cx.notify();
                    }
                });
                if gone.is_err() {
                    break;
                }
            }
        });
        let mut me = Self {
            cloud,
            link: req.link,
            phase: Phase::Preparing,
            turn: 0,
            presence,
            focus: cx.focus_handle(),
            before: None,
            focus_request: true,
            host: Arc::default(),
            task: None,
            _clock: clock,
        };
        me.start(req, cx);
        me
    }

    pub fn link(&self) -> Uuid {
        self.link
    }

    fn start(&mut self, req: LinkRequest, cx: &mut Context<Self>) {
        let Some(a) = self.cloud.read(cx).account() else {
            return self.to(Phase::Over(Shown::text(tr!("cloud-acct-err-session"))), cx);
        };
        let slot = self.host.clone();
        let show = {
            let slot = slot.clone();
            async move {
                let mut slot = slot.lock().await;
                let h = a.show_link_code(&req).await?;
                let what = (h.code(), h.expires_in());
                *slot = Some(h);
                Ok(what)
            }
        };
        let wait = async move {
            match slot.lock().await.as_mut() {
                Some(h) => h.wait().await,
                None => Ok(()),
            }
        };
        let cloud = self.cloud.clone();
        let showing = cloud.update(cx, |c, cx| c.run(show, cx));
        let link = self.link;
        self.task = Some(cx.spawn(async move |this, cx| {
            let r = match showing.await {
                Ok((code, left)) => {
                    let waiting = this.update(cx, |this, cx| {
                        this.to(Phase::Code { code, until: Instant::now() + left, total: left.max(Duration::from_secs(1)) }, cx);
                        cloud.update(cx, |c, cx| c.run(wait, cx))
                    });
                    match waiting {
                        Ok(w) => w.await,
                        Err(_) => return,
                    }
                }
                Err(e) => Err(e),
            };
            if let Err(e) = &r {
                crate::diag::warn("cloud: helping another device ended without it", &[("link", passkey::id(link)), ("error", crate::diag::err(e))]);
            }
            this.update(cx, |this, cx| {
                this.to(
                    match r {
                        Ok(()) => Phase::Done,
                        Err(e) => Phase::Over(shown(&e)),
                    },
                    cx,
                )
            })
            .ok();
        }));
    }

    fn to(&mut self, p: Phase, cx: &mut Context<Self>) {
        self.phase = p;
        self.turn += 1;
        self.focus_request = true;
        cx.notify();
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        if !self.presence.is_open() {
            return;
        }
        self.task = None;
        if matches!(self.phase, Phase::Preparing | Phase::Code { .. }) {
            // Turned down: the other computer is told now, not in five minutes.
            let (host, link, a) = (self.host.clone(), self.link, self.cloud.read(cx).account());
            self.cloud.update(cx, |c, cx| {
                c.run(
                    async move {
                        match (host.lock().await.take(), a) {
                            (Some(h), _) => h.cancel().await,
                            (None, Some(a)) => a.refuse_link(link).await,
                            (None, None) => Ok(()),
                        }
                    },
                    cx,
                )
                .detach();
            });
        }
        let hold = tokens(cx).motion_base;
        self.presence.set(false, hold, cx);
        self.task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(hold + Duration::from_millis(40)).await;
            this.update(cx, |_, cx| cx.emit(HelpClosed)).ok();
        }));
        cx.notify();
    }
}

impl Render for HelpDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.presence.is_open()
            && let Some(f) = self.before.take()
        {
            window.focus(&f, cx);
        }
        if !self.presence.mounted() {
            return div().into_any_element();
        }
        if self.focus_request && self.presence.is_open() {
            self.focus_request = false;
            if self.before.is_none() {
                self.before = window.focused(cx);
            }
            window.focus(&self.focus, cx);
        }
        let t = tokens(cx).clone();
        let title = match self.phase {
            Phase::Done => String::new(),
            Phase::Over(_) => tr!("cloud-acct-help-over"),
            _ => tr!("cloud-acct-help-toast"),
        };
        let mut dlg = Dialog::new(title).layer(true).leaving(!self.presence.is_open()).epoch(self.presence.epoch()).step(self.turn, true);
        if !matches!(self.phase, Phase::Done) {
            dlg = dlg.icon(IconName::Laptop, false);
        }
        match &self.phase {
            Phase::Preparing => dlg = dlg.subtitle(tr!("cloud-acct-help-sub")).child(parts::waiting(tr!("cloud-acct-help-preparing"), cx)),
            Phase::Code { code, until, total } => {
                let left = until.saturating_duration_since(Instant::now());
                let part = glided("acct-help-left", &t, left.as_secs_f32() / total.as_secs_f32(), Duration::from_millis(600), 0., window, cx);
                let groups: Vec<SharedString> = code.split('-').map(|g| g.to_string().into()).collect();
                dlg = dlg.subtitle(tr!("cloud-acct-help-sub")).child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(t.space_3)
                        .p(t.space_4)
                        .rounded(t.radius_lg)
                        .bg(t.surface)
                        .border_1()
                        .border_color(t.border)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(t.space_2)
                                .text_size(t.text_caption)
                                .text_color(t.text_faint)
                                .child(Icon::new(IconName::Laptop).size(t.icon_sm).color(t.text_faint))
                                .child(tr!("cloud-acct-help-code")),
                        )
                        .child(KeyGrid::new("acct-help-grid", groups).columns(3))
                        .child(ProgressBar::new(part))
                        .child(parts::note(tr!("cloud-acct-help-left", time = clock(left).as_str()), cx)),
                );
            }
            Phase::Done => dlg = dlg.child(parts::done(tr!("cloud-acct-ready"), Some(tr!("cloud-acct-help-done").into()), self.turn, cx)),
            Phase::Over(e) => dlg = dlg.children(e.now().map(|e| parts::error(e, cx))),
        }
        let done = matches!(self.phase, Phase::Done | Phase::Over(_));
        let b = Button::new("acct-help-close", match self.phase {
            Phase::Done => tr!("common-done"),
            Phase::Over(_) => tr!("common-close"),
            _ => tr!("common-cancel"),
        }).on_click(cx.listener(|this, _, _, cx| this.close(cx)));
        let dlg = dlg.action(if done { b.primary() } else { b });
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(move |this, ev: &KeyDownEvent, window, cx| {
                match ev.keystroke.key.as_str() {
                    "enter" if done && this.focus.is_focused(window) => this.close(cx),
                    "escape" => this.close(cx),
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .child(dlg)
            .into_any_element()
    }
}
