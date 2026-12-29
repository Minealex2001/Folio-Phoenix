//! What a database reads outside of itself: the other databases its relations point at, who the people are and which
//! of them is the reader. Whoever opens a database fills it (`folio_store::databases`); it is never written.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, OnceLock};

use super::model::{Database, PropType, Property, Row};
use super::value::{self, Ctx, list_of};

/// The relation of a database with itself.
pub const LOCAL: &str = "local-db";
/// Who reads, in a filter.
pub const ME: &str = "@me";
/// In a property of people: the address of each, by their name.
pub const EMAILS: &str = "emails";

#[derive(Clone, Debug, Default)]
pub struct Around {
    /// The other databases, by what a relation calls them.
    pub tables: Arc<BTreeMap<String, Arc<Database>>>,
    /// What the relations of the others call this one.
    pub own: Vec<String>,
    /// The names of the reader.
    pub me: Vec<String>,
    /// How each of `tables` was when it was read (`folio_store::related`).
    pub marks: Arc<BTreeMap<String, u64>>,
}

/// Two databases that say the same are the same, whatever is around.
impl PartialEq for Around {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// Where each row is, found out once. It may be old: who asks checks.
#[derive(Debug, Default)]
pub(super) struct Ids(OnceLock<HashMap<String, usize>>);

impl Clone for Ids {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl PartialEq for Ids {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// Where something is worked out: from which database (the one that knows what is around) and when.
#[derive(Clone, Copy)]
pub struct Scope<'a> {
    pub root: &'a Database,
    pub ctx: Ctx,
}

impl<'a> Scope<'a> {
    /// The database a relation of `from` points at.
    pub fn target(&self, from: &'a Database, p: &Property) -> Option<&'a Database> {
        match p.relation_target.as_deref().map(str::trim) {
            None | Some("" | LOCAL) => Some(from),
            Some(t) if self.root.around.own.iter().any(|o| o == t) => Some(self.root),
            Some(t) => self.root.around.tables.get(t).map(|d| &**d),
        }
    }
}

/// The other side of a relation with another database: `row` of `target` has to have `other` in `prop`, or not to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Echo {
    pub target: String,
    pub prop: String,
    pub row: String,
    pub other: String,
    pub on: bool,
}

/// A row a relation points at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Linked {
    pub id: String,
    pub title: String,
    pub page: Option<String>,
}

impl Database {
    /// Row `id`, without looking at all of them where it is known.
    pub(super) fn find(&self, id: &str) -> Option<&Row> {
        let ids = self.ids.0.get_or_init(|| self.rows.iter().enumerate().map(|(n, r)| (r.id.clone(), n)).collect());
        match ids.get(id).and_then(|n| self.rows.get(*n)).filter(|r| r.id == id) {
            Some(r) => Some(r),
            None => self.row(id),
        }
    }

    /// The database a relation of this one points at. `None`: it is not here (or not any more).
    pub fn related(&self, p: &Property) -> Option<&Database> {
        Scope { root: self, ctx: Ctx::default() }.target(self, p)
    }

    /// The rows a relation of `row` points at, those that are there.
    pub fn linked(&self, row: &Row, p: &Property) -> Vec<Linked> {
        let Some(of) = self.related(p) else { return Vec::new() };
        list_of(&value::sanitize(p, row.values.get(&p.id))).iter().filter_map(|id| of.find(id)).map(|r| of.linked_row(r)).collect()
    }

    pub fn linked_row(&self, r: &Row) -> Linked {
        Linked { id: r.id.clone(), title: self.row_title(r), page: self.row_page(r) }
    }

    /// The other databases its relations point at.
    pub fn targets(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for p in self.properties.iter().filter(|p| p.ty == PropType::Relation) {
            if let Some(t) = p.relation_target.as_deref().map(str::trim).filter(|t| !t.is_empty() && *t != LOCAL && !out.iter().any(|o| o == t)) {
                out.push(t.to_string());
            }
        }
        out
    }

    /// What a change here has to change in other databases.
    pub fn echoes(&self, before: &Database) -> Vec<Echo> {
        let mut out = Vec::new();
        for p in self.properties.iter().filter(|p| p.ty == PropType::Relation) {
            let Some((target, back)) = p.relation_target.clone().filter(|t| !t.is_empty() && t != LOCAL).zip(p.back_relation.clone()) else { continue };
            // (a relation that has just been given another side says nothing of what it had)
            if before.property(&p.id).is_none_or(|b| b.relation_target != p.relation_target) {
                continue;
            }
            let of = |r: Option<&Row>| r.and_then(|r| r.values.get(&p.id)).map(list_of).unwrap_or_default();
            let mut say = |row: &str, had: Vec<String>, has: Vec<String>| {
                let one = |id: &String, on| Echo { target: target.clone(), prop: back.clone(), row: id.clone(), other: row.to_string(), on };
                out.extend(had.iter().filter(|x| !has.contains(x)).map(|x| one(x, false)));
                out.extend(has.iter().filter(|x| !had.contains(x)).map(|x| one(x, true)));
            };
            for r in &self.rows {
                let old = before.find(&r.id);
                if old.map(|o| o.values.get(&p.id)) != Some(r.values.get(&p.id)) {
                    say(&r.id, of(old), of(Some(r)));
                }
            }
            for r in before.rows.iter().filter(|r| self.find(&r.id).is_none()) {
                say(&r.id, of(Some(r)), Vec::new());
            }
        }
        out
    }

    /// Put `other` in the relation `prop` of a row, or take it out.
    pub fn link(&mut self, row: &str, prop: &str, other: &str, on: bool) -> bool {
        if self.property(prop).is_none_or(|p| p.ty != PropType::Relation) {
            return false;
        }
        let Some(r) = self.rows.iter_mut().find(|r| r.id == row) else { return false };
        let mut l = r.values.get(prop).map(list_of).unwrap_or_default();
        if l.iter().any(|x| x == other) == on {
            return false;
        }
        if on { l.push(other.to_string()) } else { l.retain(|x| x != other) }
        r.values.insert(prop.to_string(), l.into());
        true
    }

    /// The names of its people, those of the databases around it, and the reader's, in order.
    pub fn people(&self) -> Vec<String> {
        let mut out: Vec<String> = self.around.me.iter().take(1).cloned().collect();
        for db in std::iter::once(self).chain(self.around.tables.values().map(|d| &**d)) {
            for p in db.properties.iter().filter(|p| p.ty.is_people()) {
                out.extend(p.extra.get(EMAILS).and_then(|e| e.as_object()).into_iter().flat_map(|e| e.keys().cloned()));
                for r in &db.rows {
                    out.extend(list_of(&super::stamp::stored(r, p, Ctx::default())));
                }
            }
        }
        out.retain(|n| !n.trim().is_empty());
        out.sort_by_key(|n| n.to_lowercase());
        out.dedup();
        out
    }

    /// The address of someone, if a property says it.
    pub fn email_of(&self, name: &str) -> Option<&str> {
        std::iter::once(self).chain(self.around.tables.values().map(|d| &**d)).flat_map(|d| &d.properties).find_map(|p| p.extra.get(EMAILS)?.get(name)?.as_str())
    }
}
