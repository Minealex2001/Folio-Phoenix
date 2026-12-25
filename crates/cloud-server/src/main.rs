//! `folio-cloud`: the Folio Cloud server. See `--help` and docs/FOLIO_CLOUD_DESARROLLO.md.

use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use folio_cloud::Config;

const HELP: &str = "\
folio-cloud: the Folio Cloud server (phase C3d, development).

Usage: folio-cloud --data-dir <folder> [options]            the server
       folio-cloud home [options]                           a server of one's own: nothing to fill in, the rest is done
                             in the browser (panel on port 23651). By default --data-dir /data --backup-dir /copias
       folio-cloud install [--data-dir <folder>] [--backup-dir <folder>]
                             without Docker: a service of this Linux (systemd) or Windows, that starts with it. Again, with
                             a newer program, to update it. As the administrator
       folio-cloud uninstall                                it is no longer a service; what it keeps stays
       folio-cloud public [options]                         the same, for Folio's own server: with plans and for anyone
       folio-cloud home password [--data-dir <folder>]      a new password for its panel, if it was lost
       folio-cloud admin create <email> --data-dir <folder>
                             a one-use code (15 minutes) to make a passkey in the administration panel. Also
                             for an administrator who lost every passkey
       folio-cloud admin accounts --data-dir <folder>       the accounts, their state and space
       folio-cloud admin stats --data-dir <folder>          accounts, notebooks and bytes stored
       folio-cloud admin account show|suspend|resume|delete|keep <email> --data-dir <folder>
                             delete: in 30 days, until then `keep` undoes it
       folio-cloud admin account limit <email> <MB>|default --data-dir <folder>
       folio-cloud admin web --data-dir <folder>            the websites people sign in to with their account
       folio-cloud admin web add <name> <address to go back to>... --data-dir <folder>
                             its id and secret (shown once); with a name that exists, a new secret
       folio-cloud admin web remove <name> --data-dir <folder>
       folio-cloud backup check [<id>] --backup-dir <folder>          read a backup whole (default: the last)
       folio-cloud health [<addr:port>]                     is the server there answering? (default 127.0.0.1:23650)
       folio-cloud backup restore [<id>] --backup-dir <folder> --data-dir <new folder>
                             into a folder without data; copy the server's own secrets there by hand

  --data-dir <folder>        where the database and the sealed blobs live (required)
  --listen <addr:port>       address to listen on (default 127.0.0.1:23650; port 0 = any free port)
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
  --pages-domain <name>      a name only for the pages people publish, e.g. pages.example.org, that reaches this
                             same server; without it they are at the address above, under /p/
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
  --android-cert <sha256>    another certificate whose Android app may use the passkeys (Folio's may already)
  --quota-bytes <n>          storage per account without a limit of its own (default 1000000000, 1 GB)
  --snapshot-every <n>       ask for a snapshot after this many batches (default 500)
  --retention-secs <n>       keep batches covered by a snapshot this long (default 2592000, 30 days)
  --unused-secs <n>          delete attachments no device has used for this long (default 2592000, 30 days)
  --compact-every-secs <n>   how often compaction runs (default 600)
  --trusted-proxy <list>     the proxy in front (Caddy), whose X-Forwarded-For is believed: addresses or ranges
                             separated by commas, or `private` (this computer and private networks)
  --admin-listen <addr:port> where the administration panel listens (default 127.0.0.1:23651; with --dev, only if
                             given), or `none`. Not to be opened to the internet: use an SSH tunnel
  --admin-url <url>          the address the panel is opened at (default http://localhost:<port>); its passkeys are
                             tied to its host
  --admin-email <address>    who administers it: until they have a passkey, each start writes a code for the first
  --metrics-listen <addr:port>
                             serve GET /metrics (Prometheus) there (default: no). Only for the internal network
  --backup-dir <folder>      where the server's backups go, better on another disk (default: none are made)
  --backup-hour <0-23>       when, every night, in UTC (default 3)
  --acme-directory <url>     (home) where the certificate is asked for, instead of Let's Encrypt
  --web-dir <folder>         Folio in the browser, to serve it at this address (default: none; in the image, /web)
  --cloudflared <file>       (home) Cloudflare's program for its tunnels (default: beside this one, or in the PATH)
  --license-server <url>     (home, only with --dev) who gives the licence of a company, instead of Folio
  --license-key <key>        (home, only with --dev) whose signature is good
  -h, --help                 this text

A value may also go as --option=value.

Once ready it prints `listening on <address>` on standard output. It never opens what devices
upload: batches, snapshots and attachments arrive sealed with keys it does not have.
";

fn parse(args: &[String]) -> Result<Option<Config>> {
    let mut cfg = Config::new(PathBuf::new());
    let mut data_dir: Option<PathBuf> = None;
    let args = match args.split_first() {
        Some((a, rest)) if a == "home" || a == "public" => {
            cfg.home = true;
            cfg.folio = a == "public";
            data_dir = Some("/data".into());
            cfg.backup_dir = Some("/copias".into());
            cfg.web_dir = Some(PathBuf::from("/web")).filter(|d| d.join("index.html").is_file());
            cfg.listen = "0.0.0.0:23650".parse().expect("valid address");
            cfg.admin_listen = Some("0.0.0.0:23651".parse().expect("valid address"));
            rest
        }
        _ => args,
    };
    let mut admin_given = false;
    let mut license = (None, None);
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
            "--unused-secs" => cfg.unused = Duration::from_secs(num(val(a)?, a)?),
            "--compact-every-secs" => cfg.compact_every = Duration::from_secs(num(val(a)?, a)?.max(1)),
            "--setup-key" => cfg.setup_key = Some(PathBuf::from(val(a)?)),
            "--smtp-host" => smtp.host = val(a)?,
            "--smtp-port" => smtp.port = num(val(a)?, a)? as u16,
            "--smtp-user" => smtp.user = Some(val(a)?).filter(|u| !u.is_empty()),
            "--smtp-password-file" => smtp.password_file = Some(PathBuf::from(val(a)?)),
            "--mail-from" => smtp.from = val(a)?,
            "--code-ttl-secs" => cfg.code_ttl = Duration::from_secs(num(val(a)?, a)?.max(1)),
            "--codes-per-email" => cfg.codes_per_email_hour = num(val(a)?, a)? as u32,
            "--codes-per-ip" => cfg.codes_per_ip_hour = num(val(a)?, a)? as u32,
            "--public-url" => cfg.public_url = Some(val(a)?),
            "--pages-domain" => {
                let d = val(a)?.trim().to_ascii_lowercase();
                anyhow::ensure!(d.is_empty() || folio_cloud::home::settings::is_domain(&d), "--pages-domain: only the name, e.g. pages.example.org");
                cfg.pages_domain = Some(d).filter(|d| !d.is_empty());
            }
            "--rp-id" => cfg.rp_id = Some(val(a)?),
            "--android-cert" => cfg.android_certs.push(folio_cloud::android::parse(&val(a)?).context("--android-cert")?),
            "--passkeys-per-ip" => cfg.passkeys_per_ip_hour = num(val(a)?, a)? as u32,
            "--passkey-ttl-secs" => cfg.passkey_ttl = Duration::from_secs(num(val(a)?, a)?.max(1)),
            "--link-ttl-secs" => cfg.link_ttl = Duration::from_secs(num(val(a)?, a)?.max(1)),
            "--admin-listen" => {
                let v = val(a)?;
                cfg.admin_listen = if v == "none" { None } else { Some(v.parse().context("--admin-listen: not an address")?) };
                admin_given = true;
            }
            "--admin-email" => {
                let v = val(a)?;
                cfg.admin_email = if v.is_empty() { None } else { Some(folio_cloud::email(&v).context("--admin-email: not an address")?) };
            }
            "--metrics-listen" => cfg.metrics_listen = Some(val(a)?.parse().context("--metrics-listen: not an address")?),
            "--trusted-proxy" => cfg.trusted_proxies = folio_cloud::proxy::Trusted::parse(&val(a)?).context("--trusted-proxy")?,
            "--admin-url" => cfg.admin_url = Some(val(a)?).filter(|u| !u.is_empty()),
            "--backup-dir" => cfg.backup_dir = Some(PathBuf::from(val(a)?)),
            "--acme-directory" => cfg.acme_directory = Some(val(a)?),
            "--web-dir" => cfg.web_dir = Some(PathBuf::from(val(a)?)),
            "--cloudflared" => cfg.cloudflared = Some(PathBuf::from(val(a)?)),
            // For the tests: another Cloudflare.
            "--cloudflare-api" => cfg.cloudflare.api = val(a)?,
            "--cloudflare-dns" => cfg.cloudflare.dns = val(a)?,
            "--cloudflare-ip" => cfg.cloudflare.ip = val(a)?,
            "--cloudflare-every-secs" => cfg.cloudflare.every = Duration::from_secs(num(val(a)?, a)?.max(1)),
            "--license-server" => license.0 = Some(val(a)?),
            "--license-key" => license.1 = Some(folio_cloud::license::parse_key(&val(a)?).context("--license-key: not a key")?),
            "--backup-hour" => cfg.backup_hour = num(val(a)?, a).ok().filter(|h| *h < 24).context("--backup-hour: from 0 to 23")? as u32,
            other => bail!("unknown option {other} (see --help)"),
        }
    }
    if license.0.is_some() || license.1.is_some() {
        anyhow::ensure!(cfg.dev, "--license-server and --license-key are only for tests, with --dev");
        cfg.license_server = license.0.unwrap_or(cfg.license_server);
        cfg.license_keys = license.1.into_iter().collect();
    }
    if cfg.dev && !admin_given {
        cfg.admin_listen = None;
    }
    cfg.data_dir = data_dir.context("--data-dir is required (see --help)")?;
    if smtp.password_file.is_none() {
        smtp.password = std::env::var("FOLIO_SMTP_PASSWORD").ok().filter(|p| !p.is_empty());
    }
    if !smtp.host.is_empty() {
        if smtp.from.is_empty() {
            bail!("--smtp-host needs --mail-from");
        }
        cfg.smtp = Some(smtp);
    }
    Ok(Some(cfg))
}

