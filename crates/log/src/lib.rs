//! Folio's own log: one file in the app's data folder (`<datos>/logs/folio.log`, never inside a notebook),
//! written from this crate only, with levels and a size cap ([`FILES`] files of at most [`MAX_BYTES`]).
//! Every crate of Folio logs through here (the app re-exports it as `crate::diag`); libraries that use the
//! `log` facade (gpui, wgpu, reqwest…) reach it through [`install_log_bridge`].
//!
//! # How to write a useful entry
//!
//! `folio_log::warn("quill: request failed", &[("provider", "gemini".into()), ("status", 429u16.into()), ("detail", folio_log::text(&body))])`
//!
//! * **The log is in English** (event names, field names, fixed words), like most software logs; the app's
//!   interface stays in Spanish. The event is `"<area>: <what happened>"`, known at compile time: `quill:`,
//!   `llm:`, `engine:`, `mcp:`, `meetings:`, `worker:`, `notebook:`, `store:`, `backups:`, `import:`,
//!   `export:`, `calendar:`, `accounts:`, `update:`, `system:`, `tray:`, `unlock:`, `keyring:`…
//! * A failure says **why**: the error ([`err`]), the HTTP status, the exit code, the model, the sizes, how
//!   long it took ([`ms`] / [`since`]). «failed» alone does not help anyone.
//! * Starts and ends of long work (a download, a sync, a transcription, a request) are `info` with what was
//!   asked and how it ended; the steps in between are `debug` (always written: there is no switch).
//!
//! # Privacy by construction
//!
//! * a field value is a number, a switch, a word known at compile time, a path, or a **technical text**
//!   ([`text`], [`err`]): an error message, a status line, a model or a host name. A technical text is
//!   never what the user wrote or said: no page title, block, chat question or answer, memory, prompt,
//!   transcript or event title. Those stay out of the log; log their size instead.
//! * every line, and every free text that does reach a crash report (a panic message, a backtrace), goes
//!   through [`scrub`]: the home folder becomes `~`, the user name `<user>`, the names of notebooks and
//!   pages the app registered with [`forget`] become `«private»`, and whatever was quoted (`"…"`, how Rust
//!   prints a string value) is replaced by `"…"`. Technical texts are also cut to [`MAX_TEXT`] characters.
//!
//! Lines carry UTC times so the panic hook never asks the system for the time zone.

use std::collections::BTreeSet;
use std::fmt::Display;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use web_time::Instant;

/// One log file grows to this size; then it becomes `folio.log.1` (and `.1` becomes `.2`…).
pub const MAX_BYTES: u64 = 4 * 1024 * 1024;
/// `folio.log`, `folio.log.1` … `folio.log.4`: 20 MB in all.
pub const FILES: usize = 5;
pub const FILE_NAME: &str = "folio.log";
/// A technical text longer than this is cut (a server's error page, a long backtrace line).
pub const MAX_TEXT: usize = 400;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Error,
    Warn,
    Info,
    /// The steps in between; always written, like the rest.
    Debug,
}

impl Level {
    fn tag(self) -> &'static str {
        match self {
            Level::Error => "ERROR",
            Level::Warn => "WARN ",
            Level::Info => "INFO ",
            Level::Debug => "DEBUG",
        }
    }
}

/// A field value: nothing here can carry a note, a title or a name typed by the user (see the module
/// comment for [`Value::Text`]).
#[derive(Clone, Debug)]
pub enum Value {
    Num(i64),
    Float(f64),
    Bool(bool),
    /// A word known when Folio was compiled (a kind, a state, a system name).
    Word(&'static str),
    /// A path: scrubbed like everything else (home folder, registered names).
    Path(PathBuf),
    /// A technical text known only at run time: an error message, a status line, a model, a host, an id.
    /// Build it with [`text`] or [`err`]; never with what the user wrote or said.
    Text(String),
}

macro_rules! num_from {
    ($($t:ty),*) => {$(
        impl From<$t> for Value {
            fn from(v: $t) -> Self {
                Value::Num(i64::try_from(v).unwrap_or(i64::MAX))
            }
        }
    )*};
}
num_from!(i64, i32, i16, i8, u64, u32, u16, u8, usize, isize);

impl From<f64> for Value {
    fn from(v: f64) -> Self {
        Value::Float(v)
    }
}
impl From<f32> for Value {
    fn from(v: f32) -> Self {
        Value::Float(v as f64)
    }
}
impl From<bool> for Value {
    fn from(v: bool) -> Self {
        Value::Bool(v)
    }
}
impl From<&'static str> for Value {
    fn from(v: &'static str) -> Self {
        Value::Word(v)
    }
}
impl From<&Path> for Value {
    fn from(v: &Path) -> Self {
        Value::Path(v.to_path_buf())
    }
}
impl From<&PathBuf> for Value {
    fn from(v: &PathBuf) -> Self {
        Value::Path(v.clone())
    }
}
impl From<Duration> for Value {
    fn from(v: Duration) -> Self {
        ms(v)
    }
}
impl<T: Into<Value>> From<Option<T>> for Value {
    fn from(v: Option<T>) -> Self {
        v.map(Into::into).unwrap_or(Value::Word("-"))
    }
}

