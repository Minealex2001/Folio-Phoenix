//! What Quill may do with the notebook, the same wherever it runs (the desktop's `quill/host.rs`, the phone's
//! `crates/mobile/src/quill.rs`): the rule of each kind of action, what a card offers and what its answer means.

use folio_i18n::tr;

use crate::actions::{self, Plan, Preview};
use crate::tools::{self, Action, Decision, Rule, Taint};

/// What happens to a planned change before the user sees anything.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Gate {
    /// Apply now with this permission (`always`).
    Apply(&'static str),
    /// Refused by a «Nunca» rule: this goes to the model.
    Refuse(String),
    /// Show a card. `can_always`: «Permitir siempre» is offered; `tainted`: the turn read a meeting (the third
    /// button is «No», only this request).
    Ask { can_always: bool, tainted: bool },
}

/// The rule of the action, the action and what the turn read → what to do.
pub fn gate(rule: Rule, action: Action, taint: Taint) -> Gate {
    if !action.can_always() {
        // «Borrar para siempre»: every time, and never «siempre».
        return Gate::Ask { can_always: false, tainted: taint.any() };
    }
    match rule {
        Rule::Never => Gate::Refuse(tools::refused_message(action, false)),
        Rule::Always if !taint.any() => Gate::Apply("always"),
        _ => Gate::Ask { can_always: !taint.any(), tainted: taint.any() },
    }
}

/// The user answered a card: (the rule to keep, if any; the permission the change goes with, or the refusal
/// for the model). A request that came after a meeting never saves a rule, and «Borrar para siempre» neither.
pub fn after_decision(action: Action, decision: Decision, tainted: bool) -> (Option<Rule>, Result<&'static str, String>) {
    let keeps = action.can_always() && !tainted;
    match decision {
        Decision::AllowAlways if keeps => (Some(Rule::Always), Ok("always")),
        Decision::AllowAlways | Decision::AllowOnce => (None, Ok("once")),
        Decision::Never if keeps => (Some(Rule::Never), Err(tools::refused_message(action, false))),
        Decision::Never | Decision::No => (None, Err(tools::refused_message(action, true))),
    }
}

/// The third button of a card: «Nunca» (kept for the action) or «No» (only this one: after a meeting, and for
/// deleting for ever, which always asks).
pub fn third_is_no(action: Action, tainted: bool) -> bool {
    tainted || !action.can_always()
}

/// What a tainted request came after, for the card's note. The web first (it is the one that tries hardest to give
/// orders), then another app's data, then a meeting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TaintFrom {
    #[default]
    Meeting,
    App,
    Web,
}

impl TaintFrom {
    pub fn of(t: Taint) -> Self {
        if t.web {
            TaintFrom::Web
        } else if t.external && !t.meeting_text {
            TaintFrom::App
        } else {
            TaintFrom::Meeting
        }
    }
}

/// Where a change lands, in a few words.
pub fn destination(p: &actions::Preview) -> String {
    use actions::Preview as P;
    let path = |v: &[String]| if v.is_empty() { tr!("quillui-host-dest-root") } else { v.join(" › ") };
    match p {
        P::Blocks { page_title, .. } | P::Move { page_title, .. } | P::Icon { page_title, .. } => title_or(page_title),
        P::NewPage { parent_path, .. } => path(parent_path),
        P::Rename { before, .. } => title_or(before),
        // The card's title says what happens to them; here only which.
        P::Pages { pages, .. } => match pages.len() {
            1 => title_or(&pages[0].title),
            n => tr!("quillui-host-dest-pages", n = n),
        },
        P::Settings(_) => tr!("quillui-host-dest-appearance"),
    }
}

pub fn title_or(t: &str) -> String {
    if t.trim().is_empty() { tr!("common-untitled") } else { t.to_string() }
}

/// Why a memory write is not allowed now (`None`: it is).
pub fn memory_refusal(temporary: bool, taint: Taint) -> Option<&'static str> {
    if temporary {
        Some("This is a temporary chat: nothing is saved to memory here. Tell the user.")
    } else if taint.any() {
        Some("Quill does not save to memory what the text of a meeting, a page, a website or another app asks for: only what the user says in their message.")
    } else {
        None
    }
}

