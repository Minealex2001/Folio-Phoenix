//! The emoji picker popover, as a view of its own so it can be hosted anywhere: the page header
//! (page icon) and the page tree (a folder's icon, which has no header). It owns the search field,
//! the tab, the highlighted cell and the grid's scroll; the host puts it in a floating layer, keeps
//! its own `Presence` for the pop-in / leave animation and reacts to [`EmojiPopEvent`].
//!
//! The recent emojis are shared by every host (kept in the app's data folder).

use folio_i18n::tr;
use folio_ui::emoji::{CATEGORIES, EmojiPicker, cells};
use folio_ui::overlays::Popover;
use gpui::prelude::*;
use gpui::{App, Context, Entity, EventEmitter, KeyDownEvent, ScrollHandle, SharedString, Subscription, Window, div, px};

use crate::field::{FieldEvent, TextField};

/// What the picker asks of its host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum EmojiPopEvent {
    /// This emoji was chosen (already added to the recent ones).
    Pick(String),
    /// «Quitar»: the icon goes.
    Remove,
    /// Escape in the search field.
    Close,
}

pub(crate) struct EmojiPop {
    query: String,
    tab: usize,
    sel: Option<usize>,
    scroll: ScrollHandle,
    field: Entity<TextField>,
    /// The thing has an icon now: «Quitar» is offered.
    has_icon: bool,
    id: &'static str,
    _sub: Subscription,
}

impl EventEmitter<EmojiPopEvent> for EmojiPop {}

impl EmojiPop {
    /// A picker that starts on «Recientes» (or the first group when nothing was picked yet), with its
    /// search field focused once the floating layer has taken the focus. `id`: element id (one per host).
    pub(crate) fn new(id: &'static str, has_icon: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let field = cx.new(|cx| TextField::plain("emoji-search", &tr!("editor-blocks-search-emoji"), cx).max_chars(200));
        let sub = cx.subscribe_in(&field, window, |this, f, ev: &FieldEvent, _, cx| {
            let text = f.read(cx).value().to_string();
            this.on_field(ev, text, cx);
        });
        // The popover layer takes the focus when it first renders; the field takes it after that.
        let f = field.clone();
        cx.spawn_in(window, async move |_, cx| {
            cx.background_executor().timer(web_time::Duration::from_millis(60)).await;
            cx.update(|window, cx| {
                let handle = gpui::Focusable::focus_handle(f.read(cx), cx);
                window.focus(&handle, cx);
            })
            .ok();
        })
        .detach();
        Self {
            query: String::new(),
            tab: first_tab(&recent_emojis(cx)),
            sel: Some(0),
            scroll: ScrollHandle::new(),
            field,
            has_icon,
            id,
            _sub: sub,
        }
    }

    fn on_field(&mut self, ev: &FieldEvent, text: String, cx: &mut Context<Self>) {
        match ev {
            FieldEvent::Escape => cx.emit(EmojiPopEvent::Close),
            FieldEvent::Changed => {
                self.query = text;
                self.sel = Some(0);
                self.scroll.set_offset(gpui::point(px(0.), px(0.)));
                cx.notify();
            }
            FieldEvent::Submit => {
                let c = cells(&self.query, self.tab, &recent_emojis(cx));
                if let Some(g) = self.sel.and_then(|i| c.get(i)).cloned() {
                    self.pick(g.to_string(), cx);
                } else if let Some(text) = as_icon(&self.query) {
                    cx.emit(EmojiPopEvent::Pick(text));
                }
            }
        }
    }

    fn pick(&mut self, glyph: String, cx: &mut Context<Self>) {
        remember_emoji(&glyph, cx);
        cx.emit(EmojiPopEvent::Pick(glyph));
    }

    fn set_tab(&mut self, tab: usize, cx: &mut Context<Self>) {
        self.tab = tab.min(CATEGORIES.len() - 1);
        self.sel = Some(0);
        self.scroll.set_offset(gpui::point(px(0.), px(0.)));
        if !self.query.is_empty() {
            self.query.clear();
            self.field.update(cx, |f, cx| f.clear(cx));
        }
        cx.notify();
    }

    /// Arrow keys move the highlighted cell (left and right stay in the field while a query is typed).
    fn key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        let m = &ev.keystroke.modifiers;
        if m.control || m.alt || m.platform || m.shift {
            return;
        }
        let Some((dx, dy)) = arrow(ev.keystroke.key.as_str(), !self.query.is_empty()) else { return };
        let c = cells(&self.query, self.tab, &recent_emojis(cx));
        let next = c.step(self.sel.unwrap_or(0), dx, dy);
        self.sel = Some(next);
        self.scroll.scroll_to_item(c.child_of(next));
        cx.stop_propagation();
        cx.notify();
    }
}

