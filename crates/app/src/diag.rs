//! Folio's own log: one file in the app's data folder (`<datos>/logs/folio.log`, never inside a notebook),
//! written from this module only, with levels and a size cap (three files of at most [`MAX_BYTES`]).
//!
//! Privacy by construction:
//! * an entry is an event name known at compile time (`&'static str`) plus fields whose values are numbers,
//!   switches, words known at compile time or paths; there is no way to log a runtime string such as a
//!   page title or a note;
//! * every line, and every free text that does reach a crash report (a panic message, a backtrace), goes
//!   through [`scrub`]: the home folder becomes `~`, the user name `<usuario>`, the names of notebooks and
//!   pages the app registered with [`forget`] become `«privado»`, and whatever was quoted (`"…"`, how Rust
//!   prints a string value) is replaced by `"…"`.
//!
//! Lines carry UTC times so the panic hook never asks the system for the time zone.

use std::collections::BTreeSet;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

/// One log file grows to this size; then it becomes `folio.log.1` (and `.1` becomes `.2`).
pub const MAX_BYTES: u64 = 512 * 1024;
/// `folio.log`, `folio.log.1`, `folio.log.2`.
pub const FILES: usize = 3;
pub const FILE_NAME: &str = "folio.log";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Error,
    Warn,
    Info,
}

impl Level {
    fn tag(self) -> &'static str {
        match self {
            Level::Error => "ERROR",
            Level::Warn => "WARN ",
            Level::Info => "INFO ",
        }
    }
}

