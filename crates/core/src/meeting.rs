//! The meeting model: a pure reading of a `meeting_note` block, and the few edits
//! made to it (rename or merge a speaker, bookmarks, turning an action into a task).
//!
//! STORED SHAPE (the old Flutter app's, kept as is; see `FolioBlock` in `models/block.dart`):
//! - `text`: the transcript, one `Speaker N: words` line per turn (renamed speakers keep the form
//!   `Name: words`); no timestamps;
//! - `url`: the audio file (`attachments/…wav`);
//! - `meetingNoteTitle`, `meetingNoteLanguage`, `meetingNoteProvider`, `meetingNoteTranscriptionEnabled`,
//!   `meetingNoteChannelMeta`, `meetingNotePrepNotes`, `meetingNoteMetricsSummary`, `meetingNoteAutoAssistEnabled`;
//! - `meetingNoteBookmarks`: `[{id, timestampMs, type, label?, createdAtMs?}]`, type one of
//!   important | decision | actionItem | question | note;
//! - `meetingNoteSummary`: `{narrative, keyPoints: [str], actionItems: [{title, taskBlockId|null}]}`.
//!
//! ADDITIVE KEYS (new in this app; the old app ignores them and keeps them in `extra`):
//! - `meetingNoteSegments`: `[{startMs, speaker, text}]`, the same transcript with minutes (so a line can jump
//!   to the audio); `text` stays the source old apps read and is kept in step;
//! - `meetingNoteSummary.decisions`: `[{text, atMs?}]`; action items may also carry `assignee`, `dueDate`, `atMs`;
//! - `meetingNoteExternal`: `{provider, id}`: the calendar/outlook/jira event the meeting came from. Nothing
//!   in the app assumes where a meeting came from; this is only stored;
//! - `meetingNoteStartedAtMs`, `meetingNoteDurationMs`, `meetingNoteModel`, `meetingNoteTags`;
//! - `meetingNoteAudioRemovedAtMs`: when the audio was deleted by the retention rule (`url` is then gone);
//! - `meetingNoteSummaryBy`: `{provider, label, local, atMs}`: who wrote the summary (Quill, with which
//!   provider), whether it left the computer, and when;
//! - `meetingNoteSpeakerHints`: `[{label, name, why}]`: Quill's guesses for generic speakers, until accepted or
//!   dismissed.
//!
//! Reading never changes the block; every edit touches only the keys it names, so an untouched block
//! serialises byte-identically.

use crate::Block;
use serde_json::{Map, Value, json};

// ------------------------------------------------------------------ bookmarks

/// The five bookmark types of the old app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BookmarkType {
    Important,
    Decision,
    ActionItem,
    Question,
    Note,
}

impl BookmarkType {
    pub const ALL: [BookmarkType; 5] =
        [Self::Important, Self::Decision, Self::ActionItem, Self::Question, Self::Note];

    /// Stored spelling.
    pub fn stored(self) -> &'static str {
        match self {
            Self::Important => "important",
            Self::Decision => "decision",
            Self::ActionItem => "actionItem",
            Self::Question => "question",
            Self::Note => "note",
        }
    }

    /// Unknown or missing values are `Important`, as the old app reads them.
    pub fn parse(s: Option<&str>) -> Self {
        match s {
            Some("decision") => Self::Decision,
            Some("actionItem") => Self::ActionItem,
            Some("question") => Self::Question,
            Some("note") => Self::Note,
            _ => Self::Important,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Important => folio_i18n::tr_static!("meet-bm-important"),
            Self::Decision => folio_i18n::tr_static!("meet-bm-decision"),
            Self::ActionItem => folio_i18n::tr_static!("meet-bm-action"),
            Self::Question => folio_i18n::tr_static!("meet-bm-question"),
            Self::Note => folio_i18n::tr_static!("meet-bm-note"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Bookmark {
    pub id: String,
    pub at_ms: i64,
    pub kind: BookmarkType,
    pub label: String,
    pub created_at_ms: Option<i64>,
}

impl Bookmark {
    fn from_value(v: &Value) -> Option<Self> {
        let m = v.as_object()?;
        Some(Self {
            id: m.get("id").and_then(Value::as_str).unwrap_or("").to_string(),
            at_ms: m.get("timestampMs").and_then(Value::as_f64).unwrap_or(0.0) as i64,
            kind: BookmarkType::parse(m.get("type").and_then(Value::as_str)),
            label: m.get("label").and_then(Value::as_str).unwrap_or("").trim().to_string(),
            created_at_ms: m.get("createdAtMs").and_then(Value::as_f64).map(|n| n as i64),
        })
    }

    fn to_value(&self) -> Value {
        let mut m = Map::new();
        m.insert("id".into(), self.id.clone().into());
        m.insert("timestampMs".into(), self.at_ms.into());
        m.insert("type".into(), self.kind.stored().into());
        if !self.label.is_empty() {
            m.insert("label".into(), self.label.clone().into());
        }
        if let Some(c) = self.created_at_ms {
            m.insert("createdAtMs".into(), c.into());
        }
        Value::Object(m)
    }
}

// ------------------------------------------------------------------ transcript

/// One turn of the transcript.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Segment {
    /// Minute of the turn in the recording; `None` for transcripts made by the old app (no times stored).
    pub start_ms: Option<i64>,
    /// End of the turn (recordings made since the "saltar silencios" player); `None` before.
    pub end_ms: Option<i64>,
    /// Speaker label as stored ("Speaker 1", "Marta"); empty for a line with no label.
    pub speaker: String,
    pub text: String,
}

/// `Name: words` as the old app writes it: a label of 2..=30 letters, digits, spaces, `_` or `-`.
fn split_speaker(line: &str) -> Option<(&str, &str)> {
    let (head, rest) = line.split_once(':')?;
    let n = head.chars().count();
    if !(2..=30).contains(&n) || !head.chars().all(|c| c.is_alphanumeric() || c == ' ' || c == '_' || c == '-') {
        return None;
    }
    Some((head.trim(), rest.trim_start()))
}

/// The transcript text as segments (lines without a label keep an empty speaker).
pub fn parse_transcript(text: &str) -> Vec<Segment> {
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| match split_speaker(l) {
            Some((s, t)) => Segment { end_ms: None, start_ms: None, speaker: s.to_string(), text: t.trim_end().to_string() },
            None => Segment { end_ms: None, start_ms: None, speaker: String::new(), text: l.trim().to_string() },
        })
        .collect()
}

/// The transcript text for segments (inverse of [`parse_transcript`]).
pub fn transcript_text(segs: &[Segment]) -> String {
    segs.iter()
        .map(|s| if s.speaker.is_empty() { s.text.clone() } else { format!("{}: {}", s.speaker, s.text) })
        .collect::<Vec<_>>()
        .join("\n")
}

fn segments_from_value(v: &Value) -> Option<Vec<Segment>> {
    Some(
        v.as_array()?
            .iter()
            .filter_map(|s| {
                let m = s.as_object()?;
                Some(Segment {
                    end_ms: m.get("endMs").and_then(Value::as_f64).map(|n| n as i64),
                    start_ms: m.get("startMs").and_then(Value::as_f64).map(|n| n as i64),
                    speaker: m.get("speaker").and_then(Value::as_str).unwrap_or("").to_string(),
                    text: m.get("text").and_then(Value::as_str)?.to_string(),
                })
            })
            .collect(),
    )
}

fn segments_to_value(segs: &[Segment]) -> Value {
    Value::Array(
        segs.iter()
            .map(|s| {
                let mut m = Map::new();
                if let Some(t) = s.start_ms {
                    m.insert("startMs".into(), t.into());
                }
                if let Some(t) = s.end_ms {
                    m.insert("endMs".into(), t.into());
                }
                m.insert("speaker".into(), s.speaker.clone().into());
                m.insert("text".into(), s.text.clone().into());
                Value::Object(m)
            })
            .collect(),
    )
}

/// A search hit in the transcript: which turn, where in its text (byte range) and the minute.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub segment: usize,
    pub range: std::ops::Range<usize>,
    pub at_ms: Option<i64>,
}

/// Lower-case a char and drop its accent (always one char to one char, so positions line up).
fn fold(c: char) -> char {
    let c = c.to_lowercase().next().unwrap_or(c);
    match c {
        'á' | 'à' | 'ä' | 'â' => 'a',
        'é' | 'è' | 'ë' | 'ê' => 'e',
        'í' | 'ì' | 'ï' | 'î' => 'i',
        'ó' | 'ò' | 'ö' | 'ô' => 'o',
        'ú' | 'ù' | 'ü' | 'û' => 'u',
        _ => c,
    }
}

/// Every occurrence of `query` (case and accent insensitive) in `text`, as byte ranges.
pub fn find_all(text: &str, query: &str) -> Vec<std::ops::Range<usize>> {
    let q: Vec<char> = query.trim().chars().map(fold).collect();
    if q.is_empty() {
        return Vec::new();
    }
    let chars: Vec<(usize, char)> = text.char_indices().map(|(i, c)| (i, fold(c))).collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i + q.len() <= chars.len() {
        if chars[i..i + q.len()].iter().map(|c| c.1).eq(q.iter().copied()) {
            let start = chars[i].0;
            let end = chars.get(i + q.len()).map_or(text.len(), |c| c.0);
            out.push(start..end);
            i += q.len();
        } else {
            i += 1;
        }
    }
    out
}

/// Hits of `query` in the transcript, in order.
pub fn search_transcript(segs: &[Segment], query: &str) -> Vec<Hit> {
    segs.iter()
        .enumerate()
        .flat_map(|(i, s)| find_all(&s.text, query).into_iter().map(move |range| Hit { segment: i, range, at_ms: s.start_ms }))
        .collect()
}

