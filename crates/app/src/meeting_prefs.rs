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
            Self::Always => folio_i18n::tr_static!("meet-ret-always"),
            Self::Year => folio_i18n::tr_static!("meet-ret-year"),
            Self::Days90 => folio_i18n::tr_static!("meet-ret-90"),
            Self::Days30 => folio_i18n::tr_static!("meet-ret-30"),
            Self::AfterSummary => folio_i18n::tr_static!("meet-ret-after-summary"),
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

    /// Days the audio is kept; `None` = not deleted by age (Always; AfterSummary deletes it once Quill writes the
    /// summary, `quill/meeting.rs`).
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
            Self::Always => folio_i18n::tr_static!("meet-ret-always-explain"),
            Self::Year => folio_i18n::tr_static!("meet-ret-year-explain"),
            Self::Days90 => folio_i18n::tr_static!("meet-ret-90-explain"),
            Self::Days30 => folio_i18n::tr_static!("meet-ret-30-explain"),
            Self::AfterSummary => folio_i18n::tr_static!("meet-ret-after-summary-explain"),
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
    /// Playback jumps over silences of a second and a half or more (between turns).
    pub skip_silence: bool,
    /// Name the voices of the system track «Hablante 1..N» when a recording stops (needs its models).
    pub speakers: bool,
    /// «Voces conocidas» (`voices.rs`): name the speakers whose voice is saved in the notebook (on by default; with
    /// no saved voice it does nothing).
    pub voices_recognise: bool,
    /// «Ofrecer recordar una voz al nombrarla»: «Recordar esta voz» starts ticked (owner, 2026-12-16).
    pub voices_remember: bool,
    /// «Buscar primero entre los asistentes del evento».
    pub voices_attendees_first: bool,
    /// «Desde el calendario» (`cal_meet.rs`): the card and system notice when an event with a meeting
    /// link starts, and how many minutes before (0, 1, 5 or 10).
    pub cal_warn: bool,
    pub cal_warn_min: u32,
    /// Prepare the meeting's note this many minutes before (5, 10, 15 or 30).
    pub cal_prep: bool,
    pub cal_prep_min: u32,
    /// Ask whether to stop when the event's end passes during its recording (never stops by itself).
    pub cal_end_ask: bool,
    /// The meeting notes opened from the calendar go in a new tab (otherwise in the tab shown).
    pub cal_notes_new_tab: bool,
    /// «Grabar sin preguntar»: off by default; only for the calendars (ids) listed.
    pub cal_auto: bool,
    pub cal_auto_calendars: Vec<String>,
    /// «Subir el audio de las reuniones» to the person's other devices, of this notebook: off by default.
    pub upload_audio: bool,
    /// Quill Cloud transcribes what is recorded (chosen in the sheet). Only of this computer.
    pub far: bool,
    /// «Detectar llamadas» (`call_detect.rs`): on by default; Folio only looks at which program uses the
    /// microphone, and asks before recording.
    pub call_detect: bool,
    /// «No preguntar más»: the services (`call_detect::Service::id`) it never asks about.
    pub call_muted: Vec<String>,
}

