//! What a computer does with a meeting besides recording it, on the phone: who talked, later marks, what comes out of it, its
//! audio cut or gone after a time, the names Quill guesses, and the help while it goes on.

use anyhow::{Context as _, Result as Res, ensure};
use folio_core::meeting::{self, Bookmark, BookmarkType, Filter, Meeting, Retention};
use folio_core::Block;
use crate::page::plain;
use folio_quill::meeting_ai::{ActionOut, Line, MeetingInput, live};
use folio_store::Store;
use folio_store::attachments::attachment_hash_from_path;
use serde_json::json;

use crate::meeting::{RecordLook, Recording, put, uuid};
use crate::notebook::{Notebook, now_ms};
use crate::rich::block_of;
use crate::{Result, lock};

/// How much one person talked.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct MeetingTalk {
    pub speaker: String,
    /// 0 to 1.
    pub share: f32,
    /// «12:03 · 45 %».
    pub much: String,
    /// «8 intervenciones · la más larga, 1:20».
    pub facts: String,
}

/// «Hablante 1 es Luis», as Quill thinks.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct MeetingHint {
    pub label: String,
    pub name: String,
    pub why: String,
}

/// Which meetings are wanted.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct MeetingAsk {
    pub text: String,
    pub open_actions: bool,
    pub marks: bool,
    pub person: Option<String>,
    pub tag: Option<String>,
}

/// Those there are to choose from.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct MeetingKeys {
    pub people: Vec<String>,
    pub tags: Vec<String>,
}

fn meeting_of(s: &Store, page: &str, block: &str) -> Res<(Block, Meeting)> {
    let b = block_of(s, page, block)?;
    let m = Meeting::from_block(&b).context("not a meeting")?;
    Ok((b, m))
}

/// The audio leaves the meeting. What was said stays.
pub(crate) fn silence(s: &mut Store, page: &str, block: &str) -> Res<()> {
    let mut b = block_of(s, page, block)?;
    let Some(at) = meeting::remove_audio(&mut b, now_ms()) else { return Ok(()) };
    put(s, page, b)?;
    s.voices_audio_gone(block)?;
    if let Some(h) = attachment_hash_from_path(&at) {
        s.remove_attachment_ref(&h, page, block)?;
    }
    Ok(())
}

/// The block of a task for something someone took on.
pub(crate) fn task_text(title: &str, assignee: Option<&str>, due: Option<&str>, page: &str, block: &str) -> String {
    let mut t = json!({ "v": 4, "title": title, "status": "todo" });
    if let Some(d) = due.and_then(folio_store::queries::normalize_due) {
        t["dueDate"] = d.into();
    }
    if let Some(w) = assignee.filter(|w| !w.is_empty()) {
        t["assignee"] = w.into();
    }
    t["createdFromBlockId"] = block.into();
    t["aiContextPageId"] = page.into();
    t.to_string()
}

#[uniffi::export]
impl Notebook {
    /// Who talked and how much, from most to least. Empty with one voice: there is nothing to compare.
    pub fn meeting_talk(&self, page: String, block: String) -> Result<Vec<MeetingTalk>> {
        self.read(|s| {
            let l = meeting::talk(&meeting_of(s, &page, &block)?.1.segments);
            Ok(if l.len() < 2 { Vec::new() } else { l.iter().map(|t| MeetingTalk { speaker: t.speaker.clone(), share: t.share, much: t.much(), facts: t.facts() }).collect() })
        })
    }

    pub fn meeting_hints(&self, page: String, block: String) -> Result<Vec<MeetingHint>> {
        self.read(|s| Ok(meeting_of(s, &page, &block)?.1.live_hints().into_iter().map(|h| MeetingHint { label: h.label, name: h.name, why: h.why }).collect()))
    }

    /// Yes or no to what Quill thinks of one of them.
    pub fn meeting_hint(&self, page: String, block: String, label: String, yes: bool) -> Result<()> {
        self.edit_meeting(&page, &block, |b| {
            let found = Meeting::from_block(b).and_then(|m| m.live_hints().into_iter().find(|h| h.label == label));
            let named = found.filter(|_| yes).is_some_and(|h| meeting::rename_speaker(b, &h.label, &h.name));
            meeting::remove_speaker_hint(b, &label) || named
        })
    }

    /// A mark once it is over.
    pub fn meeting_mark(&self, page: String, block: String, at_ms: i64, kind: String, label: String) -> Result<()> {
        self.edit_meeting(&page, &block, |b| {
            let id = meeting::new_bookmark_id(b, at_ms);
            let label = label.trim().chars().take(meeting::BOOKMARK_LABEL_MAX).collect();
            meeting::add_bookmark(b, &Bookmark { id, at_ms, kind: BookmarkType::parse(Some(&kind)), label, created_at_ms: Some(now_ms()) });
            true
        })
    }

    pub fn meeting_remark(&self, page: String, block: String, mark: String, kind: String, label: String) -> Result<()> {
        self.edit_meeting(&page, &block, |b| meeting::update_bookmark(b, &mark, Some(BookmarkType::parse(Some(&kind))), Some(&label)))
    }

