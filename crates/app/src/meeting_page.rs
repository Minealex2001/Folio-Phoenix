//! The meeting page: the finished meeting as the "Cuando termina" frame of the approved mockup (summary,
//! decisions, actions, bookmarks on the left; the transcript with search, speakers and the meeting map on
//! the right; a playback bar) and, while recording, the live frame (the page's notes on the left, the live
//! transcript on the right) and the processing view. It only shows data; `meetings_glue.rs` carries out the
//! events. Quill's parts (summary, speakers' names, questions) are run by `quill/meeting.rs`; the page only shows
//! their state ([`QuillMeet`]).

use std::cell::Cell;
use std::rc::Rc;
use web_time::{Duration, Instant};

use folio_meeting::player::Player;

use folio_core::Block;
use folio_ui::motion::{Edge, Presence, leave, pop_in, pulse, replay_id, slide_in};
use folio_ui::prelude::*;
use folio_ui::{mix, tokens};
use gpui::AnimationExt as _;
use gpui::{
    AnyElement, Context, Entity, EventEmitter, FocusHandle, FollowMode, InteractiveElement, IntoElement, ListAlignment, ListState, ParentElement, Render, SharedString, Styled,
    Subscription, Window, div, list, prelude::*, px,
};

use crate::clock::Clock;
use crate::field::{FieldEvent, TextField};
use crate::textarea::TextArea;
use crate::meeting::{
    self, Bookmark, BookmarkType, Hit, Meeting, Segment, clock as fmt_clock, export_markdown, fingerprint, length_label, search_transcript, speaker_shares,
};
use crate::meeting_live::{Live, Phase};
use crate::meetings_ui::{minute_link, speaker_chip, speaker_colors};
use crate::page::PageView;

#[path = "meeting_page_help.rs"]
mod help;
#[path = "meeting_page_talk.rs"]
mod talk_card;
#[path = "meeting_page_voices.rs"]
mod voices_card;

/// The turn's text with the search hits marked. One styled text, so it wraps like the plain one (the hub's
/// `highlighted` is a row of separate pieces, and a piece never breaks inside).
fn highlighted_text(t: &folio_ui::Tokens, text: &str, query: &str) -> AnyElement {
    let hl = gpui::HighlightStyle { color: Some(t.text_strong), background_color: Some(t.accent_highlight), ..Default::default() };
    gpui::StyledText::new(SharedString::from(text.to_string())).with_highlights(meeting::find_all(text, query).into_iter().map(|r| (r, hl))).into_any_element()
}

/// Controls of the recording in progress.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LiveCmd {
    Pause,
    Resume,
    Stop,
    Bookmark(BookmarkType),
    /// Mute (`on`) or unmute the microphone (`mic`) or the system output while recording.
    Mute { mic: bool, on: bool },
    /// Change the type of the bookmark just made ([`crate::meeting_live::Live::mark`]).
    Retype(BookmarkType),
    /// A note at the current minute (a «Nota» bookmark with this text).
    Note(String),
    /// Close a warning about the recording.
    Dismiss(crate::meeting_live::Alert),
}

pub enum MeetingEvent {
    /// Back to the hub.
    Back,
    /// The block changed (renamed speaker, action meta, ...): write it.
    Save(Block),
    /// Make action `index` a task block.
    CreateTask(usize),
    /// Make every action without a task a task block.
    CreateAllTasks,
    Export { name: String, markdown: String },
    CopyText(String),
    Live(LiveCmd),
    /// Open the page in the editor (to write notes).
    OpenNotes,
    /// The meeting's own title changed (its header).
    Rename(String),
    /// Ask to delete the meeting's audio (`true`) or the whole meeting.
    Delete { audio_only: bool },
    /// Keep only `from_ms..to_ms` of the recording (the transcript and bookmarks follow).
    TrimAudio { from_ms: i64, to_ms: i64 },
    /// Transcribe the kept audio again, telling the voices apart. `far`: Quill Cloud does it.
    Again { far: bool },
    /// What to do with the one Quill Cloud is hearing.
    Far(crate::meet_far::FarCmd),
    /// Save a copy of the recording as a WAV file (named after `name`).
    ExportAudio { name: String },
    /// «Preguntar» (Quill, about this meeting).
    Ask(String),
    /// Quill writes (or writes again) the summary (and the speakers' names when they use the same model).
    Summarize,
    /// «Pedir nombres a Quill»: only the speakers' names.
    NameSpeakers,
    /// Open Quill's set-up (no provider yet).
    QuillSetup,
    /// «Ayuda» while recording.
    Help(crate::quill::live_help::HelpCmd),
    /// «Voces conocidas» (`voices.rs`): engine speaker `speaker` was named (its lines already carry `name`); with
    /// `remember`, its voice is kept in the notebook.
    VoiceNamed { speaker: String, name: String, remember: bool },
    /// «Sí» on «¿Es Marta Gil?» (the lines already carry her name).
    VoiceConfirm { speaker: String, voice_id: i64 },
    /// «No» on a proposal, or «No es Ana» on a recognised speaker (the lines are back to «Hablante N»).
    VoiceReject { speaker: String },
    /// Lines changed label outside naming (merged into another speaker): the rows follow.
    VoiceRelabel { old: String, new: String },
    /// «Activar» on «Reconocer voces está apagado».
    VoicesTurnOn,
}

/// What Quill can do on the meeting screen, given by the app every tick (`quill/meeting.rs`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct QuillMeet {
    /// A notebook open and unlocked, Quill on and with a provider.
    pub ready: bool,
    /// Quill has a provider (and is on).
    pub configured: bool,
    /// Who the transcript is sent to for the summary when its model is not on this computer.
    pub cloud: Option<String>,
    /// The same for the speakers' names.
    pub names_cloud: Option<String>,
    /// «Resumen de reuniones», «Nombres de hablantes», «Preguntas sobre una reunión» switched off in Ajustes › Quill.
    pub summary_off: bool,
    pub names_off: bool,
    pub ask_off: bool,
    /// The summary's job also looks for the names (both use the same model).
    pub names_in_summary: bool,
    /// This meeting's summary being written, or why it failed.
    pub job: Option<crate::quill::meeting::MeetJobView>,
    /// The speakers' names being looked for on their own.
    pub names_job: Option<crate::quill::meeting::MeetJobView>,
    /// «Ayuda» of the meeting being recorded, and the agenda in its page: (block, text, done).
    pub help: crate::quill::live_help::HelpView,
    pub agenda: Vec<(String, String, bool)>,
}

/// The questions offered under «Pregunta a Quill sobre esta reunión».
fn ask_chips() -> [&'static str; 3] {
    [folio_i18n::tr_static!("meet-page-ask-1"), folio_i18n::tr_static!("meet-page-ask-2"), folio_i18n::tr_static!("meet-page-ask-3")]
}

#[derive(Clone, Debug, PartialEq)]
enum Pop {
    None,
    Export,
    Speaker(String),
    Due(usize),
    Assignee(usize),
    BookmarkKind,
    /// The «⋯» menu of the header.
    More,
    /// «Transcribir otra vez»: where (`true`: Quill Cloud).
    Again(bool),
    /// A stored bookmark: its type menu, or its label being written.
    MarkKind(String),
    MarkLabel(String),
    /// Turn `i` being corrected (its words in `seg_field`), and its speaker menu.
    EditSeg(usize),
    SegSpeaker(usize),
    /// «Otro…» of a speaker in the «Voces» card: the rename menu, under the card's row (its label).
    VoiceRename(String),
    /// «⋯» of a recognised speaker in the card (the engine's label).
    VoiceMenu(String),
}

enum Row {
    Seg(usize),
    Mark(usize),
    /// The turn being transcribed right now (live only): the last row, wrapping like the finished ones.
    Partial,
}

pub struct MeetingPage {
    /// «Ayuda» instead of the transcript (only while recording).
    help_tab: bool,
    page_id: String,
    page_title: String,
    block: Option<Block>,
    meeting: Option<Meeting>,
    clock: Clock,
    live: Option<Live>,
    editor: Option<Entity<PageView>>,
    search: Entity<TextField>,
    rename: Entity<TextField>,
    query: String,
    hits: Vec<Hit>,
    hit_ix: usize,
    list: ListState,
    rows: Vec<Row>,
    selected: Option<usize>,
    pop: Pop,
    /// «Borrar el audio» of the «⋯» menu is asking.
    ask_audio: bool,
    /// The meeting's title is being edited in the header.
    editing_title: bool,
    /// Start editing the title once the meeting is shown (the hub's «Cambiar el nombre»).
    want_title_edit: bool,
    title_field: Entity<TextArea>,
    /// The label of a bookmark being written.
    mark_field: Entity<TextArea>,
    /// "Nota con hora" while recording.
    note_field: Entity<TextArea>,
    /// The words of the turn being corrected.
    seg_field: Entity<TextArea>,
    /// People invited to the calendar event of this meeting: names offered for its speakers.
    attendees: Vec<String>,
    notice: Option<(SharedString, Instant)>,
    scroll: gpui::ScrollHandle,
    /// The meeting's audio for playback.
    audio: AudioState,
    player: Option<Player>,
    /// Repaints while playing.
    tick: Option<gpui::Task<()>>,
    /// The last silence «Saltar silencios» jumped over (where to, and when): the bar says so briefly.
    skipped: Option<(i64, web_time::Instant)>,
    /// «Recortar audio» is open: the stretch to keep.
    trim: Option<(i64, i64)>,
    seek_bounds: Rc<Cell<gpui::Bounds<gpui::Pixels>>>,
    /// Width of the page as last laid out (0 before the first frame), and, when it is narrow, whether the
    /// transcript is the column shown (else the summary / notes).
    width: Rc<Cell<f32>>,
    narrow_transcript: bool,
    /// Focus of the transcript (Esc clears the selected line) and whether a row took the click that is
    /// being dispatched (so the list's background does not also clear it).
    focus: FocusHandle,
    row_hit: Rc<Cell<bool>>,
    /// The live list sticks to its end (`FollowMode::Tail`): set once per recording.
    tail_set: bool,
    /// Length of the partial text drawn last (its row is measured again when it changes).
    partial_len: usize,
    /// Playback keeps the playing line in view (off while the user has scrolled away, back on at play / seek).
    follow_play: bool,
    last_played: Option<usize>,
    /// Quill on this screen (the app keeps it current).
    quill: QuillMeet,
    /// «Pregunta a Quill sobre esta reunión».
    ask: Entity<TextField>,
    /// «Quill sugiere»: shown while the meeting has guesses; on «Aceptar» / «No» it leaves with these.
    hint_pres: Presence,
    hint_gone: Vec<meeting::SpeakerHint>,
    /// Bumped when a new summary arrives (its entrance replays).
    sum_epoch: usize,
    /// «Voces conocidas»: the speakers' voices of this meeting (the app gives them, `voices.rs`).
    voices: crate::voices::PageVoices,
    /// «Recordar las voces que nombre» / «Recordar esta voz» (one option, the card's box and the menu's).
    remember: bool,
    /// The card opened or folded by hand (`None`: folded once every voice has a name).
    voices_unfold: Option<bool>,
    /// Bumped when the card folds / unfolds or names arrive (their entrance replays).
    voice_epoch: usize,
    /// Names just recognised: «Reconociendo voces conocidas…» until then, then they come in one by one.
    voice_arrive: Option<Instant>,
    /// The speaker whose sample is playing, and the stretch (ms of the recording).
    voice_play: Option<(String, i64, i64)>,
    _subs: Vec<Subscription>,
}

/// Where the playback audio is.
#[derive(Clone, Debug, PartialEq)]
pub enum AudioState {
    None,
    Loading,
    Ready,
    /// The notebook came from Folio Cloud without the recording: it is on the device that made it.
    Elsewhere,
    Error(String),
}

/// Why a meeting's audio cannot be played.
pub enum NoAudio {
    Elsewhere,
    Error(String),
}

/// Where the recording of a meeting made on another device is.
pub(crate) fn elsewhere_note(cx: &gpui::App) -> String {
    if crate::meeting_prefs::get(cx).upload_audio { folio_i18n::tr!("meet-page-audio-coming") } else { folio_i18n::tr!("meet-page-audio-elsewhere") }
}

impl EventEmitter<MeetingEvent> for MeetingPage {}