/// A technical text (an error message, a model or host name, an id, a status line): scrubbed and cut to
/// [`MAX_TEXT`] characters when written. Never what the user wrote or said.
pub fn text(s: impl AsRef<str>) -> Value {
    Value::Text(cut(s.as_ref()))
}

/// An error as a technical text. `{:#}` keeps the whole chain of an `anyhow::Error` ("leer x: acceso
/// denegado"); for other errors it is their message.
pub fn err(e: &(impl Display + ?Sized)) -> Value {
    text(format!("{e:#}"))
}

/// A `std::error::Error` with its causes, joined by `: ` (what `{:#}` does for anyhow).
pub fn err_chain(e: &(dyn std::error::Error + 'static)) -> Value {
    let mut s = e.to_string();
    let mut src = e.source();
    let mut n = 0;
    while let Some(c) = src {
        let m = c.to_string();
        if !s.ends_with(&m) {
            s.push_str(": ");
            s.push_str(&m);
        }
        src = c.source();
        n += 1;
        if n > 8 {
            break;
        }
    }
    text(s)
}

/// A duration in milliseconds.
pub fn ms(d: Duration) -> Value {
    Value::Num(d.as_millis().min(i64::MAX as u128) as i64)
}

/// The milliseconds since `t`.
pub fn since(t: Instant) -> Value {
    ms(t.elapsed())
}

fn cut(s: &str) -> String {
    let s = s.trim();
    if s.chars().count() <= MAX_TEXT {
        return s.to_string();
    }
    let mut out: String = s.chars().take(MAX_TEXT).collect();
    out.push('…');
    out
}

// ------------------------------------------------------------------------------------------- scrubbing

/// Prefixes of keys and tokens: whatever follows them is a secret.
const SECRET_PREFIXES: &[&str] = &["sk-", "sk_", "pk_", "rk_", "AIza", "ghp_", "gho_", "ghu_", "ghs_", "github_pat_", "xoxb-", "xoxp-", "glpat-", "ya29.", "eyJ"];
/// Query parameters and headers that carry a secret: their value goes.
const SECRET_NAMES: &[&str] = &["key", "api_key", "apikey", "api-key", "token", "access_token", "refresh_token", "id_token", "code", "client_secret", "password", "secret", "authorization", "bearer", "x-api-key", "x-goog-api-key", "sig", "signature"];

/// `s` with every key, token or password-looking value replaced by `«secret»`: known prefixes (`sk-…`,
/// `AIza…`, `ghp_…`, JWTs), values of `key=`/`token=`/`Bearer …`, and any long run of letters and digits
/// mixed (a key without a known shape). UUIDs (page ids) and SHA hashes stay: they are not secrets.
pub fn redact_secrets(s: &str) -> String {
    let is_tok = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '+' | '/' | '=' | '@');
    let mut out = String::with_capacity(s.len());
    let mut secret_next = false;
    let mut i = 0;
    let chars: Vec<(usize, char)> = s.char_indices().collect();
    while i < chars.len() {
        let (start, c) = chars[i];
        if !is_tok(c) {
            out.push(c);
            i += 1;
            continue;
        }
        let mut j = i;
        while j < chars.len() && is_tok(chars[j].1) {
            j += 1;
        }
        let end = if j < chars.len() { chars[j].0 } else { s.len() };
        let tok = &s[start..end];
        // `name=value` inside one token (a query string).
        if let Some((name, value)) = tok.split_once('=').filter(|(n, v)| !v.is_empty() && SECRET_NAMES.iter().any(|k| n.trim_start_matches(['?', '&']).eq_ignore_ascii_case(k))) {
            debug_assert!(!value.is_empty());
            out.push_str(name);
            out.push_str("=«secret»");
        } else if secret_next || looks_secret(tok) {
            out.push_str("«secret»");
        } else if let Some(at) = email_at(tok) {
            // An address inside a token (`/calendars/ana@x.com/`, `mailto:ana@x.com`): only it goes.
            let (a, b) = at;
            out.push_str(&tok[..a]);
            out.push_str("«email»");
            out.push_str(&tok[b..]);
        } else {
            out.push_str(tok);
        }
        // `Bearer xyz`, `api_key: xyz`, `password = xyz`: the next token is the secret.
        let after = &s[end..];
        let name = tok.trim_end_matches(['=', ':']).to_ascii_lowercase();
        let explicit = after.starts_with(':') || after.starts_with('=') || after.starts_with(" = ") || after.starts_with(" : ");
        secret_next = (name == "bearer" && after.starts_with(' ')) || (explicit && name != "code" && SECRET_NAMES.contains(&name.as_str()));
        i = j;
    }
    out
}

/// Where an e-mail address sits inside `tok` (byte range), if there is one.
fn email_at(tok: &str) -> Option<(usize, usize)> {
    let at = tok.find('@')?;
    let local_ok = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '+');
    let start = tok[..at].char_indices().rev().take_while(|(_, c)| local_ok(*c)).last().map(|(i, _)| i)?;
    let dom_len = tok[at + 1..].char_indices().take_while(|(_, c)| c.is_ascii_alphanumeric() || matches!(c, '.' | '-')).last().map(|(i, c)| i + c.len_utf8())?;
    let domain = tok[at + 1..at + 1 + dom_len].trim_end_matches('.');
    (domain.contains('.') && start < at).then_some((start, at + 1 + domain.len()))
}

