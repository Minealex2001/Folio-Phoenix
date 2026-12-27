//! Nonsense against the running server, on every route and on the socket: it answers with a refusal, never with
//! an error of its own, and goes on serving. `FOLIO_FUZZ_CASES` changes how many requests are sent.

mod common;

use std::io::ErrorKind;
use std::time::Duration;

use common::*;
use folio_cloud_proto::wire::{self, ClientMsg, ServerMsg, Sub};
use folio_cloud_proto::{Kind, Uuid, seal};
use folio_sync::{Device, FileKeyStore, Transport as _, WsTransport};
use futures_util::{SinkExt as _, StreamExt as _};
use tokio_tungstenite::tungstenite::Message;

/// xorshift64*: the same requests every time.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545F4914F6CDD1D)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    fn bytes(&mut self, max: usize) -> Vec<u8> {
        (0..self.below(max)).map(|_| self.next() as u8).collect()
    }

    fn damage(&mut self, b: &mut Vec<u8>) {
        for _ in 0..1 + self.below(4) {
            if b.is_empty() {
                return;
            }
            let i = self.below(b.len());
            match self.below(4) {
                0 => b[i] ^= 1 << self.below(8),
                1 => b[i] = 0xff,
                2 => b.truncate(i),
                _ => b.insert(i, self.next() as u8),
            }
        }
    }
}

fn cases() -> usize {
    std::env::var("FOLIO_FUZZ_CASES").ok().and_then(|v| v.parse().ok()).unwrap_or(1000)
}

