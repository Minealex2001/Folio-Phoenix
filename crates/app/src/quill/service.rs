//! Quill's orchestration in the app: one `QuillHub` entity per window holds the conversation shown (in the
//! panel and in the full screen: it is the same one), the list of stored conversations, the question being
//! answered, the background indexer and the sheets (set-up, consent, delete).
//!
//! Nothing here blocks the UI thread: retrieval, the model and the keyring run on threads of their own and
//! talk back through a channel; the notebook is opened only for short reads and writes (never while a model
//! generates). With Quill off nothing is started (no indexer, no engine).

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use folio_i18n::tr;
use folio_llm::{CancelToken, Egress, ErrorKind, LlmError, ProviderKind, Region};
use folio_quill::{Citation, OpenPage, Turn};
use folio_ui::motion::Presence;
use folio_ui::tokens;
use futures::StreamExt;
use futures::channel::mpsc::{UnboundedSender, unbounded};
use gpui::{App, AppContext, Context, Entity, EventEmitter, ScrollHandle, Subscription, Task};

use super::backend::{self, ConvMeta, StoredTurn};
use super::prefs::{self, QuillPrefs, Task as QTask};
use crate::field::{FieldEvent, TextField};
use crate::textarea::{AreaFocus, TextArea};

/// Longest question accepted (characters).
pub const MAX_QUESTION: usize = 4000;
/// Earlier turns given to the model as conversation history.

/// What the hub asks of the app.
pub enum QuillEvent {
    /// The memory started or stopped learning, or paused for a busy computer: the status bar says so (chrome.rs).
    LearnStatus,
    /// Open a cited passage: the page at the exact block.
    OpenBlock { page_id: String, block_id: Option<String> },
    /// Open a cited calendar event.
    OpenEvent { event_id: String },
    /// The recording of a meeting may be sent.
    RecordingAgreed(crate::meet_far::FarThen),
    /// The talk of the meeting going on may be sent.
    LiveHelp,
    /// Show the conversation full screen (the «Quill» entry).
    GoFull,
    /// Beside what was on screen, as a column.
    GoPanel,
    /// The small chat of the corner.
    GoCorner,
    /// Put Quill away (from full size or the column).
    Leave,
    /// The corner's button was pressed.
    Pressed,
    /// Ajustes › Quill.
    OpenSettings,
    /// A page was made from a web (`save_web`): a toast with «Abrir».
    PageSaved { message: String, page_id: String },
    /// The browser search engine was picked from a «Buscar en la web…» button: store it in the app settings.
    BrowserSearchChosen(folio_web::engines::BrowserEngine),
    /// The set-up opened, in the right column.
    SetupShown,
    /// A short message for the toasts.
    Toast { message: String, error: bool },
    /// Quill changed (or undid) something: reload the page if it is open, the tree if `tree_changed`.
    Changed { page_id: Option<String>, tree_changed: bool },
    /// Apply this appearance (`cambiar_apariencia`, or undoing it).
    Appearance(folio_quill::tools::AppearanceChange),
    /// «Ver historial»: the page's history at the snapshot Quill took before changing it.
    OpenHistory { page_id: String, snapshot_id: i64 },
    /// Ajustes › Quill on this sub-page («Puedes cambiarlo en Ajustes › Quill › Permisos»).
    OpenSettingsPage(super::SettingsPage),
    /// Quill wrote the summary of a meeting (`meeting.rs`): the app writes it into the block.
    MeetingSummary { page_id: String, block_id: String, out: folio_quill::meeting_ai::SummaryOut, by: crate::meeting::SummaryBy, part: super::meeting::MeetPart },
}

/// Where a conversation is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    Panel,
    Full,
}

/// The open notebook, as Quill needs it.
#[derive(Clone)]
pub struct NbCtx {
    pub db: PathBuf,
    pub id: String,
    pub name: String,
    pub writer: crate::writer::WriterHandle,
}

impl PartialEq for NbCtx {
    fn eq(&self, o: &Self) -> bool {
        self.db == o.db && self.id == o.id && self.name == o.name
    }
}

/// What was sent with an answer (the «Qué salió del equipo» detail).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sent {
    pub passages: usize,
    pub from_open_page: bool,
    /// Estimated tokens of the sources sent (the context meter uses the last one).
    pub sources_tokens: usize,
    /// The conversation's summary went with the question (instead of its oldest turns).
    pub with_summary: bool,
    /// Turns this question summarised before answering (0: none).
    pub compacted: usize,
    /// Tokens and cost of the turn (compaction, tool rounds and answer), Folio's count (`usage.rs`).
    pub usage: super::usage::Tally,
}

/// The state of one answer.
#[derive(Clone, Debug, PartialEq)]
pub enum TurnState {
    /// Before the first token: what Quill is doing («Buscando en la libreta…»).
    Working(String),
    Streaming,
    /// `provider`: `None` for a stored answer whose provider this Folio does not know. `region`: where the cloud
    /// provider promised to process it, from the endpoint used (`None`: no promise known). `via`: the host of a server
    /// address the user set instead of the official one (shown instead of the provider; no region claimed).
    Done { citations: Vec<Citation>, unknown: bool, egress: Egress, region: Option<Region>, via: Option<String>, provider: Option<ProviderKind>, model: String, truncated: bool },
    Failed { kind: ErrorKind, message: String, provider: Option<ProviderKind> },
    /// Stopped by the user; the text so far stays.
    Cancelled,
}

#[derive(Clone, Debug)]
pub struct UiTurn {
    pub id: u64,
    pub question: String,
    pub text: String,
    pub state: TurnState,
    pub sent: Sent,
    /// Kept in the notebook (it was answered in a stored conversation).
    pub stored: bool,
    /// Tool rows, permission cards and changes of the turn (changes.rs).
    pub acts: super::changes::TurnActs,
    /// What Quill saved in its memory during this turn (shown as the «Quill aprendió…» bar under it).
    pub memory: Vec<super::learn::LearnNotice>,
    /// attachments: the pictures sent with this question, and the pages that were its context (the open page,
    /// `open_page`, and the attached ones), shown above its bubble.
    pub images: Vec<super::attachments::ChatImage>,
    pub pages: Vec<OpenPage>,
    pub open_page: Option<String>,
    /// Pictures asked for or made in it (`draw.rs`).
    pub drawn: Vec<super::draw::Drawing>,
    /// Whether it asked for a plan, or carries one out.
    pub plan: super::plan_view::PlanTurn,
    /// Where the turn is kept in the notebook once its question is stored (`backend::begin_turn`).
    pub slot: super::backend::TurnSlot,
    /// The notebooks that could not be asked (`others.rs`). Not kept.
    pub shut: Vec<(folio_quill::wide::Far, folio_quill::wide::Why)>,
}


/// The conversation on screen.
#[derive(Clone, Debug, Default)]
pub struct Chat {
    /// Stored conversation (None: new, or temporary).
    pub conv_id: Option<String>,
    pub title: String,
    /// Not stored, no trace: clearly marked.
    pub temporary: bool,
    /// The page that stays the context once the conversation left the panel.
    pub pinned_page: Option<OpenPage>,
    /// It came from the panel (the full screen says so on top).
    pub from_panel: bool,
    /// The user took the page off as context («Quitar»): the conversation asks the whole notebook.
    pub page_off: bool,
    pub turns: Vec<UiTurn>,
    /// attachments: pages attached to the conversation (stored with it; given like the open page).
    pub pages: Vec<OpenPage>,
    /// Bumped when another conversation is shown (replays the entrance).
    pub epoch: usize,
    /// The summary of its oldest turns, when it did not fit in the model's context (`context.rs`).
    pub summary: Option<super::context::ChatSummary>,
    /// The meeting (its page) this conversation asks about: its questions use the model of «Preguntas sobre una
    /// reunión» while that page is the context.
    pub meeting: Option<String>,
    /// Another device changed it while an answer was being written here.
    pub stale: bool,
    /// One of its questions carries a text copied from another program, and its next ones read it again.
    pub copied: bool,
}

impl Chat {
    /// What its questions already carry that cannot give orders: another app's data, as what a tool of one returns.
    fn taint(&self) -> folio_quill::tools::Taint {
        if self.copied { folio_quill::tools::Taint::app() } else { folio_quill::tools::Taint::NONE }
    }

    pub(crate) fn has(&self, turn: u64) -> bool {
        self.turns.iter().any(|t| t.id == turn)
    }
}

struct Running {
    turn: u64,
    /// The provider it went to (the fake: the one it plays).
    kind: ProviderKind,
    /// The region of the endpoint the question went to (see `TurnState::Done`).
    region: Option<Region>,
    /// The host of a non-official server address, if the user set one.
    via: Option<String>,
    cancel: CancelToken,
    _task: Task<()>,
}

/// The sheet that asks before the first request to a cloud provider.
#[derive(Clone, Debug)]
pub struct ConsentAsk {
    pub kind: ProviderKind,
    /// Where it would go (a task's own connection); `None`: the chat's.
    pub url: Option<String>,
    /// What to do once accepted.
    pub then: AfterConsent,
}

#[derive(Clone, Debug)]
pub enum AfterConsent {
    /// Send this question (from this surface).
    Ask(String, Surface),
    /// The same, of the assistant over other programs: asked there, not in Folio.
    Apart(String),
    /// Run the set-up flow's test.
    Test,
    /// A request from inside the editor (`inline.rs`): the page waiting for it sends it once accepted.
    Inline,
    /// Write the summary of a meeting (`meeting.rs`).
    Summarize { page_id: String, block_id: String, title: String, names: bool },
    /// Help during a meeting (`live_help.rs`).
    LiveHelp,
    /// Make a picture (`draw.rs`).
    Picture(super::draw::DrawThen),
    /// Send the recording of a meeting (`meet_far.rs`).
    Recording(crate::meet_far::FarThen),
    /// Read what another AI remembers, pasted in «Importar de otra IA» (`memory_import.rs`).
    Import,
    /// Learn from these on its own from now on, with `model` if one was being chosen (`settings_tasks.rs`).
    Learn { model: Option<super::prefs::Active>, kinds: Vec<folio_quill::memory::MemorySourceKind> },
}

impl AfterConsent {
    /// What is sent, as Quill Cloud asks for it.
    pub fn what(&self) -> folio_quill::cloud::What {
        match self {
            Self::Recording(_) => folio_quill::cloud::What::Voice,
            Self::Picture(_) => folio_quill::cloud::What::Picture,
            _ => folio_quill::cloud::What::Text,
        }
    }
}

/// The index of the open notebook, as Ajustes shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct IndexView {
    pub chunks: usize,
    pub pending: usize,
    pub vectors: usize,
    pub paused: bool,
    /// The vectors wait: the computer is busy with something else (`crate::pc_load`; words are still indexed).
    pub pc_paused: bool,
    pub running: bool,
    pub error: Option<String>,
}

/// Messages of a running question.
enum AskMsg {
    Step(String),
    Shut(Vec<(folio_quill::wide::Far, folio_quill::wide::Why)>),
    Sent(Sent),
    Token(String),
    Done(folio_quill::Answer),
    Failed(LlmError),
    /// Tools, permission cards and changes (host.rs).
    Host(super::host::HostMsg),
    /// The conversation was summarised to fit (`context.rs`): the summary and how many turns it now covers.
    Compacted { text: String, covers: usize, egress: Egress },
    /// The provider said the question did not fit although Quill's estimate said it did (the model takes less than
    /// it said, or the estimate fell short): the limit was learnt (`context::learn_too_long`) and the question is
    /// asked again, compacting with the smaller context. The error, for when it cannot be asked again here.
    Shrunk(LlmError),
    /// Quill Cloud: who answered (sent before `Done`).
    By(String),
    /// What the turn consumed (sent before `Done` or `Failed`).
    Usage(super::usage::Tally),
}

/// The background indexer of one notebook.
struct Indexer {
    stop: Arc<AtomicBool>,
    pause: Arc<AtomicBool>,
    /// No vectors while the computer is busy with something else (set by the learner's watcher, learn.rs).
    pc_pause: Arc<AtomicBool>,
    _task: Task<()>,
}

