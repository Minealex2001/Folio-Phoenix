//! The settings this person's devices share (`folio_sync::settings`; in the desktop, `crates/app/src/cloud/prefs_sync.rs`,
//! whose names and values these are). Of here go how Folio looks, what Quill answers with and may do, and the keys of its
//! providers; the bar and the gestures (`phone/…`) go among phones only. Gemini Nano stays on its phone.

use std::collections::{BTreeMap, BTreeSet};

use folio_cloud_proto::settings::{Doc, Said};
use folio_sync::settings::{self, First, Here, Kept, Mine, SECRET, Who};
use serde_json::Value;

use super::*;

pub(crate) const LOOK: &str = "look";
const AI: &str = "quill";
const KEYS: &str = "keys";
const LOOKS: [&str; 15] = [
    "app/appearance", "app/accent", "app/titleFont", "app/language", "app/homeHeader/scene", "app/homeHeader/tint", "app/homeHeader/motion", "app/homeLook", "app/homeWeather",
    "meet/retention", "meet/skipSilence", "meet/speakers", "meet/voicesRecognise", "meet/voicesRemember", "meet/voicesAttendeesFirst",
];

/// One of those the app keeps itself (`Likes.kt`), as JSON. Empty: as Folio comes.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Setting {
    pub key: String,
    pub value: String,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SettingSaid {
    /// In words, or the device's name when it has no short one.
    pub value: String,
    pub device: String,
    pub at_ms: i64,
}

/// The same setting, changed in two places.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SettingClash {
    pub key: String,
    pub name: String,
    pub now: SettingSaid,
    pub other: SettingSaid,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SettingsNow {
    pub on: bool,
    pub look: bool,
    pub quill: bool,
    pub keys: bool,
    /// How it goes, in a few words.
    pub text: String,
    /// The device whose settings the account has, while the person has to say whose are used here.
    pub ask: Option<String>,
    pub clashes: Vec<SettingClash>,
}

/// Whose settings this phone uses the first time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Whose {
    Account,
    Phone,
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

#[derive(Default)]
struct State {
    kept: Option<(Uuid, Kept)>,
    /// What the app keeps, once it has said.
    look: Option<BTreeMap<String, String>>,
    doc: Doc,
    text: String,
    ask: Option<String>,
    first: Option<First>,
    running: bool,
    again: bool,
}

#[derive(Default)]
pub(crate) struct Shared(Mutex<State>);

fn group(k: &str) -> &'static str {
    if k.starts_with(SECRET) {
        KEYS
    } else if k.starts_with("quill/") {
        AI
    } else {
        LOOK
    }
}

fn knows(k: &str, kept: &Kept) -> bool {
    let one = LOOKS.contains(&k)
        || k.starts_with("phone/")
        || k == "quill/active"
        || k == "quill/instructions"
        || k.starts_with("quill/connections/")
        || ["quill/permissions/", "quill/tasks/", "quill/usageLimits/", "quill/contextLevels/", "quill/externalMcp/", "quill/web/", "quill/cloud/", "quill/reach/"].iter().any(|p| k.starts_with(p))
        || k.strip_prefix(SECRET).is_some_and(|e| e.starts_with("quill/connection/") || e.starts_with("quill/web/"));
    let g = group(k);
    one && !kept.off.contains(g) && (g != KEYS || !kept.off.contains(AI))
}

fn file(me: &Inner) -> PathBuf {
    me.data.join("cloud").join("settings.json")
}

fn load(me: &Inner, account: Uuid) -> Kept {
    let read = || -> Option<Kept> {
        let v: Value = serde_json::from_slice(&std::fs::read(file(me)).ok()?).ok()?;
        (v["account"] == account.to_string()).then(|| serde_json::from_value(v["kept"].clone()).ok())?
    };
    read().unwrap_or_default()
}

fn save(me: &Inner, account: Uuid, kept: &Kept) {
    let (to, new) = (file(me), file(me).with_extension("tmp"));
    let r = std::fs::create_dir_all(me.data.join("cloud"))
        .and_then(|()| std::fs::write(&new, serde_json::json!({ "account": account, "kept": kept }).to_string()))
        .and_then(|()| std::fs::rename(&new, &to));
    if let Err(e) = r {
        folio_log::warn("phone: settings: could not note what is shared", &[("error", folio_log::err(&e))]);
    }
}

impl Inner {
    fn kept(&self, a: &Account) -> Kept {
        let mut s = lock(&self.settings.0);
        match &s.kept {
            Some((of, k)) if *of == a.account => k.clone(),
            _ => {
                let k = load(self, a.account);
                *s = State { kept: Some((a.account, k.clone())), look: s.look.take(), running: s.running, ..Default::default() };
                k
            }
        }
    }