impl MeetingPage {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| TextField::plain("meeting-search", folio_i18n::tr_static!("meet-page-ph-search"), cx).icon(IconName::Search).max_chars(120));
        let rename = cx.new(|cx| TextField::plain("meeting-rename", folio_i18n::tr_static!("meet-page-ph-rename"), cx).max_chars(30));
        let ask = cx.new(|cx| TextField::plain("meeting-ask", folio_i18n::tr_static!("meet-page-ph-ask"), cx).icon(IconName::Sparkles).max_chars(crate::quill::service::MAX_QUESTION));
        let s8 = cx.subscribe(&ask, |this, _, ev: &FieldEvent, cx| {
            if matches!(ev, FieldEvent::Submit) {
                this.submit_ask(cx);
            }
        });
        let title_field = cx.new(|cx| TextArea::new("meeting-title", folio_i18n::tr_static!("meet-page-ph-title"), cx).max_chars(200));
        let mark_field = cx.new(|cx| TextArea::new("meeting-mark-label", folio_i18n::tr_static!("meet-page-ph-mark"), cx).max_chars(80));
        let note_field = cx.new(|cx| TextArea::new("meeting-live-note", folio_i18n::tr_static!("meet-page-ph-note"), cx).icon(IconName::Pin).max_chars(crate::meeting::BOOKMARK_LABEL_MAX).max_lines(4));
        let seg_field = cx.new(|cx| TextArea::new("meeting-seg-text", folio_i18n::tr_static!("meet-page-ph-seg"), cx).max_chars(4000).steady());
        let s6 = cx.subscribe(&seg_field, |this, f, ev: &FieldEvent, cx| match ev {
            FieldEvent::Submit => {
                let v = f.read(cx).value().to_string();
                this.commit_seg_text(&v, cx);
            }
            FieldEvent::Escape => this.end_seg_edit(cx),
            _ => {}
        });
        // The field grows a line as the text wraps: the list must measure the row again.
        let s7 = cx.observe(&seg_field, |this, _, _| {
            if let Pop::EditSeg(i) | Pop::SegSpeaker(i) = this.pop {
                this.remeasure_seg(i);
            }
        });
        let s5 = cx.subscribe(&note_field, |_, f, ev: &FieldEvent, cx| match ev {
            FieldEvent::Submit => {
                let v = f.read(cx).value().trim().to_string();
                if !v.is_empty() {
                    cx.emit(MeetingEvent::Live(LiveCmd::Note(v)));
                    f.update(cx, |f, cx| f.clear(cx));
                }
            }
            FieldEvent::Escape => f.update(cx, |f, cx| f.clear(cx)),
            _ => {}
        });
        let s3 = cx.subscribe(&title_field, |this, f, ev: &FieldEvent, cx| match ev {
            FieldEvent::Submit => {
                let v = f.read(cx).value().to_string();
                this.commit_title(&v, cx);
            }
            FieldEvent::Escape => {
                this.editing_title = false;
                cx.notify();
            }
            _ => {}
        });
        let s4 = cx.subscribe(&mark_field, |this, f, ev: &FieldEvent, cx| match ev {
            FieldEvent::Submit => {
                let v = f.read(cx).value().to_string();
                this.commit_mark_label(&v, cx);
            }
            FieldEvent::Escape => {
                this.pop = Pop::None;
                cx.notify();
            }
            _ => {}
        });
        let s1 = cx.subscribe(&search, |this, f, ev: &FieldEvent, cx| match ev {
            FieldEvent::Changed => {
                this.query = f.read(cx).value().to_string();
                this.refresh_hits(cx);
            }
            FieldEvent::Submit => this.step_hit(1, cx),
            _ => {}
        });
        let s2 = cx.subscribe(&rename, |this, _, ev: &FieldEvent, cx| match ev {
            FieldEvent::Submit => this.apply_rename(cx),
            FieldEvent::Escape => {
                this.pop = Pop::None;
                cx.notify();
            }
            _ => {}
        });
        Self {
            help_tab: false,
            page_id: String::new(),
            page_title: String::new(),
            block: None,
            meeting: None,
            clock: Clock::now(),
            live: None,
            editor: None,
            search,
            rename,
            query: String::new(),
            hits: Vec::new(),
            hit_ix: 0,
            list: ListState::new(0, ListAlignment::Top, px(600.)),
            rows: Vec::new(),
            selected: None,
            pop: Pop::None,
            ask_audio: false,
            editing_title: false,
            want_title_edit: false,
            title_field,
            mark_field,
            note_field,
            seg_field,
            skipped: None,
            trim: None,
            attendees: Vec::new(),
            notice: None,
            scroll: gpui::ScrollHandle::new(),
            audio: AudioState::None,
            player: None,
            tick: None,
            seek_bounds: Rc::new(Cell::new(gpui::Bounds::default())),
            width: Rc::new(Cell::new(0.)),
            narrow_transcript: false,
            focus: cx.focus_handle(),
            row_hit: Rc::new(Cell::new(false)),
            tail_set: false,
            partial_len: 0,
            follow_play: true,
            last_played: None,
            quill: QuillMeet::default(),
            ask,
            hint_pres: Presence::new(false),
            hint_gone: Vec::new(),
            sum_epoch: 0,
            voices: crate::voices::PageVoices::default(),
            remember: true,
            voices_unfold: None,
            voice_epoch: 0,
            voice_arrive: None,
            voice_play: None,
            _subs: vec![s1, s2, s3, s4, s5, s6, s7, s8],
        }
    }

    /// The meeting keeps its audio, and it is not on another device.
    fn audio_here(&self) -> bool {
        self.audio != AudioState::Elsewhere && self.meeting.as_ref().is_some_and(|m| m.audio.is_some())
    }

    /// The meeting shown (its page and the recording's `url`), if its recording is not on this device.
    pub fn audio_awaited(&self) -> Option<(String, String)> {
        if self.audio != AudioState::Elsewhere {
            return None;
        }
        Some((self.page_id.clone(), self.meeting.as_ref()?.audio.clone()?))
    }

    pub fn page_id(&self) -> &str {
        &self.page_id
    }

    pub fn block(&self) -> Option<&Block> {
        self.block.as_ref()
    }

    /// The player has (or is getting) this page's audio.
    pub fn has_audio(&self) -> bool {
        matches!(self.audio, AudioState::Ready | AudioState::Loading)
    }

    pub fn has_live(&self) -> bool {
        self.live.is_some()
    }

    pub fn quill(&self) -> &QuillMeet {
        &self.quill
    }

    pub fn set_quill(&mut self, q: QuillMeet, cx: &mut Context<Self>) {
        if self.quill != q {
            self.quill = q;
            cx.notify();
        }
    }

    /// The meeting being recorded or processed here (Quill waits for it to finish).
    fn quill_busy_here(&self) -> bool {
        self.live.as_ref().is_some_and(|l| l.is_active() || l.is_processing())
    }

    fn submit_ask(&mut self, cx: &mut Context<Self>) {
        let q = self.ask.read(cx).value().trim().to_string();
        if q.is_empty() || self.quill_busy_here() || self.quill.ask_off {
            return;
        }
        cx.emit(MeetingEvent::Ask(q));
        self.ask.update(cx, |f, cx| f.clear(cx));
    }

    /// The meeting shown changed: the guesses' card follows it, a new summary replays its entrance.
    fn meeting_changed(&mut self, old: Option<&Meeting>) {
        let has = self.meeting.as_ref().is_some_and(|m| !m.live_hints().is_empty());
        if has {
            self.hint_pres = Presence::new(true);
            self.hint_gone.clear();
        } else if self.hint_pres.is_open() {
            // (one that is leaving finishes its exit)
            self.hint_pres = Presence::new(false);
        }
        let new_by = self.meeting.as_ref().and_then(|m| m.summary_by.as_ref().map(|b| b.at_ms));
        if new_by.is_some() && new_by != old.and_then(|m| m.summary_by.as_ref().map(|b| b.at_ms)) {
            self.sum_epoch += 1;
        }
    }

    /// Turn down one guess (the others stay).
    fn dismiss_hint(&mut self, label: &str, cx: &mut Context<Self>) {
        let Some(mut b) = self.block.clone() else { return };
        if meeting::remove_speaker_hint(&mut b, label) {
            let none_left = Meeting::from_block(&b).is_none_or(|m| m.live_hints().is_empty());
            if none_left {
                self.hint_gone = self.meeting.as_ref().map(|m| m.live_hints()).unwrap_or_default();
                let hold = tokens(cx).motion_base;
                self.hint_pres.set(false, hold, cx);
            }
            self.set_block_and_save(b, cx);
        }
    }

    /// «Aceptar» (`true`, every guess applied in one save) or «No» on Quill's guesses for the speakers.
    fn answer_hints(&mut self, accept: bool, cx: &mut Context<Self>) {
        let (Some(mut b), Some(m)) = (self.block.clone(), self.meeting.clone()) else { return };
        let hints = m.live_hints();
        let changed = if accept { meeting::accept_speaker_hints(&mut b, &hints) } else { meeting::clear_speaker_hints(&mut b) };
        self.hint_gone = hints;
        let hold = tokens(cx).motion_base;
        self.hint_pres.set(false, hold, cx);
        if changed {
            self.set_block_and_save(b, cx);
        }
        if accept {
            // Quill's names remember the voices too (same box as naming by hand)
            for h in &self.hint_gone.clone() {
                self.voice_renamed(&h.label, h.name.trim(), cx);
            }
        }
        if accept {
            self.notice = Some((SharedString::from(folio_i18n::tr_static!("meet-page-names-changed")), Instant::now() + Duration::from_secs(3)));
        }
        cx.notify();
    }

    /// Show this meeting (the stored block) of `page_id`.
    pub fn set_meeting(&mut self, page_id: &str, page_title: &str, block: Block, clock: Clock, cx: &mut Context<Self>) {
        if self.page_id != page_id {
            self.player = None;
            self.audio = AudioState::None;
            self.tick = None;
            self.query.clear();
            self.search.update(cx, |f, cx| f.clear(cx));
            self.selected = None;
            self.pop = Pop::None;
            self.editing_title = false;
            self.voice_play = None;
        }
        let same = self.page_id == page_id;
        self.page_id = page_id.to_string();
        self.page_title = page_title.to_string();
        let old = if same { self.meeting.take() } else { None };
        self.meeting = Meeting::from_block(&block);
        self.meeting_changed(old.as_ref());
        self.block = Some(block);
        self.clock = clock;
        self.rebuild_rows();
        self.refresh_hits(cx);
    }

    /// The block after tasks were made from its actions (shown at once; the write goes separately).
    pub fn set_block_after_tasks(&mut self, b: Block, cx: &mut Context<Self>) {
        self.meeting = Meeting::from_block(&b);
        self.block = Some(b);
        cx.notify();
    }

    /// Edit the title as soon as the meeting being opened is shown.
    pub fn edit_title_when_loaded(&mut self, cx: &mut Context<Self>) {
        self.want_title_edit = true;
        cx.notify();
    }

    /// The block changed outside (renamed): show it, with the page's current name.
    pub fn replace_block(&mut self, b: Block, page_title: &str, cx: &mut Context<Self>) {
        self.page_title = page_title.to_string();
        let old = self.meeting.take();
        self.meeting = Meeting::from_block(&b);
        self.meeting_changed(old.as_ref());
        self.block = Some(b);
        self.editing_title = false;
        self.rebuild_rows();
        cx.notify();
    }

    /// The audio was deleted: the player goes, the transcript stays.
    pub fn drop_audio(&mut self, b: Block, page_title: &str, cx: &mut Context<Self>) {
        self.player = None;
        self.tick = None;
        self.audio = AudioState::None;
        self.replace_block(b, page_title, cx);
    }

    /// Forget the shown meeting (another one is loading).
    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.page_id.clear();
        self.player = None;
        self.audio = AudioState::None;
        self.tick = None;
        self.block = None;
        self.meeting = None;
        self.live = None;
        self.attendees.clear();
        self.trim = None;
        self.rebuild_rows();
        cx.notify();
    }

    pub fn set_editor(&mut self, e: Entity<PageView>) {
        self.editor = Some(e);
    }

    // ------------------------------------------------------------------ playback

    /// The audio of `page_id` is being read.
    pub fn set_audio_loading(&mut self, page_id: &str, cx: &mut Context<Self>) {
        if self.page_id == page_id {
            self.player = None;
            self.audio = AudioState::Loading;
            cx.notify();
        }
    }

    /// The audio of `page_id`: the player (it streams from a file), or why it cannot be played.
    pub fn set_audio(&mut self, page_id: &str, r: Result<Player, NoAudio>, cx: &mut Context<Self>) {
        if self.page_id != page_id {
            return;
        }
        match r {
            Ok(p) => {
                p.set_volume(self.gain(cx));
                self.player = Some(p);
                self.audio = AudioState::Ready;
            }
            Err(e) => {
                self.player = None;
                self.audio = match e {
                    NoAudio::Elsewhere => AudioState::Elsewhere,
                    NoAudio::Error(e) => AudioState::Error(e),
                };
            }
        }
        cx.notify();
    }

    fn toggle_play(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.player.as_mut() else { return };
        if p.is_playing() {
            p.pause();
        } else {
            p.play();
            self.follow_play = true;
            self.tick = Some(cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_millis(100)).await;
                    let go = this
                        .update(cx, |this, cx| {
                            if crate::meeting_prefs::get(cx).skip_silence
                                && let Some(p) = this.player.as_ref()
                                && let Some(to) = meeting::skip_silence(&meeting::speech_spans(this.segments()), p.position_ms())
                            {
                                p.seek_ms(to);
                                this.skipped = Some((to, web_time::Instant::now()));
                            }
                            this.voice_sample_tick();
                            this.follow_playhead();
                            cx.notify();
                            if let Some(e) = this.player.as_ref().and_then(|p| p.error()) {
                                this.audio = AudioState::Error(e);
                                return false;
                            }
                            this.player.as_ref().is_some_and(|p| p.is_playing())
                        })
                        .unwrap_or(false);
                    if !go {
                        break;
                    }
                }
            }));
        }
        cx.notify();
    }

    fn seek(&mut self, ms: i64, cx: &mut Context<Self>) {
        if let Some(p) = self.player.as_ref() {
            p.seek_ms(ms);
            self.follow_playhead();
            cx.notify();
        }
    }

    /// Keep the line being played in view, unless the user scrolled away.
    fn follow_playhead(&mut self) {
        let now = self.playing_segment();
        if now != self.last_played {
            self.last_played = now;
            if self.follow_play {
                self.reveal_playing();
            }
        }
    }

    /// Bring the line being played into view, with the next two under it so it is not glued to the edge.
    fn reveal_playing(&mut self) {
        if let Some(i) = self.last_played.or_else(|| self.playing_segment())
            && let Some(r) = self.rows.iter().position(|r| matches!(r, Row::Seg(s) if *s == i))
        {
            self.list.scroll_to_reveal_item((r + 2).min(self.rows.len().saturating_sub(1)));
            self.list.scroll_to_reveal_item(r);
        }
    }

    /// The gain the saved volume asks for.
    fn gain(&self, cx: &gpui::App) -> f32 {
        let p = crate::meeting_prefs::get(cx);
        if p.muted { 0. } else { p.volume as f32 / 100. }
    }

    fn set_volume(&mut self, v: u8, cx: &mut Context<Self>) {
        crate::meeting_prefs::update(cx, |p| {
            p.volume = v.min(100);
            p.muted = false;
        });
        self.apply_volume(cx);
    }

    fn toggle_mute(&mut self, cx: &mut Context<Self>) {
        crate::meeting_prefs::update(cx, |p| {
            if p.muted || p.volume == 0 {
                p.muted = false;
                if p.volume == 0 {
                    p.volume = 50;
                }
            } else {
                p.muted = true;
            }
        });
        self.apply_volume(cx);
    }

    fn apply_volume(&mut self, cx: &mut Context<Self>) {
        let g = self.gain(cx);
        if let Some(p) = self.player.as_ref() {
            p.set_volume(g);
        }
        cx.notify();
    }

    fn skip(&mut self, delta_ms: i64, cx: &mut Context<Self>) {
        if let Some(p) = self.player.as_ref() {
            let to = p.position_ms() + delta_ms;
            p.seek_ms(to);
            self.follow_play = true;
            self.follow_playhead();
            cx.notify();
        }
    }

    fn start_trim(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.player.as_ref() else { return };
        self.trim = Some((0, p.duration_ms()));
        cx.notify();
    }

    /// Set the start (`end == false`) or the end of the stretch to keep at the playback position.
    fn trim_here(&mut self, end: bool, cx: &mut Context<Self>) {
        let (Some((a, b)), Some(p)) = (self.trim, self.player.as_ref()) else { return };
        let pos = p.position_ms().clamp(0, p.duration_ms());
        self.trim = Some(if end { (a.min(pos), pos) } else { (pos, b.max(pos)) });
        cx.notify();
    }

    fn apply_trim(&mut self, cx: &mut Context<Self>) {
        let Some((a, b)) = self.trim.take() else { return };
        if let Some(p) = self.player.as_mut() {
            p.pause();
        }
        cx.emit(MeetingEvent::TrimAudio { from_ms: a, to_ms: b });
        cx.notify();
    }

    fn cycle_speed(&mut self, cx: &mut Context<Self>) {
        if let Some(p) = self.player.as_ref() {
            let next = match (p.speed() * 100.).round() as i32 {
                100 => 1.25,
                125 => 1.5,
                150 => 2.0,
                _ => 1.0,
            };
            p.set_speed(next);
            cx.notify();
        }
    }

    /// The turn being played (the last one that started at or before the playback position).
    fn playing_segment(&self) -> Option<usize> {
        let p = self.player.as_ref()?;
        let pos = p.position_ms();
        if pos == 0 && !p.is_playing() {
            return None;
        }
        self.segments().iter().rposition(|s| s.start_ms.is_some_and(|t| t <= pos))
    }

    pub fn set_live(&mut self, live: Option<Live>, cx: &mut Context<Self>) {
        // The rows index into `segments()` and `bookmarks()`, and both change source with the live phase
        // (not only when a turn arrives): rebuild whenever what they return changes size.
        let was = (self.segments().len(), self.bookmarks().len(), self.has_partial());
        self.live = live;
        let active = self.live.as_ref().is_some_and(|l| l.is_active());
        if active != self.tail_set {
            // A recording keeps its list at the end while it grows; scrolling up pauses that until the
            // user comes back to the bottom (or presses "Ir al final").
            self.tail_set = active;
            self.list.set_follow_mode(if active { FollowMode::Tail } else { FollowMode::Normal });
        }
        if was != (self.segments().len(), self.bookmarks().len(), self.has_partial()) {
            self.rebuild_rows_keeping_scroll();
        } else if self.has_partial() {
            let n = self.partial_text().map(|t| t.1.chars().count()).unwrap_or(0);
            if n != self.partial_len {
                self.partial_len = n;
                let last = self.rows.len().saturating_sub(1);
                self.list.remeasure_items(last..last + 1);
            }
        }
        cx.notify();
    }

    /// Jump to a turn (from a search hit of the hub).
    pub fn focus_segment(&mut self, i: usize, cx: &mut Context<Self>) {
        self.selected = Some(i);
        if let Some(r) = self.rows.iter().position(|r| matches!(r, Row::Seg(s) if *s == i)) {
            self.list.scroll_to_reveal_item(r);
        }
        cx.notify();
    }

    /// Put the hub's search text into the transcript search.
    pub fn set_query(&mut self, q: &str, cx: &mut Context<Self>) {
        self.search.update(cx, |f, cx| f.set_value(q, cx));
        self.query = q.to_string();
        self.refresh_hits(cx);
    }

    fn segments(&self) -> &[Segment] {
        match (&self.live, &self.meeting) {
            (Some(l), _) if l.is_active() || self.meeting.as_ref().is_none_or(|m| m.segments.is_empty()) => &l.segments,
            (_, Some(m)) => &m.segments,
            _ => &[],
        }
    }

    fn bookmarks(&self) -> Vec<Bookmark> {
        match (&self.live, &self.meeting) {
            // same rule as `segments`: the live ones stay while processing, until the block has its own
            (Some(l), _) if l.is_active() || self.meeting.as_ref().is_none_or(|m| m.segments.is_empty()) => l.bookmarks.clone(),
            (_, Some(m)) => m.bookmarks.clone(),
            _ => Vec::new(),
        }
    }

    /// The live turn being transcribed, when there is one worth a row.
    fn partial_text(&self) -> Option<&(String, String)> {
        self.live.as_ref().filter(|l| l.is_active()).and_then(|l| l.partial.as_ref()).filter(|(_, t)| !t.trim().is_empty())
    }

    fn has_partial(&self) -> bool {
        self.partial_text().is_some()
    }

    /// New rows for a growing live transcript: the list keeps its scroll (or its tail), unlike `reset`.
    fn rebuild_rows_keeping_scroll(&mut self) {
        let old = self.rows.len();
        self.rebuild_rows_inner();
        let new = self.rows.len();
        if new > old {
            self.list.splice(old..old, new - old);
        } else if new < old {
            self.list.splice(new..old, 0);
        }
        if new > 0 {
            self.list.remeasure_items(0..new);
        }
    }

    fn rebuild_rows(&mut self) {
        self.rebuild_rows_inner();
        self.list.reset(self.rows.len());
    }

    fn rebuild_rows_inner(&mut self) {
        let segs = self.segments().to_vec();
        let marks = self.bookmarks();
        let mut rows = Vec::new();
        let mut mi = 0;
        for (i, s) in segs.iter().enumerate() {
            // Bookmarks sit before the first turn that starts after them (only when turns have minutes).
            while let (Some(b), Some(t)) = (marks.get(mi), s.start_ms) {
                if b.at_ms <= t {
                    rows.push(Row::Mark(mi));
                    mi += 1;
                } else {
                    break;
                }
            }
            rows.push(Row::Seg(i));
        }
        if segs.iter().any(|s| s.start_ms.is_some()) {
            rows.extend((mi..marks.len()).map(Row::Mark));
        }
        if self.has_partial() {
            rows.push(Row::Partial);
            self.partial_len = self.partial_text().map(|t| t.1.chars().count()).unwrap_or(0);
        }
        self.rows = rows;
    }

    fn refresh_hits(&mut self, cx: &mut Context<Self>) {
        self.hits = search_transcript(self.segments(), &self.query);
        self.hit_ix = 0;
        if let Some(h) = self.hits.first() {
            let seg = h.segment;
            self.focus_segment(seg, cx);
        }
        cx.notify();
    }

    fn step_hit(&mut self, d: i32, cx: &mut Context<Self>) {
        if self.hits.is_empty() {
            return;
        }
        self.hit_ix = (self.hit_ix as i32 + d).rem_euclid(self.hits.len() as i32) as usize;
        let seg = self.hits[self.hit_ix].segment;
        self.focus_segment(seg, cx);
    }

    fn notify_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.notice = Some((text.to_string().into(), Instant::now() + Duration::from_secs(3)));
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(3100)).await;
            this.update(cx, |_, cx| cx.notify()).ok();
        })
        .detach();
    }

    fn start_title_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let title = self.title();
        self.editing_title = true;
        self.pop = Pop::None;
        self.title_field.update(cx, |f, cx| {
            f.set_value(&title, cx);
            f.select_all(cx);
            f.focus(window, cx);
        });
        cx.notify();
    }

    fn commit_title(&mut self, v: &str, cx: &mut Context<Self>) {
        let v = v.trim();
        if v.is_empty() {
            self.title_field.update(cx, |f, cx| f.fail(cx));
            return;
        }
        self.editing_title = false;
        if v != self.title() {
            cx.emit(MeetingEvent::Rename(v.to_string()));
        }
        cx.notify();
    }

    /// Where a bookmark added now goes: the playback position, else the selected turn.
    fn mark_here_ms(&self) -> Option<i64> {
        if let Some(p) = &self.player {
            return Some(p.position_ms());
        }
        self.selected.and_then(|i| self.segments().get(i).and_then(|s| s.start_ms))
    }

    fn add_mark_here(&mut self, cx: &mut Context<Self>) {
        let (Some(at), Some(mut b)) = (self.mark_here_ms(), self.block.clone()) else { return };
        let id = meeting::new_bookmark_id(&b, at);
        meeting::add_bookmark(&mut b, &Bookmark { id, at_ms: at, kind: BookmarkType::Important, label: String::new(), created_at_ms: Some(self.clock.now_ms) });
        self.set_block_and_save(b, cx);
        self.notify_text(&folio_i18n::tr!("meet-page-marker-added", time = fmt_clock(at)), cx);
    }

    fn retype_mark(&mut self, id: &str, kind: BookmarkType, cx: &mut Context<Self>) {
        self.pop = Pop::None;
        let Some(mut b) = self.block.clone() else { return };
        if meeting::update_bookmark(&mut b, id, Some(kind), None) {
            self.set_block_and_save(b, cx);
        }
        cx.notify();
    }

    fn start_mark_label(&mut self, id: &str, label: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.pop = Pop::MarkLabel(id.to_string());
        self.mark_field.update(cx, |f, cx| {
            f.set_value(label, cx);
            f.select_all(cx);
            f.focus(window, cx);
        });
        cx.notify();
    }

    fn commit_mark_label(&mut self, v: &str, cx: &mut Context<Self>) {
        let Pop::MarkLabel(id) = self.pop.clone() else { return };
        self.pop = Pop::None;
        let Some(mut b) = self.block.clone() else { return };
        if meeting::update_bookmark(&mut b, &id, None, Some(v)) {
            self.set_block_and_save(b, cx);
        }
        cx.notify();
    }

    fn remove_mark(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(mut b) = self.block.clone() else { return };
        if meeting::remove_bookmark(&mut b, id) {
            self.pop = Pop::None;
            self.set_block_and_save(b, cx);
            self.notify_text(folio_i18n::tr_static!("meet-page-mark-removed"), cx);
        }
    }

    /// The people of the meeting's calendar event (names to offer for the speakers).
    pub fn set_attendees(&mut self, names: Vec<String>, cx: &mut Context<Self>) {
        if self.attendees != names {
            self.attendees = names;
            cx.notify();
        }
    }

    fn remeasure_seg(&self, i: usize) {
        if let Some(r) = self.rows.iter().position(|r| matches!(r, Row::Seg(s) if *s == i)) {
            self.list.remeasure_items(r..r + 1);
        }
    }

    fn start_seg_edit(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = self.segments().get(i).map(|s| s.text.clone()) else { return };
        if let Pop::EditSeg(j) | Pop::SegSpeaker(j) = self.pop {
            self.remeasure_seg(j);
        }
        self.pop = Pop::EditSeg(i);
        self.seg_field.update(cx, |f, cx| {
            f.set_value(&text, cx);
            f.focus(window, cx);
        });
        self.remeasure_seg(i);
        cx.notify();
    }

    fn end_seg_edit(&mut self, cx: &mut Context<Self>) {
        if let Pop::EditSeg(i) | Pop::SegSpeaker(i) = self.pop {
            self.pop = Pop::None;
            self.remeasure_seg(i);
            cx.notify();
        }
    }

    fn commit_seg_text(&mut self, v: &str, cx: &mut Context<Self>) {
        let (Pop::EditSeg(i) | Pop::SegSpeaker(i)) = self.pop else { return };
        if v.trim().is_empty() {
            self.seg_field.update(cx, |f, cx| f.fail(cx));
            return;
        }
        let Some(mut b) = self.block.clone() else { return };
        self.end_seg_edit(cx);
        if meeting::edit_segment(&mut b, i, Some(v), None) {
            self.set_block_and_save(b, cx);
            self.notify_text(folio_i18n::tr_static!("meet-page-line-fixed"), cx);
        }
    }

    fn set_seg_speaker(&mut self, i: usize, who: &str, cx: &mut Context<Self>) {
        let Some(mut b) = self.block.clone() else { return };
        self.pop = Pop::EditSeg(i);
        if meeting::edit_segment(&mut b, i, None, Some(who)) {
            self.set_block_and_save(b, cx);
        }
        cx.notify();
    }

    fn remove_seg(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(mut b) = self.block.clone() else { return };
        self.end_seg_edit(cx);
        if meeting::edit_segment(&mut b, i, Some(""), None) {
            self.selected = None;
            self.set_block_and_save(b, cx);
            self.notify_text(folio_i18n::tr_static!("meet-page-line-deleted"), cx);
        }
    }

    /// Names to offer for a speaker: the meeting's own, then the event's people not yet used.
    fn speaker_choices(&self) -> (Vec<String>, Vec<String>) {
        let own: Vec<String> = speaker_shares(self.segments()).into_iter().map(|e| e.0).filter(|s| !s.is_empty()).collect();
        let people = self.attendees.iter().filter(|a| !own.contains(a)).cloned().collect();
        (own, people)
    }

    /// A speaker label not used yet ("Hablante N").
    fn new_speaker_name(&self) -> String {
        let (own, _) = self.speaker_choices();
        (1..).map(folio_meeting::proto::speaker_label).find(|n| !own.contains(n)).unwrap_or_default()
    }

    fn apply_rename(&mut self, cx: &mut Context<Self>) {
        let (Pop::Speaker(old) | Pop::VoiceRename(old)) = self.pop.clone() else { return };
        let new = self.rename.read(cx).value().trim().to_string();
        self.rename_to(&old, &new, cx);
    }

    fn rename_to(&mut self, old: &str, new: &str, cx: &mut Context<Self>) {
        let Some(mut b) = self.block.clone() else { return };
        if meeting::rename_speaker(&mut b, old, new) {
            self.pop = Pop::None;
            self.set_block_and_save(b, cx);
            self.voice_renamed(old, new.trim(), cx);
        } else {
            self.rename.update(cx, |f, cx| f.fail(cx));
        }
    }

    fn set_block_and_save(&mut self, b: Block, cx: &mut Context<Self>) {
        self.meeting = Meeting::from_block(&b);
        self.block = Some(b.clone());
        self.rebuild_rows();
        self.refresh_hits(cx);
        cx.emit(MeetingEvent::Save(b));
    }

    fn set_action_meta(&mut self, i: usize, assignee: Option<String>, due: Option<String>, cx: &mut Context<Self>) {
        let Some(mut b) = self.block.clone() else { return };
        let (a, d) = {
            let m = self.meeting.as_ref();
            let it = m.and_then(|m| m.summary.actions.get(i));
            (it.and_then(|x| x.assignee.clone()), it.and_then(|x| x.due.clone()))
        };
        let assignee = assignee.or(a);
        let due = due.or(d);
        if meeting::set_action_meta(&mut b, i, assignee.as_deref(), due.as_deref()) {
            self.pop = Pop::None;
            self.set_block_and_save(b, cx);
        }
    }

    fn clear_action_meta(&mut self, i: usize, what: &str, cx: &mut Context<Self>) {
        let Some(mut b) = self.block.clone() else { return };
        let it = self.meeting.as_ref().and_then(|m| m.summary.actions.get(i)).cloned();
        let Some(it) = it else { return };
        let (a, d) = if what == "due" { (it.assignee, None) } else { (None, it.due) };
        if meeting::set_action_meta(&mut b, i, a.as_deref(), d.as_deref()) {
            self.pop = Pop::None;
            self.set_block_and_save(b, cx);
        }
    }

    /// A recording was started for this meeting and never finished: the block has its start but no length, no
    /// turns, no audio and nothing from Quill, and nothing is recording it now.
    fn interrupted(&self) -> bool {
        self.live.is_none() && self.elsewhere().is_none() && self.meeting.as_ref().is_some_and(|m| m.unfinished())
    }

    /// Another device is recording it (`true`: a phone).
    fn elsewhere(&self) -> Option<bool> {
        self.live.is_none().then(|| self.meeting.as_ref()?.elsewhere(&crate::meetings_glue::this_device(), crate::keys::now_ms()).map(|r| r.phone))?
    }

    fn title(&self) -> String {
        self.meeting
            .as_ref()
            .and_then(|m| m.title.clone())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| if self.page_title.trim().is_empty() { folio_i18n::tr_static!("meet-page-untitled").into() } else { self.page_title.clone() })
    }

    // ------------------------------------------------------------------ pieces

    /// The rename menu of speaker `s` (the header's chips and the «Voces» card's «Otro…»): a name, «Recordar esta
    /// voz» when the speaker has a voice to remember, «Fusionar con» and the event's people.
    fn speaker_pop(&self, t: &folio_ui::Tokens, s: &str, k: usize, speakers: &[String], id: &'static str, cx: &mut Context<Self>) -> AnyElement {
        let s = s.to_string();
        let mut p = self.popover(t, id, 260.).p(t.space_2).gap(t.space_2);
        p = p.child(div().text_size(t.text_xs).text_color(t.text_muted).child(SharedString::from(folio_i18n::tr!("meet-page-rename-title", name = s.as_str()))));
        p = p.child(self.rename.clone());
        if self.can_remember(&s, cx) {
            let me = cx.entity();
            p = p.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(t.space_0_5)
                    .child(Checkbox::new("rename-remember", self.remember).label(crate::voices::text::remember_pop()).on_change(move |v, _, app| {
                        me.update(app, |this, cx| {
                            this.remember = v;
                            cx.notify();
                        })
                    }))
                    .child(div().pl(px(26.)).text_size(t.text_xs).text_color(t.text_faint).child(crate::voices::text::remember_pop_sub())),
            );
        }
        p = p.child(div().flex().justify_end().child(Button::new("rename-go", folio_i18n::tr_static!("meet-page-rename")).primary().sm().on_click(cx.listener(|this, _, _, cx| this.apply_rename(cx)))));
        let others: Vec<String> = speakers.iter().filter(|o| **o != s).cloned().collect();
        if !others.is_empty() {
            p = p.child(div().h(px(1.)).bg(t.border_subtle)).child(div().text_size(t.text_xs).text_color(t.text_muted).child(folio_i18n::tr_static!("meet-page-merge-with")));
            for (j, o) in others.into_iter().enumerate() {
                let (from, to) = (s.clone(), o.clone());
                p = p.child(self.menu_item(t, SharedString::from(format!("merge-{k}-{j}")), &o, Some(IconName::Users), move |this, cx| this.rename_to(&from, &to, cx), cx));
            }
        }
        let (_, people) = self.speaker_choices();
        if !people.is_empty() {
            p = p.child(div().h(px(1.)).bg(t.border_subtle)).child(div().text_size(t.text_xs).text_color(t.text_muted).child(folio_i18n::tr_static!("meet-page-attendees")));
            for (j, o) in people.into_iter().enumerate() {
                let (from, to) = (s.clone(), o.clone());
                p = p.child(self.menu_item(t, SharedString::from(format!("ppl-{k}-{j}")), &o, Some(IconName::User), move |this, cx| this.rename_to(&from, &to, cx), cx));
            }
        }
        // (the entrance moves the menu with `relative`: the place is held by an absolute box around it)
        gpui::deferred(div().absolute().top(px(30.)).left_0().child(pop_in(p, replay_id(id, self.voice_epoch), t))).with_priority(2).into_any_element()
    }

    fn popover(&self, t: &folio_ui::Tokens, id: &'static str, w: f32) -> gpui::Stateful<gpui::Div> {
        div()
            .id(id)
            .absolute()
            .top(px(30.))
            .left_0()
            .occlude()
            .w(px(w))
            .flex()
            .flex_col()
            .p(t.space_1)
            .rounded(t.radius_md)
            .border_1()
            .border_color(t.border)
            .bg(t.surface_raised)
            .shadow_lg()
            // A real press must not close it before the release (see page_ext.rs).
            .capture_any_mouse_down(|_, window, _| window.prevent_default())
    }

    fn menu_item(&self, t: &folio_ui::Tokens, id: SharedString, label: &str, icon: Option<IconName>, on: impl Fn(&mut Self, &mut Context<Self>) + 'static, cx: &mut Context<Self>) -> AnyElement {
        let hover = t.surface_hover;
        folio_ui::tap(id)
            .flex()
            .items_center()
            .gap(t.space_2)
            .px(t.space_2)
            .py(t.space_1_5)
            .rounded(t.radius_sm)
            .text_size(t.text_sm)
            .text_color(t.text)
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .children(icon.map(|i| Icon::new(i).size(t.icon_sm).color(t.text_muted)))
            .child(SharedString::from(label.to_string()))
            .on_click(cx.listener(move |this, _, _, cx| on(this, cx)))
            .into_any_element()
    }

    /// [`Self::menu_item`] whose action needs the window (to focus a field).
    fn menu_item_w(&self, t: &folio_ui::Tokens, id: SharedString, label: &str, icon: Option<IconName>, on: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static, cx: &mut Context<Self>) -> AnyElement {
        let hover = t.surface_hover;
        folio_ui::tap(id)
            .flex()
            .items_center()
            .gap(t.space_2)
            .px(t.space_2)
            .py(t.space_1_5)
            .rounded(t.radius_sm)
            .text_size(t.text_sm)
            .text_color(t.text)
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .children(icon.map(|i| Icon::new(i).size(t.icon_sm).color(t.text_muted)))
            .child(SharedString::from(label.to_string()))
            .on_click(cx.listener(move |this, _, window, cx| on(this, window, cx)))
            .into_any_element()
    }

    fn section_title(&self, t: &folio_ui::Tokens, title: &str, count: Option<usize>, right: Option<AnyElement>) -> AnyElement {
        div()
            .flex()
            .items_center()
            .justify_between()
            .pt(t.space_6)
            .pb(t.space_2)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .child(div().font_family(t.serif.clone()).text_size(t.text_h2).text_color(t.text_strong).child(SharedString::from(title.to_string())))
                    .children(count.map(|n| Counter::new(n.to_string()).animated("meet-count"))),
            )
            .children(right)
            .into_any_element()
    }

    fn card(&self, t: &folio_ui::Tokens) -> gpui::Div {
        div().w_full().flex().flex_col().gap(t.space_2).p(t.space_4).rounded(t.radius_lg).border_1().border_color(t.border).bg(t.surface)
    }

    fn unavailable(&self, t: &folio_ui::Tokens, what: &'static str) -> AnyElement {
        div()
            .flex()
            .items_center()
            .gap(t.space_2)
            .text_size(t.text_sm)
            .text_color(t.text_faint)
            .child(div().flex_none().child(Icon::new(IconName::Sparkles).size(t.icon_sm).color(t.text_faint)))
            .child(div().flex_1().min_w_0().child(what))
            .into_any_element()
    }

    fn summary_sections(&self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(m) = self.meeting.clone() else { return Vec::new() };
        let mut out: Vec<AnyElement> = Vec::new();
        let seg_for = |ms: Option<i64>| ms;
        // Summary (written by Quill: `quill/meeting.rs`)
        let sm = &m.summary;
        let q = self.quill.clone();
        let has_text = m.segments.iter().any(|s| !s.text.trim().is_empty());
        let running = match &q.job {
            Some(crate::quill::meeting::MeetJobView::Running { done, total }) => Some((*done, *total)),
            _ => None,
        };
        let failed = match &q.job {
            Some(crate::quill::meeting::MeetJobView::Failed(e)) => Some(e.clone()),
            _ => None,
        };
        let busy_here = self.quill_busy_here();
        let regen_why: Option<&str> = if !q.configured {
            Some(folio_i18n::tr_static!("meet-page-why-setup"))
        } else if q.summary_off {
            Some(crate::quill::meeting::task_off())
        } else if !has_text {
            Some(folio_i18n::tr_static!("meet-page-why-no-transcript"))
        } else if busy_here {
            Some(folio_i18n::tr_static!("meet-page-why-processing"))
        } else if running.is_some() {
            Some(folio_i18n::tr_static!("meet-page-why-writing"))
        } else if !q.ready {
            Some(folio_i18n::tr_static!("meet-page-why-unavailable"))
        } else {
            None
        };
        let empty = sm.narrative.is_empty() && sm.key_points.is_empty();
        let regenerate = Button::new("sum-regen", folio_i18n::tr_static!("meet-page-regen"))
            .ghost()
            .sm()
            .icon(IconName::RefreshCw)
            .disabled(regen_why.is_some())
            .tooltip(match (regen_why, &q.cloud) {
                (Some(w), _) => w.to_string(),
                (None, Some(c)) => folio_i18n::tr!("meet-page-regen-cloud", to = c.as_str()),
                (None, None) => folio_i18n::tr_static!("meet-page-regen-local").to_string(),
            })
            .on_click(cx.listener(|_, _, _, cx| cx.emit(MeetingEvent::Summarize)));
        let badge = m.summary_by.as_ref().filter(|_| !empty).map(|_| {
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap(t.space_1)
                .px(t.space_2)
                .py(px(2.))
                .rounded(t.radius_full)
                .bg(t.accent_soft)
                .text_size(t.text_xs)
                .text_color(t.accent_text)
                .child(Icon::new(IconName::Sparkles).size(t.icon_xs).color(t.accent))
                .child(folio_i18n::tr_static!("meet-page-written-by"))
        });
        out.push(
            div()
                .flex()
                .items_center()
                .gap(t.space_2)
                .pt(t.space_6)
                .pb(t.space_2)
                .child(div().flex_none().font_family(t.serif.clone()).text_size(t.text_h2).text_color(t.text_strong).child(folio_i18n::tr_static!("meet-page-summary")))
                .children(badge)
                .child(div().flex_1())
                .children((!empty).then(|| regenerate.into_any_element()))
                .into_any_element(),
        );
        // who wrote it, and whether it left the computer (in small)
        if let Some(by) = m.summary_by.as_ref().filter(|_| !empty) {
            let (icon, line) = if by.local {
                (IconName::ShieldCheck, folio_i18n::tr!("meet-page-by-local", by = by.label.as_str()))
            } else {
                (IconName::Cloud, folio_i18n::tr!("meet-page-by-cloud", by = by.label.as_str()))
            };
            out.push(
                div()
                    .mt(-t.space_1)
                    .mb(t.space_2)
                    .flex()
                    .items_center()
                    .gap(t.space_1_5)
                    .text_size(t.text_xs)
                    .text_color(t.text_faint)
                    .child(Icon::new(icon).size(t.icon_xs).color(if by.local { t.text_faint } else { t.warning }))
                    .child(div().min_w_0().truncate().child(SharedString::from(line)))
                    .into_any_element(),
            );
        }
        if let Some((done, total)) = running {
            let step = if total > 1 { folio_i18n::tr!("meet-page-part", n = (done + 1).min(total), total = total) } else { folio_i18n::tr_static!("meet-page-reading").to_string() };
            let card = self
                .card(t)
                .flex_row()
                .items_center()
                .gap(t.space_3)
                .border_color(t.accent_border)
                .child(pulse(div().flex_none().child(Icon::new(IconName::Sparkles).size(t.icon_md).color(t.accent)), "sum-run-pulse", t, 0.35))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(t.space_0_5)
                        .child(div().text_color(t.text_strong).child(folio_i18n::tr_static!("meet-page-writing")))
                        .child(div().text_size(t.text_sm).text_color(t.text_muted).child(SharedString::from(step))),
                );
            out.push(div().mb(t.space_3).child(slide_in(card, "sum-running", t, Edge::Top, px(6.), t.motion_base)).into_any_element());
        } else if let Some(e) = failed.clone() {
            let retry = Button::new("sum-retry", folio_i18n::tr_static!("meet-page-retry")).outline().sm().icon(IconName::RefreshCw).disabled(regen_why.is_some()).on_click(cx.listener(|_, _, _, cx| cx.emit(MeetingEvent::Summarize)));
            let card = self
                .card(t)
                .border_color(t.danger_border)
                .child(
                    div()
                        .flex()
                        .items_start()
                        .gap(t.space_2)
                        .child(div().flex_none().child(Icon::new(IconName::TriangleAlert).size(t.icon_sm).color(t.danger)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(t.space_1)
                                .child(div().text_color(t.text_strong).child(folio_i18n::tr_static!("meet-page-failed")))
                                .child(div().text_size(t.text_sm).text_color(t.text_muted).child(SharedString::from(e))),
                        ),
                )
                .child(div().flex().child(retry));
            out.push(div().mb(t.space_3).child(slide_in(card, "sum-failed", t, Edge::Top, px(6.), t.motion_base)).into_any_element());
        }
        if empty && running.is_none() && failed.is_none() {
            let mut c = self.card(t).child(div().text_color(t.text_secondary).child(folio_i18n::tr_static!("meet-page-no-summary")));
            if !has_text {
                c = c.child(self.unavailable(t, folio_i18n::tr_static!("meet-page-no-text-to-write")));
            } else if !q.configured {
                c = c.child(self.unavailable(t, folio_i18n::tr_static!("meet-page-setup-to-write"))).child(
                    div().flex().child(Button::new("sum-setup", folio_i18n::tr_static!("meet-page-setup")).outline().sm().icon(IconName::Sparkles).on_click(cx.listener(|_, _, _, cx| cx.emit(MeetingEvent::QuillSetup)))),
                );
            } else {
                let write = Button::new("sum-write", folio_i18n::tr_static!("meet-page-write")).primary().sm().icon(IconName::Sparkles).disabled(regen_why.is_some()).on_click(cx.listener(|_, _, _, cx| cx.emit(MeetingEvent::Summarize)));
                c = c.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(t.space_3)
                        .child(write)
                        .child(div().min_w_0().text_size(t.text_xs).text_color(t.text_faint).child(SharedString::from(match (regen_why, &q.cloud) {
                            (Some(w), _) => w.to_string(),
                            (None, Some(c)) => folio_i18n::tr!("meet-page-send-to", to = c.as_str()),
                            (None, None) => folio_i18n::tr_static!("meet-page-write-local").to_string(),
                        }))),
                );
            }
            out.push(c.into_any_element());
        } else if !empty {
            let mut c = self.card(t);
            if !sm.narrative.is_empty() {
                c = c.child(div().font_family(t.serif.clone()).text_size(t.text_xl).line_height(t.text_xl * 1.5).text_color(t.text_strong).child(SharedString::from(sm.narrative.clone())));
            }
            for k in &sm.key_points {
                c = c.child(
                    div()
                        .flex()
                        .gap(t.space_2)
                        .text_color(t.text_secondary)
                        .child(div().text_color(t.text_faint).child("•"))
                        .child(div().flex_1().min_w_0().child(SharedString::from(k.clone()))),
                );
            }
            out.push(slide_in(c, replay_id("sum-card", self.sum_epoch), t, Edge::Bottom, px(6.), t.motion_slow).into_any_element());
        }
        // Decisions
        if !sm.decisions.is_empty() {
            out.push(self.section_title(t, folio_i18n::tr_static!("meet-page-decisions"), Some(sm.decisions.len()), None));
            let mut c = div().flex().flex_col().gap(t.space_2);
            for (i, d) in sm.decisions.iter().enumerate() {
                let at = seg_for(d.at_ms);
                c = c.child(
                    div()
                        .flex()
                        .items_start()
                        .gap(t.space_3)
                        .child(Icon::new(IconName::Check).size(t.icon_sm).color(t.accent))
                        .child(div().flex_1().min_w_0().text_size(t.text_body).text_color(t.text).child(SharedString::from(d.text.clone())))
                        .children(at.map(|ms| self.minute(t, format!("dec-{i}"), ms, cx))),
                );
            }
            out.push(slide_in(c, replay_id("sum-decisions", self.sum_epoch), t, Edge::Bottom, px(6.), t.motion_slow).into_any_element());
        }
        // Actions
        out.push(self.section_title(
            t,
            folio_i18n::tr_static!("meet-page-actions"),
            Some(sm.actions.len()),
            (m.open_actions() > 0).then(|| {
                Button::new("make-all", SharedString::from(if m.open_actions() == 1 { folio_i18n::tr_static!("meet-page-make-task").to_string() } else { folio_i18n::tr!("meet-page-make-tasks", count = m.open_actions()) }))
                    .outline()
                    .sm()
                    .icon(IconName::ListChecks)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(MeetingEvent::CreateAllTasks)))
                    .into_any_element()
            }),
        ));
        if sm.actions.is_empty() {
            out.push(div().text_size(t.text_sm).text_color(t.text_faint).child(folio_i18n::tr_static!("meet-page-no-actions")).into_any_element());
        }
        for (i, a) in sm.actions.iter().enumerate() {
            out.push(self.action_card(t, i, a, &m, cx));
        }
        // Bookmarks: added at the playback position (or the selected turn), retyped, labelled, removed
        let here = self.mark_here_ms();
        let add = Button::new("bm-add", folio_i18n::tr_static!("meet-page-add-marker"))
            .ghost()
            .sm()
            .icon(IconName::Pin)
            .disabled(here.is_none())
            .tooltip(match here {
                Some(at) => folio_i18n::tr!("meet-page-at-time", time = fmt_clock(at)),
                None => folio_i18n::tr_static!("meet-page-add-marker-why").to_string(),
            })
            .on_click(cx.listener(|this, _, _, cx| this.add_mark_here(cx)));
        out.push(self.section_title(t, folio_i18n::tr_static!("meet-page-markers"), (!m.bookmarks.is_empty()).then_some(m.bookmarks.len()), Some(add.into_any_element())));
        if m.bookmarks.is_empty() {
            out.push(div().text_size(t.text_sm).text_color(t.text_faint).child(folio_i18n::tr_static!("meet-page-no-markers")).into_any_element());
        }
        let mut c = div().flex().flex_col().gap(t.space_1);
        for (i, b) in m.bookmarks.iter().enumerate() {
            let at = b.at_ms;
            let (id1, id2, id3, label) = (b.id.clone(), b.id.clone(), b.id.clone(), b.label.clone());
            let editing = self.pop == Pop::MarkLabel(b.id.clone());
            let kind_open = self.pop == Pop::MarkKind(b.id.clone());
            let kind = div()
                .relative()
                .flex_none()
                .child(
                    div()
                        .id(SharedString::from(format!("bm-kind-{i}")))
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.pop = if this.pop == Pop::MarkKind(id1.clone()) { Pop::None } else { Pop::MarkKind(id1.clone()) };
                            cx.notify();
                        }))
                        .child(Chip::new(b.kind.label()).icon(IconName::Pin)),
                )
                .children(kind_open.then(|| {
                    let mut p = self.popover(t, "pop-bm-kind", 170.);
                    for k in BookmarkType::ALL {
                        let id = b.id.clone();
                        p = p.child(self.menu_item(t, SharedString::from(format!("bmk-{i}-{}", k.stored())), k.label(), Some(if k == b.kind { IconName::Check } else { IconName::Pin }), move |this, cx| this.retype_mark(&id, k, cx), cx));
                    }
                    gpui::deferred(p).with_priority(2).into_any_element()
                }));
            let text: AnyElement = if editing {
                div().flex_1().min_w_0().child(self.mark_field.clone()).into_any_element()
            } else {
                div()
                    .id(SharedString::from(format!("bm-label-{i}")))
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .cursor_text()
                    .text_color(if label.is_empty() { t.text_faint } else { t.text_secondary })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.start_mark_label(&id2, &label, window, cx);
                    }))
                    .child(SharedString::from(if b.label.is_empty() { folio_i18n::tr_static!("meet-page-add-note").to_string() } else { b.label.clone() }))
                    .into_any_element()
            };
            c = c.child(
                div()
                    .id(SharedString::from(format!("bm-row-{i}")))
                    .group("bm-row")
                    .flex()
                    .items_center()
                    .gap(t.space_3)
                    .min_h(t.control_sm)
                    .child(self.minute(t, format!("bm-{i}"), at, cx))
                    .child(kind)
                    .child(text)
                    .child(
                        div().flex_none().opacity(if editing { 1. } else { 0.6 }).group_hover("bm-row", |s| s.opacity(1.)).child(
                            IconButton::new(SharedString::from(format!("bm-del-{i}")), IconName::X).sm().tooltip(folio_i18n::tr_static!("meet-page-remove-marker")).on_click(cx.listener(move |this, _, _, cx| this.remove_mark(&id3, cx))),
                        ),
                    ),
            );
        }
        if !m.bookmarks.is_empty() {
            out.push(c.into_any_element());
        }
        out.extend(self.talk_section(t));
        out
    }

    /// The turn a minute points at: the first one at or after it, else the last (only when turns have minutes).
    /// «Pregunta a Quill sobre esta reunión»: the field, «Preguntar» and three questions to start with. The answer
    /// comes in «Quill en la esquina» (the panel's conversation, with this meeting as its page).
    fn ask_card(&self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let off = self.quill.ask_off;
        let busy = self.quill_busy_here() || off;
        let empty = self.ask.read(cx).value().trim().is_empty();
        let go = Button::new("ask-go", folio_i18n::tr_static!("meet-page-ask"))
            .primary()
            .sm()
            .disabled(busy || empty)
            .on_click(cx.listener(|this, _, _, cx| this.submit_ask(cx)));
        let hover = t.surface_hover;
        let chips = div().flex().flex_wrap().items_center().gap(t.space_2).children(ask_chips().iter().enumerate().map(|(i, q)| {
            let q = q.to_string();
            folio_ui::tap(SharedString::from(format!("ask-chip-{i}")))
                .flex_none()
                .px(t.space_2_5)
                .py(px(3.))
                .rounded(t.radius_full)
                .border_1()
                .border_color(t.border)
                .text_size(t.text_sm)
                .text_color(if busy { t.text_faint } else { t.text_secondary })
                .when(!busy, |d| d.cursor_pointer().hover(move |s| s.bg(hover)))
                .child(SharedString::from(q.clone()))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.quill_busy_here() && !this.quill.ask_off {
                        cx.emit(MeetingEvent::Ask(q.clone()));
                    }
                }))
        }));
        let note = if off {
            folio_i18n::tr_static!("meet-page-ask-off")
        } else if busy {
            folio_i18n::tr_static!("meet-page-ask-busy")
        } else if !self.quill.configured {
            folio_i18n::tr_static!("meet-page-ask-setup")
        } else {
            folio_i18n::tr_static!("meet-page-ask-note")
        };
        self.card(t)
            .child(div().flex().items_center().gap(t.space_2).child(div().flex_1().min_w_0().child(self.ask.clone())).child(go))
            .child(chips)
            .child(div().text_size(t.text_xs).text_color(t.text_faint).child(note))
            .into_any_element()
    }

    fn turn_at(&self, ms: i64) -> Option<usize> {
        let segs = self.segments();
        segs.iter().position(|s| s.start_ms.is_some_and(|x| x >= ms)).or_else(|| segs.iter().any(|s| s.start_ms.is_some()).then(|| segs.len() - 1))
    }

    /// Go to a minute: the player (when there is audio) and the turn, which is selected and scrolled to.
    fn jump_to(&mut self, ms: i64, cx: &mut Context<Self>) {
        self.seek(ms, cx);
        if let Some(i) = self.turn_at(ms) {
            self.focus_segment(i, cx);
        }
    }

    /// A minute link: it selects the first turn at or after that minute, when the transcript has minutes.
    fn minute(&self, t: &folio_ui::Tokens, id: String, ms: i64, cx: &mut Context<Self>) -> AnyElement {
        let target = self.segments().iter().position(|s| s.start_ms.is_some_and(|x| x >= ms)).or_else(|| (!self.segments().is_empty() && self.segments().iter().any(|s| s.start_ms.is_some())).then(|| self.segments().len() - 1));
        minute_link(
            t,
            SharedString::from(id),
            ms,
            target.map(|i| Box::new(cx.listener(move |this, _: &gpui::ClickEvent, _, cx| {
                // a minute is a place in the recording: the player goes there too (nothing happens without audio)
                this.seek(ms, cx);
                this.focus_segment(i, cx);
            })) as Box<dyn Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App)>),
        )
    }

    fn action_card(&self, t: &folio_ui::Tokens, i: usize, a: &meeting::ActionItem, m: &Meeting, cx: &mut Context<Self>) -> AnyElement {
        let today = self.clock.today();
        let due_label = a.due.as_deref().map(|d| crate::clock::due_label(d, today));
        let colors = speaker_colors(t, &m.speakers());
        let chip = |id: String, icon: IconName, label: String, on: bool, pop: Pop, cx: &mut Context<Self>| {
            let (bg, fg) = if on { (t.accent_soft, t.text_strong) } else { (t.chip, t.text_muted) };
            let hover = t.surface_hover;
            folio_ui::tap(SharedString::from(id))
                .flex()
                .items_center()
                .gap(t.space_1_5)
                .px(t.space_2_5)
                .py(px(3.))
                .rounded(t.radius_full)
                .bg(bg)
                .text_size(t.text_sm)
                .text_color(fg)
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .child(Icon::new(icon).size(t.icon_xs).color(fg))
                .child(SharedString::from(label))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.pop = if this.pop == pop { Pop::None } else { pop.clone() };
                    cx.notify();
                }))
        };
        let done = a.task_block_id.is_some();
        let mut meta = div().flex().flex_wrap().items_center().gap(t.space_2);
        if let Some(ms) = a.at_ms {
            meta = meta.child(div().flex().items_center().gap(t.space_1).text_size(t.text_xs).text_color(t.text_faint).child(folio_i18n::tr_static!("meet-page-said-at")).child(self.minute(t, format!("act-min-{i}"), ms, cx)));
        }
        let due_chip = div().relative().child(chip(format!("due-{i}"), IconName::Calendar, due_label.clone().unwrap_or_else(|| folio_i18n::tr_static!("meet-page-no-date").into()), due_label.is_some(), Pop::Due(i), cx)).children((self.pop == Pop::Due(i)).then(|| {
            let mut p = self.popover(t, "pop-due", 190.);
            for (k, (label, off)) in [(folio_i18n::tr_static!("meet-page-today"), 0), (folio_i18n::tr_static!("meet-page-tomorrow"), 1), (folio_i18n::tr_static!("meet-page-in-a-week"), 7)].into_iter().enumerate() {
                let d = crate::task_block::iso_in(today, off);
                p = p.child(self.menu_item(t, SharedString::from(format!("due-{i}-{k}")), label, None, move |this, cx| this.set_action_meta(i, None, Some(d.clone()), cx), cx));
            }
            p = p.child(self.menu_item(t, SharedString::from(format!("due-{i}-none")), folio_i18n::tr_static!("meet-page-no-date"), None, move |this, cx| this.clear_action_meta(i, "due", cx), cx));
            gpui::deferred(p).with_priority(2).into_any_element()
        }));
        let who = a.assignee.clone();
        let who_chip = div().relative().child(chip(format!("who-{i}"), IconName::User, who.clone().unwrap_or_else(|| folio_i18n::tr_static!("meet-page-unassigned").into()), who.is_some(), Pop::Assignee(i), cx)).children((self.pop == Pop::Assignee(i)).then(|| {
            let mut p = self.popover(t, "pop-who", 200.);
            let sp = m.speakers();
            for (k, s) in sp.iter().enumerate() {
                let (s2, color) = (s.clone(), colors[k]);
                p = p.child(
                    self.menu_item(t, SharedString::from(format!("who-{i}-{k}")), s, None, move |this, cx| this.set_action_meta(i, Some(s2.clone()), None, cx), cx),
                );
                let _ = color;
            }
            p = p.child(self.menu_item(t, SharedString::from(format!("who-{i}-none")), folio_i18n::tr_static!("meet-page-unassigned"), None, move |this, cx| this.clear_action_meta(i, "who", cx), cx));
            gpui::deferred(p).with_priority(2).into_any_element()
        }));
        meta = meta.child(due_chip).child(who_chip);
        let action: AnyElement = if done {
            div().flex().items_center().gap(t.space_1_5).text_size(t.text_sm).text_color(t.accent_text).child(Icon::new(IconName::CircleCheck).size(t.icon_sm).color(t.accent)).child(folio_i18n::tr_static!("meet-page-task-created")).into_any_element()
        } else {
            Button::new(SharedString::from(format!("task-{i}")), folio_i18n::tr_static!("meet-page-create-task")).primary().sm().icon(IconName::Plus).on_click(cx.listener(move |_, _, _, cx| cx.emit(MeetingEvent::CreateTask(i)))).into_any_element()
        };
        self.card(t)
            .gap(t.space_2_5)
            .child(div().text_size(t.text_body).text_color(t.text_strong).line_height(t.text_body * 1.4).child(SharedString::from(a.title.clone())))
            .child(div().flex().items_center().justify_between().gap(t.space_3).child(meta).child(action))
            .into_any_element()
    }

    /// "10 de diciembre a las 18:01" for the meeting's start, when it is known.
    fn when_label(&self) -> Option<String> {
        self.meeting.as_ref().and_then(|m| m.started_at_ms).map(|ms| {
            let day = (ms + self.clock.offset_ms).div_euclid(crate::clock::DAY_MS);
            let (y, ..) = folio_store::queries::civil_from_days(self.clock.today());
            let mins = (ms + self.clock.offset_ms).rem_euclid(crate::clock::DAY_MS) / 60_000;
            folio_i18n::tr!("meet-page-when", date = crate::clock::short_date(day, y), time = format!("{:02}:{:02}", mins / 60, mins % 60))
        })
    }

    fn header(&self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let m = self.meeting.as_ref();
        let when = self.when_label();
        let mut sub = Vec::new();
        if let Some(w) = when {
            sub.push(w);
        }
        if let Some(d) = m.and_then(|m| m.duration_ms) {
            sub.push(length_label(d));
        }
        if self.audio_here() {
            sub.push(folio_i18n::tr_static!("meet-page-audio-saved").into());
        }
        let speakers = m.map(|m| m.speakers()).unwrap_or_default();
        let colors = speaker_colors(t, &speakers);
        let mut props = div().flex().flex_wrap().items_center().gap(t.space_2);
        props = props.child(Icon::new(IconName::Users).size(t.icon_sm).color(t.text_faint));
        if speakers.is_empty() {
            props = props.child(div().text_size(t.text_sm).text_color(t.text_faint).child(folio_i18n::tr_static!("meet-page-no-speakers")));
        }
        for (k, s) in speakers.iter().enumerate() {
            let name = s.clone();
            props = props.child(
                div().relative().child(
                    self.voice_chip(t, s, colors[k], usize::MAX - k).id(SharedString::from(format!("spk-{k}"))).cursor_pointer().on_click(cx.listener(move |this, _, window, cx| {
                        this.pop = if this.pop == Pop::Speaker(name.clone()) { Pop::None } else { Pop::Speaker(name.clone()) };
                        // The current name, selected: typing replaces it, an arrow keeps it to edit.
                        this.rename.update(cx, |f, cx| {
                            f.set_value(&name, cx);
                            f.select_all(cx);
                        });
                        if this.pop != Pop::None {
                            this.rename.update(cx, |f, cx| f.focus(window, cx));
                        }
                        cx.notify();
                    })),
                ).children((self.pop == Pop::Speaker(s.clone())).then(|| self.speaker_pop(t, s, k, &speakers, "pop-speaker", cx))),
            );
        }
        let md = self.meeting.as_ref().map(|m| export_markdown(&self.title(), self.when_label().as_deref(), m)).unwrap_or_default();
        let transcript = self.segments().iter().map(|s| {
            let t = s.start_ms.map(|t| format!("[{}] ", fmt_clock(t))).unwrap_or_default();
            if s.speaker.is_empty() { format!("{t}{}", s.text) } else { format!("{t}{}: {}", s.speaker, s.text) }
        }).collect::<Vec<_>>().join("\n");
        let name = format!("{}.md", crate::attach::safe_name(&self.title()).trim_end_matches('.'));
        let (md2, md3, name2) = (md.clone(), md.clone(), name.clone());
        let export = div().relative().child(
            Button::new("export", folio_i18n::tr_static!("meet-page-export")).outline().sm().icon(IconName::Upload).trailing_icon(IconName::ChevronDown).on_click(cx.listener(|this, _, _, cx| {
                this.pop = if this.pop == Pop::Export { Pop::None } else { Pop::Export };
                cx.notify();
            })),
        ).children((self.pop == Pop::Export).then(|| {
            gpui::deferred(self.popover(t, "pop-export", 230.)
                .child(self.menu_item(t, "exp-save".into(), folio_i18n::tr_static!("meet-page-export-save"), Some(IconName::FileText), move |this, cx| {
                    this.pop = Pop::None;
                    cx.emit(MeetingEvent::Export { name: name2.clone(), markdown: md2.clone() });
                    cx.notify();
                }, cx))
                .child(self.menu_item(t, "exp-copy".into(), folio_i18n::tr_static!("meet-page-export-copy"), Some(IconName::Copy), move |this, cx| {
                    this.pop = Pop::None;
                    cx.emit(MeetingEvent::CopyText(md3.clone()));
                    this.notify_text(folio_i18n::tr_static!("meet-page-md-copied"), cx);
                }, cx))
                .children(self.audio_here().then(|| {
                    let title = self.title();
                    self.menu_item(t, "exp-audio".into(), folio_i18n::tr_static!("meet-page-export-audio"), Some(IconName::Download), move |this, cx| {
                        this.pop = Pop::None;
                        cx.emit(MeetingEvent::ExportAudio { name: crate::meeting_audio::file_name(&title) });
                        cx.notify();
                    }, cx)
                })))
                .with_priority(2)
                .into_any_element()
        }));
        div()
            .flex()
            .flex_col()
            .gap(t.space_3)
            .child(
                div().flex().items_center().gap(t.space_1_5).text_size(t.text_meta).text_color(t.text_muted)
                    .child(div().id("crumb-hub").cursor_pointer().hover({let c = t.text_strong; move |s| s.text_color(c)}).on_click(cx.listener(|_, _, _, cx| cx.emit(MeetingEvent::Back))).child(folio_i18n::tr_static!("meet-page-crumb")))
                    .child(Icon::new(IconName::ChevronRight).size(t.icon_xs).color(t.text_faint))
                    .child(SharedString::from(self.title())),
            )
            .child(self.title_view(t, cx))
            .child(div().text_size(t.text_xl).text_color(t.text_muted).child(SharedString::from(if sub.is_empty() { folio_i18n::tr_static!("meet-page-meeting").to_string() } else { sub.join(" · ") })))
            .child(props)
            .child(
                div().flex().flex_wrap().items_center().gap(t.space_2).child(export).child(self.more_menu(t, cx)).child(
                    Button::new("copy-tr", folio_i18n::tr_static!("meet-page-copy-transcript")).ghost().sm().icon(IconName::Copy).disabled(transcript.is_empty()).on_click(cx.listener(move |this, _, _, cx| {
                        cx.emit(MeetingEvent::CopyText(transcript.clone()));
                        this.notify_text(folio_i18n::tr_static!("meet-page-transcript-copied"), cx);
                    })),
                ).child(Button::new("open-notes", folio_i18n::tr_static!("meet-page-open-notes")).ghost().sm().icon(IconName::FileText).on_click(cx.listener(|_, _, _, cx| cx.emit(MeetingEvent::OpenNotes)))),
            )
            .into_any_element()
    }

    /// The meeting's name: click to rename it (Enter keeps, Esc leaves it as it was).
    fn title_view(&self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        if self.editing_title {
            return slide_in(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .child(div().flex_1().min_w_0().max_w(px(560.)).child(self.title_field.clone()))
                    .child(Button::new("title-save", folio_i18n::tr_static!("meet-page-save")).primary().sm().on_click(cx.listener(|this, _, _, cx| {
                        let v = this.title_field.read(cx).value().to_string();
                        this.commit_title(&v, cx);
                    })))
                    .child(Button::new("title-cancel", folio_i18n::tr_static!("meet-page-cancel")).ghost().sm().on_click(cx.listener(|this, _, _, cx| {
                        this.editing_title = false;
                        cx.notify();
                    }))),
                "meeting-title-edit",
                t,
                Edge::Top,
                t.space_1,
                t.motion_fast,
            )
            .into_any_element();
        }
        let faint = t.text_faint;
        div()
            .id("meeting-title")
            .group("meeting-title")
            .flex()
            .items_center()
            .gap(t.space_2)
            .cursor_text()
            .tooltip(Tooltip::text(folio_i18n::tr_static!("meet-page-rename-meeting")))
            .on_click(cx.listener(|this, _, window, cx| this.start_title_edit(window, cx)))
            .child(div().min_w_0().font_family(t.serif.clone()).text_size(t.text_title).line_height(t.text_title * t.line_tight).text_color(t.text_strong).child(SharedString::from(self.title())))
            .child(div().flex_none().opacity(folio_ui::touch::faint()).group_hover("meeting-title", |s| s.opacity(1.)).child(Icon::new(IconName::Pencil).size(t.icon_sm).color(faint)))
            .into_any_element()
    }

    /// «⋯»: rename, delete the audio, delete the meeting.
    fn more_menu(&self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let has_audio = self.audio_here();
        div()
            .relative()
            .child(IconButton::new("meeting-more", IconName::Ellipsis).sm().tooltip(folio_i18n::tr_static!("meet-page-more")).on_click(cx.listener(|this, _, _, cx| {
                this.ask_audio = false;
                this.pop = if this.pop == Pop::More { Pop::None } else { Pop::More };
                cx.notify();
            })))
            .children((self.pop == Pop::More).then(|| {
                let mut p = self.popover(t, "pop-more", 250.).child(self.menu_item_w(t, "more-rename".into(), folio_i18n::tr_static!("meet-page-rename-meeting"), Some(IconName::Pencil), |this, window, cx| this.start_title_edit(window, cx), cx));
                if has_audio && self.player.is_some() {
                    p = p.child(self.menu_item(t, "more-trim".into(), folio_i18n::tr_static!("meet-page-trim-menu"), Some(IconName::Scissors), |this, cx| {
                        this.pop = Pop::None;
                        this.start_trim(cx);
                    }, cx));
                }
                if has_audio && self.live.as_ref().is_none_or(|l| matches!(l.phase, Phase::Done | Phase::Failed)) && !cfg!(target_family = "wasm") {
                    p = p.child(self.menu_item(t, "more-again".into(), folio_i18n::tr_static!("meet-page-again"), Some(IconName::RefreshCw), |this, cx| {
                        this.pop = Pop::Again(crate::meet_far::chosen(cx));
                        cx.notify();
                    }, cx));
                }
                if has_audio {
                    p = p.child(if self.ask_audio {
                        crate::ask::ask_row(
                            "more-ask-audio",
                            folio_i18n::tr!("meet-glue-del-audio-ask"),
                            folio_i18n::tr!("meet-glue-del-audio-msg"),
                            Button::new("more-audio-no", folio_i18n::tr!("common-cancel")).sm().on_click(cx.listener(|this, _, _, cx| {
                                this.ask_audio = false;
                                cx.notify();
                            })),
                            Button::new("more-audio-yes", folio_i18n::tr!("common-delete")).sm().danger().on_click(cx.listener(|this, _, _, cx| {
                                this.pop = Pop::None;
                                cx.emit(MeetingEvent::Delete { audio_only: true });
                                cx.notify();
                            })),
                            true,
                            t,
                        )
                    } else {
                        self.menu_item(t, "more-del-audio".into(), folio_i18n::tr_static!("meet-page-del-audio"), Some(IconName::VolumeX), |this, cx| {
                            this.ask_audio = true;
                            cx.notify();
                        }, cx)
                    });
                }
                p = p.child(div().h(px(1.)).my(t.space_1).bg(t.border_subtle)).child(self.menu_item(t, "more-del".into(), folio_i18n::tr_static!("meet-page-del-meeting"), Some(IconName::Trash2), |this, cx| {
                    this.pop = Pop::None;
                    cx.emit(MeetingEvent::Delete { audio_only: false });
                    cx.notify();
                }, cx));
                gpui::deferred(p).with_priority(2).into_any_element()
            }))
            .children(match self.pop {
                Pop::Again(far) => Some(self.again_menu(far, t, cx)),
                _ => None,
            })
            .into_any_element()
    }

    /// Where to transcribe it again.
    fn again_menu(&self, far: bool, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        use crate::meet_far;
        let ms = self.meeting.as_ref().and_then(|m| m.duration_ms).unwrap_or(0);
        let named = self.meeting.as_ref().is_some_and(|m| m.speakers().iter().any(|s| !folio_meeting::proto::is_generic_speaker(s)));
        let me = cx.entity();
        let pick = |v: bool| {
            let me = me.clone();
            move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut gpui::App| {
                me.update(cx, |this, cx| {
                    this.pop = Pop::Again(v);
                    cx.notify();
                })
            }
        };
        let p = self
            .popover(t, "pop-again", 320.)
            .p(t.space_3)
            .gap(t.space_2)
            .child(div().font_weight(gpui::FontWeight::SEMIBOLD).text_color(t.text_strong).child(folio_i18n::tr_static!("meet-page-again")))
            .child(meet_far::place(t, "again-here", IconName::Monitor, folio_i18n::tr!("meet-far-here"), folio_i18n::tr!("meet-far-here-again"), !far, pick(false)))
            .children(meet_far::offered(cx).then(|| meet_far::place(t, "again-far", IconName::Cloud, "Quill Cloud".into(), meet_far::cost(ms).unwrap_or_else(|| folio_i18n::tr!("meet-far-no-limit")), far, pick(true))))
            .children(named.then(|| div().text_size(t.text_xs).text_color(t.text_faint).child(folio_i18n::tr!("meet-far-again-names"))))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(t.space_2)
                    .child(Button::new("again-no", folio_i18n::tr!("common-cancel")).ghost().sm().on_click(cx.listener(|this, _, _, cx| {
                        this.pop = Pop::None;
                        cx.notify();
                    })))
                    .child(Button::new("again-go", folio_i18n::tr!("meet-far-again-go")).primary().sm().on_click(cx.listener(move |this, _, _, cx| {
                        this.pop = Pop::None;
                        cx.emit(MeetingEvent::Again { far });
                        cx.notify();
                    }))),
            );
        gpui::deferred(folio_ui::motion::fade_in(p, "pop-again-in", t)).with_priority(2).into_any_element()
    }

    /// Quill Cloud hears it, or stopped halfway.
    fn far_card(&self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        let f = self.live.as_ref()?.far.as_ref()?;
        let me = cx.entity().downgrade();
        Some(crate::meet_far::card(f, t, move |c| {
            let me = me.clone();
            Box::new(move |_, _, cx| {
                me.update(cx, |_, cx| cx.emit(MeetingEvent::Far(c))).ok();
            })
        }))
    }

    // ------------------------------------------------------------------ transcript panel

    fn map_bar(&self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let segs = self.segments();
        let speakers: Vec<String> = speaker_shares(segs).into_iter().map(|e| e.0).collect();
        let colors = speaker_colors(t, &speakers);
        let bins = fingerprint(segs, 56);
        let marks = self.bookmarks();
        let total = self.live.as_ref().filter(|l| l.is_active()).map(|l| l.elapsed_ms).or(self.meeting.as_ref().and_then(|m| m.duration_ms)).or_else(|| segs.last().and_then(|s| s.start_ms)).unwrap_or(0);
        let mut flags = div().relative().h(px(14.)).w_full();
        for (i, b) in marks.iter().enumerate() {
            if total > 0 {
                let f = (b.at_ms as f32 / total as f32).clamp(0., 1.);
                flags = flags.child(div().absolute().left(gpui::relative(f)).top_0().child(Icon::new(IconName::Pin).size(t.icon_xs).color(t.accent)).id(SharedString::from(format!("flag-{i}"))));
            }
        }
        let last = self.live.as_ref().is_some_and(|l| l.is_active());
        // Search hits: a tick each over the bar, the current one stronger.
        let mut seen: Vec<usize> = Vec::new();
        let ticks: Vec<AnyElement> = self
            .hits
            .iter()
            .enumerate()
            .filter(|(_, h)| {
                let new = !seen.contains(&h.segment);
                seen.push(h.segment);
                new
            })
            .map(|(k, h)| {
                let f = meeting::segment_fraction(segs, h.segment);
                let cur = self.hits.get(self.hit_ix).is_some_and(|c| c.segment == h.segment);
                div()
                    .absolute()
                    .top(px(-3.))
                    .left(gpui::relative(f))
                    .w(px(if cur { 3. } else { 2. }))
                    .h(px(16.))
                    .rounded(px(1.))
                    .bg(if cur { t.text_strong } else { t.warning })
                    .id(SharedString::from(format!("hit-tick-{k}")))
                    .into_any_element()
            })
            .collect();
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(flags)
            .child(
                div()
                    .relative()
                    .flex()
                    .w_full()
                    .gap(px(1.5))
                    .h(px(10.))
                    .children(bins.iter().enumerate().map(|(i, b)| {
                        let c = b.and_then(|s| colors.get(s).copied()).unwrap_or(t.border);
                        let n = bins.len();
                        let seg_n = segs.len();
                        div()
                            .id(SharedString::from(format!("map-{i}")))
                            .flex_1()
                            .h_full()
                            .rounded(px(2.))
                            .bg(if last && i + 1 == n { t.danger } else { c })
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if seg_n > 0 {
                                    this.focus_segment((i * seg_n / n).min(seg_n - 1), cx);
                                }
                            }))
                    }))
                    .children(ticks),
            )
            .into_any_element()
    }

    fn render_row(&self, ix: usize, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        match &self.rows[ix] {
            Row::Mark(bi) => {
                let marks = self.bookmarks();
                let Some(b) = marks.get(*bi) else { return div().into_any_element() };
                let at = b.at_ms;
                div()
                    .id(("mark-row", *bi))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| this.jump_to(at, cx)))
                    .w_full()
                    .px(t.space_4)
                    .py(t.space_1_5)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.space_2)
                            .px(t.space_3)
                            .py(t.space_1_5)
                            .rounded(t.radius_full)
                            .border_1()
                            .border_color(t.accent_border)
                            .bg(t.accent_faint)
                            .text_size(t.text_xs)
                            .text_color(t.text_secondary)
                            .child(Icon::new(IconName::Pin).size(t.icon_xs).color(t.accent))
                            .child(div().font_weight(gpui::FontWeight::SEMIBOLD).text_color(t.accent_text).child(b.kind.label()))
                            .child(div().flex_1().min_w_0().truncate().child(SharedString::from(b.label.clone())))
                            .child(div().font_family(t.mono.clone()).text_color(t.text_faint).child(SharedString::from(fmt_clock(b.at_ms)))),
                    )
                    .into_any_element()
            }
            Row::Partial => {
                let Some((who, text)) = self.partial_text().cloned() else { return div().into_any_element() };
                let segs = self.segments();
                let prev_same = segs.last().is_some_and(|s| s.speaker == who);
                let mut names: Vec<String> = speaker_shares(segs).into_iter().map(|e| e.0).collect();
                if !names.contains(&who) {
                    names.push(who.clone());
                }
                let colors = speaker_colors(t, &names);
                let color = names.iter().position(|x| *x == who).and_then(|k| colors.get(k).copied()).unwrap_or(t.text_faint);
                div()
                    .id("seg-partial")
                    .w_full()
                    .flex()
                    .gap(t.space_3)
                    .px(t.space_4)
                    .py(t.space_2)
                    .border_l_2()
                    .border_color(gpui::transparent_black())
                    .child(div().w(px(46.)).flex_none())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(t.space_1)
                            .children((!prev_same).then(|| div().flex().child(speaker_chip(t, &who, color))))
                            .child(
                                div()
                                    .font_family(t.serif.clone())
                                    .text_size(t.text_lg)
                                    .line_height(t.text_lg * 1.45)
                                    .text_color(t.text_muted)
                                    .child(SharedString::from(text)),
                            ),
                    )
                    .into_any_element()
            }
            Row::Seg(si) => {
                let segs = self.segments();
                let s = &segs[*si];
                let prev_same = *si > 0 && segs[*si - 1].speaker == s.speaker;
                let speakers: Vec<String> = speaker_shares(segs).into_iter().map(|e| e.0).collect();
                let colors = speaker_colors(t, &speakers);
                let color = speakers.iter().position(|x| *x == s.speaker).and_then(|k| colors.get(k).copied()).unwrap_or(t.text_faint);
                // One highlighted line: the one being played (with audio), else the one clicked.
                let hl = if self.player.is_some() { self.playing_segment().or(self.selected) } else { self.selected };
                let sel = false;
                let playing = hl == Some(*si);
                let i = *si;
                let at = s.start_ms;
                let q = self.query.trim().to_string();
                let body = if q.is_empty() {
                    div().child(SharedString::from(s.text.clone())).into_any_element()
                } else {
                    highlighted_text(t, &s.text, &q)
                };
                let editable = self.live.as_ref().is_none_or(|l| !l.is_active());
                if editable && matches!(self.pop, Pop::EditSeg(j) | Pop::SegSpeaker(j) if j == i) {
                    return self.seg_editor(t, i, &s.speaker.clone(), s.start_ms, color, cx);
                }
                let pencil = editable.then(|| {
                    div().absolute().top(t.space_1).right(t.space_2).map(folio_ui::touch::hidden).group_hover("seg-row", |s| s.visible()).child(
                        IconButton::new(SharedString::from(format!("seg-edit-{i}")), IconName::Pencil).sm().tooltip(folio_i18n::tr_static!("meet-page-seg-edit")).on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.start_seg_edit(i, window, cx);
                        })),
                    )
                });
                div()
                    .id(SharedString::from(format!("seg-{i}")))
                    .group("seg-row")
                    .relative()
                    .w_full()
                    .flex()
                    .gap(t.space_3)
                    .px(t.space_4)
                    .py(t.space_2)
                    .border_l_2()
                    .border_color(if sel || playing { t.accent } else { gpui::transparent_black() })
                    .bg(if playing { t.accent_soft } else if sel { t.accent_faint } else { gpui::transparent_black() })
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.row_hit.set(true);
                        window.focus(&this.focus, cx);
                        match at.filter(|_| this.player.is_some()) {
                            // with audio, a line plays from where it was said and the playhead is its highlight
                            Some(ms) => {
                                this.selected = None;
                                this.follow_play = true;
                                this.seek(ms, cx);
                            }
                            // without, a click selects the line and a second one lets it go
                            None => {
                                this.selected = if this.selected == Some(i) { None } else { Some(i) };
                                cx.notify();
                            }
                        }
                    }))
                    .child(div().w(px(46.)).flex_none().pt(px(3.)).font_family(t.mono.clone()).text_size(t.text_caption).text_color(t.text_faint).child(SharedString::from(s.start_ms.map(fmt_clock).unwrap_or_default())))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(t.space_1)
                            .children((!prev_same && !s.speaker.is_empty()).then(|| div().flex().child(self.voice_chip(t, &s.speaker, color, ix))))
                            .child(div().font_family(t.serif.clone()).text_size(t.text_lg).line_height(t.text_lg * 1.45).text_color(t.text_strong).child(body)),
                    )
                    .children(pencil)
                    .into_any_element()
            }
        }
    }

    /// Turn `i` being corrected: who said it (a menu), its words, and save / cancel / delete.
    fn seg_editor(&self, t: &folio_ui::Tokens, i: usize, speaker: &str, at: Option<i64>, color: gpui::Hsla, cx: &mut Context<Self>) -> AnyElement {
        let menu_open = self.pop == Pop::SegSpeaker(i);
        let who = div().relative().child(
            div()
                .id(SharedString::from(format!("seg-who-{i}")))
                .flex()
                .items_center()
                .gap(t.space_1)
                .cursor_pointer()
                .child(speaker_chip(t, if speaker.is_empty() { folio_i18n::tr_static!("meet-page-no-speaker") } else { speaker }, color))
                .child(Icon::new(IconName::ChevronDown).size(t.icon_xs).color(t.text_faint))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.pop = if this.pop == Pop::SegSpeaker(i) { Pop::EditSeg(i) } else { Pop::SegSpeaker(i) };
                    cx.notify();
                })),
        ).children(menu_open.then(|| {
            let (own, people) = self.speaker_choices();
            let mut p = self.popover(t, "pop-seg-who", 230.);
            p = p.child(div().px(t.space_2).py(t.space_1).text_size(t.text_xs).text_color(t.text_muted).child(folio_i18n::tr_static!("meet-page-who-said")));
            for (j, o) in own.into_iter().enumerate() {
                let o2 = o.clone();
                let on = o == speaker;
                p = p.child(self.menu_item(t, SharedString::from(format!("segwho-{i}-{j}")), &o, Some(if on { IconName::Check } else { IconName::User }), move |this, cx| this.set_seg_speaker(i, &o2, cx), cx));
            }
            if !people.is_empty() {
                p = p.child(div().h(px(1.)).my(t.space_1).bg(t.border_subtle)).child(div().px(t.space_2).py(t.space_1).text_size(t.text_xs).text_color(t.text_muted).child(folio_i18n::tr_static!("meet-page-attendees")));
                for (j, o) in people.into_iter().enumerate() {
                    let o2 = o.clone();
                    p = p.child(self.menu_item(t, SharedString::from(format!("segppl-{i}-{j}")), &o, Some(IconName::Users), move |this, cx| this.set_seg_speaker(i, &o2, cx), cx));
                }
            }
            let fresh = self.new_speaker_name();
            p = p.child(div().h(px(1.)).my(t.space_1).bg(t.border_subtle));
            p = p.child(self.menu_item(t, SharedString::from(format!("segnew-{i}")), &folio_i18n::tr!("meet-page-new-speaker", name = fresh.as_str()), Some(IconName::Plus), move |this, cx| this.set_seg_speaker(i, &fresh, cx), cx));
            gpui::deferred(p).with_priority(2).into_any_element()
        }));
        let still = t.reduce_motion;
        div()
            .id(SharedString::from(format!("seg-{i}")))
            .w_full()
            .flex()
            .gap(t.space_3)
            .px(t.space_4)
            .py(t.space_2)
            .border_l_2()
            .border_color(t.accent)
            .bg(t.accent_faint)
            .child(div().w(px(46.)).flex_none().pt(px(3.)).font_family(t.mono.clone()).text_size(t.text_caption).text_color(t.text_faint).child(SharedString::from(at.map(fmt_clock).unwrap_or_default())))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(t.space_2)
                    .child(div().flex().child(who))
                    .child(self.seg_field.clone())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.space_2)
                            .child(Button::new("seg-del", folio_i18n::tr_static!("meet-page-seg-delete")).ghost().sm().icon(IconName::Trash2).on_click(cx.listener(move |this, _, _, cx| this.remove_seg(i, cx))))
                            .child(div().flex_1())
                            .child(Button::new("seg-cancel", folio_i18n::tr_static!("meet-page-cancel")).ghost().sm().on_click(cx.listener(|this, _, _, cx| this.end_seg_edit(cx))))
                            .child(Button::new("seg-save", folio_i18n::tr_static!("meet-page-save")).primary().sm().on_click(cx.listener(|this, _, _, cx| {
                                let v = this.seg_field.read(cx).value().to_string();
                                this.commit_seg_text(&v, cx);
                            }))),
                    ),
            )
            .with_animation(SharedString::from(format!("seg-edit-in-{i}")), gpui::Animation::new(t.motion_fast).with_easing(gpui::ease_out_quint()), move |d, v| if still { d } else { d.opacity(0.4 + 0.6 * v) })
            .into_any_element()
    }

    /// The «Quill sugiere» card (entering and leaving), or «Pedir nombres a Quill» while speakers are generic.
    fn speaker_suggestion(&self, t: &folio_ui::Tokens, generic: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        let live_hints = self.meeting.as_ref().map(|m| m.live_hints()).unwrap_or_default();
        let (hints, leaving) = if !live_hints.is_empty() && self.hint_pres.is_open() {
            (live_hints, false)
        } else if self.hint_pres.mounted() && !self.hint_gone.is_empty() {
            (self.hint_gone.clone(), true)
        } else {
            (Vec::new(), false)
        };
        if !hints.is_empty() {
            let mut sentence = div().flex().flex_wrap().items_baseline().gap_x(px(4.)).text_color(t.text_secondary);
            for (i, h) in hints.iter().enumerate() {
                if i > 0 {
                    sentence = sentence.child(if i + 1 == hints.len() { folio_i18n::tr_static!("meet-page-and") } else { "·" });
                }
                sentence = sentence
                    .child(div().font_weight(gpui::FontWeight::MEDIUM).text_color(t.text_strong).child(SharedString::from(h.label.clone())))
                    .child(folio_i18n::tr_static!("meet-page-is"))
                    .child(div().font_weight(gpui::FontWeight::MEDIUM).text_color(t.text_strong).child(SharedString::from(if i + 1 == hints.len() { format!("{}.", h.name) } else { h.name.clone() })));
                if hints.len() > 1 && !leaving {
                    // one guess can be turned down alone
                    let label = h.label.clone();
                    sentence = sentence.child(
                        IconButton::new(SharedString::from(format!("hint-x-{i}")), IconName::X)
                            .sm()
                            .tooltip(folio_i18n::tr!("meet-page-not-them", name = h.name.as_str()))
                            .on_click(cx.listener(move |this, _, _, cx| this.dismiss_hint(&label, cx))),
                    );
                }
            }
            let why: Vec<String> = hints.iter().filter(|h| !h.why.is_empty()).map(|h| if hints.len() > 1 { format!("{}: {}", h.name, h.why) } else { h.why.clone() }).collect();
            let card = div()
                .mx(t.space_4)
                .flex()
                .items_start()
                .gap(t.space_2_5)
                .px(t.space_3)
                .py(t.space_2_5)
                .rounded(t.radius_md)
                .border_1()
                .border_color(t.accent_border)
                .bg(t.accent_soft)
                .text_size(t.text_sm)
                .child(div().flex_none().pt(px(2.)).child(Icon::new(IconName::Sparkles).size(t.icon_sm).color(t.accent)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(t.space_1)
                        .child(div().text_size(t.text_xs).font_weight(gpui::FontWeight::SEMIBOLD).text_color(t.accent_text).child(folio_i18n::tr_static!("meet-page-suggests")))
                        .child(sentence)
                        .children((!why.is_empty()).then(|| div().text_size(t.text_xs).text_color(t.text_muted).child(SharedString::from(why.join(" · ")))))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(t.space_2)
                                .pt(t.space_1)
                                .child(Button::new("hint-ok", folio_i18n::tr_static!("meet-page-accept")).outline().sm().icon(IconName::Check).disabled(leaving).on_click(cx.listener(|this, _, _, cx| this.answer_hints(true, cx))))
                                .child(Button::new("hint-no", folio_i18n::tr_static!("meet-page-no")).ghost().sm().disabled(leaving).on_click(cx.listener(|this, _, _, cx| this.answer_hints(false, cx)))),
                        ),
                );
            let el = if leaving {
                leave(card, replay_id("hint-leave", self.hint_pres.epoch()), t, Edge::Top, px(6.)).into_any_element()
            } else {
                slide_in(card, replay_id("hint-in", self.hint_pres.epoch()), t, Edge::Top, px(6.), t.motion_base).into_any_element()
            };
            return Some(el);
        }
        if !generic {
            return None;
        }
        let q = &self.quill;
        let running = matches!(q.job, Some(crate::quill::meeting::MeetJobView::Running { .. })) && q.names_in_summary
            || matches!(q.names_job, Some(crate::quill::meeting::MeetJobView::Running { .. }));
        let line = div()
            .mx(t.space_4)
            .flex()
            .flex_wrap()
            .items_center()
            .gap(t.space_2)
            .text_size(t.text_xs)
            .text_color(t.text_faint);
        Some(if running {
            line.child(pulse(div().flex_none().child(Icon::new(IconName::Sparkles).size(t.icon_sm).color(t.accent)), "hint-run", t, 0.35))
                .child(div().flex_1().min_w_0().child(folio_i18n::tr_static!("meet-page-names-running")))
                .into_any_element()
        } else if q.configured {
            line.child(
                Button::new("hint-ask", folio_i18n::tr_static!("meet-page-names-ask"))
                    .ghost()
                    .sm()
                    .icon(IconName::Sparkles)
                    .disabled(!q.ready || q.names_off)
                    .tooltip(match (&q.names_cloud, q.names_off) {
                        (_, true) => crate::quill::meeting::task_off().to_string(),
                        (Some(c), _) => folio_i18n::tr!("meet-page-names-cloud", to = c.as_str()),
                        (None, _) => folio_i18n::tr_static!("meet-page-names-local").to_string(),
                    })
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(MeetingEvent::NameSpeakers))),
            )
            .child(div().flex_1().min_w_0().child(folio_i18n::tr_static!("meet-page-click-or")))
            .into_any_element()
        } else {
            line.child(div().flex_1().min_w_0().child(folio_i18n::tr_static!("meet-page-click"))).into_any_element()
        })
    }

    fn transcript_panel(&self, t: &folio_ui::Tokens, narrow: bool, cx: &mut Context<Self>) -> AnyElement {
        let live = self.live.as_ref().filter(|l| l.is_active());
        let segs = self.segments();
        let n = segs.len();
        let model = self.meeting.as_ref().and_then(|m| m.model.clone());
        // The title never shrinks; the caption has its own line under it, truncated if it is too long.
        let title = if live.is_some() { self.help_switch(cx) } else { div().flex_none().whitespace_nowrap().font_family(t.serif.clone()).text_size(t.text_h2).text_color(t.text_strong).child(folio_i18n::tr_static!("meet-page-transcript")).into_any_element() };
        let help = self.help_tab && live.is_some();
        let mut head = div().flex().flex_col().gap(if live.is_some() { t.space_2 } else { t.space_0_5 }).px(t.space_4).pt(t.space_4).child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(t.space_2)
                .child(title)
                .children(live.map(|l| {
                    if l.phase == Phase::Paused {
                        crate::meetings_ui::paused_badge(t)
                    } else {
                        div().flex_none().flex().items_center().gap(t.space_1_5).px(t.space_2).py(px(1.)).rounded(t.radius_full).bg(t.danger_soft).text_size(t.text_xs).text_color(t.danger_text).child(StatusDot::new(Tone::Danger).pulsing(true)).child(folio_i18n::tr_static!("meet-page-live")).into_any_element()
                    }
                })),
        );
        if live.is_some() && !help && speakers_after_stop(cx) {
            let line = if crate::meeting_prefs::get(cx).voices_recognise { crate::voices::text::live() } else { folio_i18n::tr_static!("meet-page-voices-split") };
            head = head.child(div().w_full().text_size(t.text_xs).text_color(t.text_faint).child(line));
        }
        if live.is_none() {
            head = head.child(div().w_full().min_w_0().truncate().text_size(t.text_xs).text_color(t.text_faint).child(SharedString::from(match model {
                Some(m) => folio_i18n::tr!("meet-page-turns-model", count = n, model = m.as_str()),
                None => folio_i18n::tr!("meet-page-turns", count = n),
            })));
        }
        let speakers: Vec<(String, f32)> = speaker_shares(segs);
        let colors = speaker_colors(t, &speakers.iter().map(|s| s.0.clone()).collect::<Vec<_>>());
        let shares = div().flex().flex_wrap().items_center().gap(t.space_3).px(t.space_4).children(speakers.iter().enumerate().map(|(k, (name, f))| {
            div()
                .flex()
                .items_center()
                .gap(t.space_1_5)
                .text_size(t.text_xs)
                .text_color(t.text_muted)
                .child(div().size(px(7.)).rounded_full().bg(colors[k]))
                .child(SharedString::from(name.clone()))
                .child(div().font_weight(gpui::FontWeight::SEMIBOLD).text_color(t.text_secondary).child(SharedString::from(format!("{} %", (f * 100.).round() as i32))))
        }));
        // «Quill sugiere» the names of generic speakers (from the summary job); or a way to ask for them.
        let generic = speakers.iter().any(|(s, _)| folio_meeting::proto::is_generic_speaker(s));
        // «Voces»: the card (it has «Pedir nombres a Quill» itself) or the «apagado» line
        let voices: Option<AnyElement> = if live.is_some() { None } else { self.voices_card(t, cx) };
        let card_shown = live.is_none() && !self.voices.rows.is_empty();
        let suggest: Option<AnyElement> = if live.is_some() { None } else { self.speaker_suggestion(t, generic && !card_shown, cx) };
        let hits_label = if self.query.trim().is_empty() {
            None
        } else if self.hits.is_empty() {
            Some(folio_i18n::tr_static!("meet-page-no-hits").to_string())
        } else {
            Some(folio_i18n::tr!("meet-page-hit-of", n = self.hit_ix + 1, total = self.hits.len()))
        };
        let search = div().px(t.space_4).child(
            div()
                .flex()
                .items_center()
                .gap(t.space_2)
                .child(div().flex_1().child(self.search.clone()))
                .children(hits_label.map(|l| div().text_size(t.text_xs).text_color(t.text_faint).child(SharedString::from(l))))
                .children((!self.hits.is_empty()).then(|| {
                    div()
                        .flex()
                        .child(IconButton::new("hit-prev", IconName::ChevronUp).sm().on_click(cx.listener(|this, _, _, cx| this.step_hit(-1, cx))))
                        .child(IconButton::new("hit-next", IconName::ChevronDown).sm().on_click(cx.listener(|this, _, _, cx| this.step_hit(1, cx))))
                })),
        );
        let body: AnyElement = if self.rows.is_empty() {
            let msg = match &self.meeting {
                Some(m) if !m.transcription_enabled => folio_i18n::tr_static!("meet-page-empty-audio-only"),
                _ if self.elsewhere().is_some() => folio_i18n::tr_static!("meet-page-elsewhere-body"),
                _ if self.interrupted() => folio_i18n::tr_static!("meet-page-empty-interrupted"),
                _ if live.is_some_and(|l| !l.live_transcript) || self.live.as_ref().is_some_and(|l| l.far.is_some()) => folio_i18n::tr_static!("meet-page-empty-after"),
                _ if live.is_some() => folio_i18n::tr_static!("meet-page-empty-waiting"),
                _ => folio_i18n::tr_static!("meet-page-empty"),
            };
            div().flex_1().flex().items_center().justify_center().px(t.space_6).text_color(t.text_faint).text_size(t.text_sm).child(msg).into_any_element()
        } else {
            let weak = cx.entity().downgrade();
            let tk = t.clone();
            let rows = list(self.list.clone(), move |ix, _w, cx| match weak.upgrade() {
                Some(v) => v.update(cx, |this, cx| this.render_row(ix, &tk, cx)),
                None => div().into_any_element(),
            })
            .size_full();
            let row_hit = self.row_hit.clone();
            let back_to_end = (live.is_some() && !self.list.is_following_tail()).then(|| {
                let list = self.list.clone();
                div().absolute().bottom(t.space_3).left_0().right_0().flex().justify_center().child(
                    slide_in(
                        div().rounded(t.radius_full).bg(t.bg_content).shadow_md().child(Button::new("tr-to-end", folio_i18n::tr_static!("meet-page-to-end")).outline().sm().icon(IconName::ArrowDown).on_click(cx.listener(move |_, _, _, cx| {
                            list.set_follow_mode(FollowMode::Tail);
                            cx.notify();
                        }))),
                        "tr-to-end-in",
                        t,
                        Edge::Bottom,
                        t.space_2,
                        t.motion_base,
                    ),
                )
            });
            let playing = self.player.as_ref().is_some_and(|p| p.is_playing());
            let back_to_play = (live.is_none() && playing && !self.follow_play).then(|| {
                div().absolute().bottom(t.space_3).left_0().right_0().flex().justify_center().child(slide_in(
                    div().rounded(t.radius_full).bg(t.bg_content).shadow_md().child(Button::new("tr-to-play", folio_i18n::tr_static!("meet-page-follow")).outline().sm().icon(IconName::ArrowDown).on_click(cx.listener(|this, _, _, cx| {
                        this.follow_play = true;
                        this.reveal_playing();
                        cx.notify();
                    }))),
                    "tr-to-play-in",
                    t,
                    Edge::Bottom,
                    t.space_2,
                    t.motion_base,
                ))
            });
            div()
                .id("transcript-list")
                .relative()
                // scrolling by hand: playback stops dragging the view back to the playing line
                .on_scroll(cx.listener(|this, _, _, cx| {
                    if std::mem::take(&mut this.follow_play) {
                        cx.notify();
                    }
                }))
                .flex_1()
                .min_h_0()
                // a click on the background (not on a line) lets the selected line go
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !row_hit.replace(false) && this.selected.take().is_some() {
                        cx.notify();
                    }
                }))
                .child(rows)
                .children(back_to_end)
                .children(back_to_play)
                .into_any_element()
        };
        div()
            .id("transcript-panel")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, _, cx| {
                if ev.keystroke.key == "escape" && this.selected.take().is_some() {
                    cx.notify();
                }
            }))
            .when(narrow, |d| d.flex_1().min_w_0())
            .when(!narrow, |d| d.w(px(380.)).flex_none().border_l_1().border_color(t.border_subtle))
            .h_full()
            .flex()
            .flex_col()
            .gap(t.space_2)
            .child(head)
            .when(help, |d| d.child(self.help_body(t, cx)))
            .when(!help, |d| {
                d
            .children(self.far_card(t, cx).map(|c| div().px(t.space_4).child(c)))
            .when(!card_shown, |d| d.child(shares))
            .children(voices)
            .children(suggest)
            .child(search)
            .child(div().px(t.space_4).child(self.map_bar(t, cx)))
            .child(body)
            })
            .into_any_element()
    }

    /// The left column and the transcript: side by side, or one at a time with a switch when narrow.
    fn columns(&self, t: &folio_ui::Tokens, narrow: bool, left: AnyElement, cx: &mut Context<Self>) -> AnyElement {
        if !narrow {
            return div().size_full().flex().child(left).child(self.transcript_panel(t, false, cx)).into_any_element();
        }
        let notes = if self.live.as_ref().is_some_and(|l| l.is_active()) { folio_i18n::tr_static!("meet-page-notes") } else { folio_i18n::tr_static!("meet-page-summary") };
        let switch = folio_ui::forms::Segmented::new("meeting-columns", vec![(notes.into(), None), (folio_i18n::tr_static!("meet-page-transcript").into(), None)], self.narrow_transcript as usize).on_select({
            let me = cx.entity();
            move |i, _, cx| me.update(cx, |this, cx| {
                this.narrow_transcript = i == 1;
                cx.notify();
            })
        });
        let shown = if self.narrow_transcript { self.transcript_panel(t, true, cx) } else { left };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(div().flex_none().w_full().flex().justify_center().px(t.space_4).pt(t.space_3).child(div().w_full().max_w(px(360.)).flex().justify_center().child(switch)))
            .child(div().flex_1().min_h_0().w_full().flex().child(shown))
            .into_any_element()
    }

    fn playback_bar(&self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let has_audio = self.meeting.as_ref().is_some_and(|m| m.audio.is_some());
        let p = self.player.as_ref();
        let ready = p.is_some();
        let playing = p.is_some_and(|p| p.is_playing());
        let (pos, dur) = p.map(|p| (p.position_ms(), p.duration_ms())).unwrap_or((0, self.meeting.as_ref().and_then(|m| m.duration_ms).unwrap_or(0)));
        let frac = if dur > 0 { (pos as f32 / dur as f32).clamp(0., 1.) } else { 0. };
        let note: Option<String> = match &self.audio {
            _ if !has_audio => Some(if self.meeting.as_ref().is_some_and(|m| m.audio_removed_at_ms.is_some()) { folio_i18n::tr_static!("meet-page-audio-removed").into() } else { folio_i18n::tr_static!("meet-page-audio-none").into() }),
            AudioState::Loading => Some(folio_i18n::tr_static!("meet-page-audio-loading").into()),
            AudioState::Error(e) => Some(folio_i18n::tr!("meet-page-play-error", e = e.as_str())),
            AudioState::Elsewhere => Some(elsewhere_note(cx)),
            AudioState::None => Some(folio_i18n::tr_static!("meet-page-audio-unavailable").into()),
            AudioState::Ready => None,
        };
        let bounds = self.seek_bounds.clone();
        let b2 = bounds.clone();
        let track = div()
            .id("pb-track")
            .relative()
            .flex_1()
            .min_w(px(48.))
            .h(px(18.))
            .flex()
            .items_center()
            .when(ready, |d| d.cursor_pointer())
            .child(gpui::canvas(move |b, _, _| b2.set(b), |_, _, _, _| {}).absolute().size_full())
            .child(
                div().w_full().h(px(6.)).rounded_full().bg(t.border).child(div().h_full().rounded_full().bg(if ready { t.accent } else { t.border }).w(gpui::relative(frac))),
            )
            .children(self.trim.filter(|_| dur > 0).map(|(a, b)| {
                // What a trim takes away, dimmed, and the two ends of what stays.
                let (fa, fb) = ((a as f32 / dur as f32).clamp(0., 1.), (b as f32 / dur as f32).clamp(0., 1.));
                let shade = t.bg_content.opacity(0.75);
                let end = |f: f32| div().absolute().top_0().h_full().w(px(2.)).ml(px(-1.)).rounded(px(1.)).bg(t.warning).left(gpui::relative(f));
                div()
                    .absolute()
                    .size_full()
                    .child(div().absolute().top_0().h_full().left_0().w(gpui::relative(fa)).bg(shade))
                    .child(div().absolute().top_0().h_full().left(gpui::relative(fb)).right_0().bg(shade))
                    .child(end(fa))
                    .child(end(fb))
            }))
            .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                let b = bounds.get();
                let w = f32::from(b.size.width);
                if w > 0. {
                    let f = (f32::from(ev.position.x - b.origin.x) / w).clamp(0., 1.);
                    let d = this.player.as_ref().map(|p| p.duration_ms()).unwrap_or(0);
                    this.seek((f as f64 * d as f64) as i64, cx);
                }
            }));
        let prefs = crate::meeting_prefs::get(cx);
        let silent = prefs.muted || prefs.volume == 0;
        let shown_vol = if silent { 0 } else { prefs.volume as u32 };
        let me = cx.entity();
        let volume = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(t.space_1)
            .on_scroll(cx.listener(|this, ev: &gpui::ScrollEvent, _, cx| {
                let dy = f32::from(ev.delta.pixel_delta(px(20.)).y);
                let now = { let p = crate::meeting_prefs::get(cx); if p.muted { 0 } else { p.volume as i32 } };
                if dy != 0. {
                    this.set_volume((now + if dy > 0. { 5 } else { -5 }).clamp(0, 100) as u8, cx);
                }
            }))
            .child(
                IconButton::new("pb-mute", if silent { IconName::VolumeX } else { IconName::Volume2 })
                    .tooltip(if silent { folio_i18n::tr_static!("meet-page-unmute") } else { folio_i18n::tr_static!("meet-page-mute") })
                    .disabled(!ready)
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_mute(cx))),
            )
            .child(div().w(px(88.)).child(folio_ui::forms::Slider::new("pb-volume", 0, 100, shown_vol).value_label(|v| format!("{v} %").into()).disabled(!ready).on_change(move |v, _, cx| {
                me.update(cx, |this, cx| this.set_volume(v as u8, cx));
            })));
        let speed = p.map(|p| p.speed()).unwrap_or(1.);
        let speed_label = format!("{}×", folio_i18n::decimal(speed as f64, 2).trim_end_matches('0').trim_end_matches(['.', ',']).to_string());
        // Quill's button is over the end of the bar.
        let quill = crate::quill::inline_view::hub(cx).map_or(0., |h| h.read(cx).look.button_width());
        let bar = div()
            .w_full()
            .flex_none()
            .flex()
            .items_center()
            .gap(if t.phone.is_some() { t.space_1_5 } else { t.space_4 })
            .pl(if t.phone.is_some() { t.space_3 } else { t.space_6 })
            .pr(if t.phone.is_some() { t.space_3 } else { t.space_6 }.max(px(if quill > 0. { quill + 14. } else { 0. })))
            .py(t.space_2_5)
            .border_t_1()
            .border_color(t.border_subtle)
            .bg(t.bg_content)
            .child(IconButton::new("pb-prev", IconName::SkipBack).tooltip(folio_i18n::tr_static!("meet-page-back-15")).disabled(!ready).on_click(cx.listener(|this, _, _, cx| this.skip(-15_000, cx))))
            .child(IconButton::new("pb-play", if playing { IconName::Pause } else { IconName::Play }).filled().tooltip(if playing { folio_i18n::tr_static!("meet-page-pause") } else { folio_i18n::tr_static!("meet-page-play") }).disabled(!ready).on_click(cx.listener(|this, _, _, cx| this.toggle_play(cx))))
            .child(IconButton::new("pb-next", IconName::SkipForward).tooltip(folio_i18n::tr_static!("meet-page-fwd-15")).disabled(!ready).on_click(cx.listener(|this, _, _, cx| this.skip(15_000, cx))))
            .child(div().font_family(t.mono.clone()).text_size(t.text_xs).text_color(t.text_faint).child(SharedString::from(if dur > 0 { format!("{} / {}", fmt_clock(pos), fmt_clock(dur)) } else { "--:-- / --:--".into() })))
            .child(match note {
                // Nothing to play: why, where the bar would be.
                Some(n) => div().flex_1().min_w_0().truncate().text_size(t.text_xs).text_color(t.text_muted).child(SharedString::from(n)).into_any_element(),
                None => track.into_any_element(),
            })
            .child(Button::new("pb-speed", SharedString::from(speed_label)).ghost().sm().disabled(!ready).on_click(cx.listener(|this, _, _, cx| this.cycle_speed(cx))))
            .child({
                let on = crate::meeting_prefs::get(cx).skip_silence;
                let just = self.skipped.is_some_and(|(_, at)| at.elapsed() < Duration::from_millis(1500));
                let b = IconButton::new("pb-skip-silence", IconName::ChevronsRight)
                    .selected(on)
                    .tooltip(if on { folio_i18n::tr_static!("meet-page-skip-on") } else { folio_i18n::tr_static!("meet-page-skip") })
                    .disabled(!ready || self.segments().iter().all(|s| s.start_ms.is_none()))
                    .on_click(cx.listener(|this, _, _, cx| {
                        crate::meeting_prefs::update(cx, |p| p.skip_silence = !p.skip_silence);
                        cx.notify();
                    }));
                let still = t.reduce_motion;
                // A bubble over the button, so the bar does not move when it shows.
                div().relative().child(b).children((on && just).then(|| {
                    div()
                        .absolute()
                        .bottom(px(38.))
                        .right(px(-30.))
                        .px(t.space_2)
                        .py(t.space_1)
                        .rounded(t.radius_md)
                        .border_1()
                        .border_color(t.accent_border)
                        .bg(t.surface_raised)
                        .shadow_md()
                        .text_size(t.text_xs)
                        .text_color(t.accent_text)
                        .whitespace_nowrap()
                        .child(folio_i18n::tr_static!("meet-page-skipped"))
                        .with_animation("skip-note", gpui::Animation::new(t.motion_base).with_easing(gpui::ease_out_quint()), move |d, v| if still { d } else { d.opacity(v) })
                }))
            })
            // (a phone has its own keys for it)
            .children(t.phone.is_none().then_some(volume));
        let Some((a, b)) = self.trim.filter(|_| ready) else { return bar.into_any_element() };
        let keep = b - a;
        let whole = a <= 0 && b >= dur;
        let still = t.reduce_motion;
        let end = |id: &'static str, label: &'static str, at: i64, is_end: bool| {
            div()
                .flex()
                .items_center()
                .gap(t.space_1_5)
                .child(div().text_size(t.text_xs).text_color(t.text_muted).child(label))
                .child(div().font_family(t.mono.clone()).text_size(t.text_sm).text_color(t.text_strong).child(SharedString::from(fmt_clock(at))))
                .child(Button::new(id, folio_i18n::tr_static!("meet-page-here")).ghost().sm().tooltip(if is_end { folio_i18n::tr_static!("meet-page-trim-end-hint") } else { folio_i18n::tr_static!("meet-page-trim-start-hint") }).on_click(cx.listener(move |this, _, _, cx| this.trim_here(is_end, cx))))
        };
        let panel = div()
            .w_full()
            .flex_none()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(t.space_4)
            .px(t.space_6)
            .py(t.space_2)
            .border_t_1()
            .border_color(t.warning_border)
            .bg(t.warning_soft)
            .child(div().flex().items_center().gap(t.space_2).child(Icon::new(IconName::Scissors).size(t.icon_sm).color(t.warning)).child(div().text_size(t.text_sm).text_color(t.text_strong).child(folio_i18n::tr_static!("meet-page-trim-title"))))
            .child(end("trim-from", folio_i18n::tr_static!("meet-page-from"), a, false))
            .child(end("trim-to", folio_i18n::tr_static!("meet-page-to"), b, true))
            .child(div().text_size(t.text_xs).text_color(t.text_secondary).child(SharedString::from(folio_i18n::tr!("meet-page-keep", keep = fmt_clock(keep), dur = fmt_clock(dur)))))
            .child(div().flex_1().min_w(px(160.)).text_size(t.text_xs).text_color(t.text_faint).child(folio_i18n::tr_static!("meet-page-trim-warn")))
            .child(Button::new("trim-cancel", folio_i18n::tr_static!("meet-page-cancel")).ghost().sm().on_click(cx.listener(|this, _, _, cx| {
                this.trim = None;
                cx.notify();
            })))
            .child(Button::new("trim-go", folio_i18n::tr_static!("meet-page-trim")).primary().sm().icon(IconName::Scissors).disabled(keep < 1_000 || whole).on_click(cx.listener(|this, _, _, cx| this.apply_trim(cx))))
            .with_animation("trim-in", gpui::Animation::new(t.motion_base).with_easing(gpui::ease_out_quint()), move |d, v| if still { d } else { d.opacity(v) });
        div().w_full().flex_none().flex().flex_col().child(panel).child(bar).into_any_element()
    }

    fn processing_view(&self, t: &folio_ui::Tokens, l: &Live) -> AnyElement {
        let mut steps = div().flex().flex_col().gap(t.space_5);
        for (i, s) in l.steps.iter().enumerate() {
            let title = match s.step {
                crate::engine::Step::Transcribe => folio_i18n::tr_static!("meet-page-step-transcribe"),
                crate::engine::Step::Speakers => folio_i18n::tr_static!("meet-page-step-speakers"),
                crate::engine::Step::Voices => folio_i18n::tr_static!("meet-page-step-voices"),
                crate::engine::Step::Summary => folio_i18n::tr_static!("meet-page-step-summary"),
            };
            let quill = s.step == crate::engine::Step::Summary;
            let voices = s.step == crate::engine::Step::Voices;
            // recognition off: the step is inert (no spinner, no bar), like Quill without a model
            let off = voices && !l.recognise;
            let detail = if quill {
                match (&self.quill.configured, &self.quill.cloud) {
                    (false, _) => folio_i18n::tr_static!("meet-page-sum-setup").to_string(),
                    (true, _) if self.quill.summary_off => format!("{}.", crate::quill::meeting::task_off()),
                    (true, Some(c)) => folio_i18n::tr!("meet-page-sum-send", to = c.as_str()),
                    (true, None) => folio_i18n::tr_static!("meet-page-sum-local").to_string(),
                }
            } else if voices && l.voices == crate::meeting_live::VoicesStep::None {
                // nothing to compare: say why instead of a bare «hecho»
                match (s.done, l.recognise) {
                    (_, false) => folio_i18n::tr_static!("meet-page-voices-sum-off").to_string(),
                    (false, true) => folio_i18n::tr_static!("meet-page-voices-after").to_string(),
                    (true, true) => folio_i18n::tr_static!("meet-page-voices-none").to_string(),
                }
            } else if voices && s.done {
                s.detail.clone()
            } else if s.done {
                if s.detail.is_empty() { folio_i18n::tr!("meet-page-done") } else { folio_i18n::tr!("meet-page-done-detail", detail = s.detail.as_str()) }
            } else {
                s.detail.clone()
            };
            let icon: AnyElement = if off {
                div().size(px(24.)).rounded_full().border_1().border_color(t.border).flex().items_center().justify_center().child(Icon::new(IconName::Activity).size(t.icon_sm).color(t.text_faint)).into_any_element()
            } else if s.done {
                div().size(px(24.)).rounded_full().bg(t.accent_soft).flex().items_center().justify_center().child(Icon::new(IconName::Check).size(t.icon_sm).color(t.accent)).into_any_element()
            } else if quill {
                div().size(px(24.)).rounded_full().border_1().border_color(t.border).flex().items_center().justify_center().child(Icon::new(IconName::Sparkles).size(t.icon_sm).color(t.text_faint)).into_any_element()
            } else {
                div().size(px(24.)).rounded_full().border_1().border_color(t.accent_border).flex().items_center().justify_center().child(Icon::new(IconName::LoaderCircle).size(t.icon_sm).color(t.accent)).into_any_element()
            };
            steps = steps.child(
                div()
                    .flex()
                    .gap(t.space_3)
                    .child(icon)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(t.space_1)
                            .child(div().font_weight(gpui::FontWeight::SEMIBOLD).text_color(if quill || off { t.text_muted } else { t.text_strong }).child(title))
                            .child(div().text_size(t.text_sm).text_color(t.text_muted).child(SharedString::from(detail)))
                            .children(voices.then(|| self.voices_step_names(t, l)).flatten())
                            .children((voices && !s.done && l.voices != crate::meeting_live::VoicesStep::None).then(|| div().text_size(t.text_xs).text_color(t.text_faint).child(crate::voices::text::processing())))
                            .children((!quill && !off).then(|| ProgressBar::new(if s.done { 1. } else { s.fraction.unwrap_or(0.) }).tone(Tone::Accent).animated(("meet-step", i)))),
                    ),
            );
        }
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w_full()
                    .max_w(px(520.))
                    .m(t.space_4)
                    .flex()
                    .flex_col()
                    .gap(t.space_5)
                    .p(t.space_6)
                    .rounded(t.radius_lg)
                    .border_1()
                    .border_color(t.border)
                    .bg(t.surface)
                    .child(div().font_family(t.serif.clone()).text_size(t.text_h2).text_color(t.text_strong).child(folio_i18n::tr_static!("meet-page-finishing")))
                    .child(div().text_color(t.text_muted).child(folio_i18n::tr_static!("meet-page-finishing-body")))
                    .child(steps)
                    .child(
                        div()
                            .flex()
                            .items_start()
                            .gap(t.space_2)
                            .text_size(t.text_sm)
                            .text_color(t.text_faint)
                            .child(Icon::new(IconName::ShieldCheck).size(t.icon_sm).color(t.text_faint))
                            .child(div().flex_1().min_w_0().child(folio_i18n::tr_static!("meet-page-finishing-close"))),
                    ),
            )
            .into_any_element()
    }

    /// Live controls over the transcript while recording (the tab-strip bar has the same ones).
    /// The warning about the recording, if any (talking muted, no system audio).
    fn live_alert(&self, t: &folio_ui::Tokens, l: &Live, cx: &mut Context<Self>) -> Option<AnyElement> {
        use crate::meeting_live::Alert;
        // the disk has the engine's own card on the page, with its figures
        let a = l.alert().filter(|a| *a != Alert::DiskLow)?;
        let action: Option<crate::meetings_ui::Click> =
            (a == Alert::TalkingMuted).then(|| Box::new(cx.listener(|_, _, _, cx| cx.emit(MeetingEvent::Live(LiveCmd::Mute { mic: true, on: false })))) as crate::meetings_ui::Click);
        Some(crate::meetings_ui::live_alert(t, "lv-alert", a, false, action, Box::new(cx.listener(move |_, _, _, cx| cx.emit(MeetingEvent::Live(LiveCmd::Dismiss(a)))))))
    }

    /// The "nota con hora" field while recording, with the last note written.
    fn live_note(&self, t: &folio_ui::Tokens, l: &Live) -> AnyElement {
        let last = l.bookmarks.iter().rev().find(|b| !b.label.is_empty());
        div()
            .flex()
            .items_center()
            .gap(t.space_3)
            .child(div().w(px(420.)).map(|d| if t.phone.is_some() { d.max_w_full() } else { d.flex_none() }).child(self.note_field.clone()))
            .children(last.map(|b| {
                div()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(t.space_1_5)
                    .text_size(t.text_xs)
                    .text_color(t.text_muted)
                    .child(Icon::new(IconName::Check).size(t.icon_xs).color(t.success))
                    .child(div().font_family(t.mono.clone()).child(SharedString::from(fmt_clock(b.at_ms))))
                    .child(div().truncate().child(SharedString::from(b.label.clone())))
            }))
            .into_any_element()
    }

    fn live_strip(&self, t: &folio_ui::Tokens, l: &Live, cx: &mut Context<Self>) -> AnyElement {
        let paused = l.phase == Phase::Paused;
        let track = |mic: bool, cx: &mut Context<Self>| {
            let (level, muted) = if mic { (l.mic, l.mic_muted) } else { (l.system, l.system_muted) };
            crate::meetings_ui::track_toggle(t, if mic { "lv-mute-mic" } else { "lv-mute-sys" }, mic, if paused { 0. } else { level }, muted, false, false)
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(MeetingEvent::Live(LiveCmd::Mute { mic, on: !muted }))))
        };
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(t.space_3)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .child(div().font_family(t.mono.clone()).text_size(t.text_lg).text_color(if paused { t.text_muted } else { t.danger_text }).child(SharedString::from(fmt_clock(l.elapsed_ms))))
                    .children(paused.then(|| crate::meetings_ui::paused_badge(t))),
            )
            .when(l.mic_on, |d| d.child(track(true, cx)))
            .when(l.system_on, |d| d.child(track(false, cx)))
            .child(
                Button::new("lv-pause", if paused { folio_i18n::tr_static!("meet-page-resume") } else { folio_i18n::tr_static!("meet-page-pause") })
                    .outline()
                    .sm()
                    .icon(if paused { IconName::Play } else { IconName::Pause })
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(MeetingEvent::Live(if paused { LiveCmd::Resume } else { LiveCmd::Pause })))),
            )
            .child(div().relative().child(Button::new("lv-mark", folio_i18n::tr_static!("meet-page-marker")).outline().sm().icon(IconName::Pin).on_click(cx.listener(|this, _, _, cx| {
                this.pop = if this.pop == Pop::BookmarkKind { Pop::None } else { Pop::BookmarkKind };
                cx.notify();
            }))).children((self.pop == Pop::BookmarkKind).then(|| {
                let mut p = self.popover(t, "pop-mark", 170.);
                for k in BookmarkType::ALL {
                    p = p.child(self.menu_item(t, SharedString::from(format!("mk-{}", k.stored())), k.label(), Some(IconName::Pin), move |this, cx| {
                        this.pop = Pop::None;
                        cx.emit(MeetingEvent::Live(LiveCmd::Bookmark(k)));
                        cx.notify();
                    }, cx));
                }
                gpui::deferred(p).with_priority(2).into_any_element()
            })))
            .child(Button::new("lv-stop", folio_i18n::tr_static!("meet-page-stop")).danger().sm().icon(IconName::Square).on_click(cx.listener(|_, _, _, cx| cx.emit(MeetingEvent::Live(LiveCmd::Stop)))))
            .into_any_element()
    }
}