fn looks_secret(tok: &str) -> bool {
    let t = tok.trim_matches(['.', '/', '=', '-', '_']);
    if SECRET_PREFIXES.iter().any(|p| t.starts_with(p) && t.len() >= p.len() + 8) {
        return true;
    }
    if t.len() < 32 || t.matches('/').count() > 1 {
        return false;
    }
    // UUID (8-4-4-4-12) and lower-case hex hashes are ids, not secrets.
    let hexish = |p: &str| p.chars().all(|c| c.is_ascii_hexdigit());
    let parts: Vec<&str> = t.split('-').collect();
    if parts.len() == 5 && [8, 4, 4, 4, 12].iter().zip(&parts).all(|(n, p)| p.len() == *n && hexish(p)) {
        return false;
    }
    if t.chars().all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c)) {
        return false;
    }
    let letters = t.chars().filter(|c| c.is_ascii_alphabetic()).count();
    let digits = t.chars().filter(|c| c.is_ascii_digit()).count();
    let upper = t.chars().any(|c| c.is_ascii_uppercase());
    let lower = t.chars().any(|c| c.is_ascii_lowercase());
    // A file name or a word-ish identifier has few digits; keys mix cases and digits throughout.
    letters > 0 && digits >= 4 && upper && lower && !t.contains('.')
}

/// What is removed from every line. Built from the environment ([`Scrubber::from_env`]); tests build their own.
#[derive(Clone, Debug, Default)]
pub struct Scrubber {
    pub home: Option<String>,
    pub user: Option<String>,
    /// Windows paths and names compare without case.
    pub ignore_case: bool,
}

/// Names shorter than this are not replaced (a one-letter title would mangle every line).
const MIN_PRIVATE: usize = 3;
/// At most this many registered names (a big notebook's page titles).
const MAX_PRIVATE: usize = 50_000;

impl Scrubber {
    pub fn from_env() -> Self {
        let home = dirs::home_dir().map(|h| h.to_string_lossy().trim_end_matches(['/', '\\']).to_string()).filter(|h| h.len() > 1);
        let user = std::env::var("USER")
            .or_else(|_| std::env::var("USERNAME"))
            .ok()
            .or_else(|| home.as_deref().and_then(|h| h.rsplit(['/', '\\']).next()).map(str::to_string))
            .filter(|u| u.chars().count() >= MIN_PRIVATE);
        Self { home, user, ignore_case: cfg!(windows) }
    }

    /// `text` without the home folder, the user name, the given private names and quoted values.
    pub fn scrub(&self, text: &str, private: &BTreeSet<String>) -> String {
        let mut s = text.to_string();
        if let Some(h) = &self.home {
            // As written and with the other separator (paths built by hand, URLs, backtraces).
            for variant in [h.clone(), h.replace('\\', "/"), h.replace('/', "\\")] {
                s = replace_all(&s, &variant, "~", self.ignore_case);
            }
        }
        s = unquote(&s);
        // Longest first, so a title that contains another is removed whole.
        let mut names: Vec<&String> = private.iter().filter(|n| n.chars().count() >= MIN_PRIVATE).collect();
        names.sort_by_key(|n| std::cmp::Reverse(n.len()));
        for n in names {
            s = replace_all(&s, n, "«private»", true);
        }
        if let Some(u) = &self.user {
            s = replace_word(&s, u, "<user>", self.ignore_case);
        }
        s
    }
}

/// Replace every `"…"` by `"…"` (a quoted value is how Rust prints a string inside an error or a panic).
fn unquote(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('"') {
        let after = &rest[i + 1..];
        // An escaped quote (`\"`) does not end the value.
        let mut end = None;
        let mut prev_backslash = false;
        for (j, c) in after.char_indices() {
            if c == '"' && !prev_backslash {
                end = Some(j);
                break;
            }
            prev_backslash = c == '\\' && !prev_backslash;
        }
        match end {
            Some(j) => {
                out.push_str(&rest[..i]);
                out.push_str("\"…\"");
                rest = &after[j + 1..];
            }
            None => {
                // An unmatched quote: drop what follows it on this line, it may be the start of a value.
                out.push_str(&rest[..i]);
                out.push_str("\"…");
                rest = match after.find('\n') {
                    Some(n) => &after[n..],
                    None => "",
                };
            }
        }
    }
    out.push_str(rest);
    out
}

fn replace_all(s: &str, needle: &str, with: &str, ignore_case: bool) -> String {
    if needle.is_empty() {
        return s.to_string();
    }
    if !ignore_case {
        return s.replace(needle, with);
    }
    let hay = s.to_lowercase();
    let pat = needle.to_lowercase();
    // Lower-casing can change lengths (rare letters): fall back to the exact match then.
    if hay.len() != s.len() || pat.len() != needle.len() {
        return s.replace(needle, with);
    }
    let mut out = String::with_capacity(s.len());
    let mut last = 0;
    for (i, _) in hay.match_indices(&pat) {
        if i < last {
            continue;
        }
        out.push_str(&s[last..i]);
        out.push_str(with);
        last = i + pat.len();
    }
    out.push_str(&s[last..]);
    out
}

