//! The page header's popovers: emoji picker, cover gallery, a property's value editor (field,
//! calendar, options, several options for a multi-select), a property's name menu (with Notion's
//! «Visibilidad»), «Añadir propiedad» and the page's «…» menu. One open at a time,
//! kept in `HeaderUi::pop` with a `Presence` for the pop-in / leave animation.

use folio_i18n::tr;
use folio_ui::overlays::{Menu, MenuItem, MenuLabel, MenuSeparator, Popover, floating_presence};
use folio_ui::prelude::{Button, StatusChip};
use folio_ui::primitives::SectionLabel;
use folio_ui::{Icon, IconName, tokens};
use gpui::prelude::*;
use gpui::{AnyElement, App, Context, KeyDownEvent, Pixels, Point, SharedString, Window, div, px};
use serde_json::Value;

use crate::emoji_pop::EmojiPopEvent;
use crate::field::{FieldEvent, TextField};
use crate::page::PageView;
use crate::page_header::{cover_presets, HeaderPop, cover_fill, option_color, status_tone};
use crate::page_props::{Cover, Drawn as _, PropType, Visibility, edited_label, new_prop, parse_input};

impl PageView {
    /// Open a header popover at `at` (window coordinates).
    pub(crate) fn open_header_pop(
        &mut self,
        pop: HeaderPop,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(self.state, crate::page::PageState::Ready) {
            return;
        }
        // On a locked page only the page's own menu opens (every other popover edits something).
        if self.hdr.locked && !matches!(pop, HeaderPop::Options) {
            self.locked_notice(cx);
            return;
        }
        // A description being typed is kept; the popover takes the focus from the editor.
        if self.editing_title && self.hdr.target == crate::page_header::HeaderText::Description {
            self.commit_description(cx);
        }
        self.hdr.list_sel = 0;
        self.hdr.field = None;
        self.hdr.emoji_pop = None;
        let field = match &pop {
            HeaderPop::Callout(uid) => {
                let uid = *uid;
                let icon = |p: &PageView| p.doc.index_of(uid).and_then(|ix| p.doc.blocks[ix].extra.get("icon")).is_some_and(|v| v.as_str().is_some_and(|s| !s.is_empty()));
                let has_icon = icon(self);
                let view = cx.new(|cx| crate::emoji_pop::EmojiPop::new("callout-emoji", has_icon, window, cx));
                let sub = cx.subscribe(&view, move |this, _, ev: &EmojiPopEvent, cx| {
                    match ev {
                        EmojiPopEvent::Pick(g) => this.set_callout_icon(uid, Some(g.as_str()), cx),
                        EmojiPopEvent::Remove => this.set_callout_icon(uid, None, cx),
                        EmojiPopEvent::Close => {}
                    }
                    this.close_header_pop(false, cx);
                });
                self.hdr.emoji_pop = Some((view, sub));
                None
            }
            HeaderPop::Icon => {
                // The picker is a view of its own (it also serves the page tree) and focuses its field.
                let has_icon = self.emoji.is_some();
                let view =
                    cx.new(|cx| crate::emoji_pop::EmojiPop::new("page-emoji", has_icon, window, cx));
                let sub = cx.subscribe(&view, |this, _, ev: &EmojiPopEvent, cx| match ev {
                    EmojiPopEvent::Pick(g) => {
                        this.set_page_emoji(Some(g.clone()), cx);
                        this.close_header_pop(false, cx);
                    }
                    EmojiPopEvent::Remove => {
                        this.set_page_emoji(None, cx);
                        this.close_header_pop(false, cx);
                    }
                    EmojiPopEvent::Close => this.close_header_pop(false, cx),
                });
                self.hdr.emoji_pop = Some((view, sub));
                None
            }
            HeaderPop::Value(id) => {
                let Some(p) = self.hdr.meta.props.iter().find(|p| &p.id == id) else {
                    return;
                };
                match p.ty {
                    PropType::Text | PropType::Number | PropType::Url => {
                        let ph = match p.ty {
                            PropType::Number => tr!("editor-header-type-number-ph"),
                            PropType::Url => "https://…".to_string(),
                            _ => tr!("editor-header-type-text-ph"),
                        };
                        Some(("prop-field", ph.to_string(), p.edit_text()))
                    }
                    PropType::Select | PropType::Status | PropType::MultiSelect => {
                        let cur = p
                            .value
                            .as_str()
                            .and_then(|v| p.options.iter().position(|o| o == v));
                        // a multi-select starts on its first option (row 0 clears them all)
                        let first = usize::from(p.ty == PropType::MultiSelect && !p.options.is_empty());
                        self.hdr.list_sel = cur.map(|c| c + 1).unwrap_or(first);
                        Some((
                            "prop-option",
                            tr!("editor-header-option-ph"),
                            String::new(),
                        ))
                    }
                    PropType::Date => {
                        let clock = crate::clock::Clock::now();
                        let day = p.day(clock.offset_ms).unwrap_or_else(|| clock.today());
                        let (y, m, _) = folio_store::queries::civil_from_days(day);
                        self.hdr.date_view = (y, m);
                        None
                    }
                    PropType::Checkbox => return,
                }
            }
            HeaderPop::Rename(id) => {
                let Some(p) = self.hdr.meta.props.iter().find(|p| &p.id == id) else {
                    return;
                };
                Some((
                    "prop-rename",
                    tr!("editor-header-prop-name-ph"),
                    p.name.clone(),
                ))
            }
            HeaderPop::Name(_) | HeaderPop::AddProp | HeaderPop::Cover | HeaderPop::Options => None,
        };
        if let Some((id, placeholder, text)) = field {
            let f = cx.new(|cx| {
                let mut f = TextField::plain(id, &placeholder, cx).max_chars(2000);
                if !text.is_empty() {
                    f.set_value(&text, cx);
                    f.select_all(cx);
                }
                f
            });
            let sub = cx.subscribe_in(&f, window, |this, f, ev: &FieldEvent, window, cx| {
                let text = f.read(cx).value().to_string();
                this.on_header_field(ev, text, window, cx);
            });
            self.hdr.field = Some((f.clone(), sub));
            // The popover layer takes the focus when it first renders; the field takes it after that.
            cx.spawn_in(window, async move |_, cx| {
                cx.background_executor()
                    .timer(web_time::Duration::from_millis(60))
                    .await;
                cx.update(|window, cx| {
                    let handle = gpui::Focusable::focus_handle(f.read(cx), cx);
                    window.focus(&handle, cx);
                })
                .ok();
            })
            .detach();
        } else if !matches!(pop, HeaderPop::Icon | HeaderPop::Callout(_)) {
            // No field: the popover itself holds the focus (the layer's own focus is keyed by position
            // and is not taken again when a popover reopens at the same place).
            let handle = self
                .hdr
                .pop_focus
                .get_or_insert_with(|| cx.focus_handle())
                .clone();
            cx.spawn_in(window, async move |_, cx| {
                cx.background_executor()
                    .timer(web_time::Duration::from_millis(60))
                    .await;
                cx.update(|window, cx| window.focus(&handle, cx)).ok();
            })
            .detach();
        }
        let hold = tokens(cx).motion_base;
        if self.hdr.presence.is_open() {
            self.hdr.presence.set(false, web_time::Duration::ZERO, cx);
        }
        self.hdr.pop = Some((pop, at));
        self.hdr.presence.set(true, hold, cx);
        cx.notify();
    }

