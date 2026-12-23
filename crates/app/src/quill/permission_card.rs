//! The permission card (mockup frame f-perm, image 3): what Quill wants to change, where, a preview of the change
//! (block differences, before → after, the exact pages of a deletion) and the three answers. A reusable piece:
//! Quill's chat draws it in the conversation and the local MCP server may draw it in its dialog.
//!
//! API:
//! - [`permission_card`]`(id, plan, &CardOpts, t, on_answer)`: the card waiting for an answer. `on_answer`
//!   receives the [`Decision`]: `AllowAlways`, `AllowOnce`, and for the third button `Never` (kept for the action)
//!   or `No` (only this request) as [`CardOpts::third_is_no`] says.
//! - [`external_card`]`(id, &ExtAsk, &CardOpts, t, on_answer)`: the same card for a tool of another app's MCP server
//!   (which app, where it runs, the tool, what Folio will send it, what the app says about the tool).
//! - [`resolved_line`]`(id, label, place, &Resolution, t, on_settings)`: the one line it collapses to, with the link
//!   to Ajustes (`place`: «Ajustes › Quill › Permisos» or «… › Herramientas externas») when a rule was kept or refused.
//! - [`preview`]`(plan, t)`: only the preview box.
//!
//! Animations: the card rises in; the resolved line fades in and its mark pops (folio-ui motion, which follows
//! «Reducir movimiento»).

use std::rc::Rc;

use folio_i18n::tr;
use folio_quill::actions::{BlockChangeKind, BlockPreview, Plan, Preview};
use folio_quill::tools::{Action, Decision};

use super::host::TaintFrom;
use folio_ui::Tokens;
use folio_ui::motion::{Edge, fade_in, pop_in, slide_in};
use folio_ui::prelude::*;
use gpui::prelude::*;
use gpui::{AnyElement, App, FontWeight, SharedString, Window, div, px, relative};

/// What the card offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CardOpts {
    /// «Permitir siempre» is offered (false for deleting for ever and after a meeting).
    pub can_always: bool,
    /// The request came after Quill read a meeting or another app's data: the note shows and the third button is «No».
    pub tainted: bool,
    /// What it read before (a meeting, another app's data, a web page): the note says so.
    pub from: TaintFrom,
    /// The third button is «No» (only this request) rather than «Nunca».
    pub third_is_no: bool,
}

pub type OnAnswer = Rc<dyn Fn(Decision, &mut Window, &mut App)>;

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

pub fn action_icon(a: Action) -> IconName {
    match a {
        Action::EditPage => IconName::Pencil,
        Action::CreatePage => IconName::FileText,
        Action::OrganizePages => IconName::Folder,
        Action::Tasks => IconName::SquareCheck,
        Action::Calendar => IconName::Calendar,
        Action::Trash => IconName::Trash2,
        Action::DeleteForever => IconName::Trash2,
        Action::Appearance => IconName::SlidersHorizontal,
    }
}

/// «Quill quiere editar una página»…
pub fn card_title(plan: &Plan) -> String {
    use folio_quill::tools as t;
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

/// Why there is no «Permitir siempre».
pub fn no_always_reason(plan: &Plan, opts: &CardOpts) -> Option<&'static str> {
    if opts.can_always {
        None
    } else if !plan.action.can_always() {
        Some(folio_i18n::tr_static!("quillset-perm-why-forever"))
    } else {
        Some(taint_why(opts.from))
    }
}

/// Why «Permitir siempre» is not offered after reading text Quill does not trust.
fn taint_why(from: TaintFrom) -> &'static str {
    match from {
        TaintFrom::Web => folio_i18n::tr_static!("quillset-perm-why-web"),
        TaintFrom::App => folio_i18n::tr_static!("quillset-perm-why-app"),
        TaintFrom::Meeting => folio_i18n::tr_static!("quillset-perm-why-meeting"),
    }
}

