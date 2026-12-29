//! What the person chose for the assistant of this computer, and what it has to remember between two times: the timers and
//! by what somebody is written to from here. `<data>/assist.json`, of this computer only.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use folio_hands::Speed;
use gpui::{App, Global};
use serde_json::{Value, json};

use super::brain::By;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Aloud {
    #[default]
    Spoken,
    Always,
    Never,
}

/// To whom «Oye Quill» answers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Whose {
    /// To anybody: the person has not said yet.
    #[default]
    Unasked,
    Any,
    /// To the voice it learnt (`ear::voice`).
    Mine,
}

/// A timer or an alarm that has not sounded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bell {
    pub id: u64,
    /// Unix milliseconds.
    pub at: i64,
    pub alarm: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Likes {
    pub on: bool,
    /// «Oye Quill».
    pub oye: bool,
    pub whose: Whose,
    /// What is said after «Oye Quill» may go to who answers: it was said once.
    pub oye_sends: bool,
    /// The microphone it hears with, by its name; empty: the system's. Not that of Reuniones.
    pub mic: String,
    /// Under the menu bar, at the right; if not, at the bottom.
    pub top: bool,
    pub aloud: Aloud,
    pub voice: Option<String>,
    pub speed: Speed,
    pub goes_on: bool,
    pub sounds: bool,
    pub by_saying: bool,
    /// All the notebooks are asked, or only the open one.
    pub all: bool,
    /// Its shortcut was offered once.
    pub offered: bool,
    pub here: BTreeMap<String, By>,
    pub bells: Vec<Bell>,
}

impl Default for Likes {
    fn default() -> Self {
        Self {
            on: true,
            oye: false,
            whose: Whose::default(),
            oye_sends: false,
            mic: String::new(),
            top: cfg!(target_os = "macos"),
            aloud: Aloud::default(),
            voice: None,
            speed: Speed::Normal,
            goes_on: true,
            sounds: true,
            by_saying: true,
            all: true,
            offered: false,
            here: BTreeMap::new(),
            bells: Vec::new(),
        }
    }
}

impl Likes {
    fn to_json(&self) -> Value {
        json!({
            "on": self.on,
            "oye": self.oye,
            "whose": match self.whose { Whose::Unasked => None, Whose::Any => Some("any"), Whose::Mine => Some("mine") },
            "oyeSends": self.oye_sends,
            "mic": self.mic,
            "top": self.top,
            "aloud": match self.aloud { Aloud::Spoken => "spoken", Aloud::Always => "always", Aloud::Never => "never" },
            "voice": self.voice,
            "speed": match self.speed { Speed::Slow => "slow", Speed::Normal => "normal", Speed::Fast => "fast" },
            "goesOn": self.goes_on,
            "sounds": self.sounds,
            "bySaying": self.by_saying,
            "allNotebooks": self.all,
            "offered": self.offered,
            "writeBy": self.here.iter().map(|(k, b)| (k.clone(), Value::from(b.id()))).collect::<serde_json::Map<_, _>>(),
            "bells": self.bells.iter().map(|b| json!({ "id": b.id, "at": b.at, "alarm": b.alarm })).collect::<Vec<_>>(),
        })
    }

    fn from_json(v: &Value) -> Self {
        let d = Self::default();
        let on = |k: &str, d: bool| v[k].as_bool().unwrap_or(d);
        Self {
            on: on("on", d.on),
            oye: on("oye", d.oye),
            whose: match v["whose"].as_str() {
                Some("any") => Whose::Any,
                Some("mine") => Whose::Mine,
                _ => Whose::Unasked,
            },
            oye_sends: on("oyeSends", d.oye_sends),
            mic: v["mic"].as_str().unwrap_or_default().to_string(),
            top: on("top", d.top),
            aloud: match v["aloud"].as_str() {
                Some("always") => Aloud::Always,
                Some("never") => Aloud::Never,
                _ => Aloud::Spoken,
            },
            voice: v["voice"].as_str().map(str::to_string),
            speed: match v["speed"].as_str() {
                Some("slow") => Speed::Slow,
                Some("fast") => Speed::Fast,
                _ => Speed::Normal,
            },
            goes_on: on("goesOn", d.goes_on),
            sounds: on("sounds", d.sounds),
            by_saying: on("bySaying", d.by_saying),
            all: on("allNotebooks", d.all),
            offered: on("offered", d.offered),
            here: v["writeBy"].as_object().into_iter().flatten().filter_map(|(k, b)| Some((k.clone(), By::from_id(b.as_str()?)?))).collect(),
            bells: v["bells"].as_array().into_iter().flatten().filter_map(|b| Some(Bell { id: b["id"].as_u64()?, at: b["at"].as_i64()?, alarm: b["alarm"].as_bool()? })).collect(),
        }
    }
}

/// `Likes::on`, for the menus.
pub static ON: AtomicBool = AtomicBool::new(false);

struct Held {
    likes: Likes,
    file: Option<PathBuf>,
}
impl Global for Held {}

pub fn load(cx: &mut App) {
    let file = crate::meeting_prefs::dir(cx).or_else(|| crate::paths::data_dir().ok()).map(|d| d.join("assist.json"));
    let likes = file.as_ref().and_then(|f| std::fs::read(f).ok()).and_then(|b| serde_json::from_slice(&b).ok()).map_or_else(Likes::default, |v: Value| Likes::from_json(&v));
    ON.store(likes.on, Ordering::Relaxed);
    cx.set_global(Held { likes, file });
}

pub fn get(cx: &App) -> Likes {
    cx.try_global::<Held>().map(|h| h.likes.clone()).unwrap_or_default()
}

pub fn change(cx: &mut App, f: impl FnOnce(&mut Likes)) {
    let Some(h) = cx.try_global::<Held>() else { return };
    let (mut likes, file) = (h.likes.clone(), h.file.clone());
    f(&mut likes);
    if let Some(p) = &file
        && let Err(e) = write(p, &likes)
    {
        crate::diag::warn("assistant: could not save its settings", &[("error", crate::diag::err(&e))]);
    }
    ON.store(likes.on, Ordering::Relaxed);
    cx.set_global(Held { likes, file });
    cx.refresh_windows();
}

/// Whole, or as it was: a timer is not lost because the computer went off meanwhile.
fn write(p: &std::path::Path, l: &Likes) -> std::io::Result<()> {
    let tmp = p.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(&l.to_json())?)?;
    std::fs::rename(&tmp, p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_comes_back_as_it_was() {
        let l = Likes {
            oye: true,
            whose: Whose::Mine,
            oye_sends: true,
            mic: "Yeti".into(),
            aloud: Aloud::Always,
            voice: Some("v".into()),
            speed: Speed::Fast,
            by_saying: false,
            all: false,
            offered: true,
            here: [("ana".to_string(), By::Mail)].into(),
            bells: vec![Bell { id: 3, at: 1_700_000_000_000, alarm: true }],
            ..Default::default()
        };
        assert_eq!(Likes::from_json(&l.to_json()), l);
        assert_eq!(Likes::from_json(&json!({ "aloud": 3, "bells": [1], "writeBy": { "a": "sms" } })), Likes::default());
        // a file of before
        assert_eq!(Likes::from_json(&json!({ "oye": true })), Likes { oye: true, ..Default::default() });
        assert!(!Likes::default().oye, "nobody is listened to without having asked for it");
    }
}