    fn set_callout_icon(&mut self, uid: u64, icon: Option<&str>, cx: &mut Context<Self>) {
        let now = self.now_ms();
        if let Some(ix) = self.doc.index_of(uid)
            && self.doc.set_callout_icon(ix, icon, now)
        {
            self.remeasure_uid(uid);
            self.content_changed(cx);
        }
    }

    /// Close the open popover; `commit` keeps what was typed in a value field (a click outside).
    pub(crate) fn close_header_pop(&mut self, commit: bool, cx: &mut Context<Self>) {
        if !self.hdr.presence.is_open() {
            return;
        }
        if commit
            && let Some((HeaderPop::Value(id), _)) = self.hdr.pop.clone()
            && let Some((f, _)) = &self.hdr.field
        {
            let text = f.read(cx).value().to_string();
            if let Some(p) = self.hdr.meta.props.iter().find(|p| p.id == id)
                && p.ty.typed()
                && let Ok(v) = parse_input(p.ty, &text)
            {
                self.update_prop(&id, |p| p.value = v, cx);
            }
        }
        let hold = tokens(cx).motion_base;
        self.hdr.presence.set(false, hold, cx);
        cx.notify();
    }

    fn pop_prop_id(&self) -> Option<String> {
        match &self.hdr.pop {
            Some((HeaderPop::Value(id) | HeaderPop::Name(id) | HeaderPop::Rename(id), _)) => {
                Some(id.clone())
            }
            _ => None,
        }
    }