/// The warning of a card that comes after Quill read a meeting or another app's data.
fn taint_note(opts: &CardOpts, t: &Tokens) -> AnyElement {
    let (title, body) = match opts.from {
        TaintFrom::Web => (tr!("quillset-perm-note-web-title"), tr!("quillset-perm-note-web-body")),
        TaintFrom::App => (tr!("quillset-perm-note-app-title"), tr!("quillset-perm-note-app-body")),
        TaintFrom::Meeting => (tr!("quillset-perm-note-meeting-title"), tr!("quillset-perm-note-meeting-body")),
    };
    div()
        .flex()
        .flex_col()
        .gap(t.space_1)
        .px(t.space_2_5)
        .py(t.space_2)
        .rounded(t.radius_md)
        .bg(t.warning_soft)
        .border_1()
        .border_color(t.warning_border)
        .text_size(t.text_xs)
        .line_height(relative(t.line_normal))
        .child(div().flex().items_center().gap(t.space_1_5).font_weight(FontWeight::SEMIBOLD).text_color(t.warning).child(Icon::new(IconName::TriangleAlert).size(t.icon_xs).color(t.warning)).child(title))
        .child(div().text_color(t.text).child(body))
        .into_any_element()
}

/// The card waiting for an answer.
pub fn permission_card(id: &str, plan: &Plan, opts: &CardOpts, t: &Tokens, on_answer: OnAnswer) -> AnyElement {
    let danger = plan.action == Action::DeleteForever;
    let (ico_bg, ico_fg) = if danger {
        (t.danger_soft, t.danger)
    } else if opts.tainted {
        (t.warning_soft, t.warning)
    } else {
        (t.accent_soft, t.accent_text)
    };
    let head = div()
        .flex()
        .items_start()
        .gap(t.space_2_5)
        .child(div().flex_none().size(px(28.)).rounded(t.radius_md).bg(ico_bg).flex().items_center().justify_center().child(Icon::new(action_icon(plan.action)).size(t.icon_sm).color(ico_fg)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(div().font_weight(FontWeight::SEMIBOLD).text_size(t.text_md).text_color(t.text_strong).child(card_title(plan)))
                .child(div().text_size(t.text_xs).text_color(t.text_faint).child(tr!("quillset-perm-action-type", action = plan.action.label()))),
        );
    let mut card = div()
        .flex()
        .flex_col()
        .gap(t.space_2)
        .p(t.space_3)
        .rounded(t.radius_lg)
        .bg(t.surface_raised)
        .border_1()
        .border_color(if danger { t.danger_border } else { t.border_strong })
        .child(head);
    if opts.tainted {
        card = card.child(taint_note(opts, t));
    }
    card = card.child(div().flex().items_center().gap(t.space_1_5).text_size(t.text_xs).text_color(t.text_faint).min_w_0().child(tr!("quillset-perm-in")).child(
        div()
            .flex()
            .items_center()
            .gap(t.space_1)
            .h(px(22.))
            .px(t.space_1_5)
            .rounded(t.radius_sm)
            .bg(t.surface)
            .border_1()
            .border_color(t.border_subtle)
            .min_w_0()
            .child(Icon::new(action_icon(plan.action)).size(t.icon_xs).color(t.text_muted))
            .child(div().max_w(px(260.)).overflow_hidden().text_ellipsis().whitespace_nowrap().text_color(t.text_secondary).child(super::host::destination(&plan.preview))),
    ));
    card = card.child(preview(plan, t));
    if !plan.undoable {
        card = card.child(div().flex().items_center().gap(t.space_1_5).text_size(t.text_xs).text_color(t.danger_text).child(Icon::new(IconName::CircleAlert).size(t.icon_xs).color(t.danger)).child(tr!("quillset-perm-irreversible")));
    }
    let why = no_always_reason(plan, opts);
    card = card.child(answers(id, opts, danger, &tr!("quillset-perm-always-hint", action = plan.action.label()), why, t, on_answer));
    slide_in(card, SharedString::from(format!("{id}-in")), t, Edge::Bottom, px(6.), t.motion_slow).into_any_element()
}

/// The three answers, one per row (mockup .pb3).
fn answers(id: &str, opts: &CardOpts, danger: bool, always_hint: &str, why: Option<&'static str>, t: &Tokens, on_answer: OnAnswer) -> AnyElement {
    // the answers, one per row (mockup .pb3)
    let ans = |d: Decision| {
        let f = on_answer.clone();
        move |_: &gpui::ClickEvent, w: &mut Window, cx: &mut App| f(d, w, cx)
    };
    let row = |sid: &str, icon: IconName, label: &str, hint: String, primary: bool, enabled: bool| {
        let base = folio_ui::tap(SharedString::from(format!("{id}-{sid}")))
            .flex()
            .items_center()
            .gap(t.space_2)
            .w_full()
            .min_h(px(32.))
            .px(t.space_2_5)
            .py(t.space_1)
            .rounded(t.radius_md)
            .border_1()
            .text_size(t.text_sm)
            .font_weight(FontWeight::MEDIUM);
        let (bg, border, fg, sub) = if primary {
            let bg = if danger { t.danger } else { t.accent };
            (bg, bg, t.on_accent, t.on_accent.opacity(0.75))
        } else {
            (gpui::transparent_black(), if sid == "third" { gpui::transparent_black() } else { t.border_strong }, t.text, t.text_faint)
        };
        let el = base
            .bg(bg)
            .border_color(border)
            .text_color(fg)
            .child(Icon::new(icon).size(t.icon_sm).color(sub))
            .child(
                // side by side when both fit, the hint on its own line in the small chat
                div()
                    .flex()
                    .flex_1()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .min_w_0()
                    .gap_x(t.space_2)
                    .child(div().flex_none().child(label.to_string()))
                    .child(div().max_w_full().text_size(t.text_xs).font_weight(FontWeight::NORMAL).text_color(sub).child(hint)),
            );
        if enabled {
            let hover = if primary { bg.opacity(0.88) } else if sid == "third" { t.danger_soft } else { t.surface_hover };
            el.cursor_pointer().hover(move |s| s.bg(hover)).active(|s| s.opacity(0.85))
        } else {
            el.opacity(0.5).border_dashed()
        }
    };
    let mut acts = div().flex().flex_col().gap(px(5.)).pt(t.space_1);
    let always = row("always", if opts.can_always { IconName::Check } else { IconName::Lock }, &tr!("quillset-perm-always"), if opts.can_always { always_hint.to_string() } else { tr!("quillset-perm-unavailable") }, false, opts.can_always);
    acts = acts.child(if opts.can_always { always.on_click(ans(Decision::AllowAlways)).into_any_element() } else { always.into_any_element() });
    acts = acts.child(row("once", if danger { IconName::Trash2 } else { IconName::Check }, &tr!("quillset-perm-once"), tr!("quillset-perm-only-this"), true, true).on_click(ans(Decision::AllowOnce)));
    let (third_label, third_hint, third) = if opts.third_is_no {
        (tr!("common-no"), tr!("quillset-perm-no-hint"), Decision::No)
    } else {
        (tr!("quillset-perm-never"), if danger { tr!("quillset-perm-never-hint-delete") } else { tr!("quillset-perm-never-hint") }, Decision::Never)
    };
    acts = acts.child(row("third", IconName::X, &third_label, third_hint, false, true).on_click(ans(third)));
    if let Some(why) = why {
        acts = acts.child(div().flex().items_start().gap(t.space_1_5).pt(t.space_0_5).text_size(t.text_xs).text_color(t.text_faint).line_height(relative(t.line_normal)).child(div().pt(px(2.)).child(Icon::new(IconName::Info).size(t.icon_xs).color(t.text_faint))).child(div().flex_1().child(why)));
    }
    acts.into_any_element()
}

/// The card for a tool of another app's MCP server.
pub fn external_card(id: &str, ask: &super::host::ExtAsk, opts: &CardOpts, t: &Tokens, on_answer: OnAnswer) -> AnyElement {
    let danger = ask.destructive;
    let (ico_bg, ico_fg) = if danger {
        (t.danger_soft, t.danger)
    } else if opts.tainted {
        (t.warning_soft, t.warning)
    } else {
        (t.accent_soft, t.accent_text)
    };
    let who = match &ask.via {
        Some(agent) => tr!("quillset-perm-ext-title", agent = agent.as_str(), tool = ask.tool_label.as_str(), server = ask.server.as_str()),
        None => tr!("quillset-perm-ext-title", agent = "Quill", tool = ask.tool_label.as_str(), server = ask.server.as_str()),
    };
    let head = div()
        .flex()
        .items_start()
        .gap(t.space_2_5)
        .child(div().flex_none().size(px(28.)).rounded(t.radius_md).bg(ico_bg).flex().items_center().justify_center().child(Icon::new(IconName::Puzzle).size(t.icon_sm).color(ico_fg)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(div().font_weight(FontWeight::SEMIBOLD).text_size(t.text_md).text_color(t.text_strong).child(who))
                .child(div().text_size(t.text_xs).text_color(t.text_faint).child(tr!("quillset-perm-ext-kind"))),
        );
    let mut card = div()
        .flex()
        .flex_col()
        .gap(t.space_2)
        .p(t.space_3)
        .rounded(t.radius_lg)
        .bg(t.surface_raised)
        .border_1()
        .border_color(if danger { t.danger_border } else { t.border_strong })
        .child(head);
    if opts.tainted {
        card = card.child(taint_note(opts, t));
    }
    card = card.child(div().flex().items_center().gap(t.space_1_5).text_size(t.text_xs).text_color(t.text_faint).min_w_0().child(tr!("quillset-perm-in")).child(
        div()
            .flex()
            .items_center()
            .gap(t.space_1)
            .h(px(22.))
            .px(t.space_1_5)
            .rounded(t.radius_sm)
            .bg(t.surface)
            .border_1()
            .border_color(t.border_subtle)
            .min_w_0()
            .child(Icon::new(if super::ext_mcp::ExtServer::place_is_remote(&ask.place) { IconName::Cloud } else { IconName::Monitor }).size(t.icon_xs).color(t.text_muted))
            .child(div().max_w(px(300.)).overflow_hidden().text_ellipsis().whitespace_nowrap().text_color(t.text_secondary).child(ask.place.clone())),
    ));
    if !ask.description.trim().is_empty() {
        let d: String = ask.description.trim().chars().take(240).collect();
        card = card.child(div().text_size(t.text_sm).text_color(t.text_muted).line_height(relative(t.line_normal)).child(d));
    }
    // what Folio will send
    let mut body = div().flex().flex_col().py(t.space_1);
    if ask.args.is_empty() {
        body = body.child(div().px(t.space_2_5).py(t.space_1).text_color(t.text_faint).child(tr!("quillset-perm-no-data")));
    }
    for (k, v) in &ask.args {
        body = body.child(
            div()
                .flex()
                .items_start()
                .gap(t.space_2)
                .px(t.space_2_5)
                .py(px(3.))
                .child(div().flex_none().max_w(px(140.)).overflow_hidden().text_ellipsis().whitespace_nowrap().font_family(t.mono.clone()).text_size(t.text_xs).text_color(t.text_faint).child(k.clone()))
                .child(div().flex_1().min_w_0().text_color(t.text).line_height(relative(t.line_normal)).child(v.clone())),
        );
    }
    card = card.child(
        div()
            .flex()
            .flex_col()
            .rounded(t.radius_md)
            .border_1()
            .border_color(t.border)
            .bg(t.surface_sunken)
            .overflow_hidden()
            .text_size(t.text_sm)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_1_5)
                    .px(t.space_2)
                    .py(t.space_1)
                    .border_b_1()
                    .border_color(t.border_subtle)
                    .text_size(t.text_2xs)
                    .text_color(t.text_faint)
                    .child(Icon::new(IconName::Send).size(t.icon_xs).color(t.text_faint))
                    .child(tr!("quillset-perm-ext-sent", server = ask.server.as_str()).to_uppercase()),
            )
            .child(body),
    );
    let hint = if ask.destructive {
        Some((IconName::CircleAlert, t.danger_text, tr!("quillset-perm-ext-destructive")))
    } else if ask.read_only {
        Some((IconName::Info, t.text_faint, tr!("quillset-perm-ext-readonly")))
    } else {
        None
    };
    if let Some((icon, color, text)) = hint {
        card = card.child(div().flex().items_center().gap(t.space_1_5).text_size(t.text_xs).text_color(color).child(Icon::new(icon).size(t.icon_xs).color(color)).child(text));
    }
    let why = (!opts.can_always).then_some(taint_why(opts.from));
    // the warning above says what the app declares; the answers keep their usual look (no «borrar» wording: Folio
    // does not know what the tool does)
    card = card.child(answers(id, opts, false, &tr!("quillset-perm-ext-always-hint"), why, t, on_answer));
    slide_in(card, SharedString::from(format!("{id}-in")), t, Edge::Bottom, px(6.), t.motion_slow).into_any_element()
}

