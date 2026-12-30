//! Glue between the app and the Meetings screens: loading the hub, opening a meeting, the pre-flight
//! sheet, the recording session driven by a [`MeetingEngine`] (bar in the tab strip, dot on the nav row,
//! processing, crash recovery), writing meeting blocks through the normal writer path, and the floating
//! window. The screens themselves (`meetings_hub.rs`, `meeting_page.rs`) only show data.

use web_time::Duration;

use folio_core::Block;
use folio_store::BlockPatch;
use folio_ui::motion::{Edge, fade_in, leave, replay_id, slide_in};
use folio_ui::prelude::*;
use folio_ui::tokens;
use gpui::AnimationExt as _;
use gpui::{
    AnyElement, AnyWindowHandle, Context, Entity, InteractiveElement, IntoElement, MouseButton, ParentElement, ScrollHandle, SharedString, Styled, Subscription, Task,
    WindowHandle, deferred, div, prelude::*, px,
};

use crate::app::{Dest, FolioApp, OpenAfter};
use crate::clock::Clock;
use crate::edit::BlockOp;
use crate::engine::{EngineError, EngineStatus, MeetingEngine, Recoverable, StartConfig, engine_for_run};
use crate::field::{FieldEvent, TextField};
use crate::textarea::TextArea;
use crate::meeting::{self, BookmarkType, Meeting};
use crate::meeting_live::{Live, Phase};
use crate::meeting_page::{LiveCmd, MeetingEvent, MeetingPage, NoAudio};
use crate::meeting_popup::PopupView;
use crate::meetings_hub::{Entry, HubEvent, LiveInfo, MeetingsHub};
use crate::meetings_ui::{level_bars, problem_card, text_action};
use crate::opener::open_reader;
use crate::screens::MainView;

gpui::actions!(folio_meetings, [AddMeetingBookmark]);

/// Title of the folder page new meetings are created in.
/// The Spanish name of the folder page (what notebooks made in Spanish have); see [`meetings_folder_name`].
pub const MEETINGS_FOLDER: &str = "Reuniones";

/// The folder page's name in the interface language (what a new one is called).
pub fn meetings_folder_name() -> String {
    folio_i18n::tr!("meet-glue-folder")
}

/// The pre-flight sheet state ("Nueva reunión").
pub struct Sheet {
    pub mic: bool,
    pub system: bool,
    pub live: bool,
    pub status: EngineStatus,
    pub error: Option<EngineError>,
    /// The list open in the sheet: the microphones, the outputs or the languages.
    pub picker: Option<Pick>,
    /// The input levels (mic, system) measured before recording; `None` until the first measurement.
    pub levels: Option<(f32, f32)>,
    /// A list that was just closed, drawn until its leave animation ends.
    pub leaving: Option<(Pick, web_time::Instant)>,
    /// Counts every open/close of a list, so the entry and exit animations replay.
    pub pick_epoch: usize,
    /// The existing page the meeting is attached to (id, title); `None` makes a new page in "Reuniones".
    pub page: Option<(String, String)>,
    /// The pages of the notebook (read when the sheet opens); `None` until read.
    pub pages: Option<Vec<PagePick>>,
    /// The highlighted row of the page list (0 is "new page").
    pub page_hi: usize,
    /// The calendar event the meeting is for (opened from the calendar): the new page gets its note, and
    /// the meeting keeps the event's id and provider.
    pub event: Option<crate::cal_meet::EventRef>,
    /// The prepared note of that event (page, `meeting_note` block): recording goes into its block while
    /// that page stays chosen.
    pub block: Option<(String, String)>,
}

/// Where a recording is stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// A new page in "Reuniones".
    NewPage,
    /// A `meeting_note` block added at the end of this page.
    Append(String),
    /// This page's existing (prepared, not yet recorded) `meeting_note` block.
    Existing { page: String, block: String },
}

/// A page the meeting can be attached to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PagePick {
    pub id: String,
    pub title: String,
    pub edited_ms: Option<i64>,
    /// It already holds a meeting (the first `meeting_note` block of a page is "the" meeting): not selectable.
    pub has_meeting: bool,
}

/// The pages whose title contains `query` (case and accents ignored): the selectable ones first, newest
/// edit first, then the ones that already hold a meeting.
pub fn filter_pages<'a>(pages: &'a [PagePick], query: &str) -> Vec<&'a PagePick> {
    let q = crate::graph_model::fold(query.trim());
    let mut v: Vec<&PagePick> = pages.iter().filter(|p| q.is_empty() || crate::graph_model::fold(&p.title).contains(&q)).collect();
    v.sort_by_key(|p| (p.has_meeting, std::cmp::Reverse(p.edited_ms.unwrap_or(i64::MIN))));
    v
}

/// The next selectable row from `cur` going `down` or up (stays when there is none); `ok[i]` is whether row i can be chosen.
pub fn step_row(ok: &[bool], cur: usize, down: bool) -> usize {
    let n = ok.len();
    let mut i = cur;
    loop {
        i = if down { i + 1 } else if i == 0 { return cur } else { i - 1 };
        if i >= n {
            return cur;
        }
        if ok[i] {
            return i;
        }
    }
}

/// Why "Empezar a grabar" cannot be used yet, when the sheet itself is to blame: nothing is switched on.
pub fn sources_hint(mic: bool, system: bool) -> Option<&'static str> {
    (!mic && !system).then_some(folio_i18n::tr_static!("meet-glue-pick-source"))
}

/// "Empezar a grabar" can be pressed: the engine is there, its model is on disk and a source is on.
pub fn start_enabled(installed: bool, model_ready: bool, mic: bool, system: bool) -> bool {
    installed && model_ready && sources_hint(mic, system).is_none()
}

/// A choice made in the pre-flight sheet from a list that opens in place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    Mic,
    System,
    Language,
    Page,
}

/// The transcription languages of the sheet: stored code and the name of each in itself.
pub(crate) fn sheet_langs() -> Vec<(&'static str, String)> {
    std::iter::once(("auto", folio_i18n::tr!("meet-lang-auto"))).chain(folio_i18n::Lang::ALL.iter().map(|l| (l.code(), l.native_name().to_string()))).collect()
}

/// A delete: the meeting's audio only, or the whole meeting (the page to the
/// trash when it holds nothing else, else the block, with a version kept in the page's history first).
#[derive(Clone, Debug)]
pub struct MeetDelete {
    page_id: String,
    block: Block,
    /// Its neighbours in the page, to put it back.
    prev: Option<String>,
    next: Option<String>,
    title: String,
    audio_only: bool,
    whole_page: bool,
}

pub struct Meet {
    pub hub: Entity<MeetingsHub>,
    pub page: Entity<MeetingPage>,
    engine: Box<dyn MeetingEngine>,
    pub live: Option<Live>,
    pub sheet: Option<Sheet>,
    pub sheet_title: Entity<TextArea>,
    /// The search field of the page list.
    sheet_search: Entity<TextField>,
    sheet_page_scroll: ScrollHandle,
    status: EngineStatus,
    poll: Option<Task<()>>,
    load: Option<Task<()>>,
    /// Refreshes the sheet (devices, model download) while it is open.
    sheet_tick: Option<Task<()>>,
    /// The playback audio being read for the meeting page.
    audio_load: Option<Task<()>>,
    popup: Option<WindowHandle<PopupView>>,
    popup_auto: bool,
    /// The toast confirming the last bookmark (dismissed when another one is made).
    mark_toast: Option<u64>,
    /// Pages being renamed in the editor whose meeting follows: the title before the burst, and the burst.
    retitle: std::collections::HashMap<String, (String, u64)>,
    retitle_epoch: u64,
    popup_opening: bool,
    main_window: Option<AnyWindowHandle>,
    hooked: bool,
    recoverable: Vec<Recoverable>,
    /// The one Quill Cloud is hearing.
    pub(crate) hearing: Option<crate::meet_far::Hearing>,
    /// Problems shown as cards on the hub (dismissable).
    problems: Vec<EngineError>,
    /// The last meeting block opened, so the hub can refresh it after an edit.
    _subs: Vec<Subscription>,
}

impl Meet {
    pub fn new(editor: Entity<crate::page::PageView>, cx: &mut Context<FolioApp>) -> Self {
        let hub = cx.new(MeetingsHub::new);
        let page = cx.new(MeetingPage::new);
        page.update(cx, |p, _| p.set_editor(editor));
        let sheet_title = cx.new(|cx| TextArea::new("sheet-title", &folio_i18n::tr!("meet-glue-title-placeholder"), cx).max_chars(120));
        let sheet_search = cx.new(|cx| TextField::plain("sheet-page-search", &folio_i18n::tr!("meet-glue-page-search"), cx).max_chars(120));
        let subs = vec![
            cx.subscribe(&hub, |this, _, ev: &HubEvent, cx| this.meet_hub_event(ev, cx)),
            cx.subscribe(&page, |this, _, ev: &MeetingEvent, cx| this.meet_page_event(ev, cx)),
            cx.subscribe(&sheet_title, |this, _, ev: &FieldEvent, cx| match ev {
                // Enter with a list open only closes it
                FieldEvent::Submit if this.meet.sheet.as_ref().is_some_and(|s| s.picker.is_some()) => this.meet_set_picker(None, cx),
                FieldEvent::Submit => this.meet_start(cx),
                FieldEvent::Escape => this.meet_sheet_escape(cx),
                FieldEvent::Changed => {}
            }),
            cx.subscribe(&sheet_search, |this, _, ev: &FieldEvent, cx| match ev {
                FieldEvent::Changed => this.meet_page_reset_hi(cx),
                FieldEvent::Submit => {
                    let hi = this.meet.sheet.as_ref().map_or(0, |s| s.page_hi);
                    this.meet_choose_page(hi, cx);
                }
                FieldEvent::Escape => this.meet_sheet_escape(cx),
            }),
        ];
        // The data folder (where meetings.json is) holds the models and the recordings in progress.
        let data_dir = crate::meeting_prefs::dir(cx).or_else(|| crate::paths::data_dir().ok());
        let mut engine = engine_for_run(data_dir.as_deref());
        engine.set_choice(crate::meeting_prefs::choice(cx));
        // The worker process starts on first use (the sheet, Settings), not with Folio.
        let status = if engine.name() == "worker" { EngineStatus { installed: true, problems: Vec::new(), ..EngineStatus::not_installed() } } else { engine.status() };
        let recoverable = engine.recoverable();
        hub.update(cx, |h, cx| h.set_engine_ready(status.installed, cx));
        Self {
            hub,
            page,
            engine,
            live: None,
            sheet: None,
            sheet_title,
            sheet_search,
            sheet_page_scroll: ScrollHandle::new(),
            status,
            poll: None,
            load: None,
            sheet_tick: None,
            audio_load: None,
            popup: None,
            popup_auto: false,
            mark_toast: None,
            retitle: std::collections::HashMap::new(),
            retitle_epoch: 0,
            popup_opening: false,
            main_window: None,
            hooked: false,
            recoverable,
            hearing: None,
            problems: Vec::new(),
            _subs: subs,
        }
    }

    pub(crate) fn sessions(&self) -> Option<std::path::PathBuf> {
        self.engine.sessions()
    }

    /// A recording left to finish.
    pub(crate) fn keep(&mut self, r: Recoverable) {
        self.recoverable.retain(|x| x.session_id != r.session_id);
        self.recoverable.push(r);
    }

    /// The engine finishes one it kept.
    pub(crate) fn recover_kept(&mut self, id: &str, cx: &gpui::App) -> Result<(), EngineError> {
        self.engine.set_choice(crate::meeting_prefs::choice(cx));
        if let Err(e) = self.engine.recover(id) {
            crate::diag::warn("meetings: recovery failed", &[("session", crate::diag::text(id)), ("error", crate::diag::text(format!("{e:?}")))]);
            return Err(e);
        }
        self.recoverable.retain(|x| x.session_id != id);
        Ok(())
    }

    pub fn is_recording(&self) -> bool {
        self.live.as_ref().is_some_and(|l| l.is_active())
    }

    /// Something is recording or being processed (the nav dot and the bar).
    pub fn busy(&self) -> bool {
        self.live.as_ref().is_some_and(|l| l.is_active() || l.is_processing())
    }
}

/// A new page in the "Reuniones" folder (made when missing) with an empty `meeting_note` block and a
/// paragraph for notes: (page id, block id). Blocking: run it off the UI thread.
/// With an `event`, the page is the event's note (`cal_meet::note_blocks`) and the block keeps the event.
pub(crate) fn make_meeting_page(
    writer: &crate::writer::WriterHandle,
    db: &std::path::Path,
    title: &str,
    started: Option<i64>,
    event: Option<&crate::cal_meet::EventRef>,
) -> Result<(String, String), String> {
    let folder = meetings_folder(writer, db)?;
    let meta = writer.create_page(Some(&folder), title).recv_timeout(Duration::from_secs(20)).map_err(|e| e.to_string())??;
    if let Some(ev) = event {
        return Ok(crate::cal_meet::write_note(writer, &meta.id, title, ev, started));
    }
    let started = started.unwrap_or_else(now_ms);
    let b0 = format!("{}_b0", meta.id);
    let mut blk = meeting::new_block(b0.clone(), title, None);
    starting(&mut blk.extra, started);
    let notes = Block { id: format!("{}_{}", meta.id, crate::ids::uuid_v4()), kind: "paragraph".into(), text: String::new(), depth: 0, checked: None, extra: Default::default() };
    writer.send_ops(
        &meta.id,
        vec![
            BlockOp::Fields { id: b0.clone(), patch: BlockPatch { kind: Some("meeting_note".into()), extra: Some(blk.extra.clone()), ..Default::default() }, base: None },
            BlockOp::Insert { prev: Some(b0.clone()), next: None, block: notes },
        ],
    );
    writer.flush(Duration::from_secs(10));
    Ok((meta.id, b0))
}

/// The "Reuniones" folder page (made when missing). Blocking.
fn meetings_folder(writer: &crate::writer::WriterHandle, db: &std::path::Path) -> Result<String, String> {
    let name = meetings_folder_name();
    // notebooks made in another language keep their folder: look for every name
    let found = open_reader(db)
        .and_then(|s| {
            for n in std::iter::once(name.clone()).chain(folio_i18n::Lang::ALL.iter().map(|l| folio_i18n::tr_in(*l, "meet-glue-folder", None))) {
                if let Some(f) = s.find_root_page_by_title(&n)? {
                    return Ok(Some(f));
                }
            }
            Ok(None)
        })
        .map_err(|e| format!("{e:#}"))?;
    Ok(match found {
        Some(f) => f,
        None => writer.create_page(None, &name).recv_timeout(Duration::from_secs(20)).map_err(|e| e.to_string())??.id,
    })
}

static DEVICE: std::sync::RwLock<String> = std::sync::RwLock::new(String::new());

/// The id of this device in the notebook that is open.
pub(crate) fn this_device() -> String {
    DEVICE.read().map(|d| d.clone()).unwrap_or_default()
}

pub(crate) fn set_this_device(id: String) {
    if let Ok(mut d) = DEVICE.write() {
        *d = id;
    }
}

/// It is being recorded from `started`, on this device.
pub(crate) fn starting(extra: &mut serde_json::Map<String, serde_json::Value>, started: i64) {
    extra.insert("meetingNoteStartedAtMs".into(), started.into());
    meeting::set_recorder(extra, &this_device(), false);
}

/// Start recording into a page's existing `meeting_note` block (a note prepared from the calendar):
/// its start time is written; everything else stays. Fails when the block is gone or already recorded.
/// Blocking.
fn record_into_block(writer: &crate::writer::WriterHandle, db: &std::path::Path, page_id: &str, block_id: &str, started: i64) -> Result<(String, String), String> {
    let blocks = open_reader(db).and_then(|s| s.load_blocks(page_id)).map_err(|e| format!("{e:#}"))?;
    let Some(b) = blocks.into_iter().find(|b| b.id == block_id && b.kind == "meeting_note") else { return Err(folio_i18n::tr!("meet-glue-err-note-gone")) };
    if Meeting::from_block(&b).is_some_and(|m| crate::cal_meet::is_recorded(&m)) {
        return Err(folio_i18n::tr!("meet-glue-err-note-recorded"));
    }
    let mut extra = b.extra.clone();
    starting(&mut extra, started);
    writer.send_ops(page_id, vec![BlockOp::Fields { id: block_id.to_string(), patch: BlockPatch { extra: Some(extra), ..Default::default() }, base: Some(b.extra) }]);
    writer.flush(Duration::from_secs(10));
    Ok((page_id.to_string(), block_id.to_string()))
}

