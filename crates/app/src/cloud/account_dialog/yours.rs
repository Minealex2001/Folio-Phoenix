//! «Tus datos»: move the account to another address, and delete it.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use folio_i18n::tr;
use folio_sync::account::{Account, AccountError};
use folio_sync::CloudNotebook;
use folio_ui::forms::{SettingsGroup, SettingsRow};
use folio_ui::motion::Presence;
use folio_ui::overlays::Dialog;
use folio_ui::prelude::*;
use folio_ui::surfaces::CalloutTone;
use folio_ui::{Tokens, tokens};
use gpui::{Focusable as _, prelude::*};
use gpui::{AnyElement, Context, Entity, EventEmitter, FocusHandle, Hsla, KeyDownEvent, Render, SharedString, Subscription, Task, Window, div, px};

use super::errors::{Shown, clock, shown};
use super::parts;
use crate::cloud::{Cloud, CloudEvent};
use crate::field::{FieldEvent, TextField};

/// Another code can be asked for after this long.
const RESEND: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Email,
    Delete,
}

pub enum YoursEvent {
    /// «Descargar mis datos…», from the dialog that deletes the account.
    Download,
    Closed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Step {
    // Another address
    Ask,
    Code,
    Moved,
    // Deleting
    /// Looking at what the account has.
    Looking,
    /// Others use these: they need another owner first.
    Shared(Vec<String>),
    /// How many notebooks go, and the names of those that are not on this computer.
    Delete { count: usize, away: Vec<String> },
}

pub struct YoursDialog {
    cloud: Entity<Cloud>,
    step: Step,
    turn: usize,
    forward: bool,
    presence: Presence,
    focus: FocusHandle,
    before: Option<FocusHandle>,
    focus_request: bool,
    /// The address before the change.
    from: String,
    to: Entity<TextField>,
    pw: Entity<TextField>,
    code: Entity<TextField>,
    address: String,
    sent: Option<Instant>,
    resent: bool,
    bad_code: usize,
    error: Option<Shown>,
    busy: bool,
    task: Option<Task<()>>,
    _clock: Task<()>,
    _subs: Vec<Subscription>,
}

impl EventEmitter<YoursEvent> for YoursDialog {}

impl YoursDialog {
    pub fn new(kind: Kind, cloud: Entity<Cloud>, cx: &mut Context<Self>) -> Self {
        let to = cx.new(|cx| TextField::plain("yours-to", &tr!("cloud-acct-email-hint"), cx).max_chars(254));
        let pw = cx.new(|cx| TextField::secret("yours-pw", "", cx));
        let code = cx.new(|cx| TextField::plain("yours-code", "", cx));
        let mut subs: Vec<Subscription> = [&to, &pw, &code]
            .map(|f| {
                cx.subscribe(f, |this: &mut Self, f, ev: &FieldEvent, cx| match ev {
                    FieldEvent::Submit => this.forward(cx),
                    FieldEvent::Escape => this.close(cx),
                    FieldEvent::Changed => this.changed(&f, cx),
                })
            })
            .into();
        // The session ended meanwhile: there is no account to change.
        subs.push(cx.subscribe(&cloud, |this, cloud, ev: &CloudEvent, cx| {
            if matches!(ev, CloudEvent::Account) && cloud.read(cx).account().is_none() {
                this.close(cx);
            }
        }));
        let mut presence = Presence::new(false);
        presence.set(true, tokens(cx).motion_base, cx);
        let clock = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(500)).await;
                let gone = this.update(cx, |this, cx| {
                    if matches!(this.error, Some(Shown::Wait(_))) || this.step == Step::Code {
                        cx.notify();
                    }
                });
                if gone.is_err() {
                    break;
                }
            }
        });
        let from = cloud.read(cx).email().unwrap_or_default();
        let mut me = Self {
            cloud,
            step: if kind == Kind::Email { Step::Ask } else { Step::Looking },
            turn: 0,
            forward: true,
            presence,
            focus: cx.focus_handle(),
            before: None,
            focus_request: true,
            from,
            to,
            pw,
            code,
            address: String::new(),
            sent: None,
            resent: false,
            bad_code: 0,
            error: None,
            busy: false,
            task: None,
            _clock: clock,
            _subs: subs,
        };
        if kind == Kind::Delete {
            me.look(cx);
        }
        me
    }

    pub fn refocus(&mut self, cx: &mut Context<Self>) {
        self.focus_request = true;
        cx.notify();
    }

    fn go(&mut self, step: Step, forward: bool, cx: &mut Context<Self>) {
        self.step = step;
        self.turn += 1;
        self.forward = forward;
        self.error = None;
        self.focus_request = true;
        cx.notify();
    }

    fn run<T: Send + 'static, F: Future<Output = Result<T>> + Send + 'static>(
        &mut self,
        what: &'static str,
        cx: &mut Context<Self>,
        f: impl FnOnce(Arc<Account>) -> F,
        done: impl FnOnce(&mut Self, Result<T>, &mut Context<Self>) + 'static,
    ) {
        let job = self.cloud.update(cx, |c, cx| c.with_account(f, cx));
        self.wait_for(what, job, cx, done);
    }

    fn wait_for<T: 'static>(&mut self, what: &'static str, job: Task<Result<T>>, cx: &mut Context<Self>, done: impl FnOnce(&mut Self, Result<T>, &mut Context<Self>) + 'static) {
        self.busy = true;
        self.error = None;
        self.task = Some(cx.spawn(async move |this, cx| {
            let r = job.await;
            if let Err(e) = &r {
                crate::diag::warn("cloud: an account change failed", &[("step", what.into()), ("error", crate::diag::err(e))]);
            }
            this.update(cx, |this, cx| {
                this.busy = false;
                done(this, r, cx);
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn fail(&mut self, e: &anyhow::Error, cx: &mut Context<Self>) {
        let bad = match e.downcast_ref() {
            Some(AccountError::WrongPassword { .. }) => Some(&self.pw),
            Some(AccountError::AddressTaken) => Some(&self.to),
            Some(AccountError::WrongCode | AccountError::CodeGone) => {
                self.bad_code += 1;
                Some(&self.code)
            }
            _ => None,
        };
        if let Some(f) = bad {
            f.update(cx, |f, cx| {
                f.fail(cx);
                f.select_all(cx);
            });
        }
        self.error = Some(shown(e));
        self.focus_request = true;
        cx.notify();
    }

    fn changed(&mut self, f: &Entity<TextField>, cx: &mut Context<Self>) {
        self.error = self.error.take().filter(Shown::waiting);
        if *f == self.code {
            f.update(cx, |f, cx| f.keep_digits(parts::CODE_DIGITS, cx));
            self.resent = false;
            if self.step == Step::Code && self.can_go(cx) {
                self.finish(cx);
            }
        }
        cx.notify();
    }

    fn can_go(&self, cx: &gpui::App) -> bool {
        if self.busy || !self.presence.is_open() || self.error.as_ref().is_some_and(Shown::waiting) {
            return false;
        }
        let pw = !self.pw.read(cx).is_empty();
        match &self.step {
            Step::Ask => pw && self.new_address(cx).is_some(),
            Step::Code => self.code.read(cx).value().chars().count() == parts::CODE_DIGITS && !self.code.read(cx).is_invalid(),
            Step::Delete { .. } => pw,
            // Retried once it failed.
            Step::Looking => self.error.is_some(),
            Step::Moved | Step::Shared(_) => true,
        }
    }

    /// The address written, if it is one and another.
    fn new_address(&self, cx: &gpui::App) -> Option<String> {
        let to = self.to.read(cx).value().trim().to_lowercase();
        (parts::is_email(&to) && to != self.from.to_lowercase()).then_some(to)
    }

    fn forward(&mut self, cx: &mut Context<Self>) {
        if self.step == Step::Ask && self.pw.read(cx).is_empty() && self.new_address(cx).is_some() {
            self.focus_request = true;
            return cx.notify();
        }
        if !self.can_go(cx) {
            return;
        }
        match self.step {
            Step::Ask => self.ask(cx),
            Step::Code => self.finish(cx),
            Step::Looking => self.look(cx),
            Step::Delete { .. } => self.delete(cx),
            Step::Moved | Step::Shared(_) => self.close(cx),
        }
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        if !self.presence.is_open() {
            return;
        }
        self.busy = false;
        for f in [&self.pw, &self.code] {
            f.update(cx, |f, cx| f.clear(cx));
        }
        let hold = tokens(cx).motion_base;
        self.presence.set(false, hold, cx);
        self.task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(hold + Duration::from_millis(40)).await;
            this.update(cx, |_, cx| cx.emit(YoursEvent::Closed)).ok();
        }));
        cx.notify();
    }

    // ---------------------------------------------------------------- another address

    fn ask(&mut self, cx: &mut Context<Self>) {
        let Some(to) = self.new_address(cx) else { return };
        self.address = to.clone();
        let pw = parts::secret(&self.pw, cx);
        self.run(
            "ask for a code to change the address",
            cx,
            move |a| async move {
                a.confirm_password(pw.as_bytes()).await?;
                a.change_email_start(&to).await
            },
            |this, r, cx| match r {
                Ok(()) => {
                    this.pw.update(cx, |f, cx| f.clear(cx));
                    this.code_sent(false, cx);
                    this.go(Step::Code, true, cx);
                }
                Err(e) => this.fail(&e, cx),
            },
        );
    }

    fn code_sent(&mut self, again: bool, cx: &mut Context<Self>) {
        self.sent = Some(Instant::now());
        self.resent = again;
        self.code.update(cx, |f, cx| f.clear(cx));
        self.focus_request = true;
    }

    fn resend(&mut self, cx: &mut Context<Self>) {
        let to = self.address.clone();
        self.run("ask for another code", cx, move |a| async move { a.change_email_start(&to).await }, |this, r, cx| match r {
            Ok(()) => this.code_sent(true, cx),
            Err(e) => this.start_again(&e, cx),
        });
    }

    /// The password was given too long ago: it is asked for again.
    fn start_again(&mut self, e: &anyhow::Error, cx: &mut Context<Self>) {
        if matches!(e.downcast_ref(), Some(AccountError::ConfirmPassword | AccountError::AddressTaken)) {
            self.go(Step::Ask, false, cx);
        }
        self.fail(e, cx);
    }

    fn finish(&mut self, cx: &mut Context<Self>) {
        let (to, code) = (self.address.clone(), parts::secret(&self.code, cx));
        self.run("change the address", cx, move |a| async move { a.change_email_finish(&to, &code).await }, |this, r, cx| match r {
            Ok(()) => {
                this.cloud.update(cx, |c, cx| c.address_changed(this.address.clone(), cx));
                this.go(Step::Moved, true, cx);
            }
            Err(e) => this.start_again(&e, cx),
        });
    }

    // ---------------------------------------------------------------- deleting

    fn look(&mut self, cx: &mut Context<Self>) {
        let here = self.cloud.update(cx, |c, cx| c.local_copies(cx));
        self.run(
            "look at what the account has",
            cx,
            move |a| async move {
                let (all, shared) = tokio::try_join!(a.notebooks(), a.shared_notebooks())?;
                let here: BTreeSet<_> = here.await.into_iter().map(|c| c.0).collect();
                Ok((all, shared, here))
            },
            |this, r, cx| match r {
                Ok((all, shared, here)) => {
                    let names = |l: Vec<&CloudNotebook>| l.into_iter().map(name_of).collect::<Vec<_>>();
                    let own: Vec<_> = all.iter().filter(|n| n.owned).collect();
                    let step = if shared.is_empty() {
                        Step::Delete { count: own.len(), away: names(own.into_iter().filter(|n| !here.contains(&n.id)).collect()) }
                    } else {
                        Step::Shared(names(own.into_iter().filter(|n| shared.contains(&n.id)).collect()))
                    };
                    this.go(step, true, cx);
                }
                Err(e) => this.fail(&e, cx),
            },
        );
    }

    fn delete(&mut self, cx: &mut Context<Self>) {
        let pw = parts::secret(&self.pw, cx);
        let job = self.cloud.update(cx, |c, cx| c.delete_account(pw, cx));
        self.wait_for(
            "delete the account",
            job,
            cx,
            |this, r, cx| match r {
                Ok(()) => this.close(cx),
                // Shared from another computer meanwhile.
                Err(e) if e.downcast_ref() == Some(&AccountError::SharesNotebooks) => {
                    this.go(Step::Looking, false, cx);
                    this.look(cx);
                }
                Err(e) => this.fail(&e, cx),
            },
        );
    }

    fn take_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.before.is_none() {
            self.before = window.focused(cx);
        }
        let f = match self.step {
            Step::Ask if self.new_address(cx).is_none() || self.to.read(cx).is_invalid() => &self.to,
            Step::Ask | Step::Delete { .. } => &self.pw,
            Step::Code => &self.code,
            _ => return window.focus(&self.focus, cx),
        };
        f.update(cx, |f, cx| f.focus(window, cx));
    }

    // ---------------------------------------------------------------- drawing

    fn main(&self, text: String, cx: &mut Context<Self>) -> Button {
        Button::new("yours-go", text).primary().busy(self.busy).disabled(!self.busy && !self.can_go(cx)).on_click(cx.listener(|this, _, _, cx| this.forward(cx)))
    }

    fn draw(&mut self, window: &mut Window, t: &Tokens, cx: &mut Context<Self>) -> Dialog {
        let error = self.error.as_ref().and_then(Shown::now).map(|e| parts::error(e, cx));
        let cancel = Button::new("yours-cancel", tr!("common-cancel")).on_click(cx.listener(|this, _, _, cx| this.close(cx)));
        match self.step.clone() {
            Step::Ask => Dialog::new(tr!("cloud-yours-email-title"))
                .icon(IconName::Mail, false)
                .subtitle(tr!("cloud-yours-email-sub", email = self.from.as_str()))
                .child(parts::label(tr!("cloud-yours-email-new"), cx))
                .child(self.to.clone())
                .child(parts::label(tr!("cloud-acct-pw-title"), cx))
                .child(self.pw.clone())
                .children(error)
                .action(cancel)
                .action(self.main(tr!("common-continue"), cx)),
            Step::Code => {
                let left = self.sent.map_or(Duration::ZERO, |s| RESEND.saturating_sub(s.elapsed()));
                let resend = if left.is_zero() { tr!("cloud-acct-resend") } else { tr!("cloud-acct-resend-in", time = clock(left).as_str()) };
                let field = self.code.clone();
                Dialog::new(tr!("cloud-acct-code-title"))
                    .icon(IconName::Mail, false)
                    .subtitle(tr!("cloud-acct-code-sub", email = self.address.as_str()))
                    .child(parts::code_cells(&field, self.bad_code, self.busy, window, cx))
                    .child(
                        div()
                            .flex()
                            .justify_center()
                            .gap(t.space_4)
                            .child(parts::link("yours-resend", resend, self.busy || !left.is_zero(), cx.listener(|this, _, _, cx| this.resend(cx))))
                            .child(parts::link("yours-change", tr!("cloud-acct-change-email"), self.busy, cx.listener(|this, _, _, cx| this.go(Step::Ask, false, cx)))),
                    )
                    .children(error.map(parts::centred))
                    .when(self.resent, |d| d.child(parts::centred(parts::good(tr!("cloud-acct-resent"), cx))))
                    .when(self.busy, |d| d.child(parts::centred(parts::waiting(tr!("cloud-acct-checking"), cx).into_any_element())))
                    .action(cancel)
                    .action(self.main(tr!("common-continue"), cx))
            }
            Step::Moved => Dialog::new("")
                .child(parts::done(tr!("cloud-yours-email-done"), Some(tr!("cloud-yours-email-done-sub", new = self.address.as_str(), old = self.from.as_str()).into()), self.turn, cx))
                .action(self.main(tr!("common-done"), cx)),
            Step::Looking => {
                let d = Dialog::new(tr!("cloud-yours-delete-title")).icon(IconName::Trash2, true);
                match error {
                    Some(e) => d.child(e).action(cancel).action(self.main(tr!("common-retry"), cx)),
                    None => d.child(parts::waiting(tr!("cloud-yours-looking"), cx)).action(cancel),
                }
            }
            Step::Shared(names) => Dialog::new(tr!("cloud-yours-shared-title"))
                .icon(IconName::Users, false)
                .subtitle(tr!("cloud-yours-shared-sub"))
                .child(scrolled(names.into_iter().fold(SettingsGroup::new(), |g, n| g.row(SettingsRow::new(n))), "yours-shared"))
                .action(self.main(tr!("common-close"), cx)),
            Step::Delete { count, away } => {
                let day = super::day(crate::keys::now_ms() + 30 * 86_400_000);
                let mut d = Dialog::new(tr!("cloud-yours-delete-title")).icon(IconName::Trash2, true).subtitle(tr!("cloud-yours-delete-sub", date = day.as_str())).child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(t.space_2)
                        .child(point(IconName::X, t.danger, tr!("cloud-yours-delete-lost", count = count as i64), t))
                        .child(point(IconName::X, t.danger, tr!("cloud-yours-delete-out"), t))
                        .child(point(IconName::Check, t.accent, tr!("cloud-yours-delete-stay"), t)),
                );
                if !away.is_empty() {
                    let text = if away.len() > 3 {
                        tr!("cloud-yours-delete-away-many", count = away.len() as i64)
                    } else {
                        tr!("cloud-yours-delete-away", names = away.iter().map(|n| format!("«{n}»")).collect::<Vec<_>>().join(", ").as_str(), count = away.len() as i64)
                    };
                    d = d.child(Callout::new().tone(CalloutTone::Warning).icon(IconName::TriangleAlert).text(text)).child(div().flex().ml(-t.space_2_5).child(parts::link(
                        "yours-download",
                        tr!("cloud-yours-delete-download"),
                        self.busy,
                        cx.listener(|this, _, _, cx| {
                            this.close(cx);
                            cx.emit(YoursEvent::Download);
                        }),
                    )));
                }
                d.child(parts::label(tr!("cloud-acct-pw-title"), cx)).child(self.pw.clone()).children(error).action(cancel).action(
                    Button::new("yours-delete", tr!("cloud-yours-delete-go"))
                        .danger()
                        .busy(self.busy)
                        .disabled(!self.busy && !self.can_go(cx))
                        .on_click(cx.listener(|this, _, _, cx| this.forward(cx))),
                )
            }
        }
    }
}

