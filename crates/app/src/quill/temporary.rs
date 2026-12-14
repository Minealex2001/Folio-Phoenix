//! The temporary-chat switch: an option of a new conversation (as in other assistants), not a place of
//! its own. It shows only while the chat is still empty; once the first question is sent the
//! conversation stays temporary (a quiet «Temporal» mark) until a new one is started.

use std::time::Duration;

use folio_ui::motion::tween_bool;
use folio_ui::prelude::*;
use gpui::prelude::*;
use gpui::{AnyElement, Context, div, px};

use super::service::QuillHub;

impl QuillHub {
    /// The «Temporal» switch for the header of an empty chat, or the mark of a temporary one in
    /// progress. `None` when there is nothing to show (a stored conversation).
    pub(super) fn render_temp_toggle(&self, id: &'static str, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        let empty = self.chat.turns.is_empty() && self.chat.conv_id.is_none();
        let on = self.chat.temporary;
        if !empty && !on {
            return None;
        }
        if !empty {
            // Started: it stays temporary; «Conversación nueva» leaves it.
            let mark = div()
                .flex()
                .items_center()
                .gap(t.space_1)
                .px(t.space_2)
                .h(px(24.))
                .rounded(t.radius_full)
                .bg(t.accent_soft)
                .text_size(t.text_xs)
                .text_color(t.accent_text)
                .child(Icon::new(IconName::Clock).size(t.icon_sm).color(t.accent_text))
                .child("Temporal");
            return Some(div().id(id).child(mark).tooltip(Tooltip::text("Chat temporal: no se guarda ni usa la memoria. «Conversación nueva» lo deja.")).into_any_element());
        }
        let label_color = if on { t.accent_text } else { t.text_muted };
        // The accent fill fades in under the label when switched on.
        let fill = div().absolute().inset_0().rounded(t.radius_full).bg(t.accent_soft).border_1().border_color(t.accent_border);
        let fill = tween_bool(fill, (id, 1usize), t, on, Duration::from_millis(160), 0., |e, v| e.opacity(v.clamp(0., 1.)));
        let pill = div()
            .id(id)
            .relative()
            .flex()
            .items_center()
            .gap(t.space_1)
            .px(t.space_2_5)
            .h(px(26.))
            .rounded(t.radius_full)
            .border_1()
            .border_color(if on { gpui::transparent_black() } else { t.border })
            .cursor_pointer()
            .hover(|s| s.bg(t.surface_hover))
            .child(fill)
            .child(div().relative().flex().items_center().gap(t.space_1).text_size(t.text_xs).text_color(label_color).child(Icon::new(IconName::Clock).size(t.icon_sm).color(label_color)).child("Temporal"))
            .tooltip(Tooltip::text(if on {
                "Chat temporal activado: no se guarda en la libreta, no usa ni amplía la memoria y se borra al cerrarlo"
            } else {
                "Activar chat temporal: no se guarda en la libreta ni usa la memoria"
            }))
            .on_click(cx.listener(|this, _, _, cx| {
                this.panel_history = false;
                this.toggle_temporary(cx)
            }));
        Some(pill.into_any_element())
    }
}