/// The one line a card collapses to.
pub fn resolved_line(id: &str, label: &str, place: &str, r: &Resolution, t: &Tokens, on_settings: Option<Rc<dyn Fn(&mut Window, &mut App)>>) -> AnyElement {
    let (ok, text, link) = match r {
        Resolution::Decided(Decision::AllowAlways) => (true, tr!("quillset-perm-res-always", label = label), true),
        Resolution::Decided(Decision::AllowOnce) => (true, tr!("quillset-perm-res-once", label = label), false),
        Resolution::Decided(Decision::Never) => (false, tr!("quillset-perm-res-never", label = label), true),
        Resolution::Decided(Decision::No) => (false, tr!("quillset-perm-res-no"), false),
        Resolution::Cancelled => (false, tr!("quillset-perm-res-cancelled"), false),
        Resolution::AutoAlways => (true, tr!("quillset-perm-res-always", label = label), true),
        Resolution::AutoNever => (false, tr!("quillset-perm-res-auto-never", label = label), true),
    };
    let mark = div()
        .flex_none()
        .size(px(20.))
        .rounded(t.radius_full)
        .flex()
        .items_center()
        .justify_center()
        .bg(if ok { t.accent } else { t.danger_soft })
        .child(Icon::new(if ok { IconName::Check } else { IconName::X }).size(t.icon_xs).color(if ok { t.on_accent } else { t.danger }));
    let mut line = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(t.space_2)
        .px(t.space_3)
        .py(t.space_2)
        .rounded(t.radius_lg)
        .bg(t.surface_sunken)
        .border_1()
        .border_color(t.border)
        .text_size(t.text_sm)
        .text_color(t.text_secondary)
        .child(pop_in(mark, SharedString::from(format!("{id}-mark")), t))
        .child(div().min_w_0().child(text));
    if link {
        if let Some(f) = on_settings {
            line = line.child(
                folio_ui::tap(SharedString::from(format!("{id}-settings")))
                    .px(t.space_1)
                    .rounded(t.radius_sm)
                    .cursor_pointer()
                    .text_size(t.text_xs)
                    .text_color(t.accent_text)
                    .hover(|s| s.bg(t.accent_soft))
                    .child(tr!("quillset-perm-change-in", place = place))
                    .on_click(move |_, w, cx| f(w, cx)),
            );
        }
    }
    fade_in(line, SharedString::from(format!("{id}-res")), t).into_any_element()
}

