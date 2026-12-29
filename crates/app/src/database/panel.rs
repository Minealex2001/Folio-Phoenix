//! A panel: other views of the same database in a grid (`folio_core::database::panel`). Each one is a [`DatabaseView`]
//! of its own that shows only its view; what it changes is written by the panel, so it is one undo step of the page.

use folio_core::database::{ViewType, panel};
use folio_i18n::tr;
use folio_ui::{IconName, Tokens};
use gpui::{AnyElement, AppContext, Context, Entity, MouseButton, MouseDownEvent, ParentElement, Render, SharedString, Styled, Subscription, Window, div, point, prelude::*, px, relative};

use super::ui;
use super::view::{DatabaseView, DbEvent, Pop};

/// Less than this, one view under another.
const NARROW: f32 = 560.;
/// Rows of a view in a panel, before asking for more.
pub(super) const ROWS: usize = 8;

/// What a view that is in a panel knows of it.
pub(super) struct Within {
    /// The view it shows.
    pub view: String,
    /// The view shown by the block (the panel): what is written says that one.
    pub outer: Option<String>,
    /// The panel does not let it change.
    pub held: bool,
}

/// The views of the panel shown.
#[derive(Default)]
pub(super) struct Tiles {
    all: Vec<(String, Entity<DatabaseView>, Subscription)>,
    /// The one whose chart is being set up.
    options: Option<String>,
    /// The one being widened: where it started, and the columns it has now.
    pub widen: Option<Widen>,
}

pub(super) struct Widen {
    id: String,
    start: f32,
    from: u8,
    now: u8,
}

/// A view carried to another place of its panel.
#[derive(Clone)]
struct Carried(String, SharedString);

impl Render for Carried {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = folio_ui::tokens(cx).clone();
        div().px(t.space_3).h(t.control_md).flex().items_center().gap(t.space_2).rounded(t.radius_md).bg(t.surface_raised).border_1().border_color(t.accent_border).shadow(t.shadow_raised()).text_size(t.text_sm).text_color(t.text_strong).child(self.1.clone())
    }
}

impl Tiles {
    /// The view whose chart is being set up, if the panel is no longer what is shown.
    pub(super) fn take_options(&mut self) -> Option<Entity<DatabaseView>> {
        let id = self.options.take()?;
        self.all.iter().find(|(t, ..)| *t == id).map(|(_, e, _)| e.clone())
    }
}

impl DatabaseView {
    /// The views of the panel, made and dropped to match it, and with what it says now.
    fn sync_tiles(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.active().clone();
        self.tiles.all.retain(|(id, ..)| view.panel.iter().any(|t| t.view == *id));
        let outer = self.db().active_view_id.clone();
        for t in &view.panel {
            let within = || Within { view: t.view.clone(), outer: outer.clone(), held: view.locked };
            if !self.tiles.all.iter().any(|(id, ..)| *id == t.view) {
                let (source, place) = (self.source().to_string(), self.place().map(str::to_string));
                let e = cx.new(|cx| DatabaseView::within(&source, place, within(), window, cx));
                let id = t.view.clone();
                let sub = cx.subscribe_in(&e, window, move |this, _, ev: &DbEvent, window, cx| this.on_tile(&id, ev, window, cx));
                self.tiles.all.push((t.view.clone(), e, sub));
            }
            let Some(e) = self.tile(&t.view) else { continue };
            let (source, place, host, asked) = (self.source().to_string(), self.place().map(str::to_string), self.host.clone(), self.search_text.clone());
            let around = self.around.clone();
            e.update(cx, |v, cx| {
                v.set_within(within());
                v.set_host(host, cx);
                v.set_around(around, cx);
                v.set_source(&source, place, cx);
                if v.search_text != asked {
                    v.search_text = asked;
                    cx.notify();
                }
            });
        }
    }

    fn tile(&self, id: &str) -> Option<Entity<DatabaseView>> {
        self.tiles.all.iter().find(|(t, ..)| t == id).map(|(_, e, _)| e.clone())
    }

    /// The view of the panel whose chart is being set up.
    pub(super) fn tile_of_options(&self) -> Option<Entity<DatabaseView>> {
        self.tiles.options.as_deref().and_then(|id| self.tile(id))
    }