/// Rename `old` to `new` in the transcript lines (the old app's "Renombrar hablante"). Merging is
/// renaming onto a speaker that exists. Returns whether anything changed. The text and, when present,
/// the segments are kept in step; nothing else is touched.
pub fn rename_speaker(block: &mut Block, old: &str, new: &str) -> bool {
    let (old, new) = (old.trim(), new.trim());
    // A label shorter than two characters would no longer read back as a speaker.
    if old.is_empty() || new.chars().count() < 2 || new.chars().count() > 30 || new.contains(':') || old == new {
        return false;
    }
    let mut changed = false;
    let lines: Vec<String> = block
        .text
        .split('\n')
        .map(|l| match split_speaker(l) {
            Some((s, rest)) if s == old => {
                changed = true;
                format!("{new}: {rest}")
            }
            _ => l.to_string(),
        })
        .collect();
    if changed {
        block.text = lines.join("\n");
    }
    if let Some(Value::Array(a)) = block.extra.get_mut("meetingNoteSegments") {
        for s in a.iter_mut().filter_map(Value::as_object_mut) {
            if s.get("speaker").and_then(Value::as_str) == Some(old) {
                s.insert("speaker".into(), new.into());
                changed = true;
            }
        }
    }
    changed
}

/// Speakers in order of first appearance, with their share of the talk (0..=1), as in [`talk`].
pub fn speaker_shares(segs: &[Segment]) -> Vec<(String, f32)> {
    let mut v = talk(segs);
    v.sort_by_key(|t| segs.iter().position(|s| s.speaker == t.speaker));
    v.into_iter().map(|t| (t.speaker, t.share)).collect()
}

/// How much one person talked in a meeting. Counts and times only: nothing is guessed about anybody.
#[derive(Clone, Debug, PartialEq)]
pub struct Talk {
    pub speaker: String,
    /// `None`: the transcript has no minutes (made by the old app).
    pub ms: Option<i64>,
    /// Of what everybody talked (0..=1): of the time, or of the words without minutes.
    pub share: f32,
    pub words: usize,
    /// Times they took the floor: lines in a row are one.
    pub turns: usize,
    /// The longest of those.
    pub longest_ms: Option<i64>,
    pub questions: usize,
}

impl Talk {
    /// Words a minute; not from a few seconds, where it says nothing.
    pub fn pace(&self) -> Option<u32> {
        self.ms.filter(|ms| *ms >= 20_000).map(|ms| (self.words as f64 * 60_000. / ms as f64).round() as u32)
    }

    /// The figures under a name: those there are.
    pub fn facts(&self) -> String {
        use folio_i18n::tr;
        let mut f = vec![tr!("meet-page-talk-turns", count = self.turns as i64)];
        f.extend(self.longest_ms.filter(|_| self.turns > 1).map(|ms| tr!("meet-page-talk-longest", time = clock(ms))));
        f.extend((self.questions > 0).then(|| tr!("meet-page-talk-questions", count = self.questions as i64)));
        f.extend(self.pace().map(|n| tr!("meet-page-talk-pace", count = n as i64)));
        f.join(" · ")
    }

    /// «12:03 · 45 %».
    pub fn much(&self) -> String {
        let share = folio_i18n::tr!("meet-page-talk-share", pct = (self.share * 100.).round() as i64);
        self.ms.map_or(share.clone(), |ms| format!("{} · {share}", clock(ms)))
    }
}

/// How long the audio of a meeting is kept (the transcript always stays).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Retention {
    #[default]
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

    pub fn key(self) -> &'static str {
        match self {
            Self::Always => "always",
            Self::Year => "year",
            Self::Days90 => "days90",
            Self::Days30 => "days30",
            Self::AfterSummary => "afterSummary",
        }
    }

    pub fn from_key(k: &str) -> Option<Self> {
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

/// Whether `s` is the heading of the agenda of a meeting, in any language whatever the interface has.
pub fn is_agenda(s: &str) -> bool {
    use folio_i18n::{Lang, tr_in};
    let s = s.trim().trim_end_matches(':').to_lowercase();
    Lang::ALL.into_iter().any(|l| tr_in(l, "cal-meet-agenda", None).to_lowercase() == s)
}

/// Who talked, from most to least.
pub fn talk(segs: &[Segment]) -> Vec<Talk> {
    let lines: Vec<(&Segment, Option<(i64, i64)>)> = if segs.iter().all(|s| s.start_ms.is_some()) {
        timed(segs).into_iter().map(|(s, a, b)| (s, Some((a, b)))).collect()
    } else {
        segs.iter().map(|s| (s, None)).collect()
    };
    let mut out: Vec<Talk> = Vec::new();
    let (mut last, mut run) = ("", 0);
    for (s, at) in lines {
        if s.speaker.is_empty() {
            last = "";
            continue;
        }
        let k = out.iter().position(|t| t.speaker == s.speaker).unwrap_or_else(|| {
            out.push(Talk { speaker: s.speaker.clone(), ms: at.map(|_| 0), share: 0., words: 0, turns: 0, longest_ms: at.map(|_| 0), questions: 0 });
            out.len() - 1
        });
        let t = &mut out[k];
        if last != s.speaker {
            (last, run) = (&s.speaker, 0);
            t.turns += 1;
        }
        t.words += s.text.split_whitespace().count();
        t.questions += s.text.split_whitespace().filter(|w| w.trim_end_matches(['"', '»', '”', ')']).ends_with('?')).count();
        if let Some((a, b)) = at {
            run += b - a;
            t.ms = t.ms.map(|m| m + b - a);
            t.longest_ms = t.longest_ms.map(|l| l.max(run));
        }
    }
    let of = |t: &Talk| t.ms.map_or(t.words as f64, |ms| ms as f64);
    let total: f64 = out.iter().map(of).sum();
    for t in &mut out {
        t.share = if total > 0. { (of(t) / total) as f32 } else { 0. };
    }
    out.sort_by(|a, b| b.share.total_cmp(&a.share));
    out
}

/// The "who spoke" fingerprint: `bins` slots across the meeting, each the index (into
/// [`speaker_shares`]' order) of whoever spoke there, or `None` for a silent bin. Position is by
/// words spoken, so it works for transcripts with no times.
pub fn fingerprint(segs: &[Segment], bins: usize) -> Vec<Option<usize>> {
    let order: Vec<String> = speaker_shares(segs).into_iter().map(|e| e.0).collect();
    let total: usize = segs.iter().map(|s| s.text.split_whitespace().count().max(1)).sum();
    if bins == 0 || total == 0 {
        return vec![None; bins];
    }
    let mut out = vec![None; bins];
    let mut at = 0usize;
    for s in segs {
        let w = s.text.split_whitespace().count().max(1);
        let who = order.iter().position(|n| *n == s.speaker);
        let (a, b) = (at * bins / total, ((at + w) * bins).div_ceil(total).min(bins));
        for slot in out.iter_mut().take(b).skip(a) {
            *slot = who;
        }
        at += w;
    }
    out
}

/// Where turn `i` sits along [`fingerprint`]'s bar (the middle of its words), 0..=1.
pub fn segment_fraction(segs: &[Segment], i: usize) -> f32 {
    let w = |s: &Segment| s.text.split_whitespace().count().max(1);
    let total: usize = segs.iter().map(w).sum();
    if total == 0 || i >= segs.len() {
        return 0.;
    }
    let before: usize = segs[..i].iter().map(w).sum();
    (before as f32 + w(&segs[i]) as f32 / 2.) / total as f32
}

/// A silence shorter than this is played (pauses between sentences are part of the talk).
pub const SILENCE_MIN_MS: i64 = 1_500;
/// Playback lands this long before the next voice, so its first word is not cut.
const SILENCE_LEAD_MS: i64 = 300;
/// Speaking rate used to guess where a turn without an end (older recordings) stops.
const MS_PER_WORD: i64 = 450;

/// Each turn that has a minute, with where it begins and ends. A turn with no end (recorded before ends were
/// kept) is given one from its words, never past the next turn.
fn timed(segs: &[Segment]) -> Vec<(&Segment, i64, i64)> {
    let timed: Vec<&Segment> = segs.iter().filter(|s| s.start_ms.is_some()).collect();
    let span = |(k, s): (usize, &&Segment)| {
        let a = s.start_ms.unwrap_or(0);
        let next = timed.get(k + 1).and_then(|n| n.start_ms);
        let guess = a + s.text.split_whitespace().count().max(1) as i64 * MS_PER_WORD + 600;
        a.max(s.end_ms.unwrap_or_else(|| next.map_or(guess, |n| guess.min(n))))
    };
    timed.iter().enumerate().map(|(k, s)| (*s, s.start_ms.unwrap_or(0), span((k, s)))).collect()
}

/// The stretches of the recording where someone speaks, merged, from the turns' times.
pub fn speech_spans(segs: &[Segment]) -> Vec<(i64, i64)> {
    let mut spans: Vec<(i64, i64)> = timed(segs).into_iter().map(|(_, a, b)| (a, b)).collect();
    spans.sort();
    let mut out: Vec<(i64, i64)> = Vec::new();
    for (a, b) in spans {
        match out.last_mut() {
            Some(l) if a < l.1 + SILENCE_MIN_MS => l.1 = l.1.max(b),
            _ => out.push((a, b)),
        }
    }
    out
}

/// With «Saltar silencios»: where playback at `pos` should jump, when it is in a silence of at least
/// [`SILENCE_MIN_MS`] before the next voice. `None`: keep playing (inside speech, a short gap, or after
/// the last voice).
pub fn skip_silence(spans: &[(i64, i64)], pos: i64) -> Option<i64> {
    if spans.iter().any(|&(a, b)| pos >= a - SILENCE_LEAD_MS && pos < b) {
        return None;
    }
    let next = spans.iter().find(|&&(a, _)| a > pos)?.0;
    (next - pos >= SILENCE_MIN_MS).then_some(next - SILENCE_LEAD_MS)
}

// ------------------------------------------------------------------ summary and actions

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ActionItem {
    pub title: String,
    /// The `task` block made from it (None until the user asks for it; extraction never creates tasks).
    pub task_block_id: Option<String>,
    pub assignee: Option<String>,
    /// `YYYY-MM-DD`.
    pub due: Option<String>,
    pub at_ms: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decision {
    pub text: String,
    pub at_ms: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub narrative: String,
    pub key_points: Vec<String>,
    pub decisions: Vec<Decision>,
    pub actions: Vec<ActionItem>,
}

impl Summary {
    pub fn is_empty(&self) -> bool {
        self.narrative.is_empty() && self.key_points.is_empty() && self.decisions.is_empty() && self.actions.is_empty()
    }
}

/// Where a meeting came from, when it came from somewhere (calendar event, Outlook, Jira...).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct External {
    pub provider: String,
    pub id: String,
    /// The calendar (or calendar source) the event is in, when it came from Folio's calendar.
    pub calendar: Option<String>,
    /// Local start of the occurrence (`Wall::to_ms`): a series has one meeting per occurrence.
    pub start_ms: Option<i64>,
}

/// Who wrote the summary (`meetingNoteSummaryBy`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SummaryBy {
    /// The provider's kind id (`embedded`, `ollama`, `mistral`...).
    pub provider: String,
    /// For people: «Motor de Folio», «Mistral AI (UE)», «GitHub Copilot (empresa.ghe.com)».
    pub label: String,
    /// Nothing left the computer.
    pub local: bool,
    pub at_ms: i64,
}

