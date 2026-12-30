//! Meetings on a phone: the microphone of the phone (the app captures it and hands it over, [`Recording::feed`]) and
//! Whisper in the phone, with the session, the journal and the block of the desktop. Nothing of a recording leaves the
//! phone but in the notebook, unless Quill Cloud is chosen to transcribe it: then it is only recorded, and heard there at the
//! end (`folio_quill::hearing`), piece by piece; one that stops halfway is kept, to go on with it there or here.
//! What other apps play cannot be recorded, so there is one track and nobody is «Tú».
//!
//! While it records, the audio is in the app's own folder, not encrypted (as on a computer): `<data>/meetings/<id>`. It
//! goes into the notebook at the end, and then that folder goes away. One that is still there was interrupted.

use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};

use anyhow::{Context as _, Result as Res, ensure};
use folio_core::Block;
use folio_core::meeting::{self, Bookmark, BookmarkType, Meeting, Segment};
use folio_llm::CancelToken;
use folio_meeting::proto::{Event, Mark, ProblemKind, Step, VoicePrint};
use folio_meeting::session::{self, Config, Ctl, Emit};
use folio_meeting::source::{AudioSource, Feed, StoredSource};
use folio_meeting::transcribe::Loader;
use folio_meeting::{far, journal, models, wav};
use folio_quill::cloud::{self, What};
use folio_quill::hearing;
use folio_quill::pictures::number;
use folio_store::attachments::{ReadSeek, attachment_hash_from_path};
use folio_store::{BlockPatch, Store};
use serde_json::{Value, json};

use crate::notebook::{Notebook, now_ms};
use crate::voices::{self, MeetingVoice};
use crate::{Folio, Inner, Problem, Result, lock, tr};

/// The ones a phone can run (`models::CATALOG`).
const MODELS: [&str; 3] = ["base-q8_0", "small-q5_1", "tiny"];

pub(crate) fn uuid() -> String {
    folio_cloud_proto::Uuid::new_v4().to_string()
}

// ------------------------------------------------------------------ what hears

