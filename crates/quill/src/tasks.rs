//! The things Quill does, each of which can have its own model.

/// What Quill does with a model (owner, 2026-12-15: «que en cada uno puedas elegir un modelo si quieres»).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Task {
    Chat,
    Editor,
    MeetingSummary,
    MeetingNames,
    MeetingQuestions,
    Memory,
}

impl Task {
    pub const ALL: [Task; 6] = [Task::Chat, Task::Editor, Task::MeetingSummary, Task::MeetingNames, Task::MeetingQuestions, Task::Memory];

    pub fn id(self) -> &'static str {
        match self {
            Task::Chat => "chat",
            Task::Editor => "editor",
            Task::MeetingSummary => "meetingSummary",
            Task::MeetingNames => "meetingNames",
            Task::MeetingQuestions => "meetingQuestions",
            Task::Memory => "memory",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.id() == id)
    }

    pub fn label(self) -> &'static str {
        match self {
            Task::Chat => folio_i18n::tr_static!("quillset-task-chat"),
            Task::Editor => folio_i18n::tr_static!("quillset-task-editor"),
            Task::MeetingSummary => folio_i18n::tr_static!("quillset-task-meeting-summary"),
            Task::MeetingNames => folio_i18n::tr_static!("quillset-task-meeting-names"),
            Task::MeetingQuestions => folio_i18n::tr_static!("quillset-task-meeting-questions"),
            Task::Memory => folio_i18n::tr_static!("quillset-task-memory"),
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Task::Chat => folio_i18n::tr_static!("quillset-task-chat-desc"),
            Task::Editor => folio_i18n::tr_static!("quillset-task-editor-desc"),
            Task::MeetingSummary => folio_i18n::tr_static!("quillset-task-meeting-summary-desc"),
            Task::MeetingNames => folio_i18n::tr_static!("quillset-task-meeting-names-desc"),
            Task::MeetingQuestions => folio_i18n::tr_static!("quillset-task-meeting-questions-desc"),
            Task::Memory => folio_i18n::tr_static!("quillset-task-memory-desc"),
        }
    }

    /// Only models that run on this computer.
    pub fn local_only(self) -> bool {
        self == Task::Memory
    }

    /// A meeting's transcript goes to the model.
    pub fn is_meeting(self) -> bool {
        matches!(self, Task::MeetingSummary | Task::MeetingNames | Task::MeetingQuestions)
    }
}
