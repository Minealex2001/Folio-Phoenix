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
const NAV: [(&str, IconName, MainView); 4] = [
    ("Inicio", IconName::House, MainView::Home),
    ("Tareas", IconName::CircleCheck, MainView::Tasks),
    ("Calendario", IconName::Calendar, MainView::Calendar),
    ("Reuniones", IconName::Video, MainView::Meetings),
];

/// The outline panel lists at most this many headings (a 10,000-block page has hundreds).
const OUTLINE_MAX: usize = 400;

/// Block types of the toolbar menu, in menu order.
const BLOCK_MENU: [(BlockChoice, &str, IconName); 8] = [
    (BlockChoice::Text, "Texto", IconName::Type),
    (BlockChoice::H1, "Título 1", IconName::Heading1),
    (BlockChoice::H2, "Título 2", IconName::Heading2),
    (BlockChoice::H3, "Título 3", IconName::Heading3),
    (BlockChoice::Bullet, "Lista", IconName::List),
    (BlockChoice::Numbered, "Lista numerada", IconName::ListOrdered),
    (BlockChoice::Todo, "Casilla", IconName::SquareCheck),
    (BlockChoice::Quote, "Cita", IconName::Quote),
];

fn sub(id: &ElementId, name: &'static str) -> ElementId {
    ElementId::from((id.clone(), SharedString::from(name)))
}

impl FolioApp {
    // -- sidebar ---------------------------------------------------------------------------

