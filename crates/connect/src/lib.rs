//! Tasks kept in step with a service (Jira, GitHub, GitLab, Trello, YouTrack) and notices to a channel (Slack,
//! Microsoft Teams, Discord). Blocking: callers run it on a background thread.
//!
//! - [`tracker`]: what every service answers to, one file each. Nothing outside knows which one it is talking to.
//! - [`linked`]: what a task and a board remember of the service, inside their stored JSON (the old app's `external`).
//! - [`sync`]: one pass over a board: what to change here and what was changed there. It never touches the notebook.
//! - [`notice`]: the message a channel gets.
//!
//! The log gets the service, status codes, counts and durations: never a title, an address or a key.

pub mod desk;
pub mod http;
pub mod linked;
pub mod notice;
#[cfg(not(target_arch = "wasm32"))]
pub mod notion;
pub mod sync;
pub mod tracker;

use folio_interop::task_block::Status;
use folio_store::TaskPriority;
use zeroize::Zeroizing;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Service {
    Jira,
    GitHub,
    GitLab,
    Trello,
    YouTrack,
}

impl Service {
    pub const ALL: [Service; 5] = [Service::Jira, Service::GitHub, Service::GitLab, Service::Trello, Service::YouTrack];

    /// As stored (`external.provider`, the old app's words).
    pub fn id(self) -> &'static str {
        match self {
            Service::Jira => "jira",
            Service::GitHub => "github",
            Service::GitLab => "gitlab",
            Service::Trello => "trello",
            Service::YouTrack => "youtrack",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|x| x.id() == s)
    }

    /// A brand: the same in every language.
    pub fn name(self) -> &'static str {
        match self {
            Service::Jira => "Jira",
            Service::GitHub => "GitHub",
            Service::GitLab => "GitLab",
            Service::Trello => "Trello",
            Service::YouTrack => "YouTrack",
        }
    }

    /// Where it is when the user does not have their own. `None`: the address is always asked for.
    pub fn home(self) -> Option<&'static str> {
        match self {
            Service::GitHub => Some("https://api.github.com"),
            Service::GitLab => Some("https://gitlab.com"),
            Service::Trello => Some("https://api.trello.com"),
            Service::Jira | Service::YouTrack => None,
        }
    }
}

/// How to get in. The secret is only ever in the keyring (or the encrypted notebook).
#[derive(Clone)]
pub struct Login {
    pub service: Service,
    /// Without a final `/`.
    pub base: String,
    /// Jira in the cloud: the email. Trello: the API key. Empty for the rest.
    pub user: String,
    pub secret: Zeroizing<String>,
}

/// A repository, a project or a board.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub id: String,
    pub name: String,
}

/// Something a column can stand for there: a status, a list, or (GitHub, GitLab) a label.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State {
    pub id: String,
    pub name: String,
    /// What it means, when the service says so.
    pub means: Option<Status>,
}

/// One issue, card or pull request, as it is there now.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Item {
    pub id: String,
    /// What people call it: `#214`, `APP-12`.
    pub key: String,
    pub title: String,
    /// Markdown (or plain text).
    pub body: String,
    /// One of the place's states.
    pub state: String,
    pub done: bool,
    pub priority: Option<TaskPriority>,
    /// Whether the service has priorities at all: without them, the task's own is nobody else's business.
    pub has_priority: bool,
    /// `YYYY-MM-DD`.
    pub due: Option<String>,
    pub has_due: bool,
    pub assignee: Option<String>,
    pub tags: Vec<String>,
    pub url: String,
    /// When it was made and last changed, in milliseconds, by the service's clock.
    pub made: i64,
    pub at: i64,
    /// A pull or merge request: read, never written.
    pub pull: bool,
    pub steps: Vec<Step>,
}

/// An item of a Trello checklist.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub id: String,
    pub title: String,
    pub done: bool,
}

/// What to change there. `None`: leave it as it is.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Change {
    pub title: Option<String>,
    pub body: Option<String>,
    /// `(from, to)`: a label goes and another comes.
    pub state: Option<(String, String)>,
    pub priority: Option<Option<TaskPriority>>,
    pub due: Option<Option<String>>,
    /// Steps that were ticked or unticked.
    pub steps: Vec<(String, bool)>,
}

impl Change {
    pub fn is_empty(&self) -> bool {
        *self == Change::default()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The address is not one, or not one that can be used (`http` outside the home network).
    Address,
    /// The key is wrong, expired, or not allowed to do this (401, 403).
    Key,
    /// It is not there (404): often a key that cannot see it.
    Gone,
    /// Asked too much: again after so many seconds.
    Busy(u64),
    /// The workflow does not let it go there (Jira).
    NoWay(String),
    /// The service did not take it, in its own words when it says them.
    Refused(u16, String),
    Network,
    /// The answer was not what was expected.
    Odd(&'static str),
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    /// One sentence for the person.
    pub fn message(&self) -> String {
        match self {
            Error::Address => folio_i18n::tr!("connect-err-address"),
            Error::Key => folio_i18n::tr!("connect-err-key"),
            Error::Gone => folio_i18n::tr!("connect-err-gone"),
            Error::Busy(_) => folio_i18n::tr!("connect-err-busy"),
            Error::NoWay(_) => folio_i18n::tr!("connect-err-no-way"),
            Error::Refused(s, why) if why.is_empty() => folio_i18n::tr!("connect-err-refused", status = s.to_string()),
            Error::Refused(_, why) => folio_i18n::tr!("connect-err-refused-why", why = why.as_str()),
            Error::Network => folio_i18n::tr!("connect-err-network"),
            Error::Odd(_) => folio_i18n::tr!("connect-err-odd"),
        }
    }
}

/// For the log: never what the service said, which may quote a title.
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Address => f.write_str("bad address"),
            Error::Key => f.write_str("key refused"),
            Error::Gone => f.write_str("HTTP 404"),
            Error::Busy(s) => write!(f, "rate limited, {s} s"),
            Error::NoWay(_) => f.write_str("no transition"),
            Error::Refused(s, _) => write!(f, "HTTP {s}"),
            Error::Network => f.write_str("network"),
            Error::Odd(w) => write!(f, "unexpected answer: {w}"),
        }
    }
}

impl std::error::Error for Error {}