    /// The options of the select/status popover after filtering by what is typed.
    fn option_rows(&self, cx: &App) -> (Vec<String>, Option<String>) {
        let Some(id) = self.pop_prop_id() else {
            return (Vec::new(), None);
        };
        let Some(p) = self.hdr.meta.props.iter().find(|p| p.id == id) else {
            return (Vec::new(), None);
        };
        let typed = self
            .hdr
            .field
            .as_ref()
            .map(|(f, _)| f.read(cx).value().trim().to_string())
            .unwrap_or_default();
        let q = folio_ui::emoji::fold(&typed);
        let shown: Vec<String> = p
            .options
            .iter()
            .filter(|o| q.is_empty() || folio_ui::emoji::fold(o).contains(&q))
            .cloned()
            .collect();
        let create = (!typed.is_empty() && !p.options.iter().any(|o| o == &typed)).then_some(typed);
        (shown, create)
    }

    fn on_header_field(
        &mut self,
        ev: &FieldEvent,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((pop, _)) = self.hdr.pop.clone() else {
            return;
        };
        match ev {
            FieldEvent::Escape => self.close_header_pop(false, cx),
            FieldEvent::Changed => match pop {
                HeaderPop::Value(id) => {
                    // Typing highlights the first match, or «Añadir opción» when nothing matches
                    // (row 0 is «Sin valor»): Enter must never clear the value by surprise. A
                    // multi-select clears its search after each pick and keeps the row it picked
                    // (never «Quitar todas», which Enter would run).
                    let multi = self.hdr.meta.props.iter().any(|p| p.id == id && p.ty == PropType::MultiSelect);
                    self.hdr.list_sel = if multi && text.trim().is_empty() {
                        self.hdr.list_sel.max(1)
                    } else {
                        usize::from(!text.trim().is_empty())
                    };
                    cx.notify();
                }
                _ => {}
            },
            FieldEvent::Submit => match pop {
                HeaderPop::Value(id) => {
                    let Some(p) = self.hdr.meta.props.iter().find(|p| p.id == id).cloned() else {
                        return;
                    };
                    if p.ty.has_options() {
                        self.choose_option_row(&id, self.hdr.list_sel, window, cx);
                        return;
                    }
                    match parse_input(p.ty, &text) {
                        Ok(v) => {
                            self.update_prop(&id, |p| p.value = v, cx);
                            self.close_header_pop(false, cx);
                        }
                        Err(_) => {
                            if let Some((f, _)) = &self.hdr.field {
                                f.update(cx, |f, cx| f.fail(cx));
                            }
                        }
                    }
                }
                HeaderPop::Rename(id) => {
                    let name = text.trim().to_string();
                    if name.is_empty() {
                        if let Some((f, _)) = &self.hdr.field {
                            f.update(cx, |f, cx| f.fail(cx));
                        }
                        return;
                    }
                    self.update_prop(&id, |p| p.name = name, cx);
                    self.close_header_pop(false, cx);
                }
                _ => {}
            },
        }
    }

    /// Row `row` of the options list: 0 is «Sin valor» («Quitar todas» in a multi-select), then the
    /// shown options, then «Crear …». A multi-select toggles the option and stays open (the search is
    /// cleared), like Notion's.
    fn choose_option_row(
        &mut self,
        id: &str,
        row: usize,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (shown, create) = self.option_rows(cx);
        let multi = self.hdr.meta.props.iter().any(|p| p.id == id && p.ty == PropType::MultiSelect);
        if multi {
            let picked = if row == 0 { None } else { shown.get(row - 1).cloned().or(create) };
            match &picked {
                None => self.update_prop(id, |p| p.value = Value::Null, cx),
                Some(o) => self.update_prop(id, |p| p.toggle_value(o), cx),
            }
            if let Some((f, _)) = &self.hdr.field
                && !f.read(cx).value().is_empty()
            {
                f.update(cx, |f, cx| f.set_value("", cx));
                // the row toggled stays highlighted in the full list
                let (all, _) = self.option_rows(cx);
                self.hdr.list_sel = picked.and_then(|o| all.iter().position(|a| *a == o)).map(|i| i + 1).unwrap_or(row.min(all.len()));
            }
            cx.notify();
            return;
        }
        if row == 0 {
            self.update_prop(id, |p| p.value = Value::Null, cx);
        } else if let Some(o) = shown.get(row - 1) {
            let o = o.clone();
            self.update_prop(id, |p| p.value = Value::String(o), cx);
        } else if let Some(new) = create {
            self.update_prop(
                id,
                |p| {
                    p.options.push(new.clone());
                    p.value = Value::String(new);
                },
                cx,
            );
        }
        self.close_header_pop(false, cx);
    }

