//! Changes to a database, kept consistent: deleting a property forgets it in every view,
//! renaming an option renames it in the rows, a new property shows in the views that list
//! their properties, and so on. The app applies one of these, encodes, and writes the block
//! (one undo step).

use folio_i18n::tr;
use serde_json::Value;

use super::model::{Database, Group, Logic, PropType, Property, Row, SortSpec, View, ViewType, new_id};
use super::value::{display, list_of, sanitize};

impl Database {
    /// A new empty row at the end (or after `after`); its id.
    pub fn add_row(&mut self, after: Option<&str>) -> String {
        let row = Row::new(&new_id("r"));
        let id = row.id.clone();
        let at = after.and_then(|a| self.row_index(a)).map(|i| i + 1).unwrap_or(self.rows.len());
        self.rows.insert(at, row);
        id
    }

    /// A new row with some values already set (a card added to a board column, an event on a day).
    pub fn add_row_with(&mut self, values: &[(&str, Value)]) -> String {
        let id = self.add_row(None);
        for (p, v) in values {
            self.set_value(&id, p, v.clone());
        }
        id
    }

    pub fn duplicate_row(&mut self, id: &str) -> Option<String> {
        let i = self.row_index(id)?;
        let mut copy = self.rows[i].clone();
        copy.id = new_id("r");
        let nid = copy.id.clone();
        self.rows.insert(i + 1, copy);
        Some(nid)
    }

    /// Delete a row; links to it from relations go too.
    pub fn delete_row(&mut self, id: &str) -> bool {
        let Some(i) = self.row_index(id) else { return false };
        self.rows.remove(i);
        let rels: Vec<String> = self.properties.iter().filter(|p| p.ty == PropType::Relation).map(|p| p.id.clone()).collect();
        for r in &mut self.rows {
            for p in &rels {
                if let Some(Value::Array(a)) = r.values.get_mut(p) {
                    a.retain(|x| x.as_str() != Some(id));
                }
            }
        }
        true
    }

    /// Move row `id` next to `anchor` (before it, or after it).
    pub fn move_row(&mut self, id: &str, anchor: &str, before: bool) -> bool {
        if id == anchor {
            return false;
        }
        let Some(from) = self.row_index(id) else { return false };
        let row = self.rows.remove(from);
        let Some(a) = self.row_index(anchor) else {
            self.rows.insert(from, row);
            return false;
        };
        self.rows.insert(if before { a } else { a + 1 }, row);
        true
    }

    /// Set a cell (stored the way its property keeps values). Computed properties are not set.
    pub fn set_value(&mut self, row: &str, prop: &str, v: Value) -> bool {
        let Some(p) = self.property(prop) else { return false };
        if p.ty.is_fixed() {
            return false;
        }
        let v = sanitize(p, Some(&v));
        let Some(i) = self.row_index(row) else { return false };
        let cur = self.rows[i].values.get(prop);
        if cur == Some(&v) {
            return false;
        }
        // The other side of a relation with the database itself.
        let back = p.back_relation.clone().filter(|b| b != prop && p.ty == PropType::Relation && matches!(p.relation_target.as_deref(), None | Some("" | super::around::LOCAL)));
        if let Some(back) = back {
            let had = cur.map(list_of).unwrap_or_default();
            let has = list_of(&v);
            for (id, on) in had.iter().filter(|x| !has.contains(x)).map(|x| (x, false)).chain(has.iter().filter(|x| !had.contains(x)).map(|x| (x, true))) {
                self.link(id, &back, row, on);
            }
        }
        self.rows[i].values.insert(prop.to_string(), v);
        true
    }

    /// A new property at the end (shown in every view that lists its properties); its id.
    pub fn add_property(&mut self, name: &str, ty: PropType) -> String {
        let name = if name.trim().is_empty() { tr!("editor-db-default-property") } else { name.trim().to_string() };
        let name = self.unique_property_name(&name, None);
        let p = Property::new(&new_id("p"), &name, ty);
        let id = p.id.clone();
        self.properties.push(p);
        for v in &mut self.views {
            if !v.visible.is_empty() {
                v.visible.push(id.clone());
            }
        }
        match ty {
            PropType::Rollup => self.default_rollup(&id),
            PropType::Relation => self.properties.last_mut().into_iter().for_each(|p| p.relation_target = Some(super::around::LOCAL.into())),
            PropType::Id => self.number_rows(),
            _ => {}
        }
        id
    }