/// Every route of the server, from its source: a new one is tried without anybody adding it here.
fn routes() -> Vec<(String, String)> {
    let src = include_str!("../src/http.rs");
    let mut v = Vec::new();
    for l in src.lines().filter(|l| l.trim_start().starts_with(".route(\"") || l.trim_start().starts_with("r = r.route(\"")) {
        let (path, how) = l.split_once("route(\"").unwrap().1.split_once('"').unwrap();
        for m in ["get", "post", "put", "delete"] {
            if how.contains(&format!("{m}(")) {
                v.push((m.to_uppercase(), path.to_string()));
            }
        }
    }
    assert!(v.len() > 50, "{v:?}");
    v
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn nonsense_on_every_route_is_refused() {
    let srv = Server::start(&["--metrics-listen", "127.0.0.1:0"]);
    let mut a = Client::signup(&srv, "ana@example.test", "a").await;
    a.create_local();
    let nb = a.publish().await;
    let device = Device::load_or_create(Box::new(FileKeyStore::in_data_dir(&srv.dir.path().join("fuzz")))).unwrap();
    let session = bare_session(&srv, "ana@example.test", &device).await;
    prove(&srv, &session);
    let base = srv.base.clone();
    let tried = tokio::task::spawn_blocking(move || {
        let mut rng = Rng(0x9E3779B97F4A7C15);
        let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).timeout_global(Some(Duration::from_secs(20))).build().into();
        let samples = [
            wire::encode(&folio_cloud_proto::api::EmailStart { email: "bea@example.test".into() }),
            wire::encode(&folio_cloud_proto::api::EmailVerify { email: "bea@example.test".into(), code: "000000".into(), device: nb, label: "x".into(), device_key: [7; 32] }),
        ];
        // What closes this session or takes a while on purpose stays out: the rest could not be tried.
        let routes: Vec<_> = routes().into_iter().filter(|(_, p)| !matches!(p.as_str(), "/auth/logout" | "/account/delete" | "/ws")).collect();
        for i in 0..cases() {
            let (method, path) = &routes[i % routes.len()];
            let mut path = path.clone();
            while let Some(from) = path.find('{') {
                let to = path.find('}').unwrap();
                let v = match rng.below(5) {
                    0 | 1 => nb.to_string(),
                    2 => Uuid::from_u128(rng.next() as u128).to_string(),
                    3 => "*".into(),
                    _ => format!("%{:02x}..%2f", 128 + rng.below(100)),
                };
                path.replace_range(from..=to, &v);
            }
            if method == "GET" && rng.below(2) == 0 {
                path += ["?after=-1", "?after=18446744073709551615&limit=18446744073709551615", "?email=%00", "?%ff=&email=a@b&email=c"][rng.below(4)];
            }
            // Deleting the notebook for real would leave less to try.
            if method == "DELETE" && path.contains(&nb.to_string()) {
                continue;
            }
            let mut body = match rng.below(3) {
                0 => rng.bytes(300),
                1 => samples[rng.below(2)].clone(),
                _ => [vec![wire::PROTO_MAJOR], rng.bytes(300)].concat(),
            };
            rng.damage(&mut body);
            let mut req = ureq::http::Request::builder().method(method.as_str()).uri(format!("{base}{path}")).header("Content-Type", "application/cbor");
            if rng.below(8) > 0 {
                req = req.header("Authorization", format!("Bearer {session}"));
            }
            let req = req.body(if method == "GET" || method == "DELETE" { Vec::new() } else { body }).unwrap();
            // What is refused before its body has come closes the connection, and Windows may cut it before the answer is
            // read: asked again, it has to answer.
            let mut left = 5;
            let r = loop {
                match agent.run(req.clone()) {
                    Ok(r) => break r,
                    Err(ureq::Error::Io(e)) if left > 0 && matches!(e.kind(), ErrorKind::ConnectionAborted | ErrorKind::ConnectionReset | ErrorKind::BrokenPipe) => left -= 1,
                    Err(e) => panic!("{method} {path}: {e}"),
                }
            };
            assert!(r.status().as_u16() < 500, "{method} {path}: {}", r.status());
        }
    });
    tried.await.unwrap();
    assert!(srv.db().server_errors().unwrap().iter().all(|e| e.kind != "internal"), "an error of the server's own");
    a.acct.info().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn nonsense_on_the_socket_stores_nothing() {
    let srv = Server::start(&["--rate", "100000", "--burst", "100000"]);
    let mut a = Client::signup(&srv, "ana@example.test", "a").await;
    a.create_local();
    let nb = a.publish().await;
    let keys = notebook_keys(&a, nb, 1).await;
    let device = Device::load_or_create(Box::new(FileKeyStore::in_data_dir(&srv.dir.path().join("fuzz")))).unwrap();
    let session = bare_session(&srv, "ana@example.test", &device).await;
    prove(&srv, &session);
    let head = || srv.db().notebook(nb).unwrap().unwrap().head;
    let before = head();
    let mut rng = Rng(0xD1B54A32D192ED03);
    let url = format!("{}/ws", srv.base.replacen("http", "ws", 1));
    let hello = ClientMsg::Hello { minor: wire::PROTO_MINOR, device: device.id(), session: session.clone(), subs: vec![Sub { notebook: nb, cursor: 0 }] };
    for i in 0..cases() / 10 {
        let (mut ws, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
        let mut first = wire::encode(&hello);
        if i % 4 == 0 {
            rng.damage(&mut first);
        }
        let _ = ws.send(Message::Binary(first.into())).await;
        for _ in 0..8 {
            // Sealed by a device of the account, then altered: its signature no longer stands.
            let mut batch = seal::seal(Kind::Batch, &keys, device.signer(), device.next_counter().unwrap(), &[], &rng.bytes(200)).unwrap();
            let end = batch.len() - 1 - rng.below(60);
            batch[end] ^= 1 << rng.below(8);
            let f = match rng.below(4) {
                0 => rng.bytes(200),
                1 => {
                    let mut f = wire::encode(&ClientMsg::Subscribe { subs: vec![Sub { notebook: nb, cursor: rng.next() }; 3] });
                    rng.damage(&mut f);
                    f
                }
                _ => wire::encode(&ClientMsg::Push { notebook: if rng.below(5) == 0 { Uuid::nil() } else { nb }, batch }),
            };
            if ws.send(Message::Binary(f.into())).await.is_err() {
                break;
            }
        }
        let _ = ws.send(Message::Text("hola".into())).await;
        // Everything it says is a message.
        while let Ok(Some(Ok(m))) = tokio::time::timeout(Duration::from_millis(30), ws.next()).await {
            if let Message::Binary(b) = m {
                let m = wire::decode::<ServerMsg>(&b).unwrap();
                assert!(!matches!(m, ServerMsg::Ack { .. }), "an altered batch was stored");
            }
        }
    }
    assert_eq!(head(), before);
    assert!(srv.db().server_errors().unwrap().iter().all(|e| e.kind != "internal"), "an error of the server's own");
    // Those that left are gone, and a real device still gets in.
    wait_until(Duration::from_secs(10), "the connections to end", || srv.status()["connections"] == 0).await;
    let mut ch = WsTransport::new(&srv.base, &session).connect().await.unwrap();
    ch.tx.send(hello).await.unwrap();
    assert!(matches!(ch.rx.recv().await, Some(ServerMsg::Welcome { .. })));
}