    /// Change what is kept, whoever is at it.
    fn keep(&self, f: impl FnOnce(&mut Kept)) {
        let Some(a) = self.account() else { return };
        let mut k = self.kept(&a);
        f(&mut k);
        save(self, a.account, &k);
        lock(&self.settings.0).kept = Some((a.account, k));
    }

    /// One of the switches the app says, on unless it was turned off.
    pub(crate) fn on(&self, key: &str) -> bool {
        lock(&self.settings.0).look.as_ref().and_then(|l| l.get(key)).is_none_or(|v| v != "false")
    }

    fn settings_here(&self, look: &BTreeMap<String, String>, kept: &Kept) -> Here {
        let mut h: Here = look.iter().map(|(k, v)| (k.clone(), if v.is_empty() { Mine::Plain } else { Mine::Is(v.clone()) })).collect();
        quill::shared(self, &mut h);
        h.retain(|k, _| knows(k, kept));
        h
    }

    /// Bring them and take them, now or once the round that is going ends.
    pub(crate) fn settings_sync(self: &Arc<Self>) {
        let Some(a) = self.account() else { return };
        if !self.kept(&a).on {
            return;
        }
        {
            let mut s = lock(&self.settings.0);
            if s.look.is_none() {
                return;
            }
            if std::mem::replace(&mut s.running, true) {
                s.again = true;
                return;
            }
        }
        let me = self.clone();
        self.rt.spawn(async move {
            loop {
                let r = me.settings_turn(&a).await;
                let more = {
                    let mut s = lock(&me.settings.0);
                    s.text = match r {
                        Ok(text) => text,
                        Err(e) => {
                            folio_log::info("phone: settings: could not share them", &[("error", folio_log::err(&e))]);
                            s.again = false;
                            Problem::from(e).to_string()
                        }
                    };
                    let more = std::mem::take(&mut s.again) && me.account().is_some_and(|b| Arc::ptr_eq(&a, &b));
                    s.running = more;
                    more
                };
                me.listener.settings_state();
                if !more {
                    return;
                }
            }
        });
    }

    async fn settings_turn(self: &Arc<Self>, a: &Arc<Account>) -> Res<String> {
        let dig = |k: &str, v: &str| a.settings_digest(k, v);
        let who = Who { device: a.device.id(), name: &self.device };
        for _ in 0..6 {
            quill::one_each(self)?;
            let mut kept = self.kept(a);
            let look = lock(&self.settings.0).look.clone().unwrap_or_default();
            let here = self.settings_here(&look, &kept);
            if kept.stamp(&here, now_ms(), &dig) {
                let stamped = kept.clone();
                self.keep(|k| *k = stamped);
            }
            let Some((rev, doc)) = a.settings().await? else { return Ok(folio_i18n::tr!("cloud-prefs-old-server")) };
            if !kept.off.contains(AI) && quill::same_ones(self, &doc)? {
                continue;
            }
            // A phone that was never used has nothing of its own to say.
            let first = lock(&self.settings.0).first.unwrap_or(First::Ask);
            let begun = kept.begun.clone();
            let mut m = settings::merge(&kept, &here, &doc, &who, now_ms(), first, &|k| knows(k, &kept), &|k| begun.contains(group(k)), &dig);
            if m.ask {
                let whose = doc.items.values().map(|i| &i.now).max_by_key(|s| s.at_ms).map(|s| s.name.clone()).unwrap_or_default();
                lock(&self.settings.0).ask = Some(whose);
                return Ok(folio_i18n::tr!("cloud-prefs-asking"));
            }
            m.changed |= settings::tidy(&mut m.doc, "quill/connections/", "quill/connection/");
            if m.changed && a.put_settings(rev, &m.doc).await?.is_none() {
                continue;
            }
            // What changed here meanwhile is not written over: it goes in the next round.
            let look_now = lock(&self.settings.0).look.clone().unwrap_or_default();
            let now = self.settings_here(&look_now, &kept);
            let not: BTreeSet<String> = now.keys().chain(here.keys()).filter(|k| now.get(*k) != here.get(*k)).cloned().collect();
            let came: Vec<(String, String)> = m.apply.into_iter().filter(|(k, _)| !not.contains(k)).collect();
            if self.kept(a) != kept {
                continue;
            }
            quill::take(self, &came)?;
            let look: Vec<Setting> = came.iter().filter(|(k, _)| group(k) == LOOK).map(|(key, value)| Setting { key: key.clone(), value: value.clone() }).collect();
            {
                let mut s = lock(&self.settings.0);
                if let Some(l) = &mut s.look {
                    l.extend(look.iter().map(|s| (s.key.clone(), s.value.clone())));
                }
                s.doc = m.doc.clone();
                s.first = None;
                s.ask = None;
                s.again |= !not.is_empty();
            }
            let after = self.settings_here(&lock(&self.settings.0).look.clone().unwrap_or_default(), &kept);
            let shares = kept.clone();
            kept.note(&after, &m.doc, &|k| knows(k, &shares), &not, &dig);
            for g in [LOOK, AI, KEYS] {
                if !kept.off.contains(g) && (g != KEYS || !kept.off.contains(AI)) {
                    kept.begun.insert(g.into());
                }
            }
            self.keep(|k| *k = kept);
            if !look.is_empty() {
                self.listener.settings(look);
            }
            return Ok(folio_i18n::tr!("cloud-prefs-done"));
        }
        anyhow::bail!("the settings keep changing")
    }
}