    /// `name`, or `name 2`, `name 3`… so that no two properties share it (formulas read names).
    pub fn unique_property_name(&self, name: &str, except: Option<&str>) -> String {
        let taken = |n: &str| self.properties.iter().any(|p| Some(p.id.as_str()) != except && p.name.eq_ignore_ascii_case(n));
        if !taken(name) {
            return name.to_string();
        }
        let mut k = 2;
        while taken(&format!("{name} {k}")) {
            k += 1;
        }
        format!("{name} {k}")
    }

    /// Delete a property everywhere (never the last one).
    pub fn remove_property(&mut self, id: &str) -> bool {
        if self.properties.len() <= 1 {
            return false;
        }
        let Some(i) = self.properties.iter().position(|p| p.id == id) else { return false };
        self.properties.remove(i);
        for r in &mut self.rows {
            r.values.remove(id);
        }
        let clear = |o: &mut Option<String>| {
            if o.as_deref() == Some(id) {
                *o = None;
            }
        };
        for v in &mut self.views {
            clear(&mut v.group_by);
            clear(&mut v.calendar_date);
            clear(&mut v.gallery_image);
            clear(&mut v.gallery_title);
            clear(&mut v.timeline_start);
            clear(&mut v.timeline_end);
            clear(&mut v.timeline_group_by);
            clear(&mut v.rows_by);
            clear(&mut v.map_by);
            v.totals.retain(|(p, _)| p != id);
            clear(&mut v.chart.x);
            clear(&mut v.chart.y);
            clear(&mut v.chart.by);
            v.form.fields.retain(|f| f.prop != id);
            v.visible.retain(|p| p != id);
            v.sorts.retain(|s| s.property_id != id);
            v.column_widths.retain(|(p, _)| p != id);
            if let Some(f) = &mut v.filter {
                f.forget_prop(id);
                if f.is_empty() {
                    v.filter = None;
                }
            }
        }
        // (a rollup of another database says ids of the other)
        let far: Vec<String> = self.properties.iter().filter(|p| p.ty == PropType::Relation && !matches!(p.relation_target.as_deref(), None | Some("" | super::around::LOCAL))).map(|p| p.id.clone()).collect();
        for p in &mut self.properties {
            if !p.rollup_relation.as_ref().is_some_and(|r| far.contains(r)) {
                clear(&mut p.rollup_target);
            }
            clear(&mut p.rollup_relation);
            clear(&mut p.back_relation);
            p.ai_inputs.retain(|x| x != id);
        }
        true
    }

    pub fn rename_property(&mut self, id: &str, name: &str) -> bool {
        let name = name.trim();
        if name.is_empty() {
            return false;
        }
        let name = self.unique_property_name(name, Some(id));
        let Some(p) = self.property_mut(id) else { return false };
        if p.name == name {
            return false;
        }
        let old = std::mem::replace(&mut p.name, name.clone());
        // Formulas that read the property by name keep working.
        for q in &mut self.properties {
            if let Some(f) = &mut q.formula {
                *f = rename_in_formula(f, &old, &name);
            }
        }
        true
    }

