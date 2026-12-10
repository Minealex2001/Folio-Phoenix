//! Preferences of the Meetings area: how long audio is kept, the devices and language chosen,
//! and how the floating window behaves. Kept in `meetings.json` next to the app settings.

use std::path::{Path, PathBuf};

use gpui::{App, Global};
use serde_json::{Value, json};

/// How long the audio of a meeting is kept (the transcript always stays).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Retention {
    Always,
    Year,
    Days90,
    Days30,
    /// Delete the audio once the summary exists.
    AfterSummary,
}

impl Retention {
    pub const ALL: [Retention; 5] = [Self::Always, Self::Year, Self::Days90, Self::Days30, Self::AfterSummary];

    pub fn label(self) -> &'static str {
        match self {
            Self::Always => "Siempre",
            Self::Year => "1 año",
            Self::Days90 => "90 días",
            Self::Days30 => "30 días",
            Self::AfterSummary => "Al resumir",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Always => "always",
            Self::Year => "year",
            Self::Days90 => "days90",
            Self::Days30 => "days30",
            Self::AfterSummary => "afterSummary",
        }
    }

    fn from_key(k: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|r| r.key() == k)
    }

    /// Days the audio is kept; `None` = not deleted by age (Always, and AfterSummary until Quill exists).
    pub fn keep_days(self) -> Option<i64> {
        match self {
            Self::Year => Some(365),
            Self::Days90 => Some(90),
            Self::Days30 => Some(30),
            Self::Always | Self::AfterSummary => None,
        }
    }

    /// What the rule does, in the sentence under the control.
    pub fn explain(self) -> &'static str {
        match self {
            Self::Always => "El audio no se borra nunca. La transcripción tampoco.",
            Self::Year => "Se borra el audio de más de un año y se conserva la transcripción.",
            Self::Days90 => "Se borra el audio de más de 90 días y se conserva la transcripción.",
            Self::Days30 => "Se borra el audio de más de 30 días y se conserva la transcripción.",
            Self::AfterSummary => "Se borra el audio cuando Quill escribe el resumen. Hasta que Quill esté disponible, nunca se borra.",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MeetingPrefs {
    pub retention: Retention,
    /// Let the engine choose the transcription model for this computer.
    pub auto_model: bool,
    /// The model picked by hand (`folio_meeting::models` id), used when `auto_model` is off.
    pub model: String,
    /// Empty = the system default.
    pub mic: String,
    pub system: String,
    /// `auto` or an ISO code.
    pub language: String,
    /// Open the floating window by itself when Folio loses focus during a recording.
    pub popup_on_blur: bool,
    pub popup_collapsed: bool,
    pub popup_on_top: bool,
    /// Playback volume, 0..=100, and whether it is muted (the level is kept while muted).
    pub volume: u8,
    pub muted: bool,
    /// Name the voices of the system track «Hablante 1..N» when a recording stops (needs its models).
    pub speakers: bool,
}

impl Default for MeetingPrefs {
    fn default() -> Self {
        Self {
            retention: Retention::Always,
            auto_model: true,
            model: String::new(),
            mic: String::new(),
            system: String::new(),
            language: "auto".into(),
            popup_on_blur: true,
            popup_collapsed: true,
            popup_on_top: true,
            volume: 100,
            muted: false,
            speakers: true,
        }
    }
}

impl MeetingPrefs {
    pub fn to_json(&self) -> Value {
        json!({
            "retention": self.retention.key(),
            "autoModel": self.auto_model,
            "model": self.model,
            "mic": self.mic,
            "system": self.system,
            "language": self.language,
            "popupOnBlur": self.popup_on_blur,
            "popupCollapsed": self.popup_collapsed,
            "popupOnTop": self.popup_on_top,
            "volume": self.volume,
            "muted": self.muted,
            "speakers": self.speakers,
        })
    }

    /// Lenient: missing or unknown fields keep their defaults.
    pub fn from_json(v: &Value) -> Self {
        let d = Self::default();
        let b = |k: &str, def: bool| v.get(k).and_then(Value::as_bool).unwrap_or(def);
        let s = |k: &str, def: &str| v.get(k).and_then(Value::as_str).unwrap_or(def).to_string();
        Self {
            retention: v.get("retention").and_then(Value::as_str).and_then(Retention::from_key).unwrap_or(d.retention),
            auto_model: b("autoModel", d.auto_model),
            model: s("model", ""),
            mic: s("mic", ""),
            system: s("system", ""),
            language: s("language", "auto"),
            popup_on_blur: b("popupOnBlur", d.popup_on_blur),
            popup_collapsed: b("popupCollapsed", d.popup_collapsed),
            popup_on_top: b("popupOnTop", d.popup_on_top),
            volume: v.get("volume").and_then(Value::as_u64).map(|n| n.min(100) as u8).unwrap_or(d.volume),
            muted: b("muted", d.muted),
            speakers: b("speakers", d.speakers),
        }
    }

    fn path(dir: &Path) -> PathBuf {
        dir.join("meetings.json")
    }

    pub fn load(dir: &Path) -> Self {
        std::fs::read(Self::path(dir)).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).map(|v| Self::from_json(&v)).unwrap_or_default()
    }

    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        let tmp = dir.join("meetings.json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(&self.to_json())?)?;
        std::fs::rename(&tmp, Self::path(dir))
    }
}

