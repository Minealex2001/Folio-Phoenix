//! Settings of a notebook, not of the installation (dueño, 2026-12-19): the lock, the cloud providers Quill may
//! send passages to, what Quill learns from, the other apps' MCP servers in use and «Grabar sin preguntar».
//!
//! They stay in their structs (`Settings`, `MeetingPrefs`, `QuillPrefs`), so the rest of the app reads them as
//! before. Opening a notebook puts its values there; every save of those files passes through [`for_file`], which
//! sends these fields to the open notebook (kv [`KEY`], encrypted with it) and writes the defaults to the file
//! instead. The defaults are what the files held before: a notebook without its own values starts from them, and
//! a change made with no notebook opened yet goes to them. Ajustes marks these rows with [`chip`].

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use folio_ui::IconName;
use folio_ui::primitives::Chip;
use serde_json::{Value, json};

use crate::meeting_prefs::MeetingPrefs;
use crate::prefs::Settings;
use crate::quill::learn::MemoryPrefs;
use crate::quill::prefs::QuillPrefs;

pub const KEY: &str = "settings.notebook";

/// Requests kept for Quill, connections to other services and channels that get notices (`links/`).
const OWN: [&str; 3] = [folio_quill::flows::FIELD, crate::links::CONN, crate::links::CHANNEL];

#[derive(Clone, Debug, PartialEq, Default)]
pub struct NotebookPrefs {
    pub auto_lock_minutes: Option<u32>,
    pub lock_on_minimize: bool,
    /// «Subir copias a Folio Cloud» (`cloud/copies.rs`).
    pub cloud_copies: bool,
    /// «Grabar sin preguntar», and the calendars it applies to (they are the notebook's anyway).
    pub cal_auto: bool,
    pub cal_auto_calendars: Vec<String>,
    /// «Subir el audio de las reuniones» (`Store::sync_meeting_audio` reads it too).
    pub meeting_audio: bool,
    /// Cloud providers Quill may send passages of this notebook to.
    pub consent: Vec<String>,
    pub memory: MemoryPrefs,
    /// Ids of the other apps' MCP servers Quill uses here.
    pub ext_enabled: Vec<String>,
    /// The person's favourite pages: chosen on the phone for now, kept here as they are.
    pub favorites: Vec<String>,
    /// Lists of the person's with a field for each thing ([`OWN`]): two devices that add one keep both. A deleted
    /// one stays as `null`.
    pub flows: serde_json::Map<String, Value>,
}

impl NotebookPrefs {
    fn to_json(&self) -> Value {
        let mut v = json!({
            "autoLockMinutes": self.auto_lock_minutes.unwrap_or(0),
            "lockOnMinimize": self.lock_on_minimize,
            "cloudCopies": self.cloud_copies,
            "calAuto": self.cal_auto,
            "calAutoCalendars": self.cal_auto_calendars,
            (folio_store::KEY_MEETING_AUDIO): self.meeting_audio,
            "consent": self.consent,
            "memory": self.memory.to_json(),
            "extEnabled": self.ext_enabled,
            "favorites": self.favorites,
        });
        if let Some(o) = v.as_object_mut() {
            o.extend(self.flows.clone());
        }
        v
    }

    /// Missing fields take `d` (a notebook saved before a field existed).
    fn from_json(v: &Value, d: &Self) -> Self {
        let list = |k: &str, def: &Vec<String>| v.get(k).and_then(Value::as_array).map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_else(|| def.clone());
        Self {
            auto_lock_minutes: match v.get("autoLockMinutes").and_then(Value::as_u64) {
                Some(0) => None,
                Some(n) => Some((n as u32).clamp(1, 60)),
                None => d.auto_lock_minutes,
            },
            lock_on_minimize: v.get("lockOnMinimize").and_then(Value::as_bool).unwrap_or(d.lock_on_minimize),
            cloud_copies: v.get("cloudCopies").and_then(Value::as_bool).unwrap_or(d.cloud_copies),
            cal_auto: v.get("calAuto").and_then(Value::as_bool).unwrap_or(d.cal_auto),
            cal_auto_calendars: list("calAutoCalendars", &d.cal_auto_calendars),
            meeting_audio: v.get(folio_store::KEY_MEETING_AUDIO).and_then(Value::as_bool).unwrap_or(d.meeting_audio),
            consent: list("consent", &d.consent),
            memory: v.get("memory").map(|m| MemoryPrefs::from_json(Some(m))).unwrap_or_else(|| d.memory.clone()),
            ext_enabled: list("extEnabled", &d.ext_enabled),
            favorites: list("favorites", &d.favorites),
            flows: match v.as_object() {
                Some(o) => o.iter().filter(|(k, _)| OWN.iter().any(|p| k.starts_with(p))).map(|(k, v)| (k.clone(), v.clone())).collect(),
                None => d.flows.clone(),
            },
        }
    }
}