const MAX_LINES: usize = 14;

/// The preview box of a plan.
pub fn preview(plan: &Plan, t: &Tokens) -> AnyElement {
    let boxed = |head: Option<(IconName, String)>, body: AnyElement| {
        div()
            .flex()
            .flex_col()
            .rounded(t.radius_md)
            .border_1()
            .border_color(t.border)
            .bg(t.surface_sunken)
            .overflow_hidden()
            .text_size(t.text_sm)
            .children(head.map(|(i, h)| {
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_1_5)
                    .px(t.space_2)
                    .py(t.space_1)
                    .border_b_1()
                    .border_color(t.border_subtle)
                    .text_size(t.text_2xs)
                    .text_color(t.text_faint)
                    .child(Icon::new(i).size(t.icon_xs).color(t.text_faint))
                    .child(h.to_uppercase())
            }))
            .child(body)
            .into_any_element()
    };
    match &plan.preview {
        Preview::Blocks { changes, .. } => boxed(Some((IconName::FileText, tr!("quillset-perm-changes"))), diff(changes, t)),
        Preview::NewPage { title, icon, blocks, .. } => {
            let mut col = div().flex().flex_col().child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_1_5)
                    .px(t.space_2)
                    .py(t.space_1_5)
                    .font_family(t.title_family())
                    .text_size(t.text_lg)
                    .text_color(t.text_strong)
                    .children(icon.clone())
                    .child(super::host::title_or(title)),
            );
            if !blocks.is_empty() {
                col = col.child(diff(blocks, t));
            }
            boxed(Some((IconName::FileText, tr!("quillset-perm-new-page"))), col.into_any_element())
        }
        Preview::Rename { before, after, .. } => boxed(None, before_after(&super::host::title_or(before), &super::host::title_or(after), t)),
        Preview::Move { from, to, .. } => boxed(None, before_after(&path(from), &path(to), t)),
        Preview::Icon { before, after, .. } => {
            boxed(None, before_after(&before.clone().unwrap_or_else(|| tr!("quillset-perm-no-icon")), &after.clone().unwrap_or_else(|| tr!("quillset-perm-no-icon")), t))
        }
        Preview::Pages { pages, forever } => {
            let mut list = div().flex().flex_col().py(t.space_1);
            for p in pages.iter().take(MAX_LINES) {
                list = list.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.space_2)
                        .px(t.space_2_5)
                        .py(t.space_1)
                        .child(Icon::new(IconName::FileText).size(t.icon_xs).color(if *forever { t.danger } else { t.text_muted }))
                        .child(div().flex_1().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().text_color(t.text).child(super::host::title_or(&p.title)))
                        .when(!p.path.is_empty(), |d| d.child(div().flex_none().max_w(px(160.)).overflow_hidden().text_ellipsis().whitespace_nowrap().text_size(t.text_xs).text_color(t.text_faint).child(p.path.join(" › ")))),
                );
            }
            if pages.len() > MAX_LINES {
                list = list.child(div().px(t.space_2_5).py(t.space_1).text_size(t.text_xs).text_color(t.text_faint).child(tr!("quillset-perm-and-more", count = pages.len() - MAX_LINES)));
            }
            let head = if *forever { tr!("quillset-perm-head-forever") } else { tr!("quillset-perm-head-trash") };
            boxed(Some((IconName::Trash2, head)), list.into_any_element())
        }
        Preview::Settings(list) => {
            let mut col = div().flex().flex_col();
            for s in list {
                col = col.child(div().px(t.space_2).pt(t.space_1).text_size(t.text_xs).text_color(t.text_faint).child(s.label)).child(before_after(&s.before, &s.after, t));
            }
            boxed(None, col.into_any_element())
        }
    }
}