    fn render_sidebar(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let mut nav = SidebarNav::new("nav", crate::prefs::nav_layout(cx)).active(NAV.iter().position(|(.., v)| *v == self.screens.main));
        for (label, icon, target) in NAV {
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
        let footer = SidebarFooter::new(self.trash_count)
            .in_trash(self.screens.main == MainView::Trash)
            .on_trash(cx.listener(|this, _, window, cx| this.open_trash(window, cx)))
            .on_settings(cx.listener(|this, _, _, cx| this.open_settings(cx)));
        let shell = SidebarShell::new()
            .header(NotebookSwitcher::new("notebook", name).encrypted(self.current_is_encrypted()).on_click(cx.listener(|this, ev: &ClickEvent, _, cx| {
                let at = point(ev.position().x - px(24.), ev.position().y + px(16.));
                this.open_menu(MenuKind::Notebooks, at, cx);
            })))
            .header(SearchButton::new("search", "Buscar o crear…").hint(crate::wording::shortcut("Mod+K")).on_click(cx.listener(
                |this, _, window, cx| this.open_search(window, cx),
            )))
            .header(nav)
            .header(SectionHeader::new("Notas").action(
                "new-space",
                cx.listener(|this, ev: &ClickEvent, _, cx| {
                    let at = point(ev.position().x - px(8.), ev.position().y + px(12.));
                    this.open_menu(MenuKind::TreeNew, at, cx);
                }),
            ))
            .virtual_body(tree)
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
                        let held = ev.pressed_button == Some(gpui::MouseButton::Left);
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
            (Some(e), _) => div().flex_none().text_size(t.text_sm).child(e.clone()).into_any_element(),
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
            .max_w(t.sidebar_width - t.space_6)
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
                    .child(div().min_w_0().truncate().child("Sin páginas. Arrastra una aquí o pulsa +."));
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
                .child("Nueva sección")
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
            .child(IconButton::new(sub(&eid, "more"), IconName::Ellipsis).sm().tooltip("Más").on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                cx.stop_propagation();
                this.open_menu(MenuKind::Section(more_id.clone()), point(ev.position().x - px(8.), ev.position().y + px(12.)), cx);
            })))
            .child(IconButton::new(sub(&eid, "add"), IconName::Plus).sm().tooltip(format!("Nueva página en {}", row.display_title())).on_click(cx.listener(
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
                    .tooltip(if folder { "Nueva página dentro" } else { "Nueva subpágina" })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.new_page(Some(add_id.clone()), Dest::Current, cx);
                    })),
            )
            .child(
                IconButton::new(sub(&eid, "trash"), IconName::Trash2)
                    .sm()
                    .tooltip("Mover a la papelera")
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
        let name = |title: &str| -> SharedString { if title.trim().is_empty() { "Sin título".into() } else { title.to_string().into() } };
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
                Tab::new("tab-graph", "Vista de grafo")
                    .icon(IconName::GitBranch)
                    .active(true)
                    .max_width(t.sidebar_width)
                    .on_close(cx.listener(|this, _, _, cx| this.show_main(MainView::Page, cx))),
            );
        }
        if let Some(bar) = self.meet_bar(cx) {
            strip = strip.trailing(bar);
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
        let (back, fwd) = crate::nav_history::keys(cfg!(target_os = "macos"));
        let caps = |k: &str| crate::wording::shortcut(&k.replace("cmd-", "Mod+").replace("alt-", "Alt+").replace("left", "←").replace("right", "→"));
        div()
            .flex()
            .items_center()
            .child(
                IconButton::new("nav-back", IconName::ArrowLeft)
                    .sm()
                    .tooltip(format!("Atrás ({})", caps(back)))
                    .disabled(!self.nav.can_back())
                    .on_click(cx.listener(|this, _, window, cx| this.nav_step(-1, window, cx))),
            )
            .child(
                IconButton::new("nav-forward", IconName::ArrowRight)
                    .sm()
                    .tooltip(format!("Adelante ({})", caps(fwd)))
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
        let label = kind.as_ref().map(BlockChoice::label_of).unwrap_or("Texto");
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
                    .tooltip("Deshacer")
                    .disabled(!can_undo)
                    .on_click(cx.listener(|this, _, window, cx| this.page.update(cx, |p, cx| p.run_undo(window, cx)))),
            )
            .child(
                ToolbarButton::new("tb-redo", IconName::Redo2)
                    .tooltip("Rehacer")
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
                .child(ToolbarButton::new("tb-bold", IconName::Bold).tooltip("Negrita").disabled(!text_block).on_click(format(Format::Bold)))
                .child(ToolbarButton::new("tb-italic", IconName::Italic).tooltip("Cursiva").disabled(!text_block).on_click(format(Format::Italic)))
                .child(ToolbarButton::new("tb-code", IconName::Code).tooltip("Código en línea").disabled(!text_block).on_click(format(Format::Code)))
                .child(crate::kinds::highlight_button(
                    "tb-mark",
                    !text_block,
                    format(Format::Highlight(None)),
                    cx.listener(|this, ev: &ClickEvent, _, cx| this.page.update(cx, |p, cx| p.open_highlight_menu(ev.position(), cx))),
                    cx,
                ))
                .child(ToolbarButton::new("tb-link", IconName::Link).tooltip("Enlace").disabled(!text_block).on_click(format(Format::Link)))
                .child(ToolbarButton::new("tb-math", IconName::Sigma).tooltip("Ecuación en línea").disabled(!text_block).on_click(format(Format::Math)))
        } else {
            toolbar
        };
        let toolbar = toolbar
            .child(ToolbarSeparator)
            .child(
                ToolbarButton::new("tb-list", IconName::List)
                    .tooltip("Lista con viñetas")
                    .selected(is(BlockChoice::Bullet))
                    .disabled(!text_block)
                    .on_click(list_button(BlockChoice::Bullet)),
            )
            .child(
                ToolbarButton::new("tb-task", IconName::CircleCheck)
                    .tooltip("Lista de tareas")
                    .selected(is(BlockChoice::Todo))
                    .disabled(!text_block)
                    .on_click(list_button(BlockChoice::Todo)),
            );
        // Quill on the selection (or the line): only while Quill is on; without a model it opens its set-up.
        let quill = crate::quill::inline_view::status(cx);
        let toolbar = if quill.on() && top_format {
            let selecting = self.page.read(cx).selecting();
            let tip = format!("Quill sobre la selección ({})", crate::wording::shortcut("Mod+J"));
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
        ToolbarButton::new("page-more", IconName::Ellipsis).tooltip("Más opciones").selected(self.menu.is_open() && self.menu_kind == Some(MenuKind::PageMore)).on_click(cx.listener(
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

    /// The side column can be seen: always over a page; on the other screens only Quill uses it.
    pub(crate) fn side_panel_shown(&self) -> bool {
        self.page_chrome() || (self.panel_tab == crate::quill::TAB_QUILL && self.screens.main != MainView::Quill)
    }

    // -- status bar ---------------------------------------------------------------------------------

    fn render_status(&self, t: &Tokens, cx: &Context<Self>) -> AnyElement {
        let page = self.page.read(cx);
        let save = match (&self.writer, &self.save_state) {
            (None, _) if self.in_memory => StatusItem::new("Sin guardar (página en memoria)").icon(IconName::CircleAlert),
            (None, _) => StatusItem::new("Sin libreta abierta").icon(IconName::Circle),
            (_, SaveState::Saved) => StatusItem::new("Guardado").icon(IconName::CircleCheck),
            (_, SaveState::Saving) => StatusItem::new("Guardando…").icon(IconName::LoaderCircle).spin(true),
            (_, SaveState::Unsaved(_)) => StatusItem::new("Cambios sin guardar").icon(IconName::Circle),
            (_, SaveState::Error(e)) => {
                StatusItem::new(format!("Error al guardar: {e}")).icon(IconName::CircleAlert).color(t.danger)
            }
        };
        let mut bar = StatusBar::new().left(save);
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
            bar = bar.right(StatusItem::new(format!("Mantenimiento: {err}")).icon(IconName::CircleAlert).color(t.warning));
        }
        if let Some(words) = page.words().filter(|_| self.page_chrome()) {
            bar = bar.right(StatusItem::new(if words == 1 { "1 palabra".to_string() } else { format!("{words} palabras") }));
        }
        for item in self.backup_status_items(t, cx) {
            bar = bar.right(item);
        }
        for item in self.update_status_items(t, cx) {
            bar = bar.right(item);
        }
        bar.into_any_element()
    }

    // -- side panel -----------------------------------------------------------------------------------

    fn render_panel(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let me = cx.entity();
        let link_count = self.links.read(cx).badge();
        // The rail at the right edge: the page's sections (Quill is not one: it floats, or rests at its foot if the user wants, `quill/corner.rs`).
        let open = self.panel.is_open();
        let quill = self.panel_tab == crate::quill::TAB_QUILL;
        let panel = self.render_panel_column(t, link_count, cx);
        if !self.page_chrome() {
            return panel; // Quill beside another screen: just the column
        }
        let rail = PanelRail::new([
            RailItem::new(IconName::List, "Esquema"),
            RailItem::new(IconName::History, "Historial"),
            RailItem::new(IconName::Link, "Enlaces").dot(link_count > 0),
            RailItem::new(IconName::GitBranch, "Grafo"),
        ])
        .active((open && !quill).then_some(self.panel_tab))
        .on_select(move |ix, _, cx| me.update(cx, |this, cx| this.rail_select(ix, cx)));
        div().h_full().flex_none().flex().child(panel).child(rail).into_any_element()
    }

    /// A click on the rail: the open section closes the panel, any other opens it there.
    pub(crate) fn rail_select(&mut self, tab: usize, cx: &mut Context<Self>) {
        if self.panel.is_open() && self.panel_tab == tab {
            self.set_panel(false, cx);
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
        let column = if self.panel.is_open() && self.side_panel_shown() { f32::from(t.side_panel_width) } else { 0. };
        let rail = if self.page_chrome() { f32::from(t.panel_rail_width) } else { 0. };
        if self.zen.is_some() { 0. } else { column + rail }
    }

    fn render_panel_column(&self, t: &Tokens, link_count: usize, cx: &mut Context<Self>) -> AnyElement {
        let quill_tab = crate::quill::TAB_QUILL;
        let title = match self.panel_tab {
            crate::side_screens::TAB_HISTORY => "Historial",
            crate::links_view::TAB_LINKS => "Enlaces",
            crate::graph_panel::TAB_GRAPH => "Grafo",
            _ => "Esquema",
        };
        let mut header = PanelHeader::new(title).on_close(cx.listener(|this, _, _, cx| this.set_panel(false, cx)));
        if self.panel_tab == crate::links_view::TAB_LINKS {
            header = header.count(link_count);
        }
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
        } else if self.panel.mounted() && self.panel_tab == crate::links_view::TAB_LINKS {
            let body = div().w_full().child(self.links.clone());
            panel = panel.child(folio_ui::motion::fade_in(body, folio_ui::motion::replay_id("panel-tab-links", self.panel_tab_epoch), t));
        } else if self.panel.mounted() && self.panel_tab == crate::graph_panel::TAB_GRAPH {
            let body = div().w_full().child(self.screens.graph_panel.clone());
            panel = panel.child(folio_ui::motion::fade_in(body, folio_ui::motion::replay_id("panel-tab-graph", self.panel_tab_epoch), t));
        } else if self.panel.mounted() {
            let page = self.page.read(cx);
            let outline = page.outline();
            if outline.is_empty() {
                panel = panel.child(
                    div()
                        .text_size(t.text_sm)
                        .line_height(gpui::relative(t.line_relaxed))
                        .text_color(t.text_faint)
                        .child("Esta página aún no tiene títulos. Empieza un bloque con # o ## para crear uno."),
                );
            } else {
                let items: Vec<OutlineItem> = outline
                    .iter()
                    .take(OUTLINE_MAX)
                    .enumerate()
                    .map(|(i, h)| {
                        let title = if h.title.is_empty() { "Sin título".to_string() } else { h.title.clone() };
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
                            .child(format!("… y {} títulos más", outline.len() - OUTLINE_MAX)),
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
                let mut menu = Menu::new().entry(MenuLabel::new("Libretas")).width(t.menu_width);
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
                menu = menu.entry(MenuSeparator).entry(MenuItem::new("Nueva libreta").icon(IconName::Plus).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.close_menu(cx);
                        this.show_onboarding(false, cx);
                    },
                )));
                menu = menu
                    .entry(MenuItem::new("Restaurar desde un archivo…").icon(IconName::Upload).on_click(cx.listener(|this, _, _, cx| {
                        this.close_menu(cx);
                        this.pick_backup_file(cx);
                    })))
                    .entry(MenuItem::new("Papelera de libretas").icon(IconName::Trash2).on_click(cx.listener(|this, _, _, cx| {
                        this.close_menu(cx);
                        this.open_notebook_trash(cx);
                    })));
                if self.db.is_some() && !self.in_memory {
                    menu = menu
                        .entry(MenuItem::new("Importar páginas…").icon(IconName::Download).on_click(cx.listener(|this, _, _, cx| {
                            this.close_menu(cx);
                            this.open_import(cx);
                        })))
                        .entry(MenuItem::new("Importar una libreta…").icon(IconName::BookOpen).on_click(cx.listener(|this, _, _, cx| {
                            this.close_menu(cx);
                            this.open_import_new(cx);
                        })))
                        .entry(MenuItem::new("Exportar libreta…").icon(IconName::Upload).on_click(cx.listener(|this, _, _, cx| {
                            this.close_menu(cx);
                            this.open_export(None, cx);
                        })));
                    if self.impex_summary_available(cx) {
                        menu = menu.entry(MenuItem::new("Ver el último resumen").icon(IconName::ListChecks).on_click(cx.listener(|this, _, _, cx| {
                            this.close_menu(cx);
                            this.reopen_impex(cx);
                        })));
                    }
                }
                if self.notebook_id.is_some() && !self.in_memory {
                    menu = menu.entry(MenuSeparator).entry(
                        MenuItem::new("Eliminar esta libreta…").icon(IconName::Trash2).danger(true).on_click(cx.listener(|this, _, _, cx| {
                            this.close_menu(cx);
                            this.ask_delete_notebook(cx);
                        })),
                    );
                }
                menu
            }
            MenuKind::Tree(page_id) => {
                let folder = self.rows.iter().find(|r| r.id == page_id).is_some_and(|r| r.folder);
                let id = move || page_id.clone();
                let mut menu = Menu::new().width(t.menu_width);
                if folder {
                    let (a, b) = (id(), id());
                    menu = menu
                        .entry(MenuItem::new("Nueva página dentro").icon(IconName::Plus).on_click(cx.listener(move |this, _, _, cx| {
                            this.close_menu(cx);
                            this.new_page(Some(a.clone()), Dest::Current, cx);
                        })))
                        .entry(MenuItem::new("Nueva carpeta").icon(IconName::Folder).on_click(cx.listener(move |this, _, _, cx| {
                            this.close_menu(cx);
                            this.new_folder(Some(b.clone()), cx);
                        })));
                } else {
                    let (a, b, c) = (id(), id(), id());
                    menu = menu
                        .entry(MenuItem::new("Abrir").icon(IconName::FileText).on_click(cx.listener(move |this, _, _, cx| {
                            this.close_menu(cx);
                            this.go_to(&a, Dest::Current, None, false, cx);
                        })))
                        .entry(MenuItem::new("Abrir en pestaña nueva").icon(IconName::ExternalLink).on_click(cx.listener(move |this, _, _, cx| {
                            this.close_menu(cx);
                            this.go_to(&b, Dest::NewTab, None, false, cx);
                        })))
                        .entry(MenuItem::new("Nueva subpágina").icon(IconName::Plus).on_click(cx.listener(move |this, _, _, cx| {
                            this.close_menu(cx);
                            this.new_page(Some(c.clone()), Dest::Current, cx);
                        })));
                }
                let (r, i, m, f, e, d) = (id(), id(), id(), id(), id(), id());
                menu = menu
                    .entry(MenuSeparator)
                    .entry(MenuItem::new("Renombrar").icon(IconName::Pencil).on_click(cx.listener(move |this, _, window, cx| {
                        this.close_menu(cx);
                        this.start_rename(&r, window, cx);
                    })));
                menu = menu.entry(MenuItem::new("Cambiar icono…").icon(IconName::Smile).on_click(cx.listener(move |this, _, window, cx| {
                    this.close_menu(cx);
                    this.tree_change_icon(&i, window, cx);
                })));
                menu = menu
                    .entry(MenuItem::new("Mover a…").icon(IconName::ArrowRight).on_click(cx.listener(move |this, _, window, cx| {
                        this.close_menu(cx);
                        this.open_move_dialog(&m, window, cx);
                    })))
                    .entry(
                        MenuItem::new(if folder { "Convertir en página" } else { "Convertir en carpeta" })
                            .icon(if folder { IconName::FileText } else { IconName::Folder })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.close_menu(cx);
                                this.set_folder(&f, !folder, cx);
                            })),
                    )
                    .entry(MenuItem::new("Exportar…").icon(IconName::Upload).on_click(cx.listener(move |this, _, _, cx| {
                        this.close_menu(cx);
                        this.open_export(Some(&e), cx);
                    })))
                    .entry(MenuSeparator)
                    .entry(MenuItem::new("Mover a la papelera").icon(IconName::Trash2).danger(true).on_click(cx.listener(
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
                .entry(MenuItem::new("Nueva página").icon(IconName::FileText).shortcut(crate::wording::shortcut("Mod+N")).on_click(cx.listener(|this, _, _, cx| {
                    this.close_menu(cx);
                    this.new_page(None, Dest::NewTab, cx);
                })))
                .entry(MenuItem::new("Nueva carpeta").icon(IconName::Folder).on_click(cx.listener(|this, _, _, cx| {
                    this.close_menu(cx);
                    this.new_folder(None, cx);
                })))
                .entry(MenuSeparator)
                .entry(MenuItem::new("Nueva sección").icon(IconName::Layers).on_click(cx.listener(|this, _, _, cx| {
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
                    .entry(MenuItem::new("Renombrar").icon(IconName::Pencil).on_click(cx.listener(move |this, _, window, cx| {
                        this.close_menu(cx);
                        this.start_rename(&r, window, cx);
                    })))
                    .entry(MenuItem::new("Cambiar icono…").icon(IconName::Smile).on_click(cx.listener(move |this, _, window, cx| {
                        this.close_menu(cx);
                        this.open_row_icon_pop(&i, window, cx);
                    })))
                    .entry(MenuItem::new(if open { "Plegar" } else { "Desplegar" }).icon(if open { IconName::ChevronDown } else { IconName::ChevronRight }).on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.close_menu(cx);
                            if let Some(ix) = this.rows.iter().position(|r| r.id == f) {
                                this.toggle_row(ix, cx);
                            }
                        },
                    )))
                    .entry(MenuItem::new("Plegar las demás").icon(IconName::Minimize2).disabled(secs.len() < 2).on_click(cx.listener(move |this, _, _, cx| {
                        this.close_menu(cx);
                        this.fold_other_sections(&o, cx);
                    })))
                    .entry(MenuSeparator)
                    .entry(MenuItem::new("Subir").icon(IconName::ArrowUp).shortcut("o arrastra").disabled(pos == 0).on_click(cx.listener(move |this, _, _, cx| {
                        this.close_menu(cx);
                        this.step_section(&u, -1, cx);
                    })))
                    .entry(MenuItem::new("Bajar").icon(IconName::ArrowDown).disabled(pos + 1 >= secs.len()).on_click(cx.listener(move |this, _, _, cx| {
                        this.close_menu(cx);
                        this.step_section(&d, 1, cx);
                    })))
                    .entry(MenuSeparator)
                    .entry(MenuItem::new("Exportar sección…").icon(IconName::Upload).on_click(cx.listener(move |this, _, _, cx| {
                        this.close_menu(cx);
                        this.open_export(Some(&e), cx);
                    })))
                    .entry(MenuItem::new("Pasar a una libreta nueva…").icon(IconName::BookOpen).on_click(cx.listener(move |this, _, _, cx| {
                        this.close_menu(cx);
                        this.open_section_to_notebook(&n, cx);
                    })))
                    .entry(MenuSeparator)
                    .entry(MenuItem::new("Borrar sección…").icon(IconName::Trash2).danger(true).on_click(cx.listener(move |this, _, window, cx| {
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
                let section = |label: &'static str, icon: IconName, tab: usize, cx: &mut Context<Self>| {
                    MenuItem::new(label).icon(icon).checked(self.panel.is_open() && self.panel_tab == tab).on_click(cx.listener(move |this, _, _, cx| {
                        this.close_menu(cx);
                        this.rail_select(tab, cx);
                    }))
                };
                Menu::new()
                    .width(t.menu_width)
                    .entry(MenuItem::new("Deshacer").icon(IconName::Undo2).shortcut(crate::wording::shortcut("Mod+Z")).disabled(!can_undo).on_click(cx.listener(|this, _, window, cx| {
                        this.close_menu(cx);
                        this.page.update(cx, |p, cx| p.run_undo(window, cx));
                    })))
                    .entry(MenuItem::new("Rehacer").icon(IconName::Redo2).shortcut(crate::wording::shortcut("Mod+Mayús+Z")).disabled(!can_redo).on_click(cx.listener(|this, _, window, cx| {
                        this.close_menu(cx);
                        this.page.update(cx, |p, cx| p.run_redo(window, cx));
                    })))
                    .entry(MenuSeparator)
                    .entry(section("Esquema", IconName::List, 0, cx))
                    .entry(section("Historial", IconName::History, crate::side_screens::TAB_HISTORY, cx))
                    .entry(MenuItem::new("Vista de grafo").icon(IconName::GitBranch).on_click(cx.listener(|this, _, _, cx| {
                        this.close_menu(cx);
                        this.open_graph(cx);
                    })))
                    .entry(MenuSeparator)
                    .entry(MenuItem::new(if locked { "Desbloquear página" } else { "Bloquear página" }).icon(IconName::Lock).on_click(cx.listener(move |this, _, _, cx| {
                        this.close_menu(cx);
                        this.page.update(cx, |p, cx| p.set_locked(!locked, cx));
                    })))
                    .entry(MenuItem::new("Modo zen").icon(IconName::Maximize2).shortcut("F11").checked(self.zen.is_some()).on_click(cx.listener(|this, _, window, cx| {
                        this.close_menu(cx);
                        this.zen_toggle(window, cx);
                    })))
            }
            MenuKind::BlockType => {
                let current = self.menu_block.and_then(|_| self.page.read(cx).editing_block()).map(|(_, k)| k);
                let mut menu = Menu::new().width(t.menu_width);
                for (choice, label, icon) in BLOCK_MENU {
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
        let folder = target.is_some_and(|ix| self.rows[ix].folder);
        let full_folder = self.trash_target_is_full_folder();
        let dialog = if let (Some(fate), Some(ix)) = (self.tree_ui.section_fate.clone(), target) {
            self.render_section_delete(ix, fate, &title, cx)
        } else if full_folder {
            // A folder that holds pages: keep them (one level up) or send everything to the trash.
            let t = tokens(cx).clone();
            let option = |id: &'static str, icon: IconName, label: &'static str, detail: &'static str| {
                ListRow::new(label).id(id).icon(icon).secondary(detail)
            };
            Dialog::new(format!("¿Eliminar la carpeta «{title}»?"))
                .subtitle("La carpeta tiene páginas dentro. Elige qué hacer con ellas.")
                .icon(IconName::Folder, false)
                .layer(true)
                .leaving(!self.trash_dialog.is_open())
                .epoch(self.trash_dialog.epoch())
                .on_backdrop_click(cx.listener(|this, _, window, cx| this.cancel_trash(window, cx)))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(t.space_1)
                        .child(
                            option("trash-dissolve", IconName::FolderOpen, "Eliminar solo la carpeta (su contenido sube un nivel)", "Las páginas quedan donde estaba la carpeta.")
                                .on_click(cx.listener(|this, _, window, cx| this.dissolve_target_folder(window, cx))),
                        )
                        .child(
                            option("trash-all", IconName::Trash2, "Mover la carpeta y su contenido a la papelera", "Se pueden recuperar desde la papelera.")
                                .icon_color(t.danger)
                                .on_click(cx.listener(|this, _, window, cx| this.do_trash(window, cx))),
                        ),
                )
                .action(DialogButton::new("Cancelar").on_click(cx.listener(|this, _, window, cx| this.cancel_trash(window, cx))))
                .into_any_element()
        } else {
            let message = if folder {
                format!("La carpeta «{title}» se moverá a la papelera.")
            } else {
                format!("«{title}» y sus subpáginas se moverán a la papelera.")
            };
            ConfirmDialog::new("¿Mover a la papelera?", message)
                .confirm_label("Mover a la papelera")
                .cancel_label("Cancelar")
                .danger(true)
                .layer(true)
                .leaving(!self.trash_dialog.is_open())
                .epoch(self.trash_dialog.epoch())
                .on_confirm(cx.listener(|this, _, window, cx| this.do_trash(window, cx)))
                .on_cancel(cx.listener(|this, _, window, cx| this.cancel_trash(window, cx)))
                .into_any_element()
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
                let name = match &row.emoji {
                    Some(e) => format!("{e} {}", row.display_title()),
                    None => row.display_title().to_string(),
                };
                choices.push((SectionFate::To(row.id.clone()), format!("Moverlas a «{name}»").into(), "Van al final de esa sección.".into(), IconName::ArrowRight));
            }
            if choices.is_empty() {
                choices.push((SectionFate::Loose, "Dejarlas sueltas".into(), "La libreta se queda sin secciones, como antes.".into(), IconName::FileText));
            }
        }
        choices.push((
            SectionFate::Trash,
            if pages > 0 { "Mandarlas a la papelera".into() } else { "Mandar la sección a la papelera".into() },
            "Se pueden recuperar desde la papelera.".into(),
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
            0 => "No tiene páginas.".to_string(),
            1 => "Tiene 1 página de primer nivel. ¿Qué hacemos con ella?".to_string(),
            n => format!("Tiene {n} páginas de primer nivel. ¿Qué hacemos con ellas?"),
        };
        Dialog::new(format!("Borrar «{title}»"))
            .subtitle(subtitle)
            .icon(IconName::Layers, false)
            .layer(true)
            .leaving(!self.trash_dialog.is_open())
            .epoch(self.trash_dialog.epoch())
            .on_backdrop_click(cx.listener(|this, _, window, cx| this.cancel_trash(window, cx)))
            .child(div().id("section-fates").max_h(px(260.)).overflow_y_scroll().flex().flex_col().gap(t.space_1).children(list))
            .action(DialogButton::new("Cancelar").on_click(cx.listener(|this, _, window, cx| this.cancel_trash(window, cx))))
            .action(
                DialogButton::new("Borrar sección")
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
                Button::new("zen-exit-button", "Salir del modo zen")
                    .ghost()
                    .sm()
                    .icon(IconName::Minimize2)
                    .tooltip("Salir del modo zen (F11)")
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
        let t = tokens(cx).clone();
        // Below this width the side panel folds away by itself.
        let narrow = window.viewport_size().width < t.sidebar_width + t.side_panel_width + t.content_max_width * 0.7;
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
        let sidebar = self.render_sidebar(&t, cx);
        let sidebar = fold(sidebar, Some(t.sidebar_width), None);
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
        let area = gpui::size(view.width - t.sidebar_width, view.height - t.tab_strip_height - t.status_bar_height);
        main = match self.render_screen(area, cx) {
            Some(screen) => main.child(screen),
            None => match self.render_open_error(cx) {
                // The notebook could not be opened: say why and offer a way out (a backup, another notebook).
                Some(e) => main.child(e),
                None => {
                    let top = if crate::prefs::FormatBar::current(cx).top() { self.render_toolbar(cx) } else { self.render_path(&t, cx) };
                    main.children(fold(top, None, Some(t.toolbar_height + px(1.)))).child(self.page.clone())
                }
            },
        };
        let main = main.children(fold(self.render_status(&t, cx), None, Some(t.status_bar_height)));
        // In a narrow window the column goes over the page instead of squeezing it.
        let panel = self.side_panel_shown().then(|| self.render_panel(&t, cx));
        let panel = panel.map(|p| {
            if narrow && self.panel.mounted() {
                let gutter = if self.page_chrome() { t.panel_rail_width } else { px(0.) };
                div().relative().h_full().flex_none().w(gutter).child(div().absolute().top_0().right_0().h_full().shadow(t.shadow_raised()).occlude().child(p)).into_any_element()
            } else {
                p
            }
        });
        let inset = {
            let column = if self.panel.is_open() { t.side_panel_width } else { px(0.) };
            column + if self.page_chrome() { t.panel_rail_width } else { px(0.) }
        };
        let panel = panel.and_then(|p| fold(p, Some(inset), None));

        let mut root = div()
            .key_context(ROOT_CONTEXT)
            .on_action(cx.listener(|this, _: &NewPage, _, cx| this.new_page(None, Dest::NewTab, cx)))
            .on_action(cx.listener(|this, _: &crate::capture::QuickTask, window, cx| this.quick_task_action(window, cx)))
            .on_action(cx.listener(|this, _: &OpenSearch, window, cx| this.open_search(window, cx)))
            .on_action(cx.listener(|this, _: &CloseTab, _, cx| {
                if let Some(i) = this.tabs.active_index() {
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
                if ev.keystroke.key == "escape" && this.tree_ui.dragging() {
                    this.tree_drag_end(false, cx);
                    window.focus(&this.sidebar_focus, cx);
                    cx.stop_propagation();
                }
            }))
            // Escape nobody else used closes Quill's small chat (its own composer handles it when focused).
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| {
                if ev.keystroke.key == "escape" && this.quill.hub.read(cx).corner_is_open() {
                    this.quill.hub.update(cx, |h, cx| h.close_corner(cx));
                    cx.stop_propagation();
                }
            }))
            .on_mouse_move(cx.listener(|this, _, _, cx| {
                this.sec.touch();
                this.zen_mouse_moved(cx);
            }))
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
            .child(div().flex_1().min_h_0().w_full().flex().flex_row().children(sidebar).child(main).children(panel));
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
        self.register_window_hooks(window, cx);
        self.meet_window_hooks(window, cx);
        // The meeting cards from the calendar (`cal_meet.rs`) and the toasts share the bottom-right
        // corner, the cards above: at the top they covered the calendar's «+» and view switcher.
        // Quill's corner (quill/corner.rs) is under them: they stack over its button or its chat.
        let quill_h = self.quill.hub.read(cx).look.corner_height(f32::from(t.status_bar_height));
        // With Ajustes open the toasts go over it (painted after the security overlays below): a toast from a
        // switch in Ajustes was half hidden behind the dialog.
        let settings_open = self.sec.settings.is_some();
        let toasts_here = |this: &mut Self, positioned: bool, cx: &mut Context<Self>| if settings_open { None } else { this.render_toasts(positioned, cx) };
        root = root.child(self.quill.corner.clone());
        let cards = self.cal_meet_overlay(cx);
        let toasts = toasts_here(self, false, cx);
        let week = self.first_week_card(cx);
        if cards.is_some() || toasts.is_some() || week.is_some() {
            // left of the side column and its rail
            let stack = div().absolute().right(px(self.side_inset(cx)) + t.space_4).flex().flex_col().items_end().gap(t.space_2).children(week).children(cards).children(toasts);
            root = root.child(folio_ui::motion::tween(stack, "corner-stack", &t, quill_h + 12., t.motion_base, 0., |d, y| d.bottom(px(y))));
        }
        let meet_overlays = self.meet_overlays(cx);
        if self.meet.sheet.is_some() {
            folio_ui::overlays::mark_modal(window, cx);
        }
        for overlay in meet_overlays {
            root = root.child(overlay);
        }
        for overlay in self.security_overlays(cx) {
            root = root.child(overlay);
        }
        if settings_open {
            if let Some(toasts) = self.render_toasts(true, cx) {
                root = root.child(toasts);
            }
        }
        // Quill's sheets (set-up, consent, delete): over Ajustes, which can open them.
        root = root.child(self.quill.overlays.clone());
        // Questions of the local MCP server (quill/mcp_glue.rs): a client, a page to read, a change.
        root = root.child(self.quill.mcp_dialogs.clone());
        #[cfg(debug_assertions)]
        let root = root.children(crate::onb_scene::preview::overlay(window, cx));
        // Painted last: marks the end of the frame's CPU work.
        // (and tells Quill's mascots that a frame was drawn: one no longer painted stops its clock)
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