    /// Arrow keys in the popovers with a grid or a list (the field keeps the other keys).
    fn header_pop_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some((pop, _)) = self.hdr.pop.clone() else {
            return;
        };
        let key = ev.keystroke.key.as_str();
        let m = &ev.keystroke.modifiers;
        if m.control || m.alt || m.platform || m.shift {
            return;
        }
        match pop {
            HeaderPop::Value(id)
                if self
                    .hdr
                    .meta
                    .props
                    .iter()
                    .any(|p| p.id == id && p.ty.has_options()) =>
            {
                let (shown, create) = self.option_rows(cx);
                let n = 1 + shown.len() + usize::from(create.is_some());
                match key {
                    "up" => self.hdr.list_sel = self.hdr.list_sel.saturating_sub(1),
                    "down" => self.hdr.list_sel = (self.hdr.list_sel + 1).min(n - 1),
                    _ => return,
                }
                cx.stop_propagation();
                cx.notify();
            }
            HeaderPop::Options => {
                let has_props = !self.hdr.meta.props.is_empty();
                let n = 2 + usize::from(has_props);
                match key {
                    "up" => self.hdr.list_sel = self.hdr.list_sel.saturating_sub(1),
                    "down" => self.hdr.list_sel = (self.hdr.list_sel + 1).min(n - 1),
                    "enter" => {
                        if self.hdr.list_sel == n - 1 {
                            let on = !self.hdr.locked;
                            self.set_locked(on, cx);
                        } else if self.hdr.list_sel == 0 {
                            self.toggle_full_width(cx);
                        } else {
                            let on = !self.hdr.meta.props_collapsed;
                            self.set_props_collapsed(on, cx);
                        }
                        self.close_header_pop(false, cx);
                    }
                    _ => return,
                }
                cx.stop_propagation();
                cx.notify();
            }
            HeaderPop::AddProp => {
                let n = PropType::ALL.len();
                match key {
                    "up" => self.hdr.list_sel = self.hdr.list_sel.saturating_sub(1),
                    "down" => self.hdr.list_sel = (self.hdr.list_sel + 1).min(n - 1),
                    "enter" => {
                        let ty = PropType::ALL[self.hdr.list_sel.min(n - 1)];
                        self.add_property(ty, window, cx);
                    }
                    _ => return,
                }
                cx.stop_propagation();
                cx.notify();
            }
            _ => {}
        }
    }

    /// A new property of type `ty` at the end, then its name is offered for renaming.
    pub(crate) fn add_property(
        &mut self,
        ty: PropType,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let at = self.hdr.pop.as_ref().map(|(_, at)| *at).unwrap_or_default();
        let id = self.new_prop_id();
        let p = new_prop(ty, &self.hdr.meta.props, id.clone());
        self.hdr.meta.props.push(p);
        self.save_props(cx);
        // the new property must be seen: a folded section opens
        self.set_props_collapsed(false, cx);
        self.close_header_pop(false, cx);
        let pop = if ty == PropType::Checkbox {
            HeaderPop::Rename(id)
        } else {
            HeaderPop::Value(id)
        };
        cx.defer_in(window, move |this, window, cx| {
            this.open_header_pop(pop, at, window, cx)
        });
    }

    fn move_prop(&mut self, id: &str, delta: i32, cx: &mut Context<Self>) {
        let props = &mut self.hdr.meta.props;
        let Some(i) = props.iter().position(|p| p.id == id) else {
            return;
        };
        let j = i as i32 + delta;
        if j < 0 || j as usize >= props.len() {
            return;
        }
        props.swap(i, j as usize);
        self.save_props(cx);
    }

    fn delete_prop(&mut self, id: &str, cx: &mut Context<Self>) {
        self.hdr.meta.props.retain(|p| p.id != id);
        self.save_props(cx);
    }

    // -- rendering ----------------------------------------------------------------------------

    pub(crate) fn render_header_pop(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.hdr.presence.mounted() {
            return None;
        }
        let (pop, at) = self.hdr.pop.clone()?;
        let tk = tokens(cx).clone();
        let body: AnyElement = match &pop {
            HeaderPop::Icon | HeaderPop::Callout(_) => self.hdr.emoji_pop.as_ref()?.0.clone().into_any_element(),
            HeaderPop::Cover => self.render_cover_pop(cx),
            HeaderPop::Options => {
                let mut menu = Menu::new().width(tk.menu_width + tk.space_6).entry(
                    MenuItem::new(tr!("editor-header-full-width"))
                        .id("page-full-width")
                        .icon(IconName::Maximize2)
                        .checked(self.hdr.full_width)
                        .selected(self.hdr.list_sel == 0)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.toggle_full_width(cx);
                            this.close_header_pop(false, cx);
                        })),
                );
                let has_props = !self.hdr.meta.props.is_empty();
                if has_props {
                    let folded = self.hdr.meta.props_collapsed;
                    menu = menu.entry(
                        MenuItem::new(if folded { tr!("editor-header-show-props") } else { tr!("editor-header-fold-props") })
                            .id("page-fold-props")
                            .icon(if folded { IconName::ChevronDown } else { IconName::ChevronUp })
                            .selected(self.hdr.list_sel == 1)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.set_props_collapsed(!folded, cx);
                                this.close_header_pop(false, cx);
                            })),
                    );
                }
                let locked = self.hdr.locked;
                menu = menu.entry(
                    MenuItem::new(if locked { tr!("editor-header-unlock-page") } else { tr!("editor-header-lock-page") })
                        .id("page-lock")
                        .icon(IconName::Lock)
                        .selected(self.hdr.list_sel == 1 + usize::from(has_props))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set_locked(!locked, cx);
                            this.close_header_pop(false, cx);
                        })),
                );
                // Notion's footer: when the page was last edited.
                let clock = crate::clock::Clock::now();
                let edited = self
                    .hdr
                    .last_edit
                    .map(|ms| edited_label(ms, clock.now_ms, clock.offset_ms))
                    .unwrap_or_else(|| "—".into());
                menu.entry(MenuSeparator)
                    .entry(MenuLabel::new(SharedString::from(tr!("editor-header-last-edit", when = edited.as_str()))))
                    .into_any_element()
            }
            HeaderPop::AddProp => {
                let mut menu = Menu::new().entry(MenuLabel::new(tr!("editor-header-prop-type")));
                for (i, ty) in PropType::ALL.into_iter().enumerate() {
                    menu = menu.entry(
                        MenuItem::new(ty.label())
                            .id(("addprop", i))
                            .icon(ty.icon())
                            .selected(i == self.hdr.list_sel)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.add_property(ty, window, cx)
                            })),
                    );
                }
                menu.into_any_element()
            }
            HeaderPop::Name(id) => {
                let Some((ix, p)) = self
                    .hdr
                    .meta
                    .props
                    .iter()
                    .enumerate()
                    .find(|(_, p)| &p.id == id)
                else {
                    return None;
                };
                let n = self.hdr.meta.props.len();
                let id = id.clone();
                let mut menu = Menu::new()
                    .entry(MenuLabel::new(SharedString::from(p.name.clone())))
                    .entry(MenuItem::new(tr!("editor-header-rename")).icon(IconName::Pencil).on_click(
                        cx.listener({
                            let id = id.clone();
                            move |this, _, window, cx| {
                                let at =
                                    this.hdr.pop.as_ref().map(|(_, at)| *at).unwrap_or_default();
                                let id = id.clone();
                                this.close_header_pop(false, cx);
                                cx.defer_in(window, move |this, window, cx| {
                                    this.open_header_pop(HeaderPop::Rename(id), at, window, cx)
                                });
                            }
                        }),
                    ));
                menu = menu.entry(MenuSeparator).entry(MenuLabel::new(tr!("editor-header-visibility")));
                for (i, vis) in Visibility::ALL.into_iter().enumerate() {
                    let id = id.clone();
                    menu = menu.entry(
                        MenuItem::new(vis.label())
                            .id(("propvis", i))
                            .icon(vis.icon())
                            .checked(p.visibility == vis)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.update_prop(&id, |p| p.visibility = vis, cx);
                                this.close_header_pop(false, cx);
                            })),
                    );
                }
                menu = menu.entry(MenuSeparator).entry(MenuLabel::new(tr!("editor-header-type")));
                for (i, ty) in PropType::ALL.into_iter().enumerate() {
                    let id = id.clone();
                    menu = menu.entry(
                        MenuItem::new(ty.label())
                            .id(("proptype", i))
                            .icon(ty.icon())
                            .checked(p.ty == ty)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.update_prop(&id, |p| *p = p.with_type(ty), cx);
                                this.close_header_pop(false, cx);
                            })),
                    );
                }
                let mv = |label: &'static str,
                          icon: IconName,
                          d: i32,
                          enabled: bool,
                          cx: &mut Context<Self>| {
                    let id = id.clone();
                    MenuItem::new(label)
                        .icon(icon)
                        .disabled(!enabled)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.move_prop(&id, d, cx);
                            this.close_header_pop(false, cx);
                        }))
                };
                menu = menu
                    .entry(MenuSeparator)
                    .entry(mv(folio_i18n::tr_static!("editor-header-move-up"), IconName::ArrowUp, -1, ix > 0, cx))
                    .entry(mv(folio_i18n::tr_static!("editor-header-move-down"), IconName::ArrowDown, 1, ix + 1 < n, cx))
                    .entry(MenuSeparator)
                    .entry(
                        MenuItem::new(tr!("editor-header-delete-prop"))
                            .icon(IconName::Trash2)
                            .danger(true)
                            .on_click(cx.listener({
                                let id = id.clone();
                                move |this, _, _, cx| {
                                    this.delete_prop(&id, cx);
                                    this.close_header_pop(false, cx);
                                }
                            })),
                    );
                menu.into_any_element()
            }
            HeaderPop::Rename(_) => {
                let label = tr!("editor-header-rename-prop");
                let field = self.hdr.field.as_ref().map(|(f, _)| f.clone())?;
                Popover::new()
                    .width(tk.menu_width + tk.space_8)
                    .child(SectionLabel::new(label))
                    .child(div().w_full().child(field))
                    .into_any_element()
            }
            HeaderPop::Value(id) => {
                let p = self.hdr.meta.props.iter().find(|p| &p.id == id)?.clone();
                match p.ty {
                    PropType::Date => self.render_date_pop(&p, cx),
                    PropType::Select | PropType::Status | PropType::MultiSelect => {
                        self.render_options_pop(&p, cx)
                    }
                    _ => {
                        let field = self.hdr.field.as_ref().map(|(f, _)| f.clone())?;
                        let hint = match p.ty {
                            PropType::Url => tr!("editor-header-hint-save-clear"),
                            PropType::Number => tr!("editor-header-hint-save-number"),
                            _ => tr!("editor-header-hint-save-clear"),
                        };
                        Popover::new()
                            .width(tk.menu_width + tk.space_10 * 2.)
                            .child(SectionLabel::new(SharedString::from(p.name.clone())))
                            .child(div().w_full().child(field))
                            .child(
                                div()
                                    .text_size(tk.text_xs)
                                    .text_color(tk.text_faint)
                                    .child(hint),
                            )
                            .into_any_element()
                    }
                }
            }
        };
        let body = div()
            .id("hdr-pop")
            // Presses inside must not reach the editor under it (focus theft, see CLAUDE.md).
            .capture_any_mouse_down(|_, window, _| window.prevent_default())
            .capture_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                this.header_pop_key(ev, window, cx)
            }))
            .when_some(
                self.hdr
                    .pop_focus
                    .as_ref()
                    .filter(|_| self.hdr.field.is_none() && pop != HeaderPop::Icon),
                |d, h| d.track_focus(h),
            )
            .child(body);
        let weak = cx.entity().downgrade();
        let dismiss = move |_: &mut Window, cx: &mut App| {
            weak.update(cx, |p, cx| p.close_header_pop(true, cx)).ok();
        };
        floating_presence(at, body, &self.hdr.presence, dismiss, cx)
    }

    fn render_cover_pop(&self, cx: &mut Context<Self>) -> AnyElement {
        let tk = tokens(cx).clone();
        let current = match &self.hdr.meta.cover {
            Some(Cover::Color(id)) => Some(id.clone()),
            _ => None,
        };
        let mut grid = div().flex().flex_wrap().gap(tk.space_1_5);
        for (i, (id, label)) in cover_presets().iter().enumerate() {
            let selected = current.as_deref() == Some(*id);
            let sw = folio_ui::tap(("cover-preset", i))
                .w(tk.space_8 * 2.)
                .h(tk.control_lg)
                .rounded(tk.radius_sm)
                .overflow_hidden()
                .border_2()
                .border_color(if selected {
                    tk.accent
                } else {
                    tk.border_subtle
                })
                .cursor_pointer()
                .hover(|s| s.border_color(tk.border_strong))
                .tooltip(folio_ui::primitives::Tooltip::text(*label));
            let sw = if *id == "colinas" {
                sw.child(folio_ui::surfaces::CoverPlaceholder::new().size_full())
            } else {
                sw.bg(cover_fill(id, &tk))
            };
            let id = id.to_string();
            grid = grid.child(sw.on_click(cx.listener(move |this, _, _, cx| {
                this.set_cover(Some(Cover::Color(id.clone())), cx);
                this.close_header_pop(false, cx);
            })));
        }
        let upload = Button::new("cover-upload", tr!("editor-header-upload-image"))
            .icon(IconName::Upload)
            .sm()
            .on_click(cx.listener(|this, _, window, cx| {
                this.close_header_pop(false, cx);
                if let Some(p) = crate::first_run::test_pick("FOLIO_TEST_PICK_COVER") {
                    this.upload_cover(p, cx);
                    return;
                }
                let rx = crate::picker::paths(cx, gpui::PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some(tr!("editor-header-use-as-cover").into()),
                });
                cx.spawn_in(window, async move |this, cx| {
                    let Some(path) = rx
                        .await
                        .ok()
                        .and_then(|r| r.ok())
                        .flatten()
                        .and_then(|v| v.into_iter().next())
                    else {
                        return;
                    };
                    this.update(cx, |p, cx| p.upload_cover(path, cx)).ok();
                })
                .detach();
            }));
        let mut buttons = div().flex().items_center().gap(tk.space_2).child(upload);
        if self.hdr.meta.cover.is_some() {
            buttons = buttons.child(
                Button::new("cover-none", tr!("editor-header-cover-remove"))
                    .ghost()
                    .sm()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.set_cover(None, cx);
                        this.close_header_pop(false, cx);
                    })),
            );
        }
        Popover::new()
            .width(tk.menu_width + tk.space_10 * 2.)
            .child(SectionLabel::new(tr!("editor-header-cover")))
            .child(grid)
            .child(
                div()
                    .text_size(tk.text_xs)
                    .text_color(tk.text_faint)
                    .child(tr!("editor-header-cover-own-image")),
            )
            .child(buttons)
            .into_any_element()
    }

    fn render_date_pop(&self, p: &crate::page_props::Prop, cx: &mut Context<Self>) -> AnyElement {
        let tk = tokens(cx).clone();
        let clock = crate::clock::Clock::now();
        let (y, m) = self.hdr.date_view;
        let in_month = |day: i64| {
            let (yy, mm, dd) = folio_store::queries::civil_from_days(day);
            (yy == y && mm == m).then_some(dd)
        };
        let selected = p.day(clock.offset_ms).and_then(in_month);
        let week_start = cx
            .try_global::<crate::prefs::PrefsGlobal>()
            .map(|g| g.0.week_start)
            .unwrap_or(0);
        let id = p.id.clone();
        let shift = |d: i32| {
            move |this: &mut Self, _: &gpui::ClickEvent, _: &mut Window, cx: &mut Context<Self>| {
                let (y, m) = this.hdr.date_view;
                let total = y * 12 + (m as i64 - 1) + d as i64;
                this.hdr.date_view = (total.div_euclid(12), (total.rem_euclid(12) + 1) as u32);
                cx.notify();
            }
        };
        let weak = cx.entity().downgrade();
        let set_day = {
            let id = id.clone();
            move |day: i64, cx: &mut App| {
                let id = id.clone();
                weak.update(cx, |this, cx| {
                    let clock = crate::clock::Clock::now();
                    let ms = clock.day_bounds(day).0;
                    this.update_prop(&id, |p| p.value = Value::from(ms), cx);
                    this.close_header_pop(false, cx);
                })
                .ok();
            }
        };
        let set_day2 = set_day.clone();
        let cal = folio_ui::prelude::MiniCalendar::new("prop-cal", y as i32, m)
            .week_start(week_start)
            .selected(selected)
            .today(in_month(clock.today()))
            .on_prev(cx.listener(shift(-1)))
            .on_next(cx.listener(shift(1)))
            .on_select(move |d: u32, _, cx| {
                let dim = folio_core::calendar::date::days_in_month(y, m);
                let day = folio_store::queries::days_from_civil(
                    y,
                    i64::from(m),
                    i64::from(d.clamp(1, dim)),
                );
                set_day(day, cx);
            });
        let today = clock.today();
        let buttons = div()
            .flex()
            .items_center()
            .gap(tk.space_2)
            .child(
                Button::new("date-today", tr!("editor-header-today"))
                    .sm()
                    .on_click(move |_, _, cx| set_day2(today, cx)),
            )
            .when(!p.value.is_null(), |d| {
                d.child(
                    Button::new("date-clear", tr!("editor-header-clear-date"))
                        .ghost()
                        .sm()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.update_prop(&id, |p| p.value = Value::Null, cx);
                            this.close_header_pop(false, cx);
                        })),
                )
            });
        Popover::new()
            .width(px(260.))
            .padding(tk.space_2_5)
            .child(SectionLabel::new(SharedString::from(p.name.clone())))
            .child(cal)
            .child(buttons)
            .into_any_element()
    }

    fn render_options_pop(
        &self,
        p: &crate::page_props::Prop,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tk = tokens(cx).clone();
        let (shown, create) = self.option_rows(cx);
        let multi = p.ty == PropType::MultiSelect;
        let chosen = p.values();
        let cur = p.value.as_str().map(str::to_string);
        let id = p.id.clone();
        let row = |ix: usize, content: AnyElement, checked: bool, cx: &mut Context<Self>| {
            let id = id.clone();
            div()
                .id(("opt-row", ix))
                .h(tk.tree_row)
                .px(tk.space_2)
                .flex()
                .items_center()
                .gap(tk.space_2)
                .rounded(tk.radius_sm)
                .cursor_pointer()
                .when(ix == self.hdr.list_sel, |d| d.bg(tk.surface_raised_hover))
                .hover(|s| s.bg(tk.surface_raised_hover))
                .child(div().flex_1().min_w_0().child(content))
                .children(
                    checked.then(|| Icon::new(IconName::Check).size(tk.icon_sm).color(tk.accent)),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.choose_option_row(&id, ix, window, cx)
                }))
                .into_any_element()
        };
        let mut list = div().flex().flex_col().gap(tk.space_0_5);
        list = list.child(row(
            0,
            div()
                .text_size(tk.text_sm)
                .text_color(tk.text_faint)
                .child(if multi { tr!("editor-header-remove-all") } else { tr!("editor-header-no-value") })
                .into_any_element(),
            !multi && cur.is_none(),
            cx,
        ));
        for (i, o) in shown.iter().enumerate() {
            let chip: AnyElement = if p.ty == PropType::Status {
                StatusChip::new(SharedString::from(o.clone()))
                    .tone(status_tone(&p.options, o))
                    .into_any_element()
            } else {
                crate::database::ui::chip(&tk, o, option_color(&tk, o))
            };
            let checked = if multi { chosen.contains(o) } else { cur.as_deref() == Some(o.as_str()) };
            list = list.child(row(
                i + 1,
                div().flex().child(chip).into_any_element(),
                checked,
                cx,
            ));
        }
        if let Some(new) = create {
            let label = div()
                .flex()
                .items_center()
                .gap(tk.space_1_5)
                .text_size(tk.text_sm)
                .text_color(tk.text_secondary)
                .child(
                    Icon::new(IconName::Plus)
                        .size(tk.icon_sm)
                        .color(tk.text_faint),
                )
                .child(SharedString::from(tr!("editor-header-add-option", name = new.as_str())))
                .into_any_element();
            list = list.child(row(shown.len() + 1, label, false, cx));
        }
        let field = self.hdr.field.as_ref().map(|(f, _)| f.clone());
        // A multi-select shows what is chosen above the search, as Notion does.
        let picked = (multi && !chosen.is_empty()).then(|| {
            div()
                .flex()
                .flex_wrap()
                .gap(tk.space_1)
                .children(chosen.iter().map(|v| crate::database::ui::chip(&tk, v, option_color(&tk, v))))
        });
        Popover::new()
            .width(tk.menu_width + tk.space_8)
            .child(SectionLabel::new(SharedString::from(p.name.clone())))
            .children(picked)
            .children(field.map(|f| div().w_full().child(f)))
            .child(
                div()
                    .id("opt-list")
                    .max_h(px(260.))
                    .overflow_y_scroll()
                    .child(list),
            )
            .into_any_element()
    }
}
