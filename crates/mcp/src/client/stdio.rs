//! The stdio transport: a local program, one JSON-RPC message per line on its stdin/stdout.
//!
//! - `stderr` goes to the null device: the spec lets the client ignore it, and Folio never reads or logs what a
//!   server prints (it may hold anything).
//! - Requests from the server (legacy servers may send `ping`, `roots/list`, `sampling/createMessage`…): `ping` is
//!   answered, everything else gets «method not found» (Folio declared no capabilities).
//! - Cancelling or timing out sends `notifications/cancelled` for the request.
//! - Dropping closes stdin (the spec's graceful shutdown), waits a moment and then kills the process.
//! - Windows: a command without a path or extension is looked up in `PATH` with `PATHEXT` (so `npx` finds
//!   `npx.cmd`), and `.cmd`/`.bat` scripts run through `cmd /C`; no console window opens. (Only compiled here: the
//!   CI builds Windows.)

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use zeroize::Zeroizing;

use super::{ErrorKind, McpError, Mirror, Wire};

/// Longest line accepted from a server (16 MB): a bigger one is dropped (and the request times out).
const MAX_LINE: usize = 16 * 1024 * 1024;

pub(crate) struct StdioWire {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
}

impl StdioWire {
    pub fn spawn(command: &str, args: &[String], env: &[(String, Zeroizing<String>)], cwd: Option<&Path>) -> Result<Self, McpError> {
        let command = command.trim();
        if command.is_empty() {
            return Err(McpError::new(ErrorKind::Spawn, "Falta la orden que arranca el servidor."));
        }
        let mut cmd = build_command(command, args);
        for (k, v) in env {
            cmd.env(k, v.as_str());
        }
        if let Some(d) = cwd {
            cmd.current_dir(d);
        }
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child = spawn_retrying(&mut cmd).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => McpError::new(ErrorKind::Spawn, format!("No se encuentra «{command}» en este equipo. Comprueba la orden o instálala.")),
            std::io::ErrorKind::PermissionDenied => McpError::new(ErrorKind::Spawn, format!("El sistema no deja ejecutar «{command}».")),
            _ => McpError::new(ErrorKind::Spawn, format!("No se pudo arrancar «{command}».")),
        })?;
        let stdout = child.stdout.take().ok_or_else(|| McpError::new(ErrorKind::Spawn, "No se pudo leer la salida del servidor."))?;
        let stdin = child.stdin.take();
        let (tx, lines) = channel();
        std::thread::Builder::new()
            .name("folio-mcp-stdio".into())
            .spawn(move || {
                let mut r = BufReader::new(stdout);
                let mut buf = Vec::new();
                loop {
                    buf.clear();
                    match r.read_until(b'\n', &mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {}
                    }
                    if buf.len() > MAX_LINE {
                        continue;
                    }
                    let line = String::from_utf8_lossy(&buf).trim().to_string();
                    if !line.is_empty() && tx.send(line).is_err() {
                        break;
                    }
                }
            })
            .map_err(|_| McpError::new(ErrorKind::Spawn, "No se pudo leer la salida del servidor."))?;
        Ok(StdioWire { child, stdin, lines })
    }

    fn write(&mut self, v: &Value) -> Result<(), McpError> {
        let stdin = self.stdin.as_mut().ok_or_else(gone)?;
        let mut line = v.to_string();
        line.push('\n');
        stdin.write_all(line.as_bytes()).and_then(|_| stdin.flush()).map_err(|_| gone())
    }

    fn cancel_request(&mut self, id: &Value, reason: &str) {
        let _ = self.write(&json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": id, "reason": reason } }));
    }
}

fn gone() -> McpError {
    McpError::new(ErrorKind::Transport, "El servidor MCP se cerró.")
}

impl Wire for StdioWire {
    fn request(&mut self, msg: &Value, _mirror: &Mirror, timeout: Duration, cancel: &dyn Fn() -> bool) -> Result<Value, McpError> {
        let id = msg.get("id").cloned().unwrap_or(Value::Null);
        self.write(msg)?;
        let until = Instant::now() + timeout;
        loop {
            if cancel() {
                self.cancel_request(&id, "Cancelado por el usuario");
                return Err(McpError::cancelled());
            }
            if Instant::now() > until {
                self.cancel_request(&id, "Tiempo agotado");
                return Err(McpError::timeout());
            }
            let line = match self.lines.recv_timeout(Duration::from_millis(50)) {
                Ok(l) => l,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => return Err(gone()),
            };
            let Ok(m) = serde_json::from_str::<Value>(&line) else { continue };
            let method = m.get("method").and_then(Value::as_str);
            match (m.get("id"), method) {
                (Some(rid), None) if *rid == id => return Ok(m),
                (Some(rid), Some(meth)) => {
                    // A request from the server.
                    let reply = if meth == "ping" {
                        json!({ "jsonrpc": "2.0", "id": rid, "result": {} })
                    } else {
                        json!({ "jsonrpc": "2.0", "id": rid, "error": { "code": -32601, "message": "Method not found" } })
                    };
                    self.write(&reply)?;
                }
                // notifications, late answers to cancelled requests
                _ => {}
            }
        }
    }

    fn notify(&mut self, msg: &Value, _mirror: &Mirror) -> Result<(), McpError> {
        self.write(msg)
    }

    fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
}

impl Drop for StdioWire {
    fn drop(&mut self) {
        self.stdin = None;
        let until = Instant::now() + Duration::from_millis(800);
        while Instant::now() < until {
            if let Ok(Some(_)) = self.child.try_wait() {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Spawn, trying again for a moment when Linux says «Text file busy» (a script that was just written).
fn spawn_retrying(cmd: &mut Command) -> std::io::Result<Child> {
    let mut tries = 0;
    loop {
        match cmd.spawn() {
            Err(e) if cfg!(unix) && e.raw_os_error() == Some(26) && tries < 10 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(30));
            }
            r => return r,
        }
    }
}

#[cfg(not(windows))]
fn build_command(command: &str, args: &[String]) -> Command {
    let mut c = Command::new(command);
    c.args(args);
    c
}

#[cfg(windows)]
fn build_command(command: &str, args: &[String]) -> Command {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let resolved = resolve_windows(command).unwrap_or_else(|| std::path::PathBuf::from(command));
    let script = resolved.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"));
    let mut c = if script {
        let mut c = Command::new("cmd");
        c.arg("/C").arg(&resolved);
        c
    } else {
        Command::new(&resolved)
    };
    c.args(args);
    c.creation_flags(CREATE_NO_WINDOW);
    c
}

/// `npx` → `C:\…\npx.cmd`: a bare name is looked up in `PATH` with every extension of `PATHEXT`.
#[cfg(windows)]
fn resolve_windows(command: &str) -> Option<std::path::PathBuf> {
    let p = Path::new(command);
    if p.components().count() > 1 || p.extension().is_some() {
        return None;
    }
    let exts = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        for ext in exts.split(';').filter(|e| !e.is_empty()) {
            let cand = dir.join(format!("{command}{}", ext.to_ascii_lowercase()));
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    None
}
