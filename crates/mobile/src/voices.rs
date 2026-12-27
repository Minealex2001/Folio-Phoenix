//! Who speaks, on the phone: the voices of a recording told apart at its end (sherpa-onnx, as on a computer, but of the only
//! track there is), and «Voces conocidas» of the notebook. The switches are those the person's devices share
//! (`settings::LOOKS`): the app says them (`Folio::settings_say`).

use anyhow::{Context as _, Result as Res, ensure};
use folio_core::Block;
use folio_core::meeting::{self, Meeting, Segment};
use folio_meeting::proto::{Lane, VoicePrint, is_generic_speaker};
use folio_meeting::session::Split;
use folio_meeting::{models, voices as print};
use folio_quill::voices::{apply_known, attendees, heard_label, recognise_in, stats_label};
use folio_store::attachments::attachment_hash_from_path;
use folio_store::{NameAs, Store, VOICE_KNOWN, VOICE_NAMED, VOICE_PROPOSED, VOICE_SHORT, VoicesUndo};
use std::sync::{Arc, Mutex};

use crate::meeting::{block_of, put};
use crate::notebook::{Notebook, now_ms};
use crate::{Folio, Inner, Problem, Result, lock};

/// Telling voices apart, on this phone.
#[derive(Clone, Debug, uniffi::Record)]
pub struct EarVoices {
    pub bytes: u64,
    /// Of them, already here.
    pub done: u64,
    pub ready: bool,
    pub going: bool,
    pub trouble: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum VoiceLook {
    /// A saved voice gave it its name.
    Known,
    /// It is like a saved one: it is asked.
    Maybe,
    New,
    /// Somebody named it.
    Named,
    /// It spoke too little to be remembered.
    Short,
}

/// Somebody who speaks in a meeting.
#[derive(Clone, Debug, uniffi::Record)]
pub struct MeetingVoice {
    /// What it is asked for by.
    pub speaker: String,
    /// What its lines say.
    pub label: String,
    pub look: VoiceLook,
    /// The saved voice.
    pub name: Option<String>,
    /// Some seconds of it, in the recording.
    pub from_ms: Option<i64>,
    pub to_ms: Option<i64>,
    pub undo: bool,
}

/// A voice of the notebook.
#[derive(Clone, Debug, uniffi::Record)]
pub struct SavedVoice {
    pub id: i64,
    pub name: String,
    /// «9 reuniones · 14 min de voz».
    pub facts: String,
    /// «hace 3 semanas».
    pub heard: String,
    /// It was heard in few meetings yet.
    pub learning: bool,
    /// Where it can be listened to: the page, the block and the stretch.
    pub page: Option<String>,
    pub block: Option<String>,
    pub from_ms: i64,
    pub to_ms: i64,
}

/// What brings back a voice that was forgotten, or two that were made one.
#[derive(uniffi::Object)]
pub struct VoicesBack(Mutex<Option<VoicesUndo>>);

impl Inner {
    fn splits(&self) -> bool {
        self.on("meet/speakers")
    }

    /// With what the voices of the microphone are told apart. `None`: it is off, or its models are not here.
    #[cfg(any(target_os = "android", feature = "sherpa"))]
    pub(crate) fn split(&self) -> Option<Split> {
        let dir = self.models();
        let all = &models::SPEAKER_MODELS;
        if !self.splits() || !crate::meeting::able() || all.iter().any(|m| models::on_disk(&dir, m) != models::OnDisk::Ready) {
            return None;
        }
        let m = folio_meeting::proto::SpeakerModels { segmentation: models::path(&dir, &all[0]), embedding: models::path(&dir, &all[1]), community1: None };
        let threads = (std::thread::available_parallelism().map_or(4, |n| n.get()) / 2).clamp(2, 4) as i32;
        Some((Lane::Mic, Box::new(move || folio_meeting::sherpa::load(&m, threads, None))))
    }

    /// Tests: who speaks is told by how loud (`<data>/voices.txt` has to exist).
    #[cfg(not(any(target_os = "android", feature = "sherpa")))]
    pub(crate) fn split(&self) -> Option<Split> {
        (self.splits() && self.data.join("voices.txt").exists()).then(|| (Lane::Mic, Box::new(|| Ok(Box::new(folio_meeting::speakers::testing::Loudness) as Box<dyn folio_meeting::speakers::Diarizer>)) as folio_meeting::speakers::DiarLoader))
    }

    pub(crate) fn recognises(&self) -> bool {
        self.on("meet/voicesRecognise")
    }