/// Quill's guess for a generic speaker («Hablante 1 es Luis»), with the reason in a few words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpeakerHint {
    pub label: String,
    pub name: String,
    pub why: String,
}

// ------------------------------------------------------------------ the meeting

/// A `meeting_note` block, read.
#[derive(Clone, Debug, PartialEq)]
pub struct Meeting {
    pub block_id: String,
    pub title: Option<String>,
    pub language: Option<String>,
    pub transcription_enabled: bool,
    pub audio: Option<String>,
    pub segments: Vec<Segment>,
    pub bookmarks: Vec<Bookmark>,
    pub prep_notes: Option<String>,
    pub summary: Summary,
    pub external: Option<External>,
    pub started_at_ms: Option<i64>,
    pub duration_ms: Option<i64>,
    pub model: Option<String>,
    pub tags: Vec<String>,
    /// The audio was deleted (retention) at this time.
    pub audio_removed_at_ms: Option<i64>,
    /// Where it is being recorded, until what was recorded is kept: see [`set_recorder`].
    pub recorder: Option<Recorder>,
    /// Who wrote the summary, when Quill did.
    pub summary_by: Option<SummaryBy>,
    /// Quill's guesses for generic speakers still waiting for the user.
    pub speaker_hints: Vec<SpeakerHint>,
}

fn s_of<'a>(m: &'a Map<String, Value>, k: &str) -> Option<&'a str> {
    m.get(k).and_then(Value::as_str)
}

fn opt_ms(m: &Map<String, Value>, k: &str) -> Option<i64> {
    m.get(k).and_then(Value::as_f64).map(|n| n as i64)
}

impl Meeting {
    /// Read a block; `None` when it is not a `meeting_note`.
    pub fn from_block(b: &Block) -> Option<Self> {
        if b.kind != "meeting_note" {
            return None;
        }
        let x = &b.extra;
        let segments = x.get("meetingNoteSegments").and_then(segments_from_value).unwrap_or_else(|| parse_transcript(&b.text));
        let bookmarks = x
            .get("meetingNoteBookmarks")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Bookmark::from_value).collect())
            .unwrap_or_default();
        let mut summary = Summary::default();
        if let Some(sm) = x.get("meetingNoteSummary").and_then(Value::as_object) {
            summary.narrative = s_of(sm, "narrative").unwrap_or("").trim().to_string();
            summary.key_points = sm
                .get("keyPoints")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
                .unwrap_or_default();
            summary.decisions = sm
                .get("decisions")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|d| match d {
                            Value::String(s) => Some(Decision { text: s.clone(), at_ms: None }),
                            Value::Object(m) => Some(Decision { text: s_of(m, "text")?.to_string(), at_ms: opt_ms(m, "atMs") }),
                            _ => None,
                        })
                        .collect()
                })
                .unwrap_or_default();
            summary.actions = sm
                .get("actionItems")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_object)
                        .filter_map(|m| {
                            let title = s_of(m, "title")?.trim().to_string();
                            (!title.is_empty()).then(|| ActionItem {
                                title,
                                task_block_id: s_of(m, "taskBlockId").map(str::to_string),
                                assignee: s_of(m, "assignee").map(str::to_string),
                                due: s_of(m, "dueDate").map(str::to_string),
                                at_ms: opt_ms(m, "atMs"),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
        }
        Some(Self {
            block_id: b.id.clone(),
            title: s_of(x, "meetingNoteTitle").map(str::trim).filter(|t| !t.is_empty()).map(str::to_string),
            language: s_of(x, "meetingNoteLanguage").map(str::to_string),
            transcription_enabled: x.get("meetingNoteTranscriptionEnabled").and_then(Value::as_bool) != Some(false),
            audio: s_of(x, "url").map(str::to_string).filter(|u| !u.is_empty()),
            segments,
            bookmarks,
            prep_notes: s_of(x, "meetingNotePrepNotes").map(str::to_string),
            summary,
            external: x.get("meetingNoteExternal").and_then(Value::as_object).and_then(|m| {
                Some(External {
                    provider: s_of(m, "provider")?.to_string(),
                    id: s_of(m, "id")?.to_string(),
                    calendar: s_of(m, "calendar").map(str::to_string),
                    start_ms: opt_ms(m, "startMs"),
                })
            }),
            started_at_ms: opt_ms(x, "meetingNoteStartedAtMs"),
            recorder: x.get(RECORDER).and_then(Value::as_object).and_then(|o| Some(Recorder { device: s_of(o, "device")?.into(), phone: s_of(o, "kind") == Some("phone") })),
            duration_ms: opt_ms(x, "meetingNoteDurationMs"),
            model: s_of(x, "meetingNoteModel").map(str::to_string),
            tags: x
                .get("meetingNoteTags")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
                .unwrap_or_default(),
            audio_removed_at_ms: opt_ms(x, "meetingNoteAudioRemovedAtMs"),
            summary_by: x.get("meetingNoteSummaryBy").and_then(Value::as_object).and_then(|m| {
                Some(SummaryBy {
                    provider: s_of(m, "provider")?.to_string(),
                    label: s_of(m, "label").unwrap_or("").to_string(),
                    local: m.get("local").and_then(Value::as_bool).unwrap_or(false),
                    at_ms: opt_ms(m, "atMs").unwrap_or(0),
                })
            }),
            speaker_hints: x
                .get("meetingNoteSpeakerHints")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_object)
                        .filter_map(|m| {
                            let (label, name) = (s_of(m, "label")?.trim(), s_of(m, "name")?.trim());
                            (!label.is_empty() && !name.is_empty()).then(|| SpeakerHint { label: label.to_string(), name: name.to_string(), why: s_of(m, "why").unwrap_or("").trim().to_string() })
                        })
                        .collect()
                })
                .unwrap_or_default(),
        })
    }

    /// Open (not yet made into a task) actions.
    pub fn open_actions(&self) -> usize {
        self.summary.actions.iter().filter(|a| a.task_block_id.is_none()).count()
    }

    /// Distinct speakers, in order of appearance.
    pub fn speakers(&self) -> Vec<String> {
        speaker_shares(&self.segments).into_iter().map(|e| e.0).collect()
    }

    /// The hints whose speaker is still in the transcript under that label (renamed ones are gone), one per label.
    pub fn live_hints(&self) -> Vec<SpeakerHint> {
        let speakers = self.speakers();
        let mut out: Vec<SpeakerHint> = Vec::new();
        for h in &self.speaker_hints {
            if speakers.contains(&h.label) && !out.iter().any(|o| o.label == h.label) && h.name.chars().count() >= 2 && !h.name.contains(':') {
                out.push(h.clone());
            }
        }
        out
    }

    /// One line for the hub: the first sentence of the summary, else the first key point, else
    /// the start of the transcript.
    pub fn summary_line(&self) -> String {
        let src = if !self.summary.narrative.is_empty() {
            self.summary.narrative.as_str()
        } else if let Some(k) = self.summary.key_points.first() {
            k.as_str()
        } else {
            self.segments.first().map(|s| s.text.as_str()).unwrap_or("")
        };
        let end = src.char_indices().find(|&(i, c)| matches!(c, '.' | '!' | '?') && src[i + c.len_utf8()..].starts_with(' ')).map(|(i, c)| i + c.len_utf8());
        src[..end.unwrap_or(src.len())].trim().to_string()
    }

    /// Text the hub searches: title, summary, key points, decisions, actions and the transcript.
    pub fn matches_text(&self, page_title: &str, query: &str) -> bool {
        let hay = |t: &str| !find_all(t, query).is_empty();
        hay(page_title)
            || self.title.as_deref().is_some_and(hay)
            || hay(&self.summary.narrative)
            || self.summary.key_points.iter().any(|k| hay(k))
            || self.summary.decisions.iter().any(|d| hay(&d.text))
            || self.summary.actions.iter().any(|a| hay(&a.title))
            || self.segments.iter().any(|s| hay(&s.text))
    }
}

/// The hub's filters.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    pub open_actions: bool,
    pub bookmarks: bool,
    pub person: Option<String>,
    pub tag: Option<String>,
    pub query: String,
}

impl Filter {
    pub fn is_empty(&self) -> bool {
        *self == Filter::default()
    }