/// Like `replace_all`, only where `needle` is not part of a longer word.
fn replace_word(s: &str, needle: &str, with: &str, ignore_case: bool) -> String {
    let (hay, pat) = if ignore_case { (s.to_lowercase(), needle.to_lowercase()) } else { (s.to_string(), needle.to_string()) };
    if hay.len() != s.len() || pat.is_empty() {
        return s.to_string();
    }
    let is_word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    let mut out = String::with_capacity(s.len());
    let mut last = 0;
    for (i, _) in hay.match_indices(&pat) {
        if i < last {
            continue;
        }
        let before = s[..i].chars().next_back();
        let after = s[i + pat.len()..].chars().next();
        if is_word(before) || is_word(after) {
            continue;
        }
        out.push_str(&s[last..i]);
        out.push_str(with);
        last = i + pat.len();
    }
    out.push_str(&s[last..]);
    out
}

fn scrubber() -> &'static Scrubber {
    static S: OnceLock<Scrubber> = OnceLock::new();
    S.get_or_init(Scrubber::from_env)
}

fn private() -> &'static Mutex<BTreeSet<String>> {
    static P: OnceLock<Mutex<BTreeSet<String>>> = OnceLock::new();
    P.get_or_init(Default::default)
}

/// Names that must never appear in the log or a report (notebook names, page titles): they are replaced
/// wherever they show up, even inside a path, an error message or a panic message.
pub fn forget<I: IntoIterator<Item = S>, S: AsRef<str>>(names: I) {
    let Ok(mut p) = private().lock() else { return };
    for n in names {
        let n = n.as_ref().trim();
        if n.chars().count() >= MIN_PRIVATE && p.len() < MAX_PRIVATE && !p.contains(n) {
            p.insert(n.to_string());
        }
    }
}

/// `text` as it may be written: see the module comment. Waits at most about a second for the names (the
/// panic hook calls it, so it never blocks for good).
pub fn scrub(text: &str) -> String {
    // Another thread registering names holds the lock only for a few inserts: wait for it (a bounded spin,
    // so a panic raised while this very thread holds it still gets written). Scrubbing without the names
    // would let a notebook name or a page title through.
    for i in 0..10_000u32 {
        match private().try_lock() {
            Ok(p) => return scrubber().scrub(text, &p),
            Err(std::sync::TryLockError::Poisoned(e)) => return scrubber().scrub(text, &e.into_inner()),
            Err(std::sync::TryLockError::WouldBlock) if i < 100 => std::thread::yield_now(),
            Err(std::sync::TryLockError::WouldBlock) => std::thread::sleep(std::time::Duration::from_micros(100)),
        }
    }
    scrubber().scrub(text, &BTreeSet::new())
}

// -------------------------------------------------------------------------------------------- levels

/// Whether an entry of `level` would be written. Every level is always written (decided by the owner on
/// 2026-12-15: the detailed log is the only one, with no switch to turn it off); kept so callers that build
/// costly fields have one place to ask.
pub fn enabled(_level: Level) -> bool {
    true
}

// ------------------------------------------------------------------------------------------ the file

struct LogFile {
    dir: PathBuf,
    file: File,
    size: u64,
    /// The last line written, without its time, and how many times it came again since.
    last: String,
    repeats: u32,
    repeats_since: i64,
}

/// A line that comes again within this time is counted instead of written (a sync failing every minute).
const REPEAT_WINDOW_MS: i64 = 10 * 60 * 1000;

impl LogFile {
    fn open(dir: &Path) -> std::io::Result<Self> {
        std::fs::create_dir_all(dir)?;
        let file = OpenOptions::new().create(true).append(true).open(dir.join(FILE_NAME))?;
        let size = file.metadata().map(|m| m.len()).unwrap_or(0);
        Ok(Self { dir: dir.to_path_buf(), file, size, last: String::new(), repeats: 0, repeats_since: 0 })
    }

    /// Write `body` (a formatted line without its time) stamped `now`, folding repeats.
    fn write_entry(&mut self, now: i64, body: &str) {
        if !self.last.is_empty() && body == self.last && now - self.repeats_since < REPEAT_WINDOW_MS && self.repeats < 10_000 {
            self.repeats += 1;
            return;
        }
        self.flush_repeats(now);
        self.write_line(&format!("{} {body}", utc_stamp(now)));
        self.last = body.to_string();
        self.repeats_since = now;
    }

    fn flush_repeats(&mut self, now: i64) {
        if self.repeats > 0 {
            let n = self.repeats;
            self.repeats = 0;
            let times = if n == 1 { "time" } else { "times" };
            self.write_line(&format!("{} INFO  (previous line repeated {n} more {times})", utc_stamp(now)));
        }
    }

    fn write_line(&mut self, line: &str) {
        if self.size + line.len() as u64 + 1 > MAX_BYTES && self.size > 0 {
            self.rotate();
        }
        if self.file.write_all(line.as_bytes()).and_then(|_| self.file.write_all(b"\n")).is_ok() {
            self.size += line.len() as u64 + 1;
        }
    }

