//! How the backups of a notebook are made: how often, how many are kept and how the last ones went, in a file next to
//! it (`backups.json`), and how all that is said. For the desktop and the phone.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::backup::{BackupError, Manifest};

/// Bounds of the interval between automatic backups, in minutes (5 minutes to 30 days).
pub const MIN_EVERY: u32 = 5;
pub const MAX_EVERY: u32 = 30 * 1440;
pub const DEFAULT_EVERY: u32 = 1440;
pub const DEFAULT_KEEP: u32 = 10;
pub const MAX_KEEP: u32 = 99;
/// Units of the interval field: label and minutes.
/// The units of the interval field: (Spanish name, kept for old callers; use [`unit_label`], minutes in one).
pub const UNITS: [(&str, u32); 3] = [("minutos", 1), ("horas", 60), ("días", 1440)];

/// The name of unit `i` of [`UNITS`] in the interface language.
pub fn unit_label(i: usize) -> &'static str {
    match i {
        0 => folio_i18n::tr_static!("data-backup-unit-minutes"),
        1 => folio_i18n::tr_static!("data-backup-unit-hours"),
        _ => folio_i18n::tr_static!("data-backup-unit-days"),
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct LastBackup {
    pub ms: i64,
    pub size: u64,
    pub path: PathBuf,
    pub marker: i64,
}

/// Backup settings of one notebook, kept next to it (`<notebook folder>/backups.json`), not inside it.
#[derive(Clone, Debug, PartialEq)]
pub struct BackupPrefs {
    pub enabled: bool,
    pub every_minutes: u32,
    /// None: the default folder.
    pub folder: Option<PathBuf>,
    pub keep: u32,
    pub last: Option<LastBackup>,
    /// When and why the last attempt failed, and whether it was an automatic one.
    pub last_error: Option<(i64, String, bool)>,
    /// The last one sent to Folio Cloud from here: when, and the notebook's change marker.
    pub cloud_last: Option<(i64, i64)>,
    /// Why the last one could not be sent, if none was sent since.
    pub cloud_error: Option<String>,
    /// Also on the server or NAS of this computer, if there is one (`far.rs`).
    pub far: bool,
    pub far_last: Option<(i64, i64)>,
    pub far_error: Option<String>,
}

impl Default for BackupPrefs {
    fn default() -> Self {
        Self { enabled: true, every_minutes: DEFAULT_EVERY, folder: None, keep: DEFAULT_KEEP, last: None, last_error: None, cloud_last: None, cloud_error: None, far: true, far_last: None, far_error: None }
    }
}

impl BackupPrefs {
    pub fn to_json(&self) -> Value {
        json!({
            "enabled": self.enabled,
            "everyMinutes": self.every_minutes,
            "folder": self.folder.as_ref().map(|p| p.to_string_lossy().into_owned()),
            "keep": self.keep,
            "last": self.last.as_ref().map(|l| json!({"ms": l.ms, "size": l.size, "path": l.path.to_string_lossy(), "marker": l.marker})),
            "lastError": self.last_error.as_ref().map(|(ms, m, auto)| json!({"ms": ms, "message": m, "auto": auto})),
            "cloudLast": self.cloud_last,
            "cloudError": self.cloud_error,
            "far": self.far,
            "farLast": self.far_last,
            "farError": self.far_error,
        })
    }

    /// Lenient: missing or odd fields keep their defaults; numbers are clamped to the allowed range.
    pub fn from_json(v: &Value) -> Self {
        let d = Self::default();
        let last = v.get("last").filter(|l| l.is_object()).and_then(|l| {
            Some(LastBackup {
                ms: l.get("ms")?.as_i64()?,
                size: l.get("size")?.as_u64()?,
                path: PathBuf::from(l.get("path")?.as_str()?),
                marker: l.get("marker").and_then(Value::as_i64).unwrap_or(0),
            })
        });
        let last_error = v.get("lastError").filter(|l| l.is_object()).and_then(|l| {
            Some((l.get("ms")?.as_i64()?, l.get("message")?.as_str()?.to_string(), l.get("auto").and_then(Value::as_bool).unwrap_or(true)))
        });
        Self {
            enabled: v.get("enabled").and_then(Value::as_bool).unwrap_or(d.enabled),
            every_minutes: v.get("everyMinutes").and_then(Value::as_u64).map(|n| (n as u32).clamp(MIN_EVERY, MAX_EVERY)).unwrap_or(d.every_minutes),
            folder: v.get("folder").and_then(Value::as_str).filter(|s| !s.is_empty()).map(PathBuf::from),
            keep: v.get("keep").and_then(Value::as_u64).map(|n| (n as u32).clamp(1, MAX_KEEP)).unwrap_or(d.keep),
            last,
            last_error,
            cloud_last: v.get("cloudLast").and_then(|l| Some((l.get(0)?.as_i64()?, l.get(1)?.as_i64()?))),
            cloud_error: v.get("cloudError").and_then(Value::as_str).map(str::to_string),
            far: v.get("far").and_then(Value::as_bool).unwrap_or(d.far),
            far_last: v.get("farLast").and_then(|l| Some((l.get(0)?.as_i64()?, l.get(1)?.as_i64()?))),
            far_error: v.get("farError").and_then(Value::as_str).map(str::to_string),
        }
    }

    fn path(dir: &Path) -> PathBuf {
        dir.join("backups.json")
    }

    pub fn load(dir: &Path) -> Self {
        crate::fs::read(Self::path(dir)).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).map(|v| Self::from_json(&v)).unwrap_or_default()
    }

    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        let tmp = dir.join("backups.json.tmp");
        crate::fs::write(&tmp, serde_json::to_vec_pretty(&self.to_json())?)?;
        crate::fs::rename(&tmp, Self::path(dir))
    }

    /// The last attempt failed (no success since).
    pub fn failed(&self) -> bool {
        match (&self.last_error, &self.last) {
            (Some((e, ..)), Some(l)) => *e > l.ms,
            (Some(_), None) => true,
            _ => false,
        }
    }
}

