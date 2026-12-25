//! The «Propios» section of the calendar's side column: create, rename, recolour, show only one and
//! delete the notebook's own calendars (mockup, section 9). Every change offers «Deshacer».
//!
//! A child module of `calendar_view` (it reads the screen's state directly).

use std::cell::Cell;
use std::rc::Rc;

use folio_i18n::tr;
use folio_core::calendar::{Calendar, model::PALETTE};
use folio_ui::motion::{Presence, pop_in, replay_id, slide_in};
use folio_ui::motion::Edge;
use folio_ui::overlays::floating_presence;
use folio_ui::prelude::*;
use folio_ui::{Tokens, tokens};
use gpui::{
    AnyElement, ClickEvent, Context, Entity, FontWeight, InteractiveElement, IntoElement, MouseButton, MouseDownEvent, ParentElement, Pixels, Point,
    ScrollHandle, SharedString, StatefulInteractiveElement, Styled, Subscription, Window, canvas, div, point, px,
};
use gpui::{AppContext as _, prelude::FluentBuilder as _};

use super::{CalEvent, CalUndo, CalendarScreen, cal_color};
use crate::cal_data;
use crate::field::{FieldEvent, TextField};

/// Names of the palette keys, as the colour menu says them.
pub fn color_name(key: &str) -> &'static str {
    use folio_i18n::tr_static;
    match key {
        "info" => tr_static!("cal-own-color-info"),
        "warning" => tr_static!("cal-own-color-warning"),
        "danger" => tr_static!("cal-own-color-danger"),
        "violet" => tr_static!("cal-own-color-violet"),
        "success" => tr_static!("cal-own-color-success"),
        "neutral" => tr_static!("cal-own-color-neutral"),
        _ => tr_static!("cal-own-color-moss"),
    }
}

/// The first palette colour no calendar uses yet (or the next one round).
pub fn free_color(cals: &[Calendar]) -> &'static str {
    PALETTE.iter().copied().find(|k| !cals.iter().any(|c| c.color == *k)).unwrap_or(PALETTE[cals.len() % PALETTE.len()])
}

/// Why a name cannot be used (`None`: it can). `except`: the calendar being renamed.
pub fn name_problem(cals: &[Calendar], name: &str, except: Option<&str>) -> Option<&'static str> {
    let n = name.trim();
    if n.is_empty() {
        return Some(folio_i18n::tr_static!("cal-own-name-empty"));
    }
    let low = n.to_lowercase();
    if cals.iter().any(|c| Some(c.id.as_str()) != except && c.name.trim().to_lowercase() == low) {
        return Some(folio_i18n::tr_static!("cal-own-name-taken"));
    }
    None
}

/// Calendars after «Mostrar solo este» (or back to all of them when it already was the only one).
pub fn solo(cals: &[Calendar], id: &str) -> (Vec<Calendar>, bool) {
    let only = cals.iter().all(|c| c.visible == (c.id == id));
    let out = cals.iter().map(|c| Calendar { visible: only || c.id == id, ..c.clone() }).collect();
    (out, !only)
}

struct Creating {
    field: Entity<TextField>,
    color: String,
    hint: Option<&'static str>,
}

struct Deleting {
    id: String,
    /// Where its events go; `None`: deleted with it.
    move_to: Option<String>,
    /// (events, of them recurring), read when the dialog opens.
    count: Option<(usize, usize)>,
}

pub(super) struct Own {
    creating: Option<Creating>,
    renaming: Option<(String, Entity<TextField>)>,
    field_sub: Option<Subscription>,
    menu: Option<String>,
    menu_pos: Point<Pixels>,
    menu_presence: Presence,
    menu_colors: bool,
    del: Option<Deleting>,
    /// A calendar just created: its row slides in.
    fresh: Option<String>,
    /// The side column, and whether the question just opened still has to be brought into sight.
    pub(super) scroll: ScrollHandle,
    reveal: Rc<Cell<bool>>,
    epoch: usize,
}