/// What is typed, when it is short enough to be the icon itself: a letter or two, a number, a symbol.
pub(crate) fn as_icon(query: &str) -> Option<String> {
    use unicode_segmentation::UnicodeSegmentation;
    let q = query.trim();
    (!q.is_empty() && q.graphemes(true).count() <= 2).then(|| q.to_string())
}

/// The tab a picker opens on: «Recientes» once something was picked, otherwise the first group.
pub(crate) fn first_tab(recent: &[String]) -> usize {
    if recent.is_empty() { 1 } else { 0 }
}

/// The move of an arrow key in the grid (`typed`: a query is in the field, which keeps left and right).
pub(crate) fn arrow(key: &str, typed: bool) -> Option<(i32, i32)> {
    match key {
        "up" => Some((0, -1)),
        "down" => Some((0, 1)),
        "left" if !typed => Some((-1, 0)),
        "right" if !typed => Some((1, 0)),
        _ => None,
    }
}

impl Render for EmojiPop {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let recent = recent_emojis(cx);
        let c = cells(&self.query, self.tab, &recent);
        let mut picker = EmojiPicker::new(self.id, c, self.tab, self.scroll.clone())
            .search(self.field.clone())
            .searching(!self.query.trim().is_empty())
            .selected(self.sel)
            .on_pick(cx.listener(|this, g: &SharedString, _, cx| this.pick(g.to_string(), cx)))
            .on_tab(cx.listener(|this, tab: &usize, _, cx| this.set_tab(*tab, cx)))
            .on_hover(cx.listener(|this, ix: &usize, _, cx| {
                if this.sel != Some(*ix) {
                    this.sel = Some(*ix);
                    cx.notify();
                }
            }));
        if let Some(text) = as_icon(&self.query) {
            picker = picker.as_text(text.clone(), cx.listener(move |_, _, _, cx| cx.emit(EmojiPopEvent::Pick(text.clone()))));
        }
        if self.has_icon {
            picker = picker.on_remove(cx.listener(|_, _, _, cx| cx.emit(EmojiPopEvent::Remove)));
        }
        div()
            .capture_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| this.key(ev, cx)))
            .child(Popover::new().child(picker))
    }
}

// ------------------------------------------------------------------ recent emojis

const RECENT_MAX: usize = 18;
const RECENT_FILE: &str = "emoji_recents.json";

struct RecentEmojis(Vec<String>);
impl gpui::Global for RecentEmojis {}

/// The emojis picked last (newest first), kept in the app's data folder.
pub(crate) fn recent_emojis(cx: &mut App) -> Vec<String> {
    if cx.try_global::<RecentEmojis>().is_none() {
        let list = crate::meeting_prefs::dir(cx)
            .and_then(|d| folio_store::fs::read(d.join(RECENT_FILE)).ok())
            .and_then(|b| serde_json::from_slice::<Vec<String>>(&b).ok())
            .unwrap_or_default()
            .into_iter()
            .filter(|s| !s.trim().is_empty())
            .take(RECENT_MAX)
            .collect();
        cx.set_global(RecentEmojis(list));
    }
    cx.global::<RecentEmojis>().0.clone()
}

fn remember_emoji(glyph: &str, cx: &mut App) {
    let mut list = recent_emojis(cx);
    folio_ui::emoji::push_recent(&mut list, glyph, RECENT_MAX);
    if let Some(dir) = crate::meeting_prefs::dir(cx)
        && let Ok(bytes) = serde_json::to_vec(&list)
    {
        let tmp = dir.join(format!("{RECENT_FILE}.tmp"));
        if folio_store::fs::write(&tmp, bytes).is_ok() {
            let _ = folio_store::fs::rename(&tmp, dir.join(RECENT_FILE));
        }
    }
    cx.set_global(RecentEmojis(list));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_on_recents_only_when_there_are_some() {
        assert_eq!(first_tab(&[]), 1);
        assert_eq!(first_tab(&["🚀".to_string()]), 0);
    }

    #[test]
    fn a_short_text_is_an_icon() {
        assert_eq!(as_icon(" AB ").as_deref(), Some("AB"));
        assert_eq!(as_icon("👩‍💻").as_deref(), Some("👩‍💻"));
        assert_eq!((as_icon(""), as_icon("abc")), (None, None));
    }

    #[test]
    fn arrows_leave_left_and_right_to_the_field_while_typing() {
        assert_eq!(arrow("up", false), Some((0, -1)));
        assert_eq!(arrow("down", true), Some((0, 1)));
        assert_eq!(arrow("left", false), Some((-1, 0)));
        assert_eq!(arrow("left", true), None);
        assert_eq!(arrow("right", true), None);
        assert_eq!(arrow("enter", false), None);
    }
}