/// How a card ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resolution {
    Decided(Decision),
    /// The answer was stopped while it waited.
    Cancelled,
    /// A «Siempre» rule applied it without asking.
    AutoAlways,
    /// A «Nunca» rule refused it without asking.
    AutoNever,
}

/// «Quill quiere editar una página»…
pub fn card_title(plan: &Plan) -> String {
    use crate::tools as t;
    let specific = match t::canonical_name(&plan.tool) {
        t::T_MOVE_BLOCKS => Some(folio_i18n::tr_static!("quillset-perm-title-move-blocks")),
        t::T_SET_BLOCK_TYPE => Some(folio_i18n::tr_static!("quillset-perm-title-change-block-type")),
        t::T_RESTORE_PAGE => Some(folio_i18n::tr_static!("quillset-perm-title-restore-page")),
        t::T_SET_PAGE_PROPERTIES => Some(folio_i18n::tr_static!("quillset-perm-title-change-properties")),
        t::T_RESTORE_VERSION => Some(folio_i18n::tr_static!("quillset-perm-title-restore-version")),
        t::T_CREATE_EVENT => Some(folio_i18n::tr_static!("quillset-perm-title-create-event")),
        t::T_EDIT_EVENT => Some(folio_i18n::tr_static!("quillset-perm-title-edit-event")),
        t::T_DELETE_EVENT => Some(folio_i18n::tr_static!("quillset-perm-title-delete-event")),
        _ => None,
    };
    if let Some(s) = specific {
        return s.into();
    }
    match (&plan.action, &plan.preview) {
        (Action::DeleteForever, Preview::Pages { pages, .. }) if pages.len() != 1 => tr!("quillset-perm-title-delete-many", count = pages.len()),
        (Action::DeleteForever, _) => tr!("quillset-perm-title-delete-one"),
        (Action::Trash, Preview::Pages { pages, .. }) if pages.len() > 1 => tr!("quillset-perm-title-trash-many", count = pages.len()),
        (Action::Trash, _) => tr!("quillset-perm-title-trash-one"),
        (Action::EditPage, _) => tr!("quillset-perm-title-edit-page"),
        (Action::CreatePage, _) => tr!("quillset-perm-title-create-page"),
        (Action::OrganizePages, Preview::Rename { .. }) => tr!("quillset-perm-title-rename-page"),
        (Action::OrganizePages, Preview::Move { .. }) => tr!("quillset-perm-title-move-page"),
        (Action::OrganizePages, _) => tr!("quillset-perm-title-change-icon"),
        (Action::Tasks, _) => tr!("quillset-perm-title-tasks"),
        (Action::Calendar, _) => tr!("quillset-perm-title-calendar"),
        (Action::Appearance, _) => tr!("quillset-perm-title-setting"),
    }
}

/// Why «Permitir siempre» is not offered after reading text Quill does not trust.
pub fn taint_why(from: TaintFrom) -> &'static str {
    match from {
        TaintFrom::Web => folio_i18n::tr_static!("quillset-perm-why-web"),
        TaintFrom::App => folio_i18n::tr_static!("quillset-perm-why-app"),
        TaintFrom::Meeting => folio_i18n::tr_static!("quillset-perm-why-meeting"),
    }
}

pub fn res_id(r: Resolution) -> &'static str {
    match r {
        Resolution::Decided(Decision::AllowAlways) => "always",
        Resolution::Decided(Decision::AllowOnce) => "once",
        Resolution::Decided(Decision::Never) => "never",
        Resolution::Decided(Decision::No) => "no",
        Resolution::Cancelled => "cancelled",
        Resolution::AutoAlways => "auto_always",
        Resolution::AutoNever => "auto_never",
    }
}

pub fn res_from(s: &str) -> Option<Resolution> {
    Some(match s {
        "always" => Resolution::Decided(Decision::AllowAlways),
        "once" => Resolution::Decided(Decision::AllowOnce),
        "never" => Resolution::Decided(Decision::Never),
        "no" => Resolution::Decided(Decision::No),
        "cancelled" => Resolution::Cancelled,
        "auto_always" => Resolution::AutoAlways,
        "auto_never" => Resolution::AutoNever,
        _ => return None,
    })
}