    pub fn accepts(&self, m: &Meeting, page_title: &str) -> bool {
        (!self.open_actions || m.open_actions() > 0)
            && (!self.bookmarks || !m.bookmarks.is_empty())
            && self.person.as_ref().is_none_or(|p| m.speakers().iter().any(|s| s == p))
            && self.tag.as_ref().is_none_or(|t| m.tags.iter().any(|x| x == t))
            && (self.query.trim().is_empty() || m.matches_text(page_title, &self.query))
    }
}

// ------------------------------------------------------------------ edits

/// Add a bookmark (kept sorted by time). Creates the array on first use.
pub fn add_bookmark(block: &mut Block, b: &Bookmark) {
    let arr = block.extra.entry("meetingNoteBookmarks").or_insert_with(|| Value::Array(Vec::new()));
    if let Value::Array(a) = arr {
        a.push(b.to_value());
        a.sort_by_key(|v| v.get("timestampMs").and_then(Value::as_i64).unwrap_or(0));
    }
}

/// Write the summary Quill made (`meetingNoteSummary`, `meetingNoteSummaryBy`). Actions already made into tasks
/// stay (with their meta) first; a new action with the same title as one of those is not added again. Other keys of
/// the stored summary are kept.
pub fn set_summary(block: &mut Block, s: &Summary, by: &SummaryBy) {
    let norm = |t: &str| t.trim().to_lowercase();
    let mut sm = block.extra.get("meetingNoteSummary").and_then(Value::as_object).cloned().unwrap_or_default();
    let kept: Vec<Value> = sm
        .get("actionItems")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter(|v| v.get("taskBlockId").and_then(Value::as_str).is_some_and(|t| !t.is_empty())).cloned().collect())
        .unwrap_or_default();
    let kept_titles: Vec<String> = kept.iter().filter_map(|v| v.get("title").and_then(Value::as_str)).map(norm).collect();
    let mut actions = kept;
    for a in &s.actions {
        let t = a.title.trim();
        if t.is_empty() || kept_titles.contains(&norm(t)) {
            continue;
        }
        let mut o = Map::new();
        o.insert("title".into(), t.into());
        o.insert("taskBlockId".into(), Value::Null);
        if let Some(w) = a.assignee.as_deref().map(str::trim).filter(|w| !w.is_empty()) {
            o.insert("assignee".into(), w.into());
        }
        if let Some(d) = a.due.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
            o.insert("dueDate".into(), d.into());
        }
        if let Some(ms) = a.at_ms {
            o.insert("atMs".into(), ms.into());
        }
        actions.push(Value::Object(o));
    }
    sm.insert("narrative".into(), s.narrative.trim().into());
    sm.insert("keyPoints".into(), Value::Array(s.key_points.iter().map(|k| k.trim()).filter(|k| !k.is_empty()).map(Value::from).collect()));
    sm.insert("actionItems".into(), Value::Array(actions));
    sm.insert(
        "decisions".into(),
        Value::Array(
            s.decisions
                .iter()
                .filter(|d| !d.text.trim().is_empty())
                .map(|d| match d.at_ms {
                    Some(ms) => json!({"text": d.text.trim(), "atMs": ms}),
                    None => json!({"text": d.text.trim()}),
                })
                .collect(),
        ),
    );
    block.extra.insert("meetingNoteSummary".into(), Value::Object(sm));
    block.extra.insert("meetingNoteSummaryBy".into(), json!({"provider": by.provider, "label": by.label, "local": by.local, "atMs": by.at_ms}));
}

/// Keep Quill's guesses for the generic speakers (replacing earlier ones). An empty list removes the key.
pub fn set_speaker_hints(block: &mut Block, hints: &[SpeakerHint]) {
    if hints.is_empty() {
        clear_speaker_hints(block);
        return;
    }
    let v = hints.iter().map(|h| json!({"label": h.label, "name": h.name, "why": h.why})).collect();
    block.extra.insert("meetingNoteSpeakerHints".into(), Value::Array(v));
}

/// Drop every guess («No», or once they were applied). Returns whether there were any.
pub fn clear_speaker_hints(block: &mut Block) -> bool {
    block.extra.shift_remove("meetingNoteSpeakerHints").is_some()
}

/// Drop the guess for one speaker (the others stay).
pub fn remove_speaker_hint(block: &mut Block, label: &str) -> bool {
    let Some(Value::Array(a)) = block.extra.get_mut("meetingNoteSpeakerHints") else { return false };
    let n = a.len();
    a.retain(|v| v.get("label").and_then(Value::as_str) != Some(label));
    let changed = a.len() != n;
    if a.is_empty() {
        block.extra.shift_remove("meetingNoteSpeakerHints");
    }
    changed
}

/// Apply every guess («Aceptar»): each label is renamed to its name, then the guesses go. Returns whether anything
/// changed.
pub fn accept_speaker_hints(block: &mut Block, hints: &[SpeakerHint]) -> bool {
    let mut changed = false;
    for h in hints {
        changed |= rename_speaker(block, &h.label, &h.name);
    }
    clear_speaker_hints(block) || changed
}

/// Longest bookmark note.
pub const BOOKMARK_LABEL_MAX: usize = 80;

/// Change bookmark `id`: its type and / or its label (trimmed, at most 80 characters; empty removes it).
/// Returns whether it exists and changed.
pub fn update_bookmark(block: &mut Block, id: &str, kind: Option<BookmarkType>, label: Option<&str>) -> bool {
    let Some(Value::Array(a)) = block.extra.get_mut("meetingNoteBookmarks") else { return false };
    let Some(Value::Object(m)) = a.iter_mut().find(|v| v.get("id").and_then(Value::as_str) == Some(id)) else { return false };
    let mut changed = false;
    if let Some(k) = kind
        && m.get("type").and_then(Value::as_str) != Some(k.stored())
    {
        m.insert("type".into(), k.stored().into());
        changed = true;
    }
    if let Some(l) = label {
        let l: String = l.trim().chars().take(BOOKMARK_LABEL_MAX).collect();
        let old = m.get("label").and_then(Value::as_str).unwrap_or("").to_string();
        if l != old {
            if l.is_empty() {
                m.remove("label");
            } else {
                m.insert("label".into(), l.into());
            }
            changed = true;
        }
    }
    changed
}

/// Remove bookmark `id`. Returns whether it was there.
pub fn remove_bookmark(block: &mut Block, id: &str) -> bool {
    let Some(Value::Array(a)) = block.extra.get_mut("meetingNoteBookmarks") else { return false };
    let n = a.len();
    a.retain(|v| v.get("id").and_then(Value::as_str) != Some(id));
    a.len() != n
}

/// A bookmark id not used yet in this meeting (`bm-<at>-<n>`).
pub fn new_bookmark_id(block: &Block, at_ms: i64) -> String {
    let used: Vec<String> = Meeting::from_block(block).map(|m| m.bookmarks.into_iter().map(|b| b.id).collect()).unwrap_or_default();
    (1..).map(|n| format!("bm-{at_ms}-{n}")).find(|id| !used.contains(id)).unwrap_or_default()
}

/// The meeting's own title. Trimmed; empty or longer than 200 characters is refused (false), as is no change.
pub fn set_title(block: &mut Block, title: &str) -> bool {
    let t = title.trim().replace(['\n', '\r'], " ");
    if t.is_empty() || t.chars().count() > 200 || block.extra.get("meetingNoteTitle").and_then(Value::as_str) == Some(t.as_str()) {
        return false;
    }
    block.extra.insert("meetingNoteTitle".into(), t.into());
    true
}

/// Mark action `index` as made into the task `task_block_id`.
pub fn set_action_task(block: &mut Block, index: usize, task_block_id: &str) -> bool {
    let Some(Value::Object(sm)) = block.extra.get_mut("meetingNoteSummary") else { return false };
    let Some(Value::Array(a)) = sm.get_mut("actionItems") else { return false };
    let Some(Value::Object(item)) = a.get_mut(index) else { return false };
    if item.get("taskBlockId").is_some_and(|v| !v.is_null()) {
        return false;
    }
    item.insert("taskBlockId".into(), task_block_id.into());
    true
}

/// Set (or clear) the assignee and due date of action `index`.
pub fn set_action_meta(block: &mut Block, index: usize, assignee: Option<&str>, due: Option<&str>) -> bool {
    let Some(Value::Object(sm)) = block.extra.get_mut("meetingNoteSummary") else { return false };
    let Some(Value::Array(a)) = sm.get_mut("actionItems") else { return false };
    let Some(Value::Object(item)) = a.get_mut(index) else { return false };
    for (k, v) in [("assignee", assignee), ("dueDate", due)] {
        match v {
            Some(v) => item.insert(k.into(), v.into()),
            None => item.shift_remove(k),
        };
    }
    true
}

/// The device a meeting is being recorded on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recorder {
    /// The id of its copy of the notebook (`Store::actor().device`).
    pub device: String,
    pub phone: bool,
}

const RECORDER: &str = "meetingNoteRecorder";

/// How long another device is believed to be still recording, or to have it and not have sent it.
const PATIENCE_MS: i64 = 24 * 3_600_000;

/// `device` starts to record it: the others, which only get the empty block, know that it goes on.
pub fn set_recorder(extra: &mut Map<String, Value>, device: &str, phone: bool) {
    extra.insert(RECORDER.into(), json!({ "device": device, "kind": if phone { "phone" } else { "computer" } }));
}

/// The recording will never come.
pub fn clear_recorder(block: &mut Block) -> bool {
    block.extra.remove(RECORDER).is_some()
}

impl Meeting {
    /// It was started, and nothing of it has been kept.
    pub fn unfinished(&self) -> bool {
        self.started_at_ms.is_some() && self.duration_ms.is_none() && self.audio.is_none() && self.segments.is_empty() && self.summary.is_empty()
    }

