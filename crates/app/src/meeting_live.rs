//! The state of the meeting being recorded, fed by [`EngineEvent`]s. Pure (no GPUI): the tab-strip bar,
//! the meeting page, the hub strip and the floating popup all draw from this one value.

use crate::engine::{EngineError, EngineEvent, Step};
use crate::meeting::{Bookmark, BookmarkType, Segment};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Recording,
    Paused,
    /// After "Detener": the engine is finishing (steps shown).
    Processing,
    /// Processing is over and the result is stored.
    Done,
    Failed,
}

/// The "Terminando la reunión" steps. The summary step belongs to Quill and is never fed by the engine.
pub const STEPS: [Step; 3] = [Step::Transcribe, Step::Speakers, Step::Summary];

#[derive(Clone, Debug, PartialEq)]
pub struct StepState {
    pub step: Step,
    /// `None` = cannot be measured (shown as a bar with no percentage).
    pub fraction: Option<f32>,
    pub detail: String,
    pub done: bool,
}

/// The bookmark just added: its type can still be changed from the confirmation (toast, popup).
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub id: String,
    pub at_ms: i64,
    pub kind: BookmarkType,
}

#[derive(Clone, Debug)]
pub struct Live {
    pub page_id: String,
    pub block_id: String,
    pub title: String,
    pub phase: Phase,
    pub elapsed_ms: i64,
    pub started_ms: i64,
    pub mic: f32,
    pub system: f32,
    pub segments: Vec<Segment>,
    /// The line being spoken now.
    pub partial: Option<(String, String)>,
    pub bookmarks: Vec<Bookmark>,
    pub problems: Vec<EngineError>,
    pub steps: Vec<StepState>,
    pub failed: Option<EngineError>,
    /// Filled at the end by the engine; the app stores it in the block.
    pub result: Option<(Vec<Segment>, Option<String>, i64)>,
    pub live_transcript: bool,
    /// Which tracks this recording captures (from the pre-flight sheet).
    pub mic_on: bool,
    pub system_on: bool,
    /// Tracks muted right now (they record silence; the clock goes on).
    pub mic_muted: bool,
    pub system_muted: bool,
    /// The bookmark just added, while its confirmation is up.
    pub mark: Option<Mark>,
}

impl Live {
    pub fn new(page_id: String, block_id: String, title: String, started_ms: i64, live_transcript: bool) -> Self {
        Self {
            page_id,
            block_id,
            title,
            phase: Phase::Recording,
            elapsed_ms: 0,
            started_ms,
            mic: 0.,
            system: 0.,
            segments: Vec::new(),
            partial: None,
            bookmarks: Vec::new(),
            problems: Vec::new(),
            steps: STEPS.iter().map(|s| StepState { step: *s, fraction: Some(0.), detail: String::new(), done: false }).collect(),
            failed: None,
            result: None,
            live_transcript,
            mic_on: true,
            system_on: true,
            mic_muted: false,
            system_muted: false,
            mark: None,
        }
    }

    pub fn is_active(&self) -> bool {
        matches!(self.phase, Phase::Recording | Phase::Paused)
    }

    /// Fold one engine event in.
    pub fn apply(&mut self, ev: EngineEvent) {
        match ev {
            EngineEvent::Level { mic, system } => {
                self.mic = if self.mic_muted { 0. } else { mic };
                self.system = if self.system_muted { 0. } else { system };
            }
            EngineEvent::Partial { speaker, text } => {
                if self.live_transcript {
                    self.partial = Some((speaker, text));
                }
            }
            EngineEvent::Final(seg) => {
                self.partial = None;
                if self.live_transcript {
                    self.segments.push(seg);
                }
            }
            EngineEvent::Bookmark { at_ms, kind } => self.add_bookmark(at_ms, kind),
            EngineEvent::Progress { step, fraction, detail } => {
                self.phase = Phase::Processing;
                for s in &mut self.steps {
                    // Earlier steps are done as soon as a later one reports.
                    let (a, b) = (STEPS.iter().position(|x| *x == s.step), STEPS.iter().position(|x| *x == step));
                    if a < b {
                        s.done = true;
                        s.fraction = Some(1.);
                    } else if s.step == step {
                        s.fraction = fraction;
                        s.detail = detail.clone();
                    }
                }
            }
            EngineEvent::Problem(p) => {
                // a device that came back clears its "disconnected" card
                if let EngineError::DeviceBack { mic } = &p {
                    self.problems.retain(|x| !matches!(x, EngineError::DeviceLost { mic: m, .. } if m == mic));
                }
                if !self.problems.contains(&p) {
                    self.problems.push(p);
                }
            }
            EngineEvent::Finished { segments, audio, duration_ms } => {
                for s in &mut self.steps {
                    if s.step != Step::Summary {
                        s.done = true;
                        s.fraction = Some(1.);
                    }
                }
                self.phase = Phase::Done;
                self.elapsed_ms = duration_ms;
                self.result = Some((segments, audio, duration_ms));
            }
            EngineEvent::Failed(e) => {
                self.phase = Phase::Failed;
                self.failed = Some(e);
            }
        }
    }

    /// Add a bookmark at `at_ms` (ids are made from the start time and the count: unique within the meeting).
    pub fn add_bookmark(&mut self, at_ms: i64, kind: BookmarkType) {
        let id = format!("bm-{}-{}", self.started_ms, self.bookmarks.len() + 1);
        self.bookmarks.push(Bookmark { id, at_ms, kind, label: String::new(), created_at_ms: Some(self.started_ms + at_ms) });
    }

