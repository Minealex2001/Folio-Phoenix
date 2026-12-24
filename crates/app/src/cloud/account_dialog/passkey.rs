//! Which way a passkey goes: the system's own dialog, or the server's page in the browser.
//!
//! In debug builds `FOLIO_TEST_PASSKEY_PAGE=<file>` always uses the page and writes its address to that file
//! instead of opening a browser (a software passkey plays it: `crates/cloud-server/tests/play_page.rs`), so
//! nothing automated ever opens the system's dialog.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use anyhow::{Result, anyhow};
use folio_cloud_proto::Uuid;
use folio_sync::account::{self, Account, Place, SignIn};
use folio_sync::{Browser, PasskeyProvider};
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};

#[derive(Clone)]
pub enum Way {
    System(Arc<dyn PasskeyProvider>),
    Page,
}

fn test_file() -> Option<std::path::PathBuf> {
    if cfg!(debug_assertions) { std::env::var_os("FOLIO_TEST_PASSKEY_PAGE").map(Into::into) } else { None }
}

/// The server's page, for when the system's dialog fails, gives its answer to a program of the computer.
pub const HAS_PAGE: bool = cfg!(not(target_arch = "wasm32"));

impl Way {
    /// `page`: the browser, even if the system has a dialog (it failed).
    pub fn pick(page: bool) -> Way {
        if page || test_file().is_some() {
            return Way::Page;
        }
        folio_sync::passkey::native().map_or(Way::Page, Way::System)
    }

    pub fn is_page(&self) -> bool {
        matches!(self, Way::Page)
    }
}

/// Addresses to open, asked for from the runtime's threads and opened by the window.
pub type Pages = UnboundedReceiver<String>;

type Job<T> = Pin<Box<dyn Future<Output = Result<T>> + Send>>;

fn opener(tx: UnboundedSender<String>) -> impl Fn(&str) -> Result<()> + Send + Sync {
    move |url: &str| {
        if let Some(f) = test_file() {
            folio_store::fs::write(f, url)?;
        }
        tx.unbounded_send(url.to_string()).map_err(|_| anyhow!("the dialog was closed"))
    }
}

/// Show a page the job asked for.
pub fn open(cx: &gpui::App, url: &str) {
    if test_file().is_none() {
        crate::kinds::open_url(cx, url);
    }
}

/// Sign in with a passkey, no address needed.
pub fn sign_in(way: Way, window: isize, base: String, place: Place, label: String) -> (Job<SignIn>, Pages) {
    let (tx, rx) = unbounded();
    let job: Job<SignIn> = match way {
        Way::System(p) => Box::pin(async move { account::sign_in_with_passkey(&base, &p, window, &place, &label).await }),
        Way::Page => Box::pin(async move {
            let open = opener(tx);
            account::sign_in_in_browser(&base, &Browser { open: &open, lang: folio_i18n::lang().code() }, &place, &label).await
        }),
    };
    (job, rx)
}

/// Add one to the account; whether it opens the keys on another computer.
pub fn add(way: Way, window: isize, a: Arc<Account>, label: String) -> (Job<bool>, Pages) {
    let (tx, rx) = unbounded();
    let job: Job<bool> = match way {
        Way::System(p) => Box::pin(async move { Ok(a.add_passkey(&p, window, &label).await?.1) }),
        Way::Page => Box::pin(async move {
            let open = opener(tx);
            Ok(a.add_passkey_in_browser(&Browser { open: &open, lang: folio_i18n::lang().code() }, &label).await?.1)
        }),
    };
    (job, rx)
}

/// The id of a link, for the log.
pub fn id(link: Uuid) -> crate::diag::Value {
    crate::diag::text(link.to_string())
}