/// Attach a meeting to an existing page: an empty `meeting_note` block and a paragraph for notes are
/// added at the end of the page, which keeps everything it had: (page id, block id). Blocking.
fn append_meeting_to_page(
    writer: &crate::writer::WriterHandle,
    db: &std::path::Path,
    page_id: &str,
    title: &str,
    started: i64,
    external: Option<&meeting::External>,
) -> Result<(String, String), String> {
    let blocks = open_reader(db).and_then(|s| s.load_blocks(page_id)).map_err(|e| format!("{e:#}"))?;
    if blocks.iter().any(|b| b.kind == "meeting_note") {
        return Err(folio_i18n::tr!("meet-glue-err-page-has-meeting"));
    }
    let b0 = format!("{page_id}_{}", crate::ids::uuid_v4());
    let mut blk = meeting::new_block(b0.clone(), title, external);
    starting(&mut blk.extra, started);
    let notes = Block { id: format!("{page_id}_{}", crate::ids::uuid_v4()), kind: "paragraph".into(), text: String::new(), depth: 0, checked: None, extra: Default::default() };
    writer.send_ops(
        page_id,
        vec![
            BlockOp::Insert { prev: blocks.last().map(|b| b.id.clone()), next: None, block: blk },
            BlockOp::Insert { prev: Some(b0.clone()), next: None, block: notes },
        ],
    );
    writer.flush(Duration::from_secs(10));
    Ok((page_id.to_string(), b0))
}