    /// Add a bookmark the user just made and keep it as [`Live::mark`] (its type can be changed for a
    /// moment). Returns its id.
    pub fn mark(&mut self, at_ms: i64, kind: BookmarkType) -> String {
        self.add_bookmark(at_ms, kind);
        let id = self.bookmarks.last().map(|b| b.id.clone()).unwrap_or_default();
        self.mark = Some(Mark { id: id.clone(), at_ms, kind });
        id
    }

    /// Change the type of the bookmark just made. False when there is none.
    pub fn retype_mark(&mut self, kind: BookmarkType) -> bool {
        let Some(m) = self.mark.as_mut() else { return false };
        let Some(b) = self.bookmarks.iter_mut().find(|b| b.id == m.id) else { return false };
        b.kind = kind;
        m.kind = kind;
        true
    }

    /// The confirmation of bookmark `id` is over (a newer one keeps its own).
    pub fn end_mark(&mut self, id: &str) {
        if self.mark.as_ref().is_some_and(|m| m.id == id) {
            self.mark = None;
        }
    }

    /// Overall processing progress, 0..=1, over the steps the engine owns.
    pub fn processing_fraction(&self) -> f32 {
        let own: Vec<&StepState> = self.steps.iter().filter(|s| s.step != Step::Summary).collect();
        let sum: f32 = own.iter().map(|s| if s.done { 1. } else { s.fraction.unwrap_or(0.) }).sum();
        sum / own.len().max(1) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn live() -> Live {
        Live::new("p".into(), "b".into(), "T".into(), 1_000, true)
    }

    #[test]
    fn partials_settle_and_levels_follow() {
        let mut l = live();
        l.apply(EngineEvent::Level { mic: 0.5, system: 0.2 });
        l.apply(EngineEvent::Partial { speaker: "Tú".into(), text: "Hola".into() });
        assert_eq!(l.partial.as_ref().unwrap().1, "Hola");
        l.apply(EngineEvent::Final(Segment { start_ms: Some(0), speaker: "Tú".into(), text: "Hola a todos".into() }));
        assert!(l.partial.is_none());
        assert_eq!(l.segments.len(), 1);
        assert_eq!((l.mic, l.system), (0.5, 0.2));
    }

    #[test]
    fn without_live_transcript_nothing_is_shown_but_the_clock() {
        let mut l = Live::new("p".into(), "b".into(), "T".into(), 0, false);
        l.apply(EngineEvent::Partial { speaker: "A".into(), text: "x".into() });
        l.apply(EngineEvent::Final(Segment { start_ms: None, speaker: "A".into(), text: "x".into() }));
        assert!(l.segments.is_empty() && l.partial.is_none());
    }

    #[test]
    fn bookmarks_get_unique_ids_and_problems_are_not_repeated() {
        let mut l = live();
        l.add_bookmark(5_000, BookmarkType::Decision);
        l.add_bookmark(9_000, BookmarkType::Note);
        assert_ne!(l.bookmarks[0].id, l.bookmarks[1].id);
        assert_eq!(l.bookmarks[1].created_at_ms, Some(10_000));
        l.apply(EngineEvent::Problem(EngineError::NoGpu));
        l.apply(EngineEvent::Problem(EngineError::NoGpu));
        assert_eq!(l.problems.len(), 1);
    }

    #[test]
    fn progress_marks_earlier_steps_done_and_finishing_keeps_the_summary_step_open() {
        let mut l = live();
        l.apply(EngineEvent::Progress { step: Step::Transcribe, fraction: Some(0.4), detail: "3 de 8".into() });
        assert_eq!(l.phase, Phase::Processing);
        assert!(!l.steps[0].done);
        l.apply(EngineEvent::Progress { step: Step::Speakers, fraction: Some(0.5), detail: String::new() });
        assert!(l.steps[0].done && !l.steps[1].done);
        assert!((l.processing_fraction() - 0.75).abs() < 1e-6);
        l.apply(EngineEvent::Finished { segments: vec![], audio: None, duration_ms: 77 });
        assert_eq!(l.phase, Phase::Done);
        assert!(l.steps[1].done && !l.steps[2].done, "Quill's step is never completed by the engine");
        assert_eq!(l.result.as_ref().unwrap().2, 77);
    }

    #[test]
    fn the_bookmark_just_made_can_change_type_until_its_confirmation_ends() {
        let mut l = live();
        let a = l.mark(3_000, BookmarkType::Important);
        assert!(l.retype_mark(BookmarkType::Decision));
        assert_eq!(l.bookmarks[0].kind, BookmarkType::Decision);
        let b = l.mark(8_000, BookmarkType::Important);
        assert_ne!(a, b);
        // the first one's timer ends: the newer confirmation stays
        l.end_mark(&a);
        assert!(l.mark.is_some());
        assert!(l.retype_mark(BookmarkType::Question));
        assert_eq!((l.bookmarks[0].kind, l.bookmarks[1].kind), (BookmarkType::Decision, BookmarkType::Question));
        l.end_mark(&b);
        assert!(l.mark.is_none() && !l.retype_mark(BookmarkType::Note));
    }

    #[test]
    fn a_muted_track_shows_no_level() {
        let mut l = live();
        l.mic_muted = true;
        l.apply(EngineEvent::Level { mic: 0.7, system: 0.4 });
        assert_eq!((l.mic, l.system), (0., 0.4));
    }

    #[test]
    fn a_fatal_error_ends_the_session() {
        let mut l = live();
        l.apply(EngineEvent::Failed(EngineError::MicPermission));
        assert_eq!(l.phase, Phase::Failed);
        assert!(!l.is_active());
    }
}