    pub(crate) fn guests_first(&self) -> bool {
        self.on("meet/voicesAttendeesFirst")
    }
}

/// The names of the voices that are known, on what was just written of the meeting. `names`: what each speaker of the engine is
/// called on the lines, where somebody had already said it ([`meeting::keep_names`]).
pub(crate) fn recognise(s: &mut Store, page: &str, b: &mut Block, prints: &[VoicePrint], names: &[(String, String)], guests_first: bool) -> Res<()> {
    let guests = Meeting::from_block(b).and_then(|m| m.external).map(|e| attendees(s, &e)).unwrap_or_default();
    let block = b.id.clone();
    let a = recognise_in(s, &block, page, prints, &guests, guests_first)?;
    apply_known(b, &a, names);
    // One that already had a name keeps it: its row says so.
    for (speaker, name) in names.iter().filter(|(a, b)| a != b && !is_generic_speaker(b)) {
        if prints.iter().any(|p| p.speaker == *speaker) {
            s.voice_meeting_name(&block, speaker, &NameAs::Name { name: name.clone(), remember: false })?;
        }
    }
    Ok(())
}

/// Not compared: who speaks is kept all the same, to be able to remember them.
pub(crate) fn only_kept(s: &mut Store, page: &str, block: &str, prints: &[VoicePrint]) -> Res<()> {
    let rows: Vec<_> = prints
        .iter()
        .map(|p| folio_store::NewMeetingVoice { speaker: p.speaker.clone(), model: p.model.clone(), vector: p.vector.clone(), speech_ms: p.speech_ms, sample: p.sample, state: if p.speech_ms < print::MIN_SPEECH_MS { VOICE_SHORT } else { folio_store::VOICE_NEW }.into(), voice_id: None })
        .collect();
    s.voices_record_meeting(block, page, &rows)
}

pub(crate) fn of_meeting(s: &Store, block: &str, said: &[Segment]) -> Res<Vec<MeetingVoice>> {
    let mut v: Vec<MeetingVoice> = s
        .voice_meeting_rows(block)?
        .into_iter()
        // Its lines went away.
        .filter(|r| said.iter().any(|t| t.speaker == r.label))
        .map(|r| MeetingVoice {
            look: match r.state.as_str() {
                VOICE_KNOWN => VoiceLook::Known,
                VOICE_PROPOSED if r.voice_name.is_some() => VoiceLook::Maybe,
                VOICE_NAMED => VoiceLook::Named,
                VOICE_SHORT => VoiceLook::Short,
                _ => VoiceLook::New,
            },
            speaker: r.speaker,
            label: r.label,
            name: r.voice_name,
            from_ms: r.sample.map(|s| s.0),
            to_ms: r.sample.map(|s| s.1),
            undo: r.can_undo,
        })
        .collect();
    v.sort_by_key(|v| said.iter().position(|t| t.speaker == v.label));
    Ok(v)
}

#[uniffi::export]
impl Folio {
    pub fn ear_voices(&self) -> EarVoices {
        let me = &self.0;
        let dir = me.models();
        let gets = lock(&me.hearing.gets);
        let mut e = EarVoices { bytes: 0, done: 0, ready: true, going: false, trouble: None };
        for m in &models::SPEAKER_MODELS {
            let get = gets.iter().find(|d| d.model.id == m.id);
            let state = get.map(|d| d.state());
            let going = state == Some(models::DlState::Running);
            e.bytes += m.bytes;
            e.going |= going;
            match models::on_disk(&dir, m) {
                models::OnDisk::Ready => e.done += m.bytes,
                disk => {
                    e.ready = false;
                    e.done += match (get, disk) {
                        (Some(d), _) if going => d.progress().0,
                        (_, models::OnDisk::Partial(n)) => n,
                        _ => 0,
                    };
                }
            }
            if let Some(models::DlState::Failed(why)) = state {
                e.trouble = Some(why);
            }
        }
        e
    }

    pub fn ear_voices_get(&self) {
        let me = &self.0;
        let dir = me.models();
        let mut gets = lock(&me.hearing.gets);
        for m in models::SPEAKER_MODELS.iter().filter(|m| models::on_disk(&dir, m) != models::OnDisk::Ready) {
            gets.retain(|d| d.model.id != m.id);
            gets.push(models::Download::start(&dir, m, models::BASE_URL));
        }
    }

    pub fn ear_voices_stop(&self) {
        lock(&self.0.hearing.gets).retain(|d| models::SPEAKER_MODELS.iter().all(|m| m.id != d.model.id));
    }