fn now_ms() -> i64 {
    web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// Whether the recording a meeting points at (`url`) is on this device. A synced notebook has the meetings
/// of all its devices, each recording only where it was made: what deletes audio by itself must not touch
/// the others, or they would lose the recording they keep.
pub(crate) fn audio_here(s: &folio_store::Store, url: &str) -> bool {
    crate::attach::resolve_hash(s, &crate::image::classify(url)).is_ok_and(|h| matches!(s.attachment_info(&h), Ok(Some(_))))
}

impl FolioApp {
    // -- screens -------------------------------------------------------------------------------

    /// The "Reuniones" row of the sidebar.
    pub(crate) fn show_meetings(&mut self, cx: &mut Context<Self>) {
        self.page.update(cx, |p, cx| p.end_editing(None, cx));
        self.show_main(MainView::Meetings, cx);
        self.meet_load(cx);
    }

    /// Read every meeting of the notebook off the UI thread.
    pub(crate) fn meet_load(&mut self, cx: &mut Context<Self>) {
        let hub = self.meet.hub.clone();
        let Some(db) = self.db.clone() else {
            // No notebook yet (locked, or still opening after a switch): the screen stays up while the hub
            // says "Buscando…", and nothing else calls us again once the notebook is there. Wait for it.
            self.meet.load = Some(cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_millis(150)).await;
                    let done = this
                        .update(cx, |this, cx| {
                            if !matches!(this.screens.main, MainView::Meetings) {
                                return true;
                            }
                            if this.db.is_some() {
                                this.meet_load(cx);
                                return true;
                            }
                            false
                        })
                        .unwrap_or(true);
                    if done {
                        break;
                    }
                }
            }));
            return;
        };
        self.meet.load = Some(cx.spawn(async move |this, cx| {
            let db2 = db.clone();
            // Retention: the audio of meetings older than the rule is deleted (the transcript stays).
            let Ok(keep) = this.update(cx, |_, cx| crate::meeting_prefs::get(cx).retention.keep_days()) else { return };
            let now = now_ms();
            let rows = cx
                .background_spawn(async move {
                    let s = open_reader(&db2)?;
                    let rows = s.meeting_blocks()?;
                    let expired = |r: &folio_store::MeetingRow| {
                        let m = Meeting::from_block(&r.block)?;
                        (meeting::audio_expired(m.started_at_ms.or(r.page_created_ms), keep, now) && audio_here(&s, m.audio.as_deref()?)).then(|| (r.page_id.clone(), r.block.clone()))
                    };
                    let doomed: Vec<_> = rows.iter().filter_map(expired).collect();
                    anyhow::Ok((rows, doomed))
                })
                .await
                .map_err(|e| format!("{e:#}"));
            this.update(cx, |this, cx| {
                if this.db.as_ref() != Some(&db) {
                    return;
                }
                match rows {
                    Ok((rows, doomed)) => {
                        let entries: Vec<Entry> = rows.into_iter().filter_map(Entry::from_row).collect();
                        let synced = this.cloud.read(cx).syncs_open();
                        hub.update(cx, |h, cx| h.set_entries(entries, synced, Clock::now(), cx));
                        for (page_id, mut b) in doomed {
                            let Some(url) = meeting::remove_audio(&mut b, now) else { continue };
                            this.meet_write_block(&page_id, b.clone(), cx);
                            if let Some(w) = this.writer.clone() {
                                let block_id = b.id.clone();
                                cx.background_spawn(async move {
                                    let src = crate::image::classify(&url);
                                    // the blob itself goes with the notebook's attachment cleanup once nothing refers to it
                                    let r = crate::attach::on_writer(&w, move |s| {
                                        let h = crate::attach::resolve_hash(s, &src)?;
                                        s.remove_attachment_ref(&h, &page_id, &block_id)
                                    });
                                    if let Err(e) = r {
                                        crate::diag::warn("meetings: could not free old audio", &[("error", crate::diag::err(&e))]);
                                    }
                                })
                                .detach();
                            }
                        }
                    }
                    Err(e) => crate::diag::warn("meetings: could not load meetings", &[("error", crate::diag::err(&e))]),
                }
            })
            .ok();
        }));
    }

    pub(crate) fn meet_reset(&mut self, cx: &mut Context<Self>) {
        self.meet.hub.update(cx, |h, cx| h.reset(cx));
        self.meet.load = None;
        // the page holds a transcript and, for an encrypted notebook, its decrypted audio
        self.meet.audio_load = None;
        self.meet.page.update(cx, |p, cx| p.clear(cx));
        // The screens do not leave on their own when the notebook goes away (see `leave_screens`): the
        // hub must be loaded again for the next notebook, and the page of a meeting has nothing to show.
        match self.screens.main {
            MainView::Meeting => self.show_main(MainView::Meetings, cx),
            MainView::Meetings => self.meet_load(cx),
            _ => {}
        }
    }

    /// Open a meeting's page (its tab) and show it as a meeting.
    pub(crate) fn meet_open(&mut self, page_id: &str, segment: Option<usize>, query: Option<String>, cx: &mut Context<Self>) {
        let Some(db) = self.db.clone() else { return };
        // The notes editor shown on the left of the live page is the page's own editor. If the page was being
        // edited when we left it, it still thinks so: its row would show an editor that has lost the keyboard
        // focus (a click on it moves a caret nobody types into). Stop the edit; the next click starts it again.
        self.page.update(cx, |p, cx| p.end_editing(None, cx));
        self.go_to(page_id, Dest::Current, None, false, cx);
        self.show_main(MainView::Meeting, cx);
        self.meet.page.update(cx, |p, cx| if p.page_id() != page_id { p.clear(cx) });
        let (page, id, writer) = (self.meet.page.clone(), page_id.to_string(), self.writer.clone());
        let title = self.rows.iter().find(|r| r.id == id).map(|r| r.title.to_string()).unwrap_or_default();
        self.meet.load = Some(cx.spawn(async move |this, cx| {
            if let Some(w) = writer {
                let rx = w.flush_async();
                cx.background_spawn(async move { rx.recv_timeout(Duration::from_secs(10)).ok() }).await;
            }
            let id2 = id.clone();
            let (block, people) = cx
                .background_spawn(async move {
                    let Ok(s) = open_reader(&db) else { return (None, Vec::new()) };
                    let block = s.load_blocks(&id2).ok().and_then(|bs| bs.into_iter().find(|b| b.kind == "meeting_note"));
                    let people = block.as_ref().and_then(Meeting::from_block).and_then(|m| m.external).map(|e| crate::cal_meet::attendees(&s, &e)).unwrap_or_default();
                    (block, people)
                })
                .await;
            this.update(cx, |this, cx| {
                let live = this.meet.live.clone().filter(|l| l.page_id == id);
                match block {
                    Some(b) => {
                        let audio = Meeting::from_block(&b).and_then(|m| m.audio);
                        let reload = page.read(cx).page_id() != id || !page.read(cx).has_audio();
                        page.update(cx, |p, cx| {
                            p.set_meeting(&id, &title, b, Clock::now(), cx);
                            p.set_attendees(people, cx);
                            p.set_live(live, cx);
                            p.set_voices(crate::voices::PageVoices::default(), cx);
                            if let Some(q) = &query {
                                p.set_query(q, cx);
                            }
                            if let Some(s) = segment {
                                p.focus_segment(s, cx);
                            }
                        });
                        if let Some(url) = audio.filter(|_| reload) {
                            this.meet_load_audio(id.clone(), url, cx);
                        }
                        this.voices_reload_page(false, cx);
                    }
                    None => {
                        // The page has no meeting block: it is just a page.
                        this.show_main(MainView::Page, cx);
                    }
                }
            })
            .ok();
        }));
    }

    /// Open a meeting's audio for the page's player. A plain notebook streams the attachment file itself.
    /// An encrypted one is decrypted a piece at a time as it plays (never to disk).
    /// Files arrived from other devices: the recording of the meeting shown may be among them.
    pub(crate) fn meet_audio_arrived(&mut self, cx: &mut Context<Self>) {
        let Some((page_id, url)) = self.meet.page.read(cx).audio_awaited() else { return };
        let (Some(db), p2, u2) = (self.db.clone(), page_id.clone(), url.clone()) else { return };
        cx.spawn(async move |this, cx| {
            let here = cx.background_spawn(async move { crate::opener::open_reader(&db).is_ok_and(|s| audio_here(&s, &url)) }).await;
            this.update(cx, |this, cx| {
                // Still the meeting shown, and still without it.
                if here && this.meet.page.read(cx).audio_awaited().is_some_and(|(p, u)| p == p2 && u == u2) {
                    this.meet_load_audio(page_id, u2, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn meet_load_audio(&mut self, page_id: String, url: String, cx: &mut Context<Self>) {
        enum Audio {
            File(std::path::PathBuf),
            Stream(Box<dyn folio_store::ReadSeek>),
            Elsewhere,
        }
        let Some(writer) = self.writer.clone() else { return };
        self.meet.page.update(cx, |p, cx| p.set_audio_loading(&page_id, cx));
        let page = self.meet.page.clone();
        self.meet.audio_load = Some(cx.spawn(async move |_, cx| {
            let r = cx
                .background_spawn(async move {
                    let src = crate::image::classify(&url);
                    let audio = crate::attach::on_writer(&writer, move |s| {
                        // Recordings stay on the device that made them (unless «Subir el audio de las reuniones»
                        // is on, and then this one may not have come yet); the meeting itself is on all.
                        if s.kv_get(folio_store::KV_SYNC_MEMBER)?.is_some() && !audio_here(s, &url) {
                            return Ok(Audio::Elsewhere);
                        }
                        let h = crate::attach::resolve_hash(s, &src)?;
                        if let Ok(Some(p)) = s.attachment_path(&h) {
                            return Ok(Audio::File(p));
                        }
                        // Encrypted: decrypted a 64 KiB chunk at a time as it plays or seeks.
                        Ok(Audio::Stream(s.open_attachment_seekable(&h)?))
                    })
                    .map_err(|e| NoAudio::Error(format!("{e:#}")))?;
                    match audio {
                        Audio::Elsewhere => return Err(NoAudio::Elsewhere),
                        Audio::File(p) => folio_meeting::player::open_file(&p, false),
                        Audio::Stream(r) => folio_meeting::player::Player::open(r, None),
                    }
                    .map_err(|e| NoAudio::Error(folio_i18n::tr!("meet-glue-not-wav", error = e.to_string())))
                })
                .await;
            page.update(cx, |p, cx| p.set_audio(&page_id, r, cx));
        }));
    }
    fn meet_hub_event(&mut self, ev: &HubEvent, cx: &mut Context<Self>) {
        match ev {
            HubEvent::Open { page_id, segment } => {
                let q = self.meet.hub.read(cx).query();
                self.meet_open(&page_id.clone(), *segment, (!q.is_empty()).then_some(q), cx);
            }
            HubEvent::New => self.meet_open_sheet(cx),
            HubEvent::OpenLive => self.meet_open_live(cx),
            HubEvent::Rename { page_id } => {
                let id = page_id.clone();
                self.meet_open(&id, None, None, cx);
                self.meet.page.update(cx, |p, cx| p.edit_title_when_loaded(cx));
            }
            HubEvent::Delete { page_id, audio_only } => {
                let id = page_id.clone();
                self.meet_delete(&id, *audio_only, cx);
            }
        }
    }

    /// The card of a `meeting_note` block was clicked: show the shown page as a meeting.
    pub(crate) fn meet_open_current(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.current_page_id().map(str::to_string) {
            self.meet_open(&id, None, None, cx);
        }
    }

    pub(crate) fn meet_open_live(&mut self, cx: &mut Context<Self>) {
        if let Some(l) = self.meet.live.clone() {
            self.meet_open(&l.page_id, None, None, cx);
        }
    }

    fn meet_page_event(&mut self, ev: &MeetingEvent, cx: &mut Context<Self>) {
        match ev {
            MeetingEvent::Back => self.show_meetings(cx),
            MeetingEvent::Save(b) => {
                let page_id = self.meet.page.read(cx).page_id().to_string();
                self.meet_write_block(&page_id, b.clone(), cx);
            }
            MeetingEvent::CreateTask(i) => self.meet_create_tasks(Some(*i), cx),
            MeetingEvent::CreateAllTasks => self.meet_create_tasks(None, cx),
            MeetingEvent::Export { name, markdown } => self.meet_export(name.clone(), markdown.clone(), cx),
            MeetingEvent::CopyText(t) => cx.write_to_clipboard(gpui::ClipboardItem::new_string(t.clone())),
            MeetingEvent::Live(c) => self.meet_live_cmd(c.clone(), cx),
            MeetingEvent::OpenNotes => self.show_main(MainView::Page, cx),
            MeetingEvent::Rename(new) => self.meet_rename(new, cx),
            MeetingEvent::Delete { audio_only } => {
                let id = self.meet.page.read(cx).page_id().to_string();
                self.meet_delete(&id, *audio_only, cx);
            }
            MeetingEvent::TrimAudio { from_ms, to_ms } => self.meet_trim_audio(*from_ms, *to_ms, cx),
            MeetingEvent::Again { far } => self.meet_again(*far, cx),
            MeetingEvent::Far(c) => match c {
                crate::meet_far::FarCmd::Stop => self.meet_far_stop(),
                crate::meet_far::FarCmd::Here => self.meet_far_rest(cx),
                crate::meet_far::FarCmd::Retry => {
                    if let Some(id) = self.meet.live.as_ref().and_then(|l| l.far.as_ref()).map(|f| f.session.clone()) {
                        self.meet_far_go(&id, cx);
                    }
                }
            },
            MeetingEvent::ExportAudio { name } => self.meet_export_audio(name.clone(), cx),
            MeetingEvent::Ask(q) => self.quill_ask_meeting(q.clone(), cx),
            MeetingEvent::Summarize => self.quill_summarize_shown(cx),
            MeetingEvent::Help(c) => self.live_help_cmd(c, cx),
            MeetingEvent::NameSpeakers => self.quill_name_speakers_shown(cx),
            MeetingEvent::QuillSetup => self.quill.hub.update(cx, |h, cx| h.open_setup(None, cx)),
            MeetingEvent::VoiceNamed { .. } | MeetingEvent::VoiceConfirm { .. } | MeetingEvent::VoiceReject { .. } | MeetingEvent::VoiceRelabel { .. } | MeetingEvent::VoicesTurnOn => {
                self.voices_page_event(ev, cx)
            }
        }
    }

    /// Keep only `from_ms..to_ms` of the shown meeting's recording: the cut is a new attachment, the
    /// block follows it (turns, bookmarks, length) and the old recording is let go.
    fn meet_trim_audio(&mut self, from_ms: i64, to_ms: i64, cx: &mut Context<Self>) {
        let page_id = self.meet.page.read(cx).page_id().to_string();
        let (Some(db), Some(writer)) = (self.db.clone(), self.writer.clone()) else { return };
        let title = self.rows.iter().find(|r| r.id == page_id).map(|r| r.title.to_string()).unwrap_or_default();
        crate::diag::info("meetings: trimming audio", &[("page", crate::diag::text(&page_id)), ("from_ms", from_ms.into()), ("to_ms", to_ms.into())]);
        let t0 = web_time::Instant::now();
        cx.spawn(async move |this, cx| {
            let p2 = page_id.clone();
            let r = cx
                .background_spawn(async move {
                    let mut b = open_reader(&db)?.load_blocks(&p2)?.into_iter().find(|b| b.kind == "meeting_note").ok_or_else(|| anyhow::anyhow!(folio_i18n::tr!("meet-glue-err-meeting-gone")))?;
                    let url = Meeting::from_block(&b).and_then(|m| m.audio).ok_or_else(|| anyhow::anyhow!(folio_i18n::tr!("meet-glue-err-no-audio")))?;
                    let src = crate::image::classify(&url);
                    let src2 = src.clone();
                    let (old, reader) = crate::attach::on_writer(&writer, move |s| {
                        let h = crate::attach::resolve_hash(s, &src2)?;
                        let r = s.open_attachment_seekable(&h)?;
                        Ok((h, r))
                    })?;
                    let tmp = std::env::temp_dir().join(format!("folio-cut-{}-{}.wav", std::process::id(), crate::ids::uuid_v4()));
                    let cut = crate::meeting_audio::cut_wav(reader, from_ms, to_ms, &tmp);
                    let len = match cut {
                        Ok(n) => n,
                        Err(e) => {
                            let _ = folio_store::fs::remove_file(&tmp);
                            return Err(e.into());
                        }
                    };
                    let (bid, pid) = (b.id.clone(), p2.clone());
                    let tmp2 = tmp.clone();
                    let stored = crate::attach::on_writer(&writer, move |s| {
                        let (st, _) = crate::attach::add_any_file(s, &tmp2)?;
                        s.add_attachment_ref(&st.hash, &pid, &bid)?;
                        if st.hash != old {
                            s.remove_attachment_ref(&old, &pid, &bid)?;
                        }
                        Ok(st.path)
                    });
                    let _ = folio_store::fs::remove_file(&tmp);
                    let url = stored?;
                    meeting::trim_recording(&mut b, from_ms, from_ms + len);
                    b.extra.insert("url".into(), url.clone().into());
                    anyhow::Ok((b, url, len))
                })
                .await;
            this.update(cx, |this, cx| match r {
                Ok((b, url, len)) => {
                    crate::diag::info("meetings: audio trimmed", &[("page", crate::diag::text(&page_id)), ("result_ms", len.into()), ("ms", crate::diag::since(t0))]);
                    this.meet_write_block(&page_id, b.clone(), cx);
                    if this.meet.page.read(cx).page_id() == page_id {
                        this.meet.page.update(cx, |p, cx| p.set_meeting(&page_id, &title, b, Clock::now(), cx));
                        this.meet_load_audio(page_id.clone(), url, cx);
                    }
                    this.toast(folio_i18n::tr!("meet-glue-trimmed", time = meeting::clock(len)), folio_ui::overlays::ToastTone::Success, None, cx);
                }
                Err(e) => {
                    crate::diag::warn("meetings: could not trim the audio", &[("page", crate::diag::text(&page_id)), ("error", crate::diag::err(&e))]);
                    this.toast(folio_i18n::tr!("meet-glue-trim-failed", error = format!("{e:#}")), folio_ui::overlays::ToastTone::Danger, None, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Transcribe the shown meeting again from its kept audio (one recorded on a phone, say): it goes to the engine
    /// as a recording left to finish, and is followed like one. The page's history keeps what it replaces.
    pub(crate) fn meet_again(&mut self, far: bool, cx: &mut Context<Self>) {
        let page_id = self.meet.page.read(cx).page_id().to_string();
        let (Some(db), Some(writer), Some(root)) = (self.db.clone(), self.writer.clone(), self.meet.engine.sessions()) else { return };
        if self.meet.busy() {
            return self.toast(folio_i18n::tr!("meet-engine-another-running"), folio_ui::overlays::ToastTone::Neutral, None, cx);
        }
        if far && !self.meet_far_may(crate::meet_far::FarThen::Again, cx) {
            return;
        }
        let title = self.rows.iter().find(|r| r.id == page_id).map(|r| r.title.to_string()).unwrap_or_default();
        let language = Some(crate::meeting_prefs::get(cx).language).filter(|l| l != "auto");
        let id = format!("{}{}", folio_meeting::journal::STAGED, crate::ids::uuid_v4());
        let (dir, p2, t2) = (root.join(&id), page_id.clone(), title.clone());
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_spawn(async move {
                    let b = open_reader(&db)?.load_blocks(&p2)?.into_iter().find(|b| b.kind == "meeting_note").ok_or_else(|| anyhow::anyhow!(folio_i18n::tr!("meet-glue-err-meeting-gone")))?;
                    let m = Meeting::from_block(&b);
                    let started = m.as_ref().and_then(|m| m.started_at_ms);
                    let url = m.and_then(|m| m.audio).ok_or_else(|| anyhow::anyhow!(folio_i18n::tr!("meet-glue-err-no-audio")))?;
                    let src = crate::image::classify(&url);
                    let reader = crate::attach::on_writer(&writer, move |s| s.open_attachment_seekable(&crate::attach::resolve_hash(s, &src)?))?;
                    let mut meta = serde_json::json!({ "pageId": p2, "blockId": b.id, "title": t2, "startedMs": started });
                    if far {
                        meta[crate::engine_worker::META_FAR] = true.into();
                    }
                    let kept_ms = folio_meeting::journal::stage(&dir, reader, language, meta).inspect_err(|_| {
                        let _ = folio_store::fs::remove_dir_all(&dir);
                    })?;
                    anyhow::Ok(Recoverable { session_id: id, title: t2, kept_ms, page_id: Some(p2), block_id: Some(b.id), started_ms: started, far })
                })
                .await;
            this.update(cx, |this, cx| match r {
                Ok(r) => {
                    let id = r.session_id.clone();
                    crate::diag::info("meetings: transcribing again", &[("page", crate::diag::text(&page_id)), ("ms", r.kept_ms.into())]);
                    this.meet.recoverable.push(r);
                    this.meet_resume(&id, far, cx);
                    // it did not start (no model yet): the meeting has its audio, so nothing is left behind
                    if !far && this.meet.recoverable.iter().any(|x| x.session_id == id) {
                        this.meet.recoverable.retain(|x| x.session_id != id);
                        this.meet.engine.discard(&id);
                        let why = this.meet.problems.pop().map(|e| crate::meetings_ui::problem_text(&e).body.to_string()).unwrap_or_else(|| folio_i18n::tr!("meet-engine-another-running"));
                        this.toast(why, folio_ui::overlays::ToastTone::Danger, None, cx);
                    }
                }
                Err(e) => {
                    crate::diag::warn("meetings: could not transcribe again", &[("page", crate::diag::text(&page_id)), ("error", crate::diag::err(&e))]);
                    this.toast(folio_i18n::tr!("meet-glue-again-failed", error = format!("{e:#}")), folio_ui::overlays::ToastTone::Danger, None, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Save a copy of the shown meeting's recording where the user picks (a plain WAV, also from an
    /// encrypted notebook: the user asked for the file).
    fn meet_export_audio(&mut self, name: String, cx: &mut Context<Self>) {
        let page_id = self.meet.page.read(cx).page_id().to_string();
        let (Some(db), Some(writer)) = (self.db.clone(), self.writer.clone()) else { return };
        let forced = std::env::var_os("FOLIO_DEBUG_SAVE_DIR").map(std::path::PathBuf::from);
        let ask = forced.is_none().then(|| {
            let dir = dirs::download_dir().or_else(dirs::home_dir).unwrap_or_default();
            crate::picker::new_path(cx, &dir, Some(&name))
        });
        cx.spawn(async move |this, cx| {
            let dest = match (forced, ask) {
                (Some(dir), _) => Some(dir.join(&name)),
                (None, Some(rx)) => rx.await.ok().and_then(|r| r.ok()).flatten(),
                _ => None,
            };
            let Some(dest) = dest else { return };
            let d2 = dest.clone();
            let r = cx
                .background_spawn(async move {
                    let b = open_reader(&db)?.load_blocks(&page_id)?.into_iter().find(|b| b.kind == "meeting_note").ok_or_else(|| anyhow::anyhow!(folio_i18n::tr!("meet-glue-err-meeting-gone")))?;
                    let url = Meeting::from_block(&b).and_then(|m| m.audio).ok_or_else(|| anyhow::anyhow!(folio_i18n::tr!("meet-glue-err-no-audio")))?;
                    let src = crate::image::classify(&url);
                    let reader = crate::attach::on_writer(&writer, move |s| {
                        let h = crate::attach::resolve_hash(s, &src)?;
                        s.open_attachment_seekable(&h)
                    })?;
                    crate::meeting_audio::export(reader, &d2)?;
                    anyhow::Ok(())
                })
                .await;
            this.update(cx, |this, cx| match r {
                Ok(()) => {
                    crate::diag::info("meetings: audio exported", &[("path", dest.as_path().into())]);
                    let file = dest.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
                    this.toast(folio_i18n::tr!("meet-glue-audio-saved", file = file.as_str()), folio_ui::overlays::ToastTone::Success, None, cx);
                }
                Err(e) => {
                    crate::diag::warn("meetings: could not export the audio", &[("path", dest.as_path().into()), ("error", crate::diag::err(&e))]);
                    this.toast(folio_i18n::tr!("meet-glue-export-failed", error = format!("{e:#}")), folio_ui::overlays::ToastTone::Danger, None, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    // -- writing -------------------------------------------------------------------------------

    /// Write the block's text and extra fields (the whole block as the model changed it).
    pub(crate) fn meet_write_block(&mut self, page_id: &str, b: Block, cx: &mut Context<Self>) {
        let Some(writer) = self.writer.clone() else { return };
        let patch = BlockPatch { text: Some(b.text.clone()), extra: Some(b.extra.clone()), ..Default::default() };
        writer.send_ops(page_id, vec![BlockOp::Fields { id: b.id.clone(), patch, base: None }]);
        self.page.update(cx, |p, cx| p.refresh_block(page_id, &b, cx));
        self.screens_dirty(cx);
        // Refresh the hub's entry without waiting for a reload.
        if let Some(m) = Meeting::from_block(&b) {
            let title = self.rows.iter().find(|r| r.id == page_id).map(|r| r.title.to_string()).unwrap_or_default();
            let e = Entry { page_id: page_id.to_string(), page_title: title, when_ms: m.started_at_ms, meeting: m };
            // Keep the date the hub already knew when the block has none.
            let old = self.meet.hub.read(cx).when_of(page_id);
            let e = Entry { when_ms: e.when_ms.or(old), ..e };
            self.meet.hub.update(cx, |h, cx| h.replace(e, cx));
        }
    }

    /// Turn actions into `task` blocks at the end of the page (one, or all that have none yet).
    fn meet_create_tasks(&mut self, only: Option<usize>, cx: &mut Context<Self>) {
        let Some(writer) = self.writer.clone() else { return };
        let (page_id, Some(mut block)) = ({ let p = self.meet.page.read(cx); (p.page_id().to_string(), p.block().cloned()) }) else { return };
        let Some(m) = Meeting::from_block(&block) else { return };
        let mut ops = Vec::new();
        for (i, a) in m.summary.actions.iter().enumerate() {
            if only.is_some_and(|o| o != i) || a.task_block_id.is_some() {
                continue;
            }
            let id = format!("{page_id}_{}", crate::ids::uuid_v4());
            let text = meeting::task_text_for(a, &page_id, &block.id);
            if meeting::set_action_task(&mut block, i, &id) {
                ops.push(BlockOp::Insert {
                    prev: None,
                    next: None,
                    block: Block { id, kind: "task".into(), text, depth: 0, checked: None, extra: Default::default() },
                });
            }
        }
        if ops.is_empty() {
            return;
        }
        writer.send_ops(&page_id, ops);
        self.meet.page.update(cx, |p, cx| p.set_block_after_tasks(block.clone(), cx));
        self.meet_write_block(&page_id, block, cx);
        self.screens_dirty(cx);
    }

    /// "Guardar como Markdown": native dialog (or `FOLIO_DEBUG_SAVE_DIR` for tests).
    fn meet_export(&mut self, name: String, markdown: String, cx: &mut Context<Self>) {
        let forced = std::env::var_os("FOLIO_DEBUG_SAVE_DIR").map(std::path::PathBuf::from);
        let ask = forced.is_none().then(|| {
            let dir = std::env::var_os("USERPROFILE").map(std::path::PathBuf::from).unwrap_or_default();
            crate::picker::new_path(cx, &dir, Some(&name))
        });
        cx.spawn(async move |_, cx| {
            let dest = match (forced, ask) {
                (Some(dir), _) => Some(dir.join(&name)),
                (None, Some(rx)) => rx.await.ok().and_then(|r| r.ok()).flatten(),
                _ => None,
            };
            let Some(dest) = dest else { return };
            let r = cx.background_spawn(async move { folio_store::fs::write(&dest, markdown).map(|_| dest) }).await;
            match r {
                Ok(p) => crate::diag::info("meetings: transcript exported", &[("path", p.as_path().into())]),
                Err(e) => crate::diag::warn("meetings: could not export the transcript", &[("error", crate::diag::err(&e))]),
            }
        })
        .detach();
    }

    // -- pre-flight sheet ----------------------------------------------------------------------

    /// Whether a recording can start right now without the sheet: the engine is there, its model is on
    /// disk and there is a microphone and a system output to record (what the sheet starts with).
    pub(crate) fn meet_ready_now(&mut self, cx: &mut Context<Self>) -> bool {
        self.meet.engine.set_choice(crate::meeting_prefs::choice(cx));
        let st = self.meet.engine.status();
        self.meet.status = st.clone();
        start_enabled(st.installed, st.model.as_ref().is_none_or(|m| m.ready), true, true) && !st.mic_devices.is_empty() && !st.system_devices.is_empty()
    }

    /// The model of the live text, when it has to be downloaded with `main`.
    fn meet_live_too(&self, main: &folio_meeting::models::ModelSpec, cx: &Context<Self>) -> Option<&'static folio_meeting::models::ModelSpec> {
        let lang = crate::meeting_prefs::choice(cx).language;
        crate::meeting_models::live(main, lang.as_deref()).filter(|m| crate::meeting_models::state(m) != crate::meeting_models::ModelState::Ready)
    }

    pub(crate) fn meet_open_sheet(&mut self, cx: &mut Context<Self>) {
        if cfg!(target_arch = "wasm32") {
            return self.desktop_only(crate::desktop_only::DesktopOnly::Meetings, cx);
        }
        self.meet.engine.set_choice(crate::meeting_prefs::choice(cx));
        let status = self.meet.engine.status();
        self.meet.status = status.clone();
        self.only_flow(crate::ask::Flow::Meeting, cx);
        self.quill.hub.update(cx, |h, cx| h.cloud_fresh(false, cx));
        self.meet.sheet = Some(Sheet { mic: true, system: true, live: true, status, error: None, picker: None, levels: None, leaving: None, pick_epoch: 0, page: None, pages: None, page_hi: 0, event: None, block: None });
        self.meet_load_pages(cx);
        self.meet.engine.set_monitor(Some((true, true)));
        self.meet.sheet_title.update(cx, |f, cx| f.set_value("", cx));
        if let Some(h) = self.meet.main_window {
            let f = self.meet.sheet_title.clone();
            cx.spawn(async move |_, cx| {
                h.update(cx, |_, window, cx| f.update(cx, |f, cx| f.focus(window, cx))).ok();
            })
            .detach();
        }
        // The levels move at ~10 Hz; devices, the model and its download change while the sheet is open:
        // those are looked at again every fourth tick (the status can be slow).
        self.meet.sheet_tick = Some(cx.spawn(async move |this, cx| {
            let mut n = 0u32;
            loop {
                cx.background_executor().timer(Duration::from_millis(100)).await;
                n += 1;
                let open = this
                    .update(cx, |this, cx| {
                        // closed by Esc or by starting: the devices are let go
                        let Some((mic, system)) = this.meet.sheet.as_ref().map(|s| (s.mic, s.system)) else {
                            this.meet.engine.set_monitor(None);
                            return false;
                        };
                        // the switches and the devices picked follow the monitor
                        this.meet.engine.set_choice(crate::meeting_prefs::choice(cx));
                        this.meet.engine.set_monitor(Some((mic, system)));
                        let levels = this.meet.engine.monitor_levels();
                        if let Some(s) = this.meet.sheet.as_mut()
                            && s.levels != levels
                        {
                            s.levels = levels;
                            cx.notify();
                        }
                        if n % 4 != 0 {
                            return true;
                        }
                        let st = this.meet.engine.status();
                        if let Some(s) = this.meet.sheet.as_mut()
                            && s.status != st
                        {
                            s.status = st.clone();
                            this.meet.status = st;
                            cx.notify();
                        } else if crate::meeting_models::downloading() {
                            cx.notify();
                        }
                        true
                    })
                    .unwrap_or(false);
                if !open {
                    break;
                }
            }
        }));
        cx.notify();
    }

    /// Read the notebook's pages (off the UI thread) for the page list.
    fn meet_load_pages(&mut self, cx: &mut Context<Self>) {
        let Some(db) = self.db.clone() else { return };
        cx.spawn(async move |this, cx| {
            let rows = cx.background_spawn(async move { open_reader(&db).and_then(|s| s.pages_for_meeting_pick()) }).await;
            this.update(cx, |this, cx| {
                let Some(s) = this.meet.sheet.as_mut() else { return };
                match rows {
                    Ok(v) => s.pages = Some(v.into_iter().map(|p| PagePick { id: p.id, title: p.title, edited_ms: p.edited_ms, has_meeting: p.has_meeting }).collect()),
                    Err(e) => {
                        crate::diag::warn("meetings: could not list pages", &[("error", crate::diag::err(&e))]);
                        s.pages = Some(Vec::new());
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Put the keyboard focus in one of the sheet's fields.
    fn meet_focus_field(&mut self, f: gpui::FocusHandle, cx: &mut Context<Self>) {
        if let Some(h) = self.meet.main_window {
            cx.spawn(async move |_, cx| {
                h.update(cx, |_, window, cx| window.focus(&f, cx)).ok();
            })
            .detach();
        }
    }

    /// Open one of the sheet's lists (or close the open one with `None`); the one that closes plays its leave animation.
    fn meet_set_picker(&mut self, to: Option<Pick>, cx: &mut Context<Self>) {
        let hold = tokens(cx).motion_base;
        let Some(s) = self.meet.sheet.as_mut() else { return };
        let prev = s.picker;
        if prev == to {
            return;
        }
        if let Some(p) = prev {
            s.leaving = Some((p, web_time::Instant::now() + hold));
        }
        s.picker = to;
        s.pick_epoch += 1;
        if to == Some(Pick::Page) {
            s.page_hi = 0;
            let search = self.meet.sheet_search.clone();
            search.update(cx, |f, cx| f.set_value("", cx));
            self.meet_load_pages(cx);
            self.meet_focus_field(gpui::Focusable::focus_handle(&search, cx), cx);
        } else if prev == Some(Pick::Page) {
            let title = gpui::Focusable::focus_handle(&self.meet.sheet_title, cx);
            self.meet_focus_field(title, cx);
        }
        if prev.is_some() {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(hold + Duration::from_millis(30)).await;
                this.update(cx, |_, cx| cx.notify()).ok();
            })
            .detach();
        }
        cx.notify();
    }

    /// Esc in the sheet: closes the open list first; a second one closes the sheet.
    fn meet_sheet_escape(&mut self, cx: &mut Context<Self>) {
        match self.meet.sheet.as_ref() {
            Some(s) if s.picker.is_some() => self.meet_set_picker(None, cx),
            Some(_) => self.meet_close_sheet(cx),
            None => {}
        }
    }

    /// The rows of the page list now: (page, selectable), after the first "new page" row.
    fn meet_page_rows(&self, cx: &Context<Self>) -> Vec<PagePick> {
        let q = self.meet.sheet_search.read(cx).value().to_string();
        self.meet.sheet.as_ref().and_then(|s| s.pages.as_ref()).map(|p| filter_pages(p, &q).into_iter().cloned().collect()).unwrap_or_default()
    }

    /// The query changed: highlight the first page that matches (or "new page" when nothing is typed).
    fn meet_page_reset_hi(&mut self, cx: &mut Context<Self>) {
        let q = self.meet.sheet_search.read(cx).value().to_string();
        let rows = self.meet_page_rows(cx);
        if let Some(s) = self.meet.sheet.as_mut() {
            s.page_hi = if q.trim().is_empty() { 0 } else { rows.iter().position(|p| !p.has_meeting).map_or(0, |i| i + 1) };
        }
        self.meet.sheet_page_scroll.scroll_to_item(0);
        cx.notify();
    }

    fn meet_page_step(&mut self, down: bool, cx: &mut Context<Self>) {
        let rows = self.meet_page_rows(cx);
        let ok: Vec<bool> = std::iter::once(true).chain(rows.iter().map(|p| !p.has_meeting)).collect();
        if let Some(s) = self.meet.sheet.as_mut() {
            s.page_hi = step_row(&ok, s.page_hi.min(ok.len() - 1), down);
            self.meet.sheet_page_scroll.scroll_to_item(s.page_hi);
        }
        cx.notify();
    }

    /// Choose row `ix` of the page list (0: a new page) and close the list.
    fn meet_choose_page(&mut self, ix: usize, cx: &mut Context<Self>) {
        let rows = self.meet_page_rows(cx);
        let chosen = if ix == 0 { Some(None) } else { rows.get(ix - 1).filter(|p| !p.has_meeting).map(|p| Some((p.id.clone(), p.title.clone()))) };
        let Some(chosen) = chosen else { return };
        if let Some(s) = self.meet.sheet.as_mut() {
            s.page = chosen;
        }
        self.meet_set_picker(None, cx);
    }

    pub(crate) fn meet_sheet_open(&self) -> bool {
        self.meet.sheet.is_some()
    }

    pub(crate) fn meet_close_sheet(&mut self, cx: &mut Context<Self>) {
        self.meet.sheet = None;
        self.meet.sheet_tick = None;
        self.meet.engine.set_monitor(None);
        cx.notify();
    }

    /// "Empezar a grabar": make the page and the block, start the engine.
    pub(crate) fn meet_start(&mut self, cx: &mut Context<Self>) {
        let Some(sheet) = self.meet.sheet.as_ref() else { return };
        if self.meet.busy() || !start_enabled(sheet.status.installed, crate::meet_far::chosen(cx) || sheet.status.model.as_ref().is_none_or(|m| m.ready), sheet.mic, sheet.system) {
            return;
        }
        let far = crate::meet_far::chosen(cx);
        if far && !self.meet_far_may(crate::meet_far::FarThen::Start, cx) {
            return;
        }
        let Some(sheet) = self.meet.sheet.as_ref() else { return };
        let title = {
            let t = self.meet.sheet_title.read(cx).value().trim().to_string();
            if t.is_empty() { folio_i18n::tr!("meet-glue-untitled") } else { t }
        };
        let cfg = StartConfig {
            title,
            language: Some(crate::meeting_prefs::get(cx).language).filter(|l| l != "auto"),
            mic: sheet.mic,
            system: sheet.system,
            live_transcript: sheet.live && !far, expected_speakers: None, far,
        };
        let target = match (&sheet.page, &sheet.block) {
            // the prepared note of the event, while its page is still the one chosen
            (Some((page, _)), Some((bp, block))) if page == bp => Target::Existing { page: page.clone(), block: block.clone() },
            (Some((page, _)), _) => Target::Append(page.clone()),
            (None, _) => Target::NewPage,
        };
        let event = sheet.event.clone();
        if let Err(e) = self.meet_begin(cfg, target, event, true, cx) {
            if let Some(s) = self.meet.sheet.as_mut() {
                s.error = Some(e);
            }
            cx.notify();
        }
    }

    /// Start the engine and make (or take) the meeting's page and block. `open`: show the meeting's page
    /// once it exists (the calendar's buttons keep the calendar on screen).
    pub(crate) fn meet_begin(&mut self, mut cfg: StartConfig, target: Target, event: Option<crate::cal_meet::EventRef>, open: bool, cx: &mut Context<Self>) -> Result<(), EngineError> {
        if self.meet.busy() {
            return Err(EngineError::Other(folio_i18n::tr!("meet-glue-already-recording")));
        }
        let (Some(writer), Some(db)) = (self.writer.clone(), self.db.clone()) else { return Err(EngineError::Other(folio_i18n::tr!("meet-glue-no-notebook"))) };
        // The event's invitees, as a hint for separating the voices. All of them, the user included: a count one
        // too high costs nothing, one too low can join two people (docs/INVESTIGACION_DIARIZACION.md).
        if cfg.expected_speakers.is_none() {
            if let Some(ext) = event.as_ref().map(|e| e.external()) {
                let n = crate::opener::open_reader(&db).map(|s| crate::cal_meet::attendees(&s, &ext).len()).unwrap_or(0);
                cfg.expected_speakers = (n > 0).then_some(n);
            }
        }
        // the recording takes the devices (if it fails, the sheet's next tick opens the monitor again)
        self.meet.engine.set_monitor(None);
        crate::diag::info(
            "meetings: starting",
            &[("mic", cfg.mic.into()), ("system_audio", cfg.system.into()), ("language", cfg.language.clone().map(crate::diag::text).into()), ("live_transcript", cfg.live_transcript.into()), ("expected_speakers", cfg.expected_speakers.into()), ("from_calendar", event.is_some().into())],
        );
        if let Err(e) = self.meet.engine.start(&cfg) {
            crate::diag::warn("meetings: could not start", &[("error", crate::diag::text(format!("{e:?}")))]);
            return Err(e);
        }
        let started = now_ms();
        self.meet.sheet = None;
        let title = cfg.title.clone();
        let live_transcript = cfg.live_transcript;
        let (mic_on, system_on) = (cfg.mic, cfg.system);
        cx.spawn(async move |this, cx| {
            let (t2, ev2) = (title.clone(), event.clone());
            let made: Result<(String, String), String> = cx
                .background_spawn(async move {
                    let ext = ev2.as_ref().map(|e| e.external());
                    match target {
                        Target::Existing { page, block } => record_into_block(&writer, &db, &page, &block, started)
                            // the note was deleted (or recorded) meanwhile: a new page, never a lost recording
                            .or_else(|_| make_meeting_page(&writer, &db, &t2, Some(started), ev2.as_ref())),
                        Target::Append(page_id) => append_meeting_to_page(&writer, &db, &page_id, &t2, started, ext.as_ref()),
                        Target::NewPage => make_meeting_page(&writer, &db, &t2, Some(started), ev2.as_ref()),
                    }
                })
                .await;
            this.update(cx, |this, cx| match made {
                Ok((page_id, block_id)) => {
                    crate::diag::info("meetings: recording", &[("page", crate::diag::text(&page_id)), ("block", crate::diag::text(&block_id))]);
                    // kept in the recording's journal: a crash is recovered into this page
                    let notebook = this.notebook_id.clone().unwrap_or_default();
                    this.meet.engine.set_meta(serde_json::json!({ "pageId": page_id, "blockId": block_id, "notebook": notebook, "startedMs": started }));
                    let mut live = Live::new(page_id.clone(), block_id.clone(), title, started, live_transcript);
                    live.elapsed_ms = 0;
                    live.mic_on = mic_on;
                    live.system_on = system_on;
                    live.recognise = { let p = crate::meeting_prefs::get(cx); p.voices_recognise && p.speakers };
                    this.meet.live = Some(live);
                    this.meet.problems.clear();
                    this.cal_meet_recording(event, &page_id, &block_id, cx);
                    if open {
                        this.meet_after_tree_open(page_id, cx);
                    } else {
                        let id = page_id.clone();
                        this.after_tree.push(Box::new(move |this, cx| this.meet_reopen_page(&id, cx)));
                        this.reload_tree(None, cx);
                    }
                    this.meet_start_poll(cx);
                    this.meet_sync_views(cx);
                }
                Err(e) => {
                    crate::diag::error("meetings: could not create the meeting page", &[("error", crate::diag::text(&e))]);
                    this.meet.engine.stop();
                    this.sidebar_message = Some((folio_i18n::tr!("meet-glue-create-failed", error = e.to_string()).into(), true));
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        Ok(())
    }

    /// The tree has a new page: reload it, then open the meeting.
    fn meet_after_tree_open(&mut self, page_id: String, cx: &mut Context<Self>) {
        let id = page_id.clone();
        self.after_tree.push(Box::new(move |this, cx| {
            // A page that was already open does not reload when it is "opened" again, and the editor has not
            // seen the meeting block (and the notes paragraph) the writer just added to it.
            this.page.update(cx, |p, cx| p.end_editing(None, cx));
            this.meet_reopen_page(&id, cx);
            this.meet_open(&id, None, None, cx)
        }));
        self.reload_tree(Some(OpenAfter { id: page_id, dest: Dest::NewTab, block: None, edit_title: false }), cx);
    }

    /// Re-read the page in the editor when it is the one shown there (after the app wrote to its blocks behind
    /// the editor's back: the editor keeps its own copy until the page is loaded again).
    fn meet_reopen_page(&mut self, page_id: &str, cx: &mut Context<Self>) {
        if self.current_page_id() == Some(page_id) {
            self.reopen_current(cx);
        }
    }

    // -- rename and delete -------------------------------------------------------------------------

    /// The meeting shown was renamed (its header). Its page follows when both had the same name (a page
    /// made for the meeting); a meeting inside a page of its own keeps the page's name.
    pub(crate) fn meet_rename(&mut self, new: &str, cx: &mut Context<Self>) {
        let (page_id, Some(mut b)) = ({ let p = self.meet.page.read(cx); (p.page_id().to_string(), p.block().cloned()) }) else { return };
        let old = Meeting::from_block(&b).and_then(|m| m.title).unwrap_or_default();
        let page_title = self.rows.iter().find(|r| r.id == page_id).map(|r| r.title.to_string()).unwrap_or_default();
        if !meeting::set_title(&mut b, new) {
            return;
        }
        let title = Meeting::from_block(&b).and_then(|m| m.title).unwrap_or_default();
        self.meet_write_block(&page_id, b.clone(), cx);
        let follows = page_title.trim().is_empty() || page_title.trim() == old.trim();
        if follows {
            self.meet_rename_page(&page_id, &title, cx);
        }
        let pt = if follows { title.clone() } else { page_title };
        self.meet.page.update(cx, |p, cx| p.replace_block(b, &pt, cx));
        if let Some(l) = self.meet.live.as_mut().filter(|l| l.page_id == page_id) {
            l.title = title;
        }
        self.meet_sync_views(cx);
    }

    /// Rename page `page_id` as the editor would (sidebar, tabs, the open editor).
    fn meet_rename_page(&mut self, page_id: &str, title: &str, cx: &mut Context<Self>) {
        let Some(w) = self.writer.clone() else { return };
        w.rename(page_id, title);
        if let Some(row) = self.rows.iter_mut().find(|r| r.id == page_id) {
            row.title = title.to_string().into();
        }
        self.push_directory(cx);
        self.tabs.rename(page_id, title);
        self.page.update(cx, |p, cx| p.retitle(page_id, title, cx));
        cx.notify();
    }

    /// Page `page_id` was renamed in the editor from `old` to `new` (every keystroke): its meeting, when
    /// it had the page's name, follows once the typing stops.
    pub(crate) fn meet_page_retitled(&mut self, page_id: &str, old: &str, new: &str, cx: &mut Context<Self>) {
        let Some(db) = self.db.clone() else { return };
        self.meet.retitle_epoch += 1;
        let epoch = self.meet.retitle_epoch;
        let first = self.meet.retitle.get(page_id).map(|(o, _)| o.clone()).unwrap_or_else(|| old.to_string());
        self.meet.retitle.insert(page_id.to_string(), (first, epoch));
        let (id, new) = (page_id.to_string(), new.to_string());
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(700)).await;
            let Ok(Some(old)) = this.update(cx, |this, _| match this.meet.retitle.get(&id) {
                Some((o, e)) if *e == epoch => {
                    let o = o.clone();
                    this.meet.retitle.remove(&id);
                    Some(o)
                }
                _ => None,
            }) else { return };
            if new.trim().is_empty() {
                return;
            }
            let id2 = id.clone();
            let block = cx
                .background_spawn(async move { open_reader(&db).and_then(|s| s.load_blocks(&id2)).ok().and_then(|bs| bs.into_iter().find(|b| b.kind == "meeting_note")) })
                .await;
            let Some(mut b) = block else { return };
            let was = Meeting::from_block(&b).and_then(|m| m.title).unwrap_or_default();
            if was.trim() != old.trim() || !meeting::set_title(&mut b, &new) {
                return;
            }
            this.update(cx, |this, cx| {
                this.meet_write_block(&id, b.clone(), cx);
                let shown = this.meet.page.read(cx).page_id() == id;
                if shown {
                    this.meet.page.update(cx, |p, cx| p.replace_block(b, &new, cx));
                }
                if let Some(l) = this.meet.live.as_mut().filter(|l| l.page_id == id) {
                    l.title = new.trim().to_string();
                }
                this.meet_sync_views(cx);
            })
            .ok();
        })
        .detach();
    }

    /// Delete the audio (`audio_only`; its menu entry has already asked) or the whole meeting of page `page_id`
    /// (with «Deshacer», so nothing is asked).
    pub(crate) fn meet_delete(&mut self, page_id: &str, audio_only: bool, cx: &mut Context<Self>) {
        let Some(db) = self.db.clone() else { return };
        if self.meet.live.as_ref().is_some_and(|l| l.page_id == page_id && (l.is_active() || l.is_processing())) {
            self.toast_info(folio_i18n::tr!("meet-glue-cant-delete-busy"), cx);
            return;
        }
        let id = page_id.to_string();
        let page_title = self.rows.iter().find(|r| r.id == id).map(|r| r.title.to_string()).unwrap_or_default();
        cx.spawn(async move |this, cx| {
            let id2 = id.clone();
            let blocks = cx.background_spawn(async move { open_reader(&db).and_then(|s| s.load_blocks(&id2)).ok() }).await;
            let Some(blocks) = blocks else { return };
            let Some(block) = blocks.iter().find(|b| b.kind == "meeting_note").cloned() else { return };
            // the page holds nothing but the meeting (and empty lines): the page goes, to the trash
            let whole_page = blocks.iter().all(|b| b.id == block.id || (b.text.trim().is_empty() && matches!(b.kind.as_str(), "paragraph" | "text" | "")));
            let at = blocks.iter().position(|b| b.id == block.id).unwrap_or(0);
            let prev = at.checked_sub(1).map(|i| blocks[i].id.clone());
            let next = blocks.get(at + 1).map(|b| b.id.clone());
            let title = Meeting::from_block(&block).and_then(|m| m.title).filter(|t| !t.trim().is_empty()).unwrap_or_else(|| if page_title.trim().is_empty() { folio_i18n::tr!("meet-glue-untitled") } else { page_title.clone() });
            this.update(cx, |this, cx| {
                this.meet_do_delete(MeetDelete { page_id: id, block, prev, next, title, audio_only, whole_page }, cx);
            })
            .ok();
        })
        .detach();
    }

    fn meet_do_delete(&mut self, d: MeetDelete, cx: &mut Context<Self>) {
        let Some(writer) = self.writer.clone() else { return };
        crate::diag::info("meetings: deleting", &[("page", crate::diag::text(&d.page_id)), ("audio_only", d.audio_only.into()), ("whole_page", d.whole_page.into())]);
        if d.audio_only {
            if self.meet_remove_audio(&d.page_id, d.block.clone(), cx).is_none() {
                return;
            }
            self.toast(folio_i18n::tr!("meet-glue-audio-deleted", title = d.title.as_str()), folio_ui::overlays::ToastTone::Success, None, cx);
            cx.notify();
            return;
        }
        let shown = self.screens.main == MainView::Meeting && self.meet.page.read(cx).page_id() == d.page_id;
        if d.whole_page {
            let rx = writer.trash_page(&d.page_id);
            let title = d.title.clone();
            cx.spawn(async move |this, cx| {
                let reply = cx.background_spawn(async move { rx.recv_timeout(Duration::from_secs(20)) }).await;
                this.update(cx, |this, cx| match reply {
                    Ok(Ok(ids)) => {
                        this.after_trash(ids.clone(), title.clone().into(), cx);
                        match this.tabs.remove_pages(&ids) {
                            crate::tabs::Closed::Same => {}
                            crate::tabs::Closed::Switch(_) => this.show_active_tab(cx),
                            crate::tabs::Closed::Empty => this.show_no_page(cx),
                        }
                        this.reload_tree(None, cx);
                        this.meet.hub.update(cx, |h, cx| h.remove_page(&ids, cx));
                        if shown {
                            this.meet.page.update(cx, |p, cx| p.clear(cx));
                            this.show_meetings(cx);
                        }
                    }
                    Ok(Err(e)) => {
                        crate::diag::warn("meetings: could not delete the meeting page", &[("error", crate::diag::err(&e))]);
                        this.toast(folio_i18n::tr!("meet-glue-delete-failed", error = e.to_string()), folio_ui::overlays::ToastTone::Danger, None, cx)
                    }
                    Err(_) => {
                        crate::diag::warn("meetings: timed out deleting the meeting page", &[("wait_s", 20.into())]);
                        this.toast(folio_i18n::tr!("meet-glue-delete-timeout"), folio_ui::overlays::ToastTone::Danger, None, cx)
                    }
                })
                .ok();
            })
            .detach();
            return;
        }
        // a meeting inside a page with more: a version of the page is kept in its history, then the block goes
        let (page, block_id, title) = (d.page_id.clone(), d.block.id.clone(), d.title.clone());
        let back = BlockOp::Insert { prev: d.prev.clone(), next: d.next.clone(), block: d.block.clone() };
        let label = folio_i18n::tr!("meet-glue-snapshot-label", title = d.title.as_str());
        let rx = writer.run_job("snapshot", move |s| s.create_snapshot(&page, folio_store::SnapshotReason::Manual, Some(&label)));
        let page = d.page_id.clone();
        cx.spawn(async move |this, cx| {
            let snap = cx.background_spawn(async move { rx.recv_timeout(Duration::from_secs(20)) }).await;
            this.update(cx, |this, cx| {
                if !matches!(snap, Ok(Ok(_))) {
                    crate::diag::warn("meetings: could not save the pre-delete version", &[("result", crate::diag::text(format!("{:?}", snap.as_ref().map(|r| r.as_ref().map(|_| ()).map_err(|e| e.to_string())))))]);
                    this.toast(folio_i18n::tr!("meet-glue-snapshot-failed"), folio_ui::overlays::ToastTone::Danger, None, cx);
                    return;
                }
                if let Some(w) = this.writer.clone() {
                    w.send_ops(&page, vec![BlockOp::Delete { id: block_id.clone() }]);
                }
                this.screens_dirty(cx);
                let entry = this.meet.hub.update(cx, |h, cx| h.take(&block_id, cx));
                // the editor shows the page without it
                if this.current_page_id() == Some(page.as_str()) {
                    this.reopen_current(cx);
                }
                if shown {
                    this.meet.page.update(cx, |p, cx| p.clear(cx));
                    this.show_meetings(cx);
                }
                let undo: crate::toasts::ToastFn = {
                    let (page, back, entry) = (page.clone(), back.clone(), entry);
                    std::rc::Rc::new(move |this, cx| {
                        let Some(w) = this.writer.clone() else { return };
                        w.send_ops(&page, vec![back.clone()]);
                        this.screens_dirty(cx);
                        if let Some(e) = entry.clone() {
                            this.meet.hub.update(cx, |h, cx| h.put_back(e, cx));
                        }
                        if this.current_page_id() == Some(page.as_str()) {
                            this.reopen_current(cx);
                        }
                    })
                };
                this.toast(folio_i18n::tr!("meet-glue-deleted", title = title.as_str()), folio_ui::overlays::ToastTone::Success, Some((folio_i18n::tr_static!("common-undo"), undo)), cx);
            })
            .ok();
        })
        .detach();
    }

    /// Delete the audio of the meeting `b` (of page `page_id`): the block loses its `url` (the transcript stays), the
    /// page on screen drops its player, and the attachment is let go. Returns the block written, or `None` when it
    /// had no audio. («Borrar el audio» and the «Al resumir» retention.)
    pub(crate) fn meet_remove_audio(&mut self, page_id: &str, mut b: Block, cx: &mut Context<Self>) -> Option<Block> {
        let writer = self.writer.clone()?;
        let url = meeting::remove_audio(&mut b, now_ms())?;
        self.meet_write_block(page_id, b.clone(), cx);
        if self.meet.page.read(cx).page_id() == page_id {
            let pt = self.rows.iter().find(|r| r.id == page_id).map(|r| r.title.to_string()).unwrap_or_default();
            let b2 = b.clone();
            self.meet.page.update(cx, |p, cx| p.drop_audio(b2, &pt, cx));
        }
        let (page_id, block_id) = (page_id.to_string(), b.id.clone());
        cx.background_spawn(async move {
            let src = crate::image::classify(&url);
            // the file itself goes with the notebook's attachment cleanup once nothing refers to it
            let r = crate::attach::on_writer(&writer, move |s| {
                // «Voces conocidas»: no saved voice plays its sample from this audio any more
                if let Err(e) = s.voices_audio_gone(&block_id) {
                    crate::diag::warn("voices: could not let go of the deleted audio's samples", &[("error", crate::diag::err(&e))]);
                }
                let h = crate::attach::resolve_hash(s, &src)?;
                s.remove_attachment_ref(&h, &page_id, &block_id)
            });
            if r.is_err() {
                crate::diag::warn("meetings: audio release failed", &[]);
            }
        })
        .detach();
        Some(b)
    }

    // -- the recording session -----------------------------------------------------------------

    pub(crate) fn meet_live_cmd(&mut self, c: LiveCmd, cx: &mut Context<Self>) {
        let Some(l) = self.meet.live.as_mut() else { return };
        match c {
            LiveCmd::Pause if l.phase == Phase::Recording => {
                crate::diag::info("meetings: paused", &[("ms", self.meet.engine.elapsed_ms().into())]);
                self.meet.engine.pause();
                l.phase = Phase::Paused;
            }
            LiveCmd::Resume if l.phase == Phase::Paused => {
                crate::diag::info("meetings: resumed", &[("ms", self.meet.engine.elapsed_ms().into())]);
                self.meet.engine.resume();
                l.phase = Phase::Recording;
            }
            LiveCmd::Bookmark(k) if l.is_active() => {
                let at = self.meet.engine.elapsed_ms();
                let id = l.mark(at, k);
                self.meet.engine.bookmark(k);
                self.meet.engine.set_marks(&l.bookmarks);
                self.meet_mark_confirm(id, at, cx);
            }
            LiveCmd::Retype(k) => {
                if !l.retype_mark(k) {
                    return;
                }
                self.meet.engine.set_marks(&l.bookmarks);
            }
            LiveCmd::Note(text) if l.is_active() => {
                let text: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
                if text.is_empty() {
                    return;
                }
                let at = self.meet.engine.elapsed_ms();
                let id = l.mark(at, BookmarkType::Note);
                if let Some(b) = l.bookmarks.last_mut() {
                    b.label = text.chars().take(meeting::BOOKMARK_LABEL_MAX).collect();
                }
                self.meet.engine.bookmark(BookmarkType::Note);
                self.meet.engine.set_marks(&l.bookmarks);
                self.meet_mark_confirm(id, at, cx);
            }
            LiveCmd::Dismiss(a) => l.dismiss_alert(a),
            LiveCmd::Mute { mic, on } if l.is_active() && (if mic { l.mic_on } else { l.system_on }) => {
                crate::diag::info("meetings: track mute changed", &[("track", if mic { "mic" } else { "system_audio" }.into()), ("muted", on.into())]);
                self.meet.engine.set_muted(mic, on);
                l.set_muted(mic, on);
            }
            LiveCmd::Stop if l.is_active() => {
                crate::diag::info("meetings: stopped by the user", &[("ms", self.meet.engine.elapsed_ms().into()), ("bookmarks", l.bookmarks.len().into())]);
                self.meet.engine.stop();
                l.phase = Phase::Processing;
            }
            _ => return,
        }
        self.meet_sync_views(cx);
    }

    /// The confirmation of a bookmark just made: a toast in the main window with its type to change (the
    /// floating window shows the same from [`Live::mark`]), for a few seconds.
    fn meet_mark_confirm(&mut self, id: String, at_ms: i64, cx: &mut Context<Self>) {
        const SHOW: Duration = Duration::from_secs(6);
        if let Some(old) = self.meet.mark_toast.take() {
            self.dismiss_toast(old, cx);
        }
        let extra: crate::toasts::ToastExtra = std::rc::Rc::new(|this: &FolioApp, cx: &mut Context<FolioApp>| {
            let m = this.meet.live.as_ref()?.mark.clone()?;
            let t = tokens(cx).clone();
            Some(
                crate::meetings_ui::bookmark_kind_chips(&t, "toast-mark", m.kind, |k| Box::new(cx.listener(move |this, _, _, cx| this.meet_live_cmd(LiveCmd::Retype(k), cx))))
                    .into_any_element(),
            )
        });
        let what = if self.meet.live.as_ref().and_then(|l| l.bookmarks.last()).is_some_and(|b| b.id == id && !b.label.is_empty()) { folio_i18n::tr!("meet-glue-note") } else { folio_i18n::tr!("meet-glue-marker") };
        let toast = self.toast_with(folio_i18n::tr!("meet-glue-marker-at", what = what.as_str(), time = meeting::clock(at_ms)), folio_ui::overlays::ToastTone::Success, extra, SHOW, cx);
        self.meet.mark_toast = Some(toast);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SHOW).await;
            this.update(cx, |this, cx| {
                if let Some(l) = this.meet.live.as_mut() {
                    l.end_mark(&id);
                }
                if this.meet.mark_toast == Some(toast) {
                    this.meet.mark_toast = None;
                }
                this.meet_sync_views(cx);
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn meet_start_poll(&mut self, cx: &mut Context<Self>) {
        self.meet.poll = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(120)).await;
                let keep = this
                    .update(cx, |this, cx| {
                        let events = this.meet.engine.poll();
                        let elapsed = this.meet.engine.elapsed_ms();
                        let Some(l) = this.meet.live.as_mut() else { return false };
                        if l.is_active() {
                            l.elapsed_ms = elapsed;
                        }
                        for e in events {
                            l.apply(e);
                        }
                        let reminder = l.due_reminder().map(|h| (h, l.title.clone()));
                        let recognise = l.voices == crate::meeting_live::VoicesStep::Pending;
                        let done = l.phase == Phase::Done;
                        let failed = l.phase == Phase::Failed;
                        if let Some((h, title)) = reminder {
                            let what = if title.trim().is_empty() { folio_i18n::tr!("meet-glue-the-meeting") } else { format!("“{}”", title.trim()) };
                            this.toast(folio_i18n::tr!("meet-glue-long-reminder", hours = h as i64, what = what.as_str()), folio_ui::overlays::ToastTone::Neutral, None, cx);
                        }
                        if recognise {
                            this.voices_recognise_live(cx);
                        }
                        if !this.meet_far_tick(cx) {
                            this.meet_sync_views(cx);
                            return false;
                        }
                        if done {
                            this.meet_finish(cx);
                        } else if failed {
                            this.meet_failed(cx);
                        }
                        this.meet_sync_views(cx);
                        !(done || failed)
                    })
                    .unwrap_or(false);
                if !keep {
                    break;
                }
            }
        }));
    }

    /// The engine finished: store the transcript, times and bookmarks in the block.
    fn meet_finish(&mut self, cx: &mut Context<Self>) {
        let Some(l) = self.meet.live.clone() else { return };
        let Some((mut segs, audio, dur)) = l.result.clone() else { return };
        let (page_id, block_id) = (l.page_id.clone(), l.block_id.clone());
        let (Some(db), Some(writer)) = (self.db.clone(), self.writer.clone()) else { return };
        let started = l.started_ms;
        let bookmarks = l.bookmarks.clone();
        let title = l.title.clone();
        let model = self.meet.engine.model_name().unwrap_or_default();
        crate::diag::info("meetings: saving the result", &[("page", crate::diag::text(&page_id)), ("lines", segs.len().into()), ("bookmarks", bookmarks.len().into()), ("ms", dur.into()), ("with_audio", audio.is_some().into()), ("model", crate::diag::text(&model))]);
        cx.spawn(async move |this, cx| {
            let (p2, b2) = (page_id.clone(), block_id.clone());
            let block = cx
                .background_spawn(async move { open_reader(&db).and_then(|s| s.load_blocks(&p2)).ok().and_then(|bs| bs.into_iter().find(|b| b.id == b2)) })
                .await;
            let Some(mut b) = block else {
                crate::diag::error("meetings: meeting block is gone at save time", &[("page", crate::diag::text(&page_id)), ("block", crate::diag::text(&block_id)), ("lines", segs.len().into())]);
                return;
            };
            // Transcribed again: nothing heard does not empty what there was, nor is its summary written over.
            let was = Meeting::from_block(&b);
            let summed = was.as_ref().is_some_and(|m| !m.summary.is_empty());
            let names = meeting::keep_names(was.as_ref().map_or(&[], |m| &m.segments), &mut segs);
            if !segs.is_empty() || b.text.trim().is_empty() {
                meeting::store_recording(&mut b, &segs, started, dur, &model);
            }
            // «Voces conocidas»: the recognised speakers' names go on their lines
            let voices_arrived = match &l.voices {
                crate::meeting_live::VoicesStep::Done(a) => {
                    crate::voices::apply_known(&mut b, a, &names);
                    !a.is_empty()
                }
                _ => false,
            };
            for bm in &bookmarks {
                meeting::add_bookmark(&mut b, bm);
            }
            // The audio goes into the notebook as an attachment (encrypted when the notebook is); the
            // engine's plaintext copy is deleted only once it is stored.
            let mut stored_ok = audio.is_none();
            if let Some(a) = audio {
                let (w2, p3, b3) = (writer.clone(), page_id.clone(), block_id.clone());
                let r = cx
                    .background_spawn(async move {
                        let path = std::path::PathBuf::from(a);
                        let (st, _) = crate::attach::on_writer(&w2, move |s| crate::attach::add_any_file(s, &path))?;
                        crate::attach::record_ref(&w2, st.hash.clone(), p3, b3);
                        anyhow::Ok(st.path)
                    })
                    .await;
                match r {
                    Ok(url) => {
                        b.extra.insert("url".into(), url.into());
                        stored_ok = true;
                    }
                    Err(e) => crate::diag::error("meetings: could not save the audio in the notebook", &[("error", crate::diag::err(&e)), ("audio_ms", dur.into())]),
                }
            }
            this.update(cx, |this, cx| {
                if stored_ok {
                    this.meet.engine.release();
                } else {
                    this.sidebar_message = Some((folio_i18n::tr!("meet-glue-audio-not-stored").into(), true));
                }
                this.meet_write_block(&page_id, b.clone(), cx);
                // the notes page's meeting card must show what was just written, not the empty block it loaded
                this.page.update(cx, |p, cx| p.end_editing(None, cx));
                this.meet_reopen_page(&page_id, cx);
                if this.screens.main == MainView::Meeting && this.meet.page.read(cx).page_id() == page_id {
                    let t = this.rows.iter().find(|r| r.id == page_id).map(|r| r.title.to_string()).unwrap_or(title);
                    let url = b.extra.get("url").and_then(|v| v.as_str()).map(str::to_string);
                    this.meet.page.update(cx, |p, cx| p.set_meeting(&page_id, &t, b.clone(), Clock::now(), cx));
                    if let Some(u) = url {
                        this.meet_load_audio(page_id.clone(), u, cx);
                    }
                    if voices_arrived {
                        this.voices_reload_page(true, cx);
                    }
                }
                this.meet.hub.update(cx, |h, cx| h.set_live(None, cx));
                this.meet_load(cx);
                // Quill writes the summary now, if its provider is on this computer (never to the cloud unasked)
                if !summed {
                    this.quill_after_recording(&page_id, &b, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn meet_failed(&mut self, cx: &mut Context<Self>) {
        if let Some(e) = self.meet.live.as_ref().and_then(|l| l.failed.clone()) {
            crate::diag::error("meetings: recording ended with an error", &[("error", crate::diag::text(format!("{e:?}")))]);
            self.meet.problems.push(e);
        }
        cx.notify();
    }

    /// Push the live state to every place that shows it.
    pub(crate) fn meet_sync_views(&mut self, cx: &mut Context<Self>) {
        crate::meeting_settings::set_recording_model(if self.meet.busy() { self.meet.engine.model_name() } else { None });
        let live = self.meet.live.clone();
        let info = live.as_ref().filter(|l| l.is_active() || l.is_processing()).map(|l| LiveInfo {
            title: l.title.clone(),
            elapsed_ms: l.elapsed_ms,
            bookmarks: l.bookmarks.len(),
            level: l.mic.max(l.system),
            paused: l.phase == Phase::Paused,
            mic_muted: l.mic_on && l.mic_muted,
            system_muted: l.system_on && l.system_muted,
            page_id: l.page_id.clone(),
        });
        crate::meeting_card::set_live(live.as_ref().filter(|l| l.is_active() || l.is_processing()).map(|l| (l.block_id.clone(), l.is_processing())));
        self.meet.hub.update(cx, |h, cx| h.set_live(info, cx));
        if self.screens.main == MainView::Meeting {
            let same = live.as_ref().is_some_and(|l| l.page_id == self.meet.page.read(cx).page_id());
            self.meet.page.update(cx, |p, cx| p.set_live(if same { live.clone() } else { None }, cx));
        }
        if let Some(h) = self.meet.popup {
            let l = live.clone();
            if h.update(cx, |v, _, cx| v.set_live(l, cx)).is_err() {
                self.meet.popup = None;
            }
        }
        if live.as_ref().is_none_or(|l| !l.is_active()) && self.meet.popup_auto {
            self.meet_close_popup(cx);
        }
        self.cal_meet_sync(cx);
        cx.notify();
    }

    /// The floating window, when it is open (the calendar's end-of-event question is shown in it too).
    pub(crate) fn meet_popup(&self) -> Option<WindowHandle<PopupView>> {
        self.meet.popup
    }

    // -- floating window -------------------------------------------------------------------------

    /// Hook the main window's focus once (called from the frame).
    pub(crate) fn meet_window_hooks(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        if self.meet.hooked {
            return;
        }
        self.meet.hooked = true;
        self.meet.main_window = Some(window.window_handle());
        cx.observe_window_activation(window, |this, window, cx| this.meet_activation(window.is_window_active(), cx)).detach();
        // Test hook: the main window is already inactive when the popup is wanted from the start.
    }

    fn meet_activation(&mut self, active: bool, cx: &mut Context<Self>) {
        if active {
            if self.meet.popup_auto {
                self.meet_close_popup(cx);
            }
            return;
        }
        if !self.meet.is_recording() && !self.meet.live.as_ref().is_some_and(|l| l.is_processing()) {
            return;
        }
        // Opening the popup activates nothing (it never takes focus), but another Folio window could be
        // the one in front: wait a beat and check that no window of ours is active.
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(250)).await;
            this.update(cx, |this, cx| {
                let any_active = cx.windows().iter().any(|w| w.update(cx, |_, window, _| window.is_window_active()).unwrap_or(false));
                let prefs = crate::meeting_prefs::get(cx);
                if !any_active && prefs.popup_on_blur && this.meet.popup.is_none() && !this.meet.popup_opening && this.meet.busy() {
                    this.meet_open_popup(true, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn meet_open_popup(&mut self, auto: bool, cx: &mut Context<Self>) {
        let Some(main) = self.meet.main_window else { return };
        let prefs = crate::meeting_prefs::get(cx);
        let weak = cx.entity().downgrade();
        let live = self.meet.live.clone();
        let task = crate::meeting_popup::open(weak, main, live, prefs.popup_collapsed, prefs.popup_on_top, None, cx);
        self.meet.popup_auto = auto;
        self.meet.popup_opening = true;
        cx.spawn(async move |this, cx| {
            let h = task.await.ok();
            this.update(cx, |this, cx| {
                this.meet.popup_opening = false;
                match h {
                    Some(h) if this.meet.busy() => {
                        this.meet.popup = Some(h);
                        this.meet_sync_views(cx);
                    }
                    Some(h) => {
                        h.update(cx, |_, window, _| window.remove_window()).ok();
                    }
                    None => {}
                }
            })
            .ok();
        })
        .detach();
    }

    /// Open the floating window again at `at` (gpui cannot move a window): the calendar's question made it
    /// taller than the room under it. It comes back open, showing the question.
    pub(crate) fn meet_reopen_popup(&mut self, at: gpui::Bounds<gpui::Pixels>, ask: Option<crate::cal_meet::Ask>, cx: &mut Context<Self>) {
        let (Some(main), Some(old)) = (self.meet.main_window, self.meet.popup.take()) else { return };
        let fold_after = old.update(cx, |v, _, _| v.fold_after_ask()).unwrap_or(false);
        old.update(cx, |_, window, _| window.remove_window()).ok();
        let prefs = crate::meeting_prefs::get(cx);
        let weak = cx.entity().downgrade();
        let task = crate::meeting_popup::open(weak, main, self.meet.live.clone(), false, prefs.popup_on_top, Some(at), cx);
        self.meet.popup_opening = true;
        cx.spawn(async move |this, cx| {
            let h = task.await.ok();
            this.update(cx, |this, cx| {
                this.meet.popup_opening = false;
                match h {
                    Some(h) if this.meet.busy() => {
                        h.update(cx, |v, _, _| v.take_ask_state(ask, fold_after)).ok();
                        this.meet.popup = Some(h);
                        this.meet_sync_views(cx);
                    }
                    Some(h) => {
                        h.update(cx, |_, window, _| window.remove_window()).ok();
                    }
                    None => {}
                }
            })
            .ok();
        })
        .detach();
    }

    fn meet_close_popup(&mut self, cx: &mut Context<Self>) {
        if let Some(h) = self.meet.popup.take() {
            h.update(cx, |_, window, _| window.remove_window()).ok();
        }
        self.meet.popup_auto = false;
    }

    /// "Abrir en Folio" in the popup: bring the main window forward.
    pub(crate) fn meet_focus_main(&mut self, main: AnyWindowHandle, cx: &mut Context<Self>) {
        cx.activate(true);
        main.update(cx, |_, window, _| window.activate_window()).ok();
        self.meet_close_popup(cx);
        self.meet_open_live(cx);
    }

    // -- tab-strip bar, nav dot, overlays ----------------------------------------------------------

    /// The recording bar for the tab strip (None when nothing records).
    pub(crate) fn meet_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let l = self.meet.live.as_ref().filter(|l| l.is_active() || l.is_processing())?;
        let t = tokens(cx).clone();
        // the end-of-event question hangs from it (`cal_meet.rs`)
        let asking = self.cal_meet_asking();
        let alert = l.alert();
        let warn = asking || alert.is_some();
        let shell = div()
            .id("meet-bar")
            .flex()
            .items_center()
            .gap(t.space_2)
            .h(t.control_md)
            .px(t.space_3)
            .rounded(t.radius_full)
            .border_1()
            .border_color(if warn { t.warning } else { t.border })
            .bg(if warn { t.warning_soft } else { t.surface });
        match l.phase {
            Phase::Processing => {
                let pct = (l.processing_fraction() * 100.).round() as i32;
                Some(
                    shell
                        .child(Icon::new(IconName::LoaderCircle).size(t.icon_sm).color(t.accent))
                        .child(div().text_size(t.text_sm).text_color(t.text_strong).child(SharedString::from(folio_i18n::tr!("meet-glue-processing", pct = pct as i64))))
                        .child(Button::new("bar-see", folio_i18n::tr!("meet-glue-see")).ghost().sm().on_click(cx.listener(|this, _, _, cx| this.meet_open_live(cx))))
                        .into_any_element(),
                )
            }
            Phase::Recording | Phase::Paused => {
                let paused = l.phase == Phase::Paused;
                let track = |mic: bool, cx: &mut Context<Self>| {
                    let (level, muted) = if mic { (l.mic, l.mic_muted) } else { (l.system, l.system_muted) };
                    crate::meetings_ui::track_toggle(&t, if mic { "bar-mute-mic" } else { "bar-mute-sys" }, mic, if paused { 0. } else { level }, muted, false, true)
                        .on_click(cx.listener(move |this, _, _, cx| this.meet_live_cmd(LiveCmd::Mute { mic, on: !muted }, cx)))
                };
                Some(
                    shell
                        .child(StatusDot::new(if paused { Tone::Warning } else { Tone::Danger }).pulsing(!paused))
                        .child(div().font_family(t.mono.clone()).text_size(t.text_sm).text_color(if paused { t.text_muted } else { t.text_strong }).child(SharedString::from(meeting::clock(l.elapsed_ms))))
                        .when(paused, |d| d.child(div().text_size(t.text_xs).text_color(t.warning).child(folio_i18n::tr!("meet-glue-paused"))))
                        .children(alert.map(|a| {
                            use crate::meeting_live::Alert;
                            let (icon, text, _) = crate::meetings_ui::alert_words(a);
                            let short = match a {
                                Alert::TalkingMuted => folio_i18n::tr!("meet-glue-short-muted"),
                                Alert::NoSystemAudio => folio_i18n::tr!("meet-glue-short-no-system"),
                                Alert::DiskLow => folio_i18n::tr!("meet-glue-short-disk"),
                                Alert::Long => folio_i18n::tr!("meet-glue-short-long"),
                            };
                            let tip = match a {
                                Alert::TalkingMuted => folio_i18n::tr!("meet-glue-tip-unmute", text = text),
                                Alert::NoSystemAudio | Alert::DiskLow | Alert::Long => folio_i18n::tr!("meet-glue-tip-hide", text = text),
                            };
                            let still = t.reduce_motion;
                            folio_ui::tap("bar-alert")
                                .flex()
                                .items_center()
                                .gap(t.space_1)
                                .px(t.space_1_5)
                                .rounded(t.radius_sm)
                                .cursor_pointer()
                                .text_size(t.text_xs)
                                .text_color(t.warning)
                                .hover(|s| s.bg(t.surface_hover))
                                .child(Icon::new(icon).size(t.icon_xs).color(t.warning))
                                .child(short)
                                .tooltip(folio_ui::primitives::Tooltip::text(tip))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let c = if a == Alert::TalkingMuted { LiveCmd::Mute { mic: true, on: false } } else { LiveCmd::Dismiss(a) };
                                    this.meet_live_cmd(c, cx)
                                }))
                                .with_animation("bar-alert-in", gpui::Animation::new(t.motion_base).with_easing(gpui::ease_out_quint()), move |d, v| if still { d } else { d.opacity(v) })
                        }))
                        .when(l.mic_on, |d| d.child(track(true, cx)))
                        .when(l.system_on, |d| d.child(track(false, cx)))
                        .child(
                            IconButton::new("bar-pause", if paused { IconName::Play } else { IconName::Pause })
                                .sm()
                                .tooltip(if paused { folio_i18n::tr!("meet-pop-resume") } else { folio_i18n::tr!("meet-pop-pause") })
                                .on_click(cx.listener(move |this, _, _, cx| this.meet_live_cmd(if paused { LiveCmd::Resume } else { LiveCmd::Pause }, cx))),
                        )
                        .child(IconButton::new("bar-mark", IconName::Pin).sm().tooltip(folio_i18n::tr!("meet-glue-add-marker")).on_click(cx.listener(|this, _, _, cx| this.meet_live_cmd(LiveCmd::Bookmark(BookmarkType::Important), cx))))
                        .child(IconButton::new("bar-stop", IconName::Square).sm().tooltip(folio_i18n::tr!("meet-glue-stop")).on_click(cx.listener(|this, _, _, cx| this.meet_live_cmd(LiveCmd::Stop, cx))))
                        .child(div().w(px(1.)).h(px(16.)).bg(t.border))
                        .child(
                            div()
                                .id("bar-notes")
                                .flex()
                                .items_center()
                                .gap(t.space_1_5)
                                .px(t.space_1)
                                .cursor_pointer()
                                .text_size(t.text_sm)
                                .text_color(t.text_secondary)
                                .child(Icon::new(IconName::FileText).size(t.icon_sm).color(t.text_faint))
                                .child(folio_i18n::tr!("meet-glue-notes"))
                                .on_click(cx.listener(|this, _, _, cx| this.meet_open_live(cx))),
                        )
                        .into_any_element(),
                )
            }
            _ => None,
        }
    }

    /// Dialogs over the whole window: the pre-flight sheet.
    pub(crate) fn meet_overlays(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(sheet) = self.meet.sheet.as_ref() else { return Vec::new() };
        let t = tokens(cx).clone();
        let st = &sheet.status;
        let installed = st.installed;
        let prefs = crate::meeting_prefs::get(cx);
        let open_pick = sheet.picker;
        let epoch = sheet.pick_epoch;
        // a list closed a moment ago is still drawn, leaving
        let leaving_pick = sheet.leaving.filter(|(_, until)| web_time::Instant::now() < *until).map(|(p, _)| p).filter(|p| open_pick != Some(*p));
        // A list floats over the content under its field: opaque, above everything, out of the layout.
        let float = {
            let t = t.clone();
            move |key: &'static str, pick: Pick, list: gpui::Div| -> Option<AnyElement> {
                let list = list.occlude().p(t.space_1).rounded(t.radius_md).border_1().border_color(t.border).bg(t.surface_raised).shadow_lg();
                let anim: AnyElement = if open_pick == Some(pick) {
                    slide_in(list, replay_id(format!("sheet-pick-{key}-in"), epoch), &t, Edge::Top, t.space_1, t.motion_fast).into_any_element()
                } else if leaving_pick == Some(pick) {
                    leave(list, replay_id(format!("sheet-pick-{key}-out"), epoch), &t, Edge::Top, t.space_1).into_any_element()
                } else {
                    return None;
                };
                Some(deferred(div().absolute().top_full().left_0().w_full().mt(t.space_1).child(anim)).with_priority(2).into_any_element())
            }
        };
        // A field that opens its list in place: the value with a chevron, and under it one row per
        // choice (the current one ticked). `options`: (stored value, label).
        let picker = |pick: Pick, icon: IconName, current: String, enabled: bool, options: Vec<(String, String)>, chosen: String, cx: &mut Context<Self>| {
            let open = open_pick == Some(pick) && enabled;
            let showing = enabled && (open || leaving_pick == Some(pick));
            let key = match pick {
                Pick::Mic => "mic",
                Pick::System => "sys",
                Pick::Language => "lang",
                Pick::Page => "page",
            };
            let field = div()
                .id(SharedString::from(format!("sheet-pick-{key}")))
                .flex()
                .items_center()
                .gap(t.space_2)
                .px(t.space_3)
                .h(t.control_md)
                .rounded(t.radius_md)
                .border_1()
                .border_color(if open { t.accent } else { t.border })
                .text_size(t.text_sm)
                .text_color(if enabled { t.text } else { t.text_faint })
                .child(Icon::new(icon).size(t.icon_sm).color(t.text_faint))
                .child(div().flex_1().min_w_0().truncate().child(SharedString::from(current)))
                .when(enabled, |d| {
                    d.cursor_pointer()
                        .hover(|s| s.bg(t.surface_hover))
                        .child(Icon::new(if open { IconName::ChevronUp } else { IconName::ChevronDown }).size(t.icon_sm).color(t.text_faint))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let now = this.meet.sheet.as_ref().and_then(|s| s.picker);
                            this.meet_set_picker(if now == Some(pick) { None } else { Some(pick) }, cx);
                        }))
                });
            let list = showing.then(|| {
                let rows = options.into_iter().enumerate().map(|(i, (value, label))| {
                    let on = value == chosen;
                    folio_ui::tap(SharedString::from(format!("sheet-pick-{key}-{i}")))
                        .flex()
                        .items_center()
                        .gap(t.space_2)
                        .px(t.space_3)
                        .h(t.control_md)
                        .rounded(t.radius_sm)
                        .text_size(t.text_sm)
                        .text_color(if on { t.text_strong } else { t.text })
                        .cursor_pointer()
                        .hover(|s| s.bg(t.surface_hover))
                        .child(div().flex_1().min_w_0().truncate().child(SharedString::from(label)))
                        .children(on.then(|| Icon::new(IconName::Check).size(t.icon_sm).color(t.accent)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let v = value.clone();
                            crate::meeting_prefs::update(cx, |p| match pick {
                                Pick::Mic => p.mic = v,
                                Pick::System => p.system = v,
                                Pick::Language => p.language = v,
                                Pick::Page => {}
                            });
                            this.meet_set_picker(None, cx);
                        }))
                });
                float(key, pick, div().flex().flex_col().children(rows)).unwrap_or_else(|| div().into_any_element())
            });
            div().relative().child(field).children(list)
        };
        // the devices of a card: "" is the system default (the engine lists it first)
        let device_options = |devices: &Vec<String>| {
            let mut v = vec![(String::new(), match devices.first() {
                Some(d) => folio_i18n::tr!("meet-glue-default-system", name = d.as_str()),
                None => folio_i18n::tr!("meet-glue-default-system-plain"),
            })];
            v.extend(devices.iter().map(|d| (d.clone(), d.clone())));
            v
        };
        // a source switched off, or not measured yet, rests (as the live bars do, a plain meter in reduced motion too)
        let card = |id: &'static str, icon: IconName, title: &'static str, on: bool, level: f32, devices: &Vec<String>, sub: &'static str, set: fn(&mut Sheet, bool), cx: &mut Context<Self>| {
            let level = if on { level } else { 0. };
            // the device chosen here or in Settings when it is plugged in, else the system default (listed first)
            let (pick, want) = if id == "sheet-mic" { (Pick::Mic, &prefs.mic) } else { (Pick::System, &prefs.system) };
            let chosen = devices.iter().find(|d| !want.is_empty() && *d == want).cloned().unwrap_or_default();
            let device = if chosen.is_empty() { devices.first().cloned() } else { Some(chosen.clone()) };
            let field = picker(
                pick,
                icon,
                device.clone().unwrap_or_else(|| folio_i18n::tr!("meet-glue-engine-not-installed")),
                device.is_some() && on,
                device_options(devices),
                chosen,
                cx,
            );
            div()
                .id(id)
                .w_full()
                .flex()
                .gap(t.space_3)
                .p(t.space_3_5)
                .rounded(t.radius_lg)
                .border_1()
                .border_color(t.border)
                .bg(t.surface)
                .child(div().flex_none().size(t.control_lg).rounded(t.radius_md).flex().items_center().justify_center().bg(t.accent_soft).child(Icon::new(icon).size(t.icon_md).color(t.accent)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(t.space_2)
                        .child(
                            div().flex().items_center().justify_between().child(div().font_weight(gpui::FontWeight::SEMIBOLD).text_color(t.text_strong).child(title)).child(
                                Switch::new(SharedString::from(format!("{id}-sw")), on).disabled(!installed).on_change({
                                    let me = cx.entity();
                                    move |v, _, app| me.update(app, |this, cx| {
                                        if let Some(s) = this.meet.sheet.as_mut() {
                                            set(s, v);
                                        }
                                        cx.notify();
                                    })
                                }),
                            ),
                        )
                        .child(field)
                        .child(div().flex().flex_wrap().gap_x(t.space_2).items_center().justify_between().child(level_bars(&t, level, 40, Tone::Accent, px(10.))).child(div().text_size(t.text_xs).text_color(t.text_faint).child(if installed { sub } else { folio_i18n::tr_static!("meet-glue-no-signal") }))),
                )
        };
        let far = crate::meet_far::chosen(cx);
        let places = self.meet_far_places(st.model.as_ref().is_some_and(|m| m.uses_gpu), &t, cx);
        // (with both places to choose from, the model is only said when it is missing)
        let model = (places.is_none() || !far && st.model.as_ref().is_none_or(|m| !m.ready)).then(|| {
            let (title, line, tag, tone_ok) = match &st.model {
                Some(m) => (m.name.clone(), if m.ready { folio_i18n::tr!("meet-glue-model-ready", mb = m.size_mb as i64) } else { folio_i18n::tr!("meet-glue-model-will-download", mb = m.size_mb as i64) }, crate::meeting_prefs::get(cx).auto_model.then(|| if m.uses_gpu { folio_i18n::tr!("meet-glue-auto-gpu") } else { folio_i18n::tr!("meet-glue-auto") }), m.ready),
                None => (folio_i18n::tr!("meet-glue-engine-missing-title"), folio_i18n::tr!("meet-glue-engine-missing-body"), Some(folio_i18n::tr!("meet-glue-unavailable")), false),
            };
            div()
                .w_full()
                .flex()
                .gap(t.space_3)
                .p(t.space_3_5)
                .rounded(t.radius_lg)
                .border_1()
                .border_color(t.border)
                .bg(t.surface)
                .child(div().flex_none().size(t.control_lg).rounded(t.radius_md).flex().items_center().justify_center().bg(t.chip).child(Icon::new(IconName::Monitor).size(t.icon_md).color(t.text_muted)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(t.space_1)
                        .child(div().flex().flex_wrap().items_center().gap(t.space_2).children(tag.map(Chip::new)).child(div().font_weight(gpui::FontWeight::SEMIBOLD).text_color(t.text_strong).child(SharedString::from(title))))
                        .child(div().w_full().text_size(t.text_sm).text_color(t.text_muted).child(SharedString::from(st.hardware.clone().unwrap_or_default())))
                        .child(div().w_full().text_size(t.text_sm).text_color(if tone_ok { t.accent_text } else { t.text_muted }).child(SharedString::from(line)))
                        .children(st.model.as_ref().filter(|m| !m.ready).and_then(|m| folio_meeting::models::CATALOG.iter().find(|s| s.name == m.name)).map(|spec| model_download_row(&t, spec, self.meet_live_too(spec, cx), cx))),
                )
                .into_any_element()
        });
        let consent = div()
            .flex()
            .items_start()
            .gap(t.space_3)
            .p(t.space_3_5)
            .rounded(t.radius_lg)
            .border_1()
            .border_color(t.info_border)
            .bg(t.info_soft)
            .text_size(t.text_sm)
            .text_color(t.text_secondary)
            .child(Icon::new(IconName::ShieldCheck).size(t.icon_md).color(t.info))
            .child(
                div().flex_1().min_w_0().child(
                    div()
                        .w_full()
                        .child(div().font_weight(gpui::FontWeight::SEMIBOLD).text_color(t.text_strong).child(folio_i18n::tr!("meet-glue-consent-title")))
                        .child(match (self.cloud.read(cx).syncs_open(), crate::meeting_prefs::get(cx).upload_audio) {
                            _ if far => folio_i18n::tr!("meet-far-consent"),
                            (true, true) => folio_i18n::tr!("meet-glue-consent-synced-audio"),
                            (true, false) => folio_i18n::tr!("meet-glue-consent-synced"),
                            _ => folio_i18n::tr!("meet-glue-consent-body"),
                        }),
                ),
            );
        let mut problems: Vec<AnyElement> = Vec::new();
        // the missing model has its own download row in the model card
        for p in st.problems.iter().filter(|p| **p != EngineError::NotInstalled && !matches!(p, EngineError::ModelMissing { .. }) && !(far && **p == EngineError::NoGpu)) {
            problems.push(problem_card(&t, "sheet-problem", p, vec![]));
        }
        if let Some(e) = &sheet.error {
            problems.push(problem_card(&t, "sheet-error", e, vec![]));
        }
        let sheet_langs = sheet_langs();
        let lang_now = sheet_langs.iter().find(|(k, _)| *k == prefs.language).unwrap_or(&sheet_langs[0]);
        let lang_field = picker(
            Pick::Language,
            IconName::Type,
            lang_now.1.clone(),
            true,
            sheet_langs.iter().map(|(k, l)| (k.to_string(), l.clone())).collect(),
            lang_now.0.to_string(),
            cx,
        );
        let page_field = {
            let open = open_pick == Some(Pick::Page);
            let showing = open || leaving_pick == Some(Pick::Page);
            let label = match &sheet.page {
                Some((_, title)) if title.trim().is_empty() => folio_i18n::tr!("common-untitled"),
                Some((_, title)) => title.clone(),
                None => folio_i18n::tr!("meet-glue-create-page", folder = meetings_folder_name().as_str()),
            };
            let field = folio_ui::tap("sheet-pick-page")
                .flex()
                .items_center()
                .gap(t.space_2)
                .px(t.space_3)
                .h(t.control_md)
                .rounded(t.radius_md)
                .border_1()
                .border_color(if open { t.accent } else { t.border })
                .text_size(t.text_sm)
                .text_color(t.text)
                .cursor_pointer()
                .hover(|s| s.bg(t.surface_hover))
                .child(Icon::new(IconName::FileText).size(t.icon_sm).color(t.text_faint))
                .child(div().flex_1().min_w_0().truncate().child(SharedString::from(label)))
                .child(Icon::new(if open { IconName::ChevronUp } else { IconName::ChevronDown }).size(t.icon_sm).color(t.text_faint))
                .on_click(cx.listener(|this, _, _, cx| {
                    let now = this.meet.sheet.as_ref().and_then(|s| s.picker);
                    this.meet_set_picker(if now == Some(Pick::Page) { None } else { Some(Pick::Page) }, cx);
                }));
            let list = showing.then(|| {
                let pages = self.meet_page_rows(cx);
                let loaded = sheet.pages.is_some();
                let hi = sheet.page_hi;
                let on_id = sheet.page.as_ref().map(|(id, _)| id.clone());
                let row = |ix: usize, label: String, note: Option<&'static str>, enabled: bool, on: bool, cx: &mut Context<Self>| {
                    div()
                        .id(SharedString::from(format!("sheet-page-{ix}")))
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(t.space_2)
                        .px(t.space_3)
                        .h(t.control_md)
                        .rounded(t.radius_sm)
                        .text_size(t.text_sm)
                        .text_color(if !enabled { t.text_faint } else if on { t.text_strong } else { t.text })
                        .when(hi == ix && enabled, |d| d.bg(t.accent_soft))
                        .when(enabled, |d| {
                            d.cursor_pointer().hover(|s| s.bg(t.surface_hover)).on_click(cx.listener(move |this, _, _, cx| this.meet_choose_page(ix, cx)))
                        })
                        .child(div().flex_1().min_w_0().truncate().child(SharedString::from(label)))
                        .children(note.map(|n| div().flex_none().text_size(t.text_xs).text_color(t.text_faint).child(n)))
                        .children(on.then(|| Icon::new(IconName::Check).size(t.icon_sm).color(t.accent)))
                };
                let mut rows = vec![row(0, folio_i18n::tr!("meet-glue-create-page", folder = meetings_folder_name().as_str()), None, true, sheet.page.is_none(), cx)];
                for (i, p) in pages.iter().enumerate() {
                    let title = if p.title.trim().is_empty() { folio_i18n::tr!("common-untitled") } else { p.title.clone() };
                    rows.push(row(i + 1, title, p.has_meeting.then_some(folio_i18n::tr_static!("meet-glue-already-has-meeting")), !p.has_meeting, on_id.as_deref() == Some(p.id.as_str()), cx));
                }
                let empty = (pages.is_empty())
                    .then(|| div().px(t.space_3).py(t.space_2).text_size(t.text_sm).text_color(t.text_faint).child(if loaded { folio_i18n::tr!("meet-glue-no-pages") } else { folio_i18n::tr!("meet-glue-loading-pages") }));
                let list = div()
                    .flex()
                    .flex_col()
                    .gap(t.space_1)
                    .child(div().flex_none().child(self.meet.sheet_search.clone()))
                    .child(
                        div()
                            .id("sheet-page-rows")
                            .flex()
                            .flex_col()
                            .max_h(px(220.))
                            .overflow_y_scroll()
                            .track_scroll(&self.meet.sheet_page_scroll)
                            .children(rows)
                            .children(empty),
                    );
                float("page", Pick::Page, list).unwrap_or_else(|| div().into_any_element())
            });
            div().relative().child(field).children(list)
        };
        let (mic_level, sys_level) = sheet.levels.unwrap_or_default();
        let mic_card = card("sheet-mic", IconName::Mic, folio_i18n::tr_static!("meet-glue-mic-card"), sheet.mic, mic_level, &st.mic_devices, folio_i18n::tr_static!("meet-glue-mic-sub"), |s, v| s.mic = v, cx);
        let sys_card = card("sheet-sys", IconName::Volume2, folio_i18n::tr_static!("meet-glue-sys-card"), sheet.system, sys_level, &st.system_devices, folio_i18n::tr_static!("meet-glue-sys-sub"), |s, v| s.system = v, cx);
        let scroll = div()
            .id("meet-sheet-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(t.space_3)
            .p(t.space_5)
            .child(div().flex().items_center().gap(t.space_2).text_size(t.text_xs).text_color(t.text_muted).child(Icon::new(IconName::Video).size(t.icon_xs).color(t.text_muted)).child(folio_i18n::tr!("meet-glue-sheet-header")))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(t.space_1_5)
                    .child(div().text_size(t.text_sm).text_color(t.text_secondary).child(folio_i18n::tr!("meet-glue-sheet-title")))
                    .child(self.meet.sheet_title.clone()),
            )
            .child(
                div()
                    .flex()
                    .when(t.phone.is_some(), |d| d.flex_col())
                    .gap(t.space_3)
                    .child(div().flex_1().min_w_0().flex().flex_col().gap(t.space_1_5).child(div().text_size(t.text_sm).text_color(t.text_secondary).child(folio_i18n::tr!("meet-glue-sheet-page"))).child(page_field))
                    .child(div().flex_1().min_w_0().flex().flex_col().gap(t.space_1_5).child(div().text_size(t.text_sm).text_color(t.text_secondary).child(folio_i18n::tr!("meet-glue-sheet-language"))).child(lang_field)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_size(t.text_sm).text_color(t.text_secondary).child(folio_i18n::tr!("meet-glue-sheet-what")))
                    .children(sources_hint(sheet.mic, sheet.system).map(|h| {
                        div().flex().items_center().gap(t.space_1_5).text_size(t.text_sm).text_color(t.danger_text).child(Icon::new(IconName::CircleAlert).size(t.icon_sm).color(t.danger_text)).child(h)
                    })),
            )
            .child(mic_card)
            .child(sys_card)
            .child(div().text_size(t.text_sm).text_color(t.text_secondary).child(folio_i18n::tr!("meet-glue-sheet-transcription")))
            .children(places)
            .children(model)
            .children(problems)
            .child(consent);
        let footer = 
                div()
                    .flex()
                    .when(t.phone.is_some(), |d| d.flex_col().items_start().gap(t.space_3))
                    .when(t.phone.is_none(), |d| d.items_center())
                    .justify_between()
                    .child(if far {
                        fade_in(
                            div().flex().items_center().gap(t.space_2).text_size(t.text_sm).text_color(t.text_muted).child(Icon::new(IconName::Droplet).size(t.icon_sm).color(t.accent_text)).child(folio_i18n::tr!("meet-far-leaves")),
                            "sheet-leaves",
                            &t,
                        )
                        .into_any_element()
                    } else {
                        Checkbox::new("sheet-live", sheet.live).label(folio_i18n::tr!("meet-glue-sheet-live")).on_change({
                            let me = cx.entity();
                            move |v, _, app| {
                                me.update(app, |this, cx| {
                                    if let Some(s) = this.meet.sheet.as_mut() {
                                        s.live = v;
                                    }
                                    cx.notify();
                                })
                            }
                        })
                        .into_any_element()
                    })
                    .child(
                        div()
                            .flex()
                            .when(t.phone.is_some(), |d| d.w_full().justify_end())
                            .gap(t.space_2)
                            .child(Button::new("sheet-cancel", folio_i18n::tr!("common-cancel")).outline().on_click(cx.listener(|this, _, _, cx| this.meet_close_sheet(cx))))
                            .child(Button::new("sheet-go", folio_i18n::tr!("meet-glue-sheet-start")).primary().icon(IconName::Circle).disabled(!start_enabled(installed, far || st.model.as_ref().is_none_or(|m| m.ready), sheet.mic, sheet.system)).on_click(cx.listener(|this, _, _, cx| this.meet_start(cx)))),
                    );
        // The sheet never outgrows the window: its height is capped by the backdrop's (less a margin) and
        // only the body scrolls, so the title and the footer stay in reach.
        let body = div()
            .id("meet-sheet")
            .w(px(if t.phone.is_some() { 640. } else { 540. }))
            .max_w_full()
            .max_h_full()
            .flex()
            .flex_col()
            .rounded(t.radius_lg)
            .border_1()
            .border_color(t.border)
            .bg(t.surface_raised)
            .shadow_lg()
            .capture_any_mouse_down(|_, window, _| window.prevent_default())
            .on_click(|_, _, cx| cx.stop_propagation())
            .on_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, _, cx| {
                let paging = this.meet.sheet.as_ref().is_some_and(|s| s.picker == Some(Pick::Page));
                match ev.keystroke.key.as_str() {
                    "escape" => this.meet_sheet_escape(cx),
                    "down" if paging => this.meet_page_step(true, cx),
                    "up" if paging => this.meet_page_step(false, cx),
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .child(scroll)
            .child(div().flex_none().px(t.space_5).py(t.space_3).border_t_1().border_color(t.border).child(footer));
        // A press outside the open list closes it and goes no further (not to the controls under it).
        let catcher = open_pick.map(|_| {
            deferred(
                div()
                    .id("sheet-pick-catcher")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .occlude()
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| this.meet_set_picker(None, cx))),
            )
            .with_priority(1)
        });
        if t.phone.is_none() {
            // In the right column: the app behind can be used while it is filled in.
            let column = div()
                .absolute()
                .top(t.tab_strip_height + t.space_2)
                .bottom(t.status_bar_height + t.space_2)
                .right(t.space_2)
                .max_w_full()
                .occlude()
                .child(slide_in(body.h_full(), SharedString::from("meet-sheet-in"), &t, Edge::Right, t.space_4, t.motion_slow))
                .children(catcher);
            return vec![column.into_any_element()];
        }
        let backdrop = div()
            .id("meet-sheet-backdrop")
            .absolute()
            .size_full()
            // nothing behind the dialog reacts: not to clicks and not to the wheel
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .p(t.space_6)
            .bg(t.backdrop)
            .on_click(cx.listener(|this, _, _, cx| this.meet_close_sheet(cx)))
            .child(slide_in(body, SharedString::from("meet-sheet-in"), &t, Edge::Bottom, t.space_4, t.motion_slow))
            .children(catcher);
        vec![fade_in(backdrop, "meet-sheet-fade", &t).into_any_element()]
    }

    /// Cards for problems and recoverable recordings, shown at the top of the hub.
    pub(crate) fn meet_notices(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = tokens(cx).clone();
        let mut out = Vec::new();
        for r in &self.meet.recoverable {
            let (id1, id2, id3, far) = (r.session_id.clone(), r.session_id.clone(), r.session_id.clone(), r.far && crate::meet_far::offered(cx));
            out.push(
                div()
                    .id("recover-card")
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(t.space_3)
                    .child(
                        div()
                            .p(t.space_3_5)
                            .rounded(t.radius_lg)
                            .border_1()
                            .border_color(t.info_border)
                            .bg(t.info_soft)
                            .text_size(t.text_sm)
                            .text_color(t.text_secondary)
                            .child(div().font_weight(gpui::FontWeight::SEMIBOLD).text_color(t.text_strong).child(SharedString::from(if r.far { folio_i18n::tr!("meet-far-kept") } else { folio_i18n::tr!("meet-glue-kept-until", time = meeting::clock(r.kept_ms)) })))
                            .child(SharedString::from(if r.far { folio_i18n::tr!("meet-far-kept-of", title = r.title.as_str()) } else { folio_i18n::tr!("meet-glue-recover-msg", title = r.title.as_str()) })),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(t.space_2)
                            .children(far.then(|| Button::new("recover-far", folio_i18n::tr!("meet-far-go-on")).outline().sm().icon(IconName::Cloud).on_click(cx.listener(move |this, _, _, cx| this.meet_far_go(&id3, cx)))))
                            .child(Button::new("recover-go", if r.far { folio_i18n::tr!("meet-far-finish-here") } else { folio_i18n::tr!("meet-glue-recover-go") }).primary().sm().icon(IconName::RefreshCw).on_click(cx.listener(move |this, _, _, cx| this.meet_recover(&id1, cx))))
                            .child(text_action("recover-later", folio_i18n::tr!("meet-glue-recover-later"), cx.listener(move |this, _, _, cx| {
                                this.meet.recoverable.clear();
                                cx.notify();
                            })))
                            .child(text_action("recover-drop", folio_i18n::tr!("meet-glue-recover-drop"), cx.listener(move |this, _, _, cx| {
                                this.meet.engine.discard(&id2);
                                this.meet.recoverable.retain(|x| x.session_id != id2);
                                cx.notify();
                            }))),
                    )
                    .into_any_element(),
            );
        }
        for (i, p) in self.meet.problems.clone().iter().enumerate() {
            out.push(problem_card(&t, "hub-problem", p, vec![text_action(SharedString::from(format!("problem-ok-{i}")), folio_i18n::tr!("meet-glue-got-it"), cx.listener(move |this, _, _, cx| {
                if i < this.meet.problems.len() {
                    this.meet.problems.remove(i);
                }
                cx.notify();
            }))]));
        }
        out
    }

    /// Crash recovery: the engine finishes a recording it kept (transcribes what is missing, writes the
    /// audio) and the UI follows it like a normal one, into the meeting's own page (a new one in
    /// "Reuniones" when that page is gone).
    fn meet_recover(&mut self, id: &str, cx: &mut Context<Self>) {
        self.meet_resume(id, false, cx);
    }

    /// The same; `far`: Quill Cloud goes on with it, not the engine.
    pub(crate) fn meet_resume(&mut self, id: &str, far: bool, cx: &mut Context<Self>) {
        let Some(r) = self.meet.recoverable.iter().find(|r| r.session_id == id).cloned() else { return };
        let (Some(writer), Some(db)) = (self.writer.clone(), self.db.clone()) else { return };
        if self.meet.busy() {
            return;
        }
        if far && !self.meet_far_may(crate::meet_far::FarThen::Go(id.into()), cx) {
            return;
        }
        crate::diag::info("meetings: recovering an interrupted recording", &[("session", crate::diag::text(id)), ("kept_ms", r.kept_ms.into()), ("known_page", r.page_id.is_some().into())]);
        if far {
            self.meet.recoverable.retain(|x| x.session_id != id);
        } else if let Err(e) = self.meet.recover_kept(id, cx) {
            self.meet.problems.push(e);
            cx.notify();
            return;
        }
        let session = id.to_string();
        let known = r.page_id.clone().filter(|p| self.rows.iter().any(|x| x.id == *p)).zip(r.block_id.clone());
        let started = r.started_ms.unwrap_or_else(|| now_ms() - r.kept_ms);
        let title = r.title.clone();
        cx.spawn(async move |this, cx| {
            let fresh = known.is_none();
            let t2 = title.clone();
            let ids = match known {
                Some(k) => Ok(k),
                None => cx.background_spawn(async move { make_meeting_page(&writer, &db, &t2, Some(started), None) }).await,
            };
            this.update(cx, |this, cx| match ids {
                Ok((page_id, block_id)) => {
                    let mut l = Live::new(page_id.clone(), block_id, title, started, true);
                    l.phase = Phase::Processing;
                    l.elapsed_ms = r.kept_ms;
                    l.far = far.then(|| crate::meet_far::Far::new(session));
                    l.recognise = { let p = crate::meeting_prefs::get(cx); p.voices_recognise && p.speakers };
                    this.meet.live = Some(l);
                    if fresh {
                        this.meet_after_tree_open(page_id, cx);
                    } else {
                        this.meet_open(&page_id, None, None, cx);
                    }
                    this.meet_start_poll(cx);
                    this.meet_sync_views(cx);
                }
                Err(e) => {
                    this.sidebar_message = Some((folio_i18n::tr!("meet-glue-recover-page-failed", error = e.to_string()).into(), true));
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }
}

/// Download controls for a model that is not on disk: the button, then progress with pause, then
/// resume / retry. Settings uses the same row.
/// `also`: another that is downloaded after it, with the same button.
pub fn model_download_row<V: 'static>(t: &folio_ui::Tokens, spec: &'static folio_meeting::models::ModelSpec, also: Option<&'static folio_meeting::models::ModelSpec>, cx: &mut Context<V>) -> AnyElement {
    use crate::meeting_models::{self as mm, ModelState};
    let id = |s: &str| SharedString::from(format!("dl-{}-{s}", spec.id));
    let row = div().w_full().flex().items_center().gap(t.space_2).pt(t.space_1);
    let weak = cx.entity().downgrade();
    let poke = move |app: &mut gpui::App| {
        weak.update(app, |_, cx| cx.notify()).ok();
    };
    let p2 = poke.clone();
    match mm::state(spec) {
        ModelState::Ready => row.child(div().text_size(t.text_sm).text_color(t.accent_text).child(folio_i18n::tr!("meet-glue-dl-done"))).into_any_element(),
        ModelState::Downloading(done, total) => row
            .child(div().flex_1().child(ProgressBar::new(done as f32 / total.max(1) as f32).tone(Tone::Accent).animated("meet-job")))
            .child(div().text_size(t.text_xs).text_color(t.text_muted).child(SharedString::from(folio_i18n::tr!("meet-glue-dl-progress", done = mm::size_label(done), total = mm::size_label(total)))))
            .child(Button::new(id("pause"), folio_i18n::tr!("meet-glue-dl-pause")).outline().sm().icon(IconName::Pause).on_click(move |_, _, app| {
                mm::pause();
                poke(app);
            }))
            .into_any_element(),
        ModelState::Verifying => row
            .child(div().flex_1().child(ProgressBar::new(1.).tone(Tone::Accent).animated("meet-job")))
            .child(div().text_size(t.text_xs).text_color(t.text_muted).child(folio_i18n::tr!("meet-glue-dl-verifying")))
            .into_any_element(),
        _ if mm::queued(spec) => row.child(div().text_size(t.text_sm).text_color(t.text_muted).child(folio_i18n::tr!("meet-glue-dl-queued"))).into_any_element(),
        other => {
            let (label, note) = match &other {
                ModelState::Paused(done, total) => (folio_i18n::tr!("meet-glue-dl-resume", done = mm::size_label(*done), total = mm::size_label(*total)), None),
                ModelState::DiskLow(need, free) => (folio_i18n::tr!("meet-glue-dl-retry"), Some(folio_i18n::tr!("meet-lib-disk-low", need = *need as i64, free = *free as i64))),
                ModelState::Failed(e) => (folio_i18n::tr!("meet-glue-dl-retry"), Some(folio_i18n::tr!("meet-glue-dl-failed", error = e.as_str()))),
                _ => (folio_i18n::tr!("meet-glue-dl-start", size = mm::size_label(spec.bytes + also.map_or(0, |m| m.bytes))), None),
            };
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(t.space_1)
                .children(note.map(|n| div().text_size(t.text_xs).text_color(t.danger_text).child(SharedString::from(n))))
                .child(row.child(Button::new(id("go"), SharedString::from(label)).primary().sm().icon(IconName::Download).on_click(move |_, _, app| {
                    mm::download(spec);
                    if let Some(m) = also {
                        mm::download_after(std::slice::from_ref(m));
                    }
                    p2(app);
                })))
                .child(div().text_size(t.text_xs).text_color(t.text_faint).child(SharedString::from(if spec.url.is_some_and(|u| u.starts_with("https://github.com/")) {
                    folio_i18n::tr!("meet-glue-dl-from-sherpa")
                } else if crate::model_source::get().use_mirror {
                    folio_i18n::tr!("meet-glue-dl-from-mirror")
                } else if spec.id == folio_meeting::models::tiny().id {
                    folio_i18n::tr!("meet-glue-dl-from-telegram")
                } else {
                    folio_i18n::tr!("meet-glue-dl-from-hf")
                })))
                .into_any_element()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pg(id: &str, title: &str, edited: Option<i64>, has: bool) -> PagePick {
        PagePick { id: id.into(), title: title.into(), edited_ms: edited, has_meeting: has }
    }

    #[test]
    fn meetings_folder_is_the_one_in_the_mockup() {
        assert_eq!(MEETINGS_FOLDER, "Reuniones");
    }

    #[test]
    fn pages_are_filtered_by_title_and_ordered_newest_first_with_taken_ones_last() {
        let pages = vec![pg("a", "Plan de migración", Some(10), false), pg("b", "Reunión lunes", Some(50), true), pg("c", "Planificación", Some(30), false), pg("d", "Sin fecha", None, false)];
        let all: Vec<&str> = filter_pages(&pages, "").iter().map(|p| p.id.as_str()).collect();
        assert_eq!(all, ["c", "a", "d", "b"]);
        // accents and case are ignored
        let q: Vec<&str> = filter_pages(&pages, "  MIGRACION ").iter().map(|p| p.id.as_str()).collect();
        assert_eq!(q, ["a"]);
        assert!(filter_pages(&pages, "zzz").is_empty());
    }

    #[test]
    fn the_highlight_skips_rows_that_cannot_be_chosen() {
        let ok = [true, true, false, true];
        assert_eq!(step_row(&ok, 1, true), 3);
        assert_eq!(step_row(&ok, 3, true), 3);
        assert_eq!(step_row(&ok, 3, false), 1);
        assert_eq!(step_row(&ok, 0, false), 0);
    }

    #[test]
    fn recording_needs_a_source_a_model_and_the_engine() {
        assert!(start_enabled(true, true, true, false));
        assert!(start_enabled(true, true, false, true));
        assert!(!start_enabled(true, true, false, false));
        assert_eq!(sources_hint(false, false), Some("Elige al menos una fuente"));
        assert_eq!(sources_hint(true, false), None);
        assert!(!start_enabled(false, true, true, true));
        assert!(!start_enabled(true, false, true, true));
    }
}