    fn rotate(&mut self) {
        let name = |i: usize| if i == 0 { self.dir.join(FILE_NAME) } else { self.dir.join(format!("{FILE_NAME}.{i}")) };
        let _ = std::fs::remove_file(name(FILES - 1));
        for i in (0..FILES - 1).rev() {
            let _ = std::fs::rename(name(i), name(i + 1));
        }
        if let Ok(f) = OpenOptions::new().create(true).append(true).open(name(0)) {
            self.file = f;
            self.size = 0;
        }
    }
}

fn log_file() -> &'static Mutex<Option<LogFile>> {
    static L: OnceLock<Mutex<Option<LogFile>>> = OnceLock::new();
    L.get_or_init(|| Mutex::new(None))
}

/// Start writing to `<dir>/folio.log`. Until this is called (and in tests) entries go nowhere.
pub fn init(dir: &Path) -> std::io::Result<()> {
    let f = LogFile::open(dir)?;
    if let Ok(mut l) = log_file().lock() {
        *l = Some(f);
    }
    Ok(())
}

/// In a browser there is no file: each line goes to `f` (the console).
#[cfg(target_arch = "wasm32")]
pub fn init_console(f: fn(&str)) {
    let _ = CONSOLE.set(f);
}

#[cfg(target_arch = "wasm32")]
static CONSOLE: OnceLock<fn(&str)> = OnceLock::new();

/// The folder being written to, if [`init`] was called.
pub fn dir() -> Option<PathBuf> {
    log_file().lock().ok().and_then(|l| l.as_ref().map(|f| f.dir.clone()))
}

/// `(year, month, day)` of a day count since 1970-01-01 (H. Hinnant's algorithm).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// `YYYY-MM-DDTHH:MM:SS.mmmZ`.
pub fn utc_stamp(ms: i64) -> String {
    let days = ms.div_euclid(86_400_000);
    let rem = ms.rem_euclid(86_400_000);
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z", rem / 3_600_000, rem / 60_000 % 60, rem / 1000 % 60, rem % 1000)
}

pub fn now_ms() -> i64 {
    web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

fn format_value(v: &Value) -> String {
    match v {
        Value::Num(n) => n.to_string(),
        Value::Float(f) if f.is_finite() && f.fract() == 0.0 && f.abs() < 1e15 => format!("{f:.0}"),
        Value::Float(f) => format!("{f:.3}"),
        Value::Bool(b) => b.to_string(),
        Value::Word(w) => (*w).to_string(),
        Value::Path(p) => p.to_string_lossy().into_owned(),
        // In brackets so where it starts and ends is clear even with spaces inside.
        Value::Text(t) => format!("«{}»", redact_secrets(&cut(t)).replace(['\r', '\n'], " ⏎ ")),
    }
}

/// The line as written (without the time), already scrubbed.
pub fn format_line(level: Level, event: &'static str, fields: &[(&'static str, Value)]) -> String {
    let mut s = format!("{} {event}", level.tag());
    if let Some(name) = std::thread::current().name().filter(|n| *n != "main") {
        // Which of Folio's own threads (a worker reader, the writer…): helps follow interleaved work.
        if name.len() <= 40 {
            s.push_str(&format!(" [{name}]"));
        }
    }
    for (k, v) in fields {
        s.push_str(&format!(" {k}={}", format_value(v)));
    }
    scrub(&s).replace(['\r', '\n'], " ")
}

/// Write an entry. Never panics and never blocks for long: a log that cannot be written is skipped.
pub fn log(level: Level, event: &'static str, fields: &[(&'static str, Value)]) {
    if !enabled(level) {
        return;
    }
    let body = format_line(level, event, fields);
    #[cfg(target_arch = "wasm32")]
    if let Some(f) = CONSOLE.get() {
        f(&body);
    }
    if let Ok(mut l) = log_file().try_lock().or_else(|_| log_file().lock()) {
        if let Some(f) = l.as_mut() {
            f.write_entry(now_ms(), &body);
        }
    }
}

/// Like [`log`] for the panic hook: gives up instead of waiting if the log is busy (the panic may have
/// happened while this very thread held it).
pub fn log_now(level: Level, event: &'static str, fields: &[(&'static str, Value)]) {
    let body = format_line(level, event, fields);
    if let Ok(mut l) = log_file().try_lock() {
        if let Some(f) = l.as_mut() {
            f.write_entry(now_ms(), &body);
        }
    }
}

pub fn debug(event: &'static str, fields: &[(&'static str, Value)]) {
    log(Level::Debug, event, fields)
}
pub fn info(event: &'static str, fields: &[(&'static str, Value)]) {
    log(Level::Info, event, fields)
}
pub fn warn(event: &'static str, fields: &[(&'static str, Value)]) {
    log(Level::Warn, event, fields)
}
pub fn error(event: &'static str, fields: &[(&'static str, Value)]) {
    log(Level::Error, event, fields)
}

/// One warning per cause and window instead of one per attempt: a background loop that keeps failing
/// for the same reason (a model that will not load, a server that keeps refusing) writes its first line,
/// then nothing for that cause until the window ends; the next line it writes says how many were left out
/// (`repeated`). The cause is a technical key (a model id and an error kind), never user text.
pub struct Throttle {
    window: Duration,
    seen: Mutex<Vec<(String, Instant, u32)>>,
}

impl Throttle {
    pub const fn new(window: Duration) -> Self {
        Self { window, seen: Mutex::new(Vec::new()) }
    }

