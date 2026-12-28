//! The window frame built from `folio-ui` components: sidebar, tab strip,
//! toolbar, side panel, status bar, menus and dialogs, all fed with real data.
//! The page itself (`page.rs`) sits in the middle.

use std::ops::Range;

use folio_ui::overlays::{DialogButton, MenuLabel, MenuSeparator, floating_presence};
use folio_ui::prelude::*;
use folio_ui::{Appearance, TitleFont, Tokens, tokens};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, ClickEvent, Context, ElementId, Focusable, InteractiveElement, IntoElement, KeyDownEvent,
    ParentElement, Pixels, Render, SharedString, StatefulInteractiveElement, Styled, Window, canvas, div, point,
    px, uniform_list,
};

use crate::app::{
    CONFIRM_CONTEXT, CancelTrash, CloseTab, ConfirmTrash, Dest, FolioApp, MenuKind, NewPage, NextTab, OpenSearch,
    PrevTab, ROOT_CONTEXT, SIDEBAR_CONTEXT, SidebarDown, SidebarOpen, SidebarUp, TrashSelected,
};
use crate::notebooks;
use crate::page::{BlockChoice, Format, PageState};
use crate::prefs::{Accent, AppearancePref};
use crate::screens::MainView;
use crate::writer::SaveState;