pub(in crate::cloud) fn name_of(n: &CloudNotebook) -> String {
    n.name.clone().unwrap_or_else(|| tr!("cloud-set-list-unnamed"))
}

/// A long list scrolls inside the dialog.
pub(in crate::cloud) fn scrolled(e: impl IntoElement, id: &'static str) -> AnyElement {
    div().id(id).flex().flex_col().max_h(px(260.)).overflow_y_scroll().child(div().flex_none().child(e)).into_any_element()
}

/// What happens, with its mark.
fn point(icon: IconName, tint: Hsla, s: impl Into<SharedString>, t: &Tokens) -> impl IntoElement {
    div()
        .flex()
        .items_start()
        .gap(t.space_2_5)
        .text_size(t.text_md)
        .text_color(t.text)
        .child(div().flex_none().pt(t.space_0_5).child(Icon::new(icon).size(t.icon_md).color(tint)))
        .child(div().flex_1().min_w_0().child(s.into()))
}

impl Render for YoursDialog {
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
            self.take_focus(window, cx);
        }
        let t = tokens(cx).clone();
        let dlg = self.draw(window, &t, cx).layer(true).leaving(!self.presence.is_open()).epoch(self.presence.epoch()).step(self.turn, self.forward);
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                match ev.keystroke.key.as_str() {
                    "enter" if this.focus.is_focused(window) => this.forward(cx),
                    "tab" if this.step == Step::Ask => {
                        let to = this.to.read(cx).focus_handle(cx).is_focused(window);
                        let f = if to { &this.pw } else { &this.to };
                        f.update(cx, |f, cx| f.focus(window, cx));
                    }
                    "escape" => this.close(cx),
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .child(dlg)
            .into_any_element()
    }
}