    pub fn ear_voices_drop(&self) -> Result<()> {
        self.ear_voices_stop();
        for m in &models::SPEAKER_MODELS {
            models::delete(&self.0.models(), m).map_err(anyhow::Error::from)?;
        }
        Ok(())
    }
}

#[uniffi::export]
impl Notebook {
    /// Who a speaker is, on all their lines. `remember`: so that they are known in other meetings of this notebook.
    pub fn voice_name(&self, page: String, block: String, speaker: String, name: String, remember: bool) -> Result<()> {
        let name = name.trim().to_string();
        self.voice(&page, &block, &speaker, |s| Ok(s.voice_meeting_name(&block, &speaker, &NameAs::Name { name, remember })?.label))
    }

    /// Yes: it is who it seems to be.
    pub fn voice_yes(&self, page: String, block: String, speaker: String) -> Result<()> {
        self.voice(&page, &block, &speaker, |s| {
            let id = s.voice_meeting_rows(&block)?.into_iter().find(|r| r.speaker == speaker).and_then(|r| r.voice_id).context("nobody was offered")?;
            Ok(s.voice_meeting_name(&block, &speaker, &NameAs::Voice(id))?.label)
        })
    }

    /// No, it is not.
    pub fn voice_no(&self, page: String, block: String, speaker: String) -> Result<()> {
        self.voice(&page, &block, &speaker, |s| s.voice_meeting_reject(&block, &speaker))
    }

    /// As it was before the last of the three above.
    pub fn voice_back(&self, page: String, block: String, speaker: String) -> Result<()> {
        self.voice(&page, &block, &speaker, |s| s.voice_meeting_undo(&block, &speaker)?.context("there was nothing to undo"))
    }

    /// The saved ones, the last heard first.
    pub fn voices(&self) -> Result<Vec<SavedVoice>> {
        self.read(|s| {
            let mut all = s.voices_list()?;
            all.sort_by_key(|v| std::cmp::Reverse(v.heard_at));
            Ok(all
                .into_iter()
                .map(|v| {
                    let at = v.last_page.clone().zip(v.last_meeting.clone()).zip(v.sample).filter(|((p, b), _)| sounds(s, p, b));
                    SavedVoice {
                        id: v.id,
                        facts: stats_label(&v),
                        heard: heard_label(v.heard_at, now_ms()),
                        learning: v.learning(),
                        name: v.name,
                        page: at.as_ref().map(|a| a.0.0.clone()),
                        block: at.as_ref().map(|a| a.0.1.clone()),
                        from_ms: at.as_ref().map_or(0, |a| a.1.0),
                        to_ms: at.as_ref().map_or(0, |a| a.1.1),
                    }
                })
                .collect())
        })
    }

    pub fn voice_rename(&self, id: i64, name: String) -> Result<()> {
        self.write(|s| Ok(s.voices_rename(id, name.trim()).map(|_| ())?))
    }

    /// Two that are the same person: `keep` stays, with its name.
    pub fn voices_merge(&self, keep: i64, drop: i64) -> Result<Arc<VoicesBack>> {
        self.write(|s| {
            let name = s.voice_get(keep)?.context("the voice is gone")?.name;
            Ok(Arc::new(VoicesBack(Mutex::new(Some(s.voices_merge(keep, drop, &name)?)))))
        })
    }

    pub fn voice_forget(&self, id: i64) -> Result<Arc<VoicesBack>> {
        self.write(|s| Ok(Arc::new(VoicesBack(Mutex::new(Some(s.voices_forget(id)?))))))
    }

    pub fn voices_restore(&self, back: Arc<VoicesBack>) -> Result<()> {
        let Some(u) = lock(&back.0).take() else { return Ok(()) };
        self.write(|s| Ok(s.voices_restore(&u)?))
    }

    /// For good.
    pub fn voices_forget_all(&self) -> Result<()> {
        self.write(|s| Ok(s.voices_forget_all().map(|_| ())?))
    }
}

/// The audio of that meeting is in this phone.
fn sounds(s: &Store, page: &str, block: &str) -> bool {
    let audio = || {
        let h = attachment_hash_from_path(&Meeting::from_block(&block_of(s, page, block).ok()?)?.audio?)?;
        s.attachment_info(&h).ok()?
    };
    audio().is_some()
}

impl Notebook {
    /// Change what is known of a speaker, and the name of their lines with it.
    fn voice(&self, page: &str, block: &str, speaker: &str, f: impl FnOnce(&mut Store) -> Res<String>) -> std::result::Result<(), Problem> {
        self.change(page, None, |s| {
            let was = s.voice_meeting_rows(block)?.into_iter().find(|r| r.speaker == speaker).context("no such speaker")?.label;
            let now = f(s)?;
            ensure!(!now.is_empty(), "no name");
            let mut b = block_of(s, page, block)?;
            if was != now && meeting::rename_speaker(&mut b, &was, &now) {
                put(s, page, b)?;
            }
            Ok(())
        })
    }
}
