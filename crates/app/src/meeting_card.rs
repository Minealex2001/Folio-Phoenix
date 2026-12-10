//! The `meeting_note` block as a card inside any page: the embed of a meeting. It shows the title, the
//! length, who spoke and the open actions, and opens the meeting's own page (`meeting_page.rs`).

use folio_core::Block;
use folio_ui::{Icon, IconName};
use gpui::prelude::*;
use gpui::{Action, AnyElement, SharedString, div, px};

use crate::blocks::RowCtx;
use crate::meeting::{Meeting, length_label};
use crate::meetings_ui::open_actions_label;
use crate::model::DocBlock;
use crate::theme::Theme;

gpui::actions!(folio_meeting, [OpenMeeting]);

/// Fixed height of the card (without the block gap).
pub const CARD_H: f32 = 64.;

/// The block read as a model: the block's stored fields are in `source` (text) and `extra`.
fn read(b: &DocBlock) -> Option<Meeting> {
    let block = Block { id: b.id.clone(), kind: "meeting_note".into(), text: b.source.clone(), depth: 0, checked: None, extra: b.extra.clone() };
    Meeting::from_block(&block)
}

pub fn render(block: &DocBlock, rc: &RowCtx<'_>, theme: &Theme) -> AnyElement {
    let _ = rc;
    let m = read(block);
    let title = m.as_ref().and_then(|m| m.title.clone()).unwrap_or_else(|| "Nota de reunión".into());
    let mut facts: Vec<String> = Vec::new();
    if let Some(m) = &m {
        if let Some(d) = m.duration_ms {
            facts.push(length_label(d));
        }
        let n = m.speakers().len();
        if n > 0 {
            facts.push(format!("{n} {}", if n == 1 { "hablante" } else { "hablantes" }));
        }
        if m.open_actions() > 0 {
            facts.push(open_actions_label(m.open_actions()));
        }
        if m.external.is_some() {
            facts.push("de un evento externo".into());
        }
    }
    let line = m.as_ref().map(|m| m.summary_line()).filter(|l| !l.is_empty()).unwrap_or_else(|| {
        if facts.is_empty() { "Todavía no hay transcripción.".into() } else { facts.join(" · ") }
    });
    let sub = if facts.is_empty() { String::new() } else { facts.join(" · ") };
    div()
        .id(SharedString::from(format!("meeting-card-{}", block.uid)))
        .w_full()
        .h(px(CARD_H))
        .my(px(4.))
        .px(px(14.))
        .flex()
        .items_center()
        .gap(px(12.))
        .rounded(theme.radius)
        .bg(theme.surface)
        .border_1()
        .border_color(theme.border)
        .cursor_pointer()
        .hover(|s| s.bg(theme.chip))
        .on_click(|_, window, cx| window.dispatch_action(OpenMeeting.boxed_clone(), cx))
        .child(Icon::new(IconName::Video).size(theme.icon_size).color(theme.accent))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(div().truncate().text_size(theme.body_size).text_color(theme.text_strong).child(SharedString::from(title)))
                .child(div().truncate().text_size(theme.small_size).text_color(theme.text_muted).child(SharedString::from(if sub.is_empty() { line } else { format!("{sub} — {line}") }))),
        )
        .child(div().flex_none().text_size(theme.small_size).text_color(theme.accent).child("Abrir reunión"))
        .into_any_element()
}