fn words(k: &str, s: &Said) -> SettingSaid {
    SettingSaid { value: value_of(k, &s.v).unwrap_or_else(|| s.name.clone()), device: s.name.clone(), at_ms: s.at_ms }
}

fn text_of(v: &str) -> Option<String> {
    serde_json::from_str::<Value>(v).ok()?.as_str().map(str::to_string)
}

fn reach(v: &str) -> Option<folio_quill::reach::Reach> {
    folio_quill::reach::Reach::from_json(&serde_json::from_str(v).ok()?)
}

fn value_of(k: &str, v: &str) -> Option<String> {
    use folio_i18n::tr;
    let t = text_of(v);
    match (k, t.as_deref()) {
        ("app/appearance", Some("dark")) => Some(tr!("shell-settings-theme-dark")),
        ("app/appearance", Some("light")) => Some(tr!("shell-settings-theme-light")),
        ("app/appearance", Some("oled")) => Some(tr!("shell-settings-theme-oled")),
        ("app/appearance", _) => Some(tr!("shell-settings-theme-system")),
        ("app/accent", t) => Some(folio_i18n::tr(&format!("data-prefs-accent-{}", t.map_or("green", |t| if t.starts_with('#') { "own" } else { t })))),
        ("app/titleFont", t) => Some(if t == Some("sans") { "Sans" } else { "Serif" }.into()),
        ("app/language", t) => Some(t.and_then(folio_i18n::Lang::from_code).map_or_else(|| tr!("shell-settings-theme-system"), |l| l.native_name().to_string())),
        ("app/homeHeader/scene", t) => Some(folio_i18n::tr(&format!("ui-scene-{}", t.unwrap_or("hills")))),
        ("app/homeHeader/tint", t) => Some(folio_i18n::tr(&format!("ui-tint-{}", t.unwrap_or("accent")))),
        ("app/homeWeather", _) => folio_weather::WeatherPrefs::from_json(&serde_json::from_str(v).ok()?).place.map(|p| p.name),
        ("phone/homeParts", t) => t.map(crate::home::names),
        ("meet/retention", t) => Some(t.and_then(folio_core::meeting::Retention::from_key).unwrap_or_default().label().to_string()),
        (k, _) if k.starts_with("quill/reach/") => reach(v).map(|r| r.via.label()),
        ("quill/active", _) => Some(serde_json::from_str::<Value>(v).ok()?["model"].as_str()?.to_string()),
        _ if v == "true" => Some(tr!("common-yes")),
        _ if v == "false" => Some(tr!("common-no")),
        _ => None,
    }
}

fn name_of(k: &str, v: &str) -> String {
    use folio_i18n::tr;
    match k {
        "app/appearance" => tr!("shell-settings-theme"),
        "app/accent" => tr!("shell-settings-accent"),
        "app/titleFont" => tr!("shell-settings-title-font"),
        "app/language" => tr!("language-title"),
        "app/homeWeather" => tr!("shell-home-part-weather"),
        "app/homeLook" | "phone/homeParts" => tr!("shell-home-arrange"),
        _ if k.starts_with("app/homeHeader/") => tr!("shell-settings-home-header"),
        "meet/retention" => tr!("meet-settings-keep-audio"),
        "meet/skipSilence" => tr!("meet-page-skip"),
        "meet/speakers" => tr!("meet-settings-split-speakers"),
        "meet/voicesRecognise" => tr!("meet-voices-recognise"),
        "meet/voicesRemember" => tr!("meet-voices-offer"),
        "meet/voicesAttendeesFirst" => tr!("meet-voices-attendees"),
        "quill/instructions" => tr!("quillset-set-own"),
        "quill/active" => tr!("cloud-prefs-model"),
        "quill/cloud/eu" => tr!("quillset-cloud-eu"),
        _ if k.starts_with("quill/tasks/") => tr!("cloud-prefs-model"),
        _ if k.starts_with("quill/web/") => tr!("cloud-prefs-web"),
        _ if k.starts_with("quill/reach/") => reach(v).map_or_else(|| tr!("cloud-prefs-one"), |r| r.name),
        "phone/tools" => tr!("cloud-prefs-phone-bar"),
        "phone/pull" => tr!("shell-phone-pull"),
        _ if k.starts_with("quill/permissions/") => k.rsplit('/').next().and_then(folio_quill::tools::Action::from_id).map_or_else(|| tr!("cloud-prefs-permission"), |a| a.label().to_string()),
        _ if k.starts_with("quill/connections/") => {
            let p = serde_json::from_str::<Value>(v).ok().and_then(|v| Some(folio_llm::ProviderKind::from_id(v["provider"].as_str()?)?.label().to_string()));
            p.unwrap_or_else(|| tr!("cloud-prefs-connection"))
        }
        _ if k.starts_with("quill/externalMcp/") => serde_json::from_str::<Value>(v).ok().and_then(|v| Some(v["name"].as_str()?.to_string())).unwrap_or_else(|| tr!("cloud-prefs-connection")),
        _ if k.starts_with(SECRET) => tr!("cloud-prefs-key"),
        _ => tr!("cloud-prefs-one"),
    }
}

