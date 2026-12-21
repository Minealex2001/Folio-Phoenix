//! Who is subscribed to which notebook, for forwarding batches and roster changes. A connection
//! whose queue is full is told to close (it reconnects and catches up from its cursor): one slow
//! device never holds the others back.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use folio_cloud_proto::Uuid;
use tokio::sync::{Notify, mpsc};

/// Queue length per connection.
pub const QUEUE: usize = 4096;

#[derive(Clone, Debug)]
pub enum Fwd {
    Batch { notebook: Uuid, seq: u64, bytes: Arc<Vec<u8>> },
    MemberChanged { notebook: Uuid },
    KeysChanged { notebook: Uuid, epoch: u32 },
}

#[derive(Clone)]
pub struct ConnTx {
    pub tx: mpsc::Sender<Fwd>,
    pub overflow: Arc<Notify>,
}

#[derive(Default)]
pub struct Hub {
    subs: Mutex<HashMap<Uuid, HashMap<u64, ConnTx>>>,
    next: AtomicU64,
}

impl Hub {
    pub fn conn_id(&self) -> u64 {
        self.next.fetch_add(1, Ordering::Relaxed) + 1
    }

    pub fn subscribe(&self, notebook: Uuid, conn: u64, tx: ConnTx) {
        self.subs.lock().unwrap_or_else(|e| e.into_inner()).entry(notebook).or_default().insert(conn, tx);
    }

    pub fn leave(&self, conn: u64, notebooks: impl IntoIterator<Item = Uuid>) {
        let mut m = self.subs.lock().unwrap_or_else(|e| e.into_inner());
        for nb in notebooks {
            if let Some(s) = m.get_mut(&nb) {
                s.remove(&conn);
                if s.is_empty() {
                    m.remove(&nb);
                }
            }
        }
    }

    /// Send `fwd` to every connection of `notebook` except `except` (0: none).
    pub fn forward(&self, notebook: Uuid, except: u64, fwd: Fwd) {
        let targets: Vec<(u64, ConnTx)> = {
            let m = self.subs.lock().unwrap_or_else(|e| e.into_inner());
            match m.get(&notebook) {
                Some(s) => s.iter().filter(|(id, _)| **id != except).map(|(id, t)| (*id, t.clone())).collect(),
                None => return,
            }
        };
        for (id, t) in targets {
            if let Err(mpsc::error::TrySendError::Full(_)) = t.tx.try_send(fwd.clone()) {
                folio_log::warn("cloud: connection queue full; closing it", &[("conn", (id as i64).into())]);
                t.overflow.notify_one();
            }
        }
    }
}
