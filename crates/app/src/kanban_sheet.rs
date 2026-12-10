//! The side sheet with every field of a task, and the menus of the board (column, grouping,
//! sorting, options). Both are part of `BoardView`; see `kanban_board.rs`.
//!
//! Everything a sheet changes goes out as `BoardEvent::Edit`, the host writes it (one undo step)
//! and the new data comes back, so the sheet is always live.

use folio_store::TaskPriority;
use folio_ui::motion::{Edge, present};
use folio_ui::overlays::floating;
use folio_ui::primitives::{Avatar, Checkbox, ControlSize, Switch};
use folio_ui::{Icon, IconName, Tokens, mix};
use gpui::{
    AnyElement, Context, Entity, FontWeight, MouseButton, ParentElement, Pixels, Point, ScrollHandle, SharedString, Styled, Subscription,
    Window, div, prelude::*, px,
};

use crate::clock::{long_date, short_date};
use crate::editor::{EditorEvent, TextEditor};
use crate::field::{FieldEvent, TextField};
use crate::kanban::{self, Card, ConfigEdit, Group, Sort, Preset};
use crate::kanban_board::{BoardEvent, BoardView, Host, MenuState, to_argb, tint_color};
use crate::task_block::{self, Edit, Status};
use crate::theme::Theme;

/// What an open sheet keeps: the card and its inputs.
pub struct Sheet {
    pub key: String,
    pub title: Entity<TextEditor>,
    pub date: Entity<TextField>,
    pub assignee: Entity<TextField>,
    pub tag: Entity<TextField>,
    pub maximized: bool,
    pub scroll: ScrollHandle,
    pub _subs: Vec<Subscription>,
}

const SHEET_W: f32 = 420.;
const SHEET_MAX_W: f32 = 720.;
const LABEL_W: f32 = 104.;

impl BoardView {
    /// Open the sheet of card `key` (or switch it to that card).
    pub fn open_sheet(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(card) = self.card(key) else { return };
        let (title, assignee) = (card.data.title.clone(), card.data.assignee.clone().unwrap_or_default());
        if self.sheet.as_ref().is_some_and(|s| s.key == key) && self.sheet_presence.is_open() {
            return;
        }
        // Another card's sheet: keep what was typed in its title.
        self.commit_sheet_title(cx);
        self.title_edit = None;
        self.menu = None;
        let key = key.to_string();
        let editor = self.make_editor(&title, window, cx);
        // Do not steal the keyboard when the card already has a title: only a new task starts typing.
        if !title.trim().is_empty() {
            window.focus(&self.focus, cx);
        }
        let mut subs = Vec::new();
        let k = key.clone();
        subs.push(cx.subscribe_in(&editor, window, move |this, _, ev: &EditorEvent, window, cx| match ev {
            EditorEvent::Enter | EditorEvent::Blurred => {
                this.commit_sheet_title(cx);
                if matches!(ev, EditorEvent::Enter) {
                    window.focus(&this.focus, cx);
                }
            }
            EditorEvent::Escape => this.close_sheet(cx),
            _ => {
                let _ = &k;
            }
        }));
        let date = cx.new(|cx| TextField::plain("kb-sheet-date", "24/12, mañana, +3", cx));
        let k = key.clone();
        subs.push(cx.subscribe(&date, move |this, f, ev: &FieldEvent, cx| match ev {
            FieldEvent::Submit => {
                let today = this.data.clock.today();
                let typed = f.read(cx).value().to_string();
                if typed.trim().is_empty() {
                    this.edit_card(&k, vec![Edit::Due(None)], cx);
                } else if let Some(d) = task_block::parse_date_input(&typed, today) {
                    this.edit_card(&k, vec![Edit::Due(Some(d))], cx);
                    f.update(cx, |f, cx| f.clear(cx));
                } else {
                    f.update(cx, |f, cx| f.fail(cx));
                }
            }
            FieldEvent::Escape => this.close_sheet(cx),
            FieldEvent::Changed => {}
        }));
        let assignee_field = cx.new(|cx| TextField::plain("kb-sheet-assignee", "Sin asignar", cx).max_chars(40));
        assignee_field.update(cx, |f, cx| f.set_value(&assignee, cx));
        let k = key.clone();
        subs.push(cx.subscribe(&assignee_field, move |this, f, ev: &FieldEvent, cx| match ev {
            FieldEvent::Submit => {
                let v = f.read(cx).value().trim().to_string();
                this.edit_card(&k, vec![Edit::Assignee(Some(v).filter(|v| !v.is_empty()))], cx);
            }
            FieldEvent::Escape => this.close_sheet(cx),
            FieldEvent::Changed => {}
        }));
        let tag = cx.new(|cx| TextField::plain("kb-sheet-tag", "Añadir…", cx).max_chars(24));
        let k = key.clone();
        subs.push(cx.subscribe(&tag, move |this, f, ev: &FieldEvent, cx| match ev {
            FieldEvent::Submit => {
                let v = f.read(cx).value().trim().trim_start_matches('#').trim().to_string();
                if !v.is_empty() {
                    this.edit_card(&k, vec![Edit::TagAdd(v)], cx);
                    f.update(cx, |f, cx| f.clear(cx));
                }
            }
            FieldEvent::Escape => this.close_sheet(cx),
            FieldEvent::Changed => {}
        }));
        self.sheet = Some(Sheet {
            key,
            title: editor,
            date,
            assignee: assignee_field,
            tag,
            maximized: false,
            scroll: ScrollHandle::new(),
            _subs: subs,
        });
        self.sheet_epoch += 1;
        let hold = folio_ui::tokens(cx).motion_base;
        self.sheet_presence.set(true, hold, cx);
        cx.notify();
    }

