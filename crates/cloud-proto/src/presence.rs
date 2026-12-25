//! Where somebody is in a notebook (C7), inside a sealed object of [`crate::Kind::Presence`]: CBOR of
//! `Option<Here>`; `None` is goodbye. The object's counter is the time, and it only grows.

use serde::{Deserialize, Serialize};

/// Most bytes of a sealed one: what the server forwards.
pub const MAX_SEALED: usize = 2048;
pub const MAX_PLAIN: usize = 1024;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Here {
    /// The page it has open; `None`: another screen.
    #[serde(default)]
    pub page: Option<String>,
    /// The block with its cursor.
    #[serde(default)]
    pub block: Option<String>,
    /// Bytes of the block's text: where the selection starts and where the cursor is.
    #[serde(default)]
    pub anchor: u32,
    #[serde(default)]
    pub head: u32,
}