    /// Change a property's type. Values stay as stored (they read according to the new type);
    /// a text property that becomes a selection gets its distinct values as options.
    pub fn set_type(&mut self, id: &str, ty: PropType) -> bool {
        let Some(i) = self.properties.iter().position(|p| p.id == id) else { return false };
        if self.properties[i].ty == ty && self.properties[i].raw_type.is_none() {
            return false;
        }
        if matches!(ty, PropType::Select | PropType::MultiSelect) {
            let mut opts = self.properties[i].options.clone();
            for r in &self.rows {
                let Some(v) = r.values.get(id) else { continue };
                let items = if ty == PropType::MultiSelect { list_of(v) } else { vec![display(v)] };
                for s in items.into_iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
                    if !opts.contains(&s) && opts.len() < 100 {
                        opts.push(s);
                    }
                }
            }
            self.properties[i].options = opts;
        }
        let p = &mut self.properties[i];
        p.ty = ty;
        p.raw_type = None;
        if ty == PropType::Relation && p.relation_target.is_none() {
            p.relation_target = Some(super::around::LOCAL.into());
        }
        match ty {
            PropType::Rollup => self.default_rollup(id),
            PropType::Id => self.number_rows(),
            _ => {}
        }
        true
    }

    /// Point a relation at another database (or itself). What it had is of the other one: it goes, and so does what a
    /// rollup worked out of it.
    pub fn set_target(&mut self, id: &str, target: &str) -> bool {
        let Some(p) = self.property_mut(id).filter(|p| p.ty == PropType::Relation && p.relation_target.as_deref() != Some(target)) else { return false };
        p.relation_target = Some(target.to_string());
        p.back_relation = None;
        for r in &mut self.rows {
            r.values.remove(id);
        }
        let first = self.property(id).and_then(|p| self.related(p)).and_then(|d| d.properties.first()).map(|p| p.id.clone());
        for p in self.properties.iter_mut().filter(|p| p.rollup_relation.as_deref() == Some(id)) {
            p.rollup_target = first.clone();
        }
        true
    }

    /// The other side of the relation `prop` of `from`, that points here: a relation from here to there, that says the
    /// same. `from_key`: what `from` is called; `name`: that of the new column. Its id.
    pub fn reflect(&mut self, from: &Database, from_key: &str, prop: &str, name: &str) -> String {
        let id = self.add_property(name, PropType::Relation);
        for r in &from.rows {
            for other in r.values.get(prop).map(list_of).unwrap_or_default() {
                self.link(&other, &id, &r.id, true);
            }
        }
        if let Some(p) = self.property_mut(&id) {
            (p.relation_target, p.back_relation) = (Some(from_key.to_string()), Some(prop.to_string()));
        }
        id
    }

    /// The same in a relation of this database with itself. Whether it did something.
    pub fn reflect_here(&mut self, prop: &str, name: &str) -> bool {
        if self.property(prop).is_none_or(|p| p.ty != PropType::Relation || p.back_relation.is_some()) {
            return false;
        }
        let me = self.clone();
        let id = self.reflect(&me, super::LOCAL, prop, name);
        if let Some(p) = self.property_mut(prop) {
            p.back_relation = Some(id);
        }
        true
    }

    /// Take what `now` says of one row, and the options its columns have of more. For who changes it from its page.
    pub fn adopt_row(&mut self, now: &Database, row: &str) -> bool {
        let Some(said) = now.row(row) else { return false };
        let mut did = false;
        for p in &now.properties {
            for o in &p.options {
                did |= self.property(&p.id).is_some_and(|q| !q.options.contains(o)) && self.add_option(&p.id, o);
            }
            if let Some(v) = said.values.get(&p.id).filter(|_| self.property(&p.id).is_some_and(|q| q.ty == p.ty))
                && self.row(row).is_some_and(|r| r.values.get(&p.id) != Some(v))
            {
                did |= self.set_value(row, &p.id, v.clone());
            }
        }
        did
    }

    /// Give their number to the rows that have none.
    pub fn number_rows(&mut self) {
        let mut next = self.rows.iter().filter_map(|r| r.extra.get(super::stamp::NUMBER)?.as_i64()).max().unwrap_or(0);
        for r in self.rows.iter_mut().filter(|r| !r.extra.contains_key(super::stamp::NUMBER)) {
            next += 1;
            r.extra.insert(super::stamp::NUMBER.into(), next.into());
        }
    }

    fn default_rollup(&mut self, id: &str) {
        let rel = self.properties.iter().find(|p| p.ty == PropType::Relation).map(|p| p.id.clone());
        let target = rel.as_deref().and_then(|r| self.related(self.property(r)?)).unwrap_or(self).properties.first().map(|p| p.id.clone());
        if let Some(p) = self.property_mut(id) {
            if p.rollup_relation.is_none() {
                p.rollup_relation = rel;
            }
            if p.rollup_target.is_none() {
                p.rollup_target = target;
            }
            if p.rollup_op.is_none() {
                p.rollup_op = Some("count".into());
            }
        }
    }

    /// Move a property `delta` places (left < 0, right > 0).
    pub fn move_property(&mut self, id: &str, delta: i32) -> bool {
        let Some(i) = self.properties.iter().position(|p| p.id == id) else { return false };
        let j = i as i64 + delta as i64;
        if j < 0 || j >= self.properties.len() as i64 {
            return false;
        }
        let p = self.properties.remove(i);
        self.properties.insert(j as usize, p);
        true
    }

    pub fn add_option(&mut self, prop: &str, name: &str) -> bool {
        let name = name.trim();
        let Some(p) = self.property_mut(prop) else { return false };
        if name.is_empty() || p.options.iter().any(|o| o == name) {
            return false;
        }
        p.options.push(name.to_string());
        true
    }

    /// Rename an option, in the rows too.
    pub fn rename_option(&mut self, prop: &str, old: &str, new: &str) -> bool {
        let new = new.trim();
        let Some(p) = self.property_mut(prop) else { return false };
        if new.is_empty() || old == new || p.options.iter().any(|o| o == new) {
            return false;
        }
        let Some(o) = p.options.iter_mut().find(|o| *o == old) else { return false };
        *o = new.to_string();
        for v in self.views.iter_mut().filter(|v| v.rows_by.as_deref() == Some(prop)) {
            v.folded.iter_mut().filter(|k| *k == old).for_each(|k| *k = new.to_string());
        }
        for r in &mut self.rows {
            match r.values.get_mut(prop) {
                Some(Value::String(s)) if s == old => *s = new.to_string(),
                Some(Value::Array(a)) => {
                    for x in a.iter_mut() {
                        if x.as_str() == Some(old) {
                            *x = Value::String(new.to_string());
                        }
                    }
                }
                _ => {}
            }
        }
        true
    }

    /// Remove an option; the rows that had it lose it.
    pub fn remove_option(&mut self, prop: &str, name: &str) -> bool {
        let Some(p) = self.property_mut(prop) else { return false };
        let before = p.options.len();
        p.options.retain(|o| o != name);
        if p.options.len() == before {
            return false;
        }
        for r in &mut self.rows {
            match r.values.get_mut(prop) {
                Some(Value::String(s)) if s == name => s.clear(),
                Some(Value::Array(a)) => a.retain(|x| x.as_str() != Some(name)),
                _ => {}
            }
        }
        true
    }

    pub fn move_option(&mut self, prop: &str, name: &str, delta: i32) -> bool {
        let Some(p) = self.property_mut(prop) else { return false };
        let Some(i) = p.options.iter().position(|o| o == name) else { return false };
        let j = i as i64 + delta as i64;
        if j < 0 || j >= p.options.len() as i64 {
            return false;
        }
        let o = p.options.remove(i);
        p.options.insert(j as usize, o);
        true
    }

    // -------------------------------------------------------------------------------- views

    /// `base`, or `base 2`… so that no two views share a name.
    pub fn unique_view_name(&self, base: &str, except: Option<&str>) -> String {
        let base = if base.trim().is_empty() { tr!("editor-db-default-view") } else { base.trim().to_string() };
        let taken = |n: &str| self.views.iter().any(|v| Some(v.id.as_str()) != except && v.name.trim().eq_ignore_ascii_case(n));
        if !taken(&base) {
            return base.to_string();
        }
        let mut k = 2;
        while taken(&format!("{base} {k}")) {
            k += 1;
        }
        format!("{base} {k}")
    }

    /// A new view of type `ty`, set up from the properties there are (the first selection to
    /// group by, the first date for the calendar and timeline); made the active view. Its id.
    pub fn add_view(&mut self, ty: ViewType) -> String {
        let mut v = View::new(&new_id("v"), &self.unique_view_name(ty.label(), None), ty);
        self.configure_view(&mut v);
        let id = v.id.clone();
        let inside = if ty == ViewType::Panel { self.fill_panel(&mut v) } else { Vec::new() };
        self.views.push(v);
        self.views.extend(inside);
        self.active_view_id = Some(id.clone());
        id
    }

    /// Fill in what a view of its type needs, when it is missing.
    pub fn configure_view(&self, v: &mut View) {
        let first = |t: PropType| self.properties.iter().find(|p| p.ty == t).map(|p| p.id.clone());
        let dates: Vec<String> = self.properties.iter().filter(|p| p.ty.is_date()).map(|p| p.id.clone()).collect();
        match v.ty {
            ViewType::Board if v.group_by.as_deref().and_then(|g| self.property(g)).is_none() => v.group_by = first(PropType::Select),
            ViewType::Calendar if v.calendar_date.as_deref().and_then(|g| self.property(g)).is_none() => v.calendar_date = dates.first().cloned(),
            // A new gallery shows the pictures of the first files property, when there is one.
            ViewType::Gallery if v.gallery_image.is_none() => v.gallery_image = first(PropType::Files),
            ViewType::Chart => v.chart.fill(self),
            ViewType::Map if v.map_by.as_deref().and_then(|g| self.property(g)).is_none() => v.map_by = first(PropType::Place),
            ViewType::Timeline => {
                if v.timeline_start.as_deref().and_then(|g| self.property(g)).is_none() {
                    v.timeline_start = dates.first().cloned();
                }
                if v.timeline_end.is_none() {
                    v.timeline_end = dates.get(1).cloned();
                }
            }
            _ => {}
        }
    }

    pub fn duplicate_view(&mut self, id: &str) -> Option<String> {
        let i = self.views.iter().position(|v| v.id == id)?;
        let within = self.panel_of(id).map(|p| p.id.clone());
        let mut v = self.views[i].clone();
        v.id = new_id("v");
        v.name = self.unique_view_name(&format!("{} (copia)", self.views[i].name), None);
        self.copy_tiles(&mut v);
        let nid = v.id.clone();
        self.views.insert(i + 1, v);
        // The copy of one in a panel goes after it, in the panel.
        match within.and_then(|p| self.view_mut(&p)) {
            Some(p) => {
                let at = p.panel.iter().position(|t| t.view == id).unwrap_or(0);
                let mut t = p.panel[at].clone();
                t.view = nid.clone();
                p.panel.insert(at + 1, t);
            }
            None => self.active_view_id = Some(nid.clone()),
        }
        Some(nid)
    }

    /// Delete a view (never the last one); the active view moves to a neighbour.
    pub fn delete_view(&mut self, id: &str) -> bool {
        let Some(i) = self.views.iter().position(|v| v.id == id) else { return false };
        let inside = self.panel_of(id).is_some();
        if !inside && self.tabs().len() <= 1 {
            return false;
        }
        let near: Vec<String> = self.tabs().iter().map(|v| v.id.clone()).collect();
        let gone = self.views.remove(i);
        self.views.retain(|v| !gone.panel.iter().any(|t| t.view == v.id));
        for v in &mut self.views {
            v.panel.retain(|t| t.view != id);
        }
        if self.active_view_id.as_deref() == Some(id) || self.active_view_id.as_deref().and_then(|a| self.view(a)).is_none() {
            let at = near.iter().position(|v| v == id).unwrap_or(0);
            self.active_view_id = near[..at].iter().rev().chain(&near[at..]).find(|v| self.view(v).is_some()).cloned();
        }
        true
    }

    pub fn rename_view(&mut self, id: &str, name: &str) -> bool {
        let name = self.unique_view_name(name, Some(id));
        let Some(v) = self.view_mut(id) else { return false };
        if v.name == name {
            return false;
        }
        v.name = name;
        true
    }

    pub fn move_view(&mut self, id: &str, delta: i32) -> bool {
        let Some(i) = self.views.iter().position(|v| v.id == id) else { return false };
        // (in a panel: among those of the panel)
        if let Some((p, at)) = self.panel_of(id).and_then(|p| Some((p.id.clone(), p.panel.iter().position(|t| t.view == id)?))) {
            return usize::try_from(at as i64 + delta as i64).is_ok_and(|to| self.move_tile(&p, id, to));
        }
        // Past the next one with a tab: those in a panel are not seen here.
        let tabs: Vec<String> = self.tabs().iter().map(|v| v.id.clone()).collect();
        let to = tabs.iter().position(|t| t == id).and_then(|n| usize::try_from(n as i64 + delta as i64).ok()).and_then(|n| tabs.get(n));
        let Some(j) = to.and_then(|t| self.views.iter().position(|v| v.id == *t)) else { return false };
        let v = self.views.remove(i);
        self.views.insert(j, v);
        true
    }

    /// Change a view's type, setting up what the new type needs.
    pub fn set_view_type(&mut self, id: &str, ty: ViewType) -> bool {
        let Some(i) = self.views.iter().position(|v| v.id == id) else { return false };
        if self.views[i].ty == ty {
            return false;
        }
        let mut v = self.views[i].clone();
        v.ty = ty;
        v.raw_type = None;
        self.configure_view(&mut v);
        // What a panel had goes with it; what becomes one starts with something in it.
        let gone: Vec<String> = std::mem::take(&mut v.panel).into_iter().map(|t| t.view).collect();
        let inside = if ty == ViewType::Panel { self.fill_panel(&mut v) } else { Vec::new() };
        self.views[i] = v;
        self.views.retain(|v| !gone.contains(&v.id));
        self.views.extend(inside);
        true
    }

    /// Show or hide a property in a view (at least one stays visible).
    pub fn set_visible(&mut self, view: &str, prop: &str, on: bool) -> bool {
        let all: Vec<String> = self.properties.iter().map(|p| p.id.clone()).collect();
        let Some(v) = self.view_mut(view) else { return false };
        if v.visible.is_empty() {
            v.visible = all.clone();
        }
        let has = v.visible.iter().any(|p| p == prop);
        if on == has {
            return false;
        }
        if on {
            v.visible.push(prop.to_string());
        } else {
            if v.visible.len() <= 1 {
                return false;
            }
            v.visible.retain(|p| p != prop);
        }
        // Back to "everything" when everything is listed.
        if all.iter().all(|p| v.visible.contains(p)) {
            v.visible.clear();
        }
        true
    }

    /// Add a sort to a view (on the first property not sorted yet).
    pub fn add_sort(&mut self, view: &str) -> bool {
        let used: Vec<String> = self.view(view).map(|v| v.sorts.iter().map(|s| s.property_id.clone()).collect()).unwrap_or_default();
        let Some(p) = self.properties.iter().find(|p| !used.contains(&p.id)).map(|p| p.id.clone()) else { return false };
        let Some(v) = self.view_mut(view) else { return false };
        v.sorts.push(SortSpec::new(&p, false));
        true
    }

    /// The filter of a view, created when missing.
    pub fn filter_mut(&mut self, view: &str) -> Option<&mut Group> {
        let v = self.view_mut(view)?;
        Some(v.filter.get_or_insert_with(|| Group::new(Logic::And)))
    }

    /// Drop an empty filter.
    pub fn tidy_filter(&mut self, view: &str) {
        if let Some(v) = self.view_mut(view)
            && v.filter.as_ref().is_some_and(|f| f.conditions.is_empty() && f.groups.is_empty())
        {
            v.filter = None;
        }
    }
}