/// A field value: nothing here can carry a note, a title or a name typed by the user.
#[derive(Clone, Debug)]
pub enum Value {
    Num(i64),
    Bool(bool),
    /// A word known when Folio was compiled (a kind, a state, a system name).
    Word(&'static str),
    /// A path: scrubbed like everything else (home folder, registered names).
    Path(PathBuf),
}

impl From<i64> for Value {
    fn from(v: i64) -> Self {
        Value::Num(v)
    }
}
impl From<u64> for Value {
    fn from(v: u64) -> Self {
        Value::Num(v.min(i64::MAX as u64) as i64)
    }
}
impl From<usize> for Value {
    fn from(v: usize) -> Self {
        Value::Num(v.min(i64::MAX as usize) as i64)
    }
}
impl From<u32> for Value {
    fn from(v: u32) -> Self {
        Value::Num(v as i64)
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

// ------------------------------------------------------------------------------------------- scrubbing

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
            s = replace_all(&s, n, "«privado»", true);
        }
        if let Some(u) = &self.user {
            s = replace_word(&s, u, "<usuario>", self.ignore_case);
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
/// wherever they show up, even inside a path or a panic message.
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

// ------------------------------------------------------------------------------------------ the file

struct LogFile {
    dir: PathBuf,
    file: File,
    size: u64,
}

impl LogFile {
    fn open(dir: &Path) -> std::io::Result<Self> {
        std::fs::create_dir_all(dir)?;
        let file = OpenOptions::new().create(true).append(true).open(dir.join(FILE_NAME))?;
        let size = file.metadata().map(|m| m.len()).unwrap_or(0);
        Ok(Self { dir: dir.to_path_buf(), file, size })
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

/// `YYYY-MM-DDTHH:MM:SS.mmmZ`.
pub fn utc_stamp(ms: i64) -> String {
    let days = ms.div_euclid(86_400_000);
    let rem = ms.rem_euclid(86_400_000);
    let (y, m, d) = folio_store::queries::civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z", rem / 3_600_000, rem / 60_000 % 60, rem / 1000 % 60, rem % 1000)
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// The line as written (without the time), already scrubbed.
pub fn format_line(level: Level, event: &'static str, fields: &[(&'static str, Value)]) -> String {
    let mut s = format!("{} {event}", level.tag());
    for (k, v) in fields {
        let v = match v {
            Value::Num(n) => n.to_string(),
            Value::Bool(b) => b.to_string(),
            Value::Word(w) => (*w).to_string(),
            Value::Path(p) => p.to_string_lossy().into_owned(),
        };
        s.push_str(&format!(" {k}={v}"));
    }
    scrub(&s).replace('\n', " ")
}

/// Write an entry. Never panics and never blocks for long: a log that cannot be written is skipped.
pub fn log(level: Level, event: &'static str, fields: &[(&'static str, Value)]) {
    let line = format!("{} {}", utc_stamp(now_ms()), format_line(level, event, fields));
    if let Ok(mut l) = log_file().try_lock().or_else(|_| log_file().lock()) {
        if let Some(f) = l.as_mut() {
            f.write_line(&line);
        }
    }
}

/// Like [`log`] for the panic hook: gives up instead of waiting if the log is busy (the panic may have
/// happened while this very thread held it).
pub fn log_now(level: Level, event: &'static str, fields: &[(&'static str, Value)]) {
    let line = format!("{} {}", utc_stamp(now_ms()), format_line(level, event, fields));
    if let Ok(mut l) = log_file().try_lock() {
        if let Some(f) = l.as_mut() {
            f.write_line(&line);
        }
    }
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

/// The last `n` lines of the log (the current file and, if it is short, the one before), scrubbed again
/// in case a name was registered after they were written.
pub fn tail_of(dir: &Path, n: usize) -> Vec<String> {
    let read = |p: PathBuf| -> String {
        let Ok(mut f) = File::open(p) else { return String::new() };
        // Only the end of the file: a few hundred lines are never more than this.
        let len = f.metadata().map(|m| m.len()).unwrap_or(0);
        let from = len.saturating_sub(64 * 1024);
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

/// [`tail_of`] the log in use, without waiting for it (the panic hook calls this).
pub fn tail(n: usize) -> Vec<String> {
    let dir = match log_file().try_lock() {
        Ok(l) => l.as_ref().map(|l| l.dir.clone()),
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
        assert_eq!(out, "open ~/.local/share/Folio2/notebooks/x.db as <usuario>, mariana stays");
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
        assert_eq!(out, "saving «privado» then «privado»; also «privado»");
        let out = s.scrub(r#"called `Result::unwrap()` on an `Err` value: Custom { kind: Other, error: "mi contraseña es \"x\" 1234" }"#, &private);
        assert_eq!(out, r#"called `Result::unwrap()` on an `Err` value: Custom { kind: Other, error: "…" }"#);
        assert_eq!(s.scrub("cut \"value without end\nnext line", &private), "cut \"…\nnext line");
        // Short names are not replaced (they would mangle everything).
        assert_eq!(s.scrub("a b", &names(&["a"])), "a b");
    }

    #[test]
    fn a_line_can_only_carry_numbers_words_and_scrubbed_paths() {
        forget(["Libreta secreta"]);
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("/home/x"));
        let p = home.join("Documentos").join("Libreta secreta.foliobackup");
        let line = format_line(Level::Info, "copia hecha", &[("bytes", 120usize.into()), ("cifrada", true.into()), ("ruta", p.as_path().into()), ("tipo", "auto".into())]);
        assert!(line.starts_with("INFO  copia hecha bytes=120 cifrada=true ruta="), "{line}");
        assert!(!line.contains("Libreta secreta"), "{line}");
        if dirs::home_dir().is_some() {
            assert!(!line.contains(&*home.to_string_lossy()), "{line}");
            assert!(line.contains("~"), "{line}");
        }
        assert!(line.ends_with("tipo=auto"));
    }

    #[test]
    fn the_log_rotates_at_its_cap_and_keeps_three_files() {
        let d = tempfile::TempDir::new().unwrap();
        let mut f = LogFile::open(d.path()).unwrap();
        let line = "x".repeat(1000);
        let per_file = (MAX_BYTES / 1001) as usize;
        for i in 0..per_file * 5 {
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
        let last = per_file * 5 - 1;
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
