//! Create an account, sign in on a new computer, recover the access, and show a code to another device.
//!
//! - `dialog.rs`: «Crear cuenta» and «Entrar en Folio Cloud».
//! - `small.rs`: what Ajustes opens (confirm or change the password, a new recovery key, a passkey).
//! - `yours.rs`: «Tus datos»: another address, and deleting the account.
//! - `help.rs`: the code shown to a new computer, also over the lock and with no notebook open.
//! - `errors.rs`, `parts.rs`, `passkey.rs`: messages, shared pieces, and which way a passkey goes.
//!
//! Debug builds: `FOLIO_START_CLOUD=create|signin|confirm|password|key|passkey|email|delete|export` opens that dialog once the window is up
//! (all but the first two as soon as the account is open; with commas, one after the other: `signin,password`), and `FOLIO_TEST_PASSKEY_PAGE` (see `passkey.rs`).

mod dialog;
mod errors;
mod help;
pub(super) mod parts;
mod passkey;
mod small;
pub(super) mod yours;

use web_time::Duration;

use folio_cloud_proto::Uuid;
use folio_cloud_proto::api::LinkRequest;
use folio_i18n::tr;
use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, Subscription};

use super::Session;
use super::ui::AccountFlow;
use crate::app::FolioApp;
use dialog::{AccountDialog, AccountEvent};
use help::{HelpClosed, HelpDialog};
use small::{Kind, SmallDialog, SmallEvent};
use yours::{YoursDialog, YoursEvent};
pub(crate) use yours::Kind as Yours;

/// A day as the dialogs say it, in local time.
pub(crate) fn day(ms: i64) -> String {
    crate::recovery_pdf::spanish_date(ms + crate::clock::Clock::now().offset_ms)
}

/// What went wrong, in words.
pub(super) fn error_words(e: &anyhow::Error) -> gpui::SharedString {
    errors::shown(e).now().unwrap_or_else(|| tr!("cloud-acct-err-other").into())
}

type Then = Box<dyn FnOnce(&mut FolioApp, &mut Context<FolioApp>)>;

#[derive(Default)]
pub struct AccountUi {
    main: Option<(Entity<AccountDialog>, Subscription)>,
    small: Option<(Entity<SmallDialog>, Subscription)>,
    /// What waits for the password in `small`.
    then: Option<Then>,
    yours: Option<(Entity<YoursDialog>, Subscription)>,
    help: Option<(Entity<HelpDialog>, Subscription)>,
    /// Devices asking for a code, with their notice.
    asking: Vec<(LinkRequest, u64)>,
    /// The dialogs were left out of the last frame (the lock is over them).
    hidden: bool,
}

impl FolioApp {
    /// Open the dialog. When it ends well, a new account is asked whether to sync the open notebook, and a
    /// computer that signed in sees «En Folio Cloud» (`open_cloud_notebooks`).
    pub(crate) fn open_cloud_account(&mut self, flow: AccountFlow, cx: &mut Context<Self>) {
        self.open_account_dialog(flow, false, cx);
    }

    /// The same over the first use, which goes on by itself when it closes.
    pub(crate) fn open_cloud_account_in_flow(&mut self, flow: AccountFlow, cx: &mut Context<Self>) {
        self.open_account_dialog(flow, true, cx);
    }

    fn open_account_dialog(&mut self, flow: AccountFlow, in_flow: bool, cx: &mut Context<Self>) {
        if self.cloud_ui.account.main.is_some() || matches!(self.cloud.read(cx).session(), Session::In(_)) {
            return;
        }
        let cloud = self.cloud.clone();
        let d = cx.new(|cx| AccountDialog::new(flow, in_flow, cloud, cx));
        let sub = cx.subscribe(&d, |this, d, ev: &AccountEvent, cx| match ev {
            AccountEvent::Sync => this.cloud_sync_toggle(true, cx),
            AccountEvent::Notebooks => this.open_cloud_notebooks(cx),
            AccountEvent::ConfirmThenPasskey => {
                let d = d.downgrade();
                this.cloud_confirm_password(
                    Box::new(move |_, cx| {
                        d.update(cx, |d, cx| d.add_passkey(false, cx)).ok();
                    }),
                    cx,
                );
            }
            AccountEvent::Closed => {
                this.cloud_ui.account.main = None;
                cx.notify();
            }
        });
        self.cloud_ui.account.main = Some((d, sub));
        cx.notify();
    }

