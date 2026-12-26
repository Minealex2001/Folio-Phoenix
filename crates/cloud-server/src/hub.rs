//! Who is subscribed to which notebook, for forwarding batches and roster changes, and which
//! connections each account and each device has, for its own notices. A connection
//! whose queue is full is told to close (it reconnects and catches up from its cursor): one slow
//! device never holds the others back.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use folio_cloud_proto::Uuid;
use folio_cloud_proto::wire::ServerMsg;
use tokio::sync::{Notify, mpsc};

/// A device reads who is in its notebooks before it subscribes to them. What changed this recently may have
/// changed between the two: whoever subscribes is told.
const RECENT: Duration = Duration::from_secs(600);

/// Queue length per connection.
pub const QUEUE: usize = 4096;

#[derive(Clone, Debug)]
pub enum Fwd {
    Batch { notebook: Uuid, seq: u64, bytes: Arc<Vec<u8>> },
    /// Where a device is, never kept; empty: it is gone.
    Presence { notebook: Uuid, from: Uuid, sealed: Arc<Vec<u8>> },
    MemberChanged { notebook: Uuid },
    KeysChanged { notebook: Uuid, epoch: u32 },
    /// The notebook is no longer on the server.
    Deleted { notebook: Uuid },
    /// This connection's account is no longer in the notebook.
    Out { notebook: Uuid },
    /// This device was taken out of the account: say so and close.
    DeviceRevoked,
    /// The device's account was suspended: say so and close.
    Suspended,
    /// For every connection of an account, whatever it is subscribed to.
    Account(Arc<ServerMsg>),
}

#[derive(Clone)]
pub struct ConnTx {
    pub tx: mpsc::Sender<Fwd>,
    pub overflow: Arc<Notify>,
}

#[derive(Default)]
pub struct Hub {
    subs: Mutex<HashMap<Uuid, HashMap<u64, ConnTx>>>,
    accounts: Mutex<HashMap<Uuid, HashMap<u64, ConnTx>>>,
    devices: Mutex<HashMap<Uuid, HashMap<u64, ConnTx>>>,
    /// When the members or the keys of a notebook last changed ([`RECENT`]).
    changed: Mutex<HashMap<Uuid, Instant>>,
    next: AtomicU64,
}

impl Hub {
    pub fn conn_id(&self) -> u64 {
        self.next.fetch_add(1, Ordering::Relaxed) + 1
    }

    pub fn subscribe(&self, notebook: Uuid, conn: u64, tx: ConnTx) {
        self.subs.lock().unwrap_or_else(|e| e.into_inner()).entry(notebook).or_default().insert(conn, tx.clone());
        // (after listening, and `forward` notes it before sending: one of the two gets there)
        let recent = self.changed.lock().unwrap_or_else(|e| e.into_inner()).get(&notebook).is_some_and(|t| t.elapsed() < RECENT);
        if recent && tx.tx.try_send(Fwd::MemberChanged { notebook }).is_err() {
            tx.overflow.notify_one();
        }
    }

    pub fn leave(&self, conn: u64, notebooks: impl IntoIterator<Item = Uuid>) {
        for nb in notebooks {
            leave(&self.subs, nb, conn);
        }
    }

    /// The connection gets its account's notices ([`Hub::notify`]) until [`Hub::leave_account`].
    pub fn join_account(&self, account: Uuid, conn: u64, tx: ConnTx) {
        self.accounts.lock().unwrap_or_else(|e| e.into_inner()).entry(account).or_default().insert(conn, tx);
    }

    pub fn leave_account(&self, account: Uuid, conn: u64) {
        leave(&self.accounts, account, conn);
    }

    pub fn join_device(&self, device: Uuid, conn: u64, tx: ConnTx) {
        self.devices.lock().unwrap_or_else(|e| e.into_inner()).entry(device).or_default().insert(conn, tx);
    }

    pub fn leave_device(&self, device: Uuid, conn: u64) {
        leave(&self.devices, device, conn);
    }

    /// End the device's connections.
    pub fn revoke_device(&self, device: Uuid) {
        send(&self.devices, device, 0, Fwd::DeviceRevoked);
    }

    /// End the connections of a device whose account was suspended.
    pub fn suspend_device(&self, device: Uuid) {
        send(&self.devices, device, 0, Fwd::Suspended);
    }

    pub fn connected(&self, device: Uuid) -> bool {
        self.devices.lock().unwrap_or_else(|e| e.into_inner()).contains_key(&device)
    }

    /// How many devices are connected.
    pub fn devices(&self) -> usize {
        self.devices.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    /// Send `fwd` to every connection of `notebook` except `except` (0: none).
    pub fn forward(&self, notebook: Uuid, except: u64, fwd: Fwd) {
        if matches!(fwd, Fwd::MemberChanged { .. } | Fwd::KeysChanged { .. }) {
            let mut c = self.changed.lock().unwrap_or_else(|e| e.into_inner());
            c.retain(|_, t| t.elapsed() < RECENT);
            c.insert(notebook, Instant::now());
        }
        send(&self.subs, notebook, except, fwd);
    }

    /// Nothing more of `notebook` goes to `account`.
    pub fn drop_account(&self, notebook: Uuid, account: Uuid) {
        send(&self.accounts, account, 0, Fwd::Out { notebook });
    }

    /// `account` is in `notebook` (again): a connection that was out of it hears nothing sent to the notebook.
    pub fn let_in(&self, notebook: Uuid, account: Uuid) {
        send(&self.accounts, account, 0, Fwd::MemberChanged { notebook });
    }

    pub fn notify(&self, account: Uuid, msg: ServerMsg) {
        send(&self.accounts, account, 0, Fwd::Account(Arc::new(msg)));
    }
}

type Conns = Mutex<HashMap<Uuid, HashMap<u64, ConnTx>>>;

fn leave(m: &Conns, key: Uuid, conn: u64) {
    let mut m = m.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(s) = m.get_mut(&key) {
        s.remove(&conn);
        if s.is_empty() {
            m.remove(&key);
        }
    }
}

fn send(m: &Conns, key: Uuid, except: u64, fwd: Fwd) {
    let targets: Vec<(u64, ConnTx)> = {
        let m = m.lock().unwrap_or_else(|e| e.into_inner());
        match m.get(&key) {
            Some(s) => s.iter().filter(|(id, _)| **id != except).map(|(id, t)| (*id, t.clone())).collect(),
            None => return,
        }
    };
    let passing = matches!(fwd, Fwd::Presence { .. });
    for (id, t) in targets {
        // With much to send already, where somebody is can be missed.
        if passing && t.tx.capacity() < QUEUE / 2 {
            continue;
        }
        if let Err(mpsc::error::TrySendError::Full(_)) = t.tx.try_send(fwd.clone()) {
            folio_log::warn("cloud: connection queue full; closing it", &[("conn", (id as i64).into())]);
            t.overflow.notify_one();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_subscribes_just_after_a_change_hears_of_it() {
        let hub = Hub::default();
        let (nb, other) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let conn = || {
            let (tx, rx) = mpsc::channel(4);
            (ConnTx { tx, overflow: Arc::new(Notify::new()) }, rx)
        };
        hub.forward(nb, 0, Fwd::MemberChanged { notebook: nb });
        let (tx, mut rx) = conn();
        hub.subscribe(other, 1, tx.clone());
        assert!(rx.try_recv().is_err());
        hub.subscribe(nb, 1, tx);
        assert!(matches!(rx.try_recv(), Ok(Fwd::MemberChanged { notebook }) if notebook == nb));
    }
}