fn path(v: &[String]) -> String {
    if v.is_empty() { tr!("quillset-perm-root") } else { v.join(" › ") }
}

fn before_after(before: &str, after: &str, t: &Tokens) -> AnyElement {
    let bx = |label: &str, value: &str, to: bool| {
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .px(t.space_2)
            .py(t.space_1_5)
            .rounded(t.radius_md)
            .border_1()
            .border_color(if to { t.accent_border } else { t.border })
            .bg(if to { t.accent_faint } else { t.surface })
            .child(div().text_size(t.text_2xs).text_color(t.text_faint).child(label.to_string()))
            .child(div().text_color(t.text_strong).font_weight(FontWeight::MEDIUM).overflow_hidden().text_ellipsis().child(value.to_string()))
    };
    div()
        .flex()
        .items_center()
        .gap(t.space_2)
        .p(t.space_2)
        .child(bx(&tr!("quillset-perm-now"), before, false))
        .child(Icon::new(IconName::ArrowRight).size(t.icon_sm).color(t.text_faint))
        .child(bx(&tr!("quillset-perm-after"), after, true))
        .into_any_element()
}

/// Block differences: removed lines struck through on red, added ones on green, changed = both.
fn diff(changes: &[BlockPreview], t: &Tokens) -> AnyElement {
    let line = |sign: &'static str, text: &str, added: bool| {
        let (bg, sign_c) = if added { (t.success.opacity(0.14), t.success) } else { (t.danger.opacity(0.12), t.danger) };
        div()
            .flex()
            .items_start()
            .py(px(3.))
            .pr(t.space_2)
            .bg(bg)
            .line_height(relative(t.line_normal))
            .child(div().flex_none().w(px(18.)).text_center().font_family(t.mono.clone()).text_size(t.text_xs).text_color(sign_c).child(sign))
            .child({
                let d = div().flex_1().min_w_0().child(if text.trim().is_empty() { tr!("quillset-perm-empty") } else { text.to_string() });
                if added { d.text_color(t.text) } else { d.text_color(t.text_muted).line_through() }
            })
    };
    let mut col = div().flex().flex_col();
    let mut shown = 0;
    for c in changes {
        if shown >= MAX_LINES {
            break;
        }
        match c.change {
            BlockChangeKind::Added => col = col.child(line("+", c.after.as_deref().unwrap_or(""), true)),
            BlockChangeKind::Removed => col = col.child(line("−", c.before.as_deref().unwrap_or(""), false)),
            BlockChangeKind::Changed => {
                col = col.child(line("−", c.before.as_deref().unwrap_or(""), false)).child(line("+", c.after.as_deref().unwrap_or(""), true));
            }
        }
        shown += 1;
    }
    if changes.len() > shown {
        col = col.child(div().px(t.space_2).py(t.space_1).text_size(t.text_xs).text_color(t.text_faint).child(tr!("quillset-perm-and-more-changes", count = changes.len() - shown)));
    }
    col.into_any_element()
}
