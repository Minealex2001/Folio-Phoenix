//! The settings an account's devices share, through a real server.

mod common;

use common::*;
use folio_cloud_proto::settings::{Doc, Item, Said};
use folio_sync::{SyncEvent, http_status};

fn doc(v: &str) -> Doc {
    Doc { items: [("app.accent".to_string(), Item { now: Said { v: v.into(), at_ms: 1, device: Default::default(), name: String::new() }, other: None })].into() }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn settings_are_kept_sealed_one_revision_after_another() {
    let srv = Server::start(&[]);
    let a = Client::signup(&srv, "ana@example.test", "a").await;
    let b = Client::signup(&srv, "leo@example.test", "b").await;
    assert_eq!(a.acct.settings().await.unwrap(), Some((0, Doc::default())));
    let engine = a.acct.start_engine(a.acct.engine_config());
    let mut events = engine.events();
    // The devices are told when they connect, and with each change.
    let wait = async |events: &mut tokio::sync::broadcast::Receiver<SyncEvent>| loop {
        if let SyncEvent::SettingsChanged { rev } = events.recv().await.unwrap() {
            return rev;
        }
    };
    let t = std::time::Duration::from_secs(20);
    assert_eq!(tokio::time::timeout(t, wait(&mut events)).await.unwrap(), None);
    assert_eq!(a.acct.put_settings(0, &doc("\"blue\"")).await.unwrap(), Some(1));
    assert_eq!(tokio::time::timeout(t, wait(&mut events)).await.unwrap(), Some(1));
    // Who did not see it does not write over it.
    assert_eq!(a.acct.put_settings(0, &doc("\"red\"")).await.unwrap(), None);
    assert_eq!(a.acct.put_settings(7, &doc("\"red\"")).await.unwrap(), None);
    assert_eq!(a.acct.settings().await.unwrap(), Some((1, doc("\"blue\""))));
    assert_eq!(b.acct.settings().await.unwrap(), Some((0, Doc::default())));
    assert_eq!(a.acct.put_settings(1, &doc("\"violet\"")).await.unwrap(), Some(2));
    assert_eq!(tokio::time::timeout(t, wait(&mut events)).await.unwrap(), Some(2));
    engine.shutdown().await;
    let big = doc(&"x".repeat(400 << 10));
    assert_eq!(http_status(&a.acct.put_settings(2, &big).await.unwrap_err()), None);
}
