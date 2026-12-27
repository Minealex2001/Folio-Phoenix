//! What Quill says in the first use: a line when a step opens, one per tab, and a few words about what was
//! just chosen. Texts from the approved mockup (`crates/ui/mockup/onboarding/quill.html`), adjusted where the
//! real option is another one.

use folio_llm::ProviderKind;
use folio_ui::hero::{Scene, Tint};

use super::{DevicePane, Step};
use crate::meeting_prefs::Retention;
use crate::prefs::{Accent, FormatBar};
use crate::quill::setup::Path;

/// On entering a step.
pub(super) fn step(step: Step) -> &'static str {
    match step {
        Step::Welcome | Step::Hello => "",
        Step::Resume => folio_i18n::tr_static!("onb-lines-001"),
        Step::Import => folio_i18n::tr_static!("onb-lines-002"),
        Step::Name => folio_i18n::tr_static!("onb-lines-003"),
        Step::Protection => folio_i18n::tr_static!("onb-lines-004"),
        Step::Password => folio_i18n::tr_static!("onb-lines-005"),
        Step::Key => folio_i18n::tr_static!("onb-lines-006"),
        Step::Done => folio_i18n::tr_static!("onb-lines-007"),
        Step::Look => folio_i18n::tr_static!("onb-lines-008"),
        Step::Device => folio_i18n::tr_static!("onb-lines-009"),
        Step::Cloud => folio_i18n::tr_static!("onb-lines-cloud"),
        Step::Meet => folio_i18n::tr_static!("onb-lines-010"),
        Step::Quill => folio_i18n::tr_static!("onb-lines-011"),
    }
}

/// On turning to a tab.
pub(super) fn tab(step: Step, tab: usize, pane: DevicePane) -> &'static str {
    let pick = |l: &[&'static str]| l.get(tab).copied().unwrap_or("");
    match step {
        Step::Look => pick(&[
            folio_i18n::tr_static!("onb-lines-012"),
            folio_i18n::tr_static!("onb-lines-013"),
            folio_i18n::tr_static!("onb-lines-014"),
            folio_i18n::tr_static!("onb-lines-015"),
        ]),
        Step::Device => match pane {
            DevicePane::Copies => folio_i18n::tr_static!("onb-lines-016"),
            DevicePane::Lock => folio_i18n::tr_static!("onb-lines-017"),
            DevicePane::System => folio_i18n::tr_static!("onb-lines-018"),
            DevicePane::Search => folio_i18n::tr_static!("onb-lines-019"),
        },
        Step::Meet => pick(&[folio_i18n::tr_static!("onb-lines-020"), folio_i18n::tr_static!("onb-lines-021"), folio_i18n::tr_static!("onb-lines-022")]),
        Step::Quill => pick(&[folio_i18n::tr_static!("onb-lines-023"), folio_i18n::tr_static!("onb-lines-024"), folio_i18n::tr_static!("onb-lines-025")]),
        _ => "",
    }
}

pub(super) fn accent(a: Accent) -> &'static str {
    match a {
        Accent::Amber => folio_i18n::tr_static!("onb-lines-026"),
        Accent::Blue => folio_i18n::tr_static!("onb-lines-027"),
        Accent::Violet => folio_i18n::tr_static!("onb-lines-028"),
        Accent::Green => folio_i18n::tr_static!("onb-lines-029"),
        _ => folio_i18n::tr_static!("onb-lines-accent"),
    }
}

pub(super) fn scene(s: Scene) -> &'static str {
    match s {
        Scene::Hills => folio_i18n::tr_static!("onb-lines-030"),
        Scene::Mountains => folio_i18n::tr_static!("onb-lines-031"),
        Scene::Sea => folio_i18n::tr_static!("onb-lines-032"),
        Scene::Dunes => folio_i18n::tr_static!("onb-lines-033"),
    }
}

pub(super) fn tint(t: Tint) -> &'static str {
    if t == Tint::Hour { folio_i18n::tr_static!("onb-lines-034") } else { folio_i18n::tr_static!("onb-lines-035") }
}

pub(super) fn format_bar(b: FormatBar) -> &'static str {
    match b {
        FormatBar::Float => folio_i18n::tr_static!("onb-lines-036"),
        FormatBar::Top => folio_i18n::tr_static!("onb-lines-037"),
        FormatBar::Both => folio_i18n::tr_static!("onb-lines-038"),
    }
}

pub(super) fn week(first: u32) -> &'static str {
    match first {
        6 => folio_i18n::tr_static!("onb-lines-039"),
        5 => folio_i18n::tr_static!("onb-lines-040"),
        _ => folio_i18n::tr_static!("onb-lines-041"),
    }
}

pub(super) fn copies_every(minutes: u32) -> &'static str {
    match minutes {
        360 => folio_i18n::tr_static!("onb-lines-042"),
        1440 => folio_i18n::tr_static!("onb-lines-043"),
        10_080 => folio_i18n::tr_static!("onb-lines-044"),
        _ => "",
    }
}

