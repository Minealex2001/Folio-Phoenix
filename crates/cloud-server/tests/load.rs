//! Load test of `folio-cloud` (ignored by default; see docs/FOLIO_CLOUD_DESARROLLO.md):
//!
//! ```text
//! pwsh -NoProfile -File ./x.ps1 test -p folio-cloud --release --test load -- --ignored --nocapture
//! ```
//!
//! About 1,000 WebSocket clients (`FOLIO_LOAD_CLIENTS`), 20 devices per notebook
//! (`FOLIO_LOAD_PER_NOTEBOOK`), each pushing a ~1 KiB sealed batch about once per second
//! (`FOLIO_LOAD_EVERY_MS`) for `FOLIO_LOAD_SECS` seconds. Reports the server's peak RSS, the
//! forward latency (push sent → the batch reaches another device of the notebook) at p50/p99, and
//! the batches stored and forwarded per second. On Linux and macOS raise the open files limit first
//! (`ulimit -n 8192`).

mod common;

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::{Client, Server, account_notebook_keys, bare_session, prove};
use folio_cloud_proto::wire::{self, ClientMsg, ServerMsg, Sub};
use folio_cloud_proto::{Kind, Uuid, seal};
use folio_sync::{Device, FileKeyStore, Transport as _, WsTransport};

fn env_num(k: &str, d: u64) -> u64 {
    std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d)
}