/// The choices of «Avisar» and «Preparar las notas» (minutes before the start).
pub const WARN_MINS: [u32; 4] = [0, 1, 5, 10];
pub const PREP_MINS: [u32; 4] = [5, 10, 15, 30];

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
            skip_silence: false,
            speakers: true,
            voices_recognise: true,
            voices_remember: true,
            voices_attendees_first: true,
            cal_warn: true,
            cal_warn_min: 0,
            cal_prep: true,
            cal_prep_min: 5,
            cal_end_ask: true,
            cal_notes_new_tab: true,
            cal_auto: false,
            cal_auto_calendars: Vec::new(),
            upload_audio: false,
            far: false,
            call_detect: true,
            call_muted: Vec::new(),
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
            "skipSilence": self.skip_silence,
            "speakers": self.speakers,
            "voicesRecognise": self.voices_recognise,
            "voicesRemember": self.voices_remember,
            "voicesAttendeesFirst": self.voices_attendees_first,
            "calWarn": self.cal_warn,
            "calWarnMin": self.cal_warn_min,
            "calPrep": self.cal_prep,
            "calPrepMin": self.cal_prep_min,
            "calEndAsk": self.cal_end_ask,
            "calNotesNewTab": self.cal_notes_new_tab,
            "calAuto": self.cal_auto,
            "calAutoCalendars": self.cal_auto_calendars,
            "uploadAudio": self.upload_audio,
            "transcribeFar": self.far,
            "callDetect": self.call_detect,
            "callMuted": self.call_muted,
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
            skip_silence: b("skipSilence", d.skip_silence),
            speakers: b("speakers", d.speakers),
            voices_recognise: b("voicesRecognise", d.voices_recognise),
            voices_remember: b("voicesRemember", d.voices_remember),
            voices_attendees_first: b("voicesAttendeesFirst", d.voices_attendees_first),
            cal_warn: b("calWarn", d.cal_warn),
            cal_warn_min: v.get("calWarnMin").and_then(Value::as_u64).map(|n| n as u32).filter(|n| WARN_MINS.contains(n)).unwrap_or(d.cal_warn_min),
            cal_prep: b("calPrep", d.cal_prep),
            cal_prep_min: v.get("calPrepMin").and_then(Value::as_u64).map(|n| n as u32).filter(|n| PREP_MINS.contains(n)).unwrap_or(d.cal_prep_min),
            cal_end_ask: b("calEndAsk", d.cal_end_ask),
            cal_notes_new_tab: b("calNotesNewTab", d.cal_notes_new_tab),
            cal_auto: b("calAuto", d.cal_auto),
            cal_auto_calendars: v
                .get("calAutoCalendars")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
                .unwrap_or_default(),
            upload_audio: b("uploadAudio", d.upload_audio),
            far: b("transcribeFar", d.far),
            call_detect: b("callDetect", d.call_detect),
            call_muted: v.get("callMuted").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default(),
        }
    }

    fn path(dir: &Path) -> PathBuf {
        dir.join("meetings.json")
    }

    pub fn load(dir: &Path) -> Self {
        folio_store::fs::read(Self::path(dir)).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).map(|v| Self::from_json(&v)).unwrap_or_default()
    }

    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        folio_store::fs::create_dir_all(dir)?;
        let tmp = dir.join("meetings.json.tmp");
        // the notebook's own fields go to the notebook (notebook_prefs.rs)
        folio_store::fs::write(&tmp, serde_json::to_vec_pretty(&crate::notebook_prefs::for_file(self).to_json())?)?;
        folio_store::fs::rename(&tmp, Self::path(dir))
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
        crate::diag::warn("meetings: could not save meeting settings", &[("path", d.as_path().into()), ("error", crate::diag::err(&e))]);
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
        assert!(!d.upload_audio, "a recording stays where it was made unless the user says so");
        assert!(!d.cal_auto && d.cal_auto_calendars.is_empty(), "Folio never records without asking unless the user turns it on");
        assert!(d.cal_warn && d.cal_warn_min == 0 && d.cal_prep && d.cal_prep_min == 5 && d.cal_end_ask && d.cal_notes_new_tab);
        assert!(d.call_detect && d.call_muted.is_empty());
        assert!(d.voices_recognise && d.voices_remember && d.voices_attendees_first, "«Voces conocidas»: the owner's defaults (2026-12-16)");
    }

    #[test]
    fn round_trips_and_ignores_junk() {
        let p = MeetingPrefs {
            retention: Retention::Days30,
            model: "base-q8_0".into(),
            mic: "USB".into(),
            popup_on_top: false,
            volume: 35,
            muted: true,
            skip_silence: true,
            speakers: false,
            cal_warn_min: 10,
            cal_prep: false,
            cal_prep_min: 30,
            cal_auto: true,
            cal_auto_calendars: vec!["cal_a".into(), "src_b".into()],
            upload_audio: true,
            far: true,
            call_detect: false,
            call_muted: vec!["teams".into()],
            voices_recognise: false,
            voices_remember: false,
            voices_attendees_first: false,
            ..Default::default()
        };
        assert_eq!(MeetingPrefs::from_json(&p.to_json()), p);
        let odd = MeetingPrefs::from_json(&json!({"retention": "forever", "popupOnBlur": "yes", "calWarnMin": 7, "calPrepMin": 0}));
        assert_eq!(odd, MeetingPrefs::default());
        let dir = tempfile::tempdir().unwrap();
        p.save(dir.path()).unwrap();
        assert_eq!(MeetingPrefs::load(dir.path()), p);
        assert_eq!(MeetingPrefs::load(&dir.path().join("none")), MeetingPrefs::default());
    }
}