pub(super) fn language(code: &str) -> &'static str {
    match code {
        "es" => folio_i18n::tr_static!("onb-lines-045"),
        "en" => folio_i18n::tr_static!("onb-lines-046"),
        "ca" => "Català, perfecte.",
        "eu" => "Euskara, bikain.",
        "gl" => "Galego, perfecto.",
        "pt" => "Português, perfeito.",
        _ => folio_i18n::tr_static!("onb-lines-047"),
    }
}

pub(super) fn retention(r: Retention) -> &'static str {
    match r {
        Retention::Always => folio_i18n::tr_static!("onb-lines-048"),
        Retention::Year => folio_i18n::tr_static!("onb-lines-049"),
        Retention::Days90 => folio_i18n::tr_static!("onb-lines-050"),
        Retention::Days30 => folio_i18n::tr_static!("onb-lines-051"),
        Retention::AfterSummary => folio_i18n::tr_static!("onb-lines-052"),
    }
}

/// The audio's rule as the sample meeting shows it.
pub(super) fn retention_foot(r: Retention) -> &'static str {
    match r {
        Retention::Always => folio_i18n::tr_static!("onb-lines-053"),
        Retention::Year => folio_i18n::tr_static!("onb-lines-054"),
        Retention::Days90 => folio_i18n::tr_static!("onb-lines-055"),
        Retention::Days30 => folio_i18n::tr_static!("onb-lines-056"),
        Retention::AfterSummary => folio_i18n::tr_static!("onb-lines-057"),
    }
}

pub(super) fn brain(p: Path) -> &'static str {
    match p {
        Path::Engine => folio_i18n::tr_static!("onb-lines-058"),
        Path::Server => folio_i18n::tr_static!("onb-lines-059"),
        Path::Key => folio_i18n::tr_static!("onb-lines-060"),
        Path::Copilot => folio_i18n::tr_static!("onb-lines-061"),
        Path::Fake => folio_i18n::tr_static!("onb-lines-062"),
    }
}

pub(super) fn provider(k: ProviderKind) -> &'static str {
    match k {
        ProviderKind::Mistral => folio_i18n::tr_static!("onb-lines-063"),
        ProviderKind::DeepSeek => folio_i18n::tr_static!("onb-lines-064"),
        _ => folio_i18n::tr_static!("onb-lines-065"),
    }
}

/// A switch: what Quill says when it is turned on, and off.
pub(super) fn switch(id: &str, on: bool) -> &'static str {
    let (off, yes) = match id {
        "copies" => (folio_i18n::tr_static!("onb-lines-066"), folio_i18n::tr_static!("onb-lines-067")),
        "autostart" => (folio_i18n::tr_static!("onb-lines-068"), folio_i18n::tr_static!("onb-lines-069")),
        "tray" => (folio_i18n::tr_static!("onb-lines-070"), folio_i18n::tr_static!("onb-lines-071")),
        "crash" => (folio_i18n::tr_static!("onb-lines-072"), folio_i18n::tr_static!("onb-lines-073")),
        "lockmin" => (folio_i18n::tr_static!("onb-lines-074"), folio_i18n::tr_static!("onb-lines-075")),
        "quick" => (folio_i18n::tr_static!("onb-lines-076"), folio_i18n::tr_static!("onb-lines-077")),
        "motion" => (folio_i18n::tr_static!("onb-lines-078"), folio_i18n::tr_static!("onb-lines-079")),
        "calm" => (folio_i18n::tr_static!("onb-lines-080"), folio_i18n::tr_static!("onb-lines-081")),
        "speakers" => (folio_i18n::tr_static!("onb-lines-082"), folio_i18n::tr_static!("onb-lines-083")),
        "detect" => (folio_i18n::tr_static!("onb-lines-084"), folio_i18n::tr_static!("onb-lines-085")),
        "warn" => (folio_i18n::tr_static!("onb-lines-086"), folio_i18n::tr_static!("onb-lines-087")),
        "float" => (folio_i18n::tr_static!("onb-lines-088"), folio_i18n::tr_static!("onb-lines-089")),
        "notes" => (folio_i18n::tr_static!("onb-lines-090"), folio_i18n::tr_static!("onb-lines-091")),
        "meetings" => (folio_i18n::tr_static!("onb-lines-092"), folio_i18n::tr_static!("onb-lines-093")),
        "chats" => (folio_i18n::tr_static!("onb-lines-094"), folio_i18n::tr_static!("onb-lines-095")),
        _ => ("", ""),
    };
    if on { yes } else { off }
}

pub(super) fn rule(r: folio_quill::tools::Rule) -> &'static str {
    use folio_quill::tools::Rule;
    match r {
        Rule::Ask => folio_i18n::tr_static!("onb-lines-096"),
        Rule::Always => folio_i18n::tr_static!("onb-lines-097"),
        Rule::Never => folio_i18n::tr_static!("onb-lines-098"),
    }
}
