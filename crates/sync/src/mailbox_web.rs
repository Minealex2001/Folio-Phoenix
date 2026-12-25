//! A browser has no mailboxes: with the tab closed there is nobody to fill them. The calls of `mailbox.rs`, with nothing
//! behind.

use std::path::Path;
use std::sync::{Arc, Mutex};

use anyhow::{Result, bail};
use folio_cloud_proto::Uuid;
use folio_store::Store;

use crate::account::Account;
use crate::engine::Engine;

pub fn exists(_: &Path) -> bool {
    false
}

pub fn discard(_: &Path) -> Result<()> {
    Ok(())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BoxState {
    pub to_send: usize,
    pub kept: usize,
}

impl Account {
    pub async fn box_up(&self, _: &Engine, _: Arc<Mutex<Store>>, _: &Path) -> Result<()> {
        bail!("there are no mailboxes in a browser")
    }

    pub async fn box_round(&self, _: &Engine, _: Uuid, _: &Path) -> Result<Option<BoxState>> {
        Ok(None)
    }
}
