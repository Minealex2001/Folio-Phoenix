//! The worker's NDJSON protocol: one command per line on stdin, one event per line on stdout.
//! Mirrored by `folio_llm::engine` (which keeps its own copy of these shapes: the two crates do not
//! depend on each other). Bump [`PROTOCOL`] when a shape changes.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

pub const PROTOCOL: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Slot {
    Chat,
    Embed,
}

impl Slot {
    pub const ALL: [Slot; 2] = [Slot::Chat, Slot::Embed];
}

/// Pooling for embedding models (llama-server `--pooling`); `None` = the model's default.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pooling {
    None,
    Mean,
    Cls,
    Last,
}

impl Pooling {
    pub fn arg(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Mean => "mean",
            Self::Cls => "cls",
            Self::Last => "last",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Cmd {
    /// Start llama-server for `slot` with `model` (replacing what the slot had). Answered by `loaded` or `error`.
    Load {
        slot: Slot,
        model: PathBuf,
        #[serde(default = "default_ctx")]
        ctx: u32,
        /// Layers on the GPU; negative = all of them, 0 = processor only.
        #[serde(default = "all_layers")]
        gpu_layers: i32,
        #[serde(default)]
        threads: Option<u32>,
        #[serde(default)]
        pooling: Option<Pooling>,
        /// Chat: thinking on/off (`--reasoning`); `None` = the model's template decides.
        #[serde(default)]
        reasoning: Option<bool>,
        /// Unload after this many seconds without `touch` (default: the worker's `--idle-secs`).
        #[serde(default)]
        idle_secs: Option<u64>,
        /// Give up loading after this many seconds (default 300: a first run compiles GPU shaders).
        #[serde(default)]
        timeout_secs: Option<u64>,
        /// Chat: the model's vision projector (`--mmproj`), so it takes pictures. Missing: text only.
        #[serde(default)]
        mmproj: Option<PathBuf>,
    },
    Unload {
        slot: Slot,
    },
    /// Folio sends one per request it makes to the slot: it postpones the idle unload.
    Touch {
        slot: Slot,
    },
    Status,
    Ping,
}

fn default_ctx() -> u32 {
    8192
}
fn all_layers() -> i32 {
    -1
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    Idle,
    Asked,
    Crashed,
}

/// What went wrong, classified. llama-server's own output never leaves the worker (it may echo prompts).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrKind {
    /// No llama-server in the server folder.
    ServerMissing,
    /// The model file does not exist.
    ModelMissing,
    /// Not enough GPU or system memory for the model.
    OutOfMemory,
    /// The model file is damaged or of an architecture this llama-server does not know.
    BadModel,
    /// The GPU driver failed.
    Gpu,
    /// The model did not become ready in time.
    Timeout,
    /// llama-server ended for another reason.
    Exited,
    /// llama-server could not be started at all.
    Spawn,
    /// An unreadable command.
    BadCommand,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Device {
    /// As llama-server names it: `Vulkan0`, `MTL0`, `CPU`…
    pub id: String,
    pub name: String,
    pub total_mib: u64,
    pub free_mib: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SlotStatus {
    pub slot: Slot,
    /// `loading` or `loaded`.
    pub state: String,
    /// File name only (never the folder: it may hold the user's name).
    pub model: String,
    pub pid: u32,
    /// Seconds until the idle unload (loaded slots).
    pub idle_left_secs: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub version: String,
    pub protocol: u32,
    pub server_found: bool,
    /// `llama-server --list-devices` ran and answered.
    pub server_ok: bool,
    pub devices: Vec<Device>,
    pub ram_mib: u64,
    /// x86 only; `None` elsewhere (Apple Silicon, ARM).
    pub avx2: Option<bool>,
    pub os: String,
    pub arch: String,
    pub slots: Vec<SlotStatus>,
}

/// Level of a `log` event (Folio writes it to its own log with that level).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LogLevel {
    Debug,
    Info,
    Warn,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "ev", rename_all = "snake_case")]
pub enum Ev {
    /// A technical line for Folio's log: the lifecycle of a llama-server (start, exit code) and the lines of
    /// its own log that are safe to keep (`server::safe_line`). Never a prompt or an answer. Older Folio
    /// versions ignore the event (no protocol bump).
    Log { slot: Option<Slot>, level: LogLevel, text: String },
    Hello { version: String, protocol: u32, server_found: bool },
    Loaded { slot: Slot, base_url: String, api_key: String, secs: f64, pid: u32 },
    Unloaded { slot: Slot, reason: Reason },
    Error { slot: Option<Slot>, kind: ErrKind, message: String },
    Status(Status),
    Pong,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_parse_with_defaults() {
        let c: Cmd = serde_json::from_str(r#"{"cmd":"load","slot":"embed","model":"m.gguf","pooling":"last"}"#).unwrap();
        assert_eq!(
            c,
            Cmd::Load { slot: Slot::Embed, model: "m.gguf".into(), ctx: 8192, gpu_layers: -1, threads: None, pooling: Some(Pooling::Last), reasoning: None, idle_secs: None, timeout_secs: None, mmproj: None }
        );
        assert_eq!(serde_json::from_str::<Cmd>(r#"{"cmd":"touch","slot":"chat"}"#).unwrap(), Cmd::Touch { slot: Slot::Chat });
        assert!(serde_json::from_str::<Cmd>(r#"{"cmd":"load","slot":"other","model":"m"}"#).is_err());
        assert!(serde_json::from_str::<Cmd>(r#"{"cmd":"shell","line":"rm"}"#).is_err());
    }

    #[test]
    fn events_are_tagged() {
        let e = serde_json::to_string(&Ev::Unloaded { slot: Slot::Chat, reason: Reason::Idle }).unwrap();
        assert_eq!(e, r#"{"ev":"unloaded","slot":"chat","reason":"idle"}"#);
        let e = serde_json::to_string(&Ev::Error { slot: None, kind: ErrKind::OutOfMemory, message: "x".into() }).unwrap();
        assert_eq!(e, r#"{"ev":"error","slot":null,"kind":"out_of_memory","message":"x"}"#);
    }
}
