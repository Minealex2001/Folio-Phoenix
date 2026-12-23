//! Background, coalescing writer for page blocks.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;
use web_time::Instant;

use anyhow::Result;

use crate::{Block, Vault};

/// A failed background save.
#[derive(Debug)]
pub struct SaveError {
    pub page_id: String,
    pub error: anyhow::Error,
}

impl std::fmt::Display for SaveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "saving page {}: {:#}", self.page_id, self.error)
    }
}

impl std::error::Error for SaveError {}

/// Tuning for [`SaveQueue::with_options`].
#[derive(Clone)]
pub struct SaveQueueOptions {
    /// Quiet time after the last `schedule` of a page before it is written.
    pub debounce: Duration,
    /// A page that keeps being rescheduled is written at the latest this long
    /// after its first pending `schedule`, so continuous typing still saves.
    pub max_delay: Duration,
    /// Called on the writer thread for every failed save, in addition to the
    /// channel returned by [`SaveQueue::errors`].
    pub on_error: Option<Arc<dyn Fn(&SaveError) + Send + Sync>>,
}

impl Default for SaveQueueOptions {
    fn default() -> Self {
        Self {
            debounce: Duration::from_millis(400),
            max_delay: Duration::from_secs(5),
            on_error: None,
        }
    }
}

enum Msg {
    Save(String, Vec<Block>),
    Flush(Sender<Option<String>>),
    Shutdown,
}

/// Debounced background saver of page blocks. `schedule` never blocks on
/// disk; successive schedules of the same page coalesce (last one wins) and
/// are written once, on a dedicated thread. Dropping the queue flushes.
pub struct SaveQueue {
    tx: Sender<Msg>,
    errors: Receiver<SaveError>,
    worker: Option<JoinHandle<()>>,
    writes: Arc<AtomicUsize>,
}

struct Pending {
    blocks: Vec<Block>,
    first: Instant,
    due: Instant,
}

impl SaveQueue {
    /// Queue with default options (400 ms debounce). `vault` must have been
    /// opened with [`Vault::open_writable`].
    pub fn new(vault: Vault) -> Result<Self> {
        Self::with_options(vault, SaveQueueOptions::default())
    }

    pub fn with_options(vault: Vault, opts: SaveQueueOptions) -> Result<Self> {
        if !vault.is_writable() {
            return Err(crate::ReadOnlyVault.into());
        }
        let (tx, rx) = mpsc::channel();
        let (etx, erx) = mpsc::channel();
        let writes = Arc::new(AtomicUsize::new(0));
        let w = writes.clone();
        let worker = std::thread::Builder::new()
            .name("folio-save-queue".into())
            .spawn(move || run(vault, opts, rx, etx, w))?;
        Ok(Self { tx, errors: erx, worker: Some(worker), writes })
    }

    /// Queue `blocks` as the new content of `page_id`, replacing any pending
    /// save of that page.
    pub fn schedule(&self, page_id: &str, blocks: Vec<Block>) {
        let _ = self.tx.send(Msg::Save(page_id.to_string(), blocks));
    }

    /// Block until every save scheduled so far is on disk. Returns the first
    /// error of the writes it performed (those errors are also delivered on
    /// [`SaveQueue::errors`]).
    pub fn flush(&self) -> Result<()> {
        let (ack_tx, ack_rx) = mpsc::channel();
        if self.tx.send(Msg::Flush(ack_tx)).is_err() {
            anyhow::bail!("save queue worker has stopped");
        }
        match ack_rx.recv() {
            Ok(None) => Ok(()),
            Ok(Some(e)) => Err(anyhow::anyhow!(e)),
            Err(_) => anyhow::bail!("save queue worker has stopped"),
        }
    }

    /// Failed saves, in order. Poll with `try_recv` from the UI loop.
    pub fn errors(&self) -> &Receiver<SaveError> {
        &self.errors
    }

    /// Number of page writes attempted so far (after coalescing).
    pub fn write_count(&self) -> usize {
        self.writes.load(Ordering::SeqCst)
    }
}

impl Drop for SaveQueue {
    fn drop(&mut self) {
        let _ = self.tx.send(Msg::Shutdown);
        if let Some(h) = self.worker.take() {
            let _ = h.join();
        }
    }
}

fn run(
    vault: Vault,
    opts: SaveQueueOptions,
    rx: Receiver<Msg>,
    etx: Sender<SaveError>,
    writes: Arc<AtomicUsize>,
) {
    let mut pending: HashMap<String, Pending> = HashMap::new();

    // Writes the given pages; returns the first error message.
    let write = |items: Vec<(String, Vec<Block>)>| -> Option<String> {
        let mut first = None;
        for (id, blocks) in items {
            writes.fetch_add(1, Ordering::SeqCst);
            if let Err(error) = vault.save_blocks(&id, &blocks) {
                let err = SaveError { page_id: id, error };
                first.get_or_insert_with(|| err.to_string());
                if let Some(cb) = &opts.on_error {
                    cb(&err);
                }
                let _ = etx.send(err);
            }
        }
        first
    };
    let drain = |pending: &mut HashMap<String, Pending>| -> Vec<(String, Vec<Block>)> {
        pending.drain().map(|(k, p)| (k, p.blocks)).collect()
    };

    loop {
        let next_due = pending.values().map(|p| p.due).min();
        let msg = match next_due {
            Some(due) => rx.recv_timeout(due.saturating_duration_since(Instant::now())),
            None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match msg {
            Ok(Msg::Save(id, blocks)) => {
                let now = Instant::now();
                let first = pending.get(&id).map_or(now, |p| p.first);
                let due = (now + opts.debounce).min(first + opts.max_delay);
                pending.insert(id, Pending { blocks, first, due });
            }
            Ok(Msg::Flush(ack)) => {
                let items = drain(&mut pending);
                let _ = ack.send(write(items));
            }
            Ok(Msg::Shutdown) | Err(RecvTimeoutError::Disconnected) => {
                let items = drain(&mut pending);
                write(items);
                return;
            }
            Err(RecvTimeoutError::Timeout) => {
                let now = Instant::now();
                let due: Vec<String> =
                    pending.iter().filter(|(_, p)| p.due <= now).map(|(k, _)| k.clone()).collect();
                let items = due
                    .into_iter()
                    .filter_map(|k| pending.remove(&k).map(|p| (k, p.blocks)))
                    .collect();
                write(items);
            }
        }
    }
}