    /// «Cambiar el correo» and «Borrar la cuenta».
    pub(crate) fn open_cloud_yours(&mut self, kind: Yours, cx: &mut Context<Self>) {
        if self.cloud.read(cx).account().is_none() || self.cloud_ui.account.yours.is_some() {
            return;
        }
        let cloud = self.cloud.clone();
        let d = cx.new(|cx| YoursDialog::new(kind, cloud, cx));
        let sub = cx.subscribe(&d, |this, _, ev: &YoursEvent, cx| match ev {
            YoursEvent::Download => this.open_cloud_export(cx),
            YoursEvent::Closed => {
                this.cloud_ui.account.yours = None;
                cx.notify();
            }
        });
        self.cloud_ui.account.yours = Some((d, sub));
        cx.notify();
    }

    fn open_small(&mut self, kind: Kind, cx: &mut Context<Self>) {
        if self.cloud.read(cx).account().is_none() {
            return self.open_cloud_account(AccountFlow::SignIn, cx);
        }
        let cloud = self.cloud.clone();
        let d = cx.new(|cx| SmallDialog::new(kind, cloud, cx));
        let sub = cx.subscribe(&d, |this, d, ev: &SmallEvent, cx| match ev {
            SmallEvent::Confirmed => {
                if let Some(then) = this.cloud_ui.account.then.take() {
                    then(this, cx);
                }
            }
            SmallEvent::PasswordChanged => this.toast_info(tr!("cloud-acct-changed"), cx),
            SmallEvent::Closed => {
                // (another one may have been opened from `then` meanwhile)
                if this.cloud_ui.account.small.as_ref().is_some_and(|(s, _)| *s == d) {
                    this.cloud_ui.account.small = None;
                    this.cloud_ui.account.then = None;
                }
                cx.notify();
            }
        });
        self.cloud_ui.account.then = None;
        self.cloud_ui.account.small = Some((d, sub));
        cx.notify();
    }

    /// «Confirma tu contraseña», for what answered `AccountError::ConfirmPassword`: asks for the encryption
    /// password and, once it is right, runs `then`. Cancelling it runs nothing.
    pub(crate) fn cloud_confirm_password(&mut self, then: Then, cx: &mut Context<Self>) {
        self.open_small(Kind::Confirm, cx);
        self.cloud_ui.account.then = Some(then);
    }

    /// «Cambiar contraseña de cifrado».
    pub(crate) fn cloud_change_password(&mut self, cx: &mut Context<Self>) {
        self.open_small(Kind::ChangePassword, cx);
    }

    /// «Generar una clave nueva» (recovery key of the account).
    pub(crate) fn cloud_new_recovery_key(&mut self, cx: &mut Context<Self>) {
        self.open_small(Kind::NewKey, cx);
    }

    /// «Añadir una passkey».
    pub(crate) fn cloud_add_passkey(&mut self, cx: &mut Context<Self>) {
        self.open_small(Kind::AddPasskey, cx);
    }

    /// «Un equipo nuevo quiere entrar · Mostrar código». The server says it again on every connection.
    pub(crate) fn cloud_link_requested(&mut self, r: LinkRequest, cx: &mut Context<Self>) {
        let ui = &self.cloud_ui.account;
        if ui.asking.iter().any(|(a, _)| a.link == r.link) || ui.help.as_ref().is_some_and(|(h, _)| h.read(cx).link() == r.link) {
            return;
        }
        crate::diag::info("cloud: a new device asks for a code", &[("link", passkey::id(r.link)), ("expires_ms", r.expires_in_ms.into())]);
        let link = r.link;
        let id = self.toast_sticky(
            tr!("cloud-acct-help-toast"),
            folio_ui::IconName::Laptop,
            tr!("cloud-acct-help-show"),
            std::rc::Rc::new(move |this, cx| this.show_link_code(link, cx)),
            Duration::from_millis(r.expires_in_ms),
            cx,
        );
        self.cloud_ui.account.asking.push((r, id));
        cx.notify();
    }

