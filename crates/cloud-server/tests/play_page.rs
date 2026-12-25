//! Not a test: a software passkey for trying Folio by hand (or by script) without the system's dialog.
//! Folio, started with `FOLIO_TEST_PASSKEY_PAGE=<file>` (debug builds), writes there the address of the
//! server's passkey page instead of opening a browser; this waits for each address and plays the page.
//!
//! `FOLIO_TEST_PASSKEY_PAGE=<file> ./x.ps1 test -p folio-cloud --test play_page -- --ignored --nocapture`,
//! before starting Folio. `FOLIO_TEST_PASSKEY_PRF=no` makes a passkey that cannot open the keys. It ends when
//! `<file>.stop` appears, or after an hour. The passkey lives in memory.

mod soft;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde_json::json;
use soft::{Prf, Soft, go_back, page_call, play_page, split};

#[test]
#[ignore = "by hand: plays the passkey page for a Folio being tried"]
fn play_the_page_for_a_running_folio() {
    let file = PathBuf::from(std::env::var_os("FOLIO_TEST_PASSKEY_PAGE").expect("FOLIO_TEST_PASSKEY_PAGE"));
    let stop = file.with_extension("stop");
    let soft = Soft::new(if std::env::var("FOLIO_TEST_PASSKEY_PRF").is_ok_and(|v| v == "no") { Prf::No } else { Prf::OnUse });
    let end = Instant::now() + Duration::from_secs(3600);
    println!("waiting for pages");
    while Instant::now() < end && !stop.exists() {
        std::thread::sleep(Duration::from_millis(200));
        let Ok(url) = std::fs::read_to_string(&file) else { continue };
        if !url.contains("flow=") {
            continue;
        }
        std::fs::remove_file(&file).unwrap();
        // Long enough to see «Sigue en el navegador».
        std::thread::sleep(Duration::from_secs(3));
        let back = play_page(&soft, &url).unwrap_or_else(|e| {
            println!("the page failed: {e}");
            let (origin, flow) = split(&url);
            page_call(&origin, "cancel", json!({ "flow": flow })).1["redirect"].as_str().unwrap().to_string()
        });
        go_back(&back);
        println!("played");
    }
}