/// A settings struct that holds some of these fields.
pub trait Part: Clone {
    /// Copy this struct's fields into `np`.
    fn take(&self, np: &mut NotebookPrefs);
    /// Set this struct's fields from `np`.
    fn put(&mut self, np: &NotebookPrefs);
}

impl Part for Settings {
    fn take(&self, np: &mut NotebookPrefs) {
        np.auto_lock_minutes = self.auto_lock_minutes;
        np.lock_on_minimize = self.lock_on_minimize;
        np.cloud_copies = self.cloud_copies;
    }
    fn put(&mut self, np: &NotebookPrefs) {
        self.auto_lock_minutes = np.auto_lock_minutes;
        self.lock_on_minimize = np.lock_on_minimize;
        self.cloud_copies = np.cloud_copies;
    }
}

impl Part for MeetingPrefs {
    fn take(&self, np: &mut NotebookPrefs) {
        np.cal_auto = self.cal_auto;
        np.cal_auto_calendars = self.cal_auto_calendars.clone();
        np.meeting_audio = self.upload_audio;
    }
    fn put(&mut self, np: &NotebookPrefs) {
        self.cal_auto = np.cal_auto;
        self.cal_auto_calendars = np.cal_auto_calendars.clone();
        self.upload_audio = np.meeting_audio;
    }
}

impl Part for QuillPrefs {
    fn take(&self, np: &mut NotebookPrefs) {
        np.consent = self.consent.clone();
        np.memory = self.memory.clone();
        np.ext_enabled = self.external.servers.iter().filter(|s| s.enabled).map(|s| s.id.clone()).collect();
    }
    fn put(&mut self, np: &NotebookPrefs) {
        self.consent = np.consent.clone();
        self.memory = np.memory.clone();
        for s in &mut self.external.servers {
            s.enabled = np.ext_enabled.contains(&s.id);
        }
    }
}

struct State {
    defaults: NotebookPrefs,
    current: NotebookPrefs,
    /// The notebook whose values are in force. Kept after it closes (they stay in force too).
    db: Option<PathBuf>,
}

// Process-wide so that every save of the three files goes through it, whoever calls it.
static STATE: Mutex<Option<State>> = Mutex::new(None);
/// One write to a notebook at a time, each with the latest values.
static WRITING: Mutex<()> = Mutex::new(());
/// Writes that have not finished: what the notebook holds is older than what is in force.
static UNSAVED: AtomicUsize = AtomicUsize::new(0);

fn state() -> std::sync::MutexGuard<'static, Option<State>> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// At start-up, once the three files are loaded: their values are the defaults.
pub fn init(s: &Settings, m: &MeetingPrefs, q: &QuillPrefs) {
    let mut np = NotebookPrefs::default();
    s.take(&mut np);
    m.take(&mut np);
    q.take(&mut np);
    *state() = Some(State { defaults: np.clone(), current: np, db: None });
}

/// A notebook opened with `stored` (its kv [`KEY`]): the values to put in force with [`Part::put`].
pub fn open(db: &Path, stored: Option<&[u8]>) -> Option<NotebookPrefs> {
    let mut g = state();
    let st = g.as_mut()?;
    let parsed = stored.and_then(|b| serde_json::from_slice::<Value>(b).ok());
    let np = parsed.as_ref().map(|v| NotebookPrefs::from_json(v, &st.defaults)).unwrap_or_else(|| st.defaults.clone());
    st.db = Some(db.to_path_buf());
    st.current = np.clone();
    drop(g);
    if parsed.is_none() {
        // keep them: later changes to the defaults no longer move this notebook
        write(db.to_path_buf());
    }
    Some(np)
}

/// What a settings file holds: `p` with these fields set to the defaults. The values in `p` go to the open
/// notebook (or, before any was opened, become the defaults).
pub fn for_file<T: Part>(p: &T) -> T {
    let mut g = state();
    let Some(st) = g.as_mut() else { return p.clone() };
    let mut out = p.clone();
    match st.db.clone() {
        Some(db) => {
            let before = st.current.clone();
            p.take(&mut st.current);
            out.put(&st.defaults);
            if st.current != before {
                drop(g);
                write(db);
            }
        }
        None => {
            p.take(&mut st.defaults);
            st.current = st.defaults.clone();
        }
    }
    out
}

/// The person's favourite pages of the open notebook, in the order they were put.
pub fn favorites() -> Vec<String> {
    state().as_ref().filter(|st| st.db.is_some()).map(|st| st.current.favorites.clone()).unwrap_or_default()
}