    /// Who said one of the turns, and only that one.
    pub fn meeting_said_by(&self, page: String, block: String, turn: u32, speaker: String) -> Result<()> {
        self.edit_meeting(&page, &block, |b| meeting::edit_segment(b, turn as usize, None, Some(speaker.trim())))
    }

    /// All of it as Markdown. `at`: when it was, in words.
    pub fn meeting_markdown(&self, page: String, block: String, at: Option<String>) -> Result<String> {
        self.read(|s| {
            let m = meeting_of(s, &page, &block)?.1;
            let page = s.page_meta(&page)?.map(|p| p.title).unwrap_or_default();
            Ok(meeting::export_markdown(m.title.as_deref().filter(|t| !t.trim().is_empty()).unwrap_or(&page), at.as_deref(), &m))
        })
    }

    /// Its audio, readable, at `path`: for another app.
    pub fn meeting_sound(&self, page: String, block: String, path: String) -> Result<()> {
        let h = self.read(|s| meeting_of(s, &page, &block)?.1.audio.as_deref().and_then(attachment_hash_from_path).context("no audio"))?;
        self.file_out(h, path)
    }

    /// Only what goes from `from_ms` to `to_ms` stays. Not undone.
    pub fn meeting_cut(&self, page: String, block: String, from_ms: i64, to_ms: i64) -> Result<()> {
        let dir = self.inner()?.data.join("cut");
        std::fs::create_dir_all(&dir).map_err(anyhow::Error::from)?;
        let to = dir.join(format!("{}.wav", uuid()));
        let r = self.write(|s| {
            let (mut b, m) = meeting_of(s, &page, &block)?;
            let was = m.audio.as_deref().and_then(attachment_hash_from_path).context("no audio")?;
            let len = folio_meeting::wav::cut_wav(s.open_attachment_seekable(&was)?, from_ms, to_ms, &to)?;
            let (_, at, _) = crate::rich::keep_file(s, &to)?;
            let now = attachment_hash_from_path(&at).context("no audio")?;
            s.add_attachment_ref(&now, &page, &block)?;
            ensure!(meeting::trim_recording(&mut b, from_ms, from_ms + len), "it was not cut");
            b.extra.insert("url".into(), at.into());
            put(s, &page, b)?;
            if now != was {
                s.remove_attachment_ref(&was, &page, &block)?;
            }
            Ok(())
        });
        let _ = std::fs::remove_file(&to);
        r
    }

    /// The blocks of those that have it.
    pub fn meetings_find(&self, ask: MeetingAsk) -> Result<Vec<String>> {
        let f = Filter { open_actions: ask.open_actions, bookmarks: ask.marks, person: ask.person, tag: ask.tag, query: ask.text.trim().into() };
        self.read(|s| Ok(s.meeting_blocks()?.into_iter().filter(|r| Meeting::from_block(&r.block).is_some_and(|m| f.accepts(&m, &r.page_title))).map(|r| r.block.id).collect()))
    }

    pub fn meetings_keys(&self) -> Result<MeetingKeys> {
        self.read(|s| {
            let (mut people, mut tags) = (std::collections::BTreeSet::new(), std::collections::BTreeSet::new());
            for m in s.meeting_blocks()?.iter().filter_map(|r| Meeting::from_block(&r.block)) {
                people.extend(m.speakers());
                tags.extend(m.tags);
            }
            Ok(MeetingKeys { people: people.into_iter().filter(|p| !p.is_empty()).collect(), tags: tags.into_iter().collect() })
        })
    }

    /// The audio that has been kept for as long as was said (`Retention::key`) goes. Says how many.
    pub fn meetings_tidy(&self, keep: String) -> Result<u32> {
        let Some(days) = Retention::from_key(&keep).and_then(Retention::keep_days) else { return Ok(0) };
        let now = now_ms();
        let old: Vec<(String, String)> = self.read(|s| {
            let mut v = Vec::new();
            for r in s.meeting_blocks()? {
                let Some(m) = Meeting::from_block(&r.block) else { continue };
                let here = m.audio.as_deref().and_then(attachment_hash_from_path).is_some_and(|h| s.attachment_info(&h).is_ok_and(|i| i.is_some()));
                if here && meeting::audio_expired(m.started_at_ms.or(r.page_created_ms), Some(days), now) {
                    v.push((r.page_id, r.block.id));
                }
            }
            Ok(v)
        })?;
        // Somebody who only reads keeps them.
        if old.is_empty() || !self.read(|s| Ok(s.may(folio_store::roles::Action::Edit)))? {
            return Ok(0);
        }
        self.write(|s| {
            for (page, block) in &old {
                silence(s, page, block)?;
            }
            Ok(old.len() as u32)
        })
    }
}

// ------------------------------------------------------------------ the help while it goes on