/// Which part of a timeline bar is dragged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarDrag {
    /// The whole bar: start and end move together.
    Move,
    /// The left edge: the start date (never after the end).
    Start,
    /// The right edge: the end date (never before the start).
    End,
}

/// `s` (a `YYYY-MM-DD…` date) moved by `days`, keeping whatever follows the date (a time, a
/// zone) as it was written. `None` when `s` is not a date.
pub fn shift_date(s: &str, days: i64) -> Option<String> {
    let s = s.trim();
    if let Some((a, b)) = s.split_once('/') {
        return Some(format!("{}/{}", shift_date(a, days)?, shift_date(b, days)?));
    }
    super::value::parse_date(s)?;
    let num = |r: std::ops::Range<usize>| s.get(r).and_then(|x| x.parse::<i64>().ok());
    let day = super::value::days_from_civil(num(0..4)?, num(5..7)?, num(8..10)?) + days;
    let (y, m, d) = super::value::civil_from_days(day);
    Some(format!("{y:04}-{m:02}-{d:02}{}", s.get(10..).unwrap_or("")))
}

impl Database {
    /// Whether the timeline of `view` lets its bars be dragged: start (and end, when there is
    /// one) are plain date properties, not formulas.
    pub fn timeline_draggable(&self, view: &View) -> (bool, bool) {
        let plain = |id: Option<&str>| id.and_then(|i| self.property(i)).is_some_and(|p| p.ty == PropType::Date);
        let start = plain(view.timeline_start.as_deref());
        (start, start && view.timeline_end.as_deref().is_none_or(|e| plain(Some(e))))
    }