    /// The other device that is recording it, as far as `me` knows.
    pub fn elsewhere(&self, me: &str, now_ms: i64) -> Option<&Recorder> {
        self.recorder.as_ref().filter(|r| r.device != me && self.unfinished() && self.started_at_ms.is_some_and(|s| now_ms - s < PATIENCE_MS))
    }
}

/// Write a finished recording into a block: segments (and the legacy transcript text), times, model.
pub fn store_recording(block: &mut Block, segs: &[Segment], started_at_ms: i64, duration_ms: i64, model: &str) {
    block.text = transcript_text(segs);
    block.extra.insert("meetingNoteSegments".into(), segments_to_value(segs));
    block.extra.insert("meetingNoteStartedAtMs".into(), started_at_ms.into());
    block.extra.insert("meetingNoteDurationMs".into(), duration_ms.into());
    block.extra.remove(RECORDER);
    if !model.is_empty() {
        block.extra.insert("meetingNoteModel".into(), model.into());
    }
}

/// The same recording transcribed again: whoever speaks in `new` when a name of `old` did gets that name back. The labels of
/// `new` are only its own («Hablante 2» may be another now), so each goes with whom it speaks the longest at once.
/// Returns what each label became.
pub fn keep_names(old: &[Segment], new: &mut [Segment]) -> Vec<(String, String)> {
    let spans = |segs: &[Segment]| -> Vec<(String, i64, i64)> {
        segs.iter()
            .enumerate()
            .filter_map(|(i, s)| {
                let from = s.start_ms?;
                let to = s.end_ms.or_else(|| segs.get(i + 1)?.start_ms).unwrap_or(from + 2_000);
                (!s.speaker.is_empty() && to > from).then(|| (s.speaker.clone(), from, to))
            })
            .collect()
    };
    let (old, now) = (spans(old), spans(new));
    let mut both: Vec<(i64, String, String)> = Vec::new();
    for (n, a, b) in &now {
        for (o, c, d) in &old {
            let ms = b.min(d) - a.max(c);
            if ms > 0 {
                match both.iter_mut().find(|x| x.1 == *n && x.2 == *o) {
                    Some(x) => x.0 += ms,
                    None => both.push((ms, n.clone(), o.clone())),
                }
            }
        }
    }
    both.sort_by_key(|x| -x.0);
    let mut names: Vec<(String, String)> = Vec::new();
    for (_, n, o) in both {
        if !names.iter().any(|x| x.0 == n || x.1 == o) {
            names.push((n, o));
        }
    }
    if names.is_empty() {
        return names;
    }
    // Somebody new must not be called as one of those who have their name back: the first number nobody has.
    let mut fresh: Vec<(String, String)> = Vec::new();
    for s in new.iter_mut().filter(|s| !s.speaker.is_empty()) {
        if let Some(x) = names.iter().chain(&fresh).find(|x| x.0 == s.speaker) {
            s.speaker = x.1.clone();
        } else if s.speaker.ends_with(|c: char| c.is_ascii_digit()) || names.iter().any(|x| x.1 == s.speaker) {
            let word = s.speaker.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end().to_string();
            let name = (1..).map(|n| format!("{word} {n}")).find(|n| !names.iter().chain(&fresh).any(|x| x.1 == *n)).unwrap_or_default();
            fresh.push((s.speaker.clone(), name.clone()));
            s.speaker = name;
        }
    }
    names.extend(fresh);
    names
}

/// Correct turn `i`: its words (`text`, trimmed; empty removes the turn) and / or who said it (`speaker`,
/// 2..=30 characters, no `:`, as speaker names are). False when nothing changed or the values are not valid.
pub fn edit_segment(block: &mut Block, i: usize, text: Option<&str>, speaker: Option<&str>) -> bool {
    let Some(m) = Meeting::from_block(block) else { return false };
    let mut segs = m.segments;
    if i >= segs.len() {
        return false;
    }
    let mut changed = false;
    if let Some(sp) = speaker.map(str::trim) {
        let n = sp.chars().count();
        if !(2..=30).contains(&n) || sp.contains(':') {
            return false;
        }
        if segs[i].speaker != sp {
            segs[i].speaker = sp.to_string();
            changed = true;
        }
    }
    if let Some(tx) = text {
        let tx = tx.split_whitespace().collect::<Vec<_>>().join(" ");
        if tx.is_empty() {
            segs.remove(i);
            changed = true;
        } else if segs[i].text != tx {
            segs[i].text = tx;
            changed = true;
        }
    }
    if changed {
        block.text = transcript_text(&segs);
        block.extra.insert("meetingNoteSegments".into(), segments_to_value(&segs));
    }
    changed
}

/// Keep only `from_ms..to_ms` of the recording (the audio was cut to it): turns, bookmarks and the times of
/// decisions and actions move to the new start; what falls outside goes. Old turns with no time stay.
pub fn trim_recording(block: &mut Block, from_ms: i64, to_ms: i64) -> bool {
    let Some(m) = Meeting::from_block(block) else { return false };
    if from_ms < 0 || to_ms <= from_ms {
        return false;
    }
    let inside = |t: i64| t >= from_ms && t < to_ms;
    let segs: Vec<Segment> = m
        .segments
        .into_iter()
        .filter(|s| s.start_ms.is_none_or(|a| inside(a) || s.end_ms.is_some_and(|e| e > from_ms && a < to_ms)))
        .map(|mut s| {
            s.start_ms = s.start_ms.map(|a| (a - from_ms).max(0));
            s.end_ms = s.end_ms.map(|e| (e.min(to_ms) - from_ms).max(0));
            s
        })
        .collect();
    block.text = transcript_text(&segs);
    block.extra.insert("meetingNoteSegments".into(), segments_to_value(&segs));
    if let Some(Value::Array(a)) = block.extra.get_mut("meetingNoteBookmarks") {
        a.retain(|b| b.get("timestampMs").and_then(Value::as_f64).is_some_and(|t| inside(t as i64)));
        for b in a.iter_mut().filter_map(Value::as_object_mut) {
            let t = b.get("timestampMs").and_then(Value::as_f64).unwrap_or(0.) as i64;
            b.insert("timestampMs".into(), (t - from_ms).into());
        }
    }
    if let Some(sm) = block.extra.get_mut("meetingNoteSummary").and_then(Value::as_object_mut) {
        for key in ["decisions", "actionItems"] {
            if let Some(Value::Array(a)) = sm.get_mut(key) {
                for x in a.iter_mut().filter_map(Value::as_object_mut) {
                    if let Some(t) = x.get("atMs").and_then(Value::as_f64).map(|t| t as i64) {
                        if inside(t) {
                            x.insert("atMs".into(), (t - from_ms).into());
                        } else {
                            x.remove("atMs");
                        }
                    }
                }
            }
        }
    }
    block.extra.insert("meetingNoteDurationMs".into(), (to_ms - from_ms).into());
    if let Some(st) = m.started_at_ms {
        block.extra.insert("meetingNoteStartedAtMs".into(), (st + from_ms).into());
    }
    true
}

/// A new, empty `meeting_note` block (what "Nueva reunión" inserts).
/// The audio was deleted: drop `url` and note when. Returns the old `url`.
pub fn remove_audio(block: &mut Block, now_ms: i64) -> Option<String> {
    let old = block.extra.remove("url").and_then(|v| v.as_str().map(str::to_string));
    block.extra.insert("meetingNoteAudioRemovedAtMs".into(), now_ms.into());
    old
}

/// Is the audio of a meeting that began at `started_ms` older than `keep_days` at `now_ms`?
pub fn audio_expired(started_ms: Option<i64>, keep_days: Option<i64>, now_ms: i64) -> bool {
    match (started_ms, keep_days) {
        (Some(s), Some(d)) => now_ms - s > d * 86_400_000,
        _ => false,
    }
}

pub fn new_block(id: String, title: &str, external: Option<&External>) -> Block {
    let mut extra = Map::new();
    extra.insert("meetingNoteTitle".into(), title.into());
    if let Some(e) = external {
        let mut v = json!({"provider": e.provider, "id": e.id});
        if let Some(c) = &e.calendar {
            v["calendar"] = c.as_str().into();
        }
        if let Some(s) = e.start_ms {
            v["startMs"] = s.into();
        }
        extra.insert("meetingNoteExternal".into(), v);
    }
    Block { id, kind: "meeting_note".into(), text: String::new(), depth: 0, checked: None, extra }
}

// ------------------------------------------------------------------ text

/// `mm:ss`, or `h:mm:ss` from one hour.
pub fn clock(ms: i64) -> String {
    let s = (ms.max(0) + 500) / 1000;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{:02}:{:02}", s / 60, s % 60) }
}

/// "38 min 20 s" style length.
pub fn length_label(ms: i64) -> String {
    let s = (ms.max(0) + 500) / 1000;
    match (s / 3600, s / 60 % 60) {
        (0, 0) => format!("{s} s"),
        (0, m) => format!("{m} min"),
        (h, m) => format!("{h} h {m:02} min"),
    }
}

