//! The choosers of a cell for people, places, dates and the rows of another database, and how a relation and a rollup
//! are set up.

use folio_core::database::geo::Place;
use folio_core::database::value::{self, DAY_MS, DateTime, When};
use folio_core::database::{Condition, FilterOp, LOCAL, ME, PropType, Property, filter, rollup_fits, rollup_ops};
use folio_i18n::tr;
use folio_ui::{Icon, IconName, Tokens};
use gpui::{AnyElement, Context, MouseButton, MouseDownEvent, ParentElement, SharedString, Styled, Window, div, prelude::*, px};
use serde_json::Value;

use super::cells;
use super::ui;
use super::view::{DatabaseView, Pop, Sub};

/// Rows listed at once: the rest, by searching.
const MOST: usize = 200;

impl DatabaseView {
    /// What a list cell has.
    fn listed(&self, row: &str, prop: &str) -> Vec<String> {
        self.db().property(prop).map(|p| value::list_of(&value::sanitize(p, self.db().row(row).and_then(|r| r.values.get(prop))))).unwrap_or_default()
    }

    /// Put something in a list cell, or take it out.
    pub(super) fn toggle_in(&mut self, row: &str, prop: &str, one: &str, cx: &mut Context<Self>) {
        let mut l = self.listed(row, prop);
        if l.iter().any(|x| x == one) { l.retain(|x| x != one) } else { l.push(one.to_string()) }
        self.set_cell(row, prop, Value::from(l), cx);
    }

