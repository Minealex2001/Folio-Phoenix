//! The popovers of the database: views, properties and their settings, filters, sorts,
//! visible properties, a row's menu, and the choosers of a cell (selection, date, relation,
//! files). Text typed in a popover is kept when it closes.

use folio_i18n::tr;
use folio_core::database::{Condition, Database, FilterOp, Group, Logic, PropType, rollup_ops, SortSpec, ViewType, Zoom, formula, value};
use folio_ui::{Icon, IconName, Tokens, mix};
use gpui::{AnyElement, Context, MouseButton, MouseDownEvent, ParentElement, Pixels, Point, SharedString, Styled, Window, div, point, prelude::*, px};
use serde_json::Value;

use super::cells;
use super::ui;
use super::view::{DatabaseView, Pop, Sub};
use crate::field::FieldEvent;

type Act = Box<dyn Fn(&mut DatabaseView, &MouseDownEvent, &mut Window, &mut Context<DatabaseView>)>;

impl DatabaseView {
    /// A clickable menu row.
    pub(super) fn item(&self, t: &Tokens, id: String, icon: Option<IconName>, text: &str, checked: bool, danger: bool, act: Act, cx: &Context<Self>) -> AnyElement {
        ui::row(t, icon, text, checked, danger)
            .id(SharedString::from(id))
            .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                act(this, ev, window, cx);
                cx.notify();
            }))
            .into_any_element()
    }

    /// A small pill button inside a popover (a property, an operator, a value).
    fn pill(&self, t: &Tokens, id: String, text: &str, act: Act, cx: &Context<Self>) -> AnyElement {
        folio_ui::tap(SharedString::from(id))
            .flex_none()
            .max_w(px(150.))
            .h(t.control_sm)
            .px(t.space_2)
            .flex()
            .items_center()
            .gap(t.space_1)
            .rounded(t.radius_sm)
            .border_1()
            .border_color(t.border)
            .bg(t.surface)
            .text_size(t.text_xs)
            .text_color(t.text)
            .cursor_pointer()
            .hover(|s| s.bg(t.surface_hover))
            .child(div().truncate().child(SharedString::from(text.to_string())))
            .child(Icon::new(IconName::ChevronDown).size(t.icon_xs).color(t.text_faint))
            .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                act(this, ev, window, cx);
                cx.notify();
            }))
            .into_any_element()
    }

    fn icon_btn(&self, t: &Tokens, id: String, icon: IconName, act: Act, cx: &Context<Self>) -> AnyElement {
        folio_ui::tap(SharedString::from(id))
            .flex_none()
            .size(t.control_sm)
            .flex()
            .items_center()
            .justify_center()
            .rounded(t.radius_sm)
            .cursor_pointer()
            .hover(|s| s.bg(t.surface_hover))
            .child(Icon::new(icon).size(t.icon_sm).color(t.text_faint))
            .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                act(this, ev, window, cx);
                cx.notify();
            }))
            .into_any_element()
    }

    fn note(&self, t: &Tokens, text: &str) -> AnyElement {
        div().px(t.space_2).py(t.space_1).text_size(t.text_xs).text_color(t.text_faint).child(SharedString::from(text.to_string())).into_any_element()
    }

    /// Fields a popover starts with (the first one focused).
    pub(super) fn prepare_fields(&mut self, pop: &Pop, window: &mut Window, cx: &mut Context<Self>) {
        let Some(db) = self.db.clone() else { return };
        match pop {
            Pop::Title => {
                let title = self.title.clone();
                self.field("title", &title, &tr!("editor-db-ui-block-title"), true, window, cx);
            }
            Pop::ViewMenu => {
                let name = db.active_view().name.clone();
                self.field("view-name", &name, &tr!("editor-db-ui-view-name"), false, window, cx);
            }
            Pop::Property(p) => {
                if let Some(p) = db.property(p) {
                    self.field("prop-name", &p.name, &tr!("editor-db-ui-name"), true, window, cx);
                    if p.ty == PropType::Number {
                        self.field("prop-unit", p.unit.as_deref().unwrap_or(""), &tr!("editor-db-ui-unit-hint"), false, window, cx);
                    }
                }
            }
            Pop::AddProperty => {
                self.field("new-prop-name", "", &tr!("editor-db-ui-property-name"), true, window, cx);
            }
            Pop::PropConfig(id) => {
                if let Some(p) = db.property(id) {
                    match p.ty {
                        PropType::Formula => {
                            self.field("formula", p.formula.as_deref().unwrap_or(""), &tr!("editor-db-ui-formula-example"), true, window, cx);
                        }
                        PropType::Select | PropType::MultiSelect => {
                            for (i, o) in p.options.iter().enumerate() {
                                self.field(&format!("opt-{i}"), o, &tr!("editor-db-ui-option"), false, window, cx);
                            }
                            self.field("opt-new", "", &tr!("editor-db-ui-new-option-and-enter"), true, window, cx);
                        }
                        _ => {}
                    }
                }
            }
            Pop::Select { .. } => {
                self.field("opt-search", "", &tr!("editor-db-ui-search-or-create-an-option"), true, window, cx);
            }
            Pop::Date { row, prop } => {
                let cur = db.row(row).and_then(|r| r.values.get(prop)).map(value::display).unwrap_or_default();
                let day = value::parse_date(&cur).map(|d| d.day()).unwrap_or_else(|| crate::clock::Clock::now().today());
                let (y, m, _) = value::civil_from_days(day);
                self.pick_month = (y, m);
                self.field("date-text", &cur, &tr!("editor-db-ui-date-hint"), true, window, cx);
            }
            Pop::Relation { .. } => {
                self.field("rel-search", "", &tr!("editor-db-ui-search-rows"), true, window, cx);
            }
            Pop::Files { .. } => {
                self.field("file-new", "", &tr!("editor-db-ui-path-or-link-and-enter"), true, window, cx);
            }
            _ => {}
        }
    }

    /// What was typed in the popover that is closing.
    pub(super) fn commit_fields(&mut self, cx: &mut Context<Self>) {
        let Some((pop, _)) = self.pop.clone() else {
            self.flush(cx);
            return;
        };
        match &pop {
            Pop::Title => {
                if let Some(title) = self.field_text("title", cx).filter(|x| x.trim() != self.title) {
                    self.title = title.trim().to_string();
                    cx.emit(super::view::DbEvent::Title(title));
                }
            }
            Pop::ViewMenu => {
                if let Some(name) = self.field_text("view-name", cx) {
                    self.change(cx, |db| {
                        let id = db.active_view().id.clone();
                        db.rename_view(&id, &name)
                    });
                }
            }
            Pop::Property(id) => {
                if let Some(name) = self.field_text("prop-name", cx) {
                    let id = id.clone();
                    self.change(cx, |db| db.rename_property(&id, &name));
                }
                if let Some(unit) = self.field_text("prop-unit", cx) {
                    let unit = Some(unit.trim().to_string()).filter(|u| !u.is_empty());
                    self.change(cx, |db| {
                        let Some(p) = db.property_mut(id).filter(|p| p.unit != unit) else { return false };
                        p.unit = unit;
                        true
                    });
                }
            }
            Pop::PropConfig(id) => {
                let id = id.clone();
                if let Some(f) = self.field_text("formula", cx) {
                    self.change(cx, |db| {
                        let p = db.property_mut(&id).unwrap();
                        let new = if f.trim().is_empty() { None } else { Some(f.trim().to_string()) };
                        if p.formula == new {
                            return false;
                        }
                        p.formula = new;
                        true
                    });
                }
                self.commit_option_names(&id, cx);
            }
            _ => {}
        }
        self.flush(cx);
    }

    fn commit_option_names(&mut self, prop: &str, cx: &mut Context<Self>) {
        let Some(p) = self.prop(prop) else { return };
        let renames: Vec<(String, String)> = p.options.iter().enumerate().filter_map(|(i, o)| self.field_text(&format!("opt-{i}"), cx).filter(|n| n.trim() != o && !n.trim().is_empty()).map(|n| (o.clone(), n))).collect();
        if renames.is_empty() {
            return;
        }
        let prop = prop.to_string();
        self.change(cx, |db| {
            let mut any = false;
            for (o, n) in &renames {
                any |= db.rename_option(&prop, o, n);
            }
            any
        });
    }

    /// Change the data without writing it yet (a filter value while it is typed).
    pub(super) fn preview(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Database)) {
        if let Some(db) = self.db.as_mut() {
            f(db);
            self.pending = true;
            cx.notify();
        }
    }

    /// Write what [`preview`] changed.
    pub(super) fn flush(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.pending) {
            self.change(cx, |_| true);
        }
    }

    pub(super) fn on_field(&mut self, key: &str, ev: &FieldEvent, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(ev, FieldEvent::Escape) {
            self.close_pop(cx);
            window.focus(&self.focus, cx);
            return;
        }
        let submit = matches!(ev, FieldEvent::Submit);
        let Some((pop, _)) = self.pop.clone() else { return };
        match key {
            "title" | "view-name" | "prop-name" | "prop-unit" | "formula" if submit => {
                self.close_pop(cx);
                window.focus(&self.focus, cx);
            }
            "formula" => cx.notify(),
            "new-prop-name" if submit => {
                let name = text.to_string();
                self.close_pop(cx);
                self.change(cx, |db| {
                    db.add_property(&name, PropType::Text);
                    true
                });
                window.focus(&self.focus, cx);
            }
            "opt-new" if submit => {
                if let Pop::PropConfig(id) = &pop {
                    let id = id.clone();
                    let name = text.trim().to_string();
                    self.commit_option_names(&id, cx);
                    if self.change(cx, |db| db.add_option(&id, &name)) {
                        // Fields follow the new list of options.
                        self.fields.clear();
                        self.prepare_fields(&pop, window, cx);
                    }
                }
            }
            k if k.starts_with("opt-") && k != "opt-search" && submit => {
                if let Pop::PropConfig(id) = &pop {
                    let id = id.clone();
                    self.commit_option_names(&id, cx);
                }
            }
            "opt-search" => {
                if submit {
                    if let Pop::Select { row, prop } = &pop {
                        let (row, prop) = (row.clone(), prop.clone());
                        self.choose_option(&row, &prop, text.trim(), window, cx);
                    }
                } else {
                    cx.notify();
                }
            }
            "date-text" if submit => {
                if let Pop::Date { row, prop } = &pop {
                    let t = text.trim();
                    let today = crate::clock::Clock::now().today();
                    let iso = if t.is_empty() {
                        Some(String::new())
                    } else if value::parse_date(t).is_some() {
                        Some(t.to_string())
                    } else {
                        crate::dateparse::parse(t, today, &[]).due_day.map(|d| value::DateTime::from_day(d).iso_date())
                    };
                    match iso {
                        Some(iso) => {
                            let (row, prop) = (row.clone(), prop.clone());
                            self.set_cell(&row, &prop, Value::String(iso), cx);
                            self.close_pop(cx);
                            window.focus(&self.focus, cx);
                        }
                        None => {
                            if let Some((f, _)) = self.fields.get("date-text") {
                                f.update(cx, |f, cx| f.fail(cx));
                            }
                        }
                    }
                }
            }
            "rel-search" => cx.notify(),
            "file-new" if submit => {
                if let Pop::Files { row, prop } = &pop {
                    let entry = text.trim().to_string();
                    if !entry.is_empty() {
                        self.add_file(row, prop, entry, cx);
                        if let Some((f, _)) = self.fields.get("file-new") {
                            f.update(cx, |f, cx| f.clear(cx));
                        }
                    }
                }
            }
            k if k.starts_with("fv-") => {
                // Filter value: "fv-<path>-<i>" (path as dot-separated indices).
                let (path, i) = parse_fv(k);
                let view = self.active().id.clone();
                let text = text.to_string();
                self.preview(cx, |db| {
                    if let Some(g) = db.view_mut(&view).and_then(|v| v.filter.as_mut()).and_then(|g| g.at_mut(&path))
                        && let Some(c) = g.conditions.get_mut(i)
                    {
                        c.value = Some(Value::String(text));
                    }
                });
                if submit {
                    self.flush(cx);
                }
            }
            _ => {}
        }
    }

    fn add_file(&mut self, row: &str, prop: &str, entry: String, cx: &mut Context<Self>) {
        // A file of this computer is stored in the notebook; anything else (a web address) is kept as typed.
        let path = std::path::PathBuf::from(entry.strip_prefix("file://").unwrap_or(&entry));
        if path.is_absolute() && folio_store::fs::is_file(&path) {
            self.attach_paths(row, prop, vec![path], cx);
            return;
        }
        let (row, prop) = (row.to_string(), prop.to_string());
        self.change(cx, |db| {
            let Some(p) = db.property(&prop) else { return false };
            let mut list = value::list_of(&value::sanitize(p, db.row(&row).and_then(|r| r.values.get(&prop))));
            list.push(entry);
            db.set_value(&row, &prop, Value::from(list))
        });
    }

    /// Pick (or create) option `name` for a selection cell.
    fn choose_option(&mut self, row: &str, prop: &str, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.prop(prop) else { return };
        let name = name.trim().to_string();
        if name.is_empty() {
            return;
        }
        let exact = p.options.iter().find(|o| o.eq_ignore_ascii_case(&name)).cloned();
        let opt = exact.unwrap_or_else(|| name.clone());
        let (row, prop) = (row.to_string(), prop.to_string());
        let multi = p.ty == PropType::MultiSelect;
        self.change(cx, |db| {
            db.add_option(&prop, &opt);
            if multi {
                let cur = value::list_of(&db.row(&row).and_then(|r| r.values.get(&prop)).cloned().unwrap_or(Value::Null));
                let mut next = cur.clone();
                if next.contains(&opt) {
                    next.retain(|x| *x != opt);
                } else {
                    next.push(opt.clone());
                }
                db.set_value(&row, &prop, Value::from(next));
            } else {
                db.set_value(&row, &prop, Value::String(opt.clone()));
            }
            true
        });
        if multi {
            if let Some((f, _)) = self.fields.get("opt-search") {
                f.update(cx, |f, cx| f.clear(cx));
            }
        } else {
            self.close_pop(cx);
            window.focus(&self.focus, cx);
        }
    }

    // ------------------------------------------------------------------------ rendering

    pub(super) fn render_pop(&mut self, t: &Tokens, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = Vec::new();
        let Some((pop, at)) = self.pop.clone() else { return out };
        if self.db.is_none() {
            return out;
        }
        let (width, body) = match &pop {
            Pop::AddView => (px(220.), self.pop_add_view(t, cx)),
            Pop::AddTile => (px(220.), self.pop_add_tile(t, cx)),
            Pop::Title => (px(300.), {
                let field = self.field("title", "", &tr!("editor-db-ui-block-title"), true, window, cx);
                vec![div().p(t.space_1).text_size(t.text_sm).child(field).into_any_element()]
            }),
            Pop::Group => (px(240.), self.pop_group(t, cx)),
            Pop::Total(p) => (px(200.), self.pop_total(t, p, cx)),
            Pop::ViewMenu => (px(280.), self.pop_view_menu(t, window, cx)),
            Pop::Property(p) => (px(260.), self.pop_property(t, p, window, cx)),
            Pop::AddProperty => (px(240.), self.pop_add_property(t, window, cx)),
            Pop::PropConfig(p) => (px(320.), self.pop_config(t, p, window, cx)),
            Pop::Filter => (px(520.), self.pop_filter(t, window, cx)),
            Pop::Sort => (px(380.), self.pop_sort(t, cx)),
            Pop::Visible => (px(260.), self.pop_visible(t, cx)),
            Pop::Row(r) => (px(220.), self.pop_row(t, r, cx)),
            Pop::Select { row, prop } => (px(260.), self.pop_select(t, row, prop, window, cx)),
            Pop::Date { row, prop } => (px(268.), self.pop_date(t, row, prop, window, cx)),
            Pop::Relation { row, prop } => (px(280.), self.pop_relation(t, row, prop, window, cx)),
            Pop::Files { row, prop } => (px(300.), self.pop_files(t, row, prop, window, cx)),
            Pop::Chart(what) => (px(260.), self.pop_chart(t, *what, cx)),
            Pop::ChartRows(name, rows) => (px(300.), self.pop_chart_rows(t, name, rows, cx)),
        };
        let content = ui::panel(t, width).child(div().id("db-pop-scroll").flex().flex_col().min_h_0().overflow_y_scroll().children(body));
        let weak = cx.entity().downgrade();
        out.push(ui::overlay(t, at, self.pop_epoch, "main", content, move |_, window, cx| {
            weak.update(cx, |v, cx| {
                // A press inside the chooser opened from this popover is not "outside".
                if v.sub.is_none() {
                    v.close_pop(cx);
                    window.focus(&v.focus, cx);
                }
            })
            .ok();
        }));
        if let Some((sub, sat)) = self.sub.clone() {
            let body = self.render_sub(t, &sub, cx);
            let content = ui::panel(t, px(220.)).child(div().id("db-sub-scroll").flex().flex_col().min_h_0().overflow_y_scroll().children(body));
            let weak = cx.entity().downgrade();
            out.push(ui::overlay(t, sat, self.pop_epoch * 1000 + 1, "sub", content, move |_, _, cx| {
                weak.update(cx, |v, cx| {
                    v.sub = None;
                    cx.notify();
                })
                .ok();
            }));
        }
        out
    }

    fn open_sub(&mut self, sub: Sub, at: Point<Pixels>, cx: &mut Context<Self>) {
        self.sub = Some((sub, at));
        cx.notify();
    }

    fn pop_add_view(&self, t: &Tokens, cx: &Context<Self>) -> Vec<AnyElement> {
        let mut rows = vec![ui::label(t, &tr!("editor-db-ui-new-view"))];
        for &ty in ViewType::ALL {
            rows.push(self.item(
                t,
                format!("db-av-{}", ty.stored()),
                Some(ui::view_icon(ty)),
                ty.label(),
                false,
                false,
                Box::new(move |this, _, window, cx| {
                    this.close_pop(cx);
                    this.change(cx, |db| {
                        db.add_view(ty);
                        true
                    });
                    window.focus(&this.focus, cx);
                }),
                cx,
            ));
        }
        rows
    }

    pub(super) fn prop_choices(&self, t: &Tokens, key: &str, filter: impl Fn(PropType) -> bool, current: Option<&str>, none: Option<&str>, set: impl Fn(&mut folio_core::database::View, Option<String>) + Clone + 'static, cx: &Context<Self>) -> Vec<AnyElement> {
        let db = self.db();
        let mut rows = Vec::new();
        if let Some(n) = none {
            let set = set.clone();
            rows.push(self.item(t, format!("db-pc-{key}-none"), None, n, current.is_none(), false, Box::new(move |this, _, _, cx| {
                let set = set.clone();
                this.change(cx, |db| {
                    let id = db.active_view().id.clone();
                    set(db.view_mut(&id).unwrap(), None);
                    true
                });
            }), cx));
        }
        let mut any = false;
        for p in db.properties.iter().filter(|p| filter(p.ty)) {
            any = true;
            let (pid, set) = (p.id.clone(), set.clone());
            rows.push(self.item(t, format!("db-pc-{key}-{}", p.id), Some(ui::prop_icon(p.ty)), &p.name, current == Some(p.id.as_str()), false, Box::new(move |this, _, _, cx| {
                let (pid, set) = (pid.clone(), set.clone());
                this.change(cx, |db| {
                    let id = db.active_view().id.clone();
                    set(db.view_mut(&id).unwrap(), Some(pid));
                    true
                });
            }), cx));
        }
        if !any {
            rows.push(self.note(t, &tr!("editor-db-ui-there-is-no-property-of-that-type")));
        }
        rows
    }

    fn pop_view_menu(&mut self, t: &Tokens, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let name_field = self.field("view-name", "", &tr!("editor-db-ui-view-name"), false, window, cx);
        let view = self.active().clone();
        let inside = self.within.is_some();
        let n_views = if inside { 2 } else { self.db().tabs().len() };
        let mut rows = vec![ui::label(t, &tr!("editor-db-ui-name")), div().px(t.space_1).pb(t.space_1).text_size(t.text_sm).child(name_field).into_any_element(), ui::label(t, &tr!("editor-db-ui-view-type"))];
        // (no panel inside of a panel)
        for &ty in ViewType::ALL.iter().filter(|t| !inside || **t != ViewType::Panel) {
            let vid = view.id.clone();
            rows.push(self.item(t, format!("db-vt-{}", ty.stored()), Some(ui::view_icon(ty)), ty.label(), view.ty == ty, false, Box::new(move |this, _, _, cx| {
                let vid = vid.clone();
                this.change(cx, |db| db.set_view_type(&vid, ty));
            }), cx));
        }
        match view.ty {
            ViewType::Board => {
                rows.push(ui::sep(t));
                rows.push(ui::label(t, &tr!("editor-db-ui-group-by")));
                rows.extend(self.prop_choices(t, "group", |ty| ty == PropType::Select, view.group_by.as_deref(), None, |v, p| v.group_by = p, cx));
                rows.push(ui::sep(t));
                rows.extend(self.card_options(t, cx));
            }
            ViewType::Calendar => {
                rows.push(ui::sep(t));
                rows.push(ui::label(t, &tr!("editor-db-ui-calendar-date")));
                rows.extend(self.prop_choices(t, "cal", |ty| matches!(ty, PropType::Date | PropType::Formula), view.calendar_date.as_deref(), None, |v, p| v.calendar_date = p, cx));
            }
            ViewType::Gallery => {
                rows.push(ui::sep(t));
                rows.extend(self.card_options(t, cx));
                rows.push(ui::label(t, &tr!("editor-db-ui-card-title")));
                let title = view.gallery_title.clone().unwrap_or_else(|| self.db().title_property().id.clone());
                rows.extend(self.prop_choices(t, "gt", |_| true, Some(&title), None, |v, p| v.gallery_title = p, cx));
            }
            ViewType::Timeline => {
                rows.push(ui::sep(t));
                rows.push(ui::label(t, &tr!("editor-db-ui-scale")));
                for z in [Zoom::Day, Zoom::Week, Zoom::Month] {
                    let vid = view.id.clone();
                    rows.push(self.item(t, format!("db-z-{}", z.stored()), None, z.label(), view.timeline_zoom == z, false, Box::new(move |this, _, _, cx| {
                        let vid = vid.clone();
                        this.change(cx, |db| {
                            db.view_mut(&vid).unwrap().timeline_zoom = z;
                            true
                        });
                    }), cx));
                }
                rows.push(ui::label(t, &tr!("editor-db-ui-start")));
                rows.extend(self.prop_choices(t, "ts", |ty| matches!(ty, PropType::Date | PropType::Formula), view.timeline_start.as_deref(), None, |v, p| v.timeline_start = p, cx));
                rows.push(ui::label(t, &tr!("editor-db-ui-end")));
                rows.extend(self.prop_choices(t, "te", |ty| matches!(ty, PropType::Date | PropType::Formula), view.timeline_end.as_deref(), Some(&tr!("editor-db-ui-no-end-date-one-day")), |v, p| v.timeline_end = p, cx));
                rows.push(ui::label(t, &tr!("editor-db-ui-group-by")));
                rows.extend(self.prop_choices(t, "tg", |ty| matches!(ty, PropType::Select | PropType::Checkbox | PropType::Text), view.timeline_group_by.as_deref(), Some(&tr!("editor-db-ui-no-grouping")), |v, p| v.timeline_group_by = p, cx));
            }
            ViewType::Chart => {
                rows.push(ui::sep(t));
                rows.push(self.item(t, "db-chart-opts".into(), Some(IconName::SlidersHorizontal), &tr!("editor-db-ui-chart-options"), false, false, Box::new(|this, _, _, cx| {
                    this.close_pop(cx);
                    this.toggle_chart_panel(true, cx);
                }), cx));
            }
            _ => {}
        }
        if inside {
            rows.push(ui::sep(t));
            rows.extend(self.tile_width(t, cx));
        }
        rows.push(ui::sep(t));
        let goes = |to: Pop| -> Act { Box::new(move |this, ev, window, cx| {
            this.commit_fields(cx);
            this.open_pop(to.clone(), ev.position, window, cx);
        }) };
        // (those with a tab have these two in sight)
        if inside {
            rows.push(self.item(t, "db-vfilter".into(), Some(IconName::Filter), &tr!("editor-db-ui-filter"), false, false, goes(Pop::Filter), cx));
            rows.push(self.item(t, "db-vsort".into(), Some(IconName::ArrowDown), &tr!("editor-db-ui-sort"), false, false, goes(Pop::Sort), cx));
        }
        if folio_core::database::layout::groups(view.ty) {
            let by = view.rows_by.as_deref().and_then(|p| self.prop(p)).map_or_else(|| tr!("editor-db-ui-no-grouping"), |p| p.name);
            rows.push(self.item(t, "db-vgroup".into(), Some(IconName::Layers), &format!("{}: {by}", tr!("editor-db-ui-group-by")), false, false, goes(Pop::Group), cx));
        }
        if !matches!(view.ty, ViewType::Calendar | ViewType::Timeline | ViewType::Chart | ViewType::Panel) {
            rows.push(self.item(t, "db-vwrap".into(), Some(IconName::Type), &tr!("editor-db-ui-wrap"), view.wrap, false, Box::new(|this, _, _, cx| this.set_view(cx, |v| v.wrap = !v.wrap)), cx));
        }
        if !matches!(view.ty, ViewType::Chart | ViewType::Panel) {
            rows.push(self.item(t, "db-vprops".into(), Some(IconName::Eye), &tr!("editor-db-ui-properties"), false, false, goes(Pop::Visible), cx));
        }
        if !inside {
        rows.push(self.item(t, "db-vtitle".into(), Some(IconName::Heading1), &tr!("editor-db-ui-block-title"), false, false, goes(Pop::Title), cx));
        }
        rows.push(ui::sep(t));
        let vid = view.id.clone();
        rows.push(self.item(t, "db-vdup".into(), Some(IconName::Copy), &tr!("editor-db-ui-duplicate-view"), false, false, Box::new(move |this, _, _, cx| {
            this.close_pop(cx);
            let vid = vid.clone();
            this.change(cx, |db| db.duplicate_view(&vid).is_some());
        }), cx));
        let lock = if view.locked { tr!("editor-db-ui-unlock-view") } else { tr!("editor-db-ui-lock-view") };
        rows.push(self.item(t, "db-vlock".into(), Some(IconName::Lock), &lock, false, false, Box::new(|this, _, _, cx| {
            this.close_pop(cx);
            this.set_view(cx, |v| v.locked = !v.locked);
        }), cx));
        if n_views > 1 {
            let vid = view.id.clone();
            rows.push(self.item(t, "db-vdel".into(), Some(IconName::Trash2), &tr!("editor-db-ui-delete-view"), false, true, Box::new(move |this, _, window, cx| {
                this.close_pop(cx);
                let vid = vid.clone();
                this.change(cx, |db| db.delete_view(&vid));
                window.focus(&this.focus, cx);
            }), cx));
        }
        rows
    }

    fn pop_property(&mut self, t: &Tokens, pid: &str, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(p) = self.prop(pid) else { return Vec::new() };
        let name = self.field("prop-name", &p.name, &tr!("editor-db-ui-name"), false, window, cx);
        let db = self.db();
        let i = db.properties.iter().position(|q| q.id == p.id).unwrap_or(0);
        let n = db.properties.len();
        let mut rows = vec![div().p(t.space_1).text_size(t.text_sm).child(name).into_any_element()];
        let id = p.id.clone();
        rows.push(
            ui::row(t, Some(ui::prop_icon(p.ty)), &tr!("editor-db-ui-type-is", r#type = p.ty.label()), false, false)
                .id("db-pp-type")
                .child(Icon::new(IconName::ChevronRight).size(t.icon_sm).color(t.text_faint))
                .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.open_sub(Sub::PropType(id.clone()), ev.position + point(px(40.), px(-10.)), cx);
                }))
                .into_any_element(),
        );
        if p.ty == PropType::Number {
            let unit = self.field("prop-unit", p.unit.as_deref().unwrap_or(""), &tr!("editor-db-ui-unit-hint"), false, window, cx);
            rows.push(div().flex().items_center().gap(t.space_2).pl(t.space_2).pr(t.space_1).py(t.space_0_5).text_size(t.text_sm).child(div().flex_1().text_color(t.text).child(tr!("editor-db-ui-unit"))).child(div().w(t.space_8 * 3.).child(unit)).into_any_element());
        }
        if matches!(p.ty, PropType::Select | PropType::MultiSelect | PropType::Formula | PropType::Rollup | PropType::Relation | PropType::AiGenerated) {
            let id = p.id.clone();
            let label = match p.ty {
                PropType::Formula => &tr!("editor-db-ui-edit-formula"),
                PropType::Select | PropType::MultiSelect => &tr!("editor-db-ui-edit-options"),
                PropType::Rollup => &tr!("editor-db-ui-set-up-rollup"),
                _ => &tr!("editor-db-ui-set-up"),
            };
            rows.push(self.item(t, "db-pp-config".into(), Some(IconName::SlidersHorizontal), label, false, false, Box::new(move |this, ev, window, cx| {
                this.commit_fields(cx);
                this.open_pop(Pop::PropConfig(id.clone()), ev.position, window, cx);
            }), cx));
        }
        if self.active().ty == ViewType::Table {
            let id = p.id.clone();
            let now = self.active().total_of(&p.id).map_or_else(|| tr!("editor-db-ui-calculate"), |a| format!("{}: {}", tr!("editor-db-ui-calculate"), a.label()));
            rows.push(self.item(t, "db-pp-total".into(), Some(IconName::Sigma), &now, false, false, Box::new(move |this, ev, window, cx| {
                this.commit_fields(cx);
                this.open_pop(Pop::Total(id.clone()), ev.position, window, cx);
            }), cx));
        }
        rows.push(ui::sep(t));
        for (desc, label, icon) in [(false, &tr!("editor-db-ui-sort-ascending"), IconName::ArrowUp), (true, &tr!("editor-db-ui-sort-descending"), IconName::ArrowDown)] {
            let id = p.id.clone();
            rows.push(self.item(t, format!("db-pp-sort-{desc}"), Some(icon), label, false, false, Box::new(move |this, _, _, cx| {
                this.close_pop(cx);
                let id = id.clone();
                this.change(cx, |db| {
                    let vid = db.active_view().id.clone();
                    db.view_mut(&vid).unwrap().sorts = vec![SortSpec::new(&id, desc)];
                    true
                });
            }), cx));
        }
        let id = p.id.clone();
        let ty = p.ty;
        rows.push(self.item(t, "db-pp-filter".into(), Some(IconName::Filter), &tr!("editor-db-ui-filter-by-this-property"), false, false, Box::new(move |this, ev, window, cx| {
            this.commit_fields(cx);
            let id = id.clone();
            this.change(cx, |db| {
                let vid = db.active_view().id.clone();
                db.filter_mut(&vid).unwrap().conditions.push(Condition::new(&id, FilterOp::first_of(ty), None));
                true
            });
            this.open_pop(Pop::Filter, ev.position, window, cx);
        }), cx));
        let id = p.id.clone();
        rows.push(self.item(t, "db-pp-hide".into(), Some(IconName::Eye), &tr!("editor-db-ui-hide-in-this-view"), false, false, Box::new(move |this, _, _, cx| {
            this.close_pop(cx);
            let id = id.clone();
            this.change(cx, |db| {
                let vid = db.active_view().id.clone();
                db.set_visible(&vid, &id, false)
            });
        }), cx));
        if i > 0 {
            let id = p.id.clone();
            rows.push(self.item(t, "db-pp-left".into(), Some(IconName::ArrowLeft), &tr!("editor-db-ui-move-left"), false, false, Box::new(move |this, _, _, cx| {
                let id = id.clone();
                this.change(cx, |db| db.move_property(&id, -1));
            }), cx));
        }
        if i + 1 < n {
            let id = p.id.clone();
            rows.push(self.item(t, "db-pp-right".into(), Some(IconName::ArrowRight), &tr!("editor-db-ui-move-right"), false, false, Box::new(move |this, _, _, cx| {
                let id = id.clone();
                this.change(cx, |db| db.move_property(&id, 1));
            }), cx));
        }
        if n > 1 {
            rows.push(ui::sep(t));
            let id = p.id.clone();
            rows.push(self.item(t, "db-pp-del".into(), Some(IconName::Trash2), &tr!("editor-db-ui-delete-property"), false, true, Box::new(move |this, _, window, cx| {
                this.pop = None;
                this.fields.clear();
                let id = id.clone();
                this.change(cx, |db| db.remove_property(&id));
                window.focus(&this.focus, cx);
            }), cx));
        }
        rows
    }

    fn pop_add_property(&mut self, t: &Tokens, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let name = self.field("new-prop-name", "", &tr!("editor-db-ui-property-name"), true, window, cx);
        let mut rows = vec![div().p(t.space_1).text_size(t.text_sm).child(name).into_any_element(), ui::label(t, &tr!("editor-db-ui-type"))];
        for &ty in PropType::ALL {
            rows.push(self.item(t, format!("db-ap-{}", ty.stored()), Some(ui::prop_icon(ty)), ty.label(), false, false, Box::new(move |this, ev, window, cx| {
                let typed = this.field_text("new-prop-name", cx).unwrap_or_default();
                let name = if typed.trim().is_empty() { ty.label().to_string() } else { typed };
                this.pop = None;
                this.fields.clear();
                let mut new = String::new();
                this.change(cx, |db| {
                    new = db.add_property(&name, ty);
                    true
                });
                // Selections, formulas and rollups need their settings next.
                if matches!(ty, PropType::Select | PropType::MultiSelect | PropType::Formula | PropType::Rollup) && !new.is_empty() {
                    this.open_pop(Pop::PropConfig(new), ev.position, window, cx);
                } else {
                    window.focus(&this.focus, cx);
                }
            }), cx));
        }
        rows
    }

    fn pop_config(&mut self, t: &Tokens, pid: &str, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(p) = self.prop(pid) else { return Vec::new() };
        let mut rows = vec![div().px(t.space_2).pt(t.space_1_5).pb(t.space_1).flex().items_center().gap(t.space_2).text_size(t.text_sm).text_color(t.text_strong).child(Icon::new(ui::prop_icon(p.ty)).size(t.icon_md).color(t.accent)).child(SharedString::from(p.name.clone())).into_any_element()];
        match p.ty {
            PropType::Select | PropType::MultiSelect => {
                rows.push(ui::label(t, &tr!("editor-db-ui-options")));
                let n = p.options.len();
                for (i, o) in p.options.iter().enumerate() {
                    let f = self.field(&format!("opt-{i}"), o, &tr!("editor-db-ui-option"), false, window, cx);
                    let mut line = div().flex().items_center().gap(t.space_1).px(t.space_1).py(px(2.)).text_size(t.text_sm);
                    line = line.child(div().flex_none().size(px(10.)).rounded(t.radius_full).bg(ui::tint(t, i + 1))).child(div().flex_1().child(f));
                    if i > 0 {
                        let (id, o) = (p.id.clone(), o.clone());
                        line = line.child(self.icon_btn(t, format!("db-ou-{i}"), IconName::ArrowUp, Box::new(move |this, _, window, cx| {
                            let (id, o) = (id.clone(), o.clone());
                            this.commit_option_names(&id, cx);
                            if this.change(cx, |db| db.move_option(&id, &o, -1)) {
                                this.refresh_option_fields(window, cx);
                            }
                        }), cx));
                    }
                    if i + 1 < n {
                        let (id, o) = (p.id.clone(), o.clone());
                        line = line.child(self.icon_btn(t, format!("db-od-{i}"), IconName::ArrowDown, Box::new(move |this, _, window, cx| {
                            let (id, o) = (id.clone(), o.clone());
                            this.commit_option_names(&id, cx);
                            if this.change(cx, |db| db.move_option(&id, &o, 1)) {
                                this.refresh_option_fields(window, cx);
                            }
                        }), cx));
                    }
                    let (id, o) = (p.id.clone(), o.clone());
                    line = line.child(self.icon_btn(t, format!("db-ox-{i}"), IconName::X, Box::new(move |this, _, window, cx| {
                        let (id, o) = (id.clone(), o.clone());
                        if this.change(cx, |db| db.remove_option(&id, &o)) {
                            this.refresh_option_fields(window, cx);
                        }
                    }), cx));
                    rows.push(line.into_any_element());
                }
                if n == 0 {
                    rows.push(self.note(t, &tr!("editor-db-ui-there-are-no-options-yet")));
                }
                let f = self.field("opt-new", "", &tr!("editor-db-ui-new-option-and-enter"), true, window, cx);
                rows.push(div().p(t.space_1).text_size(t.text_sm).child(f).into_any_element());
            }
            PropType::Formula => {
                let f = self.field("formula", p.formula.as_deref().unwrap_or(""), &tr!("editor-db-ui-formula-example"), true, window, cx);
                rows.push(div().p(t.space_1).text_size(t.text_sm).font_family(t.mono.clone()).child(f).into_any_element());
                // Live result on the first row.
                let src = self.field_text("formula", cx).unwrap_or_default();
                let db = self.db();
                let preview = match db.rows.first() {
                    None => (tr!("editor-db-ui-no-rows-to-test-the-formula-on"), t.text_faint),
                    Some(r) => match formula::evaluate(&src, db, r, self.ctx, 0) {
                        Ok(v) => (tr!("editor-db-ui-first-row", value = if v.text().is_empty() { tr!("editor-db-ui-empty-value") } else { v.text() }), t.text_secondary),
                        Err(e) => (tr!("editor-db-ui-error", detail = e.as_str()), t.danger_text),
                    },
                };
                rows.push(div().px(t.space_2).pb(t.space_1).text_size(t.text_xs).text_color(preview.1).child(SharedString::from(preview.0)).into_any_element());
                rows.push(ui::label(t, &tr!("editor-db-ui-properties-click-to-add")));
                let mut wrap = div().flex().flex_wrap().gap(t.space_1).px(t.space_1).pb(t.space_1);
                for q in db.properties.iter().filter(|q| q.id != p.id) {
                    let name = q.name.clone();
                    wrap = wrap.child(self.append_chip(t, format!("db-fp-{}", q.id), &q.name, name, cx));
                }
                rows.push(wrap.into_any_element());
                rows.push(ui::label(t, &tr!("editor-db-ui-functions")));
                let mut wrap = div().flex().flex_wrap().gap(t.space_1).px(t.space_1).pb(t.space_1);
                for (name, _, _, usage) in formula::FUNCTIONS {
                    let call = usage.split('(').next().unwrap_or(name).to_string();
                    wrap = wrap.child(self.append_chip(t, format!("db-ff-{name}"), &formula::usage_text(usage), format!("{call}("), cx));
                }
                rows.push(wrap.into_any_element());
                rows.push(self.note(t, &tr!("editor-db-ui-no-operators-add-with-add-a-b-compar")));
            }
            PropType::Rollup => {
                let db = self.db();
                rows.push(ui::label(t, &tr!("editor-db-ui-relation")));
                let rels: Vec<_> = db.properties.iter().filter(|q| q.ty == PropType::Relation).cloned().collect();
                if rels.is_empty() {
                    rows.push(self.note(t, &tr!("editor-db-ui-add-a-relation-property-first")));
                }
                for q in rels {
                    let (id, qid) = (p.id.clone(), q.id.clone());
                    rows.push(self.item(t, format!("db-rr-{}", q.id), Some(IconName::ArrowUpRight), &q.name, p.rollup_relation.as_deref() == Some(q.id.as_str()), false, Box::new(move |this, _, _, cx| {
                        let (id, qid) = (id.clone(), qid.clone());
                        this.change(cx, |db| {
                            db.property_mut(&id).unwrap().rollup_relation = Some(qid);
                            true
                        });
                    }), cx));
                }
                rows.push(ui::label(t, &tr!("editor-db-ui-property-to-summarize")));
                for q in db.properties.iter().filter(|q| q.ty != PropType::Rollup) {
                    let (id, qid) = (p.id.clone(), q.id.clone());
                    rows.push(self.item(t, format!("db-rt-{}", q.id), Some(ui::prop_icon(q.ty)), &q.name, p.rollup_target.as_deref() == Some(q.id.as_str()), false, Box::new(move |this, _, _, cx| {
                        let (id, qid) = (id.clone(), qid.clone());
                        this.change(cx, |db| {
                            db.property_mut(&id).unwrap().rollup_target = Some(qid);
                            true
                        });
                    }), cx));
                }
                rows.push(ui::label(t, &tr!("editor-db-ui-calculation")));
                for (op, label) in rollup_ops() {
                    let id = p.id.clone();
                    let cur = p.rollup_op.as_deref().unwrap_or("count") == op;
                    rows.push(self.item(t, format!("db-ro-{op}"), None, label, cur, false, Box::new(move |this, _, _, cx| {
                        let id = id.clone();
                        this.change(cx, |db| {
                            db.property_mut(&id).unwrap().rollup_op = Some(op.to_string());
                            true
                        });
                    }), cx));
                }
            }
            PropType::Relation => {
                rows.push(ui::label(t, &tr!("editor-db-ui-relates-to")));
                rows.push(ui::row(t, Some(IconName::Table), &tr!("editor-db-ui-this-database"), true, false).into_any_element());
                rows.push(self.note(t, &tr!("editor-db-ui-each-cell-links-to-other-rows-of-thi")));
            }
            PropType::AiGenerated => {
                rows.push(self.note(t, &tr!("editor-db-ui-its-shown-and-edited-as-text-generat")));
                if let Some(prompt) = p.ai_prompt.as_deref().filter(|s| !s.is_empty()) {
                    rows.push(self.note(t, &tr!("editor-db-ui-saved-prompt", prompt = prompt.to_string())));
                }
            }
            _ => {}
        }
        rows
    }

    fn refresh_option_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((pop, _)) = self.pop.clone() else { return };
        self.fields.retain(|k, _| !k.starts_with("opt-"));
        self.prepare_fields(&pop, window, cx);
    }

    /// A chip that adds `insert` at the end of the formula.
    fn append_chip(&self, t: &Tokens, id: String, text: &str, insert: String, cx: &Context<Self>) -> AnyElement {
        folio_ui::tap(SharedString::from(id))
            .px(t.space_1_5)
            .h(px(20.))
            .flex()
            .items_center()
            .rounded(t.radius_sm)
            .bg(t.chip)
            .text_size(t.text_2xs)
            .font_family(t.mono.clone())
            .text_color(t.text_secondary)
            .cursor_pointer()
            .hover(|s| s.bg(t.surface_hover).text_color(t.text_strong))
            .child(SharedString::from(text.to_string()))
            .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                if let Some((f, _)) = this.fields.get("formula") {
                    let ins = insert.clone();
                    f.update(cx, |f, cx| {
                        let cur = f.value().to_string();
                        let sep = if cur.is_empty() || cur.ends_with('(') || cur.ends_with(' ') { "" } else { ", " };
                        f.set_value(&format!("{cur}{sep}{ins}"), cx);
                        f.focus(window, cx);
                    });
                }
                cx.notify();
            }))
            .into_any_element()
    }

    fn pop_filter(&mut self, t: &Tokens, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let root = self.active().filter.clone().unwrap_or_else(|| Group::new(Logic::And));
        let mut rows = vec![ui::label(t, &tr!("editor-db-ui-filters-in-this-view"))];
        rows.push(self.render_group(t, &root, Vec::new(), window, cx));
        if !root.is_empty() {
            rows.push(ui::sep(t));
            rows.push(self.item(t, "db-f-clear".into(), Some(IconName::X), &tr!("editor-db-ui-remove-all-filters"), false, false, Box::new(|this, _, _, cx| {
                this.fields.clear();
                this.change(cx, |db| {
                    let id = db.active_view().id.clone();
                    db.view_mut(&id).unwrap().filter.take().is_some()
                });
            }), cx));
        }
        rows
    }

    fn render_group(&mut self, t: &Tokens, g: &Group, path: Vec<usize>, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let depth = path.len();
        let mut col = div().flex().flex_col().gap(t.space_1).p(t.space_1);
        if depth > 0 {
            col = col.ml(t.space_3).rounded(t.radius_sm).border_1().border_color(t.border_subtle).bg(mix(t.surface, t.surface_raised, 0.5));
        }
        // "All" / "Any".
        let p2 = path.clone();
        let logic = g.logical;
        let mut head = div().flex().items_center().gap(t.space_1_5).text_size(t.text_xs).text_color(t.text_secondary);
        head = head.child(if depth == 0 { tr!("editor-db-ui-show-rows-that-match") } else { tr!("editor-db-ui-group-matches") }).child(self.pill(
            t,
            format!("db-fl-{path:?}"),
            &if logic == Logic::And { tr!("editor-db-ui-all-and") } else { tr!("editor-db-ui-any-or") },
            Box::new(move |this, _, _, cx| {
                let p2 = p2.clone();
                this.change(cx, |db| {
                    let vid = db.active_view().id.clone();
                    let Some(g) = db.filter_mut(&vid).and_then(|g| g.at_mut(&p2)) else { return false };
                    g.logical = if g.logical == Logic::And { Logic::Or } else { Logic::And };
                    true
                });
            }),
            cx,
        ));
        if depth > 0 {
            let p2 = path.clone();
            head = head.child(div().flex_1()).child(self.icon_btn(t, format!("db-fg-x-{path:?}"), IconName::X, Box::new(move |this, _, _, cx| {
                let p2 = p2.clone();
                this.fields.retain(|k, _| !k.starts_with("fv-"));
                this.change(cx, |db| {
                    let vid = db.active_view().id.clone();
                    let (last, parent) = p2.split_last().unwrap();
                    let Some(g) = db.filter_mut(&vid).and_then(|g| g.at_mut(parent)) else { return false };
                    g.groups.remove(*last);
                    true
                });
                let vid = this.active().id.clone();
                if let Some(db) = this.db.as_mut() {
                    db.tidy_filter(&vid);
                }
            }), cx));
        }
        col = col.child(head);
        let db = self.db().clone();
        for (i, c) in g.conditions.iter().enumerate() {
            let p = db.property(&c.property_id);
            let pname = p.map(|p| p.name.clone()).unwrap_or_else(|| tr!("editor-db-ui-deleted-property").into());
            let mut line = div().flex().items_center().gap(t.space_1);
            let (pa, pb) = (path.clone(), path.clone());
            line = line.child(self.pill(t, format!("db-fp-{path:?}-{i}"), &pname, Box::new(move |this, ev, _, cx| this.open_sub(Sub::FilterProp(pa.clone(), i), ev.position, cx)), cx));
            line = line.child(self.pill(t, format!("db-fo-{path:?}-{i}"), c.op.label(), Box::new(move |this, ev, _, cx| this.open_sub(Sub::FilterOp(pb.clone(), i), ev.position, cx)), cx));
            if c.op.takes_value() {
                let ty = p.map(|p| p.ty).unwrap_or(PropType::Text);
                match ty {
                    PropType::Select | PropType::MultiSelect => {
                        let shown = c.value.as_ref().map(value::display).filter(|s| !s.is_empty()).unwrap_or_else(|| tr!("editor-db-ui-choose").into());
                        let pc = path.clone();
                        line = line.child(self.pill(t, format!("db-fv-{path:?}-{i}"), &shown, Box::new(move |this, ev, _, cx| this.open_sub(Sub::FilterValue(pc.clone(), i), ev.position, cx)), cx));
                    }
                    PropType::Checkbox => {
                        let on = c.value.as_ref().map(|v| value::sanitize(p.unwrap(), Some(v)) == Value::Bool(true)).unwrap_or(false);
                        let pc = path.clone();
                        line = line.child(self.pill(t, format!("db-fv-{path:?}-{i}"), &if on { tr!("editor-db-ui-checked") } else { tr!("editor-db-ui-unchecked") }, Box::new(move |this, _, _, cx| {
                            let pc = pc.clone();
                            this.change(cx, |db| {
                                let vid = db.active_view().id.clone();
                                let Some(c) = db.filter_mut(&vid).and_then(|g| g.at_mut(&pc)).and_then(|g| g.conditions.get_mut(i)) else { return false };
                                c.value = Some(Value::Bool(!on));
                                true
                            });
                        }), cx));
                    }
                    _ => {
                        let key = format!("fv-{}-{i}", path.iter().map(|x| x.to_string()).collect::<Vec<_>>().join("."));
                        let init = c.value.as_ref().map(value::display).unwrap_or_default();
                        let hint = if ty == PropType::Date { tr!("editor-db-ui-yyyy-mm-dd") } else { tr!("editor-db-ui-value") };
                        let f = self.field(&key, &init, &hint, false, window, cx);
                        line = line.child(div().flex_1().min_w(px(120.)).text_size(t.text_xs).child(f));
                    }
                }
            } else {
                line = line.child(div().flex_1());
            }
            let pd = path.clone();
            line = line.child(self.icon_btn(t, format!("db-fx-{path:?}-{i}"), IconName::X, Box::new(move |this, _, _, cx| {
                let pd = pd.clone();
                this.fields.retain(|k, _| !k.starts_with("fv-"));
                this.flush(cx);
                this.change(cx, |db| {
                    let vid = db.active_view().id.clone();
                    let Some(g) = db.filter_mut(&vid).and_then(|g| g.at_mut(&pd)) else { return false };
                    if i < g.conditions.len() {
                        g.conditions.remove(i);
                    }
                    db.tidy_filter(&vid);
                    true
                });
            }), cx));
            col = col.child(line);
        }
        for (j, sub) in g.groups.iter().enumerate() {
            let mut p = path.clone();
            p.push(j);
            col = col.child(self.render_group(t, sub, p, window, cx));
        }
        // Add.
        let mut add = div().flex().gap(t.space_1);
        let pa = path.clone();
        add = add.child(ui::tool(t, SharedString::from(format!("db-fa-{path:?}")), IconName::Plus, Some(tr!("editor-db-ui-add-filter").into()), false).on_mouse_down(MouseButton::Left, cx.listener(move |this, _, _, cx| {
            cx.stop_propagation();
            let pa = pa.clone();
            this.flush(cx);
            this.change(cx, |db| {
                let vid = db.active_view().id.clone();
                let first = db.properties[0].clone();
                let Some(g) = db.filter_mut(&vid).and_then(|g| g.at_mut(&pa)) else { return false };
                g.conditions.push(Condition::new(&first.id, FilterOp::first_of(first.ty), None));
                true
            });
        })));
        if depth < 2 {
            let pa = path.clone();
            add = add.child(ui::tool(t, SharedString::from(format!("db-fga-{path:?}")), IconName::Layers, Some(tr!("editor-db-ui-add-group").into()), false).on_mouse_down(MouseButton::Left, cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                let pa = pa.clone();
                this.flush(cx);
                this.change(cx, |db| {
                    let vid = db.active_view().id.clone();
                    let first = db.properties[0].clone();
                    let Some(g) = db.filter_mut(&vid).and_then(|g| g.at_mut(&pa)) else { return false };
                    let mut sub = Group::new(if g.logical == Logic::And { Logic::Or } else { Logic::And });
                    sub.conditions.push(Condition::new(&first.id, FilterOp::first_of(first.ty), None));
                    g.groups.push(sub);
                    true
                });
            })));
        }
        col.child(add).into_any_element()
    }

    fn pop_sort(&self, t: &Tokens, cx: &Context<Self>) -> Vec<AnyElement> {
        let view = self.active().clone();
        let db = self.db();
        let mut rows = vec![ui::label(t, &tr!("editor-db-ui-sort-order-of-this-view-the-first-on"))];
        for (i, s) in view.sorts.iter().enumerate() {
            let pname = db.property(&s.property_id).map(|p| p.name.clone()).unwrap_or_else(|| "(borrada)".into());
            let mut line = div().flex().items_center().gap(t.space_1).px(t.space_1).py(px(2.));
            line = line.child(self.pill(t, format!("db-sp-{i}"), &pname, Box::new(move |this, ev, _, cx| this.open_sub(Sub::SortProp(i), ev.position, cx)), cx));
            let desc = s.desc;
            line = line.child(self.pill(t, format!("db-sd-{i}"), &if desc { tr!("editor-db-ui-descending") } else { tr!("editor-db-ui-ascending") }, Box::new(move |this, _, _, cx| {
                this.change(cx, |db| {
                    let vid = db.active_view().id.clone();
                    let s = &mut db.view_mut(&vid).unwrap().sorts[i];
                    s.desc = !s.desc;
                    true
                });
            }), cx));
            line = line.child(div().flex_1());
            if i > 0 {
                line = line.child(self.icon_btn(t, format!("db-su-{i}"), IconName::ArrowUp, Box::new(move |this, _, _, cx| {
                    this.change(cx, |db| {
                        let vid = db.active_view().id.clone();
                        db.view_mut(&vid).unwrap().sorts.swap(i, i - 1);
                        true
                    });
                }), cx));
            }
            line = line.child(self.icon_btn(t, format!("db-sx-{i}"), IconName::X, Box::new(move |this, _, _, cx| {
                this.change(cx, |db| {
                    let vid = db.active_view().id.clone();
                    db.view_mut(&vid).unwrap().sorts.remove(i);
                    true
                });
            }), cx));
            rows.push(line.into_any_element());
        }
        if view.sorts.is_empty() {
            rows.push(self.note(t, &tr!("editor-db-ui-no-sorting-rows-stay-in-the-order-th")));
        }
        if view.sorts.len() < db.properties.len() {
            rows.push(self.item(t, "db-s-add".into(), Some(IconName::Plus), &tr!("editor-db-ui-add-sort"), false, false, Box::new(|this, _, _, cx| {
                this.change(cx, |db| {
                    let vid = db.active_view().id.clone();
                    db.add_sort(&vid)
                });
            }), cx));
        }
        rows
    }

    fn pop_visible(&self, t: &Tokens, cx: &Context<Self>) -> Vec<AnyElement> {
        let db = self.db();
        let view = db.active_view();
        let shown: Vec<String> = db.visible_properties(view).iter().map(|p| p.id.clone()).collect();
        let mut rows = vec![ui::label(t, &tr!("editor-db-ui-properties-visible-in-this-view"))];
        for p in &db.properties {
            let on = shown.contains(&p.id);
            let pid = p.id.clone();
            rows.push(
                ui::row(t, Some(ui::prop_icon(p.ty)), &p.name, on, false)
                    .id(SharedString::from(format!("db-vis-{}", p.id)))
                    .when(!on, |d| d.text_color(t.text_faint))
                    .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        let pid = pid.clone();
                        this.change(cx, |db| {
                            let vid = db.active_view().id.clone();
                            db.set_visible(&vid, &pid, !on)
                        });
                    }))
                    .into_any_element(),
            );
        }
        if shown.len() < db.properties.len() {
            rows.push(ui::sep(t));
            rows.push(self.item(t, "db-vis-all".into(), Some(IconName::Eye), &tr!("editor-db-ui-show-all"), false, false, Box::new(|this, _, _, cx| {
                this.change(cx, |db| {
                    let vid = db.active_view().id.clone();
                    db.view_mut(&vid).unwrap().visible.clear();
                    true
                });
            }), cx));
        }
        rows
    }

    fn pop_row(&self, t: &Tokens, rid: &str, cx: &Context<Self>) -> Vec<AnyElement> {
        let mut rows = Vec::new();
        let r = rid.to_string();
        rows.push(self.item(t, "db-r-open".into(), Some(IconName::PanelRight), &tr!("editor-db-ui-open"), false, false, Box::new(move |this, _, _, cx| this.open_sheet(&r, cx)), cx));
        if !self.locked() {
            let r = rid.to_string();
            rows.push(self.item(t, "db-r-below".into(), Some(IconName::Plus), &tr!("editor-db-ui-insert-below"), false, false, Box::new(move |this, _, _, cx| {
                this.close_pop(cx);
                if let Some(id) = this.add_row(Some(r.clone()), Vec::new(), cx) {
                    let title = this.db().title_property().id.clone();
                    this.selected = Some((id, title));
                }
            }), cx));
            let r = rid.to_string();
            rows.push(self.item(t, "db-r-dup".into(), Some(IconName::Copy), &tr!("editor-db-ui-duplicate"), false, false, Box::new(move |this, _, _, cx| {
                this.close_pop(cx);
                let r = r.clone();
                let mut new = None;
                this.change(cx, |db| {
                    new = db.duplicate_row(&r);
                    new.is_some()
                });
                if let Some(id) = new {
                    this.fresh_epoch += 1;
                    this.fresh.insert(id, this.fresh_epoch);
                }
            }), cx));
            rows.push(ui::sep(t));
            let r = rid.to_string();
            rows.push(self.item(t, "db-r-del".into(), Some(IconName::Trash2), &tr!("editor-db-ui-delete-row"), false, true, Box::new(move |this, _, window, cx| {
                this.close_pop(cx);
                let r = r.clone();
                this.change(cx, |db| db.delete_row(&r));
                window.focus(&this.focus, cx);
            }), cx));
        }
        rows
    }

    fn pop_select(&mut self, t: &Tokens, row: &str, prop: &str, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(p) = self.prop(prop) else { return Vec::new() };
        let f = self.field("opt-search", "", &tr!("editor-db-ui-search-or-create-an-option"), true, window, cx);
        let q = self.field_text("opt-search", cx).unwrap_or_default().trim().to_string();
        let db = self.db();
        let cur = value::list_of(&value::sanitize(&p, db.row(row).and_then(|r| r.values.get(prop))));
        let multi = p.ty == PropType::MultiSelect;
        let mut rows = vec![div().p(t.space_1).text_size(t.text_sm).child(f).into_any_element()];
        if !multi && !cur.is_empty() && q.is_empty() {
            let (r, pr) = (row.to_string(), prop.to_string());
            rows.push(self.item(t, "db-sel-none".into(), Some(IconName::X), &tr!("editor-db-ui-no-value"), false, false, Box::new(move |this, _, window, cx| {
                this.set_cell(&r, &pr, Value::String(String::new()), cx);
                this.close_pop(cx);
                window.focus(&this.focus, cx);
            }), cx));
        }
        let ql = q.to_lowercase();
        for (i, o) in p.options.iter().enumerate().filter(|(_, o)| ql.is_empty() || o.to_lowercase().contains(&ql)) {
            let on = cur.contains(o);
            let (r, pr, o2) = (row.to_string(), prop.to_string(), o.clone());
            rows.push(
                div()
                    .id(SharedString::from(format!("db-sel-{i}")))
                    .flex_none()
                    .h(t.tree_row)
                    .px(t.space_2)
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .rounded(t.radius_sm)
                    .cursor_pointer()
                    .hover(|s| s.bg(t.surface_raised_hover))
                    .child(ui::chip(t, o, ui::tint(t, i + 1)))
                    .child(div().flex_1())
                    .children(on.then(|| Icon::new(IconName::Check).size(t.icon_sm).color(t.accent)))
                    .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.choose_option(&r, &pr, &o2, window, cx);
                    }))
                    .into_any_element(),
            );
        }
        if !q.is_empty() && !p.options.iter().any(|o| o.eq_ignore_ascii_case(&q)) {
            let (r, pr, q2) = (row.to_string(), prop.to_string(), q.clone());
            rows.push(self.item(t, "db-sel-new".into(), Some(IconName::Plus), &tr!("editor-db-ui-create-option", name = q.as_str()), false, false, Box::new(move |this, _, window, cx| this.choose_option(&r, &pr, &q2, window, cx)), cx));
        }
        if p.options.is_empty() && q.is_empty() {
            rows.push(self.note(t, &tr!("editor-db-ui-type-to-create-the-first-option")));
        }
        rows
    }

    fn pop_date(&mut self, t: &Tokens, row: &str, prop: &str, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let f = self.field("date-text", "", &tr!("editor-db-ui-date-hint"), true, window, cx);
        let cur = self.db().row(row).and_then(|r| r.values.get(prop)).map(value::display).and_then(|s| value::parse_date(&s)).map(|d| d.day());
        let today = crate::clock::Clock::now().today();
        let (y, m) = self.pick_month;
        let mut rows = vec![div().p(t.space_1).text_size(t.text_sm).child(f).into_any_element()];
        // Month header.
        let nav = |this: &mut DatabaseView, d: i32| {
            let (y, m) = this.pick_month;
            let (ny, nm) = crate::clock::step_month(y as i32, m, d);
            this.pick_month = (ny as i64, nm);
        };
        rows.push(
            div()
                .flex()
                .items_center()
                .px(t.space_1)
                .py(t.space_1)
                .child(self.icon_btn(t, "db-dp-prev".into(), IconName::ChevronLeft, Box::new(move |this, _, _, cx| {
                    nav(this, -1);
                    cx.notify();
                }), cx))
                .child(div().flex_1().flex().justify_center().text_size(t.text_sm).text_color(t.text_strong).child(SharedString::from(format!("{} {y}", value::months_long()[(m - 1) as usize]))))
                .child(self.icon_btn(t, "db-dp-next".into(), IconName::ChevronRight, Box::new(move |this, _, _, cx| {
                    nav(this, 1);
                    cx.notify();
                }), cx))
                .into_any_element(),
        );
        let mut grid = div().flex().flex_col().px(t.space_1).gap(px(2.));
        let mut head = div().flex();
        for d in (1..=7).map(|i| folio_i18n::tr(&format!("common-weekday-letter-{i}"))) {
            head = head.child(div().flex_1().flex().justify_center().text_size(t.text_2xs).text_color(t.text_faint).child(d));
        }
        grid = grid.child(head);
        let (start, weeks) = crate::cal_model::month_grid(y, m, 0);
        for w in 0..weeks {
            let mut line = div().flex().gap(px(2.));
            for d in 0..7 {
                let day = start + w * 7 + d;
                let (_, dm, dd) = value::civil_from_days(day);
                let on = cur == Some(day);
                let is_today = day == today;
                let (r, pr) = (row.to_string(), prop.to_string());
                line = line.child(
                    div()
                        .id(SharedString::from(format!("db-dp-{day}")))
                        .flex_1()
                        .h(px(28.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(t.radius_sm)
                        .text_size(t.text_xs)
                        .text_color(if on { t.on_accent } else if dm != m { t.text_faint } else { t.text })
                        .when(on, |e| e.bg(t.accent))
                        .when(is_today && !on, |e| e.border_1().border_color(t.accent_border))
                        .cursor_pointer()
                        .hover(|s| s.bg(t.surface_raised_hover))
                        .child(SharedString::from(dd.to_string()))
                        .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.set_cell(&r, &pr, Value::String(value::DateTime::from_day(day).iso_date()), cx);
                            this.close_pop(cx);
                            window.focus(&this.focus, cx);
                        })),
                );
            }
            grid = grid.child(line);
        }
        rows.push(grid.into_any_element());
        rows.push(ui::sep(t));
        let (r, pr) = (row.to_string(), prop.to_string());
        rows.push(self.item(t, "db-dp-today".into(), Some(IconName::Calendar), &tr!("editor-db-ui-today"), false, false, Box::new(move |this, _, window, cx| {
            this.set_cell(&r, &pr, Value::String(value::DateTime::from_day(today).iso_date()), cx);
            this.close_pop(cx);
            window.focus(&this.focus, cx);
        }), cx));
        if cur.is_some() {
            let (r, pr) = (row.to_string(), prop.to_string());
            rows.push(self.item(t, "db-dp-clear".into(), Some(IconName::X), &tr!("editor-db-ui-clear-date"), false, false, Box::new(move |this, _, window, cx| {
                this.set_cell(&r, &pr, Value::String(String::new()), cx);
                this.close_pop(cx);
                window.focus(&this.focus, cx);
            }), cx));
        }
        rows
    }

    fn pop_relation(&mut self, t: &Tokens, row: &str, prop: &str, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(p) = self.prop(prop) else { return Vec::new() };
        let f = self.field("rel-search", "", &tr!("editor-db-ui-search-rows"), true, window, cx);
        let q = self.field_text("rel-search", cx).unwrap_or_default().to_lowercase();
        let db = self.db();
        let cur = value::list_of(&value::sanitize(&p, db.row(row).and_then(|r| r.values.get(prop))));
        let mut rows = vec![div().p(t.space_1).text_size(t.text_sm).child(f).into_any_element(), ui::label(t, &tr!("editor-db-ui-linked-rows", name = p.name.as_str()))];
        let mut n = 0;
        for r in db.rows.iter().filter(|r| r.id != row) {
            let title = db.row_title(r);
            let shown = if title.is_empty() { tr!("editor-db-ui-untitled") } else { title };
            if !q.is_empty() && !shown.to_lowercase().contains(&q) {
                continue;
            }
            n += 1;
            if n > 200 {
                break;
            }
            let on = cur.contains(&r.id);
            let (host, pr, target) = (row.to_string(), prop.to_string(), r.id.clone());
            rows.push(
                div()
                    .id(SharedString::from(format!("db-rel-{}", r.id)))
                    .flex_none()
                    .h(t.tree_row)
                    .px(t.space_2)
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .rounded(t.radius_sm)
                    .text_size(t.text_sm)
                    .cursor_pointer()
                    .hover(|s| s.bg(t.surface_raised_hover))
                    .child(cells::check(t, on))
                    .child(div().flex_1().truncate().child(SharedString::from(shown)))
                    .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        let (host, pr, target) = (host.clone(), pr.clone(), target.clone());
                        this.change(cx, |db| {
                            let Some(p) = db.property(&pr) else { return false };
                            let mut list = value::list_of(&value::sanitize(p, db.row(&host).and_then(|r| r.values.get(&pr))));
                            if list.contains(&target) {
                                list.retain(|x| *x != target);
                            } else {
                                list.push(target.clone());
                            }
                            db.set_value(&host, &pr, Value::from(list))
                        });
                    }))
                    .into_any_element(),
            );
        }
        if n == 0 {
            rows.push(self.note(t, &tr!("editor-db-ui-there-are-no-other-rows-to-link")));
        }
        rows
    }

    fn pop_files(&mut self, t: &Tokens, row: &str, prop: &str, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(p) = self.prop(prop) else { return Vec::new() };
        let f = self.field("file-new", "", &tr!("editor-db-ui-path-or-link-and-enter"), true, window, cx);
        let list = value::list_of(&value::sanitize(&p, self.db().row(row).and_then(|r| r.values.get(prop))));
        let mut rows = vec![ui::label(t, &p.name)];
        for (i, e) in list.iter().enumerate() {
            let (r, pr) = (row.to_string(), prop.to_string());
            let (name, addr) = super::media::file_entry(e);
            let entry = e.clone();
            let stored = addr.starts_with("attachments/");
            rows.push(
                div()
                    .id(SharedString::from(format!("db-fe-{i}")))
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .px(t.space_2)
                    .h(t.tree_row)
                    .rounded(t.radius_sm)
                    .text_size(t.text_sm)
                    .cursor_pointer()
                    .hover(|s| s.bg(t.surface_hover))
                    .child(Icon::new(if super::media::is_picture(&addr) { IconName::Image } else { IconName::Paperclip }).size(t.icon_sm).color(t.text_faint))
                    .child(div().flex_1().min_w_0().truncate().child(SharedString::from(name)))
                    .when(!stored, |d| d.child(div().flex_none().text_size(t.text_2xs).text_color(t.text_faint).child(if crate::attach::is_http_url(&addr) { "enlace" } else { "ruta" })))
                    // A click opens the file (an attachment through a copy outside the notebook).
                    .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.open_file(&entry, cx);
                    }))
                    .child(self.icon_btn(t, format!("db-fx-{i}"), IconName::X, Box::new(move |this, _, _, cx| {
                        let (r, pr) = (r.clone(), pr.clone());
                        this.change(cx, |db| {
                            let Some(p) = db.property(&pr) else { return false };
                            let mut list = value::list_of(&value::sanitize(p, db.row(&r).and_then(|x| x.values.get(&pr))));
                            if i < list.len() {
                                list.remove(i);
                            }
                            db.set_value(&r, &pr, Value::from(list))
                        });
                    }), cx))
                    .into_any_element(),
            );
        }
        if list.is_empty() && self.media.busy == 0 {
            rows.push(self.note(t, &tr!("editor-db-ui-no-files")));
        }
        if self.media.busy > 0 {
            rows.push(self.note(t, &tr!("editor-db-ui-saving-files", count = self.media.busy as i64)));
        }
        if let Some(n) = self.media.note.clone() {
            rows.push(div().px(t.space_2).py(t.space_1).text_size(t.text_xs).text_color(t.danger_text).child(SharedString::from(n)).into_any_element());
        }
        rows.push(div().p(t.space_1).text_size(t.text_sm).child(f).into_any_element());
        let (r, pr) = (row.to_string(), prop.to_string());
        rows.push(self.item(t, "db-files-pick".into(), Some(IconName::FolderOpen), &tr!("editor-db-ui-choose-a-file"), false, false, Box::new(move |this, _, window, cx| {
            this.pick_files(&r, &pr, window, cx);
        }), cx));
        rows
    }

    fn render_sub(&mut self, t: &Tokens, sub: &Sub, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let db = self.db().clone();
        let mut rows = Vec::new();
        match sub {
            Sub::FilterProp(path, i) => {
                rows.push(ui::label(t, &tr!("editor-db-ui-property")));
                let cur = self.active().filter.as_ref().and_then(|g| g.at(path)).and_then(|g| g.conditions.get(*i)).map(|c| c.property_id.clone());
                for p in &db.properties {
                    let (path, i, pid, ty) = (path.clone(), *i, p.id.clone(), p.ty);
                    rows.push(self.item(t, format!("db-sfp-{}", p.id), Some(ui::prop_icon(p.ty)), &p.name, cur.as_deref() == Some(p.id.as_str()), false, Box::new(move |this, _, _, cx| {
                        this.sub = None;
                        this.fields.retain(|k, _| !k.starts_with("fv-"));
                        let (path, pid) = (path.clone(), pid.clone());
                        this.flush(cx);
                        this.change(cx, |db| {
                            let vid = db.active_view().id.clone();
                            let Some(c) = db.filter_mut(&vid).and_then(|g| g.at_mut(&path)).and_then(|g| g.conditions.get_mut(i)) else { return false };
                            *c = Condition::new(&pid, FilterOp::first_of(ty), None);
                            true
                        });
                    }), cx));
                }
            }
            Sub::FilterOp(path, i) => {
                rows.push(ui::label(t, &tr!("editor-db-ui-condition")));
                let c = self.active().filter.as_ref().and_then(|g| g.at(path)).and_then(|g| g.conditions.get(*i)).cloned();
                let ty = c.as_ref().and_then(|c| db.property(&c.property_id)).map(|p| p.ty).unwrap_or(PropType::Text);
                for &op in FilterOp::ALL.iter().filter(|op| op.fits(ty)) {
                    let (path, i) = (path.clone(), *i);
                    rows.push(self.item(t, format!("db-sfo-{}", op.stored()), None, op.label(), c.as_ref().is_some_and(|c| c.op == op), false, Box::new(move |this, _, _, cx| {
                        this.sub = None;
                        let path = path.clone();
                        this.flush(cx);
                        this.change(cx, |db| {
                            let vid = db.active_view().id.clone();
                            let Some(c) = db.filter_mut(&vid).and_then(|g| g.at_mut(&path)).and_then(|g| g.conditions.get_mut(i)) else { return false };
                            c.set_op(op);
                            true
                        });
                    }), cx));
                }
            }
            Sub::FilterValue(path, i) => {
                let c = self.active().filter.as_ref().and_then(|g| g.at(path)).and_then(|g| g.conditions.get(*i)).cloned();
                let Some(c) = c else { return rows };
                let Some(p) = db.property(&c.property_id) else { return rows };
                let multi = c.op == FilterOp::InList;
                let cur = c.value.as_ref().map(value::list_of).unwrap_or_default();
                rows.push(ui::label(t, &if multi { tr!("editor-db-ui-values-multiple") } else { tr!("editor-db-ui-value") }));
                for (k, o) in p.options.iter().enumerate() {
                    let on = cur.contains(o);
                    let (path, i, o2) = (path.clone(), *i, o.clone());
                    rows.push(
                        div()
                            .id(SharedString::from(format!("db-sfv-{k}")))
                            .flex_none()
                            .h(t.tree_row)
                            .px(t.space_2)
                            .flex()
                            .items_center()
                            .gap(t.space_2)
                            .rounded(t.radius_sm)
                            .cursor_pointer()
                            .hover(|s| s.bg(t.surface_raised_hover))
                            .child(ui::chip(t, o, ui::tint(t, k + 1)))
                            .child(div().flex_1())
                            .children(on.then(|| Icon::new(IconName::Check).size(t.icon_sm).color(t.accent)))
                            .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                if !multi {
                                    this.sub = None;
                                }
                                let (path, o2) = (path.clone(), o2.clone());
                                this.change(cx, |db| {
                                    let vid = db.active_view().id.clone();
                                    let Some(c) = db.filter_mut(&vid).and_then(|g| g.at_mut(&path)).and_then(|g| g.conditions.get_mut(i)) else { return false };
                                    if multi {
                                        let mut l = c.value.as_ref().map(value::list_of).unwrap_or_default();
                                        if l.contains(&o2) {
                                            l.retain(|x| *x != o2);
                                        } else {
                                            l.push(o2);
                                        }
                                        c.value = Some(Value::from(l));
                                    } else {
                                        c.value = Some(Value::String(o2));
                                    }
                                    true
                                });
                                cx.notify();
                            }))
                            .into_any_element(),
                    );
                }
                if p.options.is_empty() {
                    rows.push(self.note(t, &tr!("editor-db-ui-this-property-has-no-options")));
                }
            }
            Sub::SortProp(i) => {
                rows.push(ui::label(t, &tr!("editor-db-ui-sort-by")));
                let cur = self.active().sorts.get(*i).map(|s| s.property_id.clone());
                for p in &db.properties {
                    let (i, pid) = (*i, p.id.clone());
                    rows.push(self.item(t, format!("db-ssp-{}", p.id), Some(ui::prop_icon(p.ty)), &p.name, cur.as_deref() == Some(p.id.as_str()), false, Box::new(move |this, _, _, cx| {
                        this.sub = None;
                        let pid = pid.clone();
                        this.change(cx, |db| {
                            let vid = db.active_view().id.clone();
                            let Some(s) = db.view_mut(&vid).unwrap().sorts.get_mut(i) else { return false };
                            s.property_id = pid;
                            true
                        });
                    }), cx));
                }
            }
            Sub::PropType(pid) => {
                rows.push(ui::label(t, &tr!("editor-db-ui-property-type")));
                let cur = db.property(pid).map(|p| p.ty);
                for &ty in PropType::ALL {
                    let pid = pid.clone();
                    rows.push(self.item(t, format!("db-spt-{}", ty.stored()), Some(ui::prop_icon(ty)), ty.label(), cur == Some(ty), false, Box::new(move |this, ev, window, cx| {
                        this.sub = None;
                        let pid2 = pid.clone();
                        let changed = this.change(cx, |db| db.set_type(&pid2, ty));
                        if changed && matches!(ty, PropType::Select | PropType::MultiSelect | PropType::Formula | PropType::Rollup) {
                            this.open_pop(Pop::PropConfig(pid.clone()), ev.position, window, cx);
                        }
                    }), cx));
                }
            }
        }
        rows
    }
}

fn parse_fv(k: &str) -> (Vec<usize>, usize) {
    let rest = &k[3..];
    let (path, i) = rest.rsplit_once('-').unwrap_or(("", rest));
    let path = path.split('.').filter(|s| !s.is_empty()).filter_map(|s| s.parse().ok()).collect();
    (path, i.parse().unwrap_or(0))
}