pub struct QuillHub {
    pub(crate) prefs: QuillPrefs,
    pub(crate) nb: Option<NbCtx>,
    /// The live suggestions of the empty chat, one list per surface (suggest.rs).
    pub(crate) sugg_full: Entity<super::suggest::SuggestionList>,
    pub(crate) sugg_panel: Entity<super::suggest::SuggestionList>,
    /// The page open in the editor (the panel's context).
    pub(crate) open_page: Option<OpenPage>,
    pub(crate) recording: bool,
    /// The meeting screen shows this page's meeting (`glue.rs` `quill_tick`): questions about it use the model of
    /// «Preguntas sobre una reunión».
    pub(crate) meeting_page: Option<String>,
    pub(crate) locked: bool,
    /// The full screen is showing.
    pub(crate) full: bool,
    pub(crate) chat: Chat,
    pub(crate) convs: Vec<ConvMeta>,
    pub(crate) convs_loaded: bool,
    pub(crate) input_panel: Entity<TextArea>,
    /// Ajustes › Quill › «Instrucciones propias».
    pub(crate) own_area: Entity<TextArea>,
    pub(crate) input_full: Entity<TextArea>,
    pub(crate) conv_query: Entity<TextField>,
    pub(crate) rename_field: Entity<TextField>,
    pub(crate) flows: super::flows_view::Flows,
    pub(crate) plans: super::plan_view::Plans,
    /// The API key field of the set-up flow and Ajustes (secret: never shown again once saved).
    pub(crate) key_field: Entity<TextField>,
    /// «Avanzado › Dirección del servidor» in the set-up flow.
    pub(crate) url_field: Entity<TextField>,
    /// GitHub Copilot: the domain of a GitHub Enterprise Cloud with data residency (`setup_copilot.rs`).
    pub(crate) ghe_field: Entity<TextField>,
    /// Several connections: the chip's menu, removing one (connections.rs).
    pub(crate) conns: super::connections::ConnUi,
    /// The panel shows the conversation list instead of the conversation.
    pub(crate) panel_history: bool,
    /// The conversation being renamed in the list.
    pub(crate) renaming: Option<String>,
    pub(crate) scroll_panel: ScrollHandle,
    pub(crate) scroll_full: ScrollHandle,
    running: Option<Running>,
    /// The conversation whose answer is still being written while another one is shown (owner, 2026-12-15:
    /// opening another conversation or starting a new one no longer stops it). Shown again from here if reopened.
    pub(crate) bg: Option<Chat>,
    /// The conversation of the assistant that is over other programs (`assist/`): never the one on screen here.
    pub(crate) apart: Option<Chat>,
    /// `apart` is in `chat`'s place: nothing of what is on screen moves, nor is taken from its composer.
    in_apart: bool,
    /// `bg` (or `apart`) is being updated in `chat`'s place (no scrolling of what is on screen).
    in_bg: bool,
    pub(crate) next_turn: u64,
    // -- sheets --
    pub(crate) consent: Option<ConsentAsk>,
    /// The question being sent may have been heard by mistake: it asks before it looks on the internet, even if it may.
    wary: bool,
    pub(crate) consent_presence: Presence,
    /// The conversation whose row is asking «¿Borrar la conversación?».
    pub(crate) delete_target: Option<String>,
    pub(crate) setup: super::setup::Setup,
    pub(crate) setup_presence: Presence,
    // -- background --
    indexer: Option<Indexer>,
    /// The open notebook's vectors in memory (questions search them in milliseconds).
    vcache: Arc<std::sync::Mutex<folio_quill::retrieve::VectorCache>>,
    pub(crate) index: IndexView,
    pub(crate) engine: super::engine_glue::EngineGlue,
    convs_task: Option<Task<()>>,
    // -- memory (learn.rs, memory_view.rs, memory_import.rs) --
    pub(crate) mem: super::memory_view::MemState,
    pub(crate) learner: super::learn::Learner,
    /// «Buscar en la web…» with no browser engine chosen: the picker, and the search waiting for it.
    pub(crate) browser_picker: Option<(Entity<crate::settings_browser_search::EnginePicker>, gpui::Subscription)>,
    pub(crate) browser_query: String,
    // -- attachments and dictation (attachments.rs, dictation.rs) --
    pub(crate) compose: super::attachments::Compose,
    pub(crate) dictation: super::dictation::Dictation,
    /// The transcription model offered for download after a dictation that could not start.
    pub(crate) dictation_model: Option<&'static folio_meeting::models::ModelSpec>,
    /// The mascots, what moves them, and «Quill en la esquina» (corner.rs).
    pub(crate) look: super::corner::Look,
    /// The context meter and compactions (`context.rs`).
    pub(crate) ctx: super::context::CtxState,
    /// Summaries of meetings being written, or that failed, by meeting block id (`meeting.rs`).
    pub(crate) help: Option<super::live_help::LiveHelp>,
    pub(crate) meet_jobs: std::collections::HashMap<String, super::meeting::MeetJob>,
    /// «Consumo»: the lit row and the soft limits' fields (`settings_usage.rs`).
    pub(crate) usage_ui: super::settings_usage::UsageUi,
    _subs: Vec<Subscription>,
}

impl EventEmitter<QuillEvent> for QuillHub {}

/// Test hook (debug builds only): `FOLIO_QUILL_FAKE=1` answers with the deterministic fake provider, with no
/// model. In release builds the variable is not even read: the fake provider cannot be reached.
pub fn fake_mode() -> bool {
    fake_wanted(cfg!(debug_assertions), debug_env("FOLIO_QUILL_FAKE").as_deref())
}

/// Whether the fake provider is on, given the build and `FOLIO_QUILL_FAKE`.
pub fn fake_wanted(is_debug: bool, var: Option<&str>) -> bool {
    is_debug && var.is_some_and(|v| !v.trim().is_empty() && v.trim() != "0")
}

/// A `FOLIO_QUILL_FAKE*` test variable: read in debug builds only; always `None` in release.
pub fn debug_env(name: &str) -> Option<String> {
    #[cfg(debug_assertions)]
    {
        std::env::var(name).ok().filter(|v| !v.is_empty())
    }
    #[cfg(not(debug_assertions))]
    {
        let _ = name;
        None
    }
}