/// The commands that are not the server: `None` if `args` are the server's.
fn command(args: &[String]) -> Option<Result<()>> {
    let area = args.first().filter(|a| matches!(a.as_str(), "admin" | "backup" | "install" | "uninstall") || (*a == "home" && args.get(1).is_some_and(|w| w == "password")))?;
    let (mut words, mut data_dir, mut backup_dir) = (Vec::new(), None, None);
    let mut it = args[1..].iter();
    while let Some(a) = it.next() {
        let to = match a.as_str() {
            "-h" | "--help" => {
                print!("{HELP}");
                return Some(Ok(()));
            }
            "--data-dir" => &mut data_dir,
            "--backup-dir" => &mut backup_dir,
            o if o.starts_with('-') => return Some(Err(anyhow::anyhow!("unknown option {o} (see --help)"))),
            _ => {
                words.push(a.as_str());
                continue;
            }
        };
        match it.next() {
            Some(v) => *to = Some(PathBuf::from(v)),
            None => return Some(Err(anyhow::anyhow!("{a} needs a value"))),
        }
    }
    match (area.as_str(), words.is_empty()) {
        ("install", true) => return Some(folio_cloud::install::install(data_dir, backup_dir)),
        ("uninstall", true) => return Some(folio_cloud::install::uninstall()),
        _ => {}
    }
    let data = data_dir.context("--data-dir is required (see --help)");
    let copies = backup_dir.context("--backup-dir is required (see --help)");
    Some(match (area.as_str(), words.as_slice()) {
        ("home", ["password"]) => folio_cloud::home::new_password(&data.unwrap_or_else(|_| folio_cloud::install::data().unwrap_or_else(|| "/data".into()))),
        ("admin", ["create", email]) => data.and_then(|d| folio_cloud::admin::cli::create(&d, email)),
        ("admin", ["accounts"]) => data.and_then(|d| folio_cloud::admin::cli::accounts(&d)),
        ("admin", ["stats"]) => data.and_then(|d| folio_cloud::admin::cli::stats(&d)),
        ("admin", ["web", rest @ ..]) => data.and_then(|d| folio_cloud::admin::cli::web(&d, rest)),
        ("admin", ["account", what, email, arg @ ..]) if arg.len() < 2 => data.and_then(|d| folio_cloud::admin::cli::account(&d, what, email, arg.first().copied())),
        ("backup", ["check", id @ ..]) if id.len() < 2 => copies.and_then(|c| folio_cloud::admin::cli::check(&c, id.first().copied())),
        ("backup", ["restore", id @ ..]) if id.len() < 2 => copies.and_then(|c| folio_cloud::admin::cli::restore(&c, id.first().copied(), &data?)),
        _ => Err(anyhow::anyhow!("unknown command (see --help)")),
    })
}