    /// `Some(n)` when a line for `cause` should be written now (`n` = lines left out since the last one),
    /// `None` when it should be left out.
    pub fn check(&self, cause: &str) -> Option<u32> {
        let Ok(mut seen) = self.seen.lock() else { return Some(0) };
        let now = Instant::now();
        match seen.iter_mut().find(|(c, _, _)| c == cause) {
            Some((_, at, skipped)) if now.duration_since(*at) < self.window => {
                *skipped += 1;
                None
            }
            Some((_, at, skipped)) => {
                *at = now;
                Some(std::mem::take(skipped))
            }
            None => {
                if seen.len() >= 64 {
                    seen.remove(0);
                }
                seen.push((cause.to_string(), now, 0));
                Some(0)
            }
        }
    }

    /// Forget `cause` (it was fixed: the next failure is news again).
    pub fn clear(&self, cause: &str) {
        if let Ok(mut seen) = self.seen.lock() {
            seen.retain(|(c, _, _)| c != cause);
        }
    }
}

/// The last `n` lines of the log (the current file and, if it is short, the ones before), scrubbed again
/// in case a name was registered after they were written.
pub fn tail_of(dir: &Path, n: usize) -> Vec<String> {
    let read = |p: PathBuf| -> String {
        let Ok(mut f) = File::open(p) else { return String::new() };
        // Only the end of the file: a few hundred lines are never more than this.
        let len = f.metadata().map(|m| m.len()).unwrap_or(0);
        let from = len.saturating_sub(128 * 1024);
        let _ = f.seek(SeekFrom::Start(from));
        let mut s = String::new();
        let mut buf = Vec::new();
        if f.read_to_end(&mut buf).is_ok() {
            s = String::from_utf8_lossy(&buf).into_owned();
            if from > 0 {
                // The first line is cut.
                s = s.split_once('\n').map(|x| x.1.to_string()).unwrap_or_default();
            }
        }
        s
    };
    let mut lines: Vec<String> = read(dir.join(FILE_NAME)).lines().map(str::to_string).collect();
    if lines.len() < n {
        let mut older: Vec<String> = read(dir.join(format!("{FILE_NAME}.1"))).lines().map(str::to_string).collect();
        older.append(&mut lines);
        lines = older;
    }
    let start = lines.len().saturating_sub(n);
    lines[start..].iter().map(|l| scrub(l)).collect()
}

/// [`tail_of`] the log in use, without waiting for it (the panic hook calls this). Pending repeats are
/// written first so the tail ends with the truth.
pub fn tail(n: usize) -> Vec<String> {
    let dir = match log_file().try_lock() {
        Ok(mut l) => l.as_mut().map(|f| {
            f.flush_repeats(now_ms());
            f.dir.clone()
        }),
        Err(_) => None,
    };
    dir.map(|d| tail_of(&d, n)).unwrap_or_default()
}

/// Empty the log (Ajustes › «Borrar registros»): the older files go, the current one is cut to nothing.
pub fn clear() -> std::io::Result<()> {
    let Ok(mut l) = log_file().lock() else { return Ok(()) };
    let Some(f) = l.as_mut() else { return Ok(()) };
    for i in 1..FILES {
        let p = f.dir.join(format!("{FILE_NAME}.{i}"));
        if p.exists() {
            std::fs::remove_file(p)?;
        }
    }
    f.file.set_len(0)?;
    f.size = 0;
    f.last.clear();
    f.repeats = 0;
    Ok(())
}

/// Total size of the log files in `dir`.
pub fn size_of(dir: &Path) -> u64 {
    (0..FILES)
        .map(|i| if i == 0 { dir.join(FILE_NAME) } else { dir.join(format!("{FILE_NAME}.{i}")) })
        .filter_map(|p| std::fs::metadata(p).ok())
        .map(|m| m.len())
        .sum()
}

// ----------------------------------------------------------------------------------- the `log` bridge

/// Libraries whose warnings are noise in normal use: only their errors are kept.
const QUIET: &[&str] = &["wgpu", "naga", "blade", "zbus", "tracing", "cosmic_text", "fontdb", "hyper", "h2", "rustls", "reqwest::connect", "tokio", "mio"];

struct Bridge;

fn bridge_level(target: &str, level: log::Level) -> Option<Level> {
    let ours = target.starts_with("folio");
    let quiet = QUIET.iter().any(|q| target == *q || target.starts_with(&format!("{q}::")) || target.starts_with(&format!("{q}_")));
    match level {
        log::Level::Error => Some(Level::Error),
        log::Level::Warn if !quiet => Some(Level::Warn),
        log::Level::Info if ours => Some(Level::Info),
        log::Level::Debug if ours => Some(Level::Debug),
        _ => None,
    }
}

impl log::Log for Bridge {
    fn enabled(&self, m: &log::Metadata) -> bool {
        bridge_level(m.target(), m.level()).is_some_and(enabled)
    }
    fn log(&self, r: &log::Record) {
        let Some(level) = bridge_level(r.target(), r.level()) else { return };
        if !enabled(level) {
            return;
        }
        let mut fields = vec![("target", text(r.target())), ("detail", text(r.args().to_string()))];
        if let (Some(file), Some(line)) = (r.file(), r.line()) {
            fields.push(("at", text(format!("{file}:{line}"))));
        }
        log(level, "library", &fields);
    }
    fn flush(&self) {}
}