    /// Drag a row's bar in the timeline of `view` by `days`. A missing end reads as the start
    /// (a one-day bar). One call is one change (the app writes it as one undo step).
    pub fn drag_bar(&mut self, view: &str, row: &str, what: BarDrag, days: i64) -> bool {
        if days == 0 {
            return false;
        }
        let Some(v) = self.view(view).cloned() else { return false };
        let (can_start, can_end) = self.timeline_draggable(&v);
        let (Some(sp), Some(r)) = (v.timeline_start.clone(), self.row(row)) else { return false };
        if !can_start || what == BarDrag::End && !can_end {
            return false;
        }
        let text = |p: &str| r.values.get(p).map(display).unwrap_or_default();
        let start = text(&sp);
        // Without a property for the end, or with one that says nothing, the end is that of the date itself.
        let ep = v.timeline_end.clone().filter(|e| can_end && *e != sp);
        if let Some(w) = super::value::When::parse(&start).filter(|w| ep.is_none() || w.end.is_some() && text(ep.as_deref().unwrap_or("")).is_empty()) {
            let day = super::value::DAY_MS;
            let end = w.end.unwrap_or(w.at);
            let (at, end) = match what {
                BarDrag::Move => (w.at.0 + days * day, end.0 + days * day),
                BarDrag::Start => (w.at.0 + days.min(end.day() - w.at.day()) * day, end.0),
                BarDrag::End => (w.at.0, end.0 + days.max(w.at.day() - end.day()) * day),
            };
            let at = super::value::DateTime(at);
            let end = Some(super::value::DateTime(end)).filter(|e| *e > at);
            return self.set_value(row, &sp, Value::String(super::value::When { at, end, ..w }.iso()));
        }
        let Some(s0) = super::value::parse_date(&start).map(|d| d.day()) else { return false };
        let end = ep.as_deref().map(text).filter(|e| super::value::parse_date(e).is_some_and(|d| d.day() >= s0));
        let e0 = end.as_deref().and_then(super::value::parse_date).map(|d| d.day()).unwrap_or(s0);
        let mut changed = false;
        match what {
            BarDrag::Move => {
                if let Some(ns) = shift_date(&start, days) {
                    changed |= self.set_value(row, &sp, Value::String(ns));
                }
                if let (Some(ep), Some(e)) = (ep.as_deref(), end.as_deref())
                    && let Some(ne) = shift_date(e, days)
                {
                    changed |= self.set_value(row, ep, Value::String(ne));
                }
            }
            BarDrag::Start => {
                let d = days.min(e0 - s0);
                if let Some(ns) = shift_date(&start, d) {
                    changed |= self.set_value(row, &sp, Value::String(ns));
                }
            }
            BarDrag::End => {
                let Some(ep) = ep.as_deref() else { return false };
                let d = days.max(s0 - e0);
                // A bar without an end grows from its start (the end is written as a plain date).
                let base = end.clone().unwrap_or_else(|| start.get(..10).unwrap_or(&start).to_string());
                if let Some(ne) = shift_date(&base, d) {
                    changed |= self.set_value(row, ep, Value::String(ne));
                }
            }
        }
        changed
    }
}