impl Render for MeetingPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        if self.want_title_edit && self.meeting.is_some() && !self.page_id.is_empty() && self.live.as_ref().is_none_or(|l| !l.is_active()) {
            self.want_title_edit = false;
            self.start_title_edit(window, cx);
        }
        let _ = mix;
        if self.page_id.is_empty() {
            return div().size_full().into_any_element();
        }
        // Below this width the two columns cannot both be readable: one at a time, picked with a switch.
        let narrow = self.width.get() > 0. && self.width.get() < 820.;
        let live = self.live.clone();
        let notice = self.notice.as_ref().filter(|(_, until)| *until > Instant::now()).map(|(s, _)| s.clone());
        let main: AnyElement = match &live {
            Some(l) if l.phase == Phase::Processing && l.far.is_none() => self.processing_view(&t, l),
            Some(l) if l.is_active() => {
                let left: AnyElement = match &self.editor {
                    Some(e) => div().flex_1().min_w_0().h_full().flex().flex_col().child(
                        div().px(t.space_6).pt(t.space_3).pb(t.space_1).flex().flex_col().gap(t.space_2).child(self.live_strip(&t, l, cx)).children(self.live_alert(&t, l, cx)).child(self.live_note(&t, l)).children(l.problems.iter().map(|p| crate::meetings_ui::problem_card(&t, "live-problem", p, vec![]))),
                    ).child(div().flex_1().min_h_0().flex().flex_col().child(e.clone())).into_any_element(),
                    None => div().flex_1().into_any_element(),
                };
                self.columns(&t, narrow, left, cx)
            }
            _ => {
                let mut left = div()
                    .id("meeting-left")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(
                        div()
                            .w_full()
                            .max_w(t.content_max_width + t.space_10)
                            .mx_auto()
                            .flex()
                            .flex_col()
                            .px(if narrow { t.space_4 } else { t.space_8 })
                            .pt(t.space_6)
                            .pb(t.space_10)
                            .child(self.header(&t, cx))
                            .children(self.elsewhere().map(|phone| {
                                div().mt(t.space_6).w_full().flex().items_start().gap(t.space_3).p(t.space_3_5).rounded(t.radius_lg).border_1().border_color(t.border_subtle).bg(t.accent_soft)
                                    .child(Icon::new(IconName::Mic).size(t.icon_md).color(t.accent_text))
                                    .child(
                                        div().flex_1().min_w_0().flex().flex_col().gap(t.space_1).text_size(t.text_sm).text_color(t.text_secondary)
                                            .child(div().font_weight(gpui::FontWeight::SEMIBOLD).text_color(t.text_strong).child(if phone { folio_i18n::tr_static!("meet-page-phone") } else { folio_i18n::tr_static!("meet-page-elsewhere") }))
                                            .child(folio_i18n::tr_static!("meet-page-elsewhere-body")),
                                    )
                            }))
                            .children(self.interrupted().then(|| {
                                div().mt(t.space_6).w_full().flex().items_start().gap(t.space_3).p(t.space_3_5).rounded(t.radius_lg).border_1().border_color(t.warning_border).bg(t.warning_soft)
                                    .child(Icon::new(IconName::TriangleAlert).size(t.icon_md).color(t.warning))
                                    .child(
                                        div().flex_1().min_w_0().flex().flex_col().gap(t.space_1).text_size(t.text_sm).text_color(t.text_secondary)
                                            .child(div().font_weight(gpui::FontWeight::SEMIBOLD).text_color(t.text_strong).child(folio_i18n::tr_static!("meet-page-interrupted")))
                                            .child(folio_i18n::tr_static!("meet-page-interrupted-body")),
                                    )
                            }))
                            .children(if self.interrupted() || self.elsewhere().is_some() { Vec::new() } else { self.summary_sections(&t, cx) })
                            .child(self.section_title(&t, folio_i18n::tr_static!("meet-page-ask-section"), None, None))
                            .child(self.ask_card(&t, cx)),
                    );
                if self.meeting.is_none() {
                    left = left.child(div().p(t.space_6).text_color(t.text_faint).child(folio_i18n::tr_static!("meet-page-no-note")));
                }
                self.columns(&t, narrow, left.into_any_element(), cx)
            }
        };
        let show_playback = !live.as_ref().is_some_and(|l| l.phase == Phase::Processing || l.is_active());
        let probe = self.width.clone();
        let root = div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .child(gpui::canvas(
                move |b, window, _| {
                    let w = f32::from(b.size.width);
                    if (probe.get() - w).abs() > 0.5 {
                        probe.set(w);
                        window.refresh();
                    }
                },
                |_, _, _, _| {},
            ).absolute().size_full())
            .child(div().flex_1().min_h_0().child(main));
        let root = if show_playback { root.child(self.playback_bar(&t, cx)) } else { root };
        root.children(notice.map(|n| {
            div().absolute().bottom(px(64.)).left_0().right_0().flex().justify_center().child(
                slide_in(
                    div().px(t.space_4).py(t.space_2).rounded(t.radius_full).bg(t.surface_raised).border_1().border_color(t.border).text_size(t.text_sm).text_color(t.text_strong).child(n),
                    SharedString::from("meeting-notice"),
                    &t,
                    Edge::Bottom,
                    t.space_2,
                    t.motion_base,
                ),
            )
        }))
        .into_any_element()
    }
}


