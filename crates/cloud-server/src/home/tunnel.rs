//! Cloudflare's own program for its tunnels, `cloudflared`, as a child of the server: it goes out to Cloudflare and
//! brings what comes for the server's name to Folio's port, with no port open in the router. Only its token is
//! given to it, in its environment, and nothing it says is written down without looking for that token first.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use tokio::io::{AsyncBufReadExt as _, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::watch;

#[cfg(windows)]
const NAME: &str = "cloudflared.exe";
#[cfg(not(windows))]
const NAME: &str = "cloudflared";
/// Between one try and the next, if it ends by itself: more each time.
const FIRST_WAIT: Duration = Duration::from_secs(1);
const LAST_WAIT: Duration = Duration::from_secs(60);
/// One that lasted this long was working.
const WORKED: Duration = Duration::from_secs(60);
/// To let go of its connections. Docker gives the whole server ten seconds.
const PATIENCE: Duration = Duration::from_secs(3);

/// Where the program is: `given` (`--cloudflared`), beside this one, or in the PATH.
pub(crate) fn program(given: Option<&Path>) -> Option<PathBuf> {
    if let Some(p) = given {
        return p.is_file().then(|| p.to_path_buf());
    }
    let beside = std::env::current_exe().ok().and_then(|e| Some(e.parent()?.join(NAME)));
    let path = std::env::var_os("PATH").unwrap_or_default();
    beside.into_iter().chain(std::env::split_paths(&path).map(|d| d.join(NAME))).find(|p| p.is_file())
}

/// The program, kept running until [`Tunnel::stop`].
pub(crate) struct Tunnel {
    stop: watch::Sender<bool>,
    task: tokio::task::JoinHandle<()>,
}

impl Tunnel {
    /// `down`: set while it does not stay up.
    /// `name`: the server's, which is not written down either.
    pub(crate) fn start(program: PathBuf, token: String, name: String, down: Arc<AtomicBool>) -> Tunnel {
        let (stop, stopped) = watch::channel(false);
        Tunnel { stop, task: tokio::spawn(keep(program, [token, name], down, stopped)) }
    }

    pub(crate) async fn stop(self) {
        let _ = self.stop.send(true);
        let _ = self.task.await;
    }
}

fn spawn(program: &Path, token: &str) -> std::io::Result<Child> {
    let mut c = Command::new(program);
    c.args(["tunnel", "run"])
        .env_remove("FOLIO_SMTP_PASSWORD")
        .env("TUNNEL_TOKEN", token)
        .env("NO_AUTOUPDATE", "true")
        .env("TUNNEL_METRICS", "127.0.0.1:0")
        .env("TUNNEL_GRACE_PERIOD", "1s")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    c.spawn()
}

async fn keep(program: PathBuf, private: [String; 2], down: Arc<AtomicBool>, mut stopped: watch::Receiver<bool>) {
    let (mut wait, mut short) = (FIRST_WAIT, 0u32);
    while !*stopped.borrow() {
        let from = Instant::now();
        match spawn(&program, &private[0]) {
            Ok(mut child) => {
                folio_log::info("home: the tunnel's program started", &[]);
                let said = child.stderr.take().map(|e| tokio::spawn(listen(e, private.clone())));
                tokio::select! {
                    r = child.wait() => {
                        let code = r.ok().and_then(|s| s.code()).unwrap_or(-1);
                        folio_log::warn("home: the tunnel's program ended", &[("code", i64::from(code).into()), ("secs", (from.elapsed().as_secs() as i64).into())]);
                    }
                    () = tokio::time::sleep(WORKED) => {
                        down.store(false, Ordering::SeqCst);
                        (wait, short) = (FIRST_WAIT, 0);
                        tokio::select! {
                            _ = child.wait() => folio_log::warn("home: the tunnel's program ended", &[]),
                            _ = stopped.changed() => {}
                        }
                    }
                    _ = stopped.changed() => {}
                }
                if *stopped.borrow() {
                    end(&mut child).await;
                }
                if let Some(s) = said {
                    s.abort();
                }
            }
            Err(e) => folio_log::error("home: the tunnel's program does not start", &[("error", folio_log::err(&e))]),
        }
        if *stopped.borrow() {
            break;
        }
        short += 1;
        if short >= 3 {
            down.store(true, Ordering::SeqCst);
        }
        tokio::select! {
            () = tokio::time::sleep(wait) => {}
            _ = stopped.changed() => {}
        }
        wait = (wait * 2).min(LAST_WAIT);
    }
}

/// Ask it to end, and do not wait for long.
async fn end(child: &mut Child) {
    #[cfg(unix)]
    if let Some(p) = child.id().and_then(|i| rustix::process::Pid::from_raw(i as i32)) {
        let _ = rustix::process::kill_process(p, rustix::process::Signal::TERM);
    }
    #[cfg(not(unix))]
    let _ = child.start_kill();
    if tokio::time::timeout(PATIENCE, child.wait()).await.is_err() {
        let _ = child.kill().await;
    }
}

/// What went wrong for it, for the server's log. The rest is every address it goes through.
async fn listen(from: tokio::process::ChildStderr, private: [String; 2]) {
    let mut lines = BufReader::new(from).split(b'\n');
    while let Ok(Some(l)) = lines.next_segment().await {
        if let Some(l) = worth(&String::from_utf8_lossy(&l), &private) {
            folio_log::warn("home: the tunnel's program says", &[("text", folio_log::text(l))]);
        }
    }
}

/// `2026-12-23T10:00:00Z ERR …`: warnings and errors, without the time, the token or the server's name.
fn worth(line: &str, private: &[String; 2]) -> Option<String> {
    let mut words = line.split_whitespace();
    let bad = line.split_whitespace().take(2).any(|w| matches!(w, "WRN" | "ERR" | "FTL")) || line.contains("token is not valid");
    if !bad {
        return None;
    }
    if words.clone().next().is_some_and(|w| w.starts_with(|c: char| c.is_ascii_digit())) {
        words.next();
    }
    // A word as long as a secret is not worth the risk, whatever it is.
    let said = words.filter(|w| !private.iter().any(|p| w.contains(p.as_str())) && w.len() < 80).collect::<Vec<_>>().join(" ");
    Some(said.chars().take(300).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn its_token_is_never_told() {
        let (token, name) = ("t".repeat(24), "folio.example.org".to_string());
        let private = [token.clone(), name];
        assert_eq!(worth("2026-12-23T10:00:00Z INF Registered tunnel connection", &private), None);
        assert_eq!(worth(&format!("2026-12-23T10:00:00Z ERR it failed with --token={token} again dest=https://folio.example.org/x"), &private).unwrap(), "ERR it failed with again");
        assert_eq!(worth("Provided Tunnel token is not valid.", &private).unwrap(), "Provided Tunnel token is not valid.");
    }

    #[test]
    fn the_program_is_looked_for() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("cf");
        assert_eq!(program(Some(&p)), None);
        std::fs::write(&p, "").unwrap();
        assert_eq!(program(Some(&p)), Some(p));
    }
}