/// Send what libraries report through the `log` facade (gpui, wgpu, reqwest, keyring…) to Folio's log:
/// their warnings and errors, scrubbed like everything else. Call once, at start; a second call (or a
/// test harness that set its own logger) is ignored.
pub fn install_log_bridge() {
    static B: Bridge = Bridge;
    if log::set_logger(&B).is_ok() {
        log::set_max_level(log::LevelFilter::Debug);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(v: &[&str]) -> BTreeSet<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_home_folder_and_the_user_name_never_reach_a_line() {
        let s = Scrubber { home: Some("/home/maria".into()), user: Some("maria".into()), ignore_case: false };
        let out = s.scrub("open /home/maria/.local/share/Folio2/notebooks/x.db as maria, mariana stays", &BTreeSet::new());
        assert_eq!(out, "open ~/.local/share/Folio2/notebooks/x.db as <user>, mariana stays");
        let w = Scrubber { home: Some(r"C:\Users\Maria".into()), user: Some("Maria".into()), ignore_case: true };
        let out = w.scrub(r"at c:\users\maria\AppData\Local\Folio2 and C:/Users/Maria/x and MARIA", &BTreeSet::new());
        assert!(!out.to_lowercase().contains("maria"), "{out}");
        assert!(out.starts_with(r"at ~\AppData\Local\Folio2 and ~/x"), "{out}");
    }

    #[test]
    fn titles_notebook_names_and_quoted_values_are_removed() {
        let s = Scrubber { home: None, user: None, ignore_case: false };
        let private = names(&["Diario íntimo", "Proyecto Alfa", "Proyecto Alfa 2"]);
        let out = s.scrub("saving Proyecto Alfa 2 then diario ÍNTIMO; also proyecto alfa", &private);
        assert_eq!(out, "saving «private» then «private»; also «private»");
        let out = s.scrub(r#"called `Result::unwrap()` on an `Err` value: Custom { kind: Other, error: "mi contraseña es \"x\" 1234" }"#, &private);
        assert_eq!(out, r#"called `Result::unwrap()` on an `Err` value: Custom { kind: Other, error: "…" }"#);
        assert_eq!(s.scrub("cut \"value without end\nnext line", &private), "cut \"…\nnext line");
        // Short names are not replaced (they would mangle everything).
        assert_eq!(s.scrub("a b", &names(&["a"])), "a b");
    }

    #[test]
    fn a_line_can_only_carry_numbers_words_scrubbed_paths_and_texts() {
        forget(["Libreta secreta"]);
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("/home/x"));
        let p = home.join("Documentos").join("Libreta secreta.foliobackup");
        let line = format_line(Level::Info, "backups: done", &[("bytes", 120usize.into()), ("encrypted", true.into()), ("path", p.as_path().into()), ("kind", "auto".into())]);
        assert!(line.starts_with("INFO  backups: done bytes=120 encrypted=true path="), "{line}");
        assert!(!line.contains("Libreta secreta"), "{line}");
        if dirs::home_dir().is_some() {
            assert!(!line.contains(&*home.to_string_lossy()), "{line}");
            assert!(line.contains("~"), "{line}");
        }
        assert!(line.ends_with("kind=auto"));
    }

    #[test]
    fn technical_texts_are_scrubbed_bracketed_and_cut() {
        forget(["Plan secreto"]);
        let e = std::io::Error::other("no se pudo abrir Plan secreto.db: \"clave 1234\"\nsegunda línea");
        let line = format_line(Level::Warn, "notebook: open", &[("error", err(&e)), ("status", 429u16.into()), ("ms", ms(Duration::from_millis(1500)))]);
        assert!(line.contains("error=«no se pudo abrir «private».db: \"…\" ⏎ segunda línea»"), "{line}");
        assert!(line.contains("status=429 ms=1500"), "{line}");
        let long = "x".repeat(MAX_TEXT * 2);
        let l = format_line(Level::Info, "t", &[("d", text(&long))]);
        assert!(l.chars().count() < MAX_TEXT + 40, "{}", l.len());
        assert!(l.contains('…'));
        assert_eq!(format_value(&0.25f32.into()), "0.250");
        assert_eq!(format_value(&None::<u32>.into()), "-");
    }

    #[test]
    fn keys_and_tokens_never_reach_a_line() {
        // Fake keys built at run time: a literal with the shape of a real key would trip secret scanners.
        let body = |n: usize| "aB3".repeat(n);
        let cases = [
            (format!("Incorrect API key provided: sk-proj-{}. You can find", body(6)), "sk-proj".to_string()),
            (format!("GET https://generativelanguage.googleapis.com/v1beta/models?key=AIza{} ok", body(12)), "AIza".to_string()),
            ("Authorization: Bearer abcdefghijklmnop".to_string(), "abcdefghijklmnop".to_string()),
            (format!("token=ghp_{}&x=1", body(12)), "ghp_".to_string()),
            (format!("clave sin forma {} y nada más", body(11)), body(3)),
        ];
        assert_eq!(redact_secrets("PROPFIND /dav/calendars/ana.garcia@empresa.es/trabajo/ 404"), "PROPFIND /dav/calendars/«email»/trabajo/ 404");
        for (input, secret) in cases {
            let out = redact_secrets(&input);
            assert!(!out.contains(&secret), "{input} -> {out}");
            assert!(out.contains("«secret»"), "{input} -> {out}");
        }
        // Ids, hashes, models, paths and ordinary words stay.
        for keep in [
            "pagina 3f2b1c4d-1a2b-4c3d-9e8f-0123456789ab abierta",
            "sha256 9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08",
            "modelo gemini-2.5-flash-preview-05-20 en us-central1",
            "llama-server b12977 en ~/AppData/Local/FolioNightly/llm/qwen3-4b-instruct-2507-q4_k_m.gguf",
            "HTTP 429 de Gemini: RESOURCE_EXHAUSTED: Quota exceeded for metric generate_content_free_tier_requests",
        ] {
            assert_eq!(redact_secrets(keep), keep);
        }
    }

    #[test]
    fn error_chains_keep_their_causes() {
        #[derive(Debug)]
        struct Outer(std::io::Error);
        impl Display for Outer {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("descargar el modelo")
            }
        }
        impl std::error::Error for Outer {
            fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
                Some(&self.0)
            }
        }
        let e = Outer(std::io::Error::other("conexión rechazada"));
        let Value::Text(t) = err_chain(&e) else { panic!() };
        assert_eq!(t, "descargar el modelo: conexión rechazada");
    }

    #[test]
    fn throttle_writes_once_per_cause_and_window() {
        let t = Throttle::new(Duration::from_millis(200));
        assert_eq!(t.check("embed:server"), Some(0));
        assert_eq!(t.check("embed:server"), None);
        assert_eq!(t.check("embed:server"), None);
        assert_eq!(t.check("embed:engine"), Some(0), "another cause is news");
        std::thread::sleep(Duration::from_millis(250));
        assert_eq!(t.check("embed:server"), Some(2), "says how many were left out");
        t.clear("embed:server");
        assert_eq!(t.check("embed:server"), Some(0));
    }

    #[test]
    fn repeated_lines_are_folded() {
        let d = tempfile::TempDir::new().unwrap();
        let mut f = LogFile::open(d.path()).unwrap();
        for i in 0..5 {
            f.write_entry(1000 + i, "WARN  calendar: sync status=500");
        }
        f.write_entry(2000, "INFO  other");
        // Far apart, the same line is written again.
        f.write_entry(2000 + REPEAT_WINDOW_MS + 1, "INFO  other");
        let s = std::fs::read_to_string(d.path().join(FILE_NAME)).unwrap();
        let lines: Vec<&str> = s.lines().collect();
        assert_eq!(lines.len(), 4, "{s}");
        assert!(lines[1].ends_with("(previous line repeated 4 more times)"), "{s}");
        assert!(lines[2].ends_with("INFO  other") && lines[3].ends_with("INFO  other"));
    }

    #[test]
    fn the_bridge_keeps_warnings_and_drops_noise() {
        assert_eq!(bridge_level("gpui::window", log::Level::Warn), Some(Level::Warn));
        assert_eq!(bridge_level("wgpu_hal::vulkan", log::Level::Warn), None);
        assert_eq!(bridge_level("wgpu_core", log::Level::Error), Some(Level::Error));
        assert_eq!(bridge_level("gpui", log::Level::Info), None);
        assert_eq!(bridge_level("folio_llm::engine", log::Level::Info), Some(Level::Info));
    }

    #[test]
    fn the_log_rotates_at_its_cap_and_keeps_its_files() {
        let d = tempfile::TempDir::new().unwrap();
        let mut f = LogFile::open(d.path()).unwrap();
        let line = "x".repeat(4000);
        let per_file = (MAX_BYTES / 4001) as usize;
        for i in 0..per_file * (FILES + 2) {
            f.write_line(&format!("{i:06}{line}"));
        }
        let files: Vec<_> = std::fs::read_dir(d.path()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(files.len(), FILES, "{files:?}");
        for i in 0..FILES {
            let p = if i == 0 { d.path().join(FILE_NAME) } else { d.path().join(format!("{FILE_NAME}.{i}")) };
            assert!(std::fs::metadata(&p).unwrap().len() <= MAX_BYTES, "{p:?} over the cap");
        }
        assert!(size_of(d.path()) <= MAX_BYTES * FILES as u64);
        // The tail is the newest lines, in order, across the rotation boundary.
        let tail = tail_of(d.path(), 3);
        let last = per_file * (FILES + 2) - 1;
        assert_eq!(tail.iter().map(|l| l[..6].to_string()).collect::<Vec<_>>(), [format!("{:06}", last - 2), format!("{:06}", last - 1), format!("{last:06}")]);
        // A fresh file after rotation still reads the older one for a longer tail.
        let mut g = LogFile::open(d.path()).unwrap();
        g.rotate();
        g.write_line("nuevo");
        let t = tail_of(d.path(), 2);
        assert_eq!(t.len(), 2);
        assert_eq!(t[1], "nuevo");
    }

    #[test]
    fn stamps_are_utc_iso() {
        assert_eq!(utc_stamp(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(utc_stamp(1_765_450_861_123), "2025-12-11T11:01:01.123Z");
    }
}