pub fn toggle_favorite(id: &str) {
    let mut g = state();
    let Some(st) = g.as_mut() else { return };
    let Some(db) = st.db.clone() else { return };
    let f = &mut st.current.favorites;
    match f.iter().position(|x| x == id) {
        Some(i) => drop(f.remove(i)),
        None => f.push(id.to_string()),
    }
    drop(g);
    write(db);
}

/// The person's flows of the open notebook.
pub fn flows() -> Vec<(String, folio_quill::flows::Flow)> {
    state().as_ref().filter(|st| st.db.is_some()).map(|st| folio_quill::flows::of(&st.current.flows)).unwrap_or_default()
}

/// Keep a flow, or (`None`) delete it.
pub fn set_flow(id: &str, flow: Option<&folio_quill::flows::Flow>) {
    set_own(folio_quill::flows::FIELD, id, flow.map(|f| f.to_json()));
}

/// The things of a list of [`OWN`], with their ids.
pub fn own(field: &str) -> Vec<(String, Value)> {
    let g = state();
    let Some(st) = g.as_ref().filter(|st| st.db.is_some()) else { return Vec::new() };
    st.current.flows.iter().filter(|(_, v)| !v.is_null()).filter_map(|(k, v)| Some((k.strip_prefix(field)?.to_string(), v.clone()))).collect()
}

/// Keep one, or (`None`) delete it.
pub fn set_own(field: &str, id: &str, value: Option<Value>) {
    let mut g = state();
    let Some(st) = g.as_mut() else { return };
    let Some(db) = st.db.clone() else { return };
    st.current.flows.insert(format!("{field}{id}"), value.unwrap_or(Value::Null));
    drop(g);
    write(db);
}

/// What is in force is what the notebook holds.
pub fn saved() -> bool {
    UNSAVED.load(Ordering::SeqCst) == 0
}

/// Change one field of a notebook that is not open in the window. One without its own settings has the defaults,
/// and takes them when it opens.
pub fn set_closed(db: &Path, field: &str, to: Value) -> anyhow::Result<()> {
    let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    let mut s = crate::opener::open_reader(db)?;
    let Some(mut v) = s.kv_get(KEY)?.and_then(|b| serde_json::from_slice::<Value>(&b).ok()).filter(Value::is_object) else { return Ok(()) };
    if v.get(field) != Some(&to) {
        v[field] = to;
        s.kv_set(KEY, v.to_string().as_bytes())?;
    }
    Ok(())
}

/// The cloud providers a notebook that is not open in the window lets its words go to.
pub fn consent_of(s: &folio_store::Store) -> anyhow::Result<Vec<String>> {
    let v = s.kv_get(KEY)?.and_then(|b| serde_json::from_slice::<Value>(&b).ok());
    let d = state().as_ref().map(|st| st.defaults.clone()).unwrap_or_default();
    Ok(v.map_or(d.clone(), |v| NotebookPrefs::from_json(&v, &d)).consent)
}

/// Change them. A notebook without its own settings has them from now on.
pub fn consent_closed(db: &Path, f: impl FnOnce(&mut Vec<String>)) -> anyhow::Result<()> {
    let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    let mut s = crate::opener::open_reader(db)?;
    let mut consent = consent_of(&s)?;
    f(&mut consent);
    let stored = s.kv_get(KEY)?.and_then(|b| serde_json::from_slice::<Value>(&b).ok()).filter(Value::is_object);
    let mut v = stored.unwrap_or_else(|| state().as_ref().map(|st| st.defaults.clone()).unwrap_or_default().to_json());
    v["consent"] = json!(consent);
    Ok(s.kv_set(KEY, v.to_string().as_bytes())?)
}

fn write(db: PathBuf) {
    struct Done;
    impl Drop for Done {
        fn drop(&mut self) {
            UNSAVED.fetch_sub(1, Ordering::SeqCst);
        }
    }
    UNSAVED.fetch_add(1, Ordering::SeqCst);
    let done = Done;
    crate::threads::spawn(move || {
        let _done = done;
        let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
        // a notebook deleted meanwhile is not created again
        let Some(bytes) = state().as_ref().filter(|st| st.db.as_ref() == Some(&db) && folio_store::fs::is_file(&db)).map(|st| st.current.to_json().to_string()) else { return };
        if let Err(e) = crate::opener::open_reader(&db).and_then(|mut s| s.kv_set(KEY, bytes.as_bytes()).map_err(Into::into)) {
            crate::diag::warn("settings: could not save the notebook's settings", &[("error", crate::diag::err(&e))]);
        }
    });
}