/// `--option=value` is `--option value`.
fn split(args: impl Iterator<Item = String>) -> Vec<String> {
    args.flat_map(|a| match a.split_once('=') {
        Some((o, v)) if o.starts_with("--") => vec![o.to_string(), v.to_string()],
        _ => vec![a],
    })
    .collect()
}

fn main() {
    let args = split(std::env::args().skip(1));
    #[cfg(windows)]
    {
        if args.is_empty() && folio_cloud::install::windows::double_clicked() {
            return finish(folio_cloud::install::windows::install_asking(), true);
        }
        if args.first().is_some_and(|a| a == "service") {
            return finish(folio_cloud::install::windows::serve(run, args[1..].to_vec()), false);
        }
        if args.len() == 2 && args[0] == "install" && args[1] == "--window" {
            return finish(folio_cloud::install::windows::install_asking(), true);
        }
    }
    let code = run(args);
    if code != 0 {
        std::process::exit(code);
    }
}

/// In a window of its own, that would close with what it says.
#[cfg(windows)]
fn finish(r: Result<()>, stay: bool) {
    let bad = r.is_err();
    if let Err(e) = r {
        eprintln!("folio-cloud: {e:#}");
    }
    if stay && bad {
        println!("\nPress Enter to close.");
        let _ = std::io::stdin().read_line(&mut String::new());
    }
    if bad {
        std::process::exit(1);
    }
}