/// The preferences in force and where they are saved.
pub struct MeetingPrefsGlobal {
    pub prefs: MeetingPrefs,
    pub dir: Option<PathBuf>,
}

impl Global for MeetingPrefsGlobal {}

/// Load the preferences from `dir` (once, when the app starts).
pub fn init(dir: Option<PathBuf>, cx: &mut App) {
    let prefs = dir.as_deref().map(MeetingPrefs::load).unwrap_or_default();
    cx.set_global(MeetingPrefsGlobal { prefs, dir });
}

/// The current preferences (defaults when `init` was not called).
pub fn get(cx: &App) -> MeetingPrefs {
    cx.try_global::<MeetingPrefsGlobal>().map(|g| g.prefs.clone()).unwrap_or_default()
}

/// The engine's part of the preferences.
pub fn choice(cx: &App) -> crate::engine::EngineChoice {
    let p = get(cx);
    crate::engine::EngineChoice { auto_model: p.auto_model, model: p.model, mic: p.mic, system: p.system, speakers: p.speakers }
}

/// Where the preferences are kept: the app's data folder.
pub fn dir(cx: &App) -> Option<PathBuf> {
    cx.try_global::<MeetingPrefsGlobal>().and_then(|g| g.dir.clone())
}

/// Change the preferences and save them.
pub fn update(cx: &mut App, f: impl FnOnce(&mut MeetingPrefs)) {
    let (prefs, dir) = match cx.try_global::<MeetingPrefsGlobal>() {
        Some(g) => (g.prefs.clone(), g.dir.clone()),
        None => (MeetingPrefs::default(), None),
    };
    let mut prefs = prefs;
    f(&mut prefs);
    if let Some(d) = &dir
        && let Err(e) = prefs.save(d)
    {
        eprintln!("[folio] could not save the meetings settings: {e}");
    }
    cx.set_global(MeetingPrefsGlobal { prefs, dir });
    cx.refresh_windows();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_the_owners_decisions() {
        let d = MeetingPrefs::default();
        assert_eq!(d.retention, Retention::Always, "audio is kept always by default");
        assert!(d.popup_on_blur && d.popup_collapsed, "the popup opens by itself, collapsed");
        assert!(d.speakers, "voices are separated once the models are downloaded");
    }

    #[test]
    fn round_trips_and_ignores_junk() {
        let p = MeetingPrefs { retention: Retention::Days30, model: "base-q8_0".into(), mic: "USB".into(), popup_on_top: false, volume: 35, muted: true, speakers: false, ..Default::default() };
        assert_eq!(MeetingPrefs::from_json(&p.to_json()), p);
        let odd = MeetingPrefs::from_json(&json!({"retention": "forever", "popupOnBlur": "yes"}));
        assert_eq!(odd, MeetingPrefs::default());
        let dir = tempfile::tempdir().unwrap();
        p.save(dir.path()).unwrap();
        assert_eq!(MeetingPrefs::load(dir.path()), p);
        assert_eq!(MeetingPrefs::load(&dir.path().join("none")), MeetingPrefs::default());
    }
}