    fn check_row(&self, t: &Tokens, id: String, on: bool, lead: Option<AnyElement>, text: &str, act: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static, cx: &Context<Self>) -> AnyElement {
        div()
            .id(SharedString::from(id))
            .flex_none()
            .min_h(t.tree_row)
            .px(t.space_2)
            .flex()
            .items_center()
            .gap(t.space_2)
            .rounded(t.radius_sm)
            .text_size(t.text_sm)
            .text_color(t.text)
            .cursor_pointer()
            .hover(|s| s.bg(t.surface_raised_hover))
            .child(cells::check(t, on))
            .children(lead)
            .child(div().flex_1().min_w_0().truncate().child(SharedString::from(text.to_string())))
            .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                act(this, window, cx);
                cx.notify();
            }))
            .into_any_element()
    }

    fn clear_field(&self, key: &str, cx: &mut Context<Self>) {
        if let Some((f, _)) = self.fields.get(key) {
            f.update(cx, |f, cx| f.clear(cx));
        }
    }

    fn failure(&self, t: &Tokens) -> Option<AnyElement> {
        self.failed.clone().map(|e| div().px(t.space_2).py(t.space_1).text_size(t.text_xs).text_color(t.danger_text).child(SharedString::from(e)).into_any_element())
    }

    // ------------------------------------------------------------------------- people

    pub(super) fn pop_person(&mut self, t: &Tokens, row: &str, prop: &str, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let f = self.field("person-search", "", &tr!("editor-db-ui-search-or-add-someone"), true, window, cx);
        let q = self.field_text("person-search", cx).unwrap_or_default().trim().to_string();
        let ql = q.to_lowercase();
        let cur = self.listed(row, prop);
        let mut all = self.db().people();
        // (those that are in the cell, first)
        all.sort_by_key(|n| !cur.contains(n));
        let mut rows = vec![div().p(t.space_1).text_size(t.text_sm).child(f).into_any_element()];
        for n in all.iter().filter(|n| ql.is_empty() || n.to_lowercase().contains(&ql)).take(MOST) {
            let (r, p, who) = (row.to_string(), prop.to_string(), n.clone());
            rows.push(self.check_row(t, format!("db-who-{n}"), cur.contains(n), Some(ui::face(t, n)), n, move |this, _, cx| {
                this.toggle_in(&r, &p, &who, cx);
                this.clear_field("person-search", cx);
            }, cx));
        }
        if !q.is_empty() && !all.iter().any(|n| n.to_lowercase() == ql) {
            let (r, p, who) = (row.to_string(), prop.to_string(), q.clone());
            rows.push(self.item(t, "db-who-new".into(), Some(IconName::Plus), &tr!("editor-db-ui-add-named", name = q.as_str()), false, false, Box::new(move |this, _, _, cx| {
                this.toggle_in(&r, &p, &who, cx);
                this.clear_field("person-search", cx);
            }), cx));
        } else if all.is_empty() {
            rows.push(self.note(t, &tr!("editor-db-ui-type-a-name")));
        }
        // Which of them is the reader: «Yo» in a filter.
        if let [one] = cur.as_slice()
            && !self.around.me.contains(one)
            && self.host.writer.is_some()
        {
            let who = one.clone();
            rows.push(ui::sep(t));
            rows.push(self.item(t, "db-who-me".into(), Some(IconName::User), &tr!("editor-db-ui-that-is-me", name = one.as_str()), false, false, Box::new(move |this, _, _, cx| {
                let name = who.clone();
                this.in_store("database: me", cx, move |s| s.add_me(&name), |v, _, cx| v.look_around(cx));
            }), cx));
        }
        rows.extend(self.failure(t));
        rows
    }

    pub(super) fn person_typed(&mut self, row: &str, prop: &str, text: &str, cx: &mut Context<Self>) {
        let q = text.trim();
        if q.is_empty() {
            self.close_pop(cx);
            return;
        }
        let ql = q.to_lowercase();
        let all = self.db().people();
        let one = all.iter().find(|n| n.to_lowercase() == ql).or_else(|| all.iter().find(|n| n.to_lowercase().starts_with(&ql))).cloned().unwrap_or_else(|| q.to_string());
        self.toggle_in(row, prop, &one, cx);
        self.clear_field("person-search", cx);
    }

    // ------------------------------------------------------------------------- places

    pub(super) fn pop_place(&mut self, t: &Tokens, row: &str, prop: &str, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let cur = self.db().row(row).and_then(|r| r.values.get(prop)).and_then(|v| Place::parse(&value::display(v)));
        let f = self.field("place-text", &cur.as_ref().map(Place::label).unwrap_or_default(), &tr!("editor-db-ui-place-hint"), true, window, cx);
        let q = self.field_text("place-text", cx).unwrap_or_default();
        let mut rows = vec![div().p(t.space_1).text_size(t.text_sm).child(f).into_any_element()];
        for (i, c) in folio_weather::find(&q, 6).into_iter().enumerate() {
            let (r, p) = (row.to_string(), prop.to_string());
            let place = Place::new(&c.name, Some((c.lat, c.lon)));
            rows.push(self.item(t, format!("db-pl-{i}"), Some(IconName::MapPin), &c.whereabouts(), cur.as_ref() == Some(&place), false, Box::new(move |this, _, window, cx| {
                this.set_cell(&r, &p, Value::String(place.encode()), cx);
                this.done_picking(window, cx);
            }), cx));
        }
        if let Some(c) = cur {
            rows.push(ui::sep(t));
            if c.at.is_none() {
                rows.push(self.note(t, &tr!("editor-db-ui-place-not-placed")));
            }
            let url = c.url();
            rows.push(self.item(t, "db-pl-open".into(), Some(IconName::Globe), "OpenStreetMap", false, false, Box::new(move |_, _, _, cx| cx.open_url(&url)), cx));
            let (r, p) = (row.to_string(), prop.to_string());
            rows.push(self.item(t, "db-pl-none".into(), Some(IconName::X), &tr!("editor-db-ui-no-value"), false, false, Box::new(move |this, _, window, cx| {
                this.set_cell(&r, &p, Value::String(String::new()), cx);
                this.done_picking(window, cx);
            }), cx));
        }
        rows
    }

    /// Enter: the city that is called just like that, a point, or only a name.
    pub(super) fn place_typed(&mut self, row: &str, prop: &str, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let text = text.trim();
        let cur = self.db().row(row).and_then(|r| r.values.get(prop)).and_then(|v| Place::parse(&value::display(v)));
        // (nothing was changed in it: it does not lose where it is)
        if cur.as_ref().is_none_or(|c| c.label() != text) {
            let mut place = Place::typed(text);
            if place.at.is_none()
                && let Some(c) = folio_weather::find(text, 1).into_iter().find(|c| c.name.to_lowercase() == text.to_lowercase())
            {
                place = Place::new(&c.name, Some((c.lat, c.lon)));
            }
            self.set_cell(row, prop, Value::String(place.encode()), cx);
        }
        self.done_picking(window, cx);
    }

    fn done_picking(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_pop(cx);
        window.focus(&self.focus, cx);
    }

    // -------------------------------------------------------------------------- dates

    fn when_of(&self, row: &str, prop: &str) -> Option<When> {
        self.db().row(row).and_then(|r| r.values.get(prop)).and_then(|v| When::parse(&value::display(v)))
    }

    fn set_when(&mut self, row: &str, prop: &str, w: When, cx: &mut Context<Self>) {
        self.set_cell(row, prop, Value::String(w.iso()), cx);
        for (key, d) in [("time-from", Some(w.at)), ("time-to", w.end)] {
            if let (Some((f, _)), Some(d)) = (self.fields.get(key), d) {
                f.update(cx, |f, cx| f.set_value(&clock(d), cx));
            }
        }
        if let Some((f, _)) = self.fields.get("date-text") {
            f.update(cx, |f, cx| f.set_value(&w.written(), cx));
        }
    }

    /// A day pressed: the date, or one of the two ends of a stretch.
    fn day_pressed(&mut self, row: &str, prop: &str, day: i64, window: &mut Window, cx: &mut Context<Self>) {
        let on = |d: DateTime| DateTime(DateTime::from_day(day).0 + d.ms_of_day());
        let Some(cur) = self.when_of(row, prop) else {
            let at = DateTime::from_day(day);
            self.set_when(row, prop, When { at, timed: false, end: self.pick_end.then_some(at) }, cx);
            if !self.pick_end {
                self.done_picking(window, cx);
            }
            return;
        };
        match cur.end {
            Some(end) if self.pick_end && day >= cur.at.day() => {
                self.pick_end = false;
                self.set_when(row, prop, When { end: Some(on(end).max(cur.at)), ..cur }, cx);
            }
            Some(_) => {
                self.pick_end = true;
                self.set_when(row, prop, When { at: on(cur.at), end: Some(on(cur.at)), ..cur }, cx);
            }
            None => {
                self.set_when(row, prop, When { at: on(cur.at), ..cur }, cx);
                if !cur.timed {
                    self.done_picking(window, cx);
                }
            }
        }
    }

    pub(super) fn date_typed(&mut self, row: &str, prop: &str, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let t = text.trim();
        let today = crate::clock::Clock::now().today();
        let one = |s: &str| When::parse(s.trim()).or_else(|| crate::dateparse::parse(s.trim(), today, &[]).due_day.map(|d| When::day(DateTime::from_day(d))));
        let read = || {
            let (a, b) = [" – ", " - ", "/"].iter().find_map(|sep| t.split_once(sep)).unwrap_or((t, ""));
            match (When::parse(t), one(a), one(b)) {
                (Some(w), ..) => Some(w),
                (_, Some(a), Some(b)) if b.at >= a.at => Some(When { end: Some(b.at), ..a }),
                _ => one(t),
            }
        };
        if t.is_empty() {
            self.set_cell(row, prop, Value::String(String::new()), cx);
        } else if let Some(w) = read() {
            self.set_cell(row, prop, Value::String(w.iso()), cx);
        } else {
            if let Some((f, _)) = self.fields.get("date-text") {
                f.update(cx, |f, cx| f.fail(cx));
            }
            return;
        }
        self.done_picking(window, cx);
    }

    /// The time written in one of the two fields.
    pub(super) fn time_typed(&mut self, row: &str, prop: &str, key: &str, text: &str, cx: &mut Context<Self>) -> bool {
        let (Some(cur), Some(ms)) = (self.when_of(row, prop), time_of(text)) else { return false };
        let on = |d: DateTime| DateTime(DateTime::from_day(d.day()).0 + ms);
        let mut w = When { timed: true, ..cur };
        if key == "time-to" { w.end = w.end.map(on) } else { w.at = on(w.at) }
        // (an end before the start is moved with it)
        w.end = w.end.map(|e| e.max(w.at));
        if w != cur {
            self.set_cell(row, prop, Value::String(w.iso()), cx);
        }
        true
    }

    pub(super) fn pop_date(&mut self, t: &Tokens, row: &str, prop: &str, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let f = self.field("date-text", "", &tr!("editor-db-ui-date-hint"), true, window, cx);
        let cur = self.when_of(row, prop);
        let today = crate::clock::Clock::now().today();
        let mut rows = vec![div().p(t.space_1).text_size(t.text_sm).child(f).into_any_element()];
        let span = cur.map(|w| (w.at.day(), w.last_day()));
        let (r, p) = (row.to_string(), prop.to_string());
        rows.push(self.month_grid(t, span, today, move |this, day, window, cx| this.day_pressed(&r, &p, day, window, cx), cx));
        rows.push(ui::sep(t));
        if let Some(w) = cur.filter(|w| w.timed) {
            let from = self.field("time-from", &clock(w.at), "9:30", false, window, cx);
            let to = w.end.map(|e| self.field("time-to", &clock(e), "10:30", false, window, cx));
            let one = |f| div().flex_1().child(f);
            rows.push(div().px(t.space_1).pb(t.space_1).flex().items_center().gap(t.space_1).text_size(t.text_sm).child(one(from)).children(to.map(|f| div().flex_1().flex().items_center().gap(t.space_1).child(div().text_color(t.text_faint).child("–")).child(one(f)))).into_any_element());
        }
        let ranged = cur.is_some_and(|w| w.end.is_some());
        let base = move || cur.unwrap_or(When::day(DateTime::from_day(today)));
        let (r, p) = (row.to_string(), prop.to_string());
        rows.push(self.item(t, "db-dp-end".into(), Some(IconName::ArrowRight), &tr!("editor-db-ui-end-date"), ranged, false, Box::new(move |this, _, _, cx| {
            let w = base();
            this.pick_end = !ranged;
            this.set_when(&r, &p, When { end: (!ranged).then_some(w.at), ..w }, cx);
        }), cx));
        let timed = cur.is_some_and(|w| w.timed);
        let (r, p) = (row.to_string(), prop.to_string());
        rows.push(self.item(t, "db-dp-time".into(), Some(IconName::Clock), &tr!("editor-db-ui-with-time"), timed, false, Box::new(move |this, _, _, cx| {
            let w = base();
            // (the next hour, and one more for the end)
            let next = (i64::from(crate::clock::Clock::now().hour()) + 1).min(22) * 3_600_000;
            let day = |d: DateTime, ms: i64| DateTime(DateTime::from_day(d.day()).0 + ms);
            let new = if timed { When { at: day(w.at, 0), timed: false, end: w.end.map(|e| day(e, 0)) } } else { When { at: day(w.at, next), timed: true, end: w.end.map(|e| day(e, next + 3_600_000)) } };
            this.fields.retain(|k, _| !k.starts_with("time-"));
            this.set_when(&r, &p, new, cx);
        }), cx));
        rows.push(ui::sep(t));
        let (r, p) = (row.to_string(), prop.to_string());
        rows.push(self.item(t, "db-dp-today".into(), Some(IconName::Calendar), &tr!("editor-db-ui-today"), false, false, Box::new(move |this, _, window, cx| this.day_pressed(&r, &p, today, window, cx)), cx));
        if cur.is_some() {
            let (r, p) = (row.to_string(), prop.to_string());
            rows.push(self.item(t, "db-dp-clear".into(), Some(IconName::X), &tr!("editor-db-ui-clear-date"), false, false, Box::new(move |this, _, window, cx| {
                this.set_cell(&r, &p, Value::String(String::new()), cx);
                this.done_picking(window, cx);
            }), cx));
        }
        rows
    }

    /// A month with its days, and `span` marked in it.
    fn month_grid(&self, t: &Tokens, span: Option<(i64, i64)>, today: i64, act: impl Fn(&mut Self, i64, &mut Window, &mut Context<Self>) + Clone + 'static, cx: &Context<Self>) -> AnyElement {
        let (y, m) = self.pick_month;
        let step = |d: i32| -> Box<dyn Fn(&mut Self, &MouseDownEvent, &mut Window, &mut Context<Self>)> {
            Box::new(move |this, _, _, _| {
                let (y, m) = this.pick_month;
                let (ny, nm) = crate::clock::step_month(y as i32, m, d);
                this.pick_month = (ny as i64, nm);
            })
        };
        let head = div()
            .flex()
            .items_center()
            .px(t.space_1)
            .py(t.space_1)
            .child(self.icon_btn(t, "db-dp-prev".into(), IconName::ChevronLeft, step(-1), cx))
            .child(div().flex_1().flex().justify_center().text_size(t.text_sm).text_color(t.text_strong).child(SharedString::from(format!("{} {y}", value::months_long()[(m - 1) as usize]))))
            .child(self.icon_btn(t, "db-dp-next".into(), IconName::ChevronRight, step(1), cx));
        let mut grid = div().flex().flex_col().px(t.space_1).gap(px(2.));
        grid = grid.child(div().flex().children((1..=7).map(|i| div().flex_1().flex().justify_center().text_size(t.text_2xs).text_color(t.text_faint).child(folio_i18n::tr(&format!("common-weekday-letter-{i}"))))));
        let (start, weeks) = crate::cal_model::month_grid(y, m, 0);
        for w in 0..weeks {
            let mut line = div().flex();
            for d in 0..7 {
                let day = start + w * 7 + d;
                let (_, dm, dd) = value::civil_from_days(day);
                let end = span.is_some_and(|(a, b)| day == a || day == b);
                let inside = span.is_some_and(|(a, b)| (a..=b).contains(&day));
                let act = act.clone();
                line = line.child(
                    div().flex_1().when(inside && !end, |e| e.bg(t.accent_faint)).child(
                        folio_ui::tap(SharedString::from(format!("db-dp-{day}")))
                            .w_full()
                            .h(px(28.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(t.radius_sm)
                            .text_size(t.text_xs)
                            .text_color(if end { t.on_accent } else if dm != m { t.text_faint } else { t.text })
                            .when(end, |e| e.bg(t.accent))
                            .when(day == today && !end, |e| e.border_1().border_color(t.accent_border))
                            .cursor_pointer()
                            .when(!end, |e| e.hover(|s| s.bg(t.surface_raised_hover)))
                            .child(SharedString::from(dd.to_string()))
                            .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                act(this, day, window, cx);
                                cx.notify();
                            })),
                    ),
                );
            }
            grid = grid.child(line);
        }
        div().child(head).child(grid).into_any_element()
    }

    // --------------------------------------------------------------------- relations

    pub(super) fn pop_relation(&mut self, t: &Tokens, row: &str, prop: &str, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(p) = self.prop(prop) else { return Vec::new() };
        let f = self.field("rel-search", "", &tr!("editor-db-ui-search-rows"), true, window, cx);
        let typed = self.field_text("rel-search", cx).unwrap_or_default().trim().to_string();
        let q = typed.to_lowercase();
        let mut rows = vec![div().p(t.space_1).text_size(t.text_sm).child(f).into_any_element()];
        let Some(of) = self.db().related(&p) else {
            rows.push(self.note(t, &tr!("editor-db-ui-that-database-is-gone")));
            return rows;
        };
        let cur = self.listed(row, prop);
        let itself = std::ptr::eq(of, self.db());
        let mut all: Vec<_> = of.rows.iter().filter(|r| !itself || r.id != row).map(|r| of.linked_row(r)).filter(|l| q.is_empty() || l.title.to_lowercase().contains(&q)).collect();
        all.sort_by_key(|l| !cur.contains(&l.id));
        let more = all.len().saturating_sub(MOST);
        let none = all.is_empty();
        let exact = all.iter().any(|l| l.title.to_lowercase() == q);
        for l in all.into_iter().take(MOST) {
            let (r, pr, id) = (row.to_string(), prop.to_string(), l.id.clone());
            let shown = if l.title.is_empty() { tr!("editor-db-ui-untitled") } else { l.title };
            rows.push(self.check_row(t, format!("db-rel-{}", l.id), cur.contains(&l.id), None, &shown, move |this, _, cx| this.toggle_in(&r, &pr, &id, cx), cx));
        }
        if more > 0 {
            rows.push(self.note(t, &tr!("editor-db-ui-more", count = more as i64)));
        }
        if none && q.is_empty() {
            rows.push(self.note(t, &tr!("editor-db-ui-there-are-no-other-rows-to-link")));
        }
        if !q.is_empty() && !exact {
            let (r, pr, name) = (row.to_string(), prop.to_string(), typed.clone());
            rows.push(self.item(t, "db-rel-new".into(), Some(IconName::Plus), &tr!("editor-db-ui-create-option", name = typed.as_str()), false, false, Box::new(move |this, _, _, cx| this.create_linked(&r, &pr, &name, cx)), cx));
        }
        rows.extend(self.failure(t));
        rows
    }

    /// Enter in the search of a relation: the row that is called so, the only one left, or a new one.
    pub(super) fn linked_typed(&mut self, row: &str, prop: &str, text: &str, cx: &mut Context<Self>) {
        let q = text.trim().to_lowercase();
        let Some(p) = self.prop(prop).filter(|_| !q.is_empty()) else { return self.close_pop(cx) };
        let Some(of) = self.db().related(&p) else { return };
        let hits: Vec<(String, String)> = of.rows.iter().filter(|r| r.id != row).map(|r| (r.id.clone(), of.row_title(r).to_lowercase())).filter(|(_, t)| t.contains(&q)).collect();
        match hits.iter().find(|(_, t)| *t == q).or(if let [one] = hits.as_slice() { Some(one) } else { None }) {
            Some((id, _)) => {
                self.toggle_in(row, prop, id, cx);
                self.clear_field("rel-search", cx);
            }
            None if hits.is_empty() => self.create_linked(row, prop, text, cx),
            None => {}
        }
    }

    /// A row more in the database of a relation, linked.
    pub(super) fn create_linked(&mut self, row: &str, prop: &str, name: &str, cx: &mut Context<Self>) {
        let Some(p) = self.prop(prop) else { return };
        let (row, prop, name) = (row.to_string(), prop.to_string(), name.trim().to_string());
        self.clear_field("rel-search", cx);
        let add = move |db: &mut folio_core::database::Database| {
            let title = db.title_property().id.clone();
            db.add_row_with(&[(title.as_str(), Value::String(name.clone()))])
        };
        if p.relation_target.as_deref().is_none_or(folio_store::related::is_itself) {
            self.change(cx, |db| {
                let id = add(db);
                db.link(&row, &prop, &id, true)
            });
            return;
        }
        let (key, now, who) = (p.relation_target.clone().unwrap_or_default(), self.ctx.now_ms, self.who(cx));
        self.in_store(
            "database: linked row",
            cx,
            move |s| {
                let mut id = String::new();
                s.change_database(&key, now, who.as_deref(), |db| {
                    id = add(db);
                    true
                })?;
                anyhow::ensure!(!id.is_empty(), "the database is gone");
                Ok(id)
            },
            move |v, id, cx| {
                v.toggle_in(&row, &prop, &id, cx);
                v.look_around(cx);
            },
        );
    }

    /// What a relation points at, and whether it is seen from there too.
    pub(super) fn relation_config(&self, t: &Tokens, p: &Property, cx: &Context<Self>) -> Vec<AnyElement> {
        let target = p.relation_target.as_deref().filter(|t| !t.is_empty()).unwrap_or(LOCAL);
        let itself = target == LOCAL || self.around.own.iter().any(|o| o == target);
        let name = if itself {
            tr!("editor-db-ui-this-database")
        } else {
            self.others.iter().find(|d| d.key.as_deref() == Some(target)).map_or_else(|| tr!("editor-db-ui-another-database"), |d| d.name.clone())
        };
        let mut rows = vec![ui::label(t, &tr!("editor-db-ui-relates-to"))];
        let id = p.id.clone();
        rows.push(self.opens_sub(t, "db-rel-to", IconName::Table, &name, Sub::Target(id.clone()), cx));
        let both = p.back_relation.is_some();
        let label = if itself { tr!("editor-db-ui-relation-both-here") } else { tr!("editor-db-ui-relation-both") };
        rows.push(self.item(t, "db-rel-both".into(), Some(IconName::Repeat), &label, both, false, Box::new(move |this, _, _, cx| {
            this.failed = None;
            this.relate_both(&id, !both, cx);
        }), cx));
        rows.extend(self.failure(t));
        rows
    }

    /// A line that opens a list beside it.
    fn opens_sub(&self, t: &Tokens, id: &str, icon: IconName, text: &str, sub: Sub, cx: &Context<Self>) -> AnyElement {
        ui::row(t, Some(icon), text, false, false)
            .id(SharedString::from(id.to_string()))
            .child(Icon::new(IconName::ChevronRight).size(t.icon_sm).color(t.text_faint))
            .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                this.open_sub(sub.clone(), ev.position + gpui::point(px(40.), px(-10.)), cx);
            }))
            .into_any_element()
    }

    pub(super) fn rollup_config(&self, t: &Tokens, p: &Property, cx: &Context<Self>) -> Vec<AnyElement> {
        let db = self.db();
        let mut rows = vec![ui::label(t, &tr!("editor-db-ui-relation"))];
        let rels: Vec<&Property> = db.properties.iter().filter(|q| q.ty == PropType::Relation).collect();
        if rels.is_empty() {
            rows.push(self.note(t, &tr!("editor-db-ui-add-a-relation-property-first")));
            return rows;
        }
        for q in &rels {
            let (id, qid) = (p.id.clone(), q.id.clone());
            rows.push(self.item(t, format!("db-rr-{}", q.id), Some(IconName::ArrowUpRight), &q.name, p.rollup_relation.as_deref() == Some(q.id.as_str()), false, Box::new(move |this, _, _, cx| {
                let (id, qid) = (id.clone(), qid.clone());
                this.change(cx, |db| {
                    let first = db.property(&qid).and_then(|q| db.related(q)).and_then(|d| d.properties.first()).map(|q| q.id.clone());
                    let Some(p) = db.property_mut(&id).filter(|p| p.rollup_relation.as_ref() != Some(&qid)) else { return false };
                    (p.rollup_relation, p.rollup_target, p.rollup_op) = (Some(qid), first, Some("count".into()));
                    true
                });
            }), cx));
        }
        let Some(of) = p.rollup_relation.as_deref().and_then(|r| db.property(r)).and_then(|r| db.related(r)) else {
            rows.push(self.note(t, &tr!("editor-db-ui-that-database-is-gone")));
            return rows;
        };
        let target = p.rollup_target.as_deref().and_then(|x| of.property(x));
        rows.push(ui::label(t, &tr!("editor-db-ui-property-to-summarize")));
        rows.push(self.opens_sub(t, "db-ro-target", target.map_or(IconName::Type, |q| ui::prop_icon(q.ty)), &target.map_or_else(|| tr!("editor-db-ui-choose"), |q| q.name.clone()), Sub::RollupTarget(p.id.clone()), cx));
        rows.push(ui::label(t, &tr!("editor-db-ui-calculation")));
        let op = p.rollup_op.as_deref().unwrap_or("count");
        let says = rollup_ops().into_iter().find(|(o, _)| *o == op).map_or(op, |(_, l)| l);
        rows.push(self.opens_sub(t, "db-ro-op", IconName::Sigma, says, Sub::RollupOp(p.id.clone()), cx));
        rows
    }

    /// The lists of [`Sub::Target`], [`Sub::RollupTarget`] and [`Sub::RollupOp`].
    pub(super) fn setup_sub(&self, t: &Tokens, sub: &Sub, cx: &Context<Self>) -> Vec<AnyElement> {
        let mut rows = Vec::new();
        let db = self.db();
        match sub {
            Sub::Target(id) => {
                rows.push(ui::label(t, &tr!("editor-db-ui-relates-to")));
                let Some(p) = db.property(id) else { return rows };
                let target = p.relation_target.as_deref().filter(|t| !t.is_empty()).unwrap_or(LOCAL);
                let me = folio_store::related::DatabaseRef { page: String::new(), block: self.host.block_id.clone(), name: tr!("editor-db-ui-this-database"), page_title: String::new(), key: self.host.group.clone() };
                let itself = target == LOCAL || self.around.own.iter().any(|o| o == target);
                for (i, d) in std::iter::once(&me).chain(self.others.iter().filter(|d| !self.is_this(d))).enumerate() {
                    let on = if i == 0 { itself } else { d.key.as_deref() == Some(target) };
                    let name = if d.page_title.is_empty() || d.page_title == d.name { d.name.clone() } else { format!("{} · {}", d.name, d.page_title) };
                    let (id, d) = (id.clone(), d.clone());
                    rows.push(self.item(t, format!("db-to-{i}"), Some(IconName::Table), &name, on, false, Box::new(move |this, _, _, cx| {
                        this.sub = None;
                        this.failed = None;
                        if !on {
                            this.relate(&id, &d, cx);
                        }
                    }), cx));
                }
            }
            Sub::RollupTarget(id) => {
                rows.push(ui::label(t, &tr!("editor-db-ui-property-to-summarize")));
                let Some(p) = db.property(id) else { return rows };
                let Some(of) = p.rollup_relation.as_deref().and_then(|r| db.property(r)).and_then(|r| db.related(r)) else { return rows };
                for q in &of.properties {
                    let (id, q2) = (id.clone(), q.clone());
                    rows.push(self.item(t, format!("db-rt-{}", q.id), Some(ui::prop_icon(q.ty)), &q.name, p.rollup_target.as_deref() == Some(q.id.as_str()), false, Box::new(move |this, _, _, cx| {
                        this.sub = None;
                        this.change(cx, |db| {
                            let Some(p) = db.property_mut(&id) else { return false };
                            p.rollup_target = Some(q2.id.clone());
                            if !p.rollup_op.as_deref().is_some_and(|op| rollup_fits(op, &q2)) {
                                p.rollup_op = Some("show_original".into());
                            }
                            true
                        });
                    }), cx));
                }
            }
            Sub::RollupOp(id) => {
                rows.push(ui::label(t, &tr!("editor-db-ui-calculation")));
                let Some(p) = db.property(id) else { return rows };
                let target = p.rollup_relation.as_deref().and_then(|r| db.property(r)).and_then(|r| db.related(r)).and_then(|d| d.property(p.rollup_target.as_deref()?));
                for (op, label) in rollup_ops().into_iter().filter(|(op, _)| target.is_none_or(|q| rollup_fits(op, q))) {
                    let id = id.clone();
                    rows.push(self.item(t, format!("db-ro-{op}"), None, label, p.rollup_op.as_deref().unwrap_or("count") == op, false, Box::new(move |this, _, _, cx| {
                        this.sub = None;
                        this.change(cx, |db| db.property_mut(&id).map(|p| p.rollup_op = Some(op.to_string())).is_some());
                    }), cx));
                }
            }
            _ => {}
        }
        rows
    }

    // ----------------------------------------------------------------------- filters

    pub(super) fn filter_values(&self, p: &Property, c: &Condition) -> Option<Vec<(String, String)>> {
        filter::choices(self.db(), p, c)
    }
}