/// An automatic backup is due: on, and either none yet, or the interval has passed AND something changed.
pub fn is_due(p: &BackupPrefs, now_ms: i64, marker: i64) -> bool {
    p.enabled
        && match &p.last {
            None => true,
            Some(l) => marker != l.marker && now_ms - l.ms >= p.every_minutes as i64 * 60_000,
        }
}

/// The interval as the field shows it: (number, unit index into [`UNITS`]).
pub fn split_every(minutes: u32) -> (u32, usize) {
    if minutes.is_multiple_of(1440) {
        (minutes / 1440, 2)
    } else if minutes.is_multiple_of(60) {
        (minutes / 60, 1)
    } else {
        (minutes, 0)
    }
}

/// Minutes for what the person typed, or the sentence that says what is allowed.
pub fn parse_every(text: &str, unit: usize) -> Result<u32, &'static str> {
    let n: u64 = text.trim().parse().map_err(|_| folio_i18n::tr_static!("data-backup-every-integer"))?;
    let m = n.saturating_mul(UNITS[unit.min(2)].1 as u64);
    if m < MIN_EVERY as u64 || m > MAX_EVERY as u64 {
        return Err(folio_i18n::tr_static!("data-backup-every-range"));
    }
    Ok(m as u32)
}

/// «cada día», «cada 6 horas», «cada 30 minutos».
pub fn every_label(minutes: u32) -> String {
    let (n, u) = split_every(minutes);
    let count = n as i64;
    match u {
        0 => folio_i18n::tr!("data-backup-every-minutes", count = count),
        1 => folio_i18n::tr!("data-backup-every-hours", count = count),
        _ => folio_i18n::tr!("data-backup-every-days", count = count),
    }
}

/// The same for the server or NAS.
pub fn far_due(p: &BackupPrefs, now_ms: i64, marker: i64) -> bool {
    p.far_last.is_none_or(|(ms, m)| m != marker && now_ms - ms >= p.every_minutes as i64 * 60_000)
}

/// Local `YYYY-MM-DD HH-MM-SS` (file names: no `:`).
pub fn file_stamp(ms: i64, offset_ms: i64) -> String {
    let local = ms + offset_ms;
    let (y, m, d) = crate::queries::civil_from_days(local.div_euclid(86_400_000));
    let s = local.rem_euclid(86_400_000) / 1000;
    format!("{y:04}-{m:02}-{d:02} {:02}-{:02}-{:02}", s / 3600, s / 60 % 60, s % 60)
}

/// «10 dic 2026, 14:30» in local time.
pub fn date_time_label(ms: i64, offset_ms: i64) -> String {
    let local = ms + offset_ms;
    let (y, m, d) = crate::queries::civil_from_days(local.div_euclid(86_400_000));
    let s = local.rem_euclid(86_400_000) / 1000;
    let month = folio_i18n::tr(&format!("common-month-short-{}", (m as usize).clamp(1, 12)));
    let time = format!("{:02}:{:02}", s / 3600, s / 60 % 60);
    folio_i18n::tr!("data-backup-datetime", day = d, month = month.as_str(), year = y, time = time.as_str())
}

/// «12,4 MB».
pub fn size_label(bytes: u64) -> String {
    let b = bytes as f64;
    let (v, u) = if b >= 1e9 { (b / 1e9, "GB") } else if b >= 1e6 { (b / 1e6, "MB") } else if b >= 1e3 { (b / 1e3, "kB") } else { (b, "bytes") };
    if u == "bytes" { folio_i18n::tr!("data-backup-size-bytes", count = bytes as i64) } else { format!("{} {u}", folio_i18n::decimal(v, 1)) }
}

/// The name of a restored notebook: «<nombre> (restaurada <fecha de la copia>)». The backup's date, not
/// today's: two copies restored the same day keep different names, and the name says which one it is.
pub fn restored_name(m: &Manifest, offset_ms: i64) -> String {
    folio_i18n::tr!("data-backup-restored-name", name = m.notebook_name.as_str(), date = date_time_label(m.created_ms, offset_ms).as_str())
}

/// A sentence for the person.
pub fn explain(e: &anyhow::Error) -> String {
    match e.downcast_ref::<BackupError>() {
        Some(b) => b.to_string(),
        None => format!("{e:#}"),
    }
}