impl Default for Own {
    fn default() -> Self {
        Self {
            creating: None,
            renaming: None,
            field_sub: None,
            menu: None,
            menu_pos: point(px(0.), px(0.)),
            menu_presence: Presence::new(false),
            menu_colors: false,
            del: None,
            fresh: None,
            scroll: ScrollHandle::new(),
            reveal: Rc::default(),
            epoch: 0,
        }
    }
}

impl Own {
    /// A field of the section has the keyboard, or a layer is open: the calendar's own keys wait.
    pub fn busy(&self) -> bool {
        self.creating.is_some() || self.renaming.is_some() || self.menu_presence.is_open() || self.del.is_some()
    }
}

impl CalendarScreen {
    fn cals(&self) -> Vec<Calendar> {
        self.data.as_ref().map(|d| d.calendars.clone()).unwrap_or_default()
    }

    /// Escape inside the section: the innermost thing closes. Returns whether something did.
    pub(super) fn own_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.own.del.is_some() {
            self.close_cal_delete(cx);
        } else if self.own.menu_presence.is_open() {
            self.close_cal_menu(cx);
        } else if self.own.renaming.is_some() {
            self.end_field(window, cx);
        } else if self.own.creating.is_some() {
            self.end_field(window, cx);
        } else {
            return false;
        }
        true
    }

    fn end_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.own.creating = None;
        self.own.renaming = None;
        self.own.field_sub = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    // ------------------------------------------------------------ create

    pub(super) fn open_creator(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.locked {
            return;
        }
        if self.own.creating.is_some() {
            self.end_field(window, cx);
            return;
        }
        self.own.renaming = None;
        let field = cx.new(|cx| TextField::plain("cal-new-name", folio_i18n::tr_static!("cal-own-name-placeholder"), cx).max_chars(40));
        field.update(cx, |f, cx| f.focus(window, cx));
        self.own.field_sub = Some(cx.subscribe_in(&field, window, |this, _, ev: &FieldEvent, window, cx| match ev {
            FieldEvent::Submit => this.create_calendar(window, cx),
            FieldEvent::Escape => this.end_field(window, cx),
            FieldEvent::Changed => {
                if let Some(c) = &mut this.own.creating
                    && c.hint.take().is_some()
                {
                    cx.notify();
                }
            }
        }));
        let color = free_color(&self.cals()).to_string();
        self.own.creating = Some(Creating { field, color, hint: None });
        self.own.epoch += 1;
        cx.notify();
    }

    fn create_calendar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let cals = self.cals();
        let Some(c) = &mut self.own.creating else { return };
        let name = c.field.read(cx).value().trim().to_string();
        if let Some(p) = name_problem(&cals, &name, None) {
            c.hint = Some(p);
            c.field.update(cx, |f, cx| f.fail(cx));
            cx.notify();
            return;
        }
        let cal = Calendar {
            id: format!("cal_{}", crate::ids::uuid_v4()),
            name: name.clone(),
            color: c.color.clone(),
            visible: true,
            sort: cals.iter().map(|c| c.sort).max().unwrap_or(0) + 1,
        };
        let id = cal.id.clone();
        self.own.fresh = Some(id.clone());
        if let Some(d) = &mut self.data {
            d.calendars.push(cal.clone());
        }
        self.end_field(window, cx);
        self.write_undoable(
            tr!("cal-own-created", name = name.as_str()),
            None,
            move |w| {
                cal_data::put_calendar(w, cal)?;
                Ok(Some(CalUndo::Calendars { put: vec![], events: vec![], remove: Some(id) }))
            },
            cx,
        );
    }

    // ------------------------------------------------------------ rename, colour, solo

    fn start_cal_rename(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(cur) = self.cals().into_iter().find(|c| c.id == id) else { return };
        self.own.creating = None;
        let field = cx.new(|cx| TextField::plain("cal-rename", folio_i18n::tr_static!("cal-own-rename-placeholder"), cx).max_chars(40));
        field.update(cx, |f, cx| {
            f.set_value(&cur.name, cx);
            f.select_all(cx);
            f.focus(window, cx);
        });
        let target = id.to_string();
        self.own.field_sub = Some(cx.subscribe_in(&field, window, move |this, field, ev: &FieldEvent, window, cx| match ev {
            FieldEvent::Submit => {
                let text = field.read(cx).value().trim().to_string();
                let cals = this.cals();
                if text == cur.name {
                    this.end_field(window, cx);
                } else if name_problem(&cals, &text, Some(&target)).is_some() {
                    field.update(cx, |f, cx| f.fail(cx));
                } else {
                    this.end_field(window, cx);
                    let after = Calendar { name: text.clone(), ..cur.clone() };
                    this.put_calendars(vec![after], vec![cur.clone()], tr!("cal-own-renamed", old = cur.name.as_str(), new = text.as_str()), cx);
                }
            }
            FieldEvent::Escape => this.end_field(window, cx),
            FieldEvent::Changed => {}
        }));
        self.own.renaming = Some((id.to_string(), field));
        cx.notify();
    }

    /// Store `after` at once on screen and in the background; «Deshacer» puts `before` back.
    fn put_calendars(&mut self, after: Vec<Calendar>, before: Vec<Calendar>, message: String, cx: &mut Context<Self>) {
        if let Some(d) = &mut self.data {
            for a in &after {
                if let Some(c) = d.calendars.iter_mut().find(|c| c.id == a.id) {
                    *c = a.clone();
                }
            }
        }
        cx.notify();
        self.write_undoable(
            message,
            None,
            move |w| {
                for c in after {
                    cal_data::put_calendar(w, c)?;
                }
                Ok(Some(CalUndo::Calendars { put: before, events: vec![], remove: None }))
            },
            cx,
        );
    }

    fn set_cal_color(&mut self, id: &str, key: &'static str, cx: &mut Context<Self>) {
        let Some(cur) = self.cals().into_iter().find(|c| c.id == id) else { return };
        if cur.color == key {
            return;
        }
        let after = Calendar { color: key.to_string(), ..cur.clone() };
        self.put_calendars(vec![after], vec![cur.clone()], tr!("cal-own-color-set", name = cur.name.as_str(), color = color_name(key).to_lowercase()), cx);
    }

    fn solo_cal(&mut self, id: &str, cx: &mut Context<Self>) {
        let before = self.cals();
        let Some(name) = before.iter().find(|c| c.id == id).map(|c| c.name.clone()) else { return };
        let (after, only) = solo(&before, id);
        let msg = if only { tr!("cal-own-showing-only", name = name.as_str()) } else { tr!("cal-own-showing-all") };
        self.put_calendars(after, before, msg, cx);
    }

    // ------------------------------------------------------------ menu

    fn open_cal_menu(&mut self, id: &str, at: Point<Pixels>, cx: &mut Context<Self>) {
        if self.locked {
            return;
        }
        self.own.menu = Some(id.to_string());
        self.own.menu_pos = at;
        self.own.menu_colors = false;
        let hold = tokens(cx).motion_base;
        self.own.menu_presence.set(true, hold, cx);
    }

    fn close_cal_menu(&mut self, cx: &mut Context<Self>) {
        if self.own.menu_presence.is_open() {
            let hold = tokens(cx).motion_base;
            self.own.menu_presence.set(false, hold, cx);
        }
    }

    pub(super) fn render_cal_menu(&self, t: &Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        let id = self.own.menu.clone()?;
        let cals = self.cals();
        let cal = cals.iter().find(|c| c.id == id)?.clone();
        let only = cals.iter().all(|c| c.visible == (c.id == id));
        let me = cx.entity();
        let item = |key: &'static str, icon: Option<IconName>, label: String, danger: bool, right: Option<AnyElement>| {
            let hover = if danger { t.danger_soft } else { t.surface_raised_hover };
            folio_ui::tap(SharedString::from(format!("cm-{key}")))
                .h(t.tree_row)
                .flex()
                .items_center()
                .gap(t.space_2)
                .px(t.space_2)
                .rounded(t.radius_sm)
                .cursor_pointer()
                .text_size(t.text_sm)
                .text_color(if danger { t.danger_text } else { t.text })
                .hover(move |s| s.bg(hover))
                .children(icon.map(|i| Icon::new(i).size(t.icon_md).color(if danger { t.danger } else { t.text_secondary }).into_any_element()))
                .when(icon.is_none(), |d| {
                    d.child(div().flex_none().size(t.icon_md).flex().items_center().justify_center().child(div().size(px(10.)).rounded(t.radius_full).bg(cal_color(t, &cal.color))))
                })
                .child(div().flex_1().truncate().child(label))
                .children(right)
        };
        let dot = |c: gpui::Hsla, size: f32| div().flex_none().size(px(size)).rounded(t.radius_full).bg(c);
        let swatches = div().flex().gap(t.space_1_5).px(t.space_2).py(t.space_1_5).children(PALETTE.iter().map(|k| {
            let k: &'static str = k;
            let on = cal.color == k;
            let id2 = id.clone();
            div()
                .id(SharedString::from(format!("cm-sw-{k}")))
                .size(px(20.))
                .rounded(t.radius_full)
                .border_2()
                .border_color(if on { t.text_strong } else { gpui::transparent_black() })
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .child(dot(cal_color(t, k), 14.))
                .on_click(cx.listener(move |this, _, _, cx| this.set_cal_color(&id2, k, cx)))
        }));
        let (i1, i2, i3) = (id.clone(), id.clone(), id.clone());
        let card = div()
            .id("cal-own-menu")
            .occlude()
            .w(px(230.))
            .p(t.space_1)
            .rounded(t.radius_md)
            .bg(t.surface_raised)
            .border_1()
            .border_color(t.border)
            .shadow_md()
            .flex()
            .flex_col()
            .child(div().px(t.space_2).pt(t.space_1_5).pb(t.space_1).text_size(t.text_xs).font_weight(FontWeight::MEDIUM).text_color(t.text_faint).truncate().child(cal.name.clone()))
            .child(item("rename", Some(IconName::Pencil), tr!("cal-own-menu-rename"), false, None).on_click(cx.listener(move |this, _, window, cx| {
                this.close_cal_menu(cx);
                this.start_cal_rename(&i1, window, cx);
            })))
            .child(
                item(
                    "color",
                    None,
                    tr!("cal-own-menu-color"),
                    false,
                    Some(div().text_size(t.text_caption).text_color(t.text_faint).child(color_name(&cal.color)).into_any_element()),
                )
                .child(div())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.own.menu_colors = !this.own.menu_colors;
                    cx.notify();
                })),
            )
            .when(self.own.menu_colors, |d| d.child(slide_in(swatches, "cm-sw", t, Edge::Top, px(4.), t.motion_fast)))
            .child(item("solo", Some(IconName::Eye), if only { tr!("cal-own-menu-show-all") } else { tr!("cal-own-menu-show-only") }, false, None).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.close_cal_menu(cx);
                    this.solo_cal(&i2, cx);
                },
            )))
            .child(div().h_px().mx(t.space_1).my(t.space_1).bg(t.border_subtle))
            .child(item("del", Some(IconName::Trash2), tr!("cal-own-menu-delete"), true, None).on_click(cx.listener(move |this, _, _, cx| {
                this.close_cal_menu(cx);
                this.open_cal_delete(&i3, cx);
            })));
        floating_presence(self.own.menu_pos, card, &self.own.menu_presence, move |_, cx| me.update(cx, |this, cx| this.close_cal_menu(cx)), cx)
    }

    // ------------------------------------------------------------ delete

    fn open_cal_delete(&mut self, id: &str, cx: &mut Context<Self>) {
        let cals = self.cals();
        let move_to = cals.iter().find(|c| c.id != id).map(|c| c.id.clone());
        self.own.del = Some(Deleting { id: id.to_string(), move_to, count: None });
        self.own.reveal.set(true);
        cx.notify();
        // How many events it has (all of them, not only the ones on screen).
        let (db, target) = (self.db.clone(), id.to_string());
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    let store = crate::opener::open_reader(&db)?;
                    let mine: Vec<_> = store.cal_all_events()?.into_iter().filter(|e| e.calendar_id == target).collect();
                    anyhow::Ok((mine.len(), mine.iter().filter(|e| e.data.rrule.is_some()).count()))
                })
                .await;
            this.update(cx, |this, cx| {
                if let (Ok(n), Some(d)) = (res, &mut this.own.del) {
                    d.count = Some(n);
                    this.own.reveal.set(true);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn close_cal_delete(&mut self, cx: &mut Context<Self>) {
        self.own.del = None;
        cx.notify();
    }

    fn confirm_cal_delete(&mut self, cx: &mut Context<Self>) {
        let Some(d) = &self.own.del else { return };
        let (id, move_to) = (d.id.clone(), d.move_to.clone());
        let cals = self.cals();
        let name = cals.iter().find(|c| c.id == id).map(|c| c.name.clone()).unwrap_or_default();
        let to_name = move_to.as_ref().and_then(|m| cals.iter().find(|c| &c.id == m)).map(|c| c.name.clone()).unwrap_or_default();
        self.close_cal_delete(cx);
        if let Some(d) = &mut self.data {
            d.calendars.retain(|c| c.id != id);
        }
        let writer = self.writer.clone();
        cx.spawn(async move |this, cx| {
            let res = cx.background_executor().spawn(async move { cal_data::delete_calendar(&writer, id, move_to.clone()).map(|r| (r, move_to)) }).await;
            this.update(cx, |this, cx| {
                match res {
                    Ok(((cal, events), move_to)) => {
                        let n = events.len();
                        let tail = match (n, move_to) {
                            (0, _) => String::new(),
                            (_, Some(_)) => format!(" · {}", tr!("cal-own-tail-moved", count = n, to = to_name.as_str())),
                            (_, None) => format!(" · {}", tr!("cal-own-tail-removed", count = n)),
                        };
                        cx.emit(CalEvent::Undoable { message: tr!("cal-own-deleted", name = name.as_str(), tail = tail.as_str()), undo: CalUndo::Calendars { put: vec![cal], events, remove: None } });
                    }
                    Err(e) => cx.emit(CalEvent::Error(tr!("cal-own-delete-failed", detail = format!("{e:#}")))),
                }
                this.reload(cx);
            })
            .ok();
        })
        .detach();
    }

    /// What happens with its events, asked under the calendar's own row.
    fn cal_delete_box(&self, t: &Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        let d = self.own.del.as_ref()?;
        let cals = self.cals();
        let cal = cals.iter().find(|c| c.id == d.id)?;
        let others: Vec<&Calendar> = cals.iter().filter(|c| c.id != d.id).collect();
        let close = cx.listener(|this, _: &ClickEvent, _, cx| this.close_cal_delete(cx));
        let card = |title: String, sub: String, body: AnyElement, no: Button, yes: Button| {
            div()
                .flex()
                .flex_col()
                .gap(t.space_2)
                .mx(t.space_1)
                .mb(t.space_1)
                .p(t.space_2_5)
                .rounded(t.radius_md)
                .bg(t.surface_hover)
                .border_1()
                .border_color(t.border_subtle)
                .child(div().text_size(t.text_sm).font_weight(FontWeight::MEDIUM).text_color(t.text_strong).child(title))
                .child(div().text_size(t.text_xs).text_color(t.text_muted).child(sub))
                .child(body)
                .child(div().flex().flex_wrap().justify_end().gap(t.space_1_5).child(no).child(yes))
        };
        let el = if others.is_empty() {
            card(
                tr!("cal-own-cant-delete", name = cal.name.as_str()),
                tr!("cal-own-only-one"),
                div().text_size(t.text_sm).text_color(t.text_muted).child(tr!("cal-own-keep-one")).into_any_element(),
                Button::new("cdel-ok", tr!("cal-own-understood")).sm().ghost().on_click(close),
                Button::new("cdel-new", tr!("cal-own-create-another")).sm().primary().on_click(cx.listener(|this, _, window, cx| {
                    this.close_cal_delete(cx);
                    this.open_creator(window, cx);
                })),
            )
        } else {
            let sub = match d.count {
                None => tr!("cal-own-counting"),
                Some((0, _)) => tr!("cal-own-no-events"),
                Some((n, r)) => {
                    let rep = match r {
                        0 => String::new(),
                        1 => format!(" {}", tr!("cal-own-repeat-one")),
                        r => format!(" {}", tr!("cal-own-repeat-many", n = r)),
                    };
                    tr!("cal-own-has-events", n = n, rep = rep.as_str())
                }
            };
            let has = d.count.is_none_or(|(n, _)| n > 0);
            let radio = |id: &'static str, on: bool, title: String, body: AnyElement| {
                div()
                    .id(id)
                    .flex()
                    .gap(t.space_2_5)
                    .p(t.space_3)
                    .rounded(t.radius_md)
                    .border_1()
                    .border_color(if on { t.accent } else { t.border })
                    .bg(if on { t.surface_hover } else { gpui::transparent_black() })
                    .cursor_pointer()
                    .child(
                        div()
                            .flex_none()
                            .mt(px(2.))
                            .size(px(14.))
                            .rounded(t.radius_full)
                            .border_1()
                            .border_color(if on { t.accent } else { t.border_strong })
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(on, |d| d.child(div().size(px(6.)).rounded(t.radius_full).bg(t.accent))),
                    )
                    .child(div().flex_1().min_w_0().flex().flex_col().gap(t.space_1).child(div().text_size(t.text_sm).font_weight(FontWeight::MEDIUM).text_color(t.text).child(title)).child(body))
            };
            let pills = div().flex().flex_wrap().gap(t.space_1_5).children(others.iter().map(|o| {
                let on = d.move_to.as_deref() == Some(o.id.as_str());
                let oid = o.id.clone();
                div()
                    .id(SharedString::from(format!("cdel-to-{}", o.id)))
                    .flex()
                    .items_center()
                    .gap(t.space_1_5)
                    .px(t.space_2)
                    .py(px(3.))
                    .rounded(t.radius_full)
                    .border_1()
                    .border_color(if on { cal_color(t, &o.color) } else { t.border })
                    .text_size(t.text_xs)
                    .text_color(if on { t.text } else { t.text_muted })
                    .cursor_pointer()
                    .child(div().size(px(8.)).rounded(t.radius_full).bg(cal_color(t, &o.color)))
                    .child(o.name.clone())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(d) = &mut this.own.del {
                            d.move_to = Some(oid.clone());
                            cx.notify();
                        }
                    }))
            }));
            let first = others[0].id.clone();
            let moving = d.move_to.is_some();
            let n = d.count.map(|c| c.0).unwrap_or(0);
            let body: AnyElement = if has {
                div()
                    .flex()
                    .flex_col()
                    .gap(t.space_2)
                    .child(radio("cdel-move", moving, tr!("cal-own-move-to"), pills.into_any_element()).on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(d) = &mut this.own.del
                            && d.move_to.is_none()
                        {
                            d.move_to = Some(first.clone());
                            cx.notify();
                        }
                    })))
                    .child(
                        radio(
                            "cdel-del",
                            !moving,
                            tr!("cal-own-delete-too"),
                            div()
                                .text_size(t.text_xs)
                                .text_color(t.text_faint)
                                .child(tr!("cal-own-delete-note", n = n))
                                .into_any_element(),
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(d) = &mut this.own.del {
                                d.move_to = None;
                                cx.notify();
                            }
                        })),
                    )
                    .into_any_element()
            } else {
                div().text_size(t.text_sm).text_color(t.text_muted).child(tr!("cal-own-remove-note")).into_any_element()
            };
            let ok = Button::new("cdel-go", if moving || !has { tr!("cal-own-delete-calendar") } else { tr!("cal-own-delete-calendar-events") });
            let ok = if moving || !has { ok.primary() } else { ok.danger() };
            card(
                tr!("cal-own-delete-title", name = cal.name.as_str()),
                sub,
                div().flex().flex_col().gap(t.space_2).child(body).child(div().text_size(t.text_xs).text_color(t.text_faint).child(tr!("cal-own-untouched"))).into_any_element(),
                Button::new("cdel-cancel", tr!("common-cancel")).sm().ghost().on_click(close),
                ok.sm().disabled(d.count.is_none()).on_click(cx.listener(|this, _, _, cx| this.confirm_cal_delete(cx))),
            )
        };
        let (scroll, reveal) = (self.own.scroll.clone(), self.own.reveal.clone());
        let el = el.relative().child(
            canvas(
                move |b, window, _| {
                    let view = scroll.bounds();
                    if reveal.take() && b.bottom() > view.bottom() {
                        let down = (b.bottom() - view.bottom() + px(8.)).min(b.top() - view.top());
                        scroll.set_offset(scroll.offset() - point(px(0.), down));
                        window.request_animation_frame();
                    }
                },
                |_, _, _, _| (),
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        );
        Some(slide_in(el, SharedString::from(format!("cal-own-del-{}", d.id)), t, Edge::Top, px(6.), t.motion_base).into_any_element())
    }

    // ------------------------------------------------------------ the section

    /// «Propios»: its heading with «+», the box to create one and a row per calendar.
    pub(super) fn own_section(&self, t: &Tokens, count_of: &dyn Fn(&str) -> usize, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = Vec::new();
        let cals = self.cals();
        out.push(
            div()
                .flex()
                .items_center()
                .px(t.space_2)
                .pt(t.space_3)
                .pb(t.space_1)
                .child(div().flex_1().text_size(t.text_2xs).font_weight(FontWeight::MEDIUM).text_color(t.text_faint).child(tr!("cal-own-own-header")))
                .child(
                    IconButton::new("cal-own-add", IconName::Plus)
                        .sm()
                        .tooltip(tr!("cal-own-create-tip"))
                        .disabled(self.locked)
                        .on_click(cx.listener(|this, _, window, cx| this.open_creator(window, cx))),
                )
                .into_any_element(),
        );
        if let Some(c) = &self.own.creating {
            let sw = div().flex().gap(t.space_1).children(PALETTE.iter().map(|k| {
                let k: &'static str = k;
                let on = c.color == k;
                div()
                    .id(SharedString::from(format!("cn-sw-{k}")))
                    .size(px(18.))
                    .rounded(t.radius_full)
                    .border_2()
                    .border_color(if on { t.text_strong } else { gpui::transparent_black() })
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .child(div().size(px(12.)).rounded(t.radius_full).bg(cal_color(t, k)))
                    // The name field keeps the keyboard (Intro still creates).
                    .capture_any_mouse_down(|_, window, _| window.prevent_default())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(c) = &mut this.own.creating {
                            c.color = k.to_string();
                            cx.notify();
                        }
                    }))
            }));
            let boxed = div()
                .flex()
                .flex_col()
                .gap(t.space_2)
                .mx(t.space_1)
                .mb(t.space_1)
                .p(t.space_2)
                .rounded(t.radius_md)
                .bg(t.surface_hover)
                .border_1()
                .border_color(t.border_subtle)
                .child(c.field.clone())
                .child(sw)
                .children(c.hint.map(|h| div().text_size(t.text_xs).text_color(t.danger_text).child(h)))
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(t.space_1_5)
                        .child(Button::new("cn-cancel", tr!("common-cancel")).ghost().sm().on_click(cx.listener(|this, _, window, cx| this.end_field(window, cx))))
                        .child(Button::new("cn-ok", tr!("common-create")).primary().sm().on_click(cx.listener(|this, _, window, cx| this.create_calendar(window, cx)))),
                );
            out.push(slide_in(boxed, replay_id("cal-own-new", self.own.epoch), t, Edge::Top, px(6.), t.motion_base).into_any_element());
        }
        for c in &cals {
            if let Some((rid, field)) = &self.own.renaming
                && *rid == c.id
            {
                out.push(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.space_2)
                        .px(t.space_2)
                        .child(div().flex_none().size(t.checkbox_size - px(4.)).rounded(t.radius_xs).bg(cal_color(t, &c.color)))
                        .child(div().flex_1().child(field.clone()))
                        .into_any_element(),
                );
                continue;
            }
            let (id, mid, rid) = (c.id.clone(), c.id.clone(), c.id.clone());
            let group = SharedString::from(format!("own-{}", c.id));
            let menu_open = self.own.menu.as_deref() == Some(c.id.as_str()) && self.own.menu_presence.is_open();
            let row = self
                .side_row(SharedString::from(format!("sc-{}", c.id)), cal_color(t, &c.color), c.name.clone(), c.visible, None, Some(count_of(&c.id)), t)
                .flex_1()
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_calendar(&id, cx)))
                .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, _, cx| this.open_cal_menu(&rid, ev.position, cx)));
            let more = folio_ui::tap(SharedString::from(format!("sm-{}", c.id)))
                .flex_none()
                .size(t.control_sm)
                .flex()
                .items_center()
                .justify_center()
                .rounded(t.radius_sm)
                .cursor_pointer()
                .when(!menu_open, |d| d.opacity(folio_ui::touch::faint()).group_hover(group.clone(), |s| s.opacity(1.)))
                .hover(|s| s.bg(t.surface_hover))
                .child(Icon::new(IconName::Ellipsis).size(t.icon_sm).color(t.text_muted))
                .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.open_cal_menu(&mid, ev.position, cx);
                }));
            let line = div().group(group).flex().items_center().child(row).when(!self.locked, |d| d.child(more));
            if self.own.fresh.as_deref() == Some(c.id.as_str()) {
                out.push(pop_in(line, SharedString::from(format!("own-fresh-{}", c.id)), t).into_any_element());
            } else {
                out.push(line.into_any_element());
            }
            if self.own.del.as_ref().is_some_and(|d| d.id == c.id) {
                out.extend(self.cal_delete_box(t, cx));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cal(id: &str, name: &str, color: &str, visible: bool) -> Calendar {
        Calendar { id: id.into(), name: name.into(), color: color.into(), visible, sort: 0 }
    }

    #[test]
    fn cal_own_names_colors_and_solo() {
        let cals = vec![cal("a", "Personal", "info", true), cal("b", "Trabajo", "warning", true)];
        assert_eq!(name_problem(&cals, "  ", None), Some("Ponle un nombre al calendario."));
        assert_eq!(name_problem(&cals, "trabajo ", None), Some("Ya hay un calendario con ese nombre."));
        assert_eq!(name_problem(&cals, "Trabajo", Some("b")), None);
        assert_eq!(name_problem(&cals, "Viajes", None), None);
        assert_eq!(free_color(&cals), "accent");

        let (after, only) = solo(&cals, "b");
        assert!(only);
        assert_eq!(after.iter().map(|c| c.visible).collect::<Vec<_>>(), vec![false, true]);
        let (back, only) = solo(&after, "b");
        assert!(!only);
        assert!(back.iter().all(|c| c.visible));
    }
}
