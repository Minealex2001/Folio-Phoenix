//! `folio-cloud`: the Folio Cloud server. See `--help` and docs/FOLIO_CLOUD_DESARROLLO.md.

use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use folio_cloud::Config;

const HELP: &str = "\
folio-cloud: the Folio Cloud server (phase C2, development).

Usage: folio-cloud --data-dir <folder> [options]

  --data-dir <folder>        where the database and the sealed blobs live (required)
  --listen <addr:port>       address to listen on (default 127.0.0.1:8787; port 0 = any free port)
  --dev                      enable DEV ACCOUNTS: POST /dev/login makes an account from an email with
                             no passkey and no code, and POST /dev/notebooks/{id}/members adds members.
                             Without --dev those routes do not exist. Never use --dev on a public server.
  --max-batch-bytes <n>      largest sealed batch (default 4194304)
  --max-snapshot-bytes <n>   largest sealed snapshot (default 536870912)
  --max-blob-bytes <n>       largest sealed attachment (default 67108864)
  --rate <n>                 batches per second per account (default 50)
  --burst <n>                batches allowed above the rate in a burst (default 200)
  --quota-bytes <n>          storage per account, a stub until plans exist (default 1073741824)
  --snapshot-every <n>       ask for a snapshot after this many batches (default 500)
  --retention-secs <n>       keep batches covered by a snapshot this long (default 2592000, 30 days)
  --compact-every-secs <n>   how often compaction runs (default 600)
  -h, --help                 this text

Once ready it prints `listening on <address>` on standard output. It never opens what devices
upload: batches, snapshots and attachments arrive sealed with keys it does not have.
";

fn parse(args: &[String]) -> Result<Option<Config>> {
    let mut cfg = Config::new(PathBuf::new());
    let mut data_dir: Option<PathBuf> = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut val = |name: &str| -> Result<String> { it.next().cloned().with_context(|| format!("{name} needs a value")) };
        let num = |s: String, name: &str| -> Result<u64> { s.parse::<u64>().with_context(|| format!("{name}: not a number")) };
        match a.as_str() {
            "-h" | "--help" => return Ok(None),
            "--data-dir" => data_dir = Some(PathBuf::from(val("--data-dir")?)),
            "--listen" => cfg.listen = val("--listen")?.parse().context("--listen: not an address")?,
            "--dev" => cfg.dev = true,
            "--max-batch-bytes" => cfg.max_batch_bytes = num(val(a)?, a)?,
            "--max-snapshot-bytes" => cfg.max_snapshot_bytes = num(val(a)?, a)?,
            "--max-blob-bytes" => cfg.max_blob_bytes = num(val(a)?, a)?,
            "--rate" => cfg.batches_per_sec = num(val(a)?, a)? as u32,
            "--burst" => cfg.batch_burst = num(val(a)?, a)? as u32,
            "--quota-bytes" => cfg.quota_bytes = num(val(a)?, a)?,
            "--snapshot-every" => cfg.snapshot_every = num(val(a)?, a)?,
            "--retention-secs" => cfg.retention = Duration::from_secs(num(val(a)?, a)?),
            "--compact-every-secs" => cfg.compact_every = Duration::from_secs(num(val(a)?, a)?.max(1)),
            other => bail!("unknown option {other} (see --help)"),
        }
    }
    cfg.data_dir = data_dir.context("--data-dir is required (see --help)")?;
    Ok(Some(cfg))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cfg = match parse(&args) {
        Ok(Some(c)) => c,
        Ok(None) => {
            print!("{HELP}");
            return;
        }
        Err(e) => {
            eprintln!("folio-cloud: {e:#}");
            std::process::exit(2);
        }
    };
    if let Err(e) = folio_log::init(&cfg.data_dir.join("logs")) {
        eprintln!("folio-cloud: cannot open the log: {e}");
    }
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("tokio runtime");
    if let Err(e) = rt.block_on(folio_cloud::serve(cfg)) {
        folio_log::error("cloud: server stopped with an error", &[("error", folio_log::err(&e))]);
        eprintln!("folio-cloud: {e:#}");
        std::process::exit(1);
    }
}