    fn commit_sheet_title(&mut self, cx: &mut Context<Self>) {
        let Some(s) = &self.sheet else { return };
        let (key, text) = (s.key.clone(), s.title.read(cx).text().trim().to_string());
        if self.card(&key).is_some_and(|c| c.data.title != text) {
            self.edit_card(&key, vec![Edit::Title(text)], cx);
        }
    }

    pub fn close_sheet(&mut self, cx: &mut Context<Self>) {
        self.commit_sheet_title(cx);
        let hold = folio_ui::tokens(cx).motion_base;
        self.sheet_presence.set(false, hold, cx);
        cx.notify();
    }

    pub fn sheet_key(&self) -> Option<&str> {
        self.sheet.as_ref().filter(|_| self.sheet_presence.is_open()).map(|s| s.key.as_str())
    }

    /// "+": a new column at the end (the old app's ids and its colour palette).
    pub(crate) fn add_column(&mut self, cx: &mut Context<Self>) {
        let n = self.data.config.columns.len();
        let t = folio_ui::tokens(cx);
        let palette = [t.info, t.success, t.warning, t.violet, t.danger, t.text_faint];
        let color = to_argb(palette[n % palette.len()]);
        let micros = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_micros());
        self.config_edit(ConfigEdit::AddColumn { id: kanban::new_column_id(micros), title: "Nueva columna".into(), color }, cx);
    }

    // ------------------------------------------------------------------ the sheet

    pub(crate) fn render_sheet(&self, t: &Tokens, theme: &Theme, narrow: bool, window: &Window, cx: &Context<Self>) -> Option<AnyElement> {
        let sheet = self.sheet.as_ref()?;
        let card = self.card(&sheet.key)?;
        let _ = theme;
        let d = &card.data;
        let clock = self.data.clock;
        let today = clock.today();
        let today_iso = clock.today_iso();
        let key = card.key.clone();
        let weak = cx.entity().downgrade();

        let close = {
            let w = weak.clone();
            move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut gpui::App| {
                w.update(cx, |b, cx| b.close_sheet(cx)).ok();
            }
        };
        let icon_btn = |id: &'static str, icon: IconName| {
            div()
                .id(id)
                .size(t.control_md)
                .flex()
                .items_center()
                .justify_center()
                .rounded(t.radius_sm)
                .cursor_pointer()
                .hover(|s| s.bg(t.surface_raised_hover))
                .child(Icon::new(icon).size(t.icon_md).color(t.text_secondary))
        };
        let maximized = sheet.maximized;
        let head = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(t.space_1)
            .h(px(48.))
            .pl(t.space_4 + t.space_0_5)
            .pr(t.space_2_5)
            .border_b_1()
            .border_color(t.border_subtle)
            .child(div().flex_1().text_size(t.text_sm).font_weight(FontWeight::MEDIUM).text_color(t.text_muted).child("Detalle de la tarea"))
            .when(!narrow, |d| {
                d.child(icon_btn("kb-sheet-max", IconName::Maximize2).on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(s) = this.sheet.as_mut() {
                        s.maximized = !maximized;
                        cx.notify();
                    }
                })))
            })
            .child(icon_btn("kb-sheet-close", IconName::X).on_click(close));

        // Small builders.
        let label = |icon: IconName, text: &'static str| {
            div()
                .w(px(LABEL_W))
                .flex_none()
                .flex()
                .items_center()
                .gap(t.space_1_5 + px(1.))
                .text_size(t.text_meta)
                .text_color(t.text_faint)
                .child(Icon::new(icon).size(t.icon_sm).color(t.text_faint))
                .child(text)
        };
        let row = |l: AnyElement, c: AnyElement| div().flex().items_center().gap(t.space_2_5).min_h(px(32.)).text_size(t.text_sm).child(l).child(div().flex_1().min_w_0().child(c));
        let qd = |id: SharedString, text: &str, on: bool| {
            div()
                .id(id)
                .h(px(26.))
                .px(t.space_2_5)
                .flex()
                .items_center()
                .rounded(t.radius_full)
                .border_1()
                .border_color(if on { t.accent_border } else { t.border })
                .bg(if on { t.accent_soft } else { gpui::transparent_black() })
                .text_size(t.text_meta)
                .text_color(if on { t.text_strong } else { t.text_secondary })
                .cursor_pointer()
                .when(!on, |d| d.hover(|s| s.bg(t.surface_raised_hover)))
                .child(SharedString::from(text.to_string()))
        };
        let edit = |key: &str, edits: Vec<Edit>| {
            let k = key.to_string();
            cx.listener(move |this, _: &gpui::ClickEvent, _, cx| this.edit_card(&k, edits.clone(), cx))
        };

        // Estado: the column.
        let col_ix = kanban::column_of(card, &self.data.config.columns);
        let col = self.data.config.columns.get(col_ix);
        let status_ctl = {
            let tint = col.map_or(t.text_faint, |c| c.color.map_or(t.text_faint, |a| tint_color(t, kanban::Tint::Argb(a))));
            div()
                .id("kb-sheet-status")
                .h(px(30.))
                .px(t.space_2_5)
                .flex()
                .items_center()
                .gap(t.space_2)
                .rounded(t.radius_sm)
                .border_1()
                .border_color(t.border)
                .cursor_pointer()
                .hover(|s| s.bg(t.surface_raised_hover))
                .child(div().size(px(8.)).rounded_full().bg(tint))
                .child(SharedString::from(col.map_or("—".to_string(), |c| c.label())))
                .child(Icon::new(IconName::ChevronDown).size(t.icon_sm).color(t.text_faint))
                .on_click(cx.listener(|this, ev: &gpui::ClickEvent, _, cx| {
                    this.menu = Some((MenuState::SheetStatus, ev.position()));
                    cx.notify();
                }))
        };
        // Prioridad.
        let mut prio = div().flex().flex_wrap().gap(t.space_1);
        let cur = d.priority.map(kanban::priority_key);
        let level = |p: Option<TaskPriority>| p.map(|p| match p {
            TaskPriority::Highest | TaskPriority::High => "high",
            TaskPriority::Medium => "medium",
            TaskPriority::Low | TaskPriority::Lowest => "low",
        });
        for (i, (stored, text)) in [("", "Ninguna"), ("low", "Baja"), ("medium", "Media"), ("high", "Alta")].into_iter().enumerate() {
            let on = if stored.is_empty() { cur.is_none() } else { level(d.priority) == Some(stored) };
            let p = if stored.is_empty() { None } else { Some(stored) };
            prio = prio.child(qd(format!("kb-sp-{i}").into(), text, on).on_click(edit(&key, vec![Edit::Priority(p)])));
        }
        // Fecha límite.
        let due = d.due_date();
        let mut dates = div().flex().flex_wrap().gap(t.space_1);
        let quick: [(&str, Option<String>); 4] = [
            ("Hoy", Some(task_block::iso_in(today, 0))),
            ("Mañana", Some(task_block::iso_in(today, 1))),
            ("Lunes", Some(task_block::next_week(today))),
            ("Sin fecha", None),
        ];
        for (i, (text, date)) in quick.into_iter().enumerate() {
            let on = if date.is_none() { due.is_none() } else { date == due };
            dates = dates.child(qd(format!("kb-sd-{i}").into(), text, on).on_click(edit(&key, vec![Edit::Due(date)])));
        }
        let overdue = !d.done() && due.as_deref().is_some_and(|x| x < today_iso.as_str());
        let due_line = due.as_deref().and_then(crate::clock::parse_iso).map(|day| {
            div()
                .flex()
                .items_center()
                .gap(t.space_2)
                .text_size(t.text_sm)
                .text_color(t.text)
                .child(SharedString::from(short_date(day, 0)))
                .when(overdue, |d| {
                    d.child(
                        div()
                            .px(t.space_1_5)
                            .py(px(1.))
                            .rounded(t.radius_xs)
                            .border_1()
                            .border_color(t.danger_border)
                            .bg(t.danger_soft)
                            .text_size(t.text_xs)
                            .text_color(t.danger_text)
                            .child("Vencida"),
                    )
                })
                .into_any_element()
        });
        let _ = long_date;
        let date_block = div()
            .flex()
            .flex_col()
            .gap(t.space_1_5)
            .child(dates)
            .children(due_line)
            .child(div().w_full().child(sheet.date.clone()));
        // Asignado.
        let assignee = div()
            .flex()
            .items_center()
            .gap(t.space_2)
            .children(d.assignee.clone().map(|a| Avatar::new(a).size(ControlSize::Sm).diameter(px(22.))))
            .child(div().flex_1().child(sheet.assignee.clone()));
        // Etiquetas.
        let mut tags = div().flex().flex_wrap().items_center().gap(t.space_1_5);
        for (i, tag) in d.tags.iter().enumerate() {
            let k = key.clone();
            let tg = tag.clone();
            tags = tags.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .h(px(24.))
                    .pl(t.space_2)
                    .pr(px(4.))
                    .rounded(t.radius_xs + px(1.))
                    .bg(t.chip)
                    .text_size(t.text_xs)
                    .text_color(t.text_secondary)
                    .child(SharedString::from(format!("#{tag}")))
                    .child(
                        div()
                            .id(("kb-tag-x", i))
                            .size(px(16.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(4.))
                            .cursor_pointer()
                            .hover(|s| s.bg(t.surface_raised_hover))
                            .child(Icon::new(IconName::X).size(t.icon_xs).color(t.text_faint))
                            .on_click(cx.listener(move |this, _, _, cx| this.edit_card(&k, vec![Edit::TagRemove(tg.clone())], cx))),
                    ),
            );
        }
        tags = tags.child(div().w(px(110.)).child(sheet.tag.clone()));
        // Repetición.
        let mut rep = div().flex().flex_wrap().gap(t.space_1);
        let cur_rep = d.recurrence.as_deref();
        for (i, (stored, text)) in [("", "Sin repetición"), ("daily", "Diaria"), ("weekly", "Semanal"), ("monthly", "Mensual"), ("yearly", "Anual")].into_iter().enumerate() {
            let on = if stored.is_empty() { cur_rep.is_none() } else { cur_rep == Some(stored) };
            let v: Option<&'static str> = match stored {
                "daily" => Some("daily"),
                "weekly" => Some("weekly"),
                "monthly" => Some("monthly"),
                "yearly" => Some("yearly"),
                _ => None,
            };
            rep = rep.child(qd(format!("kb-sr-{i}").into(), text, on).on_click(edit(&key, vec![Edit::Recurrence(v)])));
        }
        let toggle = |id: &'static str, on: bool, text: &'static str, mk: fn(bool) -> Edit| {
            let (w, k) = (weak.clone(), key.clone());
            Switch::new(id, on).label(text).on_change(move |v, _, cx| {
                w.update(cx, |b, cx| b.edit_card(&k, vec![mk(v)], cx)).ok();
            })
        };
        // Subtareas.
        let subs = if d.subtasks.is_empty() {
            None
        } else {
            let (n, total) = (d.subtasks.iter().filter(|s| s.done).count(), d.subtasks.len());
            let mut col = div().flex().flex_col().gap(px(2.)).child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .text_size(t.text_meta)
                    .text_color(t.text_faint)
                    .child(SharedString::from(format!("Subtareas {n}/{total}")))
                    .child(
                        div()
                            .w(px(120.))
                            .h(px(4.))
                            .rounded_full()
                            .bg(t.chip)
                            .overflow_hidden()
                            .child(div().h_full().w(gpui::relative(n as f32 / total as f32)).bg(t.accent)),
                    ),
            );
            for (i, s) in d.subtasks.iter().enumerate() {
                let (w, k) = (weak.clone(), key.clone());
                let cb = Checkbox::new(("kb-sub", i), s.done).on_change(move |_, _, cx| {
                    w.update(cx, |b, cx| b.edit_card(&k, vec![Edit::Subtask(i)], cx)).ok();
                });
                col = col.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.space_2_5)
                        .min_h(px(30.))
                        .px(t.space_1)
                        .rounded(t.radius_sm)
                        .text_size(t.text_md)
                        .text_color(if s.done { t.text_faint } else { t.text })
                        .when(s.done, |d| d.line_through())
                        .child(cb)
                        .child(SharedString::from(s.title.clone())),
                );
            }
            Some(col.into_any_element())
        };
        let crumb = card.page.as_ref().map(|p| p.1.clone()).or_else(|| self.data.subtitle.clone());
        let body = div()
            .id("kb-sheet-body")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&sheet.scroll)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(t.space_3_5)
                    .px(t.space_4 + t.space_0_5)
                    .pt(t.space_4)
                    .pb(t.space_4 + t.space_0_5)
                    .children(crumb.map(|c| {
                        div()
                            .flex()
                            .items_center()
                            .gap(t.space_1_5)
                            .text_size(t.text_meta)
                            .text_color(t.text_faint)
                            .child(Icon::new(IconName::FileText).size(t.icon_sm).color(t.text_faint))
                            .child(SharedString::from(c))
                            .child("/")
                            .child("Tarea")
                    }))
                    .child(div().min_h(px(34.)).font_family(t.serif.clone()).text_size(t.text_h2).child(sheet.title.clone()))
                    .child(row(label(IconName::CircleCheck, "Estado").into_any_element(), status_ctl.into_any_element()))
                    .child(row(label(IconName::Target, "Prioridad").into_any_element(), prio.into_any_element()))
                    .child(row(label(IconName::Calendar, "Fecha límite").into_any_element(), date_block.into_any_element()))
                    .child(row(label(IconName::User, "Asignado").into_any_element(), assignee.into_any_element()))
                    .child(row(label(IconName::Tag, "Etiquetas").into_any_element(), tags.into_any_element()))
                    .child(row(label(IconName::RefreshCw, "Repetición").into_any_element(), rep.into_any_element()))
                    .child(row(label(IconName::Bell, "Recordatorio").into_any_element(), toggle("kb-sheet-rem", d.reminder, "Recordarme en la fecha límite", Edit::Reminder).into_any_element()))
                    .child(row(label(IconName::Lock, "Bloqueada").into_any_element(), toggle("kb-sheet-blk", d.blocked, "No se puede avanzar", Edit::Blocked).into_any_element()))
                    .children(subs),
            );
        let foot = {
            let (w1, w2, k1, k2) = (weak.clone(), weak.clone(), key.clone(), key.clone());
            let btn = |id: &'static str, icon: IconName, text: &'static str, danger: bool| {
                let (fg, bd) = if danger { (t.danger_text, t.danger_border) } else { (t.text, t.border) };
                div()
                    .id(id)
                    .h(px(30.))
                    .px(t.space_3)
                    .flex()
                    .items_center()
                    .gap(t.space_1_5 + px(1.))
                    .rounded(t.radius_sm)
                    .border_1()
                    .border_color(bd)
                    .text_size(t.text_sm)
                    .text_color(fg)
                    .cursor_pointer()
                    .hover(|s| s.bg(if danger { t.danger_soft } else { t.surface_raised_hover }))
                    .child(Icon::new(icon).size(t.icon_sm).color(if danger { t.danger } else { t.text_secondary }))
                    .child(text)
            };
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(t.space_2)
                .px(t.space_3_5)
                .py(t.space_2_5)
                .border_t_1()
                .border_color(t.border_subtle)
                .child(btn("kb-sheet-open", IconName::ArrowUpRight, "Abrir en la página", false).on_click(move |_, _, cx| {
                    w1.update(cx, |_, cx| cx.emit(BoardEvent::OpenPage { key: k1.clone() })).ok();
                }))
                .child(div().flex_1())
                .when(self.host == Host::Page, |d| {
                    d.child(btn("kb-sheet-del", IconName::Trash2, "Borrar tarea", true).on_click(move |_, _, cx| {
                        w2.update(cx, |_, cx| cx.emit(BoardEvent::Delete { key: k2.clone() })).ok();
                    }))
                })
        };
        let vp = window.viewport_size();
        let width = if maximized { px(SHEET_MAX_W) } else { px(SHEET_W) }.min(vp.width);
        let panel = div()
            .id("kb-sheet")
            .size_full()
            .bg(t.surface_raised)
            .border_color(t.border_strong)
            .shadow(t.shadow_raised())
            .flex()
            .flex_col()
            .overflow_hidden()
            .capture_any_mouse_down(|_, window, _| window.prevent_default())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .when(!narrow, |d| d.border_l_1())
            .when(narrow, |d| d.border_t_1().rounded_t(t.radius_lg))
            .child(head)
            .child(body)
            .child(foot);
        let (edge, dist) = if narrow { (Edge::Bottom, px(28.)) } else { (Edge::Right, px(24.)) };
        let panel = present(&self.sheet_presence, panel, "kb-sheet-pres", t, edge, dist, cx)?;
        // Over the whole window, at its right edge (a bottom sheet when narrow).
        let (at, anchor, w, h) = if narrow {
            (gpui::point(px(0.), vp.height), gpui::Anchor::BottomLeft, vp.width, vp.height * 0.84)
        } else {
            (gpui::point(vp.width, px(0.)), gpui::Anchor::TopRight, width, vp.height)
        };
        Some(
            gpui::deferred(gpui::anchored().position(at).anchor(anchor).child(div().w(w).h(h).child(panel)))
                .with_priority(4)
                .into_any_element(),
        )
    }

    // ------------------------------------------------------------------ menus

    pub(crate) fn render_menu(&self, t: &Tokens, cx: &Context<Self>) -> Option<AnyElement> {
        let (state, at) = self.menu.clone()?;
        let weak = cx.entity().downgrade();
        let close = {
            let w = weak.clone();
            move |_: &mut Window, cx: &mut gpui::App| {
                w.update(cx, |b, cx| {
                    if b.menu.take().is_some() {
                        cx.notify();
                    }
                })
                .ok();
            }
        };
        let item = |id: SharedString, icon: Option<IconName>, text: String, checked: bool, danger: bool, act: Box<dyn Fn(&mut BoardView, &mut Window, &mut Context<BoardView>)>| {
            let w = weak.clone();
            let (fg, ic) = if danger { (t.danger_text, t.danger) } else { (t.text, t.text_secondary) };
            let hover = if danger { t.danger_soft } else { t.surface_raised_hover };
            div()
                .id(id)
                .h(t.tree_row)
                .px(t.space_2)
                .flex()
                .items_center()
                .gap(t.space_2)
                .rounded(t.radius_sm)
                .text_size(t.text_sm)
                .text_color(fg)
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .children(icon.map(|i| Icon::new(i).size(t.icon_md).color(ic)))
                .child(div().flex_1().truncate().child(SharedString::from(text)))
                .children(checked.then(|| Icon::new(IconName::Check).size(t.icon_sm).color(t.accent)))
                .on_click(move |_, window, cx| {
                    w.update(cx, |b, cx| {
                        b.menu = None;
                        act(b, window, cx);
                        cx.notify();
                    })
                    .ok();
                })
                .into_any_element()
        };
        let label = |text: &str| {
            div().px(t.space_2).pt(t.space_1_5).pb(t.space_1).text_size(t.text_xs).font_weight(FontWeight::MEDIUM).text_color(t.text_faint).child(SharedString::from(text.to_string())).into_any_element()
        };
        let sep = || div().h_px().mx(t.space_1).my(t.space_1).bg(t.border_subtle).into_any_element();
        let mut rows: Vec<AnyElement> = Vec::new();
        let cfg = &self.data.config;
        match state {
            MenuState::Group => {
                let choices: &[Group] = if self.host == Host::Hub { &Group::HUB } else { &Group::BLOCK };
                rows.push(label("Agrupar por"));
                for g in choices {
                    let g = *g;
                    rows.push(item(format!("kb-mg-{}", g.stored()).into(), None, g.label().into(), cfg.group == g, false, Box::new(move |b, _, cx| b.config_edit(ConfigEdit::Group(g), cx))));
                }
            }
            MenuState::Sort => {
                rows.push(label("Ordenar por"));
                for s in Sort::ALL {
                    rows.push(item(format!("kb-ms-{}", s.stored()).into(), None, s.label().into(), cfg.sort == s, false, Box::new(move |b, _, cx| b.config_edit(ConfigEdit::Sort(s), cx))));
                }
            }
            MenuState::Filter => {
                rows.push(label("Mostrar"));
                for p in Preset::ALL {
                    rows.push(item(format!("kb-mf-{}", p as usize).into(), None, p.label().into(), self.preset == p, false, Box::new(move |b, _, cx| b.set_preset(p, cx))));
                }
            }
            MenuState::Options | MenuState::Hidden => {
                let on = cfg.show_done;
                rows.push(item("kb-mo-done".into(), Some(IconName::Eye), "Mostrar tareas hechas".into(), on, false, Box::new(move |b, _, cx| b.config_edit(ConfigEdit::ShowDone(!on), cx))));
                rows.push(item("kb-mo-col".into(), Some(IconName::Plus), "Añadir columna".into(), false, false, Box::new(|b, _, cx| b.add_column(cx))));
                let hidden: Vec<_> = cfg.columns.iter().filter(|c| c.hidden).collect();
                if !hidden.is_empty() {
                    rows.push(sep());
                    rows.push(label("Columnas ocultas"));
                    for c in hidden {
                        let id = c.id.clone();
                        rows.push(item(format!("kb-mh-{id}").into(), Some(IconName::Eye), format!("Mostrar «{}»", c.label()), false, false, Box::new(move |b, _, cx| b.config_edit(ConfigEdit::Hide(id.clone(), false), cx))));
                    }
                }
            }
            MenuState::SheetStatus => {
                let key = self.sheet.as_ref().map(|s| s.key.clone()).unwrap_or_default();
                let cur = self.card(&key).map(|c| kanban::column_of(c, &cfg.columns));
                rows.push(label("Estado"));
                for (i, c) in cfg.columns.iter().enumerate() {
                    let (id, k) = (c.id.clone(), key.clone());
                    rows.push(item(format!("kb-mst-{i}").into(), None, c.label(), cur == Some(i), false, Box::new(move |b, _, cx| {
                        b.edit_card(&k, vec![Edit::Column { id: id.clone(), status: task_block::column_status(&id) }], cx)
                    })));
                }
            }
            MenuState::Lane(lane) => {
                let Some((i, col)) = cfg.columns.iter().enumerate().find(|(_, c)| c.id == lane) else { return None };
                let n = cfg.columns.len();
                let id = lane.clone();
                rows.push(item("kb-ml-rename".into(), Some(IconName::Pencil), "Renombrar".into(), false, false, {
                    let id = id.clone();
                    Box::new(move |b, window, cx| b.begin_rename(&id, window, cx))
                }));
                // Colour swatches.
                let palette = [t.text_faint, t.info, t.success, t.warning, t.danger, t.violet, t.accent];
                let mut sw = div().flex().gap(t.space_1_5 + px(1.)).px(t.space_2).py(t.space_1_5);
                for (j, c) in palette.into_iter().enumerate() {
                    let on = col.color == Some(to_argb(c));
                    let (w, id) = (weak.clone(), id.clone());
                    sw = sw.child(
                        div()
                            .id(("kb-sw", j))
                            .size(px(20.))
                            .rounded_full()
                            .bg(c)
                            .cursor_pointer()
                            .when(on, |d| {
                                d.shadow(vec![
                                    gpui::BoxShadow { color: t.surface_raised.into(), offset: gpui::point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(2.), inset: false },
                                    gpui::BoxShadow { color: c.into(), offset: gpui::point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(3.5), inset: false },
                                ])
                            })
                            .on_click(move |_, _, cx| {
                                w.update(cx, |b, cx| {
                                    b.menu = None;
                                    b.config_edit(ConfigEdit::Recolor(id.clone(), to_argb(c)), cx);
                                    cx.notify();
                                })
                                .ok();
                            }),
                    );
                }
                rows.push(label("Color"));
                rows.push(sw.into_any_element());
                // Work-in-progress limit stepper.
                let limit = col.limit;
                let step = |id: &'static str, icon: IconName, to: Option<u32>, col: String| {
                    let w = weak.clone();
                    div()
                        .id(id)
                        .size(px(26.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(t.radius_sm)
                        .cursor_pointer()
                        .hover(|s| s.bg(t.surface_raised_hover))
                        .child(Icon::new(icon).size(t.icon_sm).color(t.text_secondary))
                        .on_click(move |_, _, cx| {
                            w.update(cx, |b, cx| b.config_edit(ConfigEdit::Limit(col.clone(), to), cx)).ok();
                        })
                };
                rows.push(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.space_2)
                        .px(t.space_2)
                        .h(t.tree_row)
                        .text_size(t.text_sm)
                        .child(Icon::new(IconName::Layers).size(t.icon_md).color(t.text_secondary))
                        .child(div().flex_1().child("Límite de tareas"))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .rounded(t.radius_sm)
                                .border_1()
                                .border_color(t.border)
                                .bg(t.surface_sunken)
                                .child(step("kb-lim-dec", IconName::Minus, limit.and_then(|n| n.checked_sub(1)).filter(|n| *n > 0), id.clone()))
                                .child(div().min_w(px(26.)).text_center().text_color(t.text_strong).child(SharedString::from(limit.map_or("—".to_string(), |n| n.to_string()))))
                                .child(step("kb-lim-inc", IconName::Plus, Some(limit.map_or(1, |n| n + 1)), id.clone())),
                        )
                        .into_any_element(),
                );
                rows.push(sep());
                let collapsed = col.collapsed;
                rows.push(item("kb-ml-collapse".into(), Some(IconName::PanelLeftClose), if collapsed { "Expandir".into() } else { "Contraer".into() }, false, false, {
                    let id = id.clone();
                    Box::new(move |b, _, cx| b.config_edit(ConfigEdit::Collapse(id.clone(), !collapsed), cx))
                }));
                rows.push(item("kb-ml-hide".into(), Some(IconName::Eye), "Ocultar".into(), false, false, {
                    let id = id.clone();
                    Box::new(move |b, _, cx| b.config_edit(ConfigEdit::Hide(id.clone(), true), cx))
                }));
                if i > 0 {
                    let id = id.clone();
                    rows.push(item("kb-ml-left".into(), Some(IconName::ArrowLeft), "Mover a la izquierda".into(), false, false, Box::new(move |b, _, cx| b.config_edit(ConfigEdit::Shift(id.clone(), -1), cx))));
                }
                if i + 1 < n {
                    let id = id.clone();
                    rows.push(item("kb-ml-right".into(), Some(IconName::ArrowRight), "Mover a la derecha".into(), false, false, Box::new(move |b, _, cx| b.config_edit(ConfigEdit::Shift(id.clone(), 1), cx))));
                }
                if n > 1 {
                    rows.push(sep());
                    let id = id.clone();
                    rows.push(item("kb-ml-del".into(), Some(IconName::Trash2), "Eliminar columna".into(), false, true, Box::new(move |b, _, cx| b.config_edit(ConfigEdit::RemoveColumn(id.clone()), cx))));
                }
            }
        }
        let menu = div()
            .w(t.menu_width)
            .p(t.space_1)
            .rounded(t.radius_md)
            .bg(t.surface_raised)
            .border_1()
            .border_color(t.border)
            .shadow(t.shadow_raised())
            .flex()
            .flex_col()
            .children(rows);
        // Without this a real mouse press moves the focus away from the page and closes the menu
        // before the button is released.
        let menu = div().capture_any_mouse_down(|_, window, _| window.prevent_default()).child(menu);
        let _ = (mix, Status::Todo);
        Some(floating(at, menu, close, cx))
    }
}

#[allow(dead_code)]
fn unused(_: Pixels, _: Point<Pixels>, _: &Card) {}