/// Whether this processor is one Whisper was compiled for (`android/app/build.gradle.kts`).
pub(crate) fn able() -> bool {
    #[cfg(all(target_arch = "aarch64", target_os = "android"))]
    return std::arch::is_aarch64_feature_detected!("dotprod") && std::arch::is_aarch64_feature_detected!("fp16");
    #[cfg(not(all(target_arch = "aarch64", target_os = "android")))]
    true
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct EarModel {
    pub id: String,
    pub name: String,
    pub note: String,
    pub bytes: u64,
    /// Of it, already here.
    pub done: u64,
    pub ready: bool,
    pub going: bool,
    pub trouble: Option<String>,
    pub chosen: bool,
}

/// How this phone transcribes.
#[derive(Clone, Debug, uniffi::Record)]
pub struct Ears {
    /// `false`: the processor is too old, it only records.
    pub able: bool,
    /// `None`: it finds out by itself.
    pub language: Option<String>,
    pub models: Vec<EarModel>,
}

/// The downloads, and the recording that goes on.
#[derive(Default)]
pub(crate) struct Hearing {
    pub(crate) gets: Mutex<Vec<models::Download>>,
    live: Mutex<Option<Arc<Recording>>>,
}

impl Hearing {
    /// A recording is going on.
    pub(crate) fn busy(&self) -> bool {
        !free(&lock(&self.live))
    }
}

/// Quill Cloud, as who transcribes a meeting. Nothing is said of buying: in the phone nothing is sold.
#[derive(Clone, Debug, uniffi::Record)]
pub struct MeetCloud {
    /// It was chosen.
    pub on: bool,
    /// «Una hora gasta unas 210 gotas. Quedan 1.412.»
    pub hour: String,
    /// Who hears it, to be said before the first one.
    pub who: Vec<crate::quill::QuillWho>,
}

impl Inner {
    fn far_offered(&self) -> Option<folio_quill::cloud::InkInfo> {
        cloud::now().filter(|i| cloud::offers(i, What::Voice, crate::quill::eu(self)))
    }
}

impl Inner {
    pub(crate) fn models(&self) -> PathBuf {
        self.data.join("models")
    }

    fn sessions(&self) -> PathBuf {
        self.data.join("meetings")
    }

    fn ear_prefs(&self) -> Value {
        std::fs::read(self.data.join("ears.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_else(|| json!({}))
    }

    fn set_ear(&self, key: &str, v: Value) {
        let mut p = self.ear_prefs();
        p[key] = v;
        if let Err(e) = std::fs::write(self.data.join("ears.json"), p.to_string()) {
            folio_log::warn("phone: meetings: a choice was not kept", &[("error", folio_log::text(e.to_string()))]);
        }
    }

    /// `None` until it was chosen: that of the interface. Empty: it finds out.
    fn language(&self) -> Option<String> {
        match self.ear_prefs()["language"].as_str() {
            Some("") => None,
            Some(l) => Some(l.into()),
            None => Some(folio_i18n::lang().code().into()),
        }
    }

    /// The model that is here: the chosen one, or any.
    fn model(&self) -> Option<&'static models::ModelSpec> {
        let dir = self.models();
        let chosen = self.ear_prefs()["model"].as_str().map(str::to_string);
        let ready = |id: &str| models::by_id(id).filter(|m| models::on_disk(&dir, m) == models::OnDisk::Ready);
        chosen.as_deref().and_then(ready).or_else(|| MODELS.iter().find_map(|id| ready(id))).filter(|_| able())
    }

    #[cfg(any(target_os = "android", feature = "whisper"))]
    fn loader(&self) -> (Loader, String) {
        match self.model() {
            Some(m) => {
                let n = std::thread::available_parallelism().map_or(4, |n| n.get());
                // The fast cores, more or less half of them; the small ones only make the others wait.
                let threads = (n / 2).clamp(2, 4) as i32;
                (folio_meeting::whisper::phone_loader(models::path(&self.models(), m), threads), m.name.into())
            }
            None => deaf(),
        }
    }

    /// Tests, with no Whisper compiled: the lines of `<data>/ears.txt`, one for each thing said.
    #[cfg(not(any(target_os = "android", feature = "whisper")))]
    fn loader(&self) -> (Loader, String) {
        use folio_meeting::transcribe::{Abort, Ready, Transcriber};
        struct Said(std::vec::IntoIter<String>);
        impl Transcriber for Said {
            fn run(&mut self, _: &[f32], _: bool, _: Option<&str>, _: Option<&str>, _: Abort) -> std::result::Result<String, String> {
                Ok(self.0.next().unwrap_or_default())
            }
        }
        let _ = self.model();
        let Ok(t) = std::fs::read_to_string(self.data.join("ears.txt")) else { return deaf() };
        let lines: Vec<String> = t.lines().map(Into::into).collect();
        let ready = || Ready { backend: "test".into(), device: None, model: "test".into(), load_ms: 0, gpu_fallback: None };
        (Box::new(move || Ok((Box::new(Said(lines.into_iter())) as Box<dyn Transcriber>, ready()))), "test".into())
    }
}

/// Quill Cloud hears it: nothing is transcribed here.
fn cloudy() -> (Loader, String) {
    (deaf().0, folio_llm::ProviderKind::Cloud.label().into())
}

/// No model: the audio alone.
fn deaf() -> (Loader, String) {
    (Box::new(|| Err(String::new())), String::new())
}

#[uniffi::export]
impl Folio {
    pub fn ears(&self) -> Ears {
        let me = &self.0;
        let dir = me.models();
        let mut gets = lock(&me.hearing.gets);
        let chosen = me.model().map(|m| m.id);
        let models = MODELS
            .iter()
            .filter_map(|id| models::by_id(id))
            .map(|m| {
                let get = gets.iter().find(|d| d.model.id == m.id);
                let disk = models::on_disk(&dir, m);
                let state = get.map(|d| d.state());
                EarModel {
                    id: m.id.into(),
                    name: m.name_text(),
                    note: tr(format!("mobile-ear-{}", m.id.split('-').next().unwrap_or_default())),
                    bytes: m.bytes,
                    done: match (get, disk) {
                        (Some(d), _) if state == Some(models::DlState::Running) => d.progress().0,
                        (_, models::OnDisk::Partial(n)) => n,
                        (_, models::OnDisk::Ready) => m.bytes,
                        _ => 0,
                    },
                    ready: disk == models::OnDisk::Ready,
                    going: state == Some(models::DlState::Running),
                    trouble: match state {
                        Some(models::DlState::Failed(e)) => Some(e),
                        _ => None,
                    },
                    chosen: chosen == Some(m.id),
                }
            })
            .collect();
        gets.retain(|d| !matches!(d.state(), models::DlState::Done));
        Ears { able: able(), language: me.language(), models }
    }

    /// Bring a model. It goes on from where it was.
    pub fn ear_get(&self, id: String) {
        let me = &self.0;
        let Some(m) = models::by_id(&id) else { return };
        let mut gets = lock(&me.hearing.gets);
        gets.retain(|d| d.model.id != m.id);
        gets.push(models::Download::start(&me.models(), m, models::BASE_URL));
        me.set_ear("model", id.into());
    }

    pub fn ear_stop(&self, id: String) {
        lock(&self.0.hearing.gets).retain(|d| d.model.id != id);
    }

    pub fn ear_drop(&self, id: String) -> Result<()> {
        self.ear_stop(id.clone());
        let Some(m) = models::by_id(&id) else { return Ok(()) };
        Ok(models::delete(&self.0.models(), m).map_err(anyhow::Error::from)?)
    }

    pub fn ear_choose(&self, id: String) {
        self.0.set_ear("model", id.into());
    }

    /// `None`: it finds out by itself.
    pub fn ear_language(&self, language: Option<String>) {
        self.0.set_ear("language", language.unwrap_or_default().into());
    }

    /// `None`: there is nobody to do it.
    pub fn meet_cloud(&self) -> Option<MeetCloud> {
        let me = &self.0;
        let i = me.far_offered()?;
        let hour = match (cloud::takes(&i, What::Voice, 3_600_000), &i.ink) {
            (Some(n), Some(ink)) => folio_i18n::tr!("meet-far-hour", n = number(n).as_str(), left = number(cloud::drops(cloud::left(ink))).as_str()),
            _ => folio_i18n::tr!("meet-far-no-limit"),
        };
        let who = cloud::companies_of(&i, What::Voice, crate::quill::eu(me)).into_iter().map(|w| crate::quill::QuillWho { name: w.name.clone(), about: cloud::about(w) }).collect();
        Some(MeetCloud { on: me.ear_prefs()["cloud"] == true, hour, who })
    }

    pub fn set_meet_cloud(&self, on: bool) {
        self.0.set_ear("cloud", on.into());
    }

    /// «22 gotas · quedan 1.412», for so much recording.
    pub fn meet_cloud_cost(&self, ms: i64) -> String {
        let of = || {
            let i = cloud::now()?;
            let n = cloud::takes(&i, What::Voice, ms)?;
            Some(folio_i18n::tr!("meet-far-cost", n = n, shown = number(n).as_str(), left = number(cloud::drops(cloud::left(i.ink.as_ref()?))).as_str()))
        };
        of().unwrap_or_else(|| folio_i18n::tr!("meet-far-no-limit"))
    }

    /// The recording that goes on, or the one that just ended and nobody took away yet.
    pub fn recording(&self) -> Option<Arc<Recording>> {
        lock(&self.0.hearing.live).clone()
    }

    /// It was seen to end.
    pub fn recording_seen(&self) {
        let mut l = lock(&self.0.hearing.live);
        if l.as_ref().is_some_and(|r| matches!(r.now().look, RecordLook::Done | RecordLook::Failed | RecordLook::Dropped | RecordLook::Kept)) {
            *l = None;
        }
    }
}

// ------------------------------------------------------------------ recording

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum RecordLook {
    Recording,
    Paused,
    /// Stopped: what is left to transcribe, and into the notebook.
    Working,
    Done,
    Failed,
    /// Thrown away while it was recorded.
    Dropped,
    /// Quill Cloud did not hear it to its end: it is among the lost ones, to go on with it.
    Kept,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct RecordNow {
    pub look: RecordLook,
    pub title: String,
    pub notebook: String,
    pub page: String,
    pub block: String,
    pub elapsed_ms: i64,
    /// 0 to 1.
    pub level: f32,
    /// It is being transcribed here.
    pub hears: bool,
    /// The voices are being told apart.
    pub voices: bool,
    /// Lines written so far.
    pub heard: u32,
    /// Of what is left to transcribe, 0 to 1.
    pub done: f32,
    pub marks: u32,
    pub trouble: Option<String>,
    /// Quill Cloud transcribes it.
    pub far: bool,
    /// Which piece of how many. 0: none yet.
    pub part: u32,
    pub parts: u32,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Turn {
    pub start_ms: Option<i64>,
    pub end_ms: Option<i64>,
    /// Empty: nobody was told apart.
    pub speaker: String,
    pub text: String,
}

/// A recording that goes on, or an old one being transcribed.
#[derive(uniffi::Object)]
pub struct Recording {
    pub(crate) nb: Arc<Notebook>,
    dir: PathBuf,
    feed: Option<Feed>,
    ctl: Mutex<Option<Sender<Ctl>>>,
    now: Mutex<RecordNow>,
    lines: Mutex<Vec<Segment>>,
    prints: Mutex<Vec<VoicePrint>>,
    marks: Mutex<Vec<Mark>>,
    started_ms: i64,
    model: String,
    /// The audio is already in the notebook: only the text is new.
    again: bool,
    /// It was thrown away while it went on.
    dropped: AtomicBool,
    far: bool,
    hearing: Mutex<Option<hearing::Hearing>>,
    pub(crate) help: Mutex<crate::meeting_more::Help>,
}

#[uniffi::export]
impl Recording {
    /// 16 kHz, one channel, 16 bits.
    pub fn feed(&self, pcm: Vec<u8>) {
        if let Some(f) = &self.feed {
            f.push(&pcm);
        }
    }

    pub fn now(&self) -> RecordNow {
        lock(&self.now).clone()
    }

    pub fn lines(&self, from: u32) -> Vec<Turn> {
        lock(&self.lines).iter().skip(from as usize).cloned().map(turn).collect()
    }

    pub fn pause(&self, yes: bool) {
        let mut n = lock(&self.now);
        if matches!(n.look, RecordLook::Recording | RecordLook::Paused) {
            n.look = if yes { RecordLook::Paused } else { RecordLook::Recording };
            n.level = 0.0;
            self.tell(if yes { Ctl::Pause } else { Ctl::Resume });
        }
    }

    /// `important`, `decision`, `actionItem`, `question` or `note`, at this moment.
    pub fn mark(&self, kind: String, label: String) {
        let at_ms = lock(&self.now).elapsed_ms;
        let mut m = lock(&self.marks);
        m.push(Mark { at_ms, kind: BookmarkType::parse(Some(&kind)).stored().into(), label: label.trim().into() });
        lock(&self.now).marks = m.len() as u32;
        self.tell(Ctl::Marks(m.clone()));
    }

    pub fn stop(&self) {
        let mut n = lock(&self.now);
        if matches!(n.look, RecordLook::Recording | RecordLook::Paused) {
            (n.look, n.level, n.done) = (RecordLook::Working, 0.0, 0.0);
            self.tell(Ctl::Stop);
        }
    }

    /// No more of it goes to Quill Cloud. What was heard is kept.
    pub fn stop_hearing(&self) {
        if let Some(h) = &*lock(&self.hearing) {
            h.stop();
        }
    }

    /// The name of the meeting, while it is recorded.
    pub fn rename(&self, title: String) -> Result<()> {
        let title = title.trim().to_string();
        if title.is_empty() {
            return Ok(());
        }
        let now = {
            let mut n = lock(&self.now);
            n.title = title.clone();
            n.clone()
        };
        self.tell(Ctl::Meta(meta(&now, self.started_ms, self.far)));
        self.nb.meeting_rename(now.page, now.block, title)
    }

    /// Throw it away: what was recorded, and its meeting.
    pub fn drop_it(&self) -> Result<()> {
        let (page, block) = {
            let mut n = lock(&self.now);
            if !matches!(n.look, RecordLook::Recording | RecordLook::Paused) {
                return Ok(());
            }
            (n.look, n.level) = (RecordLook::Dropped, 0.0);
            (n.page.clone(), n.block.clone())
        };
        self.dropped.store(true, Ordering::Relaxed);
        // If Folio is closed before the engine ends, it is not offered again.
        if let Err(e) = std::fs::write(self.dir.join(DROPPED), b"") {
            folio_log::warn("phone: meetings: the mark of a dropped one was not written", &[("error", folio_log::text(e.to_string()))]);
        }
        self.tell(Ctl::Stop);
        folio_log::info("phone: meetings: dropped while recording", &[]);
        self.nb.meeting_delete(page, block)
    }
}

/// In the folder of a recording that was thrown away.
const DROPPED: &str = "dropped";

fn meta(n: &RecordNow, started_ms: i64, far: bool) -> Value {
    json!({ "pageId": n.page, "blockId": n.block, "notebook": n.notebook, "startedMs": started_ms, "title": n.title, "far": far })
}

fn turn(s: Segment) -> Turn {
    Turn { start_ms: s.start_ms, end_ms: s.end_ms, speaker: s.speaker, text: s.text }
}

impl Recording {
    fn tell(&self, c: Ctl) {
        if let Some(t) = &*lock(&self.ctl) {
            let _ = t.send(c);
        }
    }

    fn heard(&self, e: Event) {
        if self.dropped.load(Ordering::Relaxed) {
            if matches!(e, Event::Failed { .. } | Event::Finished { .. } | Event::Recorded { .. }) {
                *lock(&self.ctl) = None;
                let _ = std::fs::remove_dir_all(&self.dir);
            }
            return;
        }
        match e {
            Event::Level { t_ms, mic, .. } => {
                let mut n = lock(&self.now);
                n.elapsed_ms = t_ms;
                if n.look == RecordLook::Recording {
                    n.level = mic;
                }
            }
            Event::Ready { .. } => {}
            Event::Final(l) => {
                let mut all = lock(&self.lines);
                all.push(segment(l));
                lock(&self.now).heard = all.len() as u32;
            }
            Event::Progress { step, done, total } if step == Step::Transcribe || (step == Step::Speakers && total > 1) => {
                let mut n = lock(&self.now);
                (n.voices, n.done) = (step == Step::Speakers, done as f32 / total.max(1) as f32);
            }
            Event::Voices { voices } => *lock(&self.prints) = voices,
            // With no model, that there is none was already known.
            Event::Problem { kind: ProblemKind::ModelLoad, message, .. } if message.is_empty() => {}
            Event::Problem { kind, message, .. } => {
                folio_log::warn("phone: meetings: a problem", &[("kind", folio_log::text(format!("{kind:?}")))]);
                let mut n = lock(&self.now);
                if kind == ProblemKind::ModelLoad {
                    n.hears = false;
                }
                n.trouble = Some(message);
            }
            Event::Failed { message, .. } => self.end(Err(anyhow::anyhow!("{message}")), Some(message)),
            Event::Finished { lines, audio, duration_ms, .. } => {
                let segs: Vec<Segment> = lines.into_iter().map(|l| segment(l)).collect();
                let r = self.keep(segs, audio.map(PathBuf::from), duration_ms);
                self.end(r, None);
            }
            _ => {}
        }
    }

    fn end(&self, r: Res<()>, why: Option<String>) {
        *lock(&self.ctl) = None;
        let mut n = lock(&self.now);
        match r {
            Ok(()) => n.look = RecordLook::Done,
            Err(e) => {
                folio_log::error("phone: meetings: it was not kept", &[("error", folio_log::err(&e))]);
                n.look = RecordLook::Failed;
                n.trouble = Some(why.unwrap_or_else(|| tr("mobile-meet-not-kept".into())));
            }
        }
    }

    /// Into the block, and the audio into the notebook. The folder goes away only then.
    fn keep(&self, mut segs: Vec<Segment>, audio: Option<PathBuf>, duration_ms: i64) -> Res<()> {
        let (page, block) = { let n = lock(&self.now); (n.page.clone(), n.block.clone()) };
        let marks = lock(&self.marks).clone();
        let prints = std::mem::take(&mut *lock(&self.prints));
        let (recognises, guests_first) = self.nb.inner().map_or((true, true), |me| (me.recognises(), me.guests_first()));
        folio_log::info("phone: meetings: keeping it", &[("lines", segs.len().into()), ("ms", duration_ms.into()), ("again", self.again.into()), ("marks", marks.len().into())]);
        let path = match audio.filter(|_| !self.again) {
            Some(a) => {
                let hash = self.nb.write(|s| Ok(s.add_attachment_file(&a)?.hash)).map_err(plain)?;
                Some((format!("attachments/{hash}.wav"), hash))
            }
            None => None,
        };
        self.nb
            .write(|s| {
                let mut b = block_of(s, &page, &block)?;
                // the names somebody gave to who speaks
                let was = Meeting::from_block(&b).map(|m| m.segments).unwrap_or_default();
                let names = if self.again { meeting::keep_names(&was, &mut segs) } else { Vec::new() };
                // Again, and nothing heard: what there was stays.
                if !segs.is_empty() || was.is_empty() {
                    meeting::store_recording(&mut b, &segs, self.started_ms, duration_ms, &self.model);
                }
                if !prints.is_empty() {
                    let r = if recognises { voices::recognise(s, &page, &mut b, &prints, &names, guests_first) } else { voices::only_kept(s, &page, &block, &prints) };
                    // They stay «Hablante 1», «Hablante 2»…
                    if let Err(e) = r {
                        folio_log::warn("phone: meetings: the voices were not compared", &[("error", folio_log::err(&e))]);
                    }
                }
                for m in &marks {
                    let id = meeting::new_bookmark_id(&b, m.at_ms);
                    meeting::add_bookmark(&mut b, &Bookmark { id, at_ms: m.at_ms, kind: BookmarkType::parse(Some(&m.kind)), label: m.label.clone(), created_at_ms: Some(now_ms()) });
                }
                if let Some((path, hash)) = &path {
                    b.extra.insert("url".into(), path.clone().into());
                    s.add_attachment_ref(hash, &page, &block)?;
                }
                put(s, &page, b)
            })
            .map_err(plain)?;
        let _ = std::fs::remove_dir_all(&self.dir);
        Ok(())
    }
}

/// Nobody is «Tú»: there is only the microphone.
fn segment(l: folio_meeting::proto::Line) -> Segment {
    Segment { start_ms: Some(l.start_ms), end_ms: Some(l.end_ms), speaker: l.speaker.unwrap_or_default(), text: l.text }
}

impl Recording {
    /// All of it is in its folder: Quill Cloud hears what it did not yet.
    fn far_go(self: &Arc<Self>) {
        let start = || -> Res<hearing::Hearing> {
            let me = self.nb.inner()?;
            let given = self.nb.read(crate::quill::given).map_err(plain)?;
            Ok(hearing::Hearing::start(self.dir.clone(), crate::quill::eu(&me), given))
        };
        let h = match start() {
            Ok(h) => h,
            Err(e) => return self.end(Err(e), None),
        };
        *lock(&self.hearing) = Some(h.clone());
        let me = self.clone();
        let follow = move || {
            let end = loop {
                let n = h.now();
                {
                    let mut all = lock(&me.lines);
                    *all = n.lines.into_iter().map(segment).collect();
                    let mut now = lock(&me.now);
                    (now.heard, now.parts) = (all.len() as u32, n.of as u32);
                    now.part = (n.done + 1).min(n.of) as u32;
                    now.done = n.done as f32 / n.of.max(1) as f32;
                }
                if let Some(e) = n.end {
                    break e;
                }
                std::thread::sleep(std::time::Duration::from_millis(150));
            };
            *lock(&me.hearing) = None;
            if let Err((kind, message)) = end {
                let why = if kind == folio_llm::ErrorKind::Cancelled { folio_i18n::tr!("meet-far-stopped") } else { message };
                *lock(&me.ctl) = None;
                let mut n = lock(&me.now);
                (n.look, n.trouble) = (RecordLook::Kept, Some(why));
                return;
            }
            // Nothing is left to be heard: the lines and the audio are put together. It says the bookmarks again.
            lock(&me.marks).clear();
            session::recover(&me.dir, deaf().0, None, me.model.clone(), None, me.ear());
        };
        if let Err(e) = std::thread::Builder::new().name("folio-meeting".into()).spawn(follow) {
            self.end(Err(e.into()), None);
        }
    }

    /// Who is told what the session does.
    fn ear(self: &Arc<Self>) -> Emit {
        let to = self.clone();
        Arc::new(move |e| match e {
            Event::Bookmark { at_ms, kind, label } => lock(&to.marks).push(Mark { at_ms, kind, label }),
            Event::Recorded { .. } if !to.dropped.load(Ordering::Relaxed) => to.far_go(),
            e => to.heard(e),
        })
    }
}

fn plain(p: Problem) -> anyhow::Error {
    anyhow::anyhow!("{p:?}")
}

pub(crate) fn block_of(s: &Store, page: &str, block: &str) -> Res<Block> {
    s.load_blocks(page)?.into_iter().find(|b| b.id == block && b.kind == "meeting_note").context("the meeting is gone")
}

pub(crate) fn put(s: &mut Store, page: &str, b: Block) -> Res<()> {
    s.update_block_fields(page, &b.id, &BlockPatch { text: Some(b.text), extra: Some(b.extra), ..Default::default() })?;
    Ok(())
}

/// The folder of the meetings, with its name in any language.
fn folder(s: &mut Store) -> Res<String> {
    let name = folio_i18n::tr!("meet-glue-folder");
    for n in std::iter::once(name.clone()).chain(folio_i18n::Lang::ALL.iter().map(|l| folio_i18n::tr_in(*l, "meet-glue-folder", None))) {
        if let Some(f) = s.find_root_page_by_title(&n)? {
            return Ok(f);
        }
    }
    Ok(s.create_page(None, &name)?.id)
}

/// An empty meeting and a paragraph for notes, at the end of `page` or in a page of its own.
fn make(s: &mut Store, page: Option<String>, title: &str, started: i64) -> Res<(String, String)> {
    let page = match page {
        Some(p) => p,
        None => {
            let f = folder(s)?;
            s.create_page(Some(&f), title)?.id
        }
    };
    let all = s.load_blocks(&page)?;
    let empty = match all.as_slice() {
        [b] if b.kind == "paragraph" && b.text.is_empty() => Some(b.id.clone()),
        _ => None,
    };
    let id = format!("{page}_{}", uuid());
    let mut b = meeting::new_block(id.clone(), title, None);
    b.extra.insert("meetingNoteStartedAtMs".into(), started.into());
    meeting::set_recorder(&mut b.extra, &s.actor().device, true);
    s.insert_block_between(&page, all.last().map(|b| b.id.as_str()), None, &b)?;
    let notes = Block { id: format!("{page}_{}", uuid()), kind: "paragraph".into(), text: String::new(), depth: 0, checked: None, extra: Default::default() };
    s.insert_block_between(&page, Some(&id), None, &notes)?;
    if let Some(e) = empty {
        s.delete_block(&page, &e)?;
    }
    Ok((page, id))
}

/// A recording that was interrupted.
#[derive(Clone, Debug, uniffi::Record)]
pub struct Lost {
    pub id: String,
    pub title: String,
    pub started_ms: i64,
    pub recorded_ms: i64,
    /// Quill Cloud was hearing it, and some is left.
    pub far: bool,
}

impl Notebook {
    pub(crate) fn inner(&self) -> Res<Arc<Inner>> {
        self.folio().context("folio is closed")
    }

    fn ears(&self) -> Res<(Loader, String)> {
        Ok(self.inner()?.loader())
    }

    /// Set it going on a thread of its own.
    #[allow(clippy::too_many_arguments)]
    fn go(self: &Arc<Self>, dir: PathBuf, at: (String, String), title: String, started_ms: i64, model: String, how: How, loader: Loader, far: bool) -> Res<Arc<Recording>> {
        let me = self.inner()?;
        let mut live = lock(&me.hearing.live);
        ensure!(free(&live), "one at a time");
        let (tx, rx) = channel();
        let rest = matches!(how, How::Far);
        let (feed, source): (Option<Feed>, Option<Box<dyn AudioSource>>) = match how {
            How::Live => {
                let (f, s) = folio_meeting::source::fed("phone");
                (Some(f), Some(Box::new(s)))
            }
            How::Again(s) => (None, Some(s)),
            How::Recover | How::Far => (None, None),
        };
        let look = if feed.is_some() { RecordLook::Recording } else { RecordLook::Working };
        let now = RecordNow { look, title, notebook: self.id(), page: at.0, block: at.1, elapsed_ms: 0, level: 0.0, hears: !model.is_empty() && !far, voices: false, heard: 0, done: 0.0, marks: 0, trouble: None, far, part: 0, parts: 0 };
        let r = Arc::new(Recording {
            nb: self.clone(),
            dir: dir.clone(),
            again: dir.file_name().is_some_and(|n| n.to_string_lossy().starts_with(AGAIN)),
            dropped: AtomicBool::new(false),
            feed,
            ctl: Mutex::new(Some(tx)),
            now: Mutex::new(now.clone()),
            lines: Mutex::default(),
            prints: Mutex::default(),
            marks: Mutex::default(),
            started_ms,
            model: model.clone(),
            far,
            hearing: Mutex::default(),
            help: Mutex::default(),
        });
        let patient = r.again;
        if rest {
            *live = Some(r.clone());
            drop(live);
            r.far_go();
            return Ok(r);
        }
        let emit = r.ear();
        let language = me.language();
        // Quill Cloud says itself who speaks.
        let speakers = me.split().filter(|_| !far);
        let meta = meta(&now, started_ms, far);
        std::thread::Builder::new().name("folio-meeting".into()).spawn(move || match source {
            Some(s) => session::record(Config { dir, resume: false, language, live: false, model_name: model, meta, mic: true, system: false, speakers, patient, far, quick: false, live_loader: None }, s, loader, rx, emit),
            None => session::recover(&dir, loader, language, model, speakers, emit),
        })?;
        *live = Some(r.clone());
        Ok(r)
    }
}

fn free(live: &Option<Arc<Recording>>) -> bool {
    live.as_ref().is_none_or(|r| matches!(r.now().look, RecordLook::Done | RecordLook::Failed | RecordLook::Dropped | RecordLook::Kept))
}

/// The folder of one whose audio is in the notebook begins so.
const AGAIN: &str = "again-";

enum How {
    Live,
    Again(Box<dyn AudioSource>),
    Recover,
    /// What Quill Cloud did not hear yet of one that is in its folder.
    Far,
}

#[uniffi::export]
impl Notebook {
    /// Record, in `page` or in one of its own. With no model only the audio is kept, and it can be transcribed later. `far`: Quill Cloud
    /// hears it at the end ([`Notebook::meet_cloud_allow`] first).
    pub fn meeting_record(self: Arc<Self>, title: String, page: Option<String>, far: bool) -> Result<Arc<Recording>> {
        let me = self.inner()?;
        // Before anything is written.
        if !free(&lock(&me.hearing.live)) {
            return Err(anyhow::anyhow!("one at a time").into());
        }
        let started = now_ms();
        let title = title.trim().to_string();
        let (loader, model) = if far { cloudy() } else { self.ears()? };
        let at = self.write(|s| make(s, page, &title, started))?;
        let dir = me.sessions().join(uuid());
        Ok(self.go(dir, at, title, started, model, How::Live, loader, far)?)
    }

    /// Transcribe a recording that only has its audio, or do it again. Its bookmarks stay.
    pub fn meeting_hear(self: Arc<Self>, page: String, block: String, far: bool) -> Result<Arc<Recording>> {
        let me = self.inner()?;
        let (loader, model) = if far { cloudy() } else { self.ears()? };
        let (m, source) = self.read(|s| {
            let m = Meeting::from_block(&block_of(s, &page, &block)?).context("not a meeting")?;
            let h = m.audio.as_deref().and_then(attachment_hash_from_path).context("no audio")?;
            Ok((m, StoredSource::open(s.open_attachment_seekable(&h)?)?))
        })?;
        let dir = me.sessions().join(format!("{AGAIN}{}", uuid()));
        Ok(self.go(dir, (page, block), m.title.unwrap_or_default(), m.started_at_ms.unwrap_or_else(now_ms), model, How::Again(Box::new(source)), loader, far)?)
    }

    /// The recordings of this notebook that never ended: the phone was turned off, or the app was closed.
    pub fn meetings_lost(&self) -> Result<Vec<Lost>> {
        let me = self.inner()?;
        let live = lock(&me.hearing.live).as_ref().map(|r| r.dir.clone());
        let mut v = Vec::new();
        for (id, dir) in journal::list(&me.sessions()) {
            if live.as_ref() == Some(&dir) {
                continue;
            }
            let Ok(st) = journal::read(&dir) else { continue };
            if st.meta["notebook"].as_str() != Some(&self.info().id) {
                continue;
            }
            let of = |k: &str| st.meta[k].as_str().unwrap_or_default().to_string();
            // The audio of one done again is in the notebook: only what Quill Cloud heard is worth keeping.
            let idle = id.starts_with(AGAIN) && (st.far_until == 0 || self.read(|s| Ok(block_of(s, &of("pageId"), &of("blockId")).is_err()))?);
            if idle || st.recorded_ms() == 0 || dir.join(DROPPED).exists() {
                let _ = std::fs::remove_dir_all(&dir);
                continue;
            }
            v.push(Lost { id, title: st.meta["title"].as_str().unwrap_or_default().into(), started_ms: st.meta["startedMs"].as_i64().unwrap_or(st.created_ms), recorded_ms: st.recorded_ms(), far: st.meta["far"] == true && st.finished.is_none() && far::left_ms(&st) > 0 });
        }
        Ok(v)
    }

    /// Finish it: in this phone, or going on in Quill Cloud (`far`).
    pub fn meeting_recover(self: Arc<Self>, id: String, far: bool) -> Result<Arc<Recording>> {
        let me = self.inner()?;
        let dir = lost(&me, &id)?;
        let st = journal::read(&dir).map_err(anyhow::Error::from)?;
        let of = |k: &str| st.meta[k].as_str().unwrap_or_default().to_string();
        let started = st.meta["startedMs"].as_i64().unwrap_or(st.created_ms);
        let (mut at, title) = ((of("pageId"), of("blockId")), of("title"));
        // Its page went away meanwhile.
        if self.read(|s| Ok(s.page_meta(&at.0)?.is_none_or(|p| p.trashed_at.is_some()) || block_of(s, &at.0, &at.1).is_err()))? {
            at = self.write(|s| make(s, None, &title, started))?;
        }
        let heard = st.far_until > 0 && far::left_ms(&st) == 0;
        let (loader, model) = if far || heard { cloudy() } else { self.ears()? };
        Ok(self.go(dir, at, title, started, model, if far && !heard { How::Far } else { How::Recover }, loader, far)?)
    }

    /// This notebook lets its recordings go to Quill Cloud.
    pub fn meet_cloud_allowed(&self) -> Result<bool> {
        let me = self.inner()?;
        self.read(|s| crate::quill::may_send(&me, s, What::Voice))
    }

    pub fn meet_cloud_allow(&self) -> Result<()> {
        let me = self.inner()?;
        self.write(|s| crate::quill::let_send(&me, s, What::Voice))
    }

    /// Without its audio, for good.
    pub fn meeting_forget(&self, id: String) -> Result<()> {
        let dir = lost(&*self.inner()?, &id)?;
        // Nobody is to wait for it any more.
        if let Ok(st) = journal::read(&dir) {
            let of = |k: &str| st.meta[k].as_str().unwrap_or_default().to_string();
            let _ = self.edit_meeting(&of("pageId"), &of("blockId"), meeting::clear_recorder);
        }
        Ok(std::fs::remove_dir_all(dir).map_err(anyhow::Error::from)?)
    }
}

fn lost(me: &Inner, id: &str) -> Res<PathBuf> {
    journal::list(&me.sessions()).into_iter().find(|(i, _)| i == id).map(|(_, d)| d).context("no such recording")
}

// ------------------------------------------------------------------ the meetings there are

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum MeetingLook {
    /// Prepared, with nothing recorded.
    Empty,
    /// Another device is recording it.
    Elsewhere,
    /// Only the audio.
    Audio,
    Heard,
    Summed,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct MeetingItem {
    pub page: String,
    pub block: String,
    pub title: String,
    pub at_ms: i64,
    pub duration_ms: i64,
    pub look: MeetingLook,
    /// Of its summary.
    pub line: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum AudioLook {
    None,
    Here,
    /// In another device: the audio is not synchronised, or has not arrived.
    Away,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct MeetingMark {
    pub id: String,
    pub at_ms: i64,
    pub kind: String,
    pub name: String,
    pub label: String,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct MeetingAction {
    pub title: String,
    /// Who and when, in words.
    pub note: String,
    /// The task made from it.
    pub task: Option<String>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct MeetingPoint {
    pub text: String,
    pub at_ms: Option<i64>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct MeetingSeen {
    pub title: String,
    pub at_ms: i64,
    pub duration_ms: i64,
    pub look: MeetingLook,
    pub audio: AudioLook,
    pub writable: bool,
    pub narrative: String,
    pub points: Vec<String>,
    pub decisions: Vec<MeetingPoint>,
    pub actions: Vec<MeetingAction>,
    /// Who wrote the summary.
    pub by: Option<String>,
    pub marks: Vec<MeetingMark>,
    pub turns: Vec<Turn>,
    /// Who speaks, when it was told by the voice.
    pub voices: Vec<MeetingVoice>,
}

fn look(m: &Meeting, me: &str) -> MeetingLook {
    if !m.summary.is_empty() {
        MeetingLook::Summed
    } else if m.segments.iter().any(|s| !s.text.trim().is_empty()) {
        MeetingLook::Heard
    } else if m.audio.is_some() {
        MeetingLook::Audio
    } else if m.elsewhere(me, now_ms()).is_some() {
        MeetingLook::Elsewhere
    } else {
        MeetingLook::Empty
    }
}

fn title_of(m: &Meeting, page: &str) -> String {
    m.title.clone().filter(|t| !t.trim().is_empty()).unwrap_or_else(|| page.into())
}

/// A stretch of the audio of a meeting, read as it plays.
#[derive(uniffi::Object)]
pub struct MeetingAudio {
    /// Where somebody speaks.
    spoken: Vec<(i64, i64)>,
    from: Mutex<Box<dyn ReadSeek>>,
    at: wav::Layout,
}

#[uniffi::export]
impl MeetingAudio {
    pub fn rate(&self) -> u32 {
        self.at.rate
    }

    pub fn channels(&self) -> u32 {
        self.at.channels.into()
    }

    pub fn length_ms(&self) -> i64 {
        (self.at.frames() * 1000 / u64::from(self.at.rate)) as i64
    }

    /// Skipping silences: where to go from `ms`, when nobody speaks there for a while.
    pub fn quiet(&self, ms: i64) -> Option<i64> {
        meeting::skip_silence(&self.spoken, ms)
    }

    /// 16-bit samples from a frame on; fewer at the end, none past it.
    pub fn read(&self, frame: u64, frames: u32) -> Result<Vec<u8>> {
        let n = self.at.frames().saturating_sub(frame).min(frames.into());
        let mut b = vec![0u8; (n * self.at.frame_bytes()) as usize];
        let mut f = lock(&self.from);
        f.seek(SeekFrom::Start(self.at.data_start + frame * self.at.frame_bytes())).and_then(|_| f.read_exact(&mut b)).map_err(anyhow::Error::from)?;
        Ok(b)
    }
}

/// A summary being made.
#[derive(uniffi::Object)]
pub struct Summing {
    cancel: CancelToken,
    done: AtomicUsize,
    total: AtomicUsize,
}

#[uniffi::export]
impl Summing {
    #[uniffi::constructor]
    #[allow(clippy::new_without_default)]
    pub fn new() -> Arc<Summing> {
        Arc::new(Summing { cancel: CancelToken::new(), done: AtomicUsize::new(0), total: AtomicUsize::new(1) })
    }

    pub fn cancel(&self) {
        self.cancel.cancel();
    }

    /// 0 to 1.
    pub fn part(&self) -> f32 {
        self.done.load(Ordering::Relaxed) as f32 / self.total.load(Ordering::Relaxed).max(1) as f32
    }
}

#[uniffi::export]
impl Notebook {
    /// The newest first.
    pub fn meetings(&self) -> Result<Vec<MeetingItem>> {
        self.read(|s| {
            let me = s.actor().device;
            let mut v: Vec<MeetingItem> = s
                .meeting_blocks()?
                .iter()
                .filter_map(|r| {
                    let m = Meeting::from_block(&r.block)?;
                    Some(MeetingItem {
                        page: r.page_id.clone(),
                        block: r.block.id.clone(),
                        title: title_of(&m, &r.page_title),
                        at_ms: m.started_at_ms.or(r.page_created_ms).or(r.page_edited_ms).unwrap_or_default(),
                        duration_ms: m.duration_ms.unwrap_or_default(),
                        look: look(&m, &me),
                        line: m.summary_line(),
                    })
                })
                .collect();
            v.sort_by_key(|m| std::cmp::Reverse(m.at_ms));
            Ok(v)
        })
    }

    pub fn meeting(&self, page: String, block: String) -> Result<MeetingSeen> {
        let writable = self.page(page.clone())?.writable;
        self.read(|s| {
            let m = Meeting::from_block(&block_of(s, &page, &block)?).context("not a meeting")?;
            let audio = match m.audio.as_deref().map(attachment_hash_from_path) {
                None => AudioLook::None,
                Some(Some(h)) if s.attachment_info(&h)?.is_some() => AudioLook::Here,
                Some(_) => AudioLook::Away,
            };
            Ok(MeetingSeen {
                title: m.title.clone().unwrap_or_default(),
                at_ms: m.started_at_ms.unwrap_or_default(),
                duration_ms: m.duration_ms.unwrap_or_default(),
                look: look(&m, &s.actor().device),
                audio,
                writable,
                narrative: m.summary.narrative.clone(),
                points: m.summary.key_points.clone(),
                decisions: m.summary.decisions.iter().map(|d| MeetingPoint { text: d.text.clone(), at_ms: d.at_ms }).collect(),
                actions: m
                    .summary
                    .actions
                    .iter()
                    .map(|a| MeetingAction { title: a.title.clone(), note: [a.assignee.as_deref(), a.due.as_deref()].into_iter().flatten().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" · "), task: a.task_block_id.clone() })
                    .collect(),
                by: m.summary_by.as_ref().map(|b| b.label.clone()),
                marks: m.bookmarks.iter().map(|b| MeetingMark { id: b.id.clone(), at_ms: b.at_ms, kind: b.kind.stored().into(), name: b.kind.label().into(), label: b.label.clone() }).collect(),
                voices: voices::of_meeting(s, &block, &m.segments)?,
                turns: m.segments.iter().cloned().map(turn).collect(),
            })
        })
    }

    pub fn meeting_audio(&self, page: String, block: String) -> Result<Arc<MeetingAudio>> {
        self.read(|s| {
            let m = Meeting::from_block(&block_of(s, &page, &block)?).context("not a meeting")?;
            let h = m.audio.as_deref().and_then(attachment_hash_from_path).context("no audio")?;
            let mut from = s.open_attachment_seekable(&h)?;
            let at = wav::layout(&mut from)?;
            ensure!(at.tag == 1 && at.bits == 16, "not 16-bit audio");
            Ok(Arc::new(MeetingAudio { spoken: meeting::speech_spans(&m.segments), from: Mutex::new(from), at }))
        })
    }

    /// Its name, and that of its page when it had the same.
    pub fn meeting_rename(&self, page: String, block: String, title: String) -> Result<()> {
        let title = title.trim().to_string();
        self.change(&page, None, |s| {
            let mut b = block_of(s, &page, &block)?;
            let was = Meeting::from_block(&b).and_then(|m| m.title).unwrap_or_default();
            meeting::set_title(&mut b, &title);
            put(s, &page, b)?;
            if s.page_meta(&page)?.is_some_and(|p| p.title == was) {
                s.rename_page(&page, &title)?;
            }
            Ok(())
        })
    }

    /// The meeting, and its page when it has nothing else: that goes to the trash. In a page with more, the page keeps a
    /// version with it.
    pub fn meeting_delete(&self, page: String, block: String) -> Result<()> {
        let live = lock(&self.inner()?.hearing.live).clone();
        if live.is_some_and(|r| { let n = r.now(); n.block == block && !matches!(n.look, RecordLook::Done | RecordLook::Failed | RecordLook::Dropped) }) {
            return Err(anyhow::anyhow!(tr("mobile-meet-busy".into())).into());
        }
        let all = self.read(|s| Ok(s.load_blocks(&page)?))?;
        if all.iter().all(|b| b.id == block || (b.kind == "paragraph" && b.text.trim().is_empty())) {
            return self.trash_page(page).map(|_| ());
        }
        self.change(&page, None, |s| {
            s.create_snapshot(&page, folio_store::SnapshotReason::Manual, None)?;
            s.delete_block(&page, &block)?;
            Ok(())
        })
    }

    pub fn meeting_unmark(&self, page: String, block: String, mark: String) -> Result<()> {
        self.edit_meeting(&page, &block, |b| meeting::remove_bookmark(b, &mark))
    }

    /// The words of a turn. Empty: it goes away.
    pub fn meeting_correct(&self, page: String, block: String, turn: u32, text: String) -> Result<()> {
        self.edit_meeting(&page, &block, |b| meeting::edit_segment(b, turn as usize, Some(&text), None))
    }

    /// The name of a speaker, everywhere.
    pub fn meeting_speaker(&self, page: String, block: String, old: String, new: String) -> Result<()> {
        let new = new.trim().to_string();
        self.edit_meeting(&page, &block, |b| meeting::rename_speaker(b, &old, &new))?;
        self.write(|s| Ok(s.voice_meeting_relabel(&block, &old, &new).map(|_| ())?))
    }

    /// What was agreed becomes a task of its page, once.
    pub fn meeting_task(&self, page: String, block: String, action: u32) -> Result<()> {
        self.change(&page, None, |s| {
            let mut b = block_of(s, &page, &block)?;
            let m = Meeting::from_block(&b).context("not a meeting")?;
            let a = m.summary.actions.get(action as usize).context("no such action")?;
            let id = format!("{page}_{}", uuid());
            ensure!(meeting::set_action_task(&mut b, action as usize, &id), "it was one already");
            let t = crate::meeting_more::task_text(&a.title, a.assignee.as_deref(), a.due.as_deref(), &page, &block);
            crate::page::put(s, &page, Some(&block), "task", &t, &id)?;
            put(s, &page, b)
        })
    }

    /// Only the audio goes; what was said stays.
    pub fn meeting_silence(&self, page: String, block: String) -> Result<()> {
        self.write(|s| {
            crate::meeting_more::silence(s, &page, &block)
        })
    }

    /// The summary, with what Quill answers with on this phone. It waits for it.
    pub fn meeting_sum(&self, page: String, block: String, how: Arc<Summing>) -> Result<()> {
        let me = self.inner()?;
        let (out, by) = crate::quill::sum_up(&me, self, |s| {
            let b = block_of(s, &page, &block)?;
            let name = s.page_meta(&page)?.map(|p| p.title).unwrap_or_default();
            Ok((Meeting::from_block(&b).context("not a meeting")?, name))
        }, &how.cancel, &mut |done, total| {
            how.done.store(done, Ordering::Relaxed);
            how.total.store(total, Ordering::Relaxed);
        })?;
        self.edit_meeting(&page, &block, |b| {
            meeting::set_summary(b, &folio_quill::meeting_ai::summary_of(&out), &by);
            // Who the generic ones may be: it is asked, never put by itself.
            if let Some(m) = Meeting::from_block(b) {
                meeting::set_speaker_hints(b, &folio_quill::meeting_ai::hints_of(&out, &m));
            }
            true
        })
    }
}

impl Notebook {
    pub(crate) fn edit_meeting(&self, page: &str, block: &str, f: impl FnOnce(&mut Block) -> bool) -> Result<()> {
        self.change(page, None, |s| {
            let mut b = block_of(s, page, block)?;
            if f(&mut b) {
                put(s, page, b)?;
            }
            Ok(())
        })
    }
}