/// Primary destinations. Notes have no entry: they are the tree below, which is always there. Quill has none
/// either: it lives in its corner on every screen.
pub(crate) fn nav() -> [(&'static str, IconName, MainView); 4] {
    [
        (folio_i18n::tr_static!("shell-menu-home"), IconName::House, MainView::Home),
        (folio_i18n::tr_static!("shell-menu-tasks"), IconName::CircleCheck, MainView::Tasks),
        (folio_i18n::tr_static!("shell-menu-calendar"), IconName::Calendar, MainView::Calendar),
        (folio_i18n::tr_static!("shell-menu-meetings"), IconName::Video, MainView::Meetings),
    ]
}

/// The outline panel lists at most this many headings (a 10,000-block page has hundreds).
const OUTLINE_MAX: usize = 400;

/// Block types of the toolbar menu, in menu order.
fn block_menu() -> [(BlockChoice, &'static str, IconName); 8] {
    [
        (BlockChoice::Text, folio_i18n::tr_static!("shell-chrome-text"), IconName::Type),
        (BlockChoice::H1, folio_i18n::tr_static!("shell-chrome-heading-1"), IconName::Heading1),
        (BlockChoice::H2, folio_i18n::tr_static!("shell-chrome-heading-2"), IconName::Heading2),
        (BlockChoice::H3, folio_i18n::tr_static!("shell-chrome-heading-3"), IconName::Heading3),
        (BlockChoice::Bullet, folio_i18n::tr_static!("shell-chrome-bulleted-list"), IconName::List),
        (BlockChoice::Numbered, folio_i18n::tr_static!("shell-chrome-numbered-list"), IconName::ListOrdered),
        (BlockChoice::Todo, folio_i18n::tr_static!("shell-chrome-to-do"), IconName::SquareCheck),
        (BlockChoice::Quote, folio_i18n::tr_static!("shell-chrome-quote"), IconName::Quote),
    ]
}

fn sub(id: &ElementId, name: &'static str) -> ElementId {
    ElementId::from((id.clone(), SharedString::from(name)))
}

impl FolioApp {
    // -- sidebar ---------------------------------------------------------------------------

    fn render_sidebar(&self, t: &Tokens, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let mut nav = SidebarNav::new("nav", crate::prefs::nav_layout(cx)).active(nav().iter().position(|(.., v)| *v == self.screens.main));
        for (label, icon, target) in self::nav() {
            let open_tasks = self.screens.open_tasks.filter(|n| target == MainView::Tasks && *n > 0);
            nav = nav.item(
                NavEntry::new(icon, label)
                    .counter(open_tasks.map(|n| if n > 99 { "99+".to_string() } else { n.to_string() }))
                    .dot(target == MainView::Meetings && self.meet.busy())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.show_main(target, cx);
                        // The list takes the keyboard (arrows, Space, Enter) as soon as the screen opens.
                        if target == MainView::Tasks {
                            let focus = this.screens.tasks.read(cx).focus_handle(cx);
                            window.focus(&focus, cx);
                        }
                    })),
            );
        }
        let name: SharedString = if self.notebook_name.is_empty() { "…".into() } else { self.notebook_name.clone() };
        let tree: AnyElement = match &self.sidebar_message {
            Some((msg, is_error)) => div()
                .flex_1()
                .px(t.space_2)
                .pt(t.space_2)
                .text_size(t.text_sm)
                .text_color(if *is_error { t.danger } else { t.text_faint })
                .child(msg.clone())
                .into_any_element(),
            None => self.render_tree_list(t, cx),
        };
        // In a browser, always in sight: the Folio that does everything (owner, 2026-12-23).
        let tree = if cfg!(target_arch = "wasm32") && t.phone.is_none() {
            let get = folio_ui::primitives::Button::new("sidebar-download", folio_i18n::tr_static!("shell-app-desktop-download"))
                .sm()
                .outline()
                .icon(IconName::Download)
                .on_click(cx.listener(|_, _, _, cx| crate::kinds::open_url(cx, crate::desktop_only::download_url())));
            div().flex_1().min_h_0().flex().flex_col().child(tree).child(div().flex_none().flex().justify_center().py(t.space_2).child(get)).into_any_element()
        } else {
            tree
        };
        let footer = SidebarFooter::new(self.trash_count)
            .in_trash(self.screens.main == MainView::Trash)
            .on_trash(cx.listener(|this, _, window, cx| this.open_trash(window, cx)))
            .on_settings(cx.listener(|this, _, _, cx| this.open_settings(cx)));
        // On a phone (`phone.rs`) the four sections are at the top of the screen, and there are no shortcuts to tell.
        let phone = t.phone.is_some();
        let search = SearchButton::new("search", folio_i18n::tr_static!("shell-chrome-search-or-create"));
        let search = if phone { search } else { search.hint(crate::keymap::text("search")) };
        let shell = SidebarShell::new()
            .header(NotebookSwitcher::new("notebook", name).encrypted(self.current_is_encrypted()).on_click(cx.listener(|this, ev: &ClickEvent, _, cx| {
                let at = point(ev.position().x - px(24.), ev.position().y + px(16.));
                this.open_menu(MenuKind::Notebooks, at, cx);
            })))
            .header(search.on_click(cx.listener(
                |this, _, window, cx| this.open_search(window, cx),
            )))
            .header(if phone { div().into_any_element() } else { nav.into_any_element() })
            .header(SectionHeader::new(folio_i18n::tr_static!("shell-chrome-notes")).when(!crate::peers::reader(cx), |h| {
                h.action(
                    "new-space",
                    cx.listener(|this, ev: &ClickEvent, _, cx| {
                        let at = point(ev.position().x - px(8.), ev.position().y + px(12.));
                        this.open_menu(MenuKind::TreeNew, at, cx);
                    }),
                )
            }))
            .virtual_body(tree)
            .footer(div().children(self.render_player(t, window, cx)))
            .footer(footer);
        div()
            // While a row is renamed in place, its field gets the keys (Delete edits, Enter keeps the name).
            .on_action(cx.listener(|this, _: &SidebarUp, _, cx| {
                if this.tree_ui.rename.is_some() {
                    return cx.propagate();
                }
                this.sidebar_step(-1, cx)
            }))
            .on_action(cx.listener(|this, _: &SidebarDown, _, cx| {
                if this.tree_ui.rename.is_some() {
                    return cx.propagate();
                }
                this.sidebar_step(1, cx)
            }))
            .on_action(cx.listener(|this, _: &SidebarOpen, window, cx| {
                if this.tree_ui.rename.is_some() {
                    this.commit_rename(cx);
                    window.focus(&this.sidebar_focus, cx);
                    return;
                }
                this.open_selected(cx)
            }))
            .on_action(cx.listener(|this, _: &TrashSelected, window, cx| {
                if this.tree_ui.rename.is_some() {
                    return cx.propagate();
                }
                if let Some(ix) = this.selected {
                    this.ask_trash(ix, window, cx);
                }
            }))
            .key_context(SIDEBAR_CONTEXT)
            .track_focus(&self.sidebar_focus)
            .h_full()
            .flex_none()
            .child(shell)
            .into_any_element()
    }

    /// The page tree: the virtual list, the pointer tracking of drag and drop (a canvas that measures the
    /// list and, while a press or a drag lasts, listens to the whole window) and the drop line.
    fn render_tree_list(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let list = uniform_list(
            "page-tree",
            self.items.len(),
            cx.processor(|this, range: Range<usize>, window: &mut Window, cx| {
                let fold = this.tree_ui.fold.and_then(|f| f.progress(tokens(cx)).map(|p| (f, p)));
                if fold.is_some() {
                    window.request_animation_frame(); // until the rows are in their place
                }
                range.map(|i| this.render_tree_item(i, fold, cx)).collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.sidebar_scroll)
        .size_full();
        let me = cx.entity();
        let cell = self.tree_ui.list.clone();
        let (tracking, dragging) = (self.tree_ui.tracking(), self.tree_ui.dragging());
        let watcher = canvas(
            move |bounds, _, _| cell.set(Some(bounds)),
            move |_, _, window, _| {
                if !tracking {
                    return;
                }
                if dragging {
                    window.set_window_cursor_style(gpui::CursorStyle::ClosedHand);
                }
                let m = me.clone();
                window.on_mouse_event(move |ev: &gpui::MouseMoveEvent, phase, _, cx| {
                    if phase == gpui::DispatchPhase::Bubble {
                        // Files dragged from another app come as a held button too: they are not the page pressed last.
                        let held = ev.pressed_button == Some(gpui::MouseButton::Left) && !cx.has_active_drag();
                        m.update(cx, |this, cx| this.tree_pointer_move(ev.position, held, cx));
                    }
                });
                let m = me.clone();
                window.on_mouse_event(move |ev: &gpui::MouseUpEvent, phase, window, cx| {
                    if phase == gpui::DispatchPhase::Bubble && ev.button == gpui::MouseButton::Left {
                        m.update(cx, |this, cx| this.tree_pointer_up(ev.modifiers.alt, window, cx));
                    }
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        let mut wrap = div().relative().flex_1().min_h_0().flex().flex_col().child(list).child(watcher);
        if let Some(line) = self.render_drop_line(t) {
            wrap = wrap.child(line);
        }
        wrap.into_any_element()
    }

    /// The line where a dragged page would land between rows (it glides from gap to gap).
    fn render_drop_line(&self, t: &Tokens) -> Option<AnyElement> {
        let drag = self.tree_ui.drag.as_ref()?;
        let target = drag.target?;
        let crate::tree_dnd::Indicator::Line { gap, depth } = target.indicator else { return None };
        let oy = f32::from(self.sidebar_scroll.0.borrow().base_handle.offset().y);
        // The gap before visible row `gap` is above that row's line of the list (after the last: below the
        // last line that is not «Nueva sección»).
        let line = match self.visible.get(gap) {
            Some(&r) => self.item_of_row(r)?,
            None => self.items.iter().rposition(|it| *it != crate::tree::Item::NewSection).map_or(0, |p| p + 1),
        };
        let y = line as f32 * f32::from(t.tree_row) + oy - 1.;
        // Inside a section the pages are drawn one level to the left.
        let shift = target.place.parent.is_some_and(|p| self.shown_depth(p) < self.depths[p] || self.rows[p].section);
        let x = t.space_2 + t.tree_indent * (depth - u32::from(shift && depth > 0)) as f32 + t.icon_xs * 0.5;
        let dot = div()
            .absolute()
            .left(-px(3.))
            .top(-px(2.))
            .size(px(6.))
            .rounded_full()
            .border_1()
            .border_color(t.accent)
            .bg(t.bg_chrome);
        let line = div().absolute().left(x).right(t.space_1).h(px(2.)).rounded_full().bg(t.accent).child(dot);
        let line = folio_ui::motion::tween(line, "tree-drop-line", t, y, t.motion_fast, 0., |d, y| d.top(px(y)));
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .child(folio_ui::motion::fade_in(div().size_full().child(line), folio_ui::motion::replay_id("tree-drop-in", self.tree_ui.drag_epoch), t))
                .into_any_element(),
        )
    }

    /// The row being dragged, following the pointer (fainter while there is nowhere to drop it).
    fn render_tree_ghost(&self, t: &Tokens) -> Option<AnyElement> {
        let drag = self.tree_ui.drag.as_ref()?;
        let row = self.rows.iter().find(|r| r.id == drag.id)?;
        let lead = match (&row.emoji, row.folder) {
            (Some(e), _) => div().flex_none().text_size(t.text_sm).child(folio_ui::Glyph::new(e.clone()).size(t.icon_md)).into_any_element(),
            (None, true) if row.section => Icon::new(IconName::Layers).size(t.icon_sm).color(t.text_muted).into_any_element(),
            (None, true) => Icon::new(IconName::Folder).size(t.icon_sm).color(t.text_muted).into_any_element(),
            (None, false) => Icon::new(IconName::FileText).size(t.icon_sm).color(t.text_muted).into_any_element(),
        };
        let pill = div()
            .flex()
            .items_center()
            .gap(t.space_1_5)
            .h(t.tree_row)
            .px(t.space_2_5)
            .max_w(t.sidebar - t.space_6)
            .rounded(t.radius_sm)
            .bg(t.surface_raised)
            .border_1()
            .border_color(t.border)
            .shadow(t.shadow_raised())
            .text_size(t.text_sm)
            .text_color(t.text_strong)
            .child(lead)
            .child(div().min_w_0().truncate().child(row.display_title()));
        let droppable = drag.target.is_some() || drag.canvas.is_some() || drag.page.is_some();
        let pill = folio_ui::motion::tween_bool(pill, "tree-ghost-ok", t, droppable, t.motion_fast, 0., |d, v| d.opacity(0.55 + 0.4 * v));
        Some(
            div()
                .absolute()
                .left(drag.at.x + px(12.))
                .top(drag.at.y + px(6.))
                .child(folio_ui::motion::fade_in(div().child(pill), folio_ui::motion::replay_id("tree-ghost", self.tree_ui.drag_epoch), t))
                .into_any_element(),
        )
    }

    /// One line of the list (`self.items`): a row, the hint of an empty section or «Nueva sección».
    fn render_tree_item(&self, i: usize, fold: Option<(crate::tree_ui::Fold, f32)>, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx).clone();
        let line: AnyElement = match self.items[i] {
            crate::tree::Item::Row(v) if self.rows[self.visible[v]].section => self.render_section_row(v, i, cx),
            crate::tree::Item::Row(v) => self.render_tree_row(v, i, cx),
            crate::tree::Item::Empty(sec) => {
                let drag_in = self.tree_ui.drag.as_ref().and_then(|d| d.target).is_some_and(|tg| {
                    tg.place.parent == Some(sec) && matches!(tg.indicator, crate::tree_dnd::Indicator::Inside { .. })
                });
                let hint = div()
                    .h(t.tree_row)
                    .flex()
                    .items_center()
                    .pl(t.space_2)
                    .text_size(t.text_xs)
                    .text_color(t.text_faint)
                    .child(div().min_w_0().truncate().child(folio_i18n::tr_static!("shell-chrome-no-pages-drag-one-here-or-press")));
                folio_ui::motion::tween_bool(hint, ("tree-empty", sec), &t, drag_in, t.motion_fast, 0., |d, v| d.opacity(1. - 0.6 * v)).into_any_element()
            }
            crate::tree::Item::NewSection => folio_ui::tap("tree-new-section")
                .h(t.tree_row)
                .flex()
                .items_center()
                .gap(t.space_1_5)
                .pl(t.space_2)
                .rounded(t.radius_sm)
                .text_size(t.text_sm)
                .text_color(t.text_faint)
                .cursor_pointer()
                .hover(|s| s.bg(t.surface_hover).text_color(t.text))
                .child(Icon::new(IconName::Plus).size(t.icon_sm).color(t.text_faint))
                .child(folio_i18n::tr_static!("shell-chrome-new-section"))
                .on_click(cx.listener(|this, _, _, cx| this.new_section(cx)))
                .into_any_element(),
        };
        let (shift, shown) = fold.map(|(f, p)| f.offset(i, p)).unwrap_or((0., 1.));
        div().relative().top(t.tree_row * shift).opacity(shown).child(line).into_any_element()
    }

    /// The selection's fill, drawn by the selected line, from where it was to its place. A new length of the
    /// list moves the lines themselves, so then it just appears where it belongs.
    fn tree_mark(&self, i: usize, t: &Tokens) -> AnyElement {
        let h = f32::from(t.tree_row);
        let fill = div().absolute().left_0().w_full().h(t.tree_row).rounded(t.radius_sm).bg(t.accent.opacity(if t.appearance == Appearance::Dark { 0.20 } else { 0.18 }));
        folio_ui::motion::tween(fill, ("tree-mark", self.items.len()), t, i as f32, t.motion_slow, 0., move |d, at| d.top(px((at - i as f32) * h))).into_any_element()
    }

    /// A section's header: folds and unfolds, «…» (its menu) and «+» (a page in it) on hover.
    fn render_section_row(&self, v: usize, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let ix = self.visible[v];
        let t = tokens(cx).clone();
        let row = &self.rows[ix];
        let id = row.id.clone();
        let eid = ElementId::Name(SharedString::from(format!("section-{id}")));
        let menu_open = self.menu.is_open() && self.menu_kind.as_ref() == Some(&MenuKind::Section(id.clone()));
        let (more_id, add_id) = (id.clone(), id.clone());
        let actions = div()
            .flex()
            .items_center()
            .child(IconButton::new(sub(&eid, "more"), IconName::Ellipsis).sm().tooltip(folio_i18n::tr_static!("shell-chrome-more")).on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                cx.stop_propagation();
                this.open_menu(MenuKind::Section(more_id.clone()), point(ev.position().x - px(8.), ev.position().y + px(12.)), cx);
            })))
            .child(IconButton::new(sub(&eid, "add"), IconName::Plus).sm().tooltip(folio_i18n::tr!("shell-chrome-new-page-in", name = row.display_title().to_string())).on_click(cx.listener(
                move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.new_page(Some(add_id.clone()), Dest::Current, cx);
                },
            )));
        let drag = self.tree_ui.drag.as_ref();
        let dimmed = drag.is_some_and(|d| d.id == id);
        let target = drag.and_then(|d| d.target).is_some_and(|tg| tg.indicator == crate::tree_dnd::Indicator::Inside { v });
        let landed = self.tree_ui.landed.as_deref() == Some(id.as_str());
        let (click_id, aux_id, press_id, icon_id) = (id.clone(), id.clone(), id.clone(), id.clone());
        let mut header = TreeSectionRow::new(eid, row.display_title())
            .emoji(row.emoji.clone())
            .open(self.row_expanded(ix))
            .drop_target(target || landed)
            .dimmed(dimmed)
            .pinned(menu_open)
            .actions(actions)
            .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| this.tree_click(&click_id, ev.click_count(), false, window, cx)))
            .on_aux_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                if ev.is_right_click() {
                    this.open_menu(MenuKind::Section(aux_id.clone()), ev.position(), cx);
                }
            }))
            .on_icon_click(cx.listener(move |this, _, window, cx| this.open_row_icon_pop(&icon_id, window, cx)));
        if let Some(r) = self.tree_ui.rename.as_ref().filter(|r| r.id == id) {
            header = header.editor(r.field.clone());
        }
        // Keyboard selection (the arrows walk the headers too).
        let current = self.selected == Some(ix) && self.screens.main == MainView::Page;
        div()
            .relative()
            .children(current.then(|| self.tree_mark(i, &t)))
            .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                this.tree_press(&press_id, ev.position, cx);
            }))
            .child(header)
            .into_any_element()
    }

    fn render_tree_row(&self, v: usize, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let ix = self.visible[v];
        // One place is marked at a time: on a screen of its own (Inicio, Tareas…) no note is.
        let current = self.selected == Some(ix) && matches!(self.screens.main, MainView::Page | MainView::Preview | MainView::Meeting);
        let row = &self.rows[ix];
        let id = row.id.clone();
        let eid = ElementId::Name(SharedString::from(format!("page-{id}")));
        let expanded = self.row_expanded(ix);
        // A folder can always be opened (an empty one shows that it is empty by opening).
        let disclosure = match (self.has_children(ix) || row.folder, expanded) {
            (false, _) => Disclosure::None,
            (true, true) => Disclosure::Expanded,
            (true, false) => Disclosure::Collapsed,
        };
        let folder = row.folder;
        let (add_id, trash_id) = (id.clone(), id.clone());
        let actions = div()
            .flex()
            .items_center()
            .child(
                IconButton::new(sub(&eid, "add"), IconName::Plus)
                    .sm()
                    .tooltip(if folder { folio_i18n::tr_static!("shell-chrome-new-page-inside") } else { folio_i18n::tr_static!("shell-chrome-new-subpage") })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.new_page(Some(add_id.clone()), Dest::Current, cx);
                    })),
            )
            .child(
                IconButton::new(sub(&eid, "trash"), IconName::Trash2)
                    .sm()
                    .tooltip(folio_i18n::tr_static!("shell-chrome-move-to-trash"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        if let Some(ix) = this.rows.iter().position(|r| r.id == trash_id) {
                            this.ask_trash(ix, window, cx);
                        }
                    })),
            );
        let drag = self.tree_ui.drag.as_ref();
        let dragged_ix = drag.and_then(|d| self.rows.iter().position(|r| r.id == d.id));
        let dimmed = dragged_ix.is_some_and(|d| (d..crate::tree_dnd::subtree_end(&self.depths, d)).contains(&ix));
        let target = drag.and_then(|d| d.target).is_some_and(|t| t.indicator == crate::tree_dnd::Indicator::Inside { v });
        let landed = self.tree_ui.landed.as_deref() == Some(id.as_str());
        let (click_id, aux_id, press_id) = (id.clone(), id.clone(), id.clone());
        let mut tree_row = TreeRow::new(eid, row.display_title())
            .depth(self.shown_depth(ix) as usize)
            .icon(match (folder, expanded) {
                (true, true) => IconName::FolderOpen,
                (true, false) => IconName::Folder,
                _ => IconName::FileText,
            })
            .emoji(row.emoji.clone())
            .disclosure(disclosure)
            .selected(current)
            .list_mark(true)
            .drop_target(target || landed)
            .dimmed(dimmed)
            .actions(actions)
            .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                let new_tab = ev.modifiers().control || ev.modifiers().platform;
                this.tree_click(&click_id, ev.click_count(), new_tab, window, cx);
            }))
            .on_aux_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                if ev.is_middle_click() {
                    this.go_to(&aux_id, Dest::NewTab, None, false, cx);
                } else if ev.is_right_click() {
                    this.open_menu(MenuKind::Tree(aux_id.clone()), ev.position(), cx);
                }
            }))
            .on_toggle(cx.listener(move |this, _, _, cx| this.toggle_row(ix, cx)));
        if folder {
            // A folder has no page header: its icon is changed right here.
            let icon_id = id.clone();
            tree_row = tree_row.on_icon_click(cx.listener(move |this, _, window, cx| this.open_row_icon_pop(&icon_id, window, cx)));
        }
        if let Some(r) = self.tree_ui.rename.as_ref().filter(|r| r.id == id) {
            tree_row = tree_row.editor(r.field.clone());
        }
        let t = tokens(cx).clone();
        let mark = current.then(|| self.tree_mark(i, &t));
        div()
            .relative()
            .children(mark)
            .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                this.tree_press(&press_id, ev.position, cx);
            }))
            .child(tree_row)
            .into_any_element()
    }

    // -- tabs and toolbar ----------------------------------------------------------------------

    fn render_tabs(&self, cx: &mut Context<Self>, t: &Tokens) -> AnyElement {
        let mut strip = TabStrip::new();
        let active = self.tabs.active_index();
        let eid = |uid: u64| ElementId::NamedInteger("tab".into(), uid);
        let name = |title: &str| -> SharedString { if title.trim().is_empty() { folio_i18n::tr_static!("common-untitled").into() } else { title.to_string().into() } };
        let leaving = |mut strip: TabStrip, at: usize| {
            for c in self.screens.closing.iter().filter(|c| c.at == at) {
                strip = strip.tab(Tab::new(eid(c.uid), name(&c.title)).icon(IconName::FileText).emoji(c.emoji.clone()).max_width(t.sidebar_width).leaving(true));
            }
            strip
        };
        for (i, tab) in self.tabs.iter().enumerate() {
            strip = leaving(strip, i);
            strip = strip.tab(
                Tab::new(eid(tab.uid), name(&tab.title))
                    .icon(IconName::FileText)
                    .emoji(self.rows.iter().find(|r| r.id == tab.page_id).and_then(|r| r.emoji.clone()))
                    .active(active == Some(i) && matches!(self.screens.main, MainView::Page | MainView::Preview | MainView::Meeting))
                    .max_width(t.sidebar_width)
                    .on_click(cx.listener(move |this, _, _, cx| this.switch_tab(i, cx)))
                    .on_aux_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                        if ev.is_middle_click() {
                            this.close_tab(i, cx);
                        }
                    }))
                    .on_close(cx.listener(move |this, _, _, cx| this.close_tab(i, cx))),
            );
        }
        strip = leaving(strip, self.tabs.len());
        // The graph has no entry in the sidebar: its tab is how to leave it. (The screens of the sidebar have
        // theirs there, and are not repeated here.)
        if self.screens.main == MainView::Graph {
            strip = strip.tab(
                Tab::new("tab-graph", folio_i18n::tr_static!("shell-search-graph-view"))
                    .icon(IconName::GitBranch)
                    .active(true)
                    .max_width(t.sidebar_width)
                    .on_close(cx.listener(|this, _, _, cx| this.show_main(MainView::Page, cx))),
            );
        }
        // «Libretas» stays until it is closed: one goes to a page and comes back.
        if self.screens.notebooks.is_some() {
            strip = strip.tab(
                Tab::new("tab-notebooks", folio_i18n::tr_static!("shell-notebooks-title"))
                    .icon(IconName::BookOpen)
                    .active(self.screens.main == MainView::Notebooks)
                    .max_width(t.sidebar_width)
                    .on_click(cx.listener(|this, _, _, cx| this.show_notebooks(cx)))
                    .on_aux_click(cx.listener(|this, ev: &ClickEvent, _, cx| {
                        if ev.is_middle_click() {
                            this.close_notebooks_tab(cx);
                        }
                    }))
                    .on_close(cx.listener(|this, _, _, cx| this.close_notebooks_tab(cx))),
            );
        }
        if self.screens.templates.is_some() {
            strip = strip.tab(
                Tab::new("tab-templates", folio_i18n::tr_static!("tpl-title"))
                    .icon(IconName::LayoutGrid)
                    .active(self.screens.main == MainView::Templates)
                    .max_width(t.sidebar_width)
                    .on_click(cx.listener(|this, _, _, cx| this.show_main(MainView::Templates, cx)))
                    .on_aux_click(cx.listener(|this, ev: &ClickEvent, _, cx| {
                        if ev.is_middle_click() {
                            this.close_templates_tab(cx);
                        }
                    }))
                    .on_close(cx.listener(|this, _, _, cx| this.close_templates_tab(cx))),
            );
        }
        if self.screens.music.is_some() {
            strip = strip.tab(
                Tab::new("tab-music", folio_i18n::tr_static!("music-title"))
                    .icon(IconName::Music)
                    .active(self.screens.main == MainView::Music)
                    .max_width(t.sidebar_width)
                    .on_click(cx.listener(|this, _, _, cx| this.show_music(cx)))
                    .on_aux_click(cx.listener(|this, ev: &ClickEvent, _, cx| {
                        if ev.is_middle_click() {
                            this.close_music_tab(cx);
                        }
                    }))
                    .on_close(cx.listener(|this, _, _, cx| this.close_music_tab(cx))),
            );
        }
        // «Ajustes», the same.
        if self.sec.settings.is_some() {
            strip = strip.tab(
                Tab::new("tab-settings", folio_i18n::tr_static!("shell-settings-title"))
                    .icon(IconName::Settings)
                    .active(self.screens.main == MainView::Settings)
                    .max_width(t.sidebar_width)
                    .on_click(cx.listener(|this, _, _, cx| this.show_main(MainView::Settings, cx)))
                    .on_aux_click(cx.listener(|this, ev: &ClickEvent, _, cx| {
                        if ev.is_middle_click() {
                            this.close_settings_tab(cx);
                        }
                    }))
                    .on_close(cx.listener(|this, _, _, cx| this.close_settings_tab(cx))),
            );
        }
        let bars: Vec<AnyElement> = [self.cloud_share_bar(cx), self.meet_bar(cx)].into_iter().flatten().collect();
        if !bars.is_empty() {
            strip = strip.trailing(div().flex().items_center().gap(t.space_3).children(bars));
        }
        // The strip is the title bar (`titlebar.rs`): the room after the tabs moves the window.
        strip
            .embedded()
            .filler(crate::titlebar::drag_area("title-drag").size_full())
            .on_new_tab(cx.listener(|this, _, _, cx| this.new_page(None, Dest::NewTab, cx)))
            .into_any_element()
    }

    /// ← → in the title bar, over the sidebar: back and forward through what was shown (`nav_history.rs`).
    pub(crate) fn render_nav_buttons(&self, cx: &mut Context<Self>) -> AnyElement {
        let (back, fwd) = crate::nav_history::keys(crate::keys::mac());
        let caps = |k: &str| crate::wording::shortcut(&k.replace("cmd-", "Mod+").replace("alt-", "Alt+").replace("left", "←").replace("right", "→"));
        div()
            .flex()
            .items_center()
            .child(
                IconButton::new("nav-back", IconName::ArrowLeft)
                    .sm()
                    .tooltip(folio_i18n::tr!("shell-chrome-back-tip", shortcut = caps(back)))
                    .disabled(!self.nav.can_back())
                    .on_click(cx.listener(|this, _, window, cx| this.nav_step(-1, window, cx))),
            )
            .child(
                IconButton::new("nav-forward", IconName::ArrowRight)
                    .sm()
                    .tooltip(folio_i18n::tr!("shell-chrome-forward-tip", shortcut = caps(fwd)))
                    .disabled(!self.nav.can_forward())
                    .on_click(cx.listener(|this, _, window, cx| this.nav_step(1, window, cx))),
            )
            .into_any_element()
    }

    fn render_toolbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let (can_undo, can_redo, editing) = {
            let p = self.page.read(cx);
            (p.can_undo(), p.can_redo(), p.editing_block())
        };
        let text_block = editing.as_ref().is_some_and(|(_, k)| k.is_text());
        let top_format = crate::prefs::FormatBar::current(cx).top();
        let kind = editing.as_ref().map(|(_, k)| k.clone());
        let label = kind.as_ref().map(BlockChoice::label_of).unwrap_or(folio_i18n::tr_static!("shell-chrome-text"));
        let is = |c: BlockChoice| kind.as_ref().is_some_and(|k| k.same_family(&c.kind()));
        let format = |what: Format| {
            cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.page.update(cx, |p, cx| p.format(what, window, cx));
            })
        };
        // Bullet and to-do buttons turn the block into a text block again when it already is one.
        let list_button = |choice: BlockChoice| {
            let on = is(choice);
            cx.listener(move |this, _: &ClickEvent, window, cx| {
                let Some((uid, _)) = this.page.read(cx).editing_block() else { return };
                let target = if on { BlockChoice::Text } else { choice };
                this.page.update(cx, |p, cx| p.set_block_kind(uid, target, window, cx));
            })
        };
        let toolbar = Toolbar::new()
            .child(
                ToolbarButton::new("tb-undo", IconName::Undo2)
                    .tooltip(folio_i18n::tr_static!("common-undo"))
                    .disabled(!can_undo)
                    .on_click(cx.listener(|this, _, window, cx| this.page.update(cx, |p, cx| p.run_undo(window, cx)))),
            )
            .child(
                ToolbarButton::new("tb-redo", IconName::Redo2)
                    .tooltip(folio_i18n::tr_static!("common-redo"))
                    .disabled(!can_redo)
                    .on_click(cx.listener(|this, _, window, cx| this.page.update(cx, |p, cx| p.run_redo(window, cx)))),
            )
            .child(ToolbarSeparator)
            .child(BlockTypeSelect::new("tb-block", label).disabled(!text_block).on_click(cx.listener(
                |this, ev: &ClickEvent, _, cx| {
                    let at = point(ev.position().x - px(24.), ev.position().y + px(18.));
                    this.open_menu(MenuKind::BlockType, at, cx);
                },
            )));
        // Bold to link (and Quill below) live here unless the user keeps them only floating (Ajustes › Editor).
        let toolbar = if top_format {
            toolbar
                .child(ToolbarButton::new("tb-bold", IconName::Bold).tooltip(folio_i18n::tr_static!("shell-chrome-bold")).disabled(!text_block).on_click(format(Format::Bold)))
                .child(ToolbarButton::new("tb-italic", IconName::Italic).tooltip(folio_i18n::tr_static!("shell-chrome-italic")).disabled(!text_block).on_click(format(Format::Italic)))
                .child(ToolbarButton::new("tb-code", IconName::Code).tooltip(folio_i18n::tr_static!("shell-chrome-inline-code")).disabled(!text_block).on_click(format(Format::Code)))
                .child(crate::kinds::highlight_button(
                    "tb-mark",
                    !text_block,
                    format(Format::Highlight(None)),
                    cx.listener(|this, ev: &ClickEvent, _, cx| this.page.update(cx, |p, cx| p.open_highlight_menu(ev.position(), cx))),
                    cx,
                ))
                .child(ToolbarButton::new("tb-link", IconName::Link).tooltip(folio_i18n::tr_static!("shell-chrome-link")).disabled(!text_block).on_click(format(Format::Link)))
                .child(ToolbarButton::new("tb-math", IconName::Sigma).tooltip(folio_i18n::tr_static!("shell-chrome-inline-equation")).disabled(!text_block).on_click(format(Format::Math)))
        } else {
            toolbar
        };
        let toolbar = toolbar
            .child(ToolbarSeparator)
            .child(
                ToolbarButton::new("tb-list", IconName::List)
                    .tooltip(folio_i18n::tr_static!("shell-chrome-bulleted-list"))
                    .selected(is(BlockChoice::Bullet))
                    .disabled(!text_block)
                    .on_click(list_button(BlockChoice::Bullet)),
            )
            .child(
                ToolbarButton::new("tb-task", IconName::CircleCheck)
                    .tooltip(folio_i18n::tr_static!("shell-chrome-task-list"))
                    .selected(is(BlockChoice::Todo))
                    .disabled(!text_block)
                    .on_click(list_button(BlockChoice::Todo)),
            );
        // Quill on the selection (or the line): only while Quill is on; without a model it opens its set-up.
        let quill = crate::quill::inline_view::status(cx);
        let toolbar = if quill.on() && top_format {
            let selecting = self.page.read(cx).selecting();
            let tip = folio_i18n::tr!("shell-chrome-quill-selection-tip", shortcut = crate::keymap::text("quill"));
            toolbar.child(ToolbarSeparator).child(
                ToolbarButton::new("tb-quill", IconName::Quill)
                    .tooltip(tip)
                    .disabled(!(text_block || selecting))
                    .on_click(cx.listener(|this, _, window, cx| this.page.update(cx, |p, cx| p.quill_invoke(window, cx)))),
            )
        } else {
            toolbar
        };
        let toolbar = toolbar.right(self.page_more(cx));
        // A toolbar press must not take the keyboard focus away from the block being edited.
        div()
            .w_full()
            .flex_none()
            .capture_any_mouse_down(|_, window, _| window.prevent_default())
            .child(toolbar)
            .into_any_element()
    }

    /// The «⋯» of the page: undo, redo and its panels.
    fn page_more(&self, cx: &mut Context<Self>) -> ToolbarButton {
        ToolbarButton::new("page-more", IconName::Ellipsis).tooltip(folio_i18n::tr_static!("shell-chrome-more-options")).selected(self.menu.is_open() && self.menu_kind == Some(MenuKind::PageMore)).on_click(cx.listener(
            |this, ev: &ClickEvent, window, cx| {
                let w = tokens(cx).menu_width;
                let x = (ev.position().x + px(12.)).min(window.viewport_size().width) - w;
                this.open_menu(MenuKind::PageMore, point(x, ev.position().y + px(16.)), cx);
            },
        ))
    }

    /// Over the page, without the fixed format bar: where the page is, and its menu.
    fn render_path(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let mut crumbs = Breadcrumb::new("page-path");
        let ix = self.current_page_id().and_then(|id| self.rows.iter().position(|r| r.id == id));
        if let Some(ix) = ix {
            for (id, title) in self.crumbs_for(ix) {
                let folder = self.rows.iter().any(|r| r.id == id && r.folder && !r.section);
                crumbs = crumbs.link(title, cx.listener(move |this, _, window, cx| {
                    // A section (first, with its icon) is shown in the tree, unfolded.
                    if let Some(ix) = this.rows.iter().position(|r| r.id == id && r.section) {
                        this.show_folder(ix, cx);
                    } else if folder {
                        this.tree_click(&id, 1, false, window, cx);
                    } else {
                        this.go_to(&id, Dest::Current, None, false, cx);
                    }
                }));
            }
            crumbs = crumbs.segment(self.rows[ix].display_title());
        }
        div()
            .w_full()
            .flex_none()
            .flex()
            .items_center()
            .gap(t.space_3)
            .h(t.tab_strip_height)
            .pl(t.space_5)
            .pr(t.space_3)
            // a press here must not take the keyboard away from the block being edited
            .capture_any_mouse_down(|_, window, _| window.prevent_default())
            .child(div().flex_1().min_w_0().child(crumbs))
            .children(ix.map(|_| self.page_more(cx)))
            .into_any_element()
    }

    /// A page is what the main area shows, with its side rail.
    pub(crate) fn page_chrome(&self) -> bool {
        matches!(self.screens.main, MainView::Page | MainView::Preview)
    }

    /// The side column can be seen: always over a page; on the other screens only Quill, «Compartir» and the chat use it.
    pub(crate) fn side_panel_shown(&self) -> bool {
        self.page_chrome() || matches!(self.panel_tab, crate::cloud::share::TAB_SHARE | crate::cloud::talk::TAB_TALK) || (self.panel_tab == crate::quill::TAB_QUILL && self.screens.main != MainView::Quill)
    }

    // -- status bar ---------------------------------------------------------------------------------

    fn render_status(&self, t: &Tokens, cx: &Context<Self>) -> AnyElement {
        let page = self.page.read(cx);
        let save = match (&self.writer, &self.save_state) {
            (None, _) if self.in_memory => StatusItem::new(folio_i18n::tr_static!("shell-chrome-not-saved-page-in-memory")).icon(IconName::CircleAlert),
            (None, _) => StatusItem::new(folio_i18n::tr_static!("shell-chrome-no-notebook-open")).icon(IconName::Circle),
            (_, SaveState::Saved) => StatusItem::new(folio_i18n::tr_static!("shell-chrome-saved")).icon(IconName::CircleCheck),
            (_, SaveState::Saving) => StatusItem::new(folio_i18n::tr_static!("shell-chrome-saving")).icon(IconName::LoaderCircle).spin(true),
            (_, SaveState::Unsaved(_)) => StatusItem::new(folio_i18n::tr_static!("shell-chrome-unsaved-changes")).icon(IconName::Circle),
            (_, SaveState::Error(e)) => {
                StatusItem::new(folio_i18n::tr!("shell-chrome-save-error", error = e.to_string())).icon(IconName::CircleAlert).color(t.danger)
            }
        };
        // One word for both: «Guardado» if it is only on this computer, what the cloud says if it is there too. That
        // it could not be saved is said in any case.
        let fine = self.writer.is_some() && !matches!(self.save_state, SaveState::Error(_));
        let mut bar = StatusBar::new();
        if !(fine && self.open_is_synced(cx)) {
            bar = bar.left(save);
        }
        if let Some(item) = self.cloud_status_item(t, cx) {
            bar = bar.left(item);
        }
        if let Some(item) = self.impex_status_item(t, cx) {
            bar = bar.left(item);
        }
        let mut dev: Vec<String> = Vec::new();
        if crate::trace::enabled() && matches!(page.state, PageState::Ready) {
            dev.push(format!("{} bloques", page.block_count()));
            if let Some(tm) = &page.timings {
                dev.push(format!("carga {:.0} ms", tm.load.as_secs_f64() * 1000.));
                if let Some(ff) = tm.first_frame {
                    dev.push(format!("primer fotograma {:.0} ms", ff.as_secs_f64() * 1000.));
                }
            }
            if let Some(s) = self.perf.borrow().stats().filter(|s| s.scrolling) {
                dev.push(format!("{:.0} fps · cpu {:.1}/{:.1} ms", s.fps, s.avg_cpu_ms, s.max_cpu_ms));
            }
        }
        if !dev.is_empty() {
            bar = bar.right(StatusItem::new(dev.join(" · ")));
        }
        if let Some(err) = self.writer.as_ref().and_then(|w| w.maintenance_error()) {
            bar = bar.right(StatusItem::new(folio_i18n::tr!("shell-chrome-maintenance", error = err.to_string())).icon(IconName::CircleAlert).color(t.warning));
        }
        if let Some(words) = page.words().filter(|_| self.page_chrome()) {
            bar = bar.right(StatusItem::new(folio_i18n::tr!("shell-chrome-words", count = words)));
        }
        if let Some(item) = self.quill_status_item(t, cx) {
            bar = bar.right(item);
        }
        for item in self.backup_status_items(t, cx) {
            bar = bar.right(item);
        }
        for item in self.update_status_items(t, cx) {
            bar = bar.right(item);
        }
        bar.into_any_element()
    }

    /// Quill's memory at work, or waiting because the computer is busy (`quill/learn.rs`, `pc_load.rs`): seen from
    /// anywhere, not only in Quill › Memoria. A click opens Quill › Memoria.
    fn quill_status_item(&self, t: &Tokens, cx: &Context<Self>) -> Option<AnyElement> {
        let hub = self.quill.hub.read(cx);
        // Quill › Memoria already says it at its foot.
        if self.screens.main == MainView::Quill && hub.mem.shown {
            return None;
        }
        let open = cx.listener(|this, _, _, cx| this.quill.hub.update(cx, |h, cx| h.open_memory(None, cx)));
        let (item, key) = if hub.learner.pc_busy.is_some() {
            (StatusItem::new(folio_i18n::tr_static!("shell-chrome-quill-paused")).icon(IconName::Pause), "quill-status-paused")
        } else if hub.learner.busy {
            (StatusItem::new(folio_i18n::tr_static!("shell-chrome-quill-learning")).icon(IconName::Sparkles), "quill-status-learning")
        } else {
            return None;
        };
        Some(folio_ui::motion::fade_in(div().child(item.on_click(open)), folio_ui::motion::replay_id(key, 0), t).into_any_element())
    }

    // -- side panel -----------------------------------------------------------------------------------

    fn render_panel(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let me = cx.entity();
        // The rail at the right edge: the page's sections (Quill is not one: it floats, or rests at its foot if the user wants, `quill/corner.rs`).
        let open = self.panel.is_open();
        let quill = self.panel_tab == crate::quill::TAB_QUILL;
        let panel = self.render_panel_column(t, cx);
        if !self.page_chrome() || t.phone.is_some() {
            return panel; // Quill beside another screen: just the column
        }
        let share = self.can_share(cx).then(|| RailItem::new(IconName::Users, folio_i18n::tr_static!("shell-chrome-share")));
        let talk = self.can_talk(cx).then(|| RailItem::new(IconName::MessageSquare, folio_i18n::tr_static!("cloud-talk-title")).dot(self.talk_news()));
        let mut tabs = vec![0, crate::side_screens::TAB_HISTORY];
        tabs.extend(share.is_some().then_some(crate::cloud::share::TAB_SHARE));
        tabs.extend(talk.is_some().then_some(crate::cloud::talk::TAB_TALK));
        let rail = PanelRail::new([
            RailItem::new(IconName::List, folio_i18n::tr_static!("shell-chrome-outline")),
            RailItem::new(IconName::History, folio_i18n::tr_static!("shell-chrome-history")),
        ].into_iter().chain(share).chain(talk))
        .active(tabs.iter().position(|t| open && !quill && *t == self.panel_tab))
        .on_select(move |ix, _, cx| me.update(cx, |this, cx| this.rail_select(tabs[ix], cx)));
        div().h_full().flex_none().flex().child(panel).child(rail).into_any_element()
    }

    /// A click on the rail: the open section closes the panel, any other opens it there.
    pub(crate) fn rail_select(&mut self, tab: usize, cx: &mut Context<Self>) {
        if self.panel.is_open() && self.panel_tab == tab {
            self.set_panel(false, cx);
            return;
        }
        if tab == crate::cloud::share::TAB_SHARE {
            // (one that is not in the cloud goes there first)
            self.cloud_share_open(cx);
            return;
        }
        if tab == crate::cloud::talk::TAB_TALK {
            self.talk_open(None, None, cx);
            return;
        }
        if !self.panel.is_open() {
            self.set_panel(true, cx);
        }
        self.set_panel_tab(tab, cx);
    }

    /// What the side panel and its rail take from the right edge: what floats at the bottom right stays left of it.
    pub(crate) fn side_inset(&self, cx: &gpui::App) -> f32 {
        let t = tokens(cx);
        let column = if self.panel.is_open() && self.side_panel_shown() { f32::from(t.side_panel) } else { 0. };
        let rail = if self.page_chrome() { f32::from(t.panel_rail_width) } else { 0. };
        if self.zen.is_some() || t.phone.is_some() { 0. } else { column + rail }
    }

    fn render_panel_column(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let quill_tab = crate::quill::TAB_QUILL;
        let title = match self.panel_tab {
            crate::side_screens::TAB_HISTORY => folio_i18n::tr_static!("shell-chrome-history"),
            crate::cloud::share::TAB_SHARE => folio_i18n::tr_static!("shell-chrome-share"),
            crate::cloud::talk::TAB_TALK => folio_i18n::tr_static!("cloud-talk-title"),
            crate::cloud::publish::TAB_PUBLISH => folio_i18n::tr_static!("cloud-pub-go"),
            _ => folio_i18n::tr_static!("shell-chrome-outline"),
        };
        let header = PanelHeader::new(title).on_close(cx.listener(|this, _, _, cx| this.set_panel(false, cx)));
        if self.panel_tab == quill_tab {
            // Quill brings its own bar (model, memory, conversations, full screen).
            let body = if self.panel.mounted() {
                folio_ui::motion::fade_in(div().size_full().flex().flex_col().child(self.quill.panel.clone()), folio_ui::motion::replay_id("panel-tab-quill", self.panel_tab_epoch), t).into_any_element()
            } else {
                div().into_any_element()
            };
            return crate::quill::panel_column(self.panel.is_open(), body, cx);
        }
        let mut panel = SidePanel::new().animate_width("side-panel-slide", self.panel.is_open()).header(header);
        if self.panel.mounted() && self.panel_tab == crate::side_screens::TAB_HISTORY {
            let body = div().w_full().child(self.history.clone());
            panel = panel.child(folio_ui::motion::fade_in(body, folio_ui::motion::replay_id("panel-tab-history", self.panel_tab_epoch), t));
        } else if let (true, Some(body)) = (self.panel.mounted() && self.panel_tab == crate::cloud::share::TAB_SHARE, self.share_panel()) {
            panel = panel.child(folio_ui::motion::fade_in(div().w_full().child(body), folio_ui::motion::replay_id("panel-tab-share", self.panel_tab_epoch), t));
        } else if let (true, Some(body)) = (self.panel.mounted() && self.panel_tab == crate::cloud::talk::TAB_TALK, self.talk_panel()) {
            let (scroll, foot) = (body.read(cx).scroll.clone(), body.read(cx).foot(body.clone(), t, cx));
            panel = panel.id("side-panel-talk").track_scroll(&scroll).child(folio_ui::motion::fade_in(div().w_full().child(body), folio_ui::motion::replay_id("panel-tab-talk", self.panel_tab_epoch), t));
            if let Some(f) = foot {
                panel = panel.footer(f);
            }
        } else if let (true, Some(body)) = (self.panel.mounted() && self.panel_tab == crate::cloud::publish::TAB_PUBLISH, self.publish_panel()) {
            panel = panel.child(folio_ui::motion::fade_in(div().w_full().child(body), folio_ui::motion::replay_id("panel-tab-publish", self.panel_tab_epoch), t));
        } else if self.panel.mounted() {
            panel = panel.footer(self.render_links_foot(t, cx));
            let page = self.page.read(cx);
            let outline = page.outline();
            if outline.is_empty() {
                panel = panel.child(
                    div()
                        .text_size(t.text_sm)
                        .line_height(gpui::relative(t.line_relaxed))
                        .text_color(t.text_faint)
                        .child(folio_i18n::tr_static!("shell-chrome-this-page-has-no-headings-yet-start-a-bl")),
                );
            } else {
                let items: Vec<OutlineItem> = outline
                    .iter()
                    .take(OUTLINE_MAX)
                    .enumerate()
                    .map(|(i, h)| {
                        let title = if h.title.is_empty() { folio_i18n::tr_static!("common-untitled").to_string() } else { h.title.clone() };
                        let id = h.block_id.clone();
                        OutlineItem::new(title, h.level as usize).current(self.current_heading == Some(i)).on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.page.update(cx, |p, cx| {
                                    p.scroll_to_block_id(&id);
                                    cx.notify();
                                });
                            }),
                        )
                    })
                    .collect();
                panel = panel.child(OutlineList::new(items));
                if outline.len() > OUTLINE_MAX {
                    panel = panel.child(
                        div()
                            .text_size(t.text_xs)
                            .text_color(t.text_faint)
                            .child(folio_i18n::tr!("shell-chrome-more-headings", count = outline.len() - OUTLINE_MAX)),
                    );
                }
            }
        }
        panel.into_any_element()
    }

    // -- menus -----------------------------------------------------------------------------------------

    fn render_menu(&self, t: &Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        let kind = self.menu_kind.clone()?;
        let this = cx.entity();
        let menu = match kind {
            MenuKind::Notebooks => {
                let data = self.data_dir_for_menu();
                let mut menu = Menu::new().entry(MenuLabel::new(folio_i18n::tr_static!("shell-chrome-notebooks"))).width(t.menu_width);
                for nb in data.map(|d| notebooks::list(&d)).unwrap_or_default() {
                    let current = self.notebook_id.as_deref() == Some(nb.id.as_str());
                    let id = nb.id.clone();
                    menu = menu.entry(
                        MenuItem::new(nb.name.clone())
                            .id(SharedString::from(format!("nb-{}", nb.id)))
                            .icon(if crate::keys::is_encrypted(&nb.db) { IconName::Lock } else { IconName::BookOpen })
                            .checked(current)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.close_menu(cx);
                                this.switch_notebook(&id, cx);
                            })),
                    );
                }
                menu = menu.entry(MenuSeparator).entry(MenuItem::new(folio_i18n::tr_static!("shell-chrome-new-notebook")).icon(IconName::Plus).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.close_menu(cx);
                        this.show_onboarding(false, cx);
                    },
                )));
                // Only to choose: what is done with them is in their tab.
                if self.db.is_some() {
                    menu = menu.entry(MenuItem::new(folio_i18n::tr_static!("shell-notebooks-manage")).icon(IconName::BookOpen).on_click(cx.listener(|this, _, _, cx| {
                        this.close_menu(cx);
                        this.show_notebooks(cx);
                    })));
                }
                menu
            }
            MenuKind::NotebookRow { local, cloud } => self.notebook_row_menu(local, cloud, cx),
            MenuKind::NotebookImport => self.notebook_import_menu(cx),
            MenuKind::Template(id) => self.template_menu(id, cx),
            MenuKind::Music(m) => self.music_menu(&m, cx),
            MenuKind::Tree(page_id) => {
                let folder = self.rows.iter().find(|r| r.id == page_id).is_some_and(|r| r.folder);
                let id = move || page_id.clone();
                let mut menu = Menu::new().width(t.menu_width);
                if folder {
                    let (a, b) = (id(), id());
                    menu = menu
                        .entry(MenuItem::new(folio_i18n::tr_static!("shell-chrome-new-page-inside")).icon(IconName::Plus).on_click(cx.listener(move |this, _, _, cx| {
                            this.close_menu(cx);
                            this.new_page(Some(a.clone()), Dest::Current, cx);
                        })))
                        .entry(MenuItem::new(folio_i18n::tr_static!("shell-chrome-new-folder")).icon(IconName::Folder).on_click(cx.listener(move |this, _, _, cx| {
                            this.close_menu(cx);
                            this.new_folder(Some(b.clone()), cx);
                        })));
                } else {
                    let (a, b, c, l) = (id(), id(), id(), id());
                    menu = menu
                        .entry(MenuItem::new(folio_i18n::tr_static!("common-open")).icon(IconName::FileText).on_click(cx.listener(move |this, _, _, cx| {
                            this.close_menu(cx);
                            this.go_to(&a, Dest::Current, None, false, cx);
                        })))
                        .entry(MenuItem::new(folio_i18n::tr_static!("shell-chrome-open-in-new-tab")).icon(IconName::ExternalLink).on_click(cx.listener(move |this, _, _, cx| {
                            this.close_menu(cx);
                            this.go_to(&b, Dest::NewTab, None, false, cx);
                        })))
                        .entry(MenuItem::new(folio_i18n::tr_static!("common-copy-link")).icon(IconName::Link).on_click(cx.listener(move |this, _, _, cx| {
                            this.close_menu(cx);
                            this.copy_page_link(&l, cx);
                        })))
                        .entry(MenuItem::new(folio_i18n::tr_static!("shell-chrome-new-subpage")).icon(IconName::Plus).on_click(cx.listener(move |this, _, _, cx| {
                            this.close_menu(cx);
                            this.new_page(Some(c.clone()), Dest::Current, cx);
                        })));
                }
                let dup = id();
                let (r, i, m, f, e, d, u, k) = (id(), id(), id(), id(), id(), id(), id(), id());
                let s = id();
                let starred = crate::notebook_prefs::favorites().contains(&s);
                let label = if starred { folio_i18n::tr_static!("shell-chrome-favorite-off") } else { folio_i18n::tr_static!("shell-chrome-favorite-on") };
                menu = menu.entry(MenuItem::new(label).icon(IconName::Star).on_click(cx.listener(move |this, _, _, cx| {
                    this.close_menu(cx);
                    this.toggle_favorite(&s, cx);
                })));
                menu = menu.entry(MenuItem::new(folio_i18n::tr_static!("tpl-from")).icon(IconName::LayoutGrid).on_click(cx.listener(move |this, _, _, cx| {
                    this.close_menu(cx);
                    this.show_templates(Some(u.clone()), cx);
                })));
                menu = menu
                    .entry(MenuSeparator)
                    .entry(MenuItem::new(folio_i18n::tr_static!("common-rename")).icon(IconName::Pencil).on_click(cx.listener(move |this, _, window, cx| {
                        this.close_menu(cx);
                        this.start_rename(&r, window, cx);
                    })));
                menu = menu.entry(MenuItem::new(folio_i18n::tr_static!("shell-chrome-change-icon")).icon(IconName::Smile).on_click(cx.listener(move |this, _, window, cx| {
                    this.close_menu(cx);
                    this.tree_change_icon(&i, window, cx);
                })));
                menu = menu
                    .entry(MenuItem::new(folio_i18n::tr_static!("shell-chrome-move-to")).icon(IconName::ArrowRight).on_click(cx.listener(move |this, _, window, cx| {
                        this.close_menu(cx);
                        this.open_move_dialog(&m, window, cx);
                    })))
                    .entry(
                        MenuItem::new(if folder { folio_i18n::tr_static!("shell-chrome-turn-into-page") } else { folio_i18n::tr_static!("shell-chrome-turn-into-folder") })
                            .icon(if folder { IconName::FileText } else { IconName::Folder })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.close_menu(cx);
                                this.set_folder(&f, !folder, cx);
                            })),
                    )
                    .entry(MenuItem::new(folio_i18n::tr_static!("common-duplicate")).icon(IconName::Copy).on_click(cx.listener(move |this, _, _, cx| {
                        this.close_menu(cx);
                        this.duplicate_page(&dup, cx);
                    })))
                    .entry(MenuItem::new(folio_i18n::tr_static!("tpl-save")).icon(IconName::LayoutGrid).on_click(cx.listener(move |this, _, _, cx| {
                        this.close_menu(cx);
                        this.tpl_save_page(&k, cx);
                    })))
                    .entry(MenuItem::new(folio_i18n::tr_static!("shell-chrome-export")).icon(IconName::Upload).on_click(cx.listener(move |this, _, _, cx| {
                        this.close_menu(cx);
                        this.open_export(Some(&e), cx);
                    })))
                    .entry(MenuSeparator)
                    .entry(MenuItem::new(folio_i18n::tr_static!("shell-chrome-move-to-trash")).icon(IconName::Trash2).danger(true).on_click(cx.listener(
                        move |this, _, window, cx| {
                            this.close_menu(cx);
                            if let Some(ix) = this.rows.iter().position(|r| r.id == d) {
                                this.ask_trash(ix, window, cx);
                            }
                        },
                    )));
                menu
            }
            MenuKind::TreeNew => Menu::new()
                .width(t.menu_width)
                .entry(MenuItem::new(folio_i18n::tr_static!("shell-chrome-new-page")).icon(IconName::FileText).shortcut(crate::keymap::text("new-page")).on_click(cx.listener(|this, _, _, cx| {
                    this.close_menu(cx);
                    this.new_page(None, Dest::NewTab, cx);
                })))
                .entry(MenuItem::new(folio_i18n::tr_static!("tpl-from")).icon(IconName::LayoutGrid).on_click(cx.listener(|this, _, _, cx| {
                    this.close_menu(cx);
                    this.show_templates(None, cx);
                })))
                .entry(MenuItem::new(folio_i18n::tr_static!("shell-chrome-new-task")).icon(IconName::CircleCheck).shortcut(crate::keymap::text("task")).on_click(cx.listener(|this, _, window, cx| {
                    this.close_menu(cx);
                    this.quick_task_action(window, cx);
                })))
                .entry(MenuItem::new(folio_i18n::tr_static!("shell-chrome-new-folder")).icon(IconName::Folder).on_click(cx.listener(|this, _, _, cx| {
                    this.close_menu(cx);
                    this.new_folder(None, cx);
                })))
                .entry(MenuSeparator)
                .entry(MenuItem::new(folio_i18n::tr_static!("shell-chrome-new-section")).icon(IconName::Layers).on_click(cx.listener(|this, _, _, cx| {
                    this.close_menu(cx);
                    this.new_section(cx);
                }))),
            MenuKind::Section(section_id) => {
                let Some(ix) = self.rows.iter().position(|r| r.id == section_id) else { return None };
                let open = self.row_expanded(ix);
                let secs = self.section_rows();
                let pos = secs.iter().position(|&r| r == ix).unwrap_or(0);
                let id = move || section_id.clone();
                let (r, i, f, o, u, d, e, n, x) = (id(), id(), id(), id(), id(), id(), id(), id(), id());
                Menu::new()
                    .width(t.menu_width)
                    .entry(MenuItem::new(folio_i18n::tr_static!("common-rename")).icon(IconName::Pencil).on_click(cx.listener(move |this, _, window, cx| {
                        this.close_menu(cx);
                        this.start_rename(&r, window, cx);
                    })))
                    .entry(MenuItem::new(folio_i18n::tr_static!("shell-chrome-change-icon")).icon(IconName::Smile).on_click(cx.listener(move |this, _, window, cx| {
                        this.close_menu(cx);
                        this.open_row_icon_pop(&i, window, cx);
                    })))
                    .entry(MenuItem::new(if open { folio_i18n::tr_static!("shell-chrome-collapse") } else { folio_i18n::tr_static!("shell-chrome-expand") }).icon(if open { IconName::ChevronDown } else { IconName::ChevronRight }).on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.close_menu(cx);
                            if let Some(ix) = this.rows.iter().position(|r| r.id == f) {
                                this.toggle_row(ix, cx);
                            }
                        },
                    )))
                    .entry(MenuItem::new(folio_i18n::tr_static!("shell-chrome-collapse-others")).icon(IconName::Minimize2).disabled(secs.len() < 2).on_click(cx.listener(move |this, _, _, cx| {
                        this.close_menu(cx);
                        this.fold_other_sections(&o, cx);
                    })))
                    .entry(MenuSeparator)
                    .entry(MenuItem::new(folio_i18n::tr_static!("shell-chrome-move-up")).icon(IconName::ArrowUp).shortcut(crate::wording::shortcut("o arrastra")).disabled(pos == 0).on_click(cx.listener(move |this, _, _, cx| {
                        this.close_menu(cx);
                        this.step_section(&u, -1, cx);
                    })))
                    .entry(MenuItem::new(folio_i18n::tr_static!("shell-chrome-move-down")).icon(IconName::ArrowDown).disabled(pos + 1 >= secs.len()).on_click(cx.listener(move |this, _, _, cx| {
                        this.close_menu(cx);
                        this.step_section(&d, 1, cx);
                    })))
                    .entry(MenuSeparator)
                    .entry(MenuItem::new(folio_i18n::tr_static!("shell-chrome-export-section")).icon(IconName::Upload).on_click(cx.listener(move |this, _, _, cx| {
                        this.close_menu(cx);
                        this.open_export(Some(&e), cx);
                    })))
                    .entry(MenuItem::new(folio_i18n::tr_static!("shell-chrome-move-to-a-new-notebook")).icon(IconName::BookOpen).on_click(cx.listener(move |this, _, _, cx| {
                        this.close_menu(cx);
                        this.open_section_to_notebook(&n, cx);
                    })))
                    .entry(MenuSeparator)
                    .entry(MenuItem::new(folio_i18n::tr_static!("shell-chrome-delete-section")).icon(IconName::Trash2).danger(true).on_click(cx.listener(move |this, _, window, cx| {
                        this.close_menu(cx);
                        if let Some(ix) = this.rows.iter().position(|r| r.id == x) {
                            this.ask_trash(ix, window, cx);
                        }
                    })))
            }
            MenuKind::PageMore => {
                let (can_undo, can_redo, locked) = {
                    let p = self.page.read(cx);
                    (p.can_undo(), p.can_redo(), p.is_locked())
                };
                let publish = (self.can_share(cx) && !self.page.read(cx).is_reader()).then(|| {
                    MenuItem::new(folio_i18n::tr_static!("cloud-pub-menu")).icon(IconName::Globe).on_click(cx.listener(|this, _, _, cx| {
                        this.close_menu(cx);
                        this.publish_page_open(cx);
                    }))
                });
                let section = |label: &'static str, icon: IconName, tab: usize, cx: &mut Context<Self>| {
                    MenuItem::new(label).icon(icon).checked(self.panel.is_open() && self.panel_tab == tab).on_click(cx.listener(move |this, _, _, cx| {
                        this.close_menu(cx);
                        this.rail_select(tab, cx);
                    }))
                };
                let talk = self.can_talk(cx);
                Menu::new()
                    .width(t.menu_width)
                    .entry(MenuItem::new(folio_i18n::tr_static!("common-undo")).icon(IconName::Undo2).shortcut(crate::wording::shortcut("Mod+Z")).disabled(!can_undo).on_click(cx.listener(|this, _, window, cx| {
                        this.close_menu(cx);
                        this.page.update(cx, |p, cx| p.run_undo(window, cx));
                    })))
                    .entry(MenuItem::new(folio_i18n::tr_static!("common-redo")).icon(IconName::Redo2).shortcut(crate::wording::shortcut("Mod+Mayús+Z")).disabled(!can_redo).on_click(cx.listener(|this, _, window, cx| {
                        this.close_menu(cx);
                        this.page.update(cx, |p, cx| p.run_redo(window, cx));
                    })))
                    .entry(MenuSeparator)
                    .entry(section(folio_i18n::tr_static!("shell-chrome-outline"), IconName::List, 0, cx))
                    .entry(section(folio_i18n::tr_static!("shell-chrome-history"), IconName::History, crate::side_screens::TAB_HISTORY, cx))
                    .map(|m| if talk { m.entry(section(folio_i18n::tr_static!("cloud-talk-title"), IconName::MessageSquare, crate::cloud::talk::TAB_TALK, cx)) } else { m })
                    .entry(MenuItem::new(folio_i18n::tr_static!("shell-search-graph-view")).icon(IconName::GitBranch).on_click(cx.listener(|this, _, _, cx| {
                        this.close_menu(cx);
                        this.open_graph(cx);
                    })))
                    .entry(MenuSeparator)
                    .map(|m| match publish {
                        Some(p) => m.entry(p),
                        None => m,
                    })
                    .entry(MenuItem::new(if locked { folio_i18n::tr_static!("shell-chrome-unlock-page") } else { folio_i18n::tr_static!("shell-chrome-lock-page") }).icon(IconName::Lock).on_click(cx.listener(move |this, _, _, cx| {
                        this.close_menu(cx);
                        this.page.update(cx, |p, cx| p.set_locked(!locked, cx));
                    })))
                    .entry(MenuItem::new(folio_i18n::tr_static!("tpl-save")).icon(IconName::LayoutGrid).on_click(cx.listener(|this, _, _, cx| {
                        this.close_menu(cx);
                        if let Some(id) = this.current_page_id().map(str::to_string) {
                            this.tpl_save_page(&id, cx);
                        }
                    })))
                    .entry(MenuItem::new(folio_i18n::tr_static!("shell-chrome-zen-mode")).icon(IconName::Maximize2).shortcut(crate::keymap::text("zen")).checked(self.zen.is_some()).on_click(cx.listener(|this, _, window, cx| {
                        this.close_menu(cx);
                        this.zen_toggle(window, cx);
                    })))
            }
            MenuKind::BlockType => {
                let current = self.menu_block.and_then(|_| self.page.read(cx).editing_block()).map(|(_, k)| k);
                let mut menu = Menu::new().width(t.menu_width);
                for (choice, label, icon) in block_menu() {
                    let checked = current.as_ref().is_some_and(|k| k.same_family(&choice.kind()));
                    menu = menu.entry(MenuItem::new(label).icon(icon).checked(checked).on_click(cx.listener(
                        move |this, _, window, cx| {
                            this.close_menu(cx);
                            if let Some(uid) = this.menu_block {
                                this.page.update(cx, |p, cx| p.set_block_kind(uid, choice, window, cx));
                            }
                        },
                    )));
                }
                menu
            }
        };
        let dismiss = move |_: &mut Window, cx: &mut gpui::App| {
            this.update(cx, |s, cx| s.close_menu(cx));
        };
        floating_presence(self.menu_at, menu, &self.menu, dismiss, cx)
    }

    fn render_trash_dialog(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.trash_dialog.mounted() {
            return None;
        }
        let title = self.trash_target.as_ref().map(|(_, t)| t.clone()).unwrap_or_default();
        let target = self.trash_target.as_ref().and_then(|(id, _)| self.rows.iter().position(|r| &r.id == id));
        let full_folder = self.trash_target_is_full_folder();
        let dialog = if let (Some(fate), Some(ix)) = (self.tree_ui.section_fate.clone(), target) {
            self.render_section_delete(ix, fate, &title, cx)
        } else if full_folder {
            // A folder that holds pages: keep them (one level up) or send everything to the trash.
            let t = tokens(cx).clone();
            let option = |id: &'static str, icon: IconName, label: &'static str, detail: &'static str| {
                ListRow::new(label).id(id).icon(icon).secondary(detail)
            };
            Dialog::new(folio_i18n::tr!("shell-chrome-delete-folder-title", title = title.to_string()))
                .subtitle(folio_i18n::tr_static!("shell-chrome-the-folder-has-pages-in-it-choose-what-t"))
                .icon(IconName::Folder, false)
                .layer(true)
                .leaving(!self.trash_dialog.is_open())
                .epoch(self.trash_dialog.epoch())
                .beside()
                .on_backdrop_click(cx.listener(|this, _, window, cx| this.cancel_trash(window, cx)))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(t.space_1)
                        .child(
                            option("trash-dissolve", IconName::FolderOpen, folio_i18n::tr_static!("shell-chrome-delete-only-the-folder-its-contents-move"), folio_i18n::tr_static!("shell-chrome-the-pages-stay-where-the-folder-was"))
                                .on_click(cx.listener(|this, _, window, cx| this.dissolve_target_folder(window, cx))),
                        )
                        .child(
                            option("trash-all", IconName::Trash2, folio_i18n::tr_static!("shell-chrome-move-the-folder-and-its-contents-to-tras"), folio_i18n::tr_static!("shell-chrome-you-can-recover-them-from-trash"))
                                .icon_color(t.danger)
                                .on_click(cx.listener(|this, _, window, cx| this.do_trash(window, cx))),
                        ),
                )
                .action(DialogButton::new(folio_i18n::tr_static!("common-cancel")).on_click(cx.listener(|this, _, window, cx| this.cancel_trash(window, cx))))
                .into_any_element()
        } else {
            return None;
        };
        Some(
            // Fills the window (the dialog's backdrop is sized to its parent), without taking a flex slot.
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .key_context(CONFIRM_CONTEXT)
                .track_focus(&self.confirm_focus)
                .on_action(cx.listener(|this, _: &ConfirmTrash, window, cx| {
                    // With a choice to make, Enter does not pick one.
                    if !this.trash_target_is_full_folder() {
                        this.do_trash(window, cx);
                    }
                }))
                .on_action(cx.listener(|this, _: &CancelTrash, window, cx| this.cancel_trash(window, cx)))
                .child(dialog)
                .into_any_element(),
        )
    }

    /// «Borrar sección…»: where its pages go (each other section, out of sections when it is the last one,
    /// or the trash), then «Borrar sección».
    fn render_section_delete(&self, ix: usize, fate: crate::tree_ui::SectionFate, title: &SharedString, cx: &mut Context<Self>) -> AnyElement {
        use crate::tree_ui::SectionFate;
        let t = tokens(cx).clone();
        let id = self.rows[ix].id.clone();
        let pages = self.section_pages(ix).len();
        let mut choices: Vec<(SectionFate, SharedString, SharedString, IconName)> = Vec::new();
        if pages > 0 {
            for r in self.other_sections(&id) {
                let row = &self.rows[r];
                let name = folio_core::icon::named(row.emoji.as_deref(), &row.display_title());
                choices.push((SectionFate::To(row.id.clone()), folio_i18n::tr!("shell-chrome-move-them-to", name = name).into(), folio_i18n::tr_static!("shell-chrome-they-go-to-the-end-of-that-section").into(), IconName::ArrowRight));
            }
            if choices.is_empty() {
                choices.push((SectionFate::Loose, folio_i18n::tr_static!("shell-chrome-leave-them-loose").into(), folio_i18n::tr_static!("shell-chrome-the-notebook-goes-back-to-having-no-sect").into(), IconName::FileText));
            }
        }
        choices.push((
            SectionFate::Trash,
            if pages > 0 { folio_i18n::tr_static!("shell-chrome-send-them-to-trash").into() } else { folio_i18n::tr_static!("shell-chrome-send-the-section-to-trash").into() },
            folio_i18n::tr_static!("shell-chrome-you-can-recover-them-from-trash").into(),
            IconName::Trash2,
        ));
        let list = choices.into_iter().enumerate().map(|(n, (f, label, detail, icon))| {
            let on = f == fate;
            let danger = f == SectionFate::Trash;
            let mut row = ListRow::new(label).id(SharedString::from(format!("section-fate-{n}"))).icon(icon).secondary(detail).selected(on).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.tree_ui.section_fate = Some(f.clone());
                    cx.notify();
                },
            ));
            if danger {
                row = row.icon_color(t.danger);
            }
            row
        });
        let subtitle = match pages {
            0 => folio_i18n::tr!("shell-chrome-it-has-no-pages"),
            n => folio_i18n::tr!("shell-chrome-section-pages", count = n),
        };
        Dialog::new(folio_i18n::tr!("shell-chrome-delete-title", title = title.to_string()))
            .subtitle(subtitle)
            .icon(IconName::Layers, false)
            .layer(true)
            .leaving(!self.trash_dialog.is_open())
            .epoch(self.trash_dialog.epoch())
            .beside()
            .on_backdrop_click(cx.listener(|this, _, window, cx| this.cancel_trash(window, cx)))
            .child(div().id("section-fates").max_h(px(260.)).overflow_y_scroll().flex().flex_col().gap(t.space_1).children(list))
            .action(DialogButton::new(folio_i18n::tr_static!("common-cancel")).on_click(cx.listener(|this, _, window, cx| this.cancel_trash(window, cx))))
            .action(
                DialogButton::new(folio_i18n::tr_static!("shell-chrome-delete-section-button"))
                    .kind(folio_ui::overlays::DialogButtonKind::Danger)
                    .on_click(cx.listener(|this, _, window, cx| this.do_trash(window, cx))),
            )
            .into_any_element()
    }

    /// Modo zen's way out, top right: it shows while the mouse moves and fades once it is still.
    fn render_zen_exit(&self, t: &Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.zen.as_ref()?;
        let shown = self.zen_exit_shown();
        let button = div()
            .id("zen-exit")
            .on_hover(cx.listener(|this, hover: &bool, _, cx| {
                this.zen_hover = *hover;
                if !*hover {
                    this.zen_mouse_moved(cx);
                }
            }))
            .child(
                Button::new("zen-exit-button", folio_i18n::tr_static!("shell-chrome-exit-zen-mode"))
                    .ghost()
                    .sm()
                    .icon(IconName::Minimize2)
                    .tooltip(folio_i18n::tr!("shell-chrome-exit-zen-mode-f11", shortcut = crate::keymap::text("zen")))
                    .on_click(cx.listener(|this, _, window, cx| this.zen_leave(window, cx))),
            );
        let layer = div().absolute().top(t.space_3).right(t.space_4).child(button);
        Some(folio_ui::motion::tween_bool(layer, "zen-exit-fade", t, shown, if shown { t.motion_base } else { t.motion_slower }, 0., |d, v| d.opacity(v.clamp(0., 1.))).into_any_element())
    }

    /// Development shortcuts (debug builds only): Ctrl+Alt+T look, F title font, A accent, M reduced motion.
    fn debug_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let m = ev.keystroke.modifiers;
        if !(m.control && m.alt) {
            return;
        }
        match ev.keystroke.key.as_str() {
            "t" => {
                let dark = tokens(cx).appearance == Appearance::Dark;
                self.update_settings(
                    window,
                    |s| s.appearance = if dark { AppearancePref::Light } else { AppearancePref::Dark },
                    cx,
                );
            }
            "f" => self.update_settings(
                window,
                |s| s.title_font = if s.title_font == TitleFont::Serif { TitleFont::Sans } else { TitleFont::Serif },
                cx,
            ),
            "a" => self.update_settings(
                window,
                |s| {
                    let i = Accent::ALL.iter().position(|a| *a == s.accent).unwrap_or(0);
                    s.accent = Accent::ALL[(i + 1) % Accent::ALL.len()];
                },
                cx,
            ),
            "m" => self.update_settings(window, |s| s.reduce_motion = !s.reduce_motion, cx),
            _ => {}
        }
    }
}