fn clock(d: DateTime) -> String {
    let m = d.ms_of_day() / 60_000;
    format!("{}:{:02}", m / 60, m % 60)
}

/// «9:30», «9.30», «930», «9»: how far into the day.
fn time_of(s: &str) -> Option<i64> {
    let s = s.trim().trim_end_matches(['h', 'H']);
    let (h, m) = match s.split_once([':', '.', 'h']) {
        Some((h, m)) => (h, m),
        None if s.is_ascii() && s.len() > 2 => s.split_at(s.len() - 2),
        None => (s, "0"),
    };
    let (h, m): (i64, i64) = (h.trim().parse().ok()?, m.trim().parse().ok()?);
    ((0..24).contains(&h) && (0..60).contains(&m)).then_some((h * 60 + m) * 60_000).filter(|ms| *ms < DAY_MS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn db_time_of() {
        let at = |h: i64, m: i64| Some((h * 60 + m) * 60_000);
        assert_eq!((time_of("9:30"), time_of("930"), time_of("9"), time_of("21.05"), time_of("9h")), (at(9, 30), at(9, 30), at(9, 0), at(21, 5), at(9, 0)));
        assert_eq!((time_of("24:00"), time_of("9:75"), time_of("ayer"), time_of("ñañ")), (None, None, None, None));
        assert_eq!(clock(DateTime(DateTime::from_day(20_000).0 + 9 * 3_600_000 + 5 * 60_000)), "9:05");
    }
}