/// Markdown export of a meeting (the sections of the old app's export plus the minutes). `when` is the
/// meeting's date as the page shows it ("10 de diciembre a las 18:01"); the length comes from the meeting.
pub fn export_markdown(title: &str, when: Option<&str>, m: &Meeting) -> String {
    let mut o = vec![format!("## {title}"), String::new()];
    let sub: Vec<String> = when.map(str::to_string).into_iter().chain(m.duration_ms.map(length_label)).collect();
    if !sub.is_empty() {
        o.extend([sub.join(" · "), String::new()]);
    }
    let at = |ms: Option<i64>| ms.map(|t| format!(" ({})", clock(t))).unwrap_or_default();
    if !m.summary.narrative.is_empty() {
        o.extend([format!("### {}", folio_i18n::tr!("meet-export-summary")), String::new(), m.summary.narrative.clone(), String::new()]);
    }
    if !m.summary.key_points.is_empty() {
        o.push(format!("### {}", folio_i18n::tr!("meet-export-key-points")));
        o.extend(m.summary.key_points.iter().map(|k| format!("- {k}")));
        o.push(String::new());
    }
    if !m.summary.decisions.is_empty() {
        o.push(format!("### {}", folio_i18n::tr!("meet-export-decisions")));
        o.extend(m.summary.decisions.iter().map(|d| format!("- {}{}", d.text, at(d.at_ms))));
        o.push(String::new());
    }
    if !m.summary.actions.is_empty() {
        o.push(format!("### {}", folio_i18n::tr!("meet-export-actions")));
        for a in &m.summary.actions {
            let mut extra = String::new();
            if let Some(w) = &a.assignee {
                extra += &format!(" @{w}");
            }
            if let Some(d) = &a.due {
                extra += &format!(" ({})", folio_i18n::tr!("meet-export-due", date = d.as_str()));
            }
            o.push(format!("- [{}] {}{extra}", if a.task_block_id.is_some() { 'x' } else { ' ' }, a.title));
        }
        o.push(String::new());
    }
    if !m.bookmarks.is_empty() {
        o.push(format!("### {}", folio_i18n::tr!("meet-export-markers")));
        for b in &m.bookmarks {
            let label = if b.label.is_empty() { String::new() } else { format!(" — {}", b.label) };
            o.push(format!("- {} · {}{label}", clock(b.at_ms), b.kind.label()));
        }
        o.push(String::new());
    }
    if !m.segments.is_empty() {
        o.push(format!("### {}", folio_i18n::tr!("meet-export-transcript")));
        o.push(String::new());
        for s in &m.segments {
            let t = s.start_ms.map(|t| format!("[{}] ", clock(t))).unwrap_or_default();
            o.push(if s.speaker.is_empty() { format!("{t}{}", s.text) } else { format!("{t}**{}:** {}", s.speaker, s.text) });
            o.push(String::new());
        }
    }
    o.join("\n").trim_end().to_string() + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A block as the old app writes it (key order as `gen_stress_vault.py` / Dart's `toJson`).
    fn old_block() -> Block {
        let line = r#"{"id":"p_m1","type":"meeting_note","text":"Speaker 1: Hola a todos. Empezamos.\nSpeaker 2: Vale, la latencia sube.\nSpeaker 1: ¿Cuánto?","url":"attachments/meeting-001.wav","meetingNoteProvider":"local","meetingNoteTitle":"Revisión","meetingNoteLanguage":"es","meetingNoteChannelMeta":{"dualChannel":true,"micChunks":3,"systemChunks":2},"meetingNoteBookmarks":[{"id":"b1","timestampMs":65000,"type":"decision","label":"Margen"},{"id":"b2","timestampMs":5000,"type":"weird"}],"meetingNoteSummary":{"actionItems":[{"taskBlockId":null,"title":"Medir la latencia"},{"taskBlockId":"p_t1","title":"Revisar el foco"}],"keyPoints":["Una","Dos"],"narrative":"Se habló del editor. Y de más cosas."},"meetingNoteMetricsSummary":{"totalWords":10,"wordsPerMinute":120.5},"futureKey":{"x":[1,2]}}"#;
        serde_json::from_str(line).unwrap()
    }

    fn bytes(b: &Block) -> String {
        crate::blocks_to_jsonl(std::slice::from_ref(b))
    }

    #[test]
    fn names_come_back_when_it_is_transcribed_again() {
        let seg = |a: i64, b: Option<i64>, who: &str| Segment { start_ms: Some(a), end_ms: b, speaker: who.into(), text: "x".into() };
        let old = [seg(0, Some(5_000), "Marta"), seg(5_000, None, "Tú"), seg(9_000, Some(20_000), "Hablante 1")];
        let mut new = [seg(100, Some(4_000), "Hablante 1"), seg(5_100, Some(8_000), "Hablante 2"), seg(9_500, Some(19_000), "Hablante 3"), seg(30_000, Some(31_000), "Hablante 4"), seg(4_100, Some(4_900), "Hablante 1")];
        keep_names(&old, &mut new);
        assert_eq!(new.each_ref().map(|s| s.speaker.as_str()), ["Marta", "Tú", "Hablante 1", "Hablante 2", "Marta"]);
        // Nobody before: as they come. And a new one is not taken for whom has that name.
        let mut new = [seg(0, Some(5_000), "Hablante 2"), seg(40_000, Some(50_000), "Hablante 1")];
        keep_names(&[], &mut new);
        assert_eq!(new[0].speaker, "Hablante 2");
        keep_names(&[seg(0, Some(5_000), "Hablante 1")], &mut new);
        assert_eq!(new.map(|s| s.speaker), ["Hablante 1", "Hablante 2"]);
    }

    #[test]
    fn reads_every_stored_field() {
        let m = Meeting::from_block(&old_block()).unwrap();
        assert_eq!(m.title.as_deref(), Some("Revisión"));
        assert_eq!(m.audio.as_deref(), Some("attachments/meeting-001.wav"));
        assert!(m.transcription_enabled);
        assert_eq!(m.segments.len(), 3);
        assert_eq!(m.segments[1].speaker, "Speaker 2");
        assert_eq!(m.segments[1].start_ms, None);
        assert_eq!(m.speakers(), vec!["Speaker 1", "Speaker 2"]);
        assert_eq!(m.bookmarks.len(), 2);
        assert_eq!(m.bookmarks[0].kind, BookmarkType::Decision);
        assert_eq!(m.bookmarks[1].kind, BookmarkType::Important, "an unknown type reads as important");
        assert_eq!(m.summary.actions.len(), 2);
        assert_eq!(m.open_actions(), 1);
        assert_eq!(m.summary.actions[1].task_block_id.as_deref(), Some("p_t1"));
        assert_eq!(m.summary_line(), "Se habló del editor.");
        assert!(Meeting::from_block(&Block { kind: "paragraph".into(), ..old_block() }).is_none());
    }

    #[test]
    fn untouched_block_round_trips_byte_identically() {
        let b = old_block();
        let before = bytes(&b);
        let _ = Meeting::from_block(&b).unwrap(); // reading is pure
        let again: Block = serde_json::from_str(&before).unwrap();
        assert_eq!(bytes(&again), before);
        assert_eq!(again, b);
        // the unknown key and the order of the others survive
        assert!(before.contains(r#""futureKey":{"x":[1,2]}"#));
        // an edit that changes nothing leaves the bytes alone
        let mut c = b.clone();
        assert!(!rename_speaker(&mut c, "Nadie", "Alguien"));
        assert!(!rename_speaker(&mut c, "Speaker 1", "Speaker 1"));
        assert_eq!(bytes(&c), before);
    }

    #[test]
    fn rename_and_merge_speakers() {
        let mut b = old_block();
        assert!(rename_speaker(&mut b, "Speaker 1", "Marta"));
        assert!(b.text.starts_with("Marta: Hola a todos. Empezamos.\nSpeaker 2:"));
        assert!(b.text.ends_with("Marta: ¿Cuánto?"));
        // merging Speaker 2 into Marta is a rename onto an existing name
        assert!(rename_speaker(&mut b, "Speaker 2", "Marta"));
        let m = Meeting::from_block(&b).unwrap();
        assert_eq!(m.speakers(), vec!["Marta"]);
        // and back: bytes of the other fields are untouched
        let mut c = old_block();
        rename_speaker(&mut c, "Speaker 1", "Xx");
        rename_speaker(&mut c, "Xx", "Speaker 1");
        assert_eq!(bytes(&c), bytes(&old_block()));
    }

    #[test]
    fn rename_keeps_segments_in_step() {
        let mut b = old_block();
        let segs = vec![
            Segment { end_ms: None, start_ms: Some(1000), speaker: "Speaker 1".into(), text: "Hola".into() },
            Segment { end_ms: None, start_ms: Some(9000), speaker: "Speaker 2".into(), text: "Vale".into() },
        ];
        store_recording(&mut b, &segs, 1_000, 60_000, "small");
        assert_eq!(b.text, "Speaker 1: Hola\nSpeaker 2: Vale");
        rename_speaker(&mut b, "Speaker 2", "Luis");
        let m = Meeting::from_block(&b).unwrap();
        assert_eq!(m.segments[1].speaker, "Luis");
        assert_eq!(m.segments[1].start_ms, Some(9000));
        assert_eq!(b.text, "Speaker 1: Hola\nLuis: Vale");
        assert_eq!(m.duration_ms, Some(60_000));
    }

    #[test]
    fn bookmarks_keep_time_order_and_five_types_round_trip() {
        let mut b = old_block();
        for (i, t) in BookmarkType::ALL.iter().enumerate() {
            add_bookmark(&mut b, &Bookmark { id: format!("n{i}"), at_ms: 30_000 - i as i64 * 1000, kind: *t, label: String::new(), created_at_ms: Some(7) });
            assert_eq!(BookmarkType::parse(Some(t.stored())), *t);
        }
        let m = Meeting::from_block(&b).unwrap();
        assert_eq!(m.bookmarks.len(), 7);
        assert!(m.bookmarks.windows(2).all(|w| w[0].at_ms <= w[1].at_ms));
        assert_eq!(m.bookmarks[0].at_ms, 5000);
        let stored = bytes(&b);
        assert!(stored.contains(r#""type":"actionItem""#) && stored.contains(r#""createdAtMs":7"#));
    }

    #[test]
    fn an_action_becomes_a_task_once() {
        let mut b = old_block();
        assert!(set_action_task(&mut b, 0, "p_task"));
        assert!(!set_action_task(&mut b, 0, "again"), "an action becomes a task only once");
        assert!(!set_action_task(&mut b, 9, "x"));
        assert_eq!(Meeting::from_block(&b).unwrap().open_actions(), 0);
        assert!(set_action_meta(&mut b, 1, Some("Irene"), Some("2026-12-12")));
        let m = Meeting::from_block(&b).unwrap();
        assert_eq!((m.summary.actions[1].assignee.as_deref(), m.summary.actions[1].due.as_deref()), (Some("Irene"), Some("2026-12-12")));
    }

    #[test]
    fn search_finds_hits_ignoring_case_and_accents() {
        let segs = vec![
            Segment { end_ms: None, start_ms: Some(62_000), speaker: "A".into(), text: "La LATENCIA sube; otra latencia más".into() },
            Segment { end_ms: None, start_ms: None, speaker: "B".into(), text: "Sin nada".into() },
            Segment { end_ms: None, start_ms: Some(90_000), speaker: "A".into(), text: "¿Cuánto cuesta? cuanto".into() },
        ];
        let h = search_transcript(&segs, "latencia");
        assert_eq!(h.len(), 2);
        assert_eq!((h[0].segment, h[0].range.clone(), h[0].at_ms), (0, 3..11, Some(62_000)));
        assert_eq!(&segs[0].text[h[1].range.clone()], "latencia");
        let c = search_transcript(&segs, "CUÁNTO");
        assert_eq!(c.len(), 2);
        assert_eq!(&segs[2].text[c[0].range.clone()], "Cuánto");
        assert!(search_transcript(&segs, "  ").is_empty());
    }

    #[test]
    fn fingerprint_and_shares() {
        let s = |who: &str, words: usize| Segment { end_ms: None, start_ms: None, speaker: who.into(), text: vec!["x"; words].join(" ") };
        let segs = vec![s("A", 10), s("B", 30), s("A", 10), s("", 5)];
        let sh = speaker_shares(&segs);
        assert_eq!(sh.iter().map(|e| e.0.as_str()).collect::<Vec<_>>(), vec!["A", "B"]);
        assert!((sh[0].1 - 0.4).abs() < 1e-6);
        let fp = fingerprint(&segs, 11);
        assert_eq!(fp.len(), 11);
        assert_eq!(fp[0], Some(0));
        assert!(fp[4..7].iter().all(|x| *x == Some(1)));
        assert_eq!(*fp.last().unwrap(), None, "unlabelled words leave a silent bin");
        assert_eq!(fingerprint(&[], 5), vec![None; 5]);
    }

    #[test]
    fn filters() {
        let b = old_block();
        let m = Meeting::from_block(&b).unwrap();
        let f = |f: Filter| f.accepts(&m, "Página");
        assert!(f(Filter::default()));
        assert!(f(Filter { open_actions: true, ..Default::default() }));
        assert!(f(Filter { bookmarks: true, ..Default::default() }));
        assert!(f(Filter { person: Some("Speaker 2".into()), ..Default::default() }));
        assert!(!f(Filter { person: Some("Marta".into()), ..Default::default() }));
        assert!(!f(Filter { tag: Some("equipo".into()), ..Default::default() }));
        assert!(f(Filter { query: "LATENCIA".into(), ..Default::default() }));
        assert!(!f(Filter { query: "presupuesto".into(), ..Default::default() }));
        let mut done = b.clone();
        set_action_task(&mut done, 0, "t");
        let m2 = Meeting::from_block(&done).unwrap();
        assert!(!Filter { open_actions: true, ..Default::default() }.accepts(&m2, ""));
    }

    #[test]
    fn external_event_and_new_block() {
        let e = External { provider: "outlook".into(), id: "AAMk=".into(), calendar: None, start_ms: None };
        let b = new_block("p_new".into(), "Planificación", Some(&e));
        let m = Meeting::from_block(&b).unwrap();
        assert_eq!(m.external, Some(e));
        let e2 = External { provider: "folio".into(), id: "ev_1".into(), calendar: Some("cal_a".into()), start_ms: Some(1_765_000_000_000) };
        assert_eq!(Meeting::from_block(&new_block("p2".into(), "T", Some(&e2))).unwrap().external, Some(e2));
        assert!(m.segments.is_empty() && m.audio.is_none());
        assert_eq!(Meeting::from_block(&new_block("x".into(), "T", None)).unwrap().external, None);
    }

    #[test]
    fn clocks_and_export() {
        assert_eq!(clock(754_000), "12:34");
        assert_eq!(clock(3_725_000), "1:02:05");
        assert_eq!(length_label(2_300_000), "38 min");
        let mut b = old_block();
        store_recording(&mut b, &[Segment { end_ms: None, start_ms: Some(62_000), speaker: "Marta".into(), text: "Hola".into() }], 0, 62_000, "");
        let md = export_markdown("Revisión", Some("10 de diciembre a las 18:01"), &Meeting::from_block(&b).unwrap());
        assert!(md.starts_with("## Revisión\n\n10 de diciembre a las 18:01 · 1 min\n"), "{md}");
        assert!(md.contains("### Resumen") && md.contains("- [ ] Medir la latencia") && md.contains("- [x] Revisar el foco"));
        assert!(md.contains("- 01:05 · Decisión — Margen") && md.contains("- 00:05 · Importante\n"), "{md}");
        assert!(!md.contains("[decision]") && !md.contains("[important]"));
        // no date, no length, nothing to say: no sub-heading line and no empty sections
        let empty = export_markdown("Vacía", None, &Meeting::from_block(&new_block("x".into(), "Vacía", None)).unwrap());
        assert_eq!(empty, "## Vacía\n");
        assert!(md.contains("[01:02] **Marta:** Hola"));
    }

    #[test]
    fn transcript_text_round_trips_for_labelled_lines() {
        let t = "Speaker 1: Hola: qué tal\nSpeaker 2: Vale";
        assert_eq!(transcript_text(&parse_transcript(t)), t);
        let p = parse_transcript("sin etiqueta\nUna frase muy larga que no es una etiqueta de hablante: algo");
        assert_eq!(p[0].speaker, "");
        assert_eq!(p[1].speaker, "");
    }

    #[test]
    fn titles_and_bookmarks_are_edited_in_place() {
        let mut b = new_block("m".into(), "Revisión", None);
        assert!(!set_title(&mut b, "  "));
        assert!(!set_title(&mut b, "Revisión"));
        assert!(set_title(&mut b, "  Revisión\nsemanal "));
        assert_eq!(Meeting::from_block(&b).unwrap().title.as_deref(), Some("Revisión semanal"));
        assert!(!set_title(&mut b, &"x".repeat(201)));

        let id1 = new_bookmark_id(&b, 5_000);
        add_bookmark(&mut b, &Bookmark { id: id1.clone(), at_ms: 5_000, kind: BookmarkType::Important, label: String::new(), created_at_ms: None });
        let id2 = new_bookmark_id(&b, 5_000);
        assert_ne!(id1, id2, "two at the same time get different ids");
        add_bookmark(&mut b, &Bookmark { id: id2.clone(), at_ms: 1_000, kind: BookmarkType::Note, label: String::new(), created_at_ms: None });
        let m = Meeting::from_block(&b).unwrap();
        assert_eq!(m.bookmarks.iter().map(|x| x.at_ms).collect::<Vec<_>>(), vec![1_000, 5_000], "sorted by time");

        assert!(update_bookmark(&mut b, &id1, Some(BookmarkType::Decision), Some("  Margen del 10 % ")));
        assert!(!update_bookmark(&mut b, &id1, Some(BookmarkType::Decision), Some("Margen del 10 %")), "no change");
        let bm = Meeting::from_block(&b).unwrap().bookmarks.into_iter().find(|x| x.id == id1).unwrap();
        assert_eq!((bm.kind, bm.label.as_str()), (BookmarkType::Decision, "Margen del 10 %"));
        assert!(update_bookmark(&mut b, &id1, None, Some("")));
        assert!(Meeting::from_block(&b).unwrap().bookmarks.iter().all(|x| x.label.is_empty()));
        assert!(!update_bookmark(&mut b, "nope", Some(BookmarkType::Note), None));

        assert!(remove_bookmark(&mut b, &id2));
        assert!(!remove_bookmark(&mut b, &id2));
        assert_eq!(Meeting::from_block(&b).unwrap().bookmarks.len(), 1);
    }

    fn recorded() -> Block {
        let mut b = new_block("m".into(), "Revisión", None);
        let segs = vec![
            Segment { start_ms: Some(1_000), end_ms: Some(4_000), speaker: "Hablante 1".into(), text: "Hola a todos.".into() },
            Segment { start_ms: Some(6_000), end_ms: Some(9_000), speaker: "Hablante 2".into(), text: "Empezamos con la latensia.".into() },
            Segment { start_ms: Some(12_000), end_ms: Some(15_000), speaker: "Hablante 1".into(), text: "Vale.".into() },
        ];
        store_recording(&mut b, &segs, 1_700_000_000_000, 20_000, "base");
        b
    }

    #[test]
    fn a_turn_is_corrected_moved_to_another_speaker_or_removed() {
        let mut b = recorded();
        assert!(edit_segment(&mut b, 1, Some("  Empezamos con   la latencia. "), None));
        assert!(!edit_segment(&mut b, 1, Some("Empezamos con la latencia."), None), "no change");
        assert!(edit_segment(&mut b, 1, None, Some("Marta")));
        assert!(!edit_segment(&mut b, 1, None, Some("M")), "too short for a speaker");
        assert!(!edit_segment(&mut b, 1, None, Some("A: b")));
        assert!(!edit_segment(&mut b, 9, Some("x"), None));
        let m = Meeting::from_block(&b).unwrap();
        assert_eq!((m.segments[1].speaker.as_str(), m.segments[1].text.as_str()), ("Marta", "Empezamos con la latencia."));
        assert_eq!(m.segments[1].end_ms, Some(9_000), "times are kept");
        assert!(b.text.contains("Marta: Empezamos con la latencia."), "{}", b.text);
        assert!(edit_segment(&mut b, 0, Some("   "), None));
        assert_eq!(Meeting::from_block(&b).unwrap().segments.len(), 2);
    }

    #[test]
    fn trimming_moves_everything_to_the_new_start() {
        let mut b = recorded();
        add_bookmark(&mut b, &Bookmark { id: "a".into(), at_ms: 2_000, kind: BookmarkType::Note, label: String::new(), created_at_ms: None });
        add_bookmark(&mut b, &Bookmark { id: "b".into(), at_ms: 7_000, kind: BookmarkType::Decision, label: String::new(), created_at_ms: None });
        assert!(!trim_recording(&mut b, 5_000, 5_000));
        assert!(trim_recording(&mut b, 5_000, 13_000));
        let m = Meeting::from_block(&b).unwrap();
        let starts: Vec<_> = m.segments.iter().map(|s| (s.start_ms, s.end_ms)).collect();
        assert_eq!(starts, vec![(Some(1_000), Some(4_000)), (Some(7_000), Some(8_000))], "the first turn is gone, the last is cut at the end");
        assert_eq!(m.bookmarks.iter().map(|x| (x.id.as_str(), x.at_ms)).collect::<Vec<_>>(), vec![("b", 2_000)]);
        assert_eq!(m.duration_ms, Some(8_000));
        assert_eq!(m.started_at_ms, Some(1_700_000_005_000));
    }

    #[test]
    fn silences_are_skipped_but_short_pauses_are_played() {
        let seg = |a: i64, e: Option<i64>, text: &str| Segment { start_ms: Some(a), end_ms: e, speaker: "A".into(), text: text.into() };
        let segs = vec![seg(1_000, Some(4_000), "uno"), seg(4_800, Some(6_000), "dos"), seg(20_000, Some(22_000), "tres")];
        let spans = speech_spans(&segs);
        assert_eq!(spans, vec![(1_000, 6_000), (20_000, 22_000)], "a 0,8 s pause joins two turns");
        assert_eq!(skip_silence(&spans, 0), None, "the first second is not worth a jump");
        assert_eq!(skip_silence(&spans, 3_000), None, "speaking");
        assert_eq!(skip_silence(&spans, 6_500), Some(19_700), "a 14 s silence");
        assert_eq!(skip_silence(&spans, 19_000), None, "too close to the next voice");
        assert_eq!(skip_silence(&spans, 23_000), None, "after the last voice");
        // Older turns have no end: it is guessed from the words, never past the next turn.
        let old = vec![seg(0, None, "una frase de cinco palabras"), seg(30_000, None, "otra")];
        assert_eq!(speech_spans(&old), vec![(0, 2_850), (30_000, 31_050)]);
        let close = vec![seg(0, None, "una frase de cinco palabras"), seg(1_000, None, "otra")];
        assert_eq!(speech_spans(&close), vec![(0, 2_050)]);
        assert!((segment_fraction(&segs, 1) - 0.5).abs() < 1e-6);
    }

    fn by() -> SummaryBy {
        SummaryBy { provider: "embedded".into(), label: "Motor de Folio".into(), local: true, at_ms: 1_700_000_000_000 }
    }

    #[test]
    fn quill_summary_keeps_made_tasks_and_reads_back() {
        let mut b = old_block();
        let s = Summary {
            narrative: " Se habló de la latencia. ".into(),
            key_points: vec!["Uno".into(), " ".into()],
            decisions: vec![Decision { text: "Medir antes de cambiar".into(), at_ms: Some(65_000) }, Decision { text: "Sin minuto".into(), at_ms: None }],
            actions: vec![
                ActionItem { title: "revisar el foco ".into(), task_block_id: None, assignee: None, due: None, at_ms: None },
                ActionItem { title: "Escribir el informe".into(), task_block_id: Some("ignorado".into()), assignee: Some("Luis".into()), due: Some("2026-12-18".into()), at_ms: Some(3_000) },
            ],
        };
        set_summary(&mut b, &s, &by());
        let m = Meeting::from_block(&b).unwrap();
        assert_eq!(m.summary.narrative, "Se habló de la latencia.");
        assert_eq!(m.summary.key_points, vec!["Uno".to_string()]);
        assert_eq!(m.summary.decisions.len(), 2);
        assert_eq!(m.summary.decisions[0].at_ms, Some(65_000));
        // the made task stays (first), the same title is not added again, the new one has no task yet
        assert_eq!(m.summary.actions.len(), 2);
        assert_eq!(m.summary.actions[0].title, "Revisar el foco");
        assert_eq!(m.summary.actions[0].task_block_id.as_deref(), Some("p_t1"));
        assert_eq!(m.summary.actions[1].title, "Escribir el informe");
        assert_eq!(m.summary.actions[1].task_block_id, None);
        assert_eq!(m.summary.actions[1].assignee.as_deref(), Some("Luis"));
        assert_eq!(m.summary.actions[1].due.as_deref(), Some("2026-12-18"));
        assert_eq!(m.summary.actions[1].at_ms, Some(3_000));
        assert_eq!(m.summary_by, Some(by()));
        // the old app's keys are still there in its shape
        let sm = b.extra.get("meetingNoteSummary").unwrap();
        assert!(sm.get("keyPoints").unwrap().is_array());
        assert!(sm["actionItems"][1]["taskBlockId"].is_null());
        // nothing else of the block changed
        assert_eq!(b.text, old_block().text);
        assert_eq!(b.extra.get("meetingNoteBookmarks"), old_block().extra.get("meetingNoteBookmarks"));
    }

    #[test]
    fn speaker_hints_are_kept_applied_and_dismissed() {
        let mut b = old_block();
        assert!(Meeting::from_block(&b).unwrap().speaker_hints.is_empty());
        let hints = vec![
            SpeakerHint { label: "Speaker 1".into(), name: "Luis".into(), why: "Le llaman Luis".into() },
            SpeakerHint { label: "Speaker 2".into(), name: "Irene".into(), why: String::new() },
            SpeakerHint { label: "Speaker 9".into(), name: "Nadie".into(), why: String::new() },
        ];
        set_speaker_hints(&mut b, &hints);
        let m = Meeting::from_block(&b).unwrap();
        assert_eq!(m.speaker_hints.len(), 3);
        // only labels still in the transcript are offered
        assert_eq!(m.live_hints().iter().map(|h| h.name.as_str()).collect::<Vec<_>>(), vec!["Luis", "Irene"]);
        let mut one = b.clone();
        assert!(remove_speaker_hint(&mut one, "Speaker 2"));
        assert_eq!(Meeting::from_block(&one).unwrap().live_hints().len(), 1);
        let mut no = b.clone();
        assert!(clear_speaker_hints(&mut no));
        assert!(!no.extra.contains_key("meetingNoteSpeakerHints"));
        let live = Meeting::from_block(&b).unwrap().live_hints();
        assert!(accept_speaker_hints(&mut b, &live));
        let m = Meeting::from_block(&b).unwrap();
        assert_eq!(m.speakers(), vec!["Luis".to_string(), "Irene".to_string()]);
        assert!(m.speaker_hints.is_empty());
        assert!(b.text.starts_with("Luis: Hola a todos."));
        set_speaker_hints(&mut b, &[]);
        assert!(!b.extra.contains_key("meetingNoteSpeakerHints"));
    }

    #[test]
    fn a_recording_of_another_device_is_not_an_interrupted_one() {
        let mut b = new_block("m".into(), "Junta", None);
        b.extra.insert("meetingNoteStartedAtMs".into(), 1_000.into());
        set_recorder(&mut b.extra, "phone-1", true);
        let m = Meeting::from_block(&b).unwrap();
        assert!(m.unfinished());
        assert!(m.elsewhere("pc", 60_000).is_some_and(|r| r.phone));
        assert!(m.elsewhere("phone-1", 60_000).is_none(), "its own is not elsewhere");
        assert!(m.elsewhere("pc", 1_000 + PATIENCE_MS).is_none(), "it is not waited for for ever");
        store_recording(&mut b, &[], 1_000, 5_000, "");
        let m = Meeting::from_block(&b).unwrap();
        assert!(m.recorder.is_none() && !m.unfinished());
    }

    #[test]
    fn how_much_each_one_talked() {
        let seg = |who: &str, a: i64, b: Option<i64>, text: &str| Segment { start_ms: Some(a), end_ms: b, speaker: who.into(), text: text.into() };
        let t = talk(&[
            seg("Ana", 0, Some(10_000), "¿Empezamos? Sí."),
            seg("Ana", 10_000, Some(30_000), "uno dos tres (¿cuatro?)"),
            seg("Luis", 30_000, Some(40_000), "vale"),
            seg("Ana", 41_000, Some(51_000), "bien"),
            seg("", 51_000, Some(90_000), "ruido"),
        ]);
        assert_eq!(t.iter().map(|t| (t.speaker.as_str(), t.ms, t.turns, t.longest_ms, t.questions, t.words)).collect::<Vec<_>>(), [("Ana", Some(40_000), 2, Some(30_000), 2, 7), ("Luis", Some(10_000), 1, Some(10_000), 0, 1)]);
        assert!((t[0].share - 0.8).abs() < 1e-6);
        assert_eq!((t[0].pace(), t[1].pace()), (Some(11), None));
        // Without minutes, by words; without an end, up to the next line.
        let old = talk(&parse_transcript("Ana: uno dos tres\nLuis: cuatro"));
        assert_eq!((old[0].ms, old[0].share, old[0].longest_ms), (None, 0.75, None));
        assert_eq!(talk(&[seg("Ana", 0, None, &"a ".repeat(100)), seg("Luis", 5_000, Some(9_000), "b")])[0].ms, Some(5_000));
        assert!(talk(&[]).is_empty());
    }
}
