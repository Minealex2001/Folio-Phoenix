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
/// «Reconocer voces conocidas» belongs to the app (`voices.rs`): it runs after the engine finished.
pub const STEPS: [Step; 4] = [Step::Transcribe, Step::Speakers, Step::Voices, Step::Summary];

/// Where «Reconocer voces conocidas» is.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum VoicesStep {
    /// Nothing to recognise (no prints: an older engine, separation off, recognition off).
    #[default]
    None,
    /// The engine finished with prints: the app recognises them before the result is kept.
    Pending,
    Running,
    /// Who was recognised (one assignment per print).
    Done(Vec<folio_meeting::voices::Assignment>),
}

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

/// A warning about the recording itself, shown where the recording is (page, bar, popup) until it no
/// longer holds or the user dismisses it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alert {
    /// The microphone is muted and someone is talking into it.
    TalkingMuted,
    /// The system track has been exactly silent for [`SILENT_SYSTEM_MS`]: the call probably plays on
    /// another device.
    NoSystemAudio,
    /// The engine says the disk is nearly full (the page also shows the engine's own card, with figures).
    DiskLow,
    /// Two hours or more of recording: maybe the meeting ended and nobody pressed Detener.
    Long,
}

/// Recording time of exact silence on the system track before [`Alert::NoSystemAudio`].
pub const SILENT_SYSTEM_MS: i64 = 30_000;
/// Level (display scale) of the muted microphone that counts as talking.
const TALKING_LEVEL: f32 = 0.2;
/// The "talking muted" score: +2 per loud level, -1 per quiet one (levels come ~10 a second). The
/// warning shows from `TALK_ON` (about a second and a half of voice) and goes when the score is back to 0.
const TALK_ON: u32 = 15;
const TALK_MAX: u32 = 40;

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
    /// The lines being spoken now, one per voice (two people can talk at once), the one that began first ahead.
    pub partials: Vec<(String, String)>,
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
    /// The voice prints the engine sent (protocol 7) and whether they are to be recognised (set at start from
    /// «Reconocer voces conocidas» and «Separar hablantes»).
    pub voice_prints: Vec<folio_meeting::proto::VoicePrint>,
    pub recognise: bool,
    pub voices: VoicesStep,
    /// Quill Cloud is hearing it (`meet_far.rs`), or was.
    pub far: Option<crate::meet_far::Far>,
    talk_score: u32,
    talking_muted: bool,
    /// Recording time since which the system track is exactly silent.
    silent_since: Option<i64>,
    /// The last "llevas N h grabando" reminder given (hours).
    told_hours: i64,
    /// Warnings the user closed (each comes back once its cause has gone and returned).
    dismissed: Vec<Alert>,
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
            partials: Vec::new(),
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
            voice_prints: Vec::new(),
            recognise: false,
            voices: VoicesStep::None,
            far: None,
            talk_score: 0,
            talking_muted: false,
            silent_since: None,
            told_hours: 0,
            dismissed: Vec::new(),
        }
    }

    /// The warning to show now, if any (talking muted first: it loses words right now).
    pub fn alert(&self) -> Option<Alert> {
        if self.phase != Phase::Recording {
            return None;
        }
        let show = |a: Alert| !self.dismissed.contains(&a);
        if self.talking_muted && self.mic_muted && show(Alert::TalkingMuted) {
            return Some(Alert::TalkingMuted);
        }
        if show(Alert::DiskLow) && self.problems.iter().any(|p| matches!(p, EngineError::DiskLow { .. })) {
            return Some(Alert::DiskLow);
        }
        if self.system_on && !self.system_muted && self.silent_since.is_some_and(|s| self.elapsed_ms - s >= SILENT_SYSTEM_MS) && show(Alert::NoSystemAudio) {
            return Some(Alert::NoSystemAudio);
        }
        if self.told_hours > 0 && show(Alert::Long) {
            return Some(Alert::Long);
        }
        None
    }

    /// Hours recorded, when a "still recording" reminder is due: at 2 h, then every hour. Once each.
    pub fn due_reminder(&mut self) -> Option<i64> {
        let h = self.elapsed_ms / 3_600_000;
        if self.is_active() && h >= 2 && h > self.told_hours {
            self.told_hours = h;
            // each new hour asks again, also where the last one was closed
            self.dismissed.retain(|a| *a != Alert::Long);
            return Some(h);
        }
        None
    }

    /// The user closed the warning: it stays away until its cause ends and comes back.
    pub fn dismiss_alert(&mut self, a: Alert) {
        if !self.dismissed.contains(&a) {
            self.dismissed.push(a);
        }
    }

    /// A track was muted or unmuted: the warnings about it start over.
    pub fn set_muted(&mut self, mic: bool, on: bool) {
        if mic {
            self.mic_muted = on;
            self.mic = 0.;
            self.talk_score = 0;
            self.talking_muted = false;
            self.dismissed.retain(|a| *a != Alert::TalkingMuted);
        } else {
            self.system_muted = on;
            self.system = 0.;
            self.silent_since = None;
            self.dismissed.retain(|a| *a != Alert::NoSystemAudio);
        }
    }

    fn watch_levels(&mut self, system: f32, muted_mic: Option<f32>) {
        if self.phase != Phase::Recording {
            return;
        }
        match muted_mic {
            Some(v) if self.mic_muted && v >= TALKING_LEVEL => self.talk_score = (self.talk_score + 2).min(TALK_MAX),
            _ => self.talk_score = self.talk_score.saturating_sub(1),
        }
        if self.talk_score >= TALK_ON {
            if !self.talking_muted {
                crate::diag::info("meetings: speaking while the mic is muted", &[("level", muted_mic.into()), ("ms", self.elapsed_ms.into())]);
            }
            self.talking_muted = true;
        } else if self.talk_score == 0 && self.talking_muted {
            self.talking_muted = false;
            self.dismissed.retain(|a| *a != Alert::TalkingMuted);
        }
        if self.system_on && !self.system_muted && system == 0. {
            if self.silent_since.is_none() {
                crate::diag::debug("meetings: system audio has no signal", &[("ms", self.elapsed_ms.into())]);
            }
            self.silent_since.get_or_insert(self.elapsed_ms);
        } else if system > 0. {
            if let Some(since) = self.silent_since.take() {
                crate::diag::info("meetings: system audio has signal again", &[("silence_ms", (self.elapsed_ms - since).into()), ("level", system.into())]);
            }
            self.silent_since = None;
            self.dismissed.retain(|a| *a != Alert::NoSystemAudio);
        }
    }

    pub fn is_active(&self) -> bool {
        matches!(self.phase, Phase::Recording | Phase::Paused)
    }

    /// Something is being done with what was recorded (not when Quill Cloud stopped halfway: that waits for the person).
    pub fn is_processing(&self) -> bool {
        self.phase == Phase::Processing && self.far.as_ref().is_none_or(|f| f.stop.is_none())
    }

    /// Fold one engine event in.
    pub fn apply(&mut self, ev: EngineEvent) {
        match ev {
            EngineEvent::Level { mic, system, muted_mic } => {
                self.mic = if self.mic_muted { 0. } else { mic };
                self.system = if self.system_muted { 0. } else { system };
                self.watch_levels(system, muted_mic);
            }
            EngineEvent::Partial { speaker, text } => {
                if self.live_transcript {
                    match self.partials.iter_mut().find(|p| p.0 == speaker) {
                        _ if text.trim().is_empty() => self.partials.retain(|p| p.0 != speaker),
                        Some(p) => p.1 = text,
                        None => self.partials.push((speaker, text)),
                    }
                }
            }
            EngineEvent::Final(seg) => {
                self.partials.retain(|p| p.0 != seg.speaker);
                if self.live_transcript {
                    self.segments.push(seg);
                }
            }
            EngineEvent::Bookmark { at_ms, kind, label } => {
                self.add_bookmark(at_ms, kind);
                if let Some(b) = self.bookmarks.last_mut() {
                    b.label = label;
                }
            }
            EngineEvent::Progress { step, fraction, detail } => {
                if self.phase != Phase::Processing {
                    crate::diag::info("meetings: processing after stop", &[("step", crate::diag::text(format!("{step:?}"))), ("live_lines", self.segments.len().into())]);
                }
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
            EngineEvent::Recorded { session, duration_ms } => {
                self.phase = Phase::Processing;
                self.elapsed_ms = duration_ms;
                self.far = Some(crate::meet_far::Far::new(session));
            }
            EngineEvent::Voices(v) => self.voice_prints = v,
            EngineEvent::Finished { segments, audio, duration_ms } => {
                let recognise = self.recognise && !self.voice_prints.is_empty();
                for s in &mut self.steps {
                    if s.step != Step::Summary && (s.step != Step::Voices || !recognise) {
                        s.done = true;
                        s.fraction = Some(1.);
                    }
                }
                // with prints to recognise, the app finishes the processing (`voices_done`)
                if recognise {
                    self.phase = Phase::Processing;
                    self.voices = VoicesStep::Pending;
                    if let Some(s) = self.steps.iter_mut().find(|s| s.step == Step::Voices) {
                        s.fraction = None;
                        s.detail = folio_i18n::tr!("meet-live-comparing-voices");
                    }
                } else {
                    self.phase = Phase::Done;
                }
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

    /// «Reconocer voces conocidas» is over: its line says who was recognised. The phase goes to `Done` with
    /// [`Live::finish_voices`] (the app keeps the step on screen for a moment first).
    pub fn voices_done(&mut self, a: Vec<folio_meeting::voices::Assignment>) {
        let detail = crate::voices::outcome_line(&a);
        if let Some(s) = self.steps.iter_mut().find(|s| s.step == Step::Voices) {
            s.done = true;
            s.fraction = Some(1.);
            s.detail = detail;
        }
        self.voices = VoicesStep::Done(a);
    }

    /// The processing is over (after «Reconocer voces conocidas»).
    pub fn finish_voices(&mut self) {
        if self.phase == Phase::Processing && self.result.is_some() {
            self.phase = Phase::Done;
        }
    }

    /// Overall processing progress, 0..=1, over the steps the engine owns.
    pub fn processing_fraction(&self) -> f32 {
        if let Some(f) = &self.far {
            return f.fraction();
        }
        let own: Vec<&StepState> = self.steps.iter().filter(|s| !matches!(s.step, Step::Summary | Step::Voices)).collect();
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
        l.apply(EngineEvent::Level { mic: 0.5, system: 0.2, muted_mic: None });
        l.apply(EngineEvent::Partial { speaker: "Tú".into(), text: "Hola".into() });
        l.apply(EngineEvent::Partial { speaker: "Otros".into(), text: "Sí".into() });
        l.apply(EngineEvent::Partial { speaker: "Tú".into(), text: "Hola a".into() });
        let now = |l: &Live| l.partials.iter().map(|p| format!("{}: {}", p.0, p.1)).collect::<Vec<_>>();
        assert_eq!(now(&l), ["Tú: Hola a", "Otros: Sí"], "each voice keeps its line and its place");
        l.apply(EngineEvent::Final(Segment { end_ms: None, start_ms: Some(0), speaker: "Tú".into(), text: "Hola a todos".into() }));
        assert_eq!(now(&l), ["Otros: Sí"], "a finished line only takes its own voice off");
        l.apply(EngineEvent::Partial { speaker: "Otros".into(), text: String::new() });
        assert!(l.partials.is_empty());
        assert_eq!(l.segments.len(), 1);
        assert_eq!((l.mic, l.system), (0.5, 0.2));
    }

    #[test]
    fn without_live_transcript_nothing_is_shown_but_the_clock() {
        let mut l = Live::new("p".into(), "b".into(), "T".into(), 0, false);
        l.apply(EngineEvent::Partial { speaker: "A".into(), text: "x".into() });
        l.apply(EngineEvent::Final(Segment { end_ms: None, start_ms: None, speaker: "A".into(), text: "x".into() }));
        assert!(l.segments.is_empty() && l.partials.is_empty());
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
        assert!(l.steps[1].done && !l.steps[3].done, "Quill's step is never completed by the engine");
        assert!(l.steps[2].done, "no prints: nothing to recognise");
        assert_eq!(l.result.as_ref().unwrap().2, 77);
    }

    #[test]
    fn with_prints_the_app_recognises_before_the_result_is_kept() {
        use folio_meeting::voices::{Assignment, Verdict};
        let mut l = live();
        l.recognise = true;
        l.apply(EngineEvent::Voices(vec![folio_meeting::proto::VoicePrint { speaker: "Hablante 1".into(), model: "campp".into(), vector: vec![1.], speech_ms: 9_000, sample: None }]));
        l.apply(EngineEvent::Finished { segments: vec![], audio: None, duration_ms: 77 });
        assert_eq!((l.phase, &l.voices), (Phase::Processing, &VoicesStep::Pending));
        assert!(!l.steps[2].done);
        l.voices_done(vec![Assignment { speaker: "Hablante 1".into(), verdict: Verdict::Known { voice_id: 1, name: "Ana Ruiz".into() } }]);
        assert!(l.steps[2].done && l.steps[2].detail.contains("Ana Ruiz"));
        assert_eq!(l.phase, Phase::Processing, "the line stays a moment");
        l.finish_voices();
        assert_eq!(l.phase, Phase::Done);
        // recognition off: prints are ignored
        let mut l = live();
        l.apply(EngineEvent::Voices(vec![folio_meeting::proto::VoicePrint { speaker: "Hablante 1".into(), model: "campp".into(), vector: vec![1.], speech_ms: 9_000, sample: None }]));
        l.apply(EngineEvent::Finished { segments: vec![], audio: None, duration_ms: 77 });
        assert_eq!((l.phase, &l.voices), (Phase::Done, &VoicesStep::None));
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
        l.apply(EngineEvent::Level { mic: 0.7, system: 0.4, muted_mic: None });
        assert_eq!((l.mic, l.system), (0., 0.4));
    }

    #[test]
    fn a_fatal_error_ends_the_session() {
        let mut l = live();
        l.apply(EngineEvent::Failed(EngineError::MicPermission));
        assert_eq!(l.phase, Phase::Failed);
        assert!(!l.is_active());
    }

    /// `n` level events, 100 ms of recording each.
    fn level(l: &mut Live, system: f32, muted_mic: Option<f32>, n: usize) {
        for _ in 0..n {
            l.elapsed_ms += 100;
            l.apply(EngineEvent::Level { mic: 0.3, system, muted_mic });
        }
    }

    #[test]
    fn talking_into_a_muted_microphone_is_warned_until_it_stops_or_is_dismissed() {
        let mut l = live();
        l.set_muted(true, true);
        level(&mut l, 0.2, Some(0.02), 30);
        assert_eq!(l.alert(), None, "a quiet room is not talking");
        level(&mut l, 0.2, Some(0.5), 4);
        assert_eq!(l.alert(), None, "a cough is not talking");
        level(&mut l, 0.2, Some(0.5), 10);
        assert_eq!(l.alert(), Some(Alert::TalkingMuted));
        level(&mut l, 0.2, Some(0.02), 3);
        assert_eq!(l.alert(), Some(Alert::TalkingMuted), "a pause between words keeps it");
        l.dismiss_alert(Alert::TalkingMuted);
        level(&mut l, 0.2, Some(0.5), 10);
        assert_eq!(l.alert(), None, "dismissed while the talking goes on");
        level(&mut l, 0.2, Some(0.02), TALK_MAX as usize);
        level(&mut l, 0.2, Some(0.5), 10);
        assert_eq!(l.alert(), Some(Alert::TalkingMuted), "back after a silence");
        l.set_muted(true, false);
        assert_eq!(l.alert(), None, "unmuting ends it");
        l.phase = Phase::Paused;
        l.set_muted(true, true);
        level(&mut l, 0.2, Some(0.5), 20);
        assert_eq!(l.alert(), None, "not while paused");
    }

    #[test]
    fn a_silent_system_track_is_warned_after_thirty_seconds() {
        let mut l = live();
        level(&mut l, 0.0, None, (SILENT_SYSTEM_MS / 100) as usize);
        assert_eq!(l.alert(), None);
        level(&mut l, 0.0, None, 1);
        assert_eq!(l.alert(), Some(Alert::NoSystemAudio));
        l.dismiss_alert(Alert::NoSystemAudio);
        level(&mut l, 0.0, None, 50);
        assert_eq!(l.alert(), None);
        level(&mut l, 0.1, None, 1);
        level(&mut l, 0.0, None, (SILENT_SYSTEM_MS / 100) as usize + 1);
        assert_eq!(l.alert(), Some(Alert::NoSystemAudio), "sound came and went: warned again");
        l.set_muted(false, true);
        assert_eq!(l.alert(), None, "a muted system track is meant to be silent");
        let mut off = live();
        off.system_on = false;
        level(&mut off, 0.0, None, 400);
        assert_eq!(off.alert(), None, "not recorded at all");
    }

    #[test]
    fn a_recovered_bookmark_keeps_its_note() {
        let mut l = live();
        l.apply(EngineEvent::Bookmark { at_ms: 4_000, kind: BookmarkType::Decision, label: "Se aprueba".into() });
        assert_eq!((l.bookmarks[0].kind, l.bookmarks[0].label.as_str()), (BookmarkType::Decision, "Se aprueba"));
    }

    #[test]
    fn a_long_recording_is_reminded_at_two_hours_then_every_hour() {
        let mut l = live();
        l.elapsed_ms = 3_599_000 * 2;
        assert_eq!(l.due_reminder(), None);
        l.elapsed_ms = 7_200_000;
        assert_eq!(l.due_reminder(), Some(2));
        assert_eq!(l.due_reminder(), None, "once");
        l.elapsed_ms = 10_900_000;
        assert_eq!(l.due_reminder(), Some(3));
        assert_eq!(l.alert(), Some(Alert::Long), "the reminder stays on the bar and the floating window");
        l.dismiss_alert(Alert::Long);
        assert_eq!(l.alert(), None);
        l.elapsed_ms = 4 * 3_600_000;
        assert_eq!(l.due_reminder(), Some(4));
        assert_eq!(l.alert(), Some(Alert::Long), "a new hour asks again");
        l.problems.push(EngineError::DiskLow { free_mb: 900, minutes_left: 60 });
        assert_eq!(l.alert(), Some(Alert::DiskLow), "a full disk comes before the reminder");
    }
}
