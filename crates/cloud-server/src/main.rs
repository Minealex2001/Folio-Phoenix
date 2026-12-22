//! `folio-cloud`: the Folio Cloud server. See `--help` and docs/FOLIO_CLOUD_DESARROLLO.md.

use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use folio_cloud::Config;

const HELP: &str = "\
folio-cloud: the Folio Cloud server (phase C3c, development).

Usage: folio-cloud --data-dir <folder> [options]

  --data-dir <folder>        where the database and the sealed blobs live (required)
  --listen <addr:port>       address to listen on (default 127.0.0.1:8787; port 0 = any free port)
  --dev                      development mode: sign-in codes are not mailed but readable at
                             GET /dev/last-code?email=. Never use --dev on a public server.
  --setup-key <file>         the server's own secrets (OPAQUE setup, code key); made on the first start
                             (default <data-dir>/server-setup.key; keep it out of public backups)
  --smtp-host <host>         SMTP relay for the codes (STARTTLS); required without --dev
  --smtp-port <n>            (default 587)
  --smtp-user <name>         SMTP user; its password is read from --smtp-password-file
  --smtp-password-file <f>   file holding the SMTP password
  --mail-from <address>      sender of the codes
  --code-ttl-secs <n>        how long a sign-in code lasts (default 600)
  --codes-per-email <n>      codes sent per address per hour (default 5)
  --codes-per-ip <n>         codes sent per client address per hour (default 30)
  --public-url <url>         the address people reach the server at, e.g. https://api.example.org: needed for
                             passkeys (default with --dev: http://localhost:<port>)
  --rp-id <domain>           the passkeys' relying party id (default: the host of --public-url; it may be a
                             parent domain). Never change it: every passkey is tied to it
  --passkeys-per-ip <n>      passkey ceremonies started per client address per hour (default 120)
  --passkey-ttl-secs <n>     how long a passkey ceremony or page waits (default 300)
  --link-ttl-secs <n>        how long a new device waits for a signed-in one to help it (default 300)
  --max-batch-bytes <n>      largest sealed batch (default 4194304)
  --max-snapshot-bytes <n>   largest sealed snapshot (default 536870912)
  --max-blob-bytes <n>       largest sealed attachment (default 67108864)
  --rate <n>                 batches per second per account (default 50)
  --burst <n>                batches allowed above the rate in a burst (default 200)
  --quota-bytes <n>          storage per account without a limit of its own (default 1073741824, 1 GiB)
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
    let mut smtp = folio_cloud::mail::SmtpConfig { port: 587, ..Default::default() };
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
            "--setup-key" => cfg.setup_key = Some(PathBuf::from(val(a)?)),
            "--smtp-host" => smtp.host = val(a)?,
            "--smtp-port" => smtp.port = num(val(a)?, a)? as u16,
            "--smtp-user" => smtp.user = Some(val(a)?),
            "--smtp-password-file" => smtp.password_file = Some(PathBuf::from(val(a)?)),
            "--mail-from" => smtp.from = val(a)?,
            "--code-ttl-secs" => cfg.code_ttl = Duration::from_secs(num(val(a)?, a)?.max(1)),
            "--codes-per-email" => cfg.codes_per_email_hour = num(val(a)?, a)? as u32,
            "--codes-per-ip" => cfg.codes_per_ip_hour = num(val(a)?, a)? as u32,
            "--public-url" => cfg.public_url = Some(val(a)?),
            "--rp-id" => cfg.rp_id = Some(val(a)?),
            "--passkeys-per-ip" => cfg.passkeys_per_ip_hour = num(val(a)?, a)? as u32,
            "--passkey-ttl-secs" => cfg.passkey_ttl = Duration::from_secs(num(val(a)?, a)?.max(1)),
            "--link-ttl-secs" => cfg.link_ttl = Duration::from_secs(num(val(a)?, a)?.max(1)),
            other => bail!("unknown option {other} (see --help)"),
        }
    }
    cfg.data_dir = data_dir.context("--data-dir is required (see --help)")?;
    if !smtp.host.is_empty() {
        if smtp.from.is_empty() {
            bail!("--smtp-host needs --mail-from");
        }
        cfg.smtp = Some(smtp);
    }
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