impl Group {
    pub(crate) fn forget_prop(&mut self, prop: &str) {
        self.conditions.retain(|c| c.property_id != prop);
        for g in &mut self.groups {
            g.forget_prop(prop);
        }
        self.groups.retain(|g| !g.is_empty());
    }
}

/// `src` with every reference to property `old` renamed to `new`.
pub fn rename_in_formula(src: &str, old: &str, new: &str) -> String {
    super::formula::rename(src, old, new)
}

/// The same, only for whole arguments, as the previous Folio wrote them.
pub(super) fn rename_argument(src: &str, old: &str, new: &str) -> String {
    let mut out = String::new();
    let mut cur = String::new();
    let mut quote = false;
    let flush = |cur: &mut String, out: &mut String| {
        let t = cur.trim();
        if t == old {
            let lead = &cur[..cur.len() - cur.trim_start().len()];
            let trail = &cur[cur.trim_end().len()..];
            out.push_str(lead);
            out.push_str(new);
            out.push_str(trail);
        } else {
            out.push_str(cur);
        }
        cur.clear();
    };
    for ch in src.chars() {
        if ch == '"' {
            quote = !quote;
            cur.push(ch);
            continue;
        }
        if !quote && matches!(ch, '(' | ')' | ',') {
            // Text before "(" is a function name, not a property.
            if ch == '(' {
                out.push_str(&cur);
                cur.clear();
            } else {
                flush(&mut cur, &mut out);
            }
            out.push(ch);
            continue;
        }
        cur.push(ch);
    }
    flush(&mut cur, &mut out);
    out
}