    fn show_link_code(&mut self, link: Uuid, cx: &mut Context<Self>) {
        let ui = &mut self.cloud_ui.account;
        // One at a time: the other notice stays.
        if ui.help.is_some() {
            return;
        }
        let Some(i) = ui.asking.iter().position(|(a, _)| a.link == link) else { return };
        let (r, id) = ui.asking.remove(i);
        self.dismiss_toast(id, cx);
        let cloud = self.cloud.clone();
        let d = cx.new(|cx| HelpDialog::new(r, cloud, cx));
        let sub = cx.subscribe(&d, |this, _, _: &HelpClosed, cx| {
            this.cloud_ui.account.help = None;
            // What was under it takes the keyboard again.
            if this.is_locked() {
                if let Some(l) = this.sec.lock.clone() {
                    l.update(cx, |l, cx| l.refocus(cx));
                }
            } else if let Some((d, _)) = &this.cloud_ui.account.small {
                d.update(cx, |d, cx| d.refocus(cx));
            } else if let Some((d, _)) = &this.cloud_ui.account.yours {
                d.update(cx, |d, cx| d.refocus(cx));
            } else if let Some((d, _)) = &this.cloud_ui.account.main {
                d.update(cx, |d, cx| d.refocus(cx));
            }
            cx.notify();
        });
        self.cloud_ui.account.help = Some((d, sub));
        cx.notify();
    }

    /// Over, however it ended (the dialog, if it is this one's, finds out on its own).
    pub(crate) fn cloud_link_ended(&mut self, link: Uuid, cx: &mut Context<Self>) {
        if let Some(i) = self.cloud_ui.account.asking.iter().position(|(a, _)| a.link == link) {
            let (_, id) = self.cloud_ui.account.asking.remove(i);
            self.dismiss_toast(id, cx);
            cx.notify();
        }
    }

    pub(crate) fn cloud_account_overlay(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        // They keep what was typed while the lock is up: reading the mail may lock Folio.
        let hidden = self.is_locked();
        let back = std::mem::replace(&mut self.cloud_ui.account.hidden, hidden) && !hidden;
        if hidden {
            return Vec::new();
        }
        let mut out = Vec::new();
        if let Some((d, _)) = &self.cloud_ui.account.main {
            if back {
                d.update(cx, |d, cx| d.refocus(cx));
            }
            out.push(d.clone().into_any_element());
        }
        if let Some((d, _)) = &self.cloud_ui.account.yours {
            if back {
                d.update(cx, |d, cx| d.refocus(cx));
            }
            out.push(d.clone().into_any_element());
        }
        if let Some((d, _)) = &self.cloud_ui.account.small {
            if back {
                d.update(cx, |d, cx| d.refocus(cx));
            }
            out.push(d.clone().into_any_element());
        }
        out
    }

    /// The code for a new computer: over everything, the lock included (it says nothing of the notebook).
    pub(crate) fn cloud_help_overlay(&self) -> Option<AnyElement> {
        self.cloud_ui.account.help.as_ref().map(|(d, _)| d.clone().into_any_element())
    }

    /// `FOLIO_START_CLOUD` (debug builds).
    #[cfg(debug_assertions)]
    pub(crate) fn cloud_start_dialog(&mut self, cx: &mut Context<Self>) {
        let Ok(what) = std::env::var("FOLIO_START_CLOUD") else { return };
        cx.spawn(async move |this, cx| {
            let mut todo: std::collections::VecDeque<String> = what.split(',').map(str::to_string).collect();
            for _ in 0..3000 {
                let Some(next) = todo.front().cloned() else { break };
                cx.background_executor().timer(Duration::from_millis(200)).await;
                let opened = this.update(cx, |this, cx| {
                    if this.is_locked() || this.sec.onboarding.is_some() || this.db.is_none() || this.cloud_ui.account.main.is_some() || this.cloud_ui.account.small.is_some() {
                        return false;
                    }
                    let signed = this.cloud.read(cx).account().is_some();
                    match next.as_str() {
                        "create" => this.open_cloud_account(AccountFlow::Create, cx),
                        "signin" => this.open_cloud_account(AccountFlow::SignIn, cx),
                        "password" if signed => this.cloud_change_password(cx),
                        "key" if signed => this.cloud_new_recovery_key(cx),
                        "email" if signed => this.open_cloud_yours(Yours::Email, cx),
                        "delete" if signed => this.open_cloud_yours(Yours::Delete, cx),
                        "export" if signed => this.open_cloud_export(cx),
                        "passkey" if signed => this.cloud_add_passkey(cx),
                        "confirm" if signed => this.cloud_confirm_password(Box::new(|_, _| ()), cx),
                        _ => return false,
                    }
                    true
                });
                match opened {
                    Ok(true) => drop(todo.pop_front()),
                    Ok(false) => {}
                    Err(_) => break,
                }
            }
        })
        .detach();
    }
}