impl Render for FolioApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.perf.borrow_mut().begin_frame();
        crate::canvas_cards::clear_drop_zones();
        crate::page_ext::clear_page_zones();
        let perf = self.perf.clone();
        crate::phone::follow(window, cx);
        crate::attach::set_synced(self.cloud.read(cx).syncs_open());
        let t = tokens(cx).clone();
        self.cloud_here(cx);
        self.talk_follow(cx);
        // Nothing has had the keys yet (Folio just opened on Inicio): the shortcuts work from the start.
        if window.focused(cx).is_none() {
            window.focus(&self.keys_focus, cx);
        }
        let phone = t.phone.is_some();
        #[cfg(target_arch = "wasm32")]
        if self.sec.onboarding.is_none() {
            crate::web::bars(t.bg_chrome, t.bg_chrome);
        }
        // Below this width the side panel folds away by itself.
        let narrow = window.viewport_size().width < t.sidebar + t.side_panel + t.content_max_width * 0.7;
        self.follow_window_width(narrow, cx);
        if !self.search_presence.mounted() {
            self.search = None;
        }

        self.zen_follow(window, cx);
        // Modo zen: everything but the page folds away (0 shown, 1 gone).
        let z = folio_ui::motion::glided_bool("zen", &t, self.zen.is_some(), t.motion_slow, 0., window, cx).clamp(0., 1.);
        let gone = self.zen.is_some() && z >= 0.999;
        let fold = |el: AnyElement, wide: Option<Pixels>, high: Option<Pixels>| -> Option<AnyElement> {
            if gone {
                return None;
            }
            if z <= 0. {
                return Some(el);
            }
            let mut d = div().flex_none().overflow_hidden().opacity(1. - z);
            if let Some(w) = wide {
                d = d.h_full().w(w * (1. - z)).child(div().h_full().w(w).child(el));
            } else if let Some(h) = high {
                d = d.w_full().max_h(h * (1. - z)).child(el);
            }
            Some(d.into_any_element())
        };

        self.tree_frame(window, cx);
        let sidebar = self.render_sidebar(&t, window, cx);
        let sidebar = if phone { Some(sidebar) } else { fold(sidebar, Some(t.sidebar), None) };
        let mut main = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(t.bg_content);
        let tabs = self.render_tabs(cx, &t);
        let title = self.render_title_row(tabs, &t, window, cx);
        let title = fold(title, None, Some(t.tab_strip_height));
        let view = window.viewport_size() - crate::window_frame::taken(window);
        let area = if phone {
            let covered = Self::phone_insets(window);
            gpui::size(view.width, view.height - covered.top - covered.bottom)
        } else {
            gpui::size(view.width - t.sidebar, view.height - t.tab_strip_height - t.status_bar_height)
        };
        main = match self.render_screen(area, cx) {
            Some(screen) => main.child(screen),
            None => match self.render_open_error(cx) {
                // The notebook could not be opened: say why and offer a way out (a backup, another notebook).
                Some(e) => main.child(e),
                None if phone => main.child(self.page.clone()),
                None => {
                    let top = if crate::prefs::FormatBar::current(cx).top() { self.render_toolbar(cx) } else { self.render_path(&t, cx) };
                    main.children(fold(top, None, Some(t.toolbar_height + px(1.)))).child(self.page.clone())
                }
            },
        };
        let status = self.render_status(&t, cx);
        let (main, status) = if phone { (main, Some(status)) } else { (main.children(fold(status, None, Some(t.status_bar_height))), None) };
        // In a narrow window the column goes over the page instead of squeezing it.
        let panel = self.side_panel_shown().then(|| self.render_panel(&t, cx));
        let panel = panel.map(|p| {
            if narrow && !phone && self.panel.mounted() {
                let gutter = if self.page_chrome() { t.panel_rail_width } else { px(0.) };
                div().relative().h_full().flex_none().w(gutter).child(div().absolute().top_0().right_0().h_full().shadow(t.shadow_raised()).occlude().child(p)).into_any_element()
            } else {
                p
            }
        });
        let inset = {
            let column = if self.panel.is_open() { t.side_panel } else { px(0.) };
            column + if self.page_chrome() { t.panel_rail_width } else { px(0.) }
        };
        let panel = if phone { panel } else { panel.and_then(|p| fold(p, Some(inset), None)) };
        let (title, body) = if phone {
            let sidebar = sidebar.unwrap_or_else(|| div().into_any_element());
            let status = status.unwrap_or_else(|| div().into_any_element());
            (None, self.render_phone(main.w_full().into_any_element(), sidebar, panel, status, &t, window, cx))
        } else {
            let grips = self.render_side_grips(&t, if self.page_chrome() { t.panel_rail_width } else { px(0.) }, cx);
            (title, div().relative().flex_1().min_h_0().w_full().flex().flex_row().children(sidebar).child(main).children(panel).children(grips).into_any_element())
        };

        let mut root = div()
            .key_context(ROOT_CONTEXT)
            .on_action(cx.listener(|this, _: &NewPage, _, cx| this.new_page(None, Dest::NewTab, cx)))
            .on_action(cx.listener(|this, _: &crate::capture::QuickTask, window, cx| this.quick_task_action(window, cx)))
            .on_action(cx.listener(|this, _: &OpenSearch, window, cx| this.open_search(window, cx)))
            .on_action(cx.listener(|this, _: &CloseTab, _, cx| {
                if this.screens.main == MainView::Notebooks {
                    this.close_notebooks_tab(cx);
                } else if this.screens.main == MainView::Templates {
                    this.close_templates_tab(cx);
                } else if this.screens.main == MainView::Music {
                    this.close_music_tab(cx);
                } else if this.screens.main == MainView::Settings {
                    this.close_settings_tab(cx);
                } else if let Some(i) = this.tabs.active_index() {
                    this.close_tab(i, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &NextTab, _, cx| this.cycle_tab(1, cx)))
            .on_action(cx.listener(|this, _: &PrevTab, _, cx| this.cycle_tab(-1, cx)))
            .on_action(cx.listener(|this, _: &crate::app::ToggleQuill, _, cx| this.quill_toggle(cx)))
            .on_action(cx.listener(|this, _: &crate::meeting_card::OpenMeeting, _, cx| this.meet_open_current(cx)))
            .on_action(cx.listener(|this, _: &crate::meeting_card::RecordMeetingHere, _, cx| this.cal_meet_record_current(cx)))
            .on_action(cx.listener(|this, _: &crate::meetings_glue::AddMeetingBookmark, _, cx| this.meet_live_cmd(crate::meeting_page::LiveCmd::Bookmark(crate::meeting::BookmarkType::Important), cx)))
            .on_action(cx.listener(|this, a: &crate::lock::LockNow, _, cx| this.lock_action(a, cx)))
            .on_action(cx.listener(|this, a: &crate::lock::OpenSettings, _, cx| this.settings_action(a, cx)))
            // Any input counts as activity for the auto-lock timer.
            .capture_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                this.sec.touch();
                // Escape cancels a drag in the page tree.
                if ev.keystroke.key == "escape" && this.text_menu.update(cx, |m, cx| m.escape(cx)) {
                    cx.stop_propagation();
                } else if ev.keystroke.key == "escape" && this.quill.hub.read(cx).consent_presence.is_open() {
                    // Over everything else, and with no keyboard of its own.
                    this.quill.hub.update(cx, |h, cx| h.consent_answer(false, cx));
                    cx.stop_propagation();
                } else if ev.keystroke.key == "escape" && this.tree_ui.dragging() {
                    this.tree_drag_end(false, cx);
                    window.focus(&this.sidebar_focus, cx);
                    cx.stop_propagation();
                }
            }))
            // Escape nobody else used closes the flow in the right column, else Quill's small chat (its own composer handles it when focused).
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                if ev.keystroke.key == "escape" && this.escape_flow(window, cx) {
                    cx.stop_propagation();
                } else if ev.keystroke.key == "escape" && this.quill.hub.read(cx).corner_is_open() {
                    this.quill.hub.update(cx, |h, cx| h.close_corner(cx));
                    cx.stop_propagation();
                }
            }))
            .on_mouse_move(cx.listener(|this, _, _, cx| {
                this.sec.touch();
                this.zen_mouse_moved(cx);
            }))
            // Files let go where nothing takes them: say where they go.
            .on_drop(cx.listener(|this, _: &gpui::ExternalPaths, _, cx| this.toast_info(folio_i18n::tr_static!("shell-phone-drop-on-a-page"), cx)))
            .on_action(cx.listener(|this, _: &crate::app::ToggleZen, window, cx| this.zen_toggle(window, cx)))
            .on_action(cx.listener(|this, _: &crate::app::NavBack, window, cx| this.nav_step(-1, window, cx)))
            .on_action(cx.listener(|this, _: &crate::app::NavForward, window, cx| this.nav_step(1, window, cx)))
            // The mouse's side buttons, as in a browser.
            .on_mouse_down(gpui::MouseButton::Navigate(gpui::NavigationDirection::Back), cx.listener(|this, _, window, cx| this.nav_step(-1, window, cx)))
            .on_mouse_down(gpui::MouseButton::Navigate(gpui::NavigationDirection::Forward), cx.listener(|this, _, window, cx| this.nav_step(1, window, cx)))
            .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, _| this.sec.touch()))
            .on_scroll(cx.listener(|this, _, _, _| this.sec.touch()))
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(t.bg_window)
            .when_some(crate::window_frame::corner(window), |d, r| d.rounded_t(r))
            .text_color(t.text)
            .font_family(t.sans.clone())
            .text_size(t.text_md)
            // The title row over everything (`titlebar.rs`), then sidebar | main | side panel.
            .children(title)
            .child(body);
        root = crate::app_menu::bind(root, cx);
        if cfg!(debug_assertions) {
            root = root.on_key_down(cx.listener(Self::debug_key));
        }
        if let Some(exit) = self.render_zen_exit(&t, cx) {
            root = root.child(exit);
        }
        if let Some(menu) = self.render_menu(&t, cx) {
            root = root.child(menu);
        }
        if let Some(menu) = self.render_app_menu(cx) {
            root = root.child(menu);
        }
        if let Some(pop) = self.render_row_icon_pop(cx) {
            root = root.child(pop);
        }
        if let Some(dialog) = self.render_trash_dialog(cx) {
            root = root.child(dialog);
        }
        if let Some(search) = self.search.clone() {
            root = root.child(search);
        }
        if let Some((dlg, _)) = &self.tree_ui.move_dlg {
            root = root.child(dlg.clone());
        }
        if let Some(ghost) = self.render_tree_ghost(&t) {
            root = root.child(ghost);
        }
        root = root.children(self.render_side_drag(cx));
        self.register_window_hooks(window, cx);
        self.meet_window_hooks(window, cx);
        // The meeting cards from the calendar (`cal_meet.rs`) and the toasts share the bottom-right
        // corner, the cards above: at the top they covered the calendar's «+» and view switcher.
        // Quill's corner (quill/corner.rs) is under them: they stack over its button or its chat.
        let quill_h = if phone { crate::phone::TOOLS + f32::from(Self::phone_insets(window).bottom) } else { self.quill.hub.read(cx).look.corner_height(f32::from(t.status_bar_height)) };
        root = root.child(self.quill.corner.clone());
        let cards = self.cal_meet_overlay(cx);
        let toasts = self.render_toasts(false, cx);
        let week = self.first_week_card(cx);
        if cards.is_some() || toasts.is_some() || week.is_some() {
            // left of the side column and its rail
            let stack = div().absolute().right(px(self.side_inset(cx)) + t.space_4).flex().flex_col().items_end().gap(t.space_2).children(week).children(cards).children(toasts);
            root = root.child(folio_ui::motion::tween(stack, "corner-stack", &t, quill_h + 12., t.motion_base, 0., |d, y| d.bottom(px(y))));
        }
        let meet_overlays = self.meet_overlays(cx);
        if phone && self.meet.sheet.is_some() {
            folio_ui::overlays::mark_modal(window, cx);
        }
        for overlay in meet_overlays {
            root = root.child(overlay);
        }
        // The dialogs of «Integraciones» cover the whole window.
        if self.screens.main == MainView::Settings
            && let Some(i) = self.sec.integ.clone().filter(|_| self.sec.settings.is_some())
        {
            root = root.children(i.update(cx, |i, cx| i.overlays(cx)));
        }
        for overlay in self.security_overlays(cx) {
            root = root.child(overlay);
        }
        // Quill's sheets (set-up, consent, delete).
        root = root.child(self.quill.overlays.clone());
        // Questions of the local MCP server (quill/mcp_glue.rs): a client, a page to read, a change.
        root = root.child(self.quill.mcp_dialogs.clone());
        root = root.child(self.text_menu.clone());
        root = root.child(div().absolute().track_focus(&self.keys_focus));
        #[cfg(debug_assertions)]
        let root = root.children(crate::onb_scene::preview::overlay(window, cx));
        // Painted last: marks the end of the frame's CPU work.
        // (and tells Quill's mascots that a frame was drawn: one no longer painted stops its clock)
        let me = cx.entity().downgrade();
        let root = root.child(folio_ui::touch::layer(move |g, window, cx| {
            me.update(cx, |this, cx| this.touched(g, window, cx)).ok();
        }));
        let root = root.child(
            canvas(|_, _, _| (), move |_, _, window, cx| {
                perf.borrow_mut().end_frame();
                crate::quill::mascot::frame_drawn(window, cx);
            })
            .absolute()
            .size_0(),
        );
        // Linux with client-side decorations: Folio's frame around it all (`window_frame.rs`).
        crate::window_frame::wrap(root.into_any_element(), window)
    }
}