#[uniffi::export]
impl Folio {
    /// What the app keeps itself, as it is now: at the start and whenever it changes.
    pub fn settings_say(&self, all: Vec<Setting>) {
        lock(&self.0.settings.0).look = Some(all.into_iter().map(|s| (s.key, s.value)).collect());
        self.0.settings_sync();
    }

    /// `None`: there is no account.
    pub fn settings_now(&self) -> Option<SettingsNow> {
        let a = self.0.account()?;
        let k = self.0.kept(&a);
        let s = lock(&self.0.settings.0);
        let clashes = if k.on && s.ask.is_none() {
            let one = |(key, i): (&String, &folio_cloud_proto::settings::Item)| {
                let other = i.other.as_ref()?;
                Some(SettingClash { key: key.clone(), name: name_of(key, if i.now.v.is_empty() { &other.v } else { &i.now.v }), now: words(key, &i.now), other: words(key, other) })
            };
            s.doc.items.iter().filter(|(key, _)| knows(key, &k)).filter_map(one).collect()
        } else {
            Vec::new()
        };
        let text = if !k.on {
            folio_i18n::tr!("cloud-prefs-off")
        } else if s.text.is_empty() {
            folio_i18n::tr!("cloud-prefs-waiting")
        } else {
            s.text.clone()
        };
        let on = |g: &str| !k.off.contains(g);
        Some(SettingsNow { on: k.on, look: on(LOOK), quill: on(AI), keys: on(KEYS) && on(AI), text, ask: s.ask.clone().filter(|_| k.on), clashes })
    }

    /// Share them from here, or keep this phone's own.
    pub fn settings_share(&self, on: bool) {
        // Whatever changes meanwhile is of each one: the next time is a first time.
        self.0.keep(|k| {
            k.on = on;
            k.forget(|_| true);
            k.begun.clear();
        });
        {
            let mut s = lock(&self.0.settings.0);
            (s.ask, s.text) = (None, String::new());
        }
        self.0.settings_sync();
    }

    /// One of the groups: `look`, `quill` or `keys`.
    pub fn settings_share_group(&self, group: String, on: bool) {
        let Some(g) = [LOOK, AI, KEYS].into_iter().find(|g| *g == group) else { return };
        self.0.keep(|k| {
            if on { k.off.remove(g) } else { k.off.insert(g.into()) };
            k.forget(|x| self::group(x) == g);
            k.begun.remove(g);
        });
        self.0.settings_sync();
    }

    pub fn settings_first(&self, whose: Whose) {
        {
            let mut s = lock(&self.0.settings.0);
            s.first = Some(match whose { Whose::Account => First::Account, Whose::Phone => First::Mine });
            s.ask = None;
        }
        self.0.settings_sync();
    }

    /// Which one of a clash is right.
    pub fn settings_choose(&self, key: String, other: bool) -> Result<()> {
        let me = &self.0;
        let Some(a) = me.account() else { return Ok(()) };
        me.rt.block_on(async {
            for _ in 0..5 {
                let Some((rev, mut doc)) = a.settings().await? else { return Ok(()) };
                let who = Who { device: a.device.id(), name: &me.device };
                if !settings::choose(&mut doc, &key, other, &who, now_ms()) || a.put_settings(rev, &doc).await?.is_some() {
                    return Ok(());
                }
            }
            anyhow::bail!("the settings keep changing")
        })?;
        if let Some(i) = lock(&me.settings.0).doc.items.get_mut(&key) {
            i.other = None;
        }
        me.settings_sync();
        Ok(())
    }
}
