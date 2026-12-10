//! Developer tool: `model list <dir>` / `model download <id> <dir>` / `model delete <id> <dir>`, with the
//! same code the app uses (resume, free-space check, SHA-256).

use std::time::Duration;

use folio_meeting::models::{self, CATALOG, DlState, Download, OnDisk};

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let dir = std::path::PathBuf::from(a.last().cloned().unwrap_or_else(|| ".".into()));
    match a.first().map(String::as_str) {
        Some("list") => {
            for m in &CATALOG {
                let st = match models::on_disk(&dir, m) {
                    OnDisk::Ready => "ready".to_string(),
                    OnDisk::Partial(b) => format!("partial {} MB", b / 1_000_000),
                    OnDisk::Missing => "missing".into(),
                };
                println!("{:22} {:5} MB  {st}", m.id, m.size_mb());
            }
        }
        Some("download") => {
            let m = models::by_id(&a[1]).expect("unknown model id");
            let base = std::env::var("FOLIO_MODELS_BASE_URL").unwrap_or_else(|_| models::BASE_URL.into());
            let d = Download::start(&dir, m, &base);
            loop {
                std::thread::sleep(Duration::from_millis(1000));
                let (done, total) = d.progress();
                let st = d.state();
                println!("{:?} {} / {} MB", st, done / 1_000_000, total / 1_000_000);
                if !matches!(st, DlState::Running | DlState::Verifying) {
                    std::process::exit(if st == DlState::Done { 0 } else { 1 });
                }
            }
        }
        Some("delete") => models::delete(&dir, models::by_id(&a[1]).expect("unknown model id")).unwrap(),
        _ => eprintln!("model list <dir> | model download <id> <dir> | model delete <id> <dir>"),
    }
}