/// Whether the voices of the system track will be told apart when this recording stops (the switch is
/// on and its models are here). The fake engine says yes so the notice can be seen in tests.
fn speakers_after_stop(cx: &gpui::App) -> bool {
    use folio_meeting::models::SPEAKER_MODELS;
    crate::engine::fake_enabled()
        || (crate::meeting_prefs::get(cx).speakers && SPEAKER_MODELS.iter().all(|m| crate::meeting_models::state(m) == crate::meeting_models::ModelState::Ready))
}

#[cfg(test)]
mod tests {
    /// With `FOLIO_SEED_DIR=<dir>` and `FOLIO_SEED_MINUTES=<n>` set, makes a test notebook holding one
    /// meeting whose audio is a quiet synthetic sine sweep of `n` minutes (16 kHz mono 16-bit); with
    /// `FOLIO_SEED_ENCRYPTED=1` the notebook is encrypted (password `Prueba-Alfa-2026`). For driving the
    /// app by hand and measuring playback. Does nothing otherwise.
    #[test]
    fn seed_meeting_notebook() {
        let (Ok(dir), Ok(min)) = (std::env::var("FOLIO_SEED_DIR"), std::env::var("FOLIO_SEED_MINUTES")) else { return };
        let minutes: f64 = min.parse().unwrap();
        let dir = std::path::PathBuf::from(dir);
        folio_store::fs::create_dir_all(&dir).unwrap();
        let wav = dir.join("sweep.wav");
        let total = (minutes * 60.0 * 16_000.0) as u64;
        let mut w = folio_meeting::wav::WavWriter::create(&wav, 1, 16_000).unwrap();
        let mut buf = Vec::with_capacity(16_000);
        let mut phase = 0f64;
        for i in 0..total {
            let f = 200.0 + 600.0 * ((i as f64 / 16_000.0 / 20.0).sin() * 0.5 + 0.5); // slow sweep 200-800 Hz
            phase += std::f64::consts::TAU * f / 16_000.0;
            buf.push((phase.sin() * 0.05 * 32767.0) as i16);
            if buf.len() == 16_000 {
                w.write(&buf).unwrap();
                buf.clear();
            }
        }
        w.write(&buf).unwrap();
        w.finish().unwrap();
        let enc = std::env::var("FOLIO_SEED_ENCRYPTED").as_deref() == Ok("1");
        let opts = || folio_store::StoreOptions { synchronous: folio_store::Synchronous::Normal, actor: "folio-app".into(), cache_kib: 16 * 1024, ..Default::default() };
        let made = crate::opener::create_notebook_with(&dir, "Reuniones", "leaf", enc.then(|| ("Prueba-Alfa-2026", folio_store::KdfParams::insecure_fast_for_tests())), false).unwrap();
        let mut st = crate::keys::open_store(&made.info.db, opts()).unwrap();
        let pid = st.page_tree().unwrap()[0].meta.id.clone();
        let (stored, _) = crate::attach::add_any_file(&mut st, &wav).unwrap();
        let dur_ms = (minutes * 60_000.0) as i64;
        // 44 turns by three speakers, some long enough to wrap, and a long model name: the header and the
        // playhead highlight have something to be tested with.
        let who = ["Hablante 1", "Hablante 2", "Tú"];
        let say = |i: usize| match i % 4 {
            0 => format!("Linea {i} de la reunion de prueba."),
            1 => format!("Linea {i}: una intervencion mas larga, para que la linea de la transcripcion ocupe varias lineas y se pueda ver como se reparte el espacio."),
            2 => format!("Linea {i}, corta."),
            _ => format!("Linea {i}: y ahora algo intermedio que cabe en dos lineas de la columna."),
        };
        let segs: Vec<serde_json::Value> = (0..44).map(|i| serde_json::json!({"startMs": dur_ms * i as i64 / 44, "speaker": who[i % 3], "text": say(i)})).collect();
        let text = (0..44).map(|i| format!("{}: {}", who[i % 3], say(i))).collect::<Vec<_>>().join("\n");
        let mut extra = serde_json::Map::new();
        extra.insert("url".into(), stored.path.clone().into());
        extra.insert("meetingNoteTitle".into(), "Reunion sintetica".into());
        extra.insert("meetingNoteSegments".into(), segs.into());
        extra.insert("meetingNoteDurationMs".into(), dur_ms.into());
        extra.insert("meetingNoteModel".into(), "Whisper Large v3 Turbo".into());
        extra.insert("meetingNoteStartedAtMs".into(), 1_700_000_000_000i64.into());
        let b = folio_core::Block { id: String::new(), kind: "meeting_note".into(), text, depth: 0, checked: None, extra };
        st.insert_block(&pid, None, None, &b).unwrap();
        st.checkpoint().unwrap();
        drop(st);
        crate::keys::forget(&made.info.db);
        folio_store::fs::remove_file(&wav).unwrap();
    }
}