    fn on_tile(&mut self, id: &str, ev: &DbEvent, _: &mut Window, cx: &mut Context<Self>) {
        match ev {
            DbEvent::Write(text) => self.adopt(text, cx),
            DbEvent::Row(row) => self.open_sheet(row, cx),
            DbEvent::Options(on) => {
                if *on {
                    if let Some(e) = self.tile_of_options().filter(|_| self.tiles.options.as_deref() != Some(id)) {
                        self.tiles.options = None;
                        e.update(cx, |v, cx| v.toggle_chart_panel(false, cx));
                    }
                    self.tiles.options = Some(id.to_string());
                }
                // (it stays known while its column goes away)
                if self.tiles.options.as_deref() == Some(id) {
                    cx.emit(DbEvent::Options(*on));
                }
            }
            DbEvent::OpenPage { page_id, block, new_tab } => cx.emit(DbEvent::OpenPage { page_id: page_id.clone(), block: block.clone(), new_tab: *new_tab }),
            DbEvent::Name(g) => cx.emit(DbEvent::Name(g.clone())),
            DbEvent::Title(_) | DbEvent::Fullscreen(_) => {}
        }
        cx.notify();
    }

    pub(super) fn render_panel(&mut self, t: &Tokens, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.sync_tiles(window, cx);
        let view = self.active().clone();
        let wide = f32::from(self.wide.get());
        let narrow = t.phone.is_some() || (wide > 0. && wide < NARROW);
        let mut db = self.db().clone();
        if let Some(w) = &self.tiles.widen {
            db.widen_tile(&view.id, &w.id, w.now);
        }
        let gap = t.space_3;
        let mut grid = div().w_full().flex().flex_col().gap(gap).pt(t.space_1).pb(t.space_2);
        for row in db.panel_rows(&view.id, narrow) {
            let mut line = div().flex().mx(-gap / 2.);
            for (n, v) in row {
                let Some(e) = self.tile(&v.id) else { continue };
                // The width goes to where it is going, not in steps.
                let share = folio_ui::motion::glided(SharedString::from(format!("db-tile-w-{}", v.id)), t, n as f32 / panel::GRID as f32, t.motion_base, 0., window, cx);
                line = line.child(div().flex_none().w(relative(share)).px(gap / 2.).flex().child(self.tile_card(t, v, n, e, narrow || view.locked, cx)));
            }
            grid = grid.child(line);
        }
        let empty = view.panel.is_empty();
        if empty {
            grid = grid.child(div().py(t.space_6).flex().justify_center().text_size(t.text_sm).text_color(t.text_faint).child(tr!("editor-db-ui-panel-empty")));
        }
        if !view.locked {
            let add = ui::tool(t, "db-panel-add", IconName::Plus, Some(tr!("editor-db-ui-panel-add").into()), false).on_mouse_down(MouseButton::Left, cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                this.open_pop(Pop::AddTile, ev.position + point(px(0.), px(14.)), window, cx);
            }));
            grid = grid.child(div().flex().when(empty, |d| d.justify_center()).child(add));
        }
        let full = self.full;
        div().id("db-panel").w_full().when(full, |d| d.h_full().overflow_y_scroll()).child(grid).into_any_element()
    }

    /// A view of the panel in its card: its name (held, it is carried to another place), its options and what it shows.
    fn tile_card(&self, t: &Tokens, v: &folio_core::database::View, now: u8, e: Entity<DatabaseView>, still: bool, cx: &mut Context<Self>) -> AnyElement {
        let id = v.id.clone();
        let group = SharedString::from(format!("db-tile-{id}"));
        let name = SharedString::from(v.name.clone());
        let (accent, soft) = (t.accent_border, t.accent_faint);
        let options = {
            let e = e.clone();
            ui::tool(t, SharedString::from(format!("db-tile-opts-{id}")), IconName::Ellipsis, None, false).tooltip(folio_ui::prelude::Tooltip::text(tr!("editor-db-ui-view"))).on_mouse_down(MouseButton::Left, move |ev: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                let at = ev.position + point(px(-8.), px(16.));
                e.update(cx, |v, cx| v.open_pop(Pop::ViewMenu, at, window, cx));
            })
        };
        let head = div()
            .id(SharedString::from(format!("db-tile-head-{id}")))
            .flex_none()
            .h(t.control_sm)
            .flex()
            .items_center()
            .gap(t.space_1_5)
            .text_size(t.text_meta)
            .text_color(t.text_muted)
            .child(div().flex_1().min_w_0().truncate().child(name.clone()))
            .when(!still, |d| d.cursor_grab().on_drag(Carried(id.clone(), name), |c, _, _, cx| cx.new(|_| c.clone())))
            .child(div().flex_none().mr(-t.space_1_5).map(folio_ui::touch::hidden).group_hover(group.clone(), |s| s.visible()).child(options));
        let (me, to) = (id.clone(), id.clone());
        let widen = (!still).then(|| {
            let id = id.clone();
            div()
                .id(SharedString::from(format!("db-tile-edge-{id}")))
                .absolute()
                .top_0()
                .bottom_0()
                .right(-t.space_1_5 - px(4.))
                .w(px(8.))
                .cursor_col_resize()
                .flex()
                .items_center()
                .justify_center()
                .child(div().w(px(3.)).h(px(28.)).rounded_full().bg(t.accent_border).map(folio_ui::touch::hidden).group_hover(group.clone(), |s| s.visible()))
                .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.tiles.widen = Some(Widen { id: id.clone(), start: ev.position.x.into(), from: now, now });
                    cx.notify();
                }))
        });
        div()
            .id(SharedString::from(format!("db-tile-{id}")))
            .group(group)
            .relative()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .px(t.space_4)
            .pt(t.space_2)
            .pb(t.space_3)
            .rounded(t.radius_lg)
            .border_1()
            .border_color(t.border_subtle)
            .bg(t.surface)
            .can_drop(move |d, _, _| d.downcast_ref::<Carried>().is_some_and(|c| c.0 != me))
            .drag_over::<Carried>(move |s, _, _, _| s.bg(soft).border_color(accent))
            .on_drop(cx.listener(move |this, c: &Carried, _, cx| {
                let panel = this.active().id.clone();
                let (id, to) = (c.0.clone(), to.clone());
                this.change(cx, |db| {
                    let at = db.view(&panel).and_then(|p| p.panel.iter().position(|t| t.view == to));
                    at.is_some_and(|at| db.move_tile(&panel, &id, at))
                });
            }))
            .child(head)
            .child(div().min_w_0().overflow_hidden().child(e))
            .children(widen)
            .into_any_element()
    }

    pub(super) fn widen_to(&mut self, x: f32, cx: &mut Context<Self>) -> bool {
        let step = f32::from(self.wide.get()) / panel::GRID as f32;
        let Some(w) = self.tiles.widen.as_mut().filter(|_| step > 0.) else { return false };
        let now = (w.from as f32 + (x - w.start) / step).round().clamp(panel::NARROW as f32, panel::GRID as f32) as u8;
        if now != w.now {
            w.now = now;
            cx.notify();
        }
        true
    }

    pub(super) fn widened(&mut self, cx: &mut Context<Self>) {
        let Some(w) = self.tiles.widen.take() else { return };
        let panel = self.active().id.clone();
        self.change(cx, |db| db.widen_tile(&panel, &w.id, w.now));
        cx.notify();
    }

    /// What can be added to a panel.
    pub(super) fn pop_add_tile(&self, t: &Tokens, cx: &Context<Self>) -> Vec<AnyElement> {
        let mut rows = vec![ui::label(t, &tr!("editor-db-ui-panel-add"))];
        for &ty in ViewType::ALL.iter().filter(|t| **t != ViewType::Panel) {
            rows.push(self.item(t, format!("db-at-{}", ty.stored()), Some(ui::view_icon(ty)), ty.label(), false, false, Box::new(move |this, _, window, cx| {
                this.close_pop(cx);
                let panel = this.active().id.clone();
                this.change(cx, |db| db.add_tile(&panel, ty).is_some());
                window.focus(&this.focus, cx);
            }), cx));
        }
        rows
    }

    /// How wide it is in its panel, for its menu.
    pub(super) fn tile_width(&self, t: &Tokens, cx: &Context<Self>) -> Vec<AnyElement> {
        let Some(w) = &self.within else { return Vec::new() };
        let db = self.db();
        let Some(p) = db.panel_of(&w.view) else { return Vec::new() };
        let now = p.panel.iter().find(|t| t.view == w.view).map_or(panel::GRID, |t| t.wide);
        let mut seg = div().flex().gap(t.space_1).px(t.space_1).pb(t.space_1);
        for (wide, says) in [(3, "¼"), (4, "⅓"), (6, "½"), (8, "⅔"), (12, "1")] {
            let on = now == wide;
            let (panel, view) = (p.id.clone(), w.view.clone());
            seg = seg.child(ui::segment(t, SharedString::from(format!("db-tw-{wide}")), says, on).on_mouse_down(MouseButton::Left, cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                let (panel, view) = (panel.clone(), view.clone());
                this.change(cx, |db| db.widen_tile(&panel, &view, wide));
            })));
        }
        vec![ui::label(t, &tr!("editor-db-ui-panel-width")), seg.into_any_element()]
    }
}