/// What it was asked to do. Its exit code.
fn run(args: Vec<String>) -> i32 {
    let bad = |e: anyhow::Error, code: i32| {
        eprintln!("folio-cloud: {e:#}");
        code
    };
    if args.first().is_some_and(|a| a == "health") {
        let ask = |at: &str| at.parse().context("not an address").and_then(folio_cloud::health);
        let r = match args.get(1) {
            Some(at) => ask(at),
            // 8787 was the port before 2026-12-23: a compose.yml of then still names it.
            None => ask("127.0.0.1:23650").or_else(|e| ask("127.0.0.1:8787").map_err(|_| e)),
        };
        return r.map_or_else(|e| bad(e, 1), |()| 0);
    }
    if let Some(r) = command(&args) {
        return r.map_or_else(|e| bad(e, 1), |()| 0);
    }
    let mut cfg = match parse(&args) {
        Ok(Some(c)) => c,
        Ok(None) => {
            print!("{HELP}");
            return 0;
        }
        Err(e) => return bad(e, 2),
    };
    // In a container, the only process: the folders Docker made are root's.
    if (cfg.home || std::process::id() == 1)
        && let Err(e) = folio_cloud::home::start::give_up_root(&cfg.data_dir, cfg.backup_dir.as_deref())
    {
        return bad(e, 1);
    }
    if let Err(e) = folio_log::init(&cfg.data_dir.join("logs")) {
        eprintln!("folio-cloud: cannot open the log: {e}");
    }
    loop {
        let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("tokio runtime");
        let end = rt.block_on(folio_cloud::serve(&mut cfg));
        match end {
            Ok(folio_cloud::End::Asked) => return 0,
            Ok(folio_cloud::End::Again) => rt.shutdown_timeout(Duration::from_secs(10)),
            Err(e) => {
                folio_log::error("cloud: server stopped with an error", &[("error", folio_log::err(&e))]);
                return bad(e, 1);
            }
        }
    }
}