/// What Quill has said so far.
#[derive(Default)]
pub(crate) struct Help {
    asked: bool,
    suggestions: Vec<String>,
    /// The commitment, and whether its task was made.
    commitments: Vec<(ActionOut, bool)>,
    /// Taken away: they are not noted again.
    gone: Vec<ActionOut>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Commitment {
    pub title: String,
    /// Who, when and at which minute.
    pub note: String,
    pub made: bool,
}

/// A point of the «Orden del día» of the page.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct AgendaPoint {
    pub id: String,
    pub text: String,
    pub done: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct HelpNow {
    pub asked: bool,
    pub suggestions: Vec<String>,
    pub commitments: Vec<Commitment>,
    pub agenda: Vec<AgendaPoint>,
}

/// The list under the heading of the agenda.
fn agenda(blocks: &[Block]) -> Vec<AgendaPoint> {
    let Some(at) = blocks.iter().position(|b| matches!(b.kind.as_str(), "h1" | "h2" | "h3") && meeting::is_agenda(&b.text)) else { return Vec::new() };
    blocks[at + 1..]
        .iter()
        .skip_while(|b| b.kind == "paragraph" && b.text.trim().is_empty())
        .take_while(|b| matches!(b.kind.as_str(), "bullet" | "numbered" | "todo"))
        .filter(|b| !b.text.trim().is_empty())
        .map(|b| AgendaPoint { id: b.id.clone(), text: plain(&b.text), done: b.kind == "todo" && b.checked == Some(true) })
        .collect()
}

#[uniffi::export]
impl Recording {
    pub fn help(&self) -> HelpNow {
        let page = self.now().page;
        let agenda = self.nb.read(|s| Ok(agenda(&s.load_blocks(&page)?))).unwrap_or_default();
        let h = lock(&self.help);
        let commitments = h
            .commitments
            .iter()
            .map(|(c, made)| Commitment { title: c.title.clone(), note: [c.assignee.clone(), c.due.as_deref().map(|d| folio_store::queries::normalize_due(d).map_or_else(|| d.to_string(), crate::put::today_words)), c.at_ms.map(meeting::clock)].into_iter().flatten().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" · "), made: *made })
            .collect();
        HelpNow { asked: h.asked, suggestions: h.suggestions.clone(), commitments, agenda }
    }

    /// Ask Quill, from the last that was said. It waits for it.
    pub fn help_ask(&self) -> Result<()> {
        let now = self.now();
        if !matches!(now.look, RecordLook::Recording | RecordLook::Paused) {
            return Ok(());
        }
        let lines: Vec<Line> = self.lines(0).into_iter().filter(|t| !t.text.trim().is_empty()).map(|t| Line { start_ms: t.start_ms.unwrap_or(0), speaker: t.speaker, text: t.text }).collect();
        if lines.is_empty() {
            return Err(crate::Problem::Other { text: folio_i18n::tr!("quillset-meet-no-transcript") });
        }
        let had = {
            let h = lock(&self.help);
            live::Help { suggestions: h.suggestions.clone(), commitments: h.commitments.iter().map(|(c, _)| c).chain(&h.gone).cloned().collect() }
        };
        let points: Vec<(String, bool)> = self.nb.read(|s| Ok(agenda(&s.load_blocks(&now.page)?)))?.into_iter().map(|p| (p.text, p.done)).collect();
        let input = MeetingInput { title: now.title, lines, today: crate::quill::today_here(), ..Default::default() };
        let got = crate::quill::help_out(&*self.nb.inner()?, &self.nb, &input, &points, &had)?;
        let mut h = lock(&self.help);
        h.asked = true;
        h.suggestions = got.suggestions;
        h.commitments.extend(got.commitments.into_iter().map(|c| (c, false)));
        Ok(())
    }

    /// Commitment `n` becomes a task of the page, once.
    pub fn help_task(&self, n: u32) -> Result<()> {
        let Some(c) = lock(&self.help).commitments.get(n as usize).filter(|c| !c.1).map(|c| c.0.clone()) else { return Ok(()) };
        let now = self.now();
        self.nb.change(&now.page, None, |s| {
            let t = task_text(&c.title, c.assignee.as_deref(), c.due.as_deref(), &now.page, &now.block);
            crate::page::put(s, &now.page, None, "task", &t, &format!("{}_{}", now.page, uuid()))
        })?;
        if let Some(x) = lock(&self.help).commitments.iter_mut().find(|x| x.0 == c) {
            x.1 = true;
        }
        Ok(())
    }

    pub fn help_drop(&self, n: u32) {
        let mut h = lock(&self.help);
        if (n as usize) < h.commitments.len() {
            let c = h.commitments.remove(n as usize).0;
            h.gone.push(c);
        }
    }

    /// A point of the agenda is done, or is not. One of a plain list becomes a box, as the page shows it.
    pub fn help_tick(&self, block: String) -> Result<()> {
        let page = self.now().page;
        self.nb.change(&page, None, |s| {
            let b = block_of(s, &page, &block)?;
            let was = b.kind == "todo" && b.checked == Some(true);
            if b.kind != "todo" {
                crate::page::set_kind(s, &page, &block, "todo")?;
            }
            s.update_block_fields(&page, &block, &folio_store::BlockPatch { checked: Some(Some(!was)), ..Default::default() })?;
            Ok(())
        })
    }
}