impl crate::app::FolioApp {
    /// A notebook opened: put its own settings in force (lock, Ajustes if open, meetings, Quill).
    pub(crate) fn notebook_prefs_opened(&mut self, db: &Path, stored: Option<&[u8]>, cx: &mut gpui::Context<Self>) {
        let Some(np) = open(db, stored) else { return };
        self.settings.put(&np);
        cx.set_global(crate::prefs::PrefsGlobal(self.settings.clone()));
        self.apply_lock_prefs(cx);
        if let Some(s) = self.sec.settings.clone() {
            s.update(cx, |s, cx| {
                s.settings.put(&np);
                cx.notify();
            });
        }
        // saving here writes nothing new: the notebook already holds these, the files keep their defaults
        crate::meeting_prefs::update(cx, |p| p.put(&np));
        crate::quill::prefs::update(cx, |p| p.put(&np));
        self.quill.hub.update(cx, |h, cx| h.reload_prefs(cx));
    }
}

impl crate::app::FolioApp {
    /// Another device of this person changed these settings: read them again and put them in force.
    pub(crate) fn notebook_prefs_reload(&mut self, cx: &mut gpui::Context<Self>) {
        let Some(db) = self.db.clone() else { return };
        cx.spawn(async move |this, cx| {
            let in_force = || state().as_ref().map(|st| st.current.clone());
            loop {
                let before = in_force();
                let path = db.clone();
                let read = cx.background_executor().spawn(async move { crate::opener::open_reader(&path).and_then(|s| s.kv_get(KEY)) }).await;
                let stored = match read {
                    Ok(Some(stored)) => stored,
                    Ok(None) => return,
                    Err(e) => {
                        crate::diag::warn("settings: could not read the notebook's settings again", &[("error", crate::diag::err(&e))]);
                        return;
                    }
                };
                let done = this.update(cx, |app, cx| {
                    if app.db.as_ref() != Some(&db) {
                        return true;
                    }
                    // Changed here meanwhile: what was read lacks it.
                    if UNSAVED.load(Ordering::SeqCst) > 0 || in_force() != before {
                        return false;
                    }
                    app.notebook_prefs_opened(&db, Some(&stored), cx);
                    true
                });
                if done.unwrap_or(true) {
                    return;
                }
                cx.background_executor().timer(web_time::Duration::from_millis(50)).await;
            }
        })
        .detach();
    }
}

/// The mark of these rows in Ajustes.
pub fn chip() -> Chip {
    Chip::new(folio_i18n::tr!("data-prefs-notebook-only")).icon(IconName::BookOpen)
}

/// [`chip`] next to a row's own badge.
pub fn chip_with(other: impl gpui::IntoElement) -> gpui::Div {
    use gpui::{ParentElement, Styled};
    gpui::div().flex().items_center().gap_1().child(chip()).child(other)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_round_trip_and_missing_fields_take_the_defaults() {
        let np = NotebookPrefs {
            auto_lock_minutes: Some(5),
            lock_on_minimize: true,
            cloud_copies: true,
            cal_auto: true,
            cal_auto_calendars: vec!["c".into()],
            meeting_audio: true,
            consent: vec!["openai".into()],
            memory: MemoryPrefs { pages: false, ..MemoryPrefs::default() },
            ext_enabled: vec!["jira".into()],
            favorites: vec!["p1".into()],
            flows: json!({"flow.a": {"name": "A", "prompt": "a", "plan": true, "made": 1}, "flow.b": null}).as_object().cloned().unwrap(),
        };
        assert_eq!(NotebookPrefs::from_json(&np.to_json(), &NotebookPrefs::default()), np);
        let never = NotebookPrefs { auto_lock_minutes: None, ..np.clone() };
        assert_eq!(NotebookPrefs::from_json(&never.to_json(), &np).auto_lock_minutes, None);
        assert_eq!(NotebookPrefs::from_json(&json!({}), &np), NotebookPrefs { flows: Default::default(), ..np }, "what is of each notebook has no defaults");
    }

    #[test]
    fn quill_part_turns_external_servers_on_by_id() {
        let mut q = QuillPrefs::default();
        q.external = crate::quill::ext_mcp::ExtPrefs::from_json(Some(&json!({"servers": [
            {"id": "a", "name": "a", "enabled": true, "transport": {"type": "remote", "url": "https://a", "auth": {"kind": "none"}}},
            {"id": "b", "name": "b", "enabled": true, "transport": {"type": "remote", "url": "https://b", "auth": {"kind": "none"}}}
        ]})));
        assert_eq!(q.external.servers.len(), 2, "the test needs both servers parsed");
        let mut np = NotebookPrefs::default();
        q.take(&mut np);
        assert_eq!(np.ext_enabled, ["a", "b"]);
        np.ext_enabled = vec!["b".into()];
        q.put(&np);
        assert_eq!(q.external.servers.iter().map(|s| s.enabled).collect::<Vec<_>>(), [false, true]);
    }
}