struct Shared {
    sent: Mutex<HashMap<(Uuid, u64), Instant>>,
    latencies_us: Mutex<Vec<u64>>,
    acks: AtomicU64,
    forwards: AtomicU64,
    rejected: AtomicU64,
    reconnects: AtomicU64,
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "load test: run by hand, see the file comment"]
async fn about_a_thousand_clients() {
    let clients = env_num("FOLIO_LOAD_CLIENTS", 1000) as usize;
    let per_nb = env_num("FOLIO_LOAD_PER_NOTEBOOK", 20).max(2) as usize;
    let every = Duration::from_millis(env_num("FOLIO_LOAD_EVERY_MS", 1000));
    let secs = env_num("FOLIO_LOAD_SECS", 20);
    let srv = Server::start(&["--rate", "100000", "--burst", "100000", "--snapshot-every", "1000000"]);
    let tmp = tempfile::tempdir().unwrap();
    let notebooks = clients.div_ceil(per_nb);
    println!("load: {clients} clients, {notebooks} notebooks, a batch every {every:?} per client, {secs} s");

    // One account and one published notebook per group; the group's devices get a session with a
    // code only, marked as proven (the server checks sessions, not device lists: the clients check those).
    let t0 = Instant::now();
    let mut setups = Vec::new();
    for n in 0..notebooks {
        let email = format!("load{n}@example.test");
        let mut owner = Client::signup(&srv, &email, "load").await;
        owner.create_local();
        let nb = owner.publish().await;
        let keys = account_notebook_keys(&owner.acct, nb, 1).await;
        for i in 0..per_nb.min(clients - n * per_nb) {
            let dir = tmp.path().join(format!("{n}-{i}"));
            let device = Arc::new(Device::load_or_create(Box::new(FileKeyStore::in_data_dir(&dir))).unwrap());
            let session = bare_session(&srv, &email, &device).await;
            prove(&srv, &session);
            setups.push((nb, keys.clone(), device, session));
        }
    }
    println!("load: setup {:?}", t0.elapsed());

    let shared = Arc::new(Shared { sent: Mutex::new(HashMap::new()), latencies_us: Mutex::new(Vec::new()), acks: AtomicU64::new(0), forwards: AtomicU64::new(0), rejected: AtomicU64::new(0), reconnects: AtomicU64::new(0) });
    let start_at = Instant::now() + Duration::from_secs(3) + Duration::from_millis(clients as u64 * 2);
    let end_at = start_at + Duration::from_secs(secs);
    let mut tasks = Vec::new();
    for (idx, (nb, keys, device, session)) in setups.into_iter().enumerate() {
        let base = srv.base.clone();
        let sh = shared.clone();
        tasks.push(tokio::spawn(async move {
            let t = WsTransport::new(&base, &session);
            // 1,000 connections at once can overflow the listen backlog: retry like the engine does.
            let mut tries = 0;
            let ch = loop {
                match t.connect().await {
                    Ok(ch) => break ch,
                    Err(e) if tries < 10 => {
                        tries += 1;
                        sh.reconnects.fetch_add(1, Ordering::Relaxed);
                        let _ = e;
                        tokio::time::sleep(Duration::from_millis(50 * tries)).await;
                    }
                    Err(e) => panic!("connect: {e}"),
                }
            };
            let (tx, mut rx) = (ch.tx, ch.rx);
            tx.send(ClientMsg::Hello { minor: wire::PROTO_MINOR, device: device.id(), session, subs: vec![Sub { notebook: nb, cursor: 0 }] }).await.unwrap();
            let keys = Arc::new(keys);
            // Spread the first pushes over one period.
            let offset = every.mul_f64((idx % 97) as f64 / 97.0);
            let mut next = tokio::time::Instant::from_std(start_at + offset);
            let mut payload = vec![0u8; 1000];
            loop {
                tokio::select! {
                    m = rx.recv() => match m {
                        Some(ServerMsg::Batch { batch, .. }) => {
                            if let Ok(p) = seal::parse(&batch) {
                                let sent = sh.sent.lock().unwrap().get(&(p.header.device, p.header.counter)).copied();
                                if let Some(s) = sent {
                                    sh.latencies_us.lock().unwrap().push(s.elapsed().as_micros() as u64);
                                    sh.forwards.fetch_add(1, Ordering::Relaxed);
                                }
                            }
                        }
                        Some(ServerMsg::Ack { .. }) => { sh.acks.fetch_add(1, Ordering::Relaxed); }
                        Some(ServerMsg::Rejected { .. }) => { sh.rejected.fetch_add(1, Ordering::Relaxed); }
                        Some(ServerMsg::Ping { nonce }) => { let _ = tx.send(ClientMsg::Pong { nonce }).await; }
                        Some(_) => {}
                        None => break,
                    },
                    _ = tokio::time::sleep_until(next) => {
                        if Instant::now() >= end_at {
                            break;
                        }
                        let counter = device.next_counter().unwrap();
                        getrandom::fill(&mut payload).unwrap();
                        let sealed = seal::seal(Kind::Batch, &keys, device.signer(), counter, &[], &payload).unwrap();
                        sh.sent.lock().unwrap().insert((device.id(), counter), Instant::now());
                        if tx.send(ClientMsg::Push { notebook: nb, batch: sealed }).await.is_err() {
                            break;
                        }
                        next += every;
                    }
                }
            }
            // Drain forwards still in flight for a moment.
            let _ = tokio::time::timeout(Duration::from_secs(2), async { while rx.recv().await.is_some() {} }).await;
        }));
    }

    // Sample the server's RSS while it runs.
    let mut peak_rss = 0u64;
    let mut peak_conns = 0u64;
    while Instant::now() < end_at + Duration::from_secs(1) {
        let s = srv.status();
        peak_rss = peak_rss.max(s["rss_bytes"].as_u64().unwrap_or(0));
        peak_conns = peak_conns.max(s["connections"].as_u64().unwrap_or(0));
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    for t in tasks {
        let _ = t.await;
    }
    let mut lat = shared.latencies_us.lock().unwrap().clone();
    lat.sort_unstable();
    let pct = |p: f64| lat.get(((lat.len() as f64 - 1.0) * p) as usize).copied().unwrap_or(0) as f64 / 1000.0;
    let acks = shared.acks.load(Ordering::Relaxed);
    let fwd = shared.forwards.load(Ordering::Relaxed);
    println!("load: connection retries {}", shared.reconnects.load(Ordering::Relaxed));
    println!("load: peak connections {peak_conns}, server peak RSS {:.1} MiB", peak_rss as f64 / 1048576.0);
    println!("load: {acks} batches stored ({:.0}/s), {fwd} forwards measured ({:.0}/s), {} refused", acks as f64 / secs as f64, fwd as f64 / secs as f64, shared.rejected.load(Ordering::Relaxed));
    println!("load: forward latency p50 {:.2} ms, p99 {:.2} ms, max {:.2} ms", pct(0.5), pct(0.99), pct(1.0));
    if let Ok(max) = std::env::var("FOLIO_LOAD_MAX_MIB") {
        let max: u64 = max.parse().expect("FOLIO_LOAD_MAX_MIB in MiB");
        assert!(peak_rss < max * 1048576, "the server used {:.1} MiB, more than {max}", peak_rss as f64 / 1048576.0);
    }
    assert_eq!(peak_conns as usize, clients, "every client connected");
    assert!(acks > 0 && fwd > 0);
    assert_eq!(shared.rejected.load(Ordering::Relaxed), 0);
}