impl QuillHub {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let input_panel = cx.new(|cx| TextArea::new("quill-input-panel", &tr!("quillset-service-input-panel"), cx).max_chars(MAX_QUESTION).max_lines(8).chat().bare().accept_pastes());
        let input_full = cx.new(|cx| TextArea::new("quill-input-full", &tr!("quillset-service-input-full"), cx).max_chars(MAX_QUESTION).max_lines(8).chat().bare().accept_pastes());
        let conv_query = cx.new(|cx| TextField::plain("quill-conv-search", &tr!("quillset-service-search-conversations"), cx).icon(folio_ui::IconName::Search).max_chars(80));
        let rename_field = cx.new(|cx| TextField::plain("quill-rename", &tr!("quillset-service-conversation-name"), cx).max_chars(120));
        let own_area = cx.new(|cx| TextArea::new("quill-own", &tr!("quillset-set-own-hint"), cx).max_chars(folio_quill::prompt::OWN_MAX).max_lines(8).multiline());
        let key_field = cx.new(|cx| TextField::secret("quill-key", &tr!("quillset-service-paste-key"), cx).max_chars(400));
        let url_field = cx.new(|cx| TextField::plain("quill-url", "https://…", cx).max_chars(300));
        let ghe_field = cx.new(|cx| TextField::plain("quill-ghe", &tr!("quillset-service-ghe-placeholder"), cx).max_chars(260));
        let conns = super::connections::ConnUi::new(cx);
        let subs = vec![
            cx.subscribe(&url_field, |this, _, ev: &FieldEvent, cx| match ev {
                FieldEvent::Changed => this.setup_url_edited(false, cx),
                FieldEvent::Submit => this.setup_url_edited(true, cx),
                FieldEvent::Escape => {}
            }),
            cx.subscribe(&ghe_field, |this, _, ev: &FieldEvent, cx| match ev {
                FieldEvent::Changed => this.setup_copilot_host_edited(false, cx),
                FieldEvent::Submit => this.setup_copilot_host_edited(true, cx),
                FieldEvent::Escape => {}
            }),
            cx.subscribe(&key_field, |this, _, ev: &FieldEvent, cx| {
                if matches!(ev, FieldEvent::Submit) {
                    this.setup_save_key(cx);
                }
            }),
            cx.subscribe(&own_area, |this, a, ev: &FieldEvent, cx| {
                let text = a.read(cx).value().to_string();
                if matches!(ev, FieldEvent::Changed) && text != this.prefs.instructions {
                    this.change_prefs(|p| p.instructions = text, cx);
                }
            }),
            cx.subscribe(&input_panel, |this, _, ev: &FieldEvent, cx| this.on_input(Surface::Panel, ev, cx)),
            cx.subscribe(&input_full, |this, _, ev: &FieldEvent, cx| this.on_input(Surface::Full, ev, cx)),
            // the composer's frame follows the focus
            cx.subscribe(&input_panel, |_, _, _: &AreaFocus, cx| cx.notify()),
            cx.subscribe(&input_full, |_, _, _: &AreaFocus, cx| cx.notify()),
            cx.subscribe(&conv_query, |_, _, ev: &FieldEvent, cx| {
                if matches!(ev, FieldEvent::Changed) {
                    cx.notify();
                }
            }),
            cx.subscribe(&rename_field, |this, _, ev: &FieldEvent, cx| match ev {
                FieldEvent::Submit => this.finish_rename(cx),
                FieldEvent::Escape => {
                    this.renaming = None;
                    cx.notify();
                }
                FieldEvent::Changed => {}
            }),
        ];
        let mut subs = subs;
        subs.extend(super::attachments::subscribe(&input_panel, &input_full, cx));
        let mut prefs = prefs::get(cx);
        if fake_mode() {
            // The fake provider stands in for a configured Quill (one more connection, active if none is).
            prefs.ensure_fake();
        }
        let sugg_full = cx.new(|cx| super::suggest::SuggestionList::new(4, cx));
        let sugg_panel = cx.new(|cx| super::suggest::SuggestionList::new(3, cx).compact(true));
        subs.push(cx.subscribe(&sugg_full, |this, _, ev: &super::suggest::SuggestionEvent, cx| {
            let super::suggest::SuggestionEvent::Picked(q) = ev;
            this.ask(q.clone(), Surface::Full, cx);
        }));
        subs.push(cx.subscribe(&sugg_panel, |this, _, ev: &super::suggest::SuggestionEvent, cx| {
            let super::suggest::SuggestionEvent::Picked(q) = ev;
            this.ask(q.clone(), Surface::Panel, cx);
        }));
        Self {
            prefs,
            nb: None,
            sugg_full,
            sugg_panel,
            open_page: None,
            recording: false,
            meeting_page: None,
            locked: false,
            full: false,
            chat: Chat::default(),
            convs: Vec::new(),
            convs_loaded: false,
            input_panel,
            own_area,
            input_full,
            conv_query,
            rename_field,
            flows: Default::default(),
            plans: Default::default(),
            key_field,
            url_field,
            ghe_field,
            conns,
            panel_history: false,
            renaming: None,
            scroll_panel: ScrollHandle::new(),
            scroll_full: ScrollHandle::new(),
            running: None,
            bg: None,
            apart: None,
            in_apart: false,
            in_bg: false,
            next_turn: 1,
            consent: None,
            wary: false,
            consent_presence: Presence::new(false),
            delete_target: None,
            setup: Default::default(),
            setup_presence: Presence::new(false),
            indexer: None,
            vcache: Default::default(),
            index: IndexView::default(),
            engine: Default::default(),
            convs_task: None,
            mem: super::memory_view::MemState::new(cx),
            learner: Default::default(),
            browser_picker: None,
            browser_query: String::new(),
            compose: Default::default(),
            dictation: Default::default(),
            dictation_model: None,
            look: super::corner::Look::new(cx),
            ctx: Default::default(),
            help: None,
            meet_jobs: Default::default(),
            usage_ui: Default::default(),
            _subs: subs,
        }
    }

    // -- context from the app ------------------------------------------------------------------

    /// The notebook opened or closed (`None`). Another notebook never sees this one's conversation.
    /// «Guardar como página» on a web citation: download it and make it a page under the open one (or at the top).
    pub(crate) fn save_web(&mut self, url: String, cx: &mut Context<Self>) {
        let Some(nb) = self.nb.clone() else { return };
        let parent = self.open_page.as_ref().map(|p| p.page_id.clone());
        crate::diag::info("quill: web: saving a cited page", &[("site", crate::diag::text(folio_quill::web::site(&url))), ("under_open_page", parent.is_some().into())]);
        cx.emit(QuillEvent::Toast { message: tr!("quillset-service-saving-web"), error: false });
        cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { crate::web_save::save_web_page(&nb.writer, parent.as_deref(), &url, &|| false) }).await;
            this.update(cx, |_, cx| match r {
                Ok(s) => {
                    cx.emit(QuillEvent::Changed { page_id: None, tree_changed: true });
                    cx.emit(QuillEvent::PageSaved { message: tr!("quillset-service-saved-page", title = s.title.as_str()), page_id: s.id });
                }
                Err(m) => cx.emit(QuillEvent::Toast { message: m, error: true }),
            })
            .ok();
        })
        .detach();
    }

    pub fn set_notebook(&mut self, nb: Option<NbCtx>, cx: &mut Context<Self>) {
        if self.nb == nb {
            // The same notebook with a new writer (locked and unlocked: the old writer is shut down). Everything
            // that talks to the notebook moves to the new one; the conversation stays.
            if let (Some(old), Some(new)) = (self.nb.as_mut(), nb) {
                if !old.writer.same(&new.writer) {
                    crate::diag::info("quill: notebook writer replaced", &[]);
                    old.writer = new.writer;
                    self.stop_indexer();
                    self.start_indexer(cx);
                    self.learner.stop();
                    self.learn_sync(cx);
                    cx.notify();
                }
            }
            return;
        }
        self.cancel(cx);
        self.bg = None;
        self.apart = None;
        self.stop_indexer();
        self.meet_cancel_all();
        self.nb = nb;
        self.chat = Chat { epoch: next_epoch(), ..Default::default() };
        self.convs.clear();
        self.convs_loaded = false;
        self.index = IndexView::default();
        self.close_sheets(cx);
        self.vcache = Default::default();
        if let Some(nb) = &self.nb {
            let w = nb.writer.clone();
            crate::threads::spawn(move || backend::fail_streaming(&w));
            self.load_convs(cx);
            self.start_indexer(cx);
        }
        // memory: its own list and learner per notebook
        self.memory_notebook_changed(cx);
        self.learn_sync(cx);
        if self.prefs.enabled && self.prefs.connections.iter().any(|c| c.kind.needs_key()) {
            // Which keys are saved (Ajustes shows it); the keyring is read off the UI thread, and only
            // once Quill is in use.
            let refs = self.prefs.connections.iter().map(super::keys::KeyRef::of).collect();
            crate::threads::spawn(move || super::keys::refresh_all(refs));
        }
        cx.notify();
    }

    /// What the editor shows, whether a meeting records, whether the notebook is locked.
    pub fn set_context(&mut self, open_page: Option<OpenPage>, recording: bool, locked: bool, cx: &mut Context<Self>) {
        let mut changed = false;
        if self.open_page != open_page {
            self.open_page = open_page;
            // attachments: the «@» list reads the pages again next time (one may have been created or renamed)
            self.pages_changed();
            changed = true;
        }
        if self.recording != recording {
            self.recording = recording;
            // A meeting transcription comes first: the index waits and the engine lets go of the GPU.
            if let Some(ix) = &self.indexer {
                ix.pause.store(recording, Ordering::SeqCst);
            }
            self.index.paused = recording;
            self.engine.set_recording(recording);
            changed = true;
        }
        if self.locked != locked {
            self.locked = locked;
            if locked {
                self.cancel(cx);
                self.meet_cancel_all();
                self.close_sheets(cx);
                self.dictation_cancel(cx);
            }
            changed = true;
        }
        if changed {
            self.learn_sync(cx); // memory: never learns while recording or locked
            cx.notify();
        }
    }

    pub fn set_full(&mut self, full: bool, cx: &mut Context<Self>) {
        if self.full != full {
            self.full = full;
            if full {
                self.engine.warm_if_ready(&self.prefs);
            }
            cx.notify();
        }
    }

    /// The panel's Quill tab came into view.
    pub fn panel_shown(&mut self, cx: &mut Context<Self>) {
        self.engine.warm_if_ready(&self.prefs);
        cx.notify();
    }

    /// The preferences changed (Ajustes, set-up): follow them.
    pub fn reload_prefs(&mut self, cx: &mut Context<Self>) {
        let mut p = prefs::get(cx);
        if fake_mode() {
            p.ensure_fake();
        }
        // The index also runs for the local MCP server (`buscar`), with Quill off (mcp_glue.rs).
        let was_enabled = self.prefs.enabled || self.prefs.mcp.enabled;
        let embeddings_changed = p.local_embeddings != self.prefs.local_embeddings;
        // Free the engine only when it stops being the model in use (the set-up flow's test may have just
        // loaded the very model that is now chosen).
        let engine_model = |q: &QuillPrefs| (q.provider == Some(ProviderKind::Embedded)).then(|| q.model_for(ProviderKind::Embedded));
        let mut engine_changed = engine_model(&self.prefs).is_some() && engine_model(&p) != engine_model(&self.prefs);
        // The same for the other tasks (Memory loads the engine with the chat in the cloud).
        if !engine_changed && self.engine.status() != super::engine_glue::EngineStatus::Off {
            let disk = super::connections::engine_models();
            let now = p.engine_models_used(&disk);
            engine_changed = self.prefs.engine_models_used(&disk).iter().any(|m| !now.contains(m));
        }
        self.prefs = p;
        // (it may come from another computer)
        if self.own_area.read(cx).value() != self.prefs.instructions {
            let text = self.prefs.instructions.clone();
            self.own_area.update(cx, |a, cx| a.set_value(&text, cx));
        }
        if engine_changed {
            self.engine.unload();
        }
        if (self.prefs.enabled || self.prefs.mcp.enabled) != was_enabled || embeddings_changed {
            self.stop_indexer();
            self.start_indexer(cx);
        }
        if !self.prefs.enabled {
            self.engine.unload();
        }
        self.learn_sync(cx); // memory: follows the provider and the switches
        cx.notify();
    }

    pub(crate) fn change_prefs(&mut self, f: impl FnOnce(&mut QuillPrefs), cx: &mut Context<Self>) {
        prefs::update(cx, f);
        self.reload_prefs(cx);
    }

    // -- the open page as context -------------------------------------------------------------

    /// The page given as context: in the panel the one in the editor; once the conversation went full
    /// screen, the one it had then.
    pub fn context_page(&self, surface: Surface) -> Option<OpenPage> {
        if self.chat.page_off {
            return None;
        }
        self.page_offered(surface)
    }

    /// The page that would be the context (also when the user took it off: «Añadir» brings it back).
    pub fn page_offered(&self, surface: Surface) -> Option<OpenPage> {
        match surface {
            Surface::Panel => self.open_page.clone(),
            Surface::Full => self.chat.pinned_page.clone(),
        }
    }

    /// «Quitar» / «Añadir» the page as context of this conversation.
    pub fn set_page_off(&mut self, off: bool, cx: &mut Context<Self>) {
        if self.chat.page_off != off {
            self.chat.page_off = off;
            cx.notify();
        }
    }

    /// «Seguir a pantalla completa»: the open page stays the context.
    pub fn go_full(&mut self, cx: &mut Context<Self>) {
        self.chat.pinned_page = self.open_page.clone();
        self.chat.from_panel = true;
        cx.emit(QuillEvent::GoFull);
        cx.notify();
    }

    /// «Seguir en el panel».
    pub fn go_panel(&mut self, cx: &mut Context<Self>) {
        self.chat.from_panel = false;
        self.chat.pinned_page = None;
        cx.emit(QuillEvent::GoPanel);
        cx.notify();
    }

    /// «Encoger»: the small chat in the corner.
    pub fn go_corner(&mut self, cx: &mut Context<Self>) {
        self.chat.from_panel = false;
        self.chat.pinned_page = None;
        cx.emit(QuillEvent::GoCorner);
        cx.notify();
    }

    /// Close Quill, whatever its size.
    pub fn leave_all(&mut self, cx: &mut Context<Self>) {
        self.chat.from_panel = false;
        self.chat.pinned_page = None;
        cx.emit(QuillEvent::Leave);
        cx.notify();
    }

    /// Quill opened from the menu (no page: a conversation of its own, unless it came from the panel).
    pub fn opened_from_menu(&mut self, cx: &mut Context<Self>) {
        if !self.chat.from_panel && self.chat.turns.is_empty() {
            self.chat.pinned_page = None;
        }
        cx.notify();
    }

    // -- composer ------------------------------------------------------------------------------

    fn on_input(&mut self, surface: Surface, ev: &FieldEvent, cx: &mut Context<Self>) {
        match ev {
            FieldEvent::Submit => self.submit(surface, cx),
            FieldEvent::Escape => {
                if self.compose.menu.is_some() {
                    self.close_attach_menu(cx);
                } else if self.compose.viewing.is_some() {
                    self.view_image(None, cx);
                } else if self.dictation.active() {
                    self.dictation_toggle(surface, cx);
                } else if self.running.is_some() {
                    self.cancel(cx);
                } else if surface == Surface::Panel && self.corner_is_open() {
                    self.close_corner(cx);
                } else if surface == Surface::Full {
                    self.go_corner(cx);
                } else {
                    self.leave_all(cx);
                }
            }
            FieldEvent::Changed => {
                self.quill_touch(cx);
                self.composer_changed(surface, cx)
            }
        }
    }

    pub(crate) fn input(&self, surface: Surface) -> &Entity<TextArea> {
        match surface {
            Surface::Panel => &self.input_panel,
            Surface::Full => &self.input_full,
        }
    }

    /// A turn of the conversation on screen, of the one that goes on behind or of the assistant's.
    pub(crate) fn turn(&self, id: u64) -> Option<&UiTurn> {
        self.chat_of(id)?.turns.iter().find(|t| t.id == id)
    }

    pub(crate) fn turn_mut(&mut self, id: u64) -> Option<&mut UiTurn> {
        std::iter::once(&mut self.chat).chain(&mut self.bg).chain(&mut self.apart).flat_map(|c| &mut c.turns).find(|t| t.id == id)
    }

    /// The conversation a turn is in.
    pub(crate) fn chat_of(&self, turn: u64) -> Option<&Chat> {
        std::iter::once(&self.chat).chain(&self.bg).chain(&self.apart).find(|c| c.has(turn))
    }

    pub(crate) fn busy(&self) -> bool {
        self.running.is_some() || self.ctx.compacting.is_some()
    }

    /// The stored conversation whose answer is being written (on screen or in the background).
    pub(crate) fn answering_conv(&self) -> Option<&str> {
        self.chat_of(self.running.as_ref()?.turn)?.conv_id.as_deref()
    }

    /// The answer being written belongs to a conversation that is not on screen (it goes on in the background).
    pub(crate) fn busy_elsewhere(&self) -> bool {
        self.running.is_some() && !self.running_here()
    }

    /// Send what the composer of `surface` holds.
    pub fn submit(&mut self, surface: Surface, cx: &mut Context<Self>) {
        if self.busy() || self.ctx_too_big(surface, cx) {
            return;
        }
        let text = self.input(surface).read(cx).value().trim().to_string();
        if text.is_empty() || self.images_block_send(cx) || self.dictation.active() {
            return;
        }
        if self.compose.drawing && self.painter().is_some() {
            self.ask_picture(text, surface, cx);
            self.input(surface).update(cx, |f, cx| f.clear(cx));
            return;
        }
        if self.ask(text, surface, cx) {
            self.input(surface).update(cx, |f, cx| f.clear(cx));
        }
    }

    /// Ask `question`. Returns false when it could not be sent yet (no model, or the consent sheet is up:
    /// the text then stays in the composer).
    pub fn ask(&mut self, question: String, surface: Surface, cx: &mut Context<Self>) -> bool {
        if self.nb.is_none() || self.locked {
            return false;
        }
        self.quill_touch(cx);
        if !self.prefs.configured() {
            self.open_setup(None, cx);
            return false;
        }
        let task = self.chat_task(surface);
        let (Some(kind), Some(setup)) = (super::learn::task_kind(&self.prefs, task), backend::ProviderSetup::for_task(&self.prefs, task)) else {
            cx.emit(QuillEvent::Toast { message: tr!("quillset-service-task-off", task = task.label()), error: false });
            return false;
        };
        if needs_consent(kind) && !self.prefs.has_consent(kind) {
            let url = (setup.kind != ProviderKind::Fake).then_some(setup.base_url);
            let then = if self.in_apart { AfterConsent::Apart(question) } else { AfterConsent::Ask(question, surface) };
            self.ask_consent_to(kind, url, then, cx);
            return false;
        }
        if task == QTask::MeetingQuestions {
            self.chat.meeting = self.context_page(surface).map(|p| p.page_id);
        }
        let page = self.context_page(surface);
        let id = self.push_turn(question, surface, page, cx);
        self.begin_store(id, cx);
        self.run_turn(id, surface, cx);
        true
    }

    /// The question on screen, with what goes with it.
    pub(crate) fn push_turn(&mut self, question: String, surface: Surface, page: Option<OpenPage>, _: &mut Context<Self>) -> u64 {
        let id = self.next_turn;
        self.next_turn += 1;
        // (what is attached or chosen in the composer is of the conversation on screen)
        let (images, plan) = if self.in_apart { Default::default() } else { (self.take_images(), self.next_plan()) };
        let open_page = page.as_ref().map(|p| p.page_id.clone());
        self.chat.turns.push(UiTurn {
            id,
            question,
            text: String::new(),
            state: TurnState::Working(tr!("quillset-service-searching")),
            sent: Sent::default(),
            stored: false,
            acts: Default::default(),
            memory: Vec::new(),
            images,
            pages: self.chat.pages.clone(),
            open_page,
            drawn: Vec::new(),
            plan,
            slot: Default::default(),
            shut: Vec::new(),
        });
        // the open page first among the question's pages
        if let Some(p) = page {
            if let Some(t) = self.chat.turns.last_mut() {
                t.pages.retain(|x| x.page_id != p.page_id);
                t.pages.insert(0, p);
            }
        }
        id
    }

    /// Ask the failed or stopped last question again.
    pub fn retry(&mut self, turn: u64, cx: &mut Context<Self>) {
        if self.running.is_some() {
            return;
        }
        let surface = if self.full { Surface::Full } else { Surface::Panel };
        if !self.prefs.configured() {
            self.open_setup(None, cx);
            return;
        }
        let task = self.chat_task(surface);
        let (Some(kind), Some(setup)) = (super::learn::task_kind(&self.prefs, task), backend::ProviderSetup::for_task(&self.prefs, task)) else {
            cx.emit(QuillEvent::Toast { message: tr!("quillset-service-task-off", task = task.label()), error: false });
            return;
        };
        let Some(t) = self.chat.turns.iter_mut().find(|t| t.id == turn) else { return };
        if needs_consent(kind) && !self.prefs.has_consent(kind) {
            let q = t.question.clone();
            self.chat.turns.retain(|t| t.id != turn);
            let url = (setup.kind != ProviderKind::Fake).then_some(setup.base_url);
            self.ask_consent_to(kind, url, AfterConsent::Ask(q, surface), cx);
            return;
        }
        t.text.clear();
        t.state = TurnState::Working(tr!("quillset-service-searching"));
        t.sent = Sent { usage: std::mem::take(&mut t.sent.usage), ..Sent::default() };
        t.acts = Default::default();
        self.run_turn(turn, surface, cx);
    }

    /// Stop the answer being written; what came so far stays.
    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        self.cancel_compaction(cx);
        let Some(turn) = self.running.as_ref().map(|r| r.turn) else { return };
        let was_bg = self.with_turn_chat(turn, |this| this.cancel_here(cx));
        if was_bg {
            self.bg_ended(cx);
        }
    }

    /// Runs `f` with the conversation that holds `turn` in `chat` (swapping the background one in if it is there).
    /// The assistant's too. Returns whether it was the background one.
    fn with_turn_chat(&mut self, turn: u64, f: impl FnOnce(&mut Self)) -> bool {
        if self.apart.as_ref().is_some_and(|c| c.has(turn)) {
            self.in_apart(false, f);
            return false;
        }
        let in_bg = !self.chat.turns.iter().any(|t| t.id == turn) && self.bg.as_ref().is_some_and(|c| c.turns.iter().any(|t| t.id == turn));
        if in_bg {
            let mut bg = self.bg.take().unwrap_or_default();
            std::mem::swap(&mut self.chat, &mut bg);
            self.in_bg = true;
            f(self);
            self.in_bg = false;
            std::mem::swap(&mut self.chat, &mut bg);
            self.bg = Some(bg);
        } else {
            f(self);
        }
        in_bg
    }

    /// Runs `f` with the assistant's conversation (a new one if `fresh`, or if there is none) in `chat`: the one on screen, its
    /// composer and its page stay as they are.
    fn in_apart<R>(&mut self, fresh: bool, f: impl FnOnce(&mut Self) -> R) -> R {
        if fresh {
            self.leave_apart(None);
        }
        // (it is about nothing that is open in Folio)
        let own = self.apart.take().unwrap_or_else(|| Chat { epoch: next_epoch(), page_off: true, ..Default::default() });
        let shown = std::mem::replace(&mut self.chat, own);
        let was = (self.in_bg, self.in_apart);
        (self.in_bg, self.in_apart) = (true, true);
        let r = f(self);
        (self.in_bg, self.in_apart) = was;
        self.apart = Some(std::mem::replace(&mut self.chat, shown));
        r
    }

    /// The assistant asks, in its own conversation. `copied`: with a text of another program in it; `wary`: [`Self::wary`]. Its
    /// turn, if it was sent.
    pub(crate) fn ask_apart(&mut self, question: String, fresh: bool, copied: bool, wary: bool, cx: &mut Context<Self>) -> Option<u64> {
        self.wary = wary;
        let turn = self.in_apart(fresh, |h| {
            h.chat.copied |= copied;
            h.ask(question, Surface::Panel, cx).then(|| h.chat.turns.last().map(|t| t.id)).flatten()
        });
        self.wary = false;
        turn
    }

    /// The assistant's next question goes to somebody else's computer, and it may: its provider.
    pub(crate) fn apart_goes_to(&self) -> Option<ProviderKind> {
        super::learn::task_kind(&self.prefs, QTask::Chat).filter(|k| self.prefs.enabled && needs_consent(*k) && self.prefs.has_consent(*k))
    }

    /// The assistant went away (the one that asked `turn`): what it was still answering goes on behind, as any other.
    pub(crate) fn leave_apart(&mut self, turn: Option<u64>) {
        let Some(c) = self.apart.take_if(|c| turn.is_none_or(|t| c.has(t))) else { return };
        if self.running.as_ref().is_some_and(|r| c.has(r.turn)) {
            self.bg = Some(c);
            return;
        }
        let shown = std::mem::replace(&mut self.chat, c);
        self.learn_chat_left();
        self.chat = shown;
    }

    /// «Abrir en Folio»: the assistant's conversation is now the one on screen, as it is.
    pub(crate) fn show_apart(&mut self, cx: &mut Context<Self>) {
        let Some(c) = self.apart.take() else { return };
        self.memory_close(cx);
        self.leave_chat(cx);
        self.chat = c;
        self.scroll_to_end();
        cx.notify();
    }

    /// The background conversation's answer ended: it is kept in the notebook, learnt from, and listed.
    fn bg_ended(&mut self, cx: &mut Context<Self>) {
        if self.running.is_some() {
            return;
        }
        if let Some(bg) = self.bg.take() {
            let shown = std::mem::replace(&mut self.chat, bg);
            self.learn_chat_left(); // memory: the conversation left is learnt now that its answer is complete
            self.chat = shown;
        }
        self.load_convs(cx);
        cx.notify();
    }

    fn cancel_here(&mut self, cx: &mut Context<Self>) {
        let Some(r) = self.running.take() else { return };
        r.cancel.cancel();
        let mut stopped = None;
        if let Some(t) = self.chat.turns.iter_mut().find(|t| t.id == r.turn) {
            t.state = TurnState::Cancelled;
            // cards still waiting are refused (the question's thread sees the cancel too)
            t.acts.cancel_cards();
            if !self.chat.temporary {
                // the question was stored when it was sent: the answer is kept as stopped, with what came so far
                // (and what was already changed stays listed and undoable)
                stopped = Some(backend::StoredTurn::stopped(t));
            }
        }
        self.plan_ended(r.turn, false, cx);
        if let Some(st) = stopped {
            self.store_turn(r.turn, st, cx);
        }
        crate::diag::info("quill: answer stopped by the user", &[("turn", r.turn.into()), ("chars_received", self.chat.turns.iter().find(|t| t.id == r.turn).map(|t| t.text.chars().count()).unwrap_or(0).into())]);
        cx.notify();
    }


    /// What a question asked from `surface` is: about the meeting shown (or the meeting this conversation asks
    /// about, while it is the context), or an ordinary chat question.
    pub(crate) fn chat_task(&self, surface: Surface) -> QTask {
        let page = self.context_page(surface).map(|p| p.page_id);
        match page {
            Some(p) if self.meeting_page.as_deref() == Some(p.as_str()) || self.chat.meeting.as_deref() == Some(p.as_str()) => QTask::MeetingQuestions,
            _ => QTask::Chat,
        }
    }

    fn run_turn(&mut self, turn: u64, surface: Surface, cx: &mut Context<Self>) {
        let Some(nb) = self.nb.clone() else { return };
        let Some(t) = self.chat.turns.iter().find(|t| t.id == turn) else { return };
        let plan = t.plan;
        let carried = match plan {
            super::plan_view::PlanTurn::Carry(of) => self.start_plan(of),
            _ => None,
        };
        let Some(t) = self.chat.turns.iter().find(|t| t.id == turn) else { return };
        let question = carried.as_deref().map(folio_quill::plan::carry_out).unwrap_or_else(|| t.question.clone());
        // the whole conversation not covered by its summary: the budget decides what fits (`context.rs`)
        let (history, titled, summary) = self.history_parts(Some(turn));
        let covers = summary.as_ref().map(|s| s.covers).unwrap_or(0).min(history.len());
        let past = Past { history: history[covers..].to_vec(), titled: titled[covers..].to_vec(), summary: summary.map(|s| s.text), covers };
        let open = self.context_page(surface);
        let attached: Vec<OpenPage> = t.pages.iter().filter(|p| Some(&p.page_id) != t.open_page.as_ref()).cloned().collect();
        let images: Vec<folio_llm::ImagePart> = t.images.iter().map(|i| i.part()).collect();
        let task = self.chat_task(surface);
        let Some(mut setup) = backend::ProviderSetup::for_task(&self.prefs, task) else {
            // No provider (the gate cards show the set-up); never a stand-in.
            if let Some(t) = self.chat.turns.iter_mut().find(|t| t.id == turn) {
                t.state = TurnState::Failed { kind: ErrorKind::ModelNotFound, message: tr!("quillset-service-no-provider"), provider: None };
            }
            cx.notify();
            return;
        };
        if let Some(m) = backend::fake_model_for_question(setup.kind) {
            setup.model = m;
        }
        let embed = self.prefs.local_embeddings;
        let host = backend::HostSetup {
            writer: nb.writer.clone(),
            conversation_id: if self.chat.temporary { None } else { self.chat.conv_id.clone() },
            temporary: self.chat.temporary,
            own: self.prefs.instructions.clone(),
            rules: folio_quill::tools::Action::ALL.into_iter().map(|a| (a, self.prefs.rule(a))).collect(),
            appearance: super::host::appearance_now(cx),
            external: self.prefs.external.clone(),
            copilot_tools: setup.kind == ProviderKind::Copilot && self.prefs.copilot_tools && self.prefs.tools,
            web: self.prefs.web.clone(),
            wary: self.wary,
            city: cx.try_global::<crate::prefs::PrefsGlobal>().and_then(|g| g.0.home_weather.place.as_ref().map(|p| p.name.clone())),
            pictures: self.painter().is_some(),
            tools: self.prefs.tools,
            taint: self.chat.taint(),
            plan,
            plan_steps: carried.as_ref().map_or(0, Vec::len),
            wide: (self.in_apart && crate::assist::all_notebooks(cx)).then(|| self.prefs.clone()),
        };
        let (region, via) = endpoint_of(setup.kind, &setup.base_url);
        let kind = if setup.kind == ProviderKind::Fake { backend::fake_as().unwrap_or(ProviderKind::Fake) } else { setup.kind };
        crate::diag::info(
            "quill: question",
            &[
                ("turn", turn.into()),
                ("chat", self.chat.conv_id.as_deref().map(crate::diag::text).into()),
                ("provider", kind.id().into()),
                ("model", crate::diag::text(&setup.model)),
                ("task", task.id().into()),
                ("question_chars", question.chars().count().into()),
                ("history_turns", past.history.len().into()),
                ("summary", past.summary.is_some().into()),
                ("turns_summarized", past.covers.into()),
                ("attached_pages", attached.len().into()),
                ("images", images.len().into()),
                ("image_bytes", images.iter().map(|i| i.data.len()).sum::<usize>().into()),
                ("open_page", open.is_some().into()),
                ("temporary", self.chat.temporary.into()),
                ("vectors", embed.into()),
                ("copilot_with_tools", host.copilot_tools.into()),
                ("external_tools", host.external.servers.len().into()),
            ],
        );
        let cancel = CancelToken::new();
        let (tx, mut rx) = unbounded::<AskMsg>();
        let job_cancel = cancel.clone();
        let engine = self.engine.handle();
        let vcache = self.vcache.clone();
        (!crate::threads::job("folio-quill-ask", move || ask_thread(turn, task.id(), nb.db, vcache, question, past, open, attached, images, setup, embed, engine, host, job_cancel, tx)))
            .then(|| crate::diag::error("quill: could not spawn the question thread", &[("turn", turn.into())]));
        
        let task = cx.spawn(async move |this, cx| {
            while let Some(msg) = rx.next().await {
                let go_on = this.update(cx, |this, cx| this.on_ask_msg(turn, msg, cx)).unwrap_or(false);
                if !go_on {
                    break;
                }
            }
        });
        self.running = Some(Running { turn, kind, region, via, cancel, _task: task });
        self.scroll_to_end();
        cx.notify();
    }

    /// One message of the running question. Returns false when the question is over.
    fn on_ask_msg(&mut self, turn: u64, msg: AskMsg, cx: &mut Context<Self>) -> bool {
        if self.running.as_ref().map(|r| r.turn) != Some(turn) {
            return false; // cancelled
        }
        let msg = match msg {
            // asked again at once, in the conversation on screen and with nothing written yet; else a failure
            AskMsg::Shrunk(e) => {
                let apart = self.apart.as_ref().is_some_and(|c| c.has(turn));
                let here = (apart || self.chat.has(turn)) && self.turn(turn).is_some_and(|t| t.text.is_empty());
                if !here {
                    AskMsg::Failed(e)
                } else {
                    crate::diag::info("quill: asking again with the context learnt", &[("turn", turn.into())]);
                    self.running = None;
                    self.with_turn_chat(turn, |this| this.retry(turn, cx));
                    return false;
                }
            }
            m => m,
        };
        let mut go_on = false;
        let was_bg = self.with_turn_chat(turn, |this| go_on = this.on_ask_msg_here(turn, msg, cx));
        if was_bg && !go_on {
            self.bg_ended(cx);
        }
        go_on
    }

    fn on_ask_msg_here(&mut self, turn: u64, msg: AskMsg, cx: &mut Context<Self>) -> bool {
        let near = self.near_end();
        let region_now = self.running.as_ref().and_then(|r| r.region);
        let via_now = self.running.as_ref().and_then(|r| r.via.clone());
        // (In the debug test mode the fake provider may be playing another one: its cards name that one.)
        let provider_now = self.running.as_ref().map(|r| r.kind);
        let msg = match msg {
            AskMsg::Compacted { text, covers, egress } => {
                if let Some(t) = self.chat.turns.iter_mut().find(|t| t.id == turn) {
                    t.sent.compacted = covers - self.chat.summary.as_ref().map(|s| s.covers).unwrap_or(0);
                }
                self.summary_made(text, covers, egress, cx);
                return true;
            }
            AskMsg::Host(m) => {
                let near = self.near_end();
                self.on_host_msg(turn, m, cx);
                if near {
                    self.scroll_to_end();
                }
                return true;
            }
            AskMsg::By(who) => {
                if let Some(r) = &mut self.running {
                    r.via = Some(who);
                }
                return true;
            }
            m => m,
        };
        let Some(t) = self.chat.turns.iter_mut().find(|t| t.id == turn) else {
            self.running = None;
            return false;
        };
        let mut to_store: Option<StoredTurn> = None;
        // Some(failed) when the answer ended
        let mut finished: Option<bool> = None;
        let mut failed_cloud = false;
        let over = match msg {
            AskMsg::Step(s) => {
                if !matches!(t.state, TurnState::Streaming) {
                    t.state = TurnState::Working(s);
                }
                false
            }
            AskMsg::Shut(l) => {
                t.shut = l;
                false
            }
            AskMsg::Sent(s) => {
                t.sent = super::service::Sent { usage: std::mem::take(&mut t.sent.usage), ..s };
                false
            }
            AskMsg::Usage(u) => {
                t.sent.usage.add(&u);
                false
            }
            AskMsg::Compacted { .. } | AskMsg::By(_) => false,
            AskMsg::Token(tok) => {
                t.text.push_str(&tok);
                t.state = TurnState::Streaming;
                false
            }
            AskMsg::Done(a) => {
                t.text = a.text.clone();
                t.state = TurnState::Done {
                    citations: a.citations.clone(),
                    unknown: a.unknown,
                    egress: a.egress.clone(),
                    region: if matches!(a.egress, Egress::Cloud { .. }) { region_now } else { None },
                    via: if matches!(a.egress, Egress::Cloud { .. }) { via_now.clone() } else { None },
                    provider: Some(a.provider),
                    model: a.model.clone(),
                    truncated: a.truncated,
                };
                crate::diag::info(
                    "quill: answer",
                    &[
                        ("turn", turn.into()),
                        ("provider", a.provider.id().into()),
                        ("model", crate::diag::text(&a.model)),
                        ("chars", a.text.chars().count().into()),
                        ("citations", a.citations.len().into()),
                        ("dont_know", a.unknown.into()),
                        ("cut_by_length", a.truncated.into()),
                        ("left_device", a.egress.left_machine().into()),
                    ],
                );
                if let Some(ns) = &a.native_search {
                    t.acts.used_native(ns);
                }
                if t.plan == super::plan_view::PlanTurn::Propose {
                    t.acts.plan = folio_quill::plan::parse(&a.text).map(|(_, steps)| folio_quill::plan::PlanCard::new(steps));
                }
                let mut stored = StoredTurn::from_answer(&t.question, &a, t.sent.clone());
                stored.acts = t.acts.clone();
                stored.images = t.images.clone();
                stored.pages = t.pages.clone();
                stored.open_page = t.open_page.clone();
                if matches!(a.egress, Egress::Cloud { .. }) {
                    stored.region = region_now;
                    stored.via = via_now;
                }
                to_store = Some(stored);
                finished = Some(false);
                true
            }
            AskMsg::Host(_) => false,
            AskMsg::Shrunk(e) | AskMsg::Failed(e) => {
                let provider = provider_now;
                t.state = if e.kind == ErrorKind::Cancelled {
                    TurnState::Cancelled
                } else {
                    TurnState::Failed { kind: e.kind, message: if e.kind == ErrorKind::ContextTooLong { super::context::too_long_message(&e.message, &t.question) } else { e.message.clone() }, provider }
                };
                crate::diag::debug("quill: turn finished with failure", &[("turn", turn.into()), ("kind", error_word(e.kind).into())]);
                finished = Some(e.kind != ErrorKind::Cancelled);
                failed_cloud = provider_now == Some(ProviderKind::Cloud);
                // the question was stored when it was sent: the answer is kept as failed (or stopped)
                to_store = Some(match &t.state {
                    TurnState::Failed { kind, message, provider } => backend::StoredTurn::failed(t, *kind, message, *provider),
                    _ => backend::StoredTurn::stopped(t),
                });
                true
            }
        };
        if failed_cloud {
            // who there is, or the ink, is not what was thought
            self.cloud_fresh(true, cx);
        }
        // «Avisarme al pasar de N tokens al mes» (usage.rs): a warning once a month, never a block
        if finished.is_some() {
            for (id, limit) in self.prefs.usage_limits.clone() {
                if let Some(used) = super::usage::limit_passed(&id, limit) {
                    let name = self.prefs.connection(&id).map(|c| c.display_name()).unwrap_or_else(|| tr!("quillset-service-this-connection"));
                    crate::diag::info("quill: usage limit passed", &[("limit", limit.into()), ("month_tokens", used.into())]);
                    cx.emit(QuillEvent::Toast { message: tr!("quillset-service-limit-passed", tokens = super::context::thousands(limit as usize), name = name.as_str()), error: false });
                }
            }
        }
        // the mascots: an error is an «oops»; an answer finished with the small chat closed, the green dot
        match finished {
            // (the assistant has a Quill of its own)
            _ if self.in_apart => {}
            Some(true) => {
                self.look_cue(super::mascot::Gesture::Oops, cx);
                self.look_finished(cx);
            }
            Some(false) => self.look_finished(cx),
            None => {}
        }
        if over {
            self.running = None;
            self.engine.touch();
        }
        if let Some(failed) = finished {
            self.plan_ended(turn, !failed && to_store.as_ref().is_some_and(|s| s.ended == backend::Ended::Done), cx);
        }
        if let Some(st) = to_store.filter(|_| !self.chat.temporary) {
            self.store_turn(turn, st, cx);
        }
        if near {
            self.scroll_to_end();
        }
        cx.notify();
        !over
    }

    fn near_end(&self) -> bool {
        if self.in_bg {
            return false;
        }
        let h = if self.full { &self.scroll_full } else { &self.scroll_panel };
        let max = h.max_offset().y;
        let off = -h.offset().y;
        max - off < gpui::px(120.)
    }

    pub(crate) fn scroll_to_end(&self) {
        if self.in_bg {
            return; // another conversation is on screen
        }
        self.scroll_panel.scroll_to_bottom();
        self.scroll_full.scroll_to_bottom();
    }

    // -- conversations -------------------------------------------------------------------------

    /// What a new conversation is created with (its title from the first question).
    fn conv_new(&self, question: &str) -> backend::ConvNew {
        backend::ConvNew {
            title: if self.chat.title.is_empty() { title_from(question) } else { self.chat.title.clone() },
            context_page: if self.chat.page_off { None } else { self.chat.pinned_page.clone().or_else(|| self.open_page.clone()).map(|p| p.page_id) },
            pages: self.chat.pages.clone(),
        }
    }

    /// The conversation shown or the background one, by its epoch.
    fn chat_by_epoch(&mut self, epoch: usize) -> Option<&mut Chat> {
        if self.chat.epoch == epoch {
            Some(&mut self.chat)
        } else {
            self.bg.iter_mut().chain(&mut self.apart).find(|c| c.epoch == epoch)
        }
    }

    /// The question goes into the notebook as soon as it is sent (owner, 2026-12-15): the conversation is listed
    /// at once and nothing is lost by leaving Quill before the answer comes.
    pub(crate) fn begin_store(&mut self, turn: u64, cx: &mut Context<Self>) {
        let Some(nb) = self.nb.clone() else { return };
        if self.chat.temporary {
            return;
        }
        let Some(t) = self.chat.turns.iter().find(|t| t.id == turn) else { return };
        let (asked, slot) = (StoredTurn::asked(t), t.slot.clone());
        let (conv, meta, epoch) = (self.chat.conv_id.clone(), self.conv_new(&asked.question), self.chat.epoch);
        let title = meta.title.clone();
        let task = cx.background_spawn(async move { backend::begin_turn(&nb.writer, conv, meta, asked, slot) });
        cx.spawn(async move |this, cx| {
            let res = task.await;
            this.update(cx, |this, cx| match res {
                Ok((id, _)) => {
                    if let Some(chat) = this.chat_by_epoch(epoch) {
                        chat.conv_id = Some(id);
                        if chat.title.is_empty() {
                            chat.title = title;
                        }
                    }
                    this.load_convs(cx);
                }
                Err(e) => {
                    crate::diag::error("quill: could not save the question in the notebook", &[("phase", "save".into()), ("error", crate::diag::err(&e))]);
                    cx.emit(QuillEvent::Toast { message: tr!("quillset-service-save-failed"), error: true });
                }
            })
            .ok();
        })
        .detach();
    }

    /// The answer (done, stopped or failed) into the message its question left.
    fn store_turn(&mut self, turn: u64, stored: StoredTurn, cx: &mut Context<Self>) {
        let Some(nb) = self.nb.clone() else { return };
        let Some(slot) = self.chat.turns.iter().find(|t| t.id == turn).map(|t| t.slot.clone()) else { return };
        let conv = self.chat.conv_id.clone();
        let meta = self.conv_new(&stored.question);
        let title = meta.title.clone();
        let epoch = self.chat.epoch;
        let task = cx.background_spawn(async move { backend::end_turn(&nb.writer, conv, meta, stored, slot) });
        cx.spawn(async move |this, cx| {
            let res = task.await;
            this.update(cx, |this, cx| match res {
                Ok((id, msg_id)) => {
                    let shown = this.chat.epoch == epoch;
                    if let Some(chat) = this.chat_by_epoch(epoch) {
                        chat.conv_id = Some(id);
                        if chat.title.is_empty() {
                            chat.title = title;
                        }
                        if let Some(t) = chat.turns.iter_mut().find(|t| t.id == turn) {
                            t.stored = true;
                            t.acts.msg_id = Some(msg_id);
                        }
                    }
                    // a summary made before the conversation existed in the notebook
                    if shown && this.chat.summary.as_ref().is_some_and(|s| !s.saved) {
                        this.save_summary(cx);
                    }
                    if shown && this.chat.stale {
                        this.chat_refresh(cx);
                    }
                    this.load_convs(cx);
                }
                Err(e) => {
                    crate::diag::error("quill: could not save the answer in the notebook", &[("phase", "save".into()), ("turn", turn.into()), ("error", crate::diag::err(&e))]);
                    cx.emit(QuillEvent::Toast { message: tr!("quillset-service-save-failed"), error: true });
                }
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn load_convs(&mut self, cx: &mut Context<Self>) {
        let Some(nb) = self.nb.clone() else { return };
        let task = cx.background_spawn(async move { backend::list_conversations(&nb.db) });
        self.convs_task = Some(cx.spawn(async move |this, cx| {
            let res = task.await;
            this.update(cx, |this, cx| {
                match res {
                    Ok(list) => this.convs = list,
                    Err(e) => crate::diag::warn("quill: could not list the chats", &[("error", crate::diag::err(&e))]),
                }
                this.convs_loaded = true;
                cx.notify();
            })
            .ok();
        }));
    }

    /// A new conversation (the current one is kept in the list if it was stored).
    pub fn new_chat(&mut self, cx: &mut Context<Self>) {
        self.memory_close(cx);
        let pinned = if self.full { self.chat.pinned_page.clone() } else { None };
        let from_panel = self.full && self.chat.from_panel;
        self.leave_chat(cx);
        self.chat = Chat { epoch: next_epoch(), pinned_page: pinned, from_panel, ..Default::default() };
        cx.notify();
    }

    /// Whether the answer being written belongs to the conversation on screen.
    fn running_here(&self) -> bool {
        self.running.as_ref().is_some_and(|r| self.chat.turns.iter().any(|t| t.id == r.turn))
    }

    /// Before another conversation is shown: one whose answer is still being written keeps going in the
    /// background (owner, 2026-12-15); a temporary one stops (it is never kept). Otherwise it is learnt from now.
    fn leave_chat(&mut self, cx: &mut Context<Self>) {
        self.cancel_compaction(cx);
        if self.running_here() && !self.chat.temporary {
            self.bg = Some(std::mem::take(&mut self.chat));
            return;
        }
        self.learn_chat_left(); // memory: the conversation left is learnt now
        if self.running_here() {
            self.cancel(cx);
        }
    }

    /// Switch the temporary chat on or off. Turning it on starts a clean, unstored conversation.
    pub fn toggle_temporary(&mut self, cx: &mut Context<Self>) {
        let on = !self.chat.temporary;
        if on || !self.chat.turns.is_empty() {
            self.new_chat(cx);
        }
        self.chat.temporary = on;
        cx.notify();
    }

    /// Another device of this person changed something of the notebook (Folio Cloud).
    pub(crate) fn remote_changed(&mut self, p: &crate::cloud::live::Pending, cx: &mut Context<Self>) {
        self.learn_elsewhere(p.pages.iter().chain(&p.chats).cloned().collect());
        if p.memory || p.all {
            self.memory_reload(cx);
        }
        if !p.chats.is_empty() || p.all {
            self.load_convs(cx);
            if self.chat.conv_id.as_ref().is_some_and(|id| p.all || p.chats.contains(id)) {
                self.chat_refresh(cx);
            }
        }
    }

    /// The conversation on screen changed on another device: take in what is new, leaving the rest as it is. While
    /// an answer is being written here it waits for its end (`store_turn`).
    fn chat_refresh(&mut self, cx: &mut Context<Self>) {
        self.chat.stale = self.running_here();
        let (false, Some(nb), Some(id)) = (self.chat.stale, self.nb.clone(), self.chat.conv_id.clone()) else { return };
        let epoch = self.chat.epoch;
        let conv = id.clone();
        let task = cx.background_spawn(async move {
            let meta = backend::list_conversations(&nb.db)?.into_iter().find(|c| c.id == id);
            Ok::<_, anyhow::Error>((meta, backend::load_conversation(&nb.db, &id)?, backend::conversation_pages(&nb.db, &id)?, backend::conversation_summary(&nb.db, &id)?))
        });
        cx.spawn(async move |this, cx| {
            let res = task.await;
            this.update(cx, |this, cx| {
                if this.chat.epoch != epoch || this.chat.conv_id.as_ref() != Some(&conv) {
                    return;
                }
                if this.running_here() {
                    this.chat.stale = true;
                    return;
                }
                match res {
                    // deleted there
                    Ok((None, ..)) => {
                        this.chat.conv_id = None;
                        this.new_chat(cx);
                    }
                    Ok((Some(meta), turns, pages, summary)) => {
                        this.chat.title = meta.title;
                        this.chat.pages = pages;
                        this.chat.summary = summary;
                        let mut old = std::mem::take(&mut this.chat.turns);
                        let more = turns.len() > old.len();
                        for st in turns {
                            let msg = st.acts.msg_id;
                            let of = |t: &UiTurn| t.acts.msg_id.or_else(|| t.slot.lock().ok().and_then(|s| s.as_ref().map(|s| s.1)));
                            if let Some(i) = old.iter().position(|t| msg.is_some() && of(t) == msg && (t.text == st.answer || !t.stored)) {
                                this.chat.turns.push(old.remove(i));
                                continue;
                            }
                            let key = this.next_turn;
                            this.next_turn += 1;
                            let t = st.into_ui(key);
                            *t.slot.lock().unwrap_or_else(|e| e.into_inner()) = msg.map(|m| (conv.clone(), m));
                            this.chat.turns.push(t);
                        }
                        // a question that could not be stored stays on screen
                        this.chat.turns.extend(old.into_iter().filter(|t| !t.stored));
                        if more {
                            this.scroll_to_end();
                        }
                    }
                    Err(e) => crate::diag::warn("quill: could not read the chat again", &[("error", crate::diag::err(&e))]),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Show a stored conversation.
    pub fn open_conv(&mut self, id: String, cx: &mut Context<Self>) {
        self.memory_close(cx); // memory: back to the conversation
        if self.chat.conv_id.as_deref() == Some(id.as_str()) {
            return;
        }
        let Some(nb) = self.nb.clone() else { return };
        if self.apart.as_ref().is_some_and(|c| c.conv_id.as_deref() == Some(id.as_str())) {
            return self.show_apart(cx);
        }
        // the conversation still being answered: shown again as it is (from memory, still streaming)
        if self.bg.as_ref().is_some_and(|c| c.conv_id.as_deref() == Some(id.as_str())) {
            self.leave_chat(cx);
            self.chat = self.bg.take().unwrap_or_default();
            self.scroll_to_end();
            cx.notify();
            return;
        }
        self.leave_chat(cx);
        let meta = self.convs.iter().find(|c| c.id == id).cloned();
        let epoch = next_epoch();
        self.chat = Chat {
            conv_id: Some(id.clone()),
            title: meta.as_ref().map(|m| m.title.clone()).unwrap_or_default(),
            epoch,
            ..Default::default()
        };
        let conv_id = id.clone();
        let task = cx.background_spawn(async move {
            let turns = backend::load_conversation(&nb.db, &id)?;
            let pages = backend::conversation_pages(&nb.db, &id).unwrap_or_default();
            let summary = backend::conversation_summary(&nb.db, &id).unwrap_or_default();
            let page = match meta.and_then(|m| m.context_page) {
                Some(pid) => backend::page_title(&nb.db, &pid).ok().flatten().map(|title| OpenPage { page_id: pid, title }),
                None => None,
            };
            Ok::<_, anyhow::Error>((turns, page, pages, summary))
        });
        cx.spawn(async move |this, cx| {
            let res = task.await;
            this.update(cx, |this, cx| {
                if this.chat.epoch != epoch {
                    return;
                }
                match res {
                    Ok((turns, page, pages, summary)) => {
                        this.chat.pinned_page = page;
                        this.chat.pages = pages;
                        this.chat.summary = summary;
                        for st in turns {
                            let key = this.next_turn;
                            this.next_turn += 1;
                            let mut t = st.into_ui(key);
                            // a retried answer is written into its own message
                            t.slot = std::sync::Arc::new(std::sync::Mutex::new(t.acts.msg_id.map(|m| (conv_id.clone(), m))));
                            this.chat.turns.push(t);
                        }
                        this.scroll_to_end();
                    }
                    Err(e) => cx.emit(QuillEvent::Toast { message: tr!("quillset-service-open-failed", error = format!("{e:#}")), error: true }),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub fn start_rename(&mut self, id: String, window: &mut gpui::Window, cx: &mut Context<Self>) {
        let title = self.convs.iter().find(|c| c.id == id).map(|c| c.title.clone()).unwrap_or_default();
        self.rename_field.update(cx, |f, cx| {
            f.set_value(&title, cx);
            f.select_all(cx);
            f.focus(window, cx);
        });
        self.renaming = Some(id);
        cx.notify();
    }

    pub(crate) fn finish_rename(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.renaming.take() else { return };
        let title = self.rename_field.read(cx).value().trim().to_string();
        let Some(nb) = self.nb.clone() else { return };
        if title.is_empty() {
            cx.notify();
            return;
        }
        if let Some(c) = self.convs.iter_mut().find(|c| c.id == id) {
            c.title = title.clone();
        }
        if self.chat.conv_id.as_deref() == Some(id.as_str()) {
            self.chat.title = title.clone();
        }
        let task = cx.background_spawn(async move { backend::rename_conversation(&nb.writer, &id, &title) });
        cx.spawn(async move |this, cx| {
            if let Err(e) = task.await {
                this.update(cx, |this, cx| {
                    cx.emit(QuillEvent::Toast { message: tr!("quillset-service-rename-failed", error = format!("{e:#}")), error: true });
                    this.load_convs(cx);
                })
                .ok();
            }
        })
        .detach();
        cx.notify();
    }

    pub fn ask_delete(&mut self, id: String, cx: &mut Context<Self>) {
        self.delete_target = Some(id);
        cx.notify();
    }

    pub fn cancel_delete(&mut self, cx: &mut Context<Self>) {
        self.delete_target = None;
        cx.notify();
    }

    pub fn confirm_delete(&mut self, cx: &mut Context<Self>) {
        let (Some(id), Some(nb)) = (self.delete_target.take(), self.nb.clone()) else { return };
        let is = |c: &Chat| c.conv_id.as_deref() == Some(id.as_str());
        if is(&self.chat) {
            if self.running_here() {
                // stopped without storing anything more: it is being deleted
                self.chat.temporary = true;
                self.cancel(cx);
            }
            self.new_chat(cx);
        }
        if let Some(bg) = self.bg.as_mut().filter(|c| is(c)) {
            bg.temporary = true;
            self.cancel(cx);
            self.bg = None;
        }
        if let Some(c) = self.apart.as_mut().filter(|c| is(c)) {
            c.temporary = true;
            if self.running.as_ref().is_some_and(|r| c.has(r.turn)) {
                self.cancel(cx);
            }
            self.apart = None;
        }
        self.convs.retain(|c| c.id != id);
        let task = cx.background_spawn(async move { backend::delete_conversation(&nb.writer, &id) });
        cx.spawn(async move |this, cx| {
            let res = task.await;
            this.update(cx, |this, cx| {
                match res {
                    Ok(()) => cx.emit(QuillEvent::Toast { message: tr!("quillset-service-deleted"), error: false }),
                    Err(e) => cx.emit(QuillEvent::Toast { message: tr!("quillset-service-delete-failed", error = format!("{e:#}")), error: true }),
                }
                this.load_convs(cx);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// The stored conversations matching the search field.
    pub(crate) fn filtered_convs(&self, cx: &App) -> Vec<ConvMeta> {
        let q = fold(self.conv_query.read(cx).value());
        self.convs.iter().filter(|c| q.is_empty() || fold(&c.title).contains(&q)).cloned().collect()
    }

    // -- citations -----------------------------------------------------------------------------

    pub fn open_citation(&mut self, c: &Citation, cx: &mut Context<Self>) {
        let s = &c.source;
        if let Some(url) = s.web_url() {
            // a web page opens in the system browser (web_save: «Guardar como página» is offered on the chip)
            crate::diag::info("quill: web citation opened", &[("site", crate::diag::text(folio_quill::web::site(url)))]);
            crate::kinds::open_url(cx, url);
        } else if let Some(id) = s.memory_id() {
            // memory: a cited memory opens Quill › Memoria on it
            self.open_memory(Some(id), cx);
        } else if let Some(n) = s.notebook.as_ref().filter(|n| self.nb.as_ref().is_none_or(|nb| nb.id != n.id)) {
            // (an event has no address: its notebook)
            crate::deep_link::go(s.page_id.as_deref().unwrap_or_default(), Some(n.id.clone()), s.block_id.clone());
        } else if let Some(ev) = &s.event_id {
            cx.emit(QuillEvent::OpenEvent { event_id: ev.clone() });
        } else if let Some(p) = &s.page_id {
            cx.emit(QuillEvent::OpenBlock { page_id: p.clone(), block_id: s.block_id.clone() });
        }
    }

    // -- consent -------------------------------------------------------------------------------

    pub(crate) fn ask_consent(&mut self, kind: ProviderKind, then: AfterConsent, cx: &mut Context<Self>) {
        self.ask_consent_to(kind, None, then, cx);
    }

    /// [`Self::ask_consent`] for a request that goes to `url` (a task's own connection).
    pub(crate) fn ask_consent_to(&mut self, kind: ProviderKind, url: Option<String>, then: AfterConsent, cx: &mut Context<Self>) {
        // (the assistant asks in its own window)
        let here = !matches!(then, AfterConsent::Apart(_));
        self.consent = Some(ConsentAsk { kind, url, then });
        let hold = tokens(cx).motion_base;
        self.consent_presence.set(here, hold, cx);
        cx.notify();
    }

    pub fn consent_answer(&mut self, accepted: bool, cx: &mut Context<Self>) {
        let hold = tokens(cx).motion_base;
        self.consent_presence.set(false, hold, cx);
        let Some(ask) = self.consent.clone() else { return };
        if matches!(ask.then, AfterConsent::Apart(_)) {
            self.consent = None;
        }
        if !accepted {
            crate::diag::info("quill: consent declined, nothing sent", &[("provider", ask.kind.id().into())]);
            if let AfterConsent::Ask(q, surface) = &ask.then {
                // The question goes back to the composer: nothing was sent.
                let q = q.clone();
                self.input(*surface).update(cx, |f, cx| f.set_value(&q, cx));
            }
            cx.notify();
            return;
        }
        let id = ask.kind.id().to_string();
        self.change_prefs(|p| {
            if ask.kind == ProviderKind::Cloud {
                folio_quill::cloud::agree_to(ask.then.what(), p.cloud_eu, &mut p.consent);
            } else if !p.consent.contains(&id) {
                p.consent.push(id);
            }
        }, cx);
        crate::diag::info("quill: consent accepted", &[("provider", ask.kind.id().into())]);
        match ask.then {
            AfterConsent::Ask(q, surface) => {
                // The question waited in the composer: it goes now, so the composer empties.
                let waiting = self.input(surface).read(cx).value().trim() == q.trim();
                if self.ask(q, surface, cx) && waiting {
                    self.input(surface).update(cx, |f, cx| f.clear(cx));
                }
            }
            AfterConsent::Apart(q) => drop(self.ask_apart(q, false, false, false, cx)),
            AfterConsent::Test => self.setup_test(cx),
            AfterConsent::Import => self.import_run(cx),
            AfterConsent::Learn { model, kinds } => self.learn_agreed(ask.kind, model, kinds, cx),
            AfterConsent::Inline | AfterConsent::Picture(super::draw::DrawThen::Page) => {}
            AfterConsent::Picture(super::draw::DrawThen::Chat(turn, key)) => self.draw_go(turn, key, cx),
            AfterConsent::LiveHelp => super::live_help::agreed(cx),
            AfterConsent::Recording(then) => cx.emit(QuillEvent::RecordingAgreed(then)),
            AfterConsent::Summarize { page_id, block_id, title, names: false } => {
                self.summarize_meeting(page_id, block_id, title, cx);
            }
            AfterConsent::Summarize { page_id, block_id, title, names: true } => {
                self.name_speakers(page_id, block_id, title, cx);
            }
        }
    }

    pub fn revoke_consent(&mut self, kind: ProviderKind, cx: &mut Context<Self>) {
        let id = kind.id().to_string();
        self.change_prefs(
            |p| {
                p.consent.retain(|c| *c != id && !(kind == ProviderKind::Cloud && folio_quill::cloud::is_permission(c)));
                // (allowing questions again later is not allowing it to learn)
                p.memory.withdraw(kind);
            },
            cx,
        );
        self.mem.warn = None;
        crate::diag::info("quill: consent withdrawn", &[("provider", kind.id().into())]);
    }

    pub(crate) fn close_sheets(&mut self, cx: &mut Context<Self>) {
        let hold = tokens(cx).motion_base;
        if self.consent_presence.is_open() {
            self.consent_presence.set(false, hold, cx);
        }
        self.delete_target = None;
        self.conns.delete = None;
        if self.setup_presence.is_open() {
            self.setup_presence.set(false, hold, cx);
        }
    }


    // -- the index -----------------------------------------------------------------------------

    fn start_indexer(&mut self, cx: &mut Context<Self>) {
        // Quill, or the local MCP server's `buscar` (mcp_glue.rs).
        if self.indexer.is_some() || !(self.prefs.enabled || self.prefs.mcp.enabled) {
            return;
        }
        let Some(nb) = self.nb.clone() else { return };
        let stop = Arc::new(AtomicBool::new(false));
        let pause = Arc::new(AtomicBool::new(self.recording));
        let pc_pause = Arc::new(AtomicBool::new(self.learner.pc_hold()));
        let (tx, mut rx) = unbounded::<backend::IndexReport>();
        let (s2, p2, pc2) = (stop.clone(), pause.clone(), pc_pause.clone());
        // Vectors only with Quill on: for the MCP server alone, words (no model is loaded for it).
        let embed = self.prefs.local_embeddings && self.prefs.enabled;
        let engine = self.engine.handle();
        crate::threads::job("folio-quill-index", move || backend::index_loop(nb.db, nb.writer, embed, engine, s2, p2, pc2, tx));
        let task = cx.spawn(async move |this, cx| {
            while let Some(r) = rx.next().await {
                if this.update(cx, |this, cx| {
                    this.index.chunks = r.chunks;
                    this.index.pending = r.pending;
                    this.index.vectors = r.vectors;
                    this.index.running = r.running;
                    this.index.error = r.error.clone();
                    cx.notify();
                })
                .is_err()
                {
                    break;
                }
            }
        });
        self.indexer = Some(Indexer { stop, pause, pc_pause, _task: task });
        self.index.paused = self.recording;
        self.index.pc_paused = self.learner.pc_hold();
    }

    /// The computer became busy with something else (`true`) or calm again: the index's vectors wait (learn.rs).
    pub(crate) fn pc_pause_index(&mut self, on: bool) {
        if let Some(ix) = &self.indexer {
            ix.pc_pause.store(on, Ordering::SeqCst);
        }
        self.index.pc_paused = on;
    }

    fn stop_indexer(&mut self) {
        if let Some(ix) = self.indexer.take() {
            ix.stop.store(true, Ordering::SeqCst);
        }
        self.index.running = false;
    }

    /// «Reconstruir el índice»: everything is chunked again (in the background).
    pub fn rebuild_index(&mut self, cx: &mut Context<Self>) {
        let Some(nb) = self.nb.clone() else { return };
        self.stop_indexer();
        self.index = IndexView { paused: self.recording, pc_paused: self.learner.pc_hold(), ..Default::default() };
        let task = cx.background_spawn(async move { backend::rebuild_index(&nb.writer) });
        cx.spawn(async move |this, cx| {
            let res = task.await;
            this.update(cx, |this, cx| {
                if let Err(e) = res {
                    cx.emit(QuillEvent::Toast { message: tr!("quillset-service-reindex-failed", error = format!("{e:#}")), error: true });
                } else {
                    cx.emit(QuillEvent::Toast { message: tr!("quillset-service-reindexing"), error: false });
                }
                this.start_indexer(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    // -- set-up --------------------------------------------------------------------------------

    /// The set-up flow. With a connection in use whose way matches `start` (or with no `start`), it changes that
    /// connection («Cambiar la clave», «Elegir otro modelo»); otherwise it adds one.
    pub fn open_setup(&mut self, start: Option<super::setup::Path>, cx: &mut Context<Self>) {
        let editing = self.prefs.active_connection().filter(|c| start.is_none() || start == Some(super::setup::path_of(c.kind)));
        self.setup = super::setup::Setup::start(start, &self.prefs, editing.as_ref());
        self.show_setup(cx);
    }

    pub(crate) fn show_setup(&mut self, cx: &mut Context<Self>) {
        let hold = tokens(cx).motion_slow;
        self.setup_presence.set(true, hold, cx);
        self.setup_name_reset(cx);
        self.setup_enter(cx);
        cx.emit(QuillEvent::SetupShown);
        cx.notify();
    }

    pub fn close_setup(&mut self, cx: &mut Context<Self>) {
        let hold = tokens(cx).motion_base;
        self.setup_presence.set(false, hold, cx);
        self.setup.cancel_work();
        // A key saved for a connection that was never added does not stay in the keyring.
        if let Some(r) = self.setup.take_orphan_key() {
            crate::threads::spawn(move || super::keys::delete(&r));
        }
        cx.notify();
    }
}

impl Drop for QuillHub {
    fn drop(&mut self) {
        self.stop_indexer();
        if let Some(r) = self.running.take() {
            r.cancel.cancel();
        }
    }
}

/// A conversation number never used before in this run (stores that finish late find their conversation by it).
fn next_epoch() -> usize {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(1);
    N.fetch_add(1, Ordering::Relaxed)
}

/// Cloud providers ask before their first request.
pub fn needs_consent(kind: ProviderKind) -> bool {
    kind.is_cloud()
}

pub use folio_quill::providers::{cloud_kinds, no_eu_notice, provider_note, region_suffix, short_label, title_from};
pub(crate) use folio_quill::providers::{error_from_word, error_word};

/// Marked «Recomendada» (owner, 2026-12-14): the local options and Mistral.
pub fn recommended(kind: ProviderKind) -> bool {
    kind.recommended()
}

/// OpenAI's EU endpoint only takes keys of projects created with European data residency
/// (<https://developers.openai.com/api/docs/guides/data-residency>): a refused key there most likely is not one.
pub fn eu_key_refused(kind: ProviderKind, url: &str, err: ErrorKind) -> bool {
    kind == ProviderKind::OpenAi && err == ErrorKind::Auth && prefs::host_of(url) == "eu.api.openai.com"
}

pub const EU_KEY_REFUSED: &str =
    "Esta clave no es de un proyecto de OpenAI con residencia en Europa. Crea uno con residencia en Europa o cambia a la región Global.";

/// [`EU_KEY_REFUSED`] in the interface language (use this one for anything shown on screen).
pub fn eu_key_refused_text() -> &'static str {
    folio_i18n::tr_static!("quillset-eu-key-refused")
}

/// What the egress line can say about an endpoint: the region of an official address, or the host of the
/// user's own address (never a region for it). Only for providers with a key.
pub fn endpoint_of(kind: ProviderKind, url: &str) -> (Option<Region>, Option<String>) {
    if !kind.needs_key() || url.trim().is_empty() {
        return (None, None);
    }
    if prefs::is_official(kind, url) {
        (Region::of_url(url), None)
    } else {
        (None, Some(prefs::host_of(url)).filter(|h| !h.is_empty()))
    }
}

/// Short name for pickers («Claude» rather than «Anthropic»).
/// A model as people read it: the catalogue's name for Folio's engine («Qwen3.5 0.8B»), the id otherwise.
pub fn model_display(kind: ProviderKind, model: &str) -> String {
    match kind {
        ProviderKind::Embedded => folio_llm::catalog::by_id(model).map(|m| m.name_text()).unwrap_or_else(|| model.to_string()),
        ProviderKind::Cloud => folio_quill::cloud::name_of(model),
        ProviderKind::Copilot if model == folio_llm::acp::DEFAULT_MODEL => tr!("quillset-service-copilot-default-model"),
        _ => model.to_string(),
    }
}

fn fold(s: &str) -> String {
    s.to_lowercase().chars().map(|c| match c { 'á' => 'a', 'é' => 'e', 'í' => 'i', 'ó' => 'o', 'ú' => 'u', 'ü' => 'u', 'ñ' => 'n', _ => c }).collect()
}

/// The conversation before a question: its turns not covered by the summary (as sent, and with their markers turned
/// into titles for a new summary), the summary and how many turns it covers.
struct Past {
    history: Vec<Turn>,
    titled: Vec<Turn>,
    summary: Option<String>,
    covers: usize,
}

/// The question's thread: retrieve, start the model if needed, stream the answer.
#[allow(clippy::too_many_arguments)]
async fn ask_thread(
    turn: u64,
    task: &'static str,
    db: PathBuf,
    vcache: Arc<std::sync::Mutex<folio_quill::retrieve::VectorCache>>,
    question: String,
    past: Past,
    open: Option<OpenPage>,
    attached: Vec<OpenPage>,
    images: Vec<folio_llm::ImagePart>,
    setup: backend::ProviderSetup,
    embed: bool,
    engine: super::engine_glue::EngineHandle,
    host: backend::HostSetup,
    cancel: CancelToken,
    tx: UnboundedSender<AskMsg>,
) {
    let t_all = web_time::Instant::now();
    // everything this thread asks the model for this turn (summaries, tool rounds, the answer)
    let tally = super::usage::TurnTally::start();
    let send = |m: AskMsg| {
        let _ = tx.unbounded_send(m);
    };
    // Every failure says in which phase it happened and what the provider said (`detail` is technical: HTTP
    // status and server text, scrubbed by the log).
    let fail = |phase: &'static str, e: LlmError| {
        if e.kind == ErrorKind::Cancelled {
            crate::diag::info("quill: question cancelled", &[("turn", turn.into()), ("phase", phase.into()), ("ms", crate::diag::since(t_all))]);
        } else {
            crate::diag::warn(
                "quill: question failed",
                &[
                    ("turn", turn.into()),
                    ("phase", phase.into()),
                    ("kind", error_word(e.kind).into()),
                    ("provider", setup.kind.id().into()),
                    ("model", crate::diag::text(&setup.model)),
                    ("task", task.into()),
                    ("message", crate::diag::text(&e.message)),
                    ("detail", e.detail.as_deref().map(crate::diag::text).into()),
                    ("ms", crate::diag::since(t_all)),
                ],
            );
        }
        let _ = tx.unbounded_send(AskMsg::Usage(tally.total()));
        let _ = tx.unbounded_send(AskMsg::Failed(e));
    };
    // The provider first: a missing key or a stopped server is said before reading anything.
    // Tools, cards and changes go to the hub through the same channel as the text.
    let (htx, mut hrx) = unbounded::<super::host::HostMsg>();
    let fwd = tx.clone();
    let (over, pumped) = futures::channel::oneshot::channel::<()>();
    crate::threads::job("folio-quill-cards", move || async move {
        while let Some(m) = hrx.next().await {
            let _ = fwd.unbounded_send(AskMsg::Host(m));
        }
        drop(over);
    });
    let mut step = |s: &str| send(AskMsg::Step(s.to_string()));
    let agent_tools = host.copilot_tools;
    let mut host = host;
    if host.plan.proposes() {
        // only reading: no other app's tools, no pictures
        (host.external, host.pictures) = (Default::default(), false);
    }
    // GitHub Copilot with tools: Quill's own through a private server for this question (the chat's host, its rules
    // and cards). If it cannot start, Copilot answers with the external servers only and is told so.
    let bridge = if agent_tools {
        match super::copilot_bridge::CopilotBridge::start() {
            Ok(b) => Some(b),
            Err(e) => {
                crate::diag::warn("quill: copilot bridge did not start, Copilot goes without Quill's tools", &[("turn", turn.into()), ("error", crate::diag::text(format!("{e:?}")))]);
                None
            }
        }
    } else {
        None
    };
    let made = if agent_tools {
        // each use asked in the conversation
        Ok(backend::copilot_with_tools(&setup, &host.external, bridge.as_ref().map(|b| b.link()), host.taint, htx.clone(), cancel.clone()))
    } else {
        backend::make_provider(&setup, &engine, &cancel, &mut step)
    };
    let provider = match made {
        Ok(p) => p,
        Err(e) => {
            drop(htx);
            let _ = pumped.await;
            return fail("provider", e);
        }
    };
    crate::diag::debug("quill: provider ready", &[("turn", turn.into()), ("provider", provider.kind().id().into()), ("model", crate::diag::text(&setup.model)), ("ms", crate::diag::since(t_all))]);
    if cancel.is_cancelled() {
        return fail("provider", LlmError::cancelled());
    }
    send(AskMsg::Step(tr!("quillset-service-searching")));
    let embedder = if embed { engine.embedder() } else { None };
    let t_retrieve = web_time::Instant::now();
    let others = host.wide.as_ref().map(|p| super::others::open(&db, p, setup.kind, &cancel)).unwrap_or_default();
    let notebooks = folio_quill::wide::rule(&others.open.iter().map(|o| &o.far).collect::<Vec<_>>(), &others.shut);
    if !others.shut.is_empty() {
        send(AskMsg::Shut(others.shut.clone()));
    }
    let mut sources = match backend::retrieve(&db, embedder.as_deref(), &others.open, &vcache, &question, open.as_ref(), &attached, &setup, &cancel) {
        Ok(s) => s,
        Err(e) => return fail("retrieve", e),
    };
    crate::diag::debug("quill: sources retrieved", &[("turn", turn.into()), ("sources", sources.len().into()), ("with_vectors", embedder.is_some().into()), ("ms", crate::diag::since(t_retrieve))]);
    // memory: the profile (always, in the system prompt), then pinned memories and the closest to the question
    // (none in a temporary chat)
    let budget = super::memory_view::memory_budget(backend::context_tokens(&setup));
    let memory = super::memory_view::memory_for(&db, embedder.as_deref(), &question, host.temporary, budget, &cancel);
    crate::diag::debug("quill: memory for the question", &[("turn", turn.into()), ("source_memories", memory.sources.len().into()), ("profile", memory.profile.len().into()), ("budget_tokens", budget.into())]);
    sources.extend(memory.sources);
    folio_quill::renumber(&mut sources);
    if cancel.is_cancelled() {
        return fail("retrieve", LlmError::cancelled());
    }
    // a plan the user read and approved: what comes by itself from a meeting does not make every step ask again
    if host.plan.carries() {
        sources.retain(|s| s.from_open_page || attached.iter().any(|p| Some(&p.page_id) == s.page_id.as_ref()) || s.kind != folio_quill::SourceKind::Meeting);
        folio_quill::renumber(&mut sources);
    }
    // what fits in the model's context: sources give way to the conversation; a conversation too long is summarised
    // (oldest turns first, with the same model); when not even that fits, the question is not sent
    let context = backend::context_tokens(&setup);
    let Past { mut history, titled, mut summary, covers } = past;
    let kind = provider.kind();
    let mut need = super::context::need_for(context, &question, &sources, images.len(), kind, &memory.profile, summary.as_deref(), &history, true);
    let own = folio_quill::budget::tokens(&folio_quill::prompt::own_block(&host.own));
    need.fixed += own + folio_quill::budget::tokens(&notebooks);
    let tools = host.tools && super::context::tools_fit(&need);
    if !host.tools && host.plan.carries() {
        return fail("plan", LlmError::new(ErrorKind::ToolsUnsupported, tr!("quillui-chat-plan-tools-off")));
    }
    if !tools && host.plan.carries() {
        return fail("plan", LlmError::new(ErrorKind::ToolsUnsupported, tr!("quillui-chat-plan-small")));
    }
    if !tools {
        need = super::context::need_for(context, &question, &sources, images.len(), kind, &memory.profile, summary.as_deref(), &history, false);
        need.fixed += own;
    }
    let mut compacted = 0;
    let plan = need.plan();
    crate::diag::info(
        "quill: prompt built",
        &[
            ("turn", turn.into()),
            ("model_context_tokens", context.into()),
            ("reply_reserve_tokens", need.reserve.into()),
            ("fixed_tokens", need.fixed.into()),
            ("sources_tokens", need.sources.iter().sum::<usize>().into()),
            ("summary_tokens", need.summary.into()),
            ("history_tokens", need.turns.iter().sum::<usize>().into()),
            ("prompt_estimated_tokens", (need.fixed + need.summary + need.sources.iter().sum::<usize>() + need.turns.iter().sum::<usize>()).into()),
            ("candidate_sources", sources.len().into()),
            ("tools", tools.into()),
            ("plan", match &plan {
                folio_quill::budget::Plan::Fits { .. } => "fits",
                folio_quill::budget::Plan::Compact { .. } => "compact",
                folio_quill::budget::Plan::TooBig { .. } => "too_big",
            }
            .into()),
        ],
    );
    match plan {
        folio_quill::budget::Plan::TooBig { over } => {
            let model = model_display(setup.kind, &setup.model);
            let pages = attached.len() + usize::from(open.is_some());
            let e = LlmError::new(ErrorKind::ContextTooLong, folio_quill::budget::too_big_message(&model, images.len(), pages))
                .with_detail(format!("estimado: sobran {over} tokens sobre un contexto de {context} ({} de instrucciones, pregunta e imágenes, {} imágenes)", need.fixed, images.len()));
            return fail("prompt", e);
        }
        folio_quill::budget::Plan::Compact { fold, sources: keep } => {
            send(AskMsg::Step(super::context::compacting()));
            let fold = fold.min(titled.len());
            let t_compact = web_time::Instant::now();
            crate::diag::info("quill: compacting the chat", &[("turn", turn.into()), ("turns_to_summarize", fold.into()), ("already_summarized", covers.into()), ("has_summary", summary.is_some().into()), ("provider", provider.kind().id().into())]);
            match folio_quill::budget::summarize_later(provider.as_ref(), summary.as_deref(), &titled[..fold], Some(context as u32), &cancel).await {
                Ok(text) => {
                    crate::diag::info("quill: chat compacted", &[("turn", turn.into()), ("summary_chars", text.chars().count().into()), ("turns", fold.into()), ("ms", crate::diag::since(t_compact))]);
                    send(AskMsg::Compacted { text: text.clone(), covers: covers + fold, egress: provider.egress() });
                    summary = Some(text);
                    history.drain(..fold);
                    compacted = fold;
                }
                Err(e) => return fail("compact", e),
            }
            sources.truncate(keep);
        }
        folio_quill::budget::Plan::Fits { sources: keep } => sources.truncate(keep),
    }
    let sources_tokens: usize = sources.iter().map(|s| folio_quill::budget::tokens(&folio_quill::prompt::source_element(s, true))).sum();
    send(AskMsg::Sent(Sent { passages: sources.len(), from_open_page: sources.iter().any(|s| s.from_open_page), sources_tokens, with_summary: summary.is_some(), compacted, usage: Default::default() }));
    match sources.first() {
        Some(s) if sources.len() == 1 => send(AskMsg::Step(tr!("quillset-service-reading-one", title = s.title.as_str()))),
        Some(_) => send(AskMsg::Step(tr!("quillset-service-reading-many", count = sources.len()))),
        None => send(AskMsg::Step(tr!("quillset-service-nothing-found"))),
    }
    // Time to the first token and to the whole answer, for the log (numbers only, never text).
    let t0 = web_time::Instant::now();
    let mut first: Option<u128> = None;
    let mut on_token = |tok: &str| {
        first.get_or_insert_with(|| t0.elapsed().as_millis());
        send(AskMsg::Token(tok.to_string()))
    };
    // Other apps' tools, when the model takes tools and nothing else brings them (Copilot uses its own way).
    let external = if tools && !agent_tools { super::ext_mcp::turn_tools(&host.external) } else { Default::default() };
    // The web (Ajustes › Quill › Web), only for Quill's own loop: never to Copilot's bridge nor to MCP clients.
    // Google refused this key's searches (free tier, web_tools::is_no_grounding): as if it had none, Ajustes says why
    let refused = super::web_tools::search_refused(&setup.key.id);
    let web = if tools && !agent_tools { super::web_tools::WebTurn::resolve(&host.web, setup.kind, refused, super::web_tools::load_key) } else { Default::default() };
    // «La búsqueda de tu proveedor»: Gemini can't search in a request with function tools, so its search is
    // `web_search`, run as a request of its own when the model asks for it; the others search inside the turn.
    let native_name = web.native.clone();
    let native_flag = web.native.is_some() && setup.kind != folio_llm::ProviderKind::Gemini;
    let mut web = web;
    if web.native.is_some() && setup.kind == folio_llm::ProviderKind::Gemini {
        web.grounded_key = setup.key.id.clone();
        match backend::make_provider(&setup, &engine, &cancel, &mut |_| {}) {
            Ok(p) => web.grounded_by = Some(p),
            Err(e) => crate::diag::warn("quill: web: no provider for the search", &[("turn", turn.into()), ("detail", e.detail.as_deref().map(crate::diag::text).into())]),
        }
    }
    let web_how = super::host::WebHow {
        prefs: host.web.clone(),
        kind: Some(setup.kind),
        key: setup.key.id.clone(),
        provider: web.asks.then(|| {
            let (setup, engine, cancel) = (setup.clone(), engine.clone(), cancel.clone());
            Box::new(move || backend::make_provider(&setup, &engine, &cancel, &mut |_| {}).ok()) as Box<dyn Fn() -> Option<Box<dyn folio_llm::ChatProvider>> + Send + Sync>
        }),
        city: host.city.clone(),
        first: host.wary,
    };
    let mut ext_specs = external.specs.clone();
    ext_specs.extend(web.specs());
    if tools && !agent_tools && host.pictures {
        ext_specs.push(folio_quill::pictures::spec());
    }
    if tools && !agent_tools && host.plan_steps > 0 {
        ext_specs.push(folio_quill::plan::step_done_spec(host.plan_steps));
    }
    let host_own = host.own;
    let host_city = host.city;
    let taint = host.taint;
    let plan = host.plan;
    let chat_host = super::host::ChatHost {
        db: db.clone(),
        writer: host.writer,
        embedder: embedder.clone(),
        conversation_id: host.conversation_id,
        temporary: host.temporary,
        appearance: host.appearance,
        rules: host.rules,
        cancel: cancel.clone(),
        tx: htx.clone(),
        external,
        web,
        web_how,
        plan,
        others: others.open,
    };
    let ev_tx = htx;
    let mut on_event = |ev: folio_quill::agent::AgentEvent| {
        if let folio_quill::agent::AgentEvent::Round(n) = &ev {
            crate::diag::debug("quill: new model round", &[("turn", turn.into()), ("round", (*n).into()), ("ms", crate::diag::since(t_all))]);
        }
        let _ = ev_tx.unbounded_send(super::host::HostMsg::Event(ev));
    };
    crate::diag::debug("quill: request to the model", &[("turn", turn.into()), ("sources_sent", sources.len().into()), ("tools", tools.into()), ("external_agent", agent_tools.into()), ("external_tools", ext_specs.len().into()), ("ms", crate::diag::since(t_all))]);
    // Copilot with tools runs Quill's tools on this host through the bridge; Quill's own loop runs them here
    let mut local = match &bridge {
        Some(b) => {
            b.serve(chat_host, &sources);
            None
        }
        None => Some(chat_host),
    };
    let mut no_tools = backend::NoTools;
    let res = {
        let found = || bridge.as_ref().map(|b| b.found()).unwrap_or_default();
        let agent_folio: Option<&dyn Fn() -> Vec<folio_quill::Source>> = if bridge.is_some() { Some(&found) } else { None };
        let host: &mut dyn folio_quill::agent::ToolHost = match local.as_mut() {
            Some(h) => h,
            None => &mut no_tools,
        };
        backend::answer(provider.as_ref(), &question, &history, &sources, images, memory.profile, host_own, plan, notebooks, context, summary, tools, ext_specs, agent_tools, agent_folio, native_flag, host_city, taint, host, &cancel, &mut on_token, &mut on_event).await
    };
    // the grounded searches' pages are always listed with the answer (Google's terms), and its suggestions shown
    let native_name = local.as_ref().map_or(native_name, |h| h.web.native.clone());
    let grounded = local.as_mut().and_then(|h| h.web.grounded.take()).filter(|_| setup.kind == folio_llm::ProviderKind::Gemini);
    let res = res.map(|mut a| {
        if let Some(g) = grounded {
            let mut next = a.citations.iter().map(|c| c.n).max().unwrap_or(0).max(sources.iter().map(|s| s.n).max().unwrap_or(0)) + 1;
            for p in g.pages {
                if !a.citations.iter().any(|c| c.source.web_url() == p.web_url()) {
                    a.citations.push(folio_quill::Citation { n: next, source: folio_quill::Source { n: next, ..p } });
                    next += 1;
                }
            }
            a.native_search = Some(folio_quill::NativeSearch { engine: native_name.clone().unwrap_or_default(), searches: g.searches.max(1), entry_point_html: g.entry_point_html, google_grounded: true });
        }
        a
    });
    drop(local);
    // the server stops and the host (and its sender) goes, so the pump can end
    if let Some(b) = bridge {
        drop(b.finish());
    }
    drop(ev_tx);
    if let Some(who) = provider.answered_by() {
        send(AskMsg::By(who));
    }
    // Copilot with tools keeps senders in its callbacks: the pump only ends once the provider is gone too
    drop(provider);
    let _ = pumped.await;
    crate::diag::info("quill: timings", &[("turn", turn.into()), ("first_token_ms", first.map(|f| f as u64).into()), ("model_ms", crate::diag::since(t0)), ("total_ms", crate::diag::since(t_all)), ("sources", sources.len().into()), ("vectors", embedder.is_some().into()), ("ok", res.is_ok().into())]);
    send(AskMsg::Usage(tally.total()));
    match res {
        Ok(a) => send(AskMsg::Done(a)),
        // the model takes less than Quill thought: learn it and ask again (only while the limit keeps going down)
        Err(e) if e.kind == ErrorKind::ContextTooLong && super::context::learn_too_long(&setup, context, folio_llm::model_docs::context_from_error(&format!("{} {}", e.message, e.detail.as_deref().unwrap_or("")))) => {
            crate::diag::warn("quill: the model refused the length", &[("turn", turn.into()), ("provider", setup.kind.id().into()), ("context_tokens", context.into()), ("detail", e.detail.as_deref().map(crate::diag::text).into())]);
            send(AskMsg::Shrunk(e));
        }
        Err(e) => fail("request", e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_are_short_and_cut_at_a_word() {
        assert_eq!(title_from("  ¿Qué quedó   pendiente?  "), "¿Qué quedó pendiente?");
        let long = "¿Qué se acordó en la revisión de diseño del editor sobre la latencia y el contraste del tema claro?";
        let t = title_from(long);
        assert!(t.ends_with('…'));
        assert!(t.chars().count() <= 60);
        assert!(!t.contains("  "));
    }

    #[test]
    fn only_cloud_providers_ask_for_consent() {
        assert!(needs_consent(ProviderKind::OpenAi));
        assert!(needs_consent(ProviderKind::Anthropic));
        assert!(needs_consent(ProviderKind::Gemini));
        assert!(needs_consent(ProviderKind::Mistral));
        assert_eq!(cloud_kinds()[0], ProviderKind::Mistral);
        assert_eq!(
            provider_note(ProviderKind::Mistral, Some(Region::Eu)),
            Some("Empresa europea. Responde desde servidores en la UE (Mistral cobra un 10 % más).")
        );
        assert_eq!(provider_note(ProviderKind::Mistral, Some(Region::Global)), Some("Empresa europea; con la región global no garantiza dónde se procesa."));
        assert!(provider_note(ProviderKind::OpenAi, Some(Region::Eu)).unwrap().contains("residencia en Europa"));
        assert!(!provider_note(ProviderKind::OpenAi, Some(Region::Global)).unwrap().contains("Europa"));
        for k in [ProviderKind::Anthropic, ProviderKind::Gemini, ProviderKind::Meta] {
            assert_eq!(provider_note(k, None), Some(folio_i18n::tr_static!("quillset-note-no-eu-may")));
            assert_eq!(no_eu_notice(k), Some(folio_i18n::tr_static!("quillset-note-no-eu-may")));
        }
        assert!(no_eu_notice(ProviderKind::DeepSeek).unwrap().contains("China"));
        assert_eq!(no_eu_notice(ProviderKind::Mistral), None);
        assert_eq!(no_eu_notice(ProviderKind::OpenAi), None);
        assert_eq!(no_eu_notice(ProviderKind::Ollama), None);
        assert!(cloud_kinds().contains(&ProviderKind::DeepSeek) && !recommended(ProviderKind::DeepSeek));
        assert!(eu_key_refused(ProviderKind::OpenAi, "https://eu.api.openai.com/v1", ErrorKind::Auth));
        assert!(!eu_key_refused(ProviderKind::OpenAi, "https://api.openai.com/v1", ErrorKind::Auth));
        assert!(!eu_key_refused(ProviderKind::OpenAi, "https://eu.api.openai.com/v1", ErrorKind::Network));
        assert!(!eu_key_refused(ProviderKind::Mistral, "https://api.eu.mistral.ai/v1", ErrorKind::Auth));
        assert_eq!(provider_note(ProviderKind::Ollama, None), None);
        assert_eq!(region_suffix(Some(Region::Eu)), " (UE)");
        assert_eq!(region_suffix(Some(Region::Global)), "");
        assert_eq!(region_suffix(None), "");
        assert_eq!(endpoint_of(ProviderKind::Mistral, "https://api.eu.mistral.ai/v1"), (Some(Region::Eu), None));
        assert_eq!(endpoint_of(ProviderKind::OpenAi, "https://api.openai.com/v1"), (Some(Region::Global), None));
        assert_eq!(endpoint_of(ProviderKind::OpenAi, "https://proxy.empresa.com/v1"), (None, Some("proxy.empresa.com".into())));
        // Even a host that looks regional claims nothing when it is not the provider's own.
        assert_eq!(endpoint_of(ProviderKind::Anthropic, "https://eu.api.openai.com/v1"), (None, Some("eu.api.openai.com".into())));
        assert_eq!(endpoint_of(ProviderKind::Ollama, "http://127.0.0.1:11434/v1"), (None, None));
        assert!(!needs_consent(ProviderKind::Embedded));
        assert!(!needs_consent(ProviderKind::Ollama));
        assert!(!needs_consent(ProviderKind::LmStudio));
        assert!(!needs_consent(ProviderKind::Fake));
    }

    /// The assistant over other programs asks in a conversation of its own.
    #[test]
    #[cfg(target_os = "linux")]
    fn the_assistant_leaves_the_chat_of_folio_as_it_was() {
        let seen = std::rc::Rc::new(std::cell::Cell::new(false));
        let done = seen.clone();
        gpui_platform::headless().run(move |cx| {
            let page = OpenPage { page_id: "p".into(), title: "P".into() };
            let hub = cx.new(QuillHub::new);
            hub.update(cx, |h, cx| {
                h.open_page = Some(page.clone());
                h.push_turn("en Folio".into(), Surface::Panel, Some(page.clone()), cx);
                h.chat.title = "Folio".into();
                h.input_panel.update(cx, |i, cx| i.set_value("a medias", cx));
                let (epoch, off) = (h.chat.epoch, h.chat.page_off);
                let as_it_was = |h: &QuillHub, cx: &App| {
                    assert_eq!((h.chat.epoch, h.chat.page_off, h.chat.title.as_str()), (epoch, off, "Folio"));
                    assert_eq!(h.chat.turns.iter().map(|t| t.question.as_str()).collect::<Vec<_>>(), ["en Folio"]);
                    assert_eq!(h.input_panel.read(cx).value(), "a medias");
                    assert_eq!(h.context_page(Surface::Panel), Some(page.clone()));
                };
                let ask = |h: &mut QuillHub, q: &str, fresh, cx: &mut Context<QuillHub>| {
                    h.in_apart(fresh, |h| {
                        assert_eq!(h.context_page(Surface::Panel), None, "nothing of what is open in Folio");
                        h.push_turn(q.into(), Surface::Panel, None, cx)
                    })
                };
                let one = ask(h, "una", true, cx);
                as_it_was(h, cx);
                let two = ask(h, "dos", false, cx);
                assert_eq!(h.apart.as_ref().unwrap().turns.len(), 2, "it goes on");
                h.with_turn_chat(two, |h| h.chat.turns[1].text = "respuesta".into());
                assert_eq!(h.turn(two).unwrap().text, "respuesta");
                as_it_was(h, cx);
                // it goes while it is still answering: the answer goes on behind
                h.running = Some(Running { turn: two, kind: ProviderKind::Fake, region: None, via: None, cancel: CancelToken::new(), _task: Task::ready(()) });
                h.leave_apart(Some(one));
                assert!(h.apart.is_none() && h.bg.as_ref().is_some_and(|c| c.has(two)) && h.busy());
                as_it_was(h, cx);
                h.running = None;
                h.bg = None;
                // a copied text is another app's data: for its question and for those that follow it, only in its conversation
                h.in_apart(true, |h| h.chat.copied = true);
                ask(h, "resume lo copiado", false, cx);
                ask(h, "y ahora", false, cx);
                assert_eq!(h.apart.as_ref().unwrap().taint(), folio_quill::tools::Taint::app());
                assert!(!h.chat.taint().any());
                // «Abrir en Folio»
                let three = ask(h, "tres", true, cx);
                assert!(!h.apart.as_ref().unwrap().taint().any());
                h.leave_apart(Some(one)); // (the pill of before, that ends now)
                h.show_apart(cx);
                assert!(h.chat.has(three) && h.apart.is_none());
                assert_eq!(h.input_panel.read(cx).value(), "a medias");
            });
            done.set(true);
            // (once it is running: before, nobody hears it)
            cx.spawn(async move |cx| cx.update(|cx| cx.quit())).detach();
        });
        assert!(seen.get());
    }
}
