//! The server's page of passkeys answers to a program of the computer (`page.rs`): from the web it cannot be used.

use anyhow::Result;

use crate::account::{Account, AccountError, Place, SignIn};
use folio_cloud_proto::account::CredId;

pub struct Browser<'a> {
    pub open: &'a (dyn Fn(&str) -> Result<()> + Send + Sync),
    pub lang: &'a str,
}

pub async fn sign_in_in_browser(_: &str, _: &Browser<'_>, _: &Place, _: &str) -> Result<SignIn> {
    Err(AccountError::BrowserFailed.into())
}

impl Account {
    pub async fn add_passkey_in_browser(&self, _: &Browser<'_>, _: &str) -> Result<(CredId, bool)> {
        Err(AccountError::BrowserFailed.into())
    }
}
