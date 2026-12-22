//! Values set on two devices at the same time (Folio Cloud C3c).
//!
//! Text merges letter by letter; a value cannot: if one device sets the due date to the 23rd and
//! another, without having seen it, to the 27th, one of the two wins in the map (last writer, the same
//! everywhere) and the other would be lost without a word. For the fields below the documents also
//! keep who wrote what and what each writer had seen, so that the loss is noticed and a person chooses.
//!
//! **How.** Next to a tracked key `K` of a map, every device that sets it keeps one entry
//! `"\0v.K\0<peer>"` = `[n, settles, value, seen]`: its write number for `K`, whether it was written
//! with the conflict in sight, what it wrote, and the write numbers of the others it had seen. Only that
//! device writes its entry, so entries never fight. An entry some other entry has seen is superseded;
//! those left are the *current* ones. There is a conflict when the current ones say different things
//! and at least one of them was written without a conflict in sight. So:
//! - choosing (or just setting the field again) supersedes both values: settled everywhere;
//! - two people choosing at once both settle it: the map's winner stays;
//! - a value set by someone who had seen neither the conflict nor the choice is a conflict again;
//! - the same value on both sides is not a conflict.
//!
//! It is all in the document, so every device lists the same whatever the order changes arrive in, and
//! nobody reads the history. It costs one small entry per change of a tracked field; what a
//! document or an item is created with has none (nobody can have written it at the same time).
//!
//! **Fields that count** (what a person picks, and sees picked):
//! - Tasks: `status` with `columnId` (one decision: moving the card), `priority`, `dueDate`,
//!   `startDate`, `assignee`, `tags`, `recurrence`, `recurringRule`, `estimatedMinutes`,
//!   `timeSpentMinutes`, `storyPoints`; of a subtask, `dueDate`, `startDate`, `priority`.
//! - To-dos with a date or a priority: `dueDate`, `priority`.
//! - Database cells: number, select, multiSelect, date, url, email, phone, files, relation.
//! - Page properties: number, date, select, status, url, multi_select; and the page's `tags`.
//!
//! **Fields that do not**, and why:
//! - Titles, descriptions, text cells, code…: text merges by itself.
//! - Yes or no (a to-do's check, checkbox cells, `blocked`, `reminderEnabled`, a subtask's `status`):
//!   from the same start both can only have moved it to the other value.
//! - Order, positions, sizes and colours (blocks, cards, canvas nodes): the last one is right enough, and
//!   asking about each would be noise.
//! - Kind and depth of a block, icon, cover, page width, views, column and option names: the look of
//!   the page, seen at once and changed again in a click.
//! - Rollups, formulas and AI cells (computed), times of creation or change, ids and anything else the
//!   person never sees.

use std::collections::BTreeMap;

use anyhow::Result;
use loro::{LoroMap, LoroValue, ValueOrContainer};
use serde_json::Value;

use super::page::{json_to_loro, loro_to_json};

const PREFIX: &str = "\u{0}v.";
/// Joins the keys of a register made of several (see [`TASK_PLACE`]).
const JOIN: char = '\u{1}';

/// A task's column and its status: set together, asked about together.
pub(crate) const TASK_PLACE: &str = "columnId\u{1}status";

/// The register a task's top-level key belongs to.
pub(crate) fn of_task(key: &str) -> Option<&str> {
    match key {
        "status" | "columnId" => Some(TASK_PLACE),
        "priority" | "dueDate" | "startDate" | "assignee" | "tags" | "recurrence" | "recurringRule" | "estimatedMinutes"
        | "timeSpentMinutes" | "storyPoints" => Some(key),
        _ => None,
    }
}

/// The same for a key of one of its subtasks.
pub(crate) fn of_subtask(key: &str) -> Option<&str> {
    matches!(key, "dueDate" | "startDate" | "priority").then_some(key)
}

/// The keys of a block's `extra` that count.
pub(crate) const BLOCK_EXTRA: [&str; 2] = ["dueDate", "priority"];

/// Database property types whose cells are tracked.
pub(crate) fn cell_type(t: &str) -> bool {
    matches!(t, "number" | "select" | "multiSelect" | "date" | "url" | "email" | "phone" | "files" | "relation")
}

/// Page property types whose values are tracked.
pub(crate) fn page_property_type(t: &str) -> bool {
    matches!(t, "number" | "date" | "select" | "status" | "url" | "multi_select")
}

/// The map keys of a register.
pub(crate) fn keys_of(reg: &str) -> impl Iterator<Item = &str> {
    reg.split(JOIN)
}

/// What one device wrote last in a register.
#[derive(Clone, Debug)]
struct Entry {
    n: i64,
    settles: bool,
    /// One per key of the register: a list with the value, or empty if the key was removed.
    value: Vec<Option<LoroValue>>,
    seen: BTreeMap<String, i64>,
}

fn peer_hex(p: u64) -> String {
    format!("{p:016x}")
}

fn parse(v: &LoroValue) -> Option<Entry> {
    let LoroValue::List(l) = v else { return None };
    let [LoroValue::I64(n), LoroValue::Bool(settles), LoroValue::List(vals), LoroValue::Map(seen)] = l.as_slice() else { return None };
    Some(Entry {
        n: *n,
        settles: *settles,
        value: vals
            .iter()
            .map(|x| match x {
                LoroValue::List(one) => one.first().cloned(),
                _ => None,
            })
            .collect(),
        seen: seen.iter().filter_map(|(k, v)| match v {
            LoroValue::I64(n) => Some((k.to_string(), *n)),
            _ => None,
        }).collect(),
    })
}

/// Every register of `m` with entries: register → (peer in hex → entry).
fn entries(m: &LoroMap, only: Option<&str>) -> BTreeMap<String, BTreeMap<String, Entry>> {
    let mut out: BTreeMap<String, BTreeMap<String, Entry>> = BTreeMap::new();
    for k in m.keys() {
        let Some((reg, peer)) = k.strip_prefix(PREFIX).and_then(|r| r.rsplit_once('\u{0}')) else { continue };
        if only.is_some_and(|o| o != reg) {
            continue;
        }
        if let Some(ValueOrContainer::Value(v)) = m.get(&k) {
            if let Some(e) = parse(&v) {
                out.entry(reg.to_string()).or_default().insert(peer.to_string(), e);
            }
        }
    }
    out
}

/// The entries nobody has seen and replaced.
fn current(all: &BTreeMap<String, Entry>) -> Vec<(&String, &Entry)> {
    all.iter().filter(|(p, e)| !all.iter().any(|(q, x)| q != *p && x.seen.get(*p).is_some_and(|n| *n >= e.n))).collect()
}

fn disputed(cur: &[(&String, &Entry)]) -> bool {
    cur.iter().any(|(_, e)| !e.settles) && cur.iter().any(|(_, e)| e.value != cur[0].1.value)
}

fn now(m: &LoroMap, reg: &str) -> Option<Vec<Option<LoroValue>>> {
    keys_of(reg)
        .map(|k| match m.get(k) {
            None => Some(None),
            Some(ValueOrContainer::Value(v)) => Some(Some(v)),
            // It holds text or structure now: not a value any more.
            Some(ValueOrContainer::Container(_)) => None,
        })
        .collect()
}

/// `peer` has just written the keys of `reg` in `m` (call it after writing them all).
pub(crate) fn written(m: &LoroMap, reg: &str, peer: u64) -> Result<()> {
    let Some(value) = now(m, reg) else { return Ok(()) };
    if reg.contains(JOIN) {
        // One decision: every key written, so that the winner of each is the same device's.
        for (k, v) in keys_of(reg).zip(&value) {
            if let Some(v) = v {
                m.delete(k)?;
                m.insert(k, v.clone())?;
            }
        }
    }
    let all = entries(m, Some(reg)).remove(reg).unwrap_or_default();
    let me = peer_hex(peer);
    let settles = disputed(&current(&all));
    let n = all.get(&me).map_or(0, |e| e.n) + 1;
    let seen: std::collections::HashMap<String, LoroValue> =
        all.iter().filter(|(p, _)| **p != me).map(|(p, e)| (p.clone(), LoroValue::I64(e.n))).collect();
    let vals: Vec<LoroValue> = value.into_iter().map(|v| LoroValue::from(v.into_iter().collect::<Vec<LoroValue>>())).collect();
    m.insert(
        &format!("{PREFIX}{reg}\u{0}{me}"),
        LoroValue::from(vec![LoroValue::I64(n), LoroValue::Bool(settles), LoroValue::from(vals), LoroValue::from(seen)]),
    )?;
    Ok(())
}

/// Several values for one field, waiting for a person.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Dispute {
    /// The map the field is in, as a path in the block's document (`""`: its top, or a block or page).
    pub at: String,
    pub reg: String,
    /// Different values, by the device that wrote each (the lowest peer id if several wrote the same).
    pub values: Vec<Side>,
    /// Which of `values` shows.
    pub shown: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Side {
    pub peers: Vec<String>,
    /// One per key of the register; `[]` for a key that was removed, `[v]` otherwise.
    pub value: Vec<Vec<Value>>,
}

impl Side {
    /// The value of a field with a single key, or an object with the keys that have one.
    pub fn json(&self, reg: &str) -> Value {
        if !reg.contains(JOIN) {
            return self.value.first().and_then(|v| v.first()).cloned().unwrap_or(Value::Null);
        }
        Value::Object(keys_of(reg).zip(&self.value).filter_map(|(k, v)| v.first().map(|v| (k.to_string(), v.clone()))).collect())
    }
}

/// The fields of `m` in dispute.
pub(crate) fn disputes(m: &LoroMap, at: &str) -> Vec<Dispute> {
    let mut out = Vec::new();
    for (reg, all) in entries(m, None) {
        if all.len() < 2 {
            continue;
        }
        let cur = current(&all);
        if !disputed(&cur) {
            continue;
        }
        let Some(shown) = now(m, &reg) else { continue };
        let mut values: Vec<(Vec<Option<LoroValue>>, Vec<String>)> = Vec::new();
        for (p, e) in cur {
            match values.iter_mut().find(|(v, _)| *v == e.value) {
                Some((_, ps)) => ps.push(p.clone()),
                None => values.push((e.value.clone(), vec![p.clone()])),
            }
        }
        out.push(Dispute {
            at: at.to_string(),
            reg,
            shown: values.iter().position(|(v, _)| *v == shown),
            values: values
                .into_iter()
                .map(|(v, peers)| Side { peers, value: v.into_iter().map(|x| x.iter().map(loro_to_json).collect()).collect() })
                .collect(),
        });
    }
    out
}

/// Settle `reg` with the value of `side`.
pub(crate) fn choose(m: &LoroMap, reg: &str, side: &Side, peer: u64) -> Result<()> {
    for (k, v) in keys_of(reg).zip(&side.value) {
        // Written even if it is what shows: this write is newer than any the person has seen.
        if m.get(k).is_some() {
            m.delete(k)?;
        }
        if let Some(v) = v.first() {
            m.insert(k, json_to_loro(v))?;
        }
    }
    written(m, reg, peer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use loro::{ExportMode, LoroDoc};

    fn dev(p: u64) -> LoroDoc {
        let d = LoroDoc::new();
        d.set_peer_id(p).unwrap();
        d
    }

    fn set(d: &LoroDoc, v: &str) {
        let m = d.get_map("m");
        m.insert("due", v).unwrap();
        written(&m, "due", d.peer_id()).unwrap();
        d.commit();
    }

    fn pull(to: &LoroDoc, from: &LoroDoc) {
        to.import(&from.export(ExportMode::all_updates()).unwrap()).unwrap();
    }

    fn open(d: &LoroDoc) -> Vec<String> {
        disputes(&d.get_map("m"), "").into_iter().flat_map(|x| x.values.into_iter().map(|v| v.json("due").as_str().unwrap_or("-").to_string())).collect()
    }

    #[test]
    fn two_values_at_once_are_asked_and_a_choice_settles() {
        let (a, b, c) = (dev(1), dev(2), dev(3));
        set(&a, "20");
        pull(&b, &a);
        set(&a, "23");
        set(&b, "27");
        pull(&c, &a);
        pull(&c, &b);
        pull(&a, &b);
        pull(&b, &a);
        for d in [&a, &b, &c] {
            assert_eq!(open(d), ["23", "27"]);
        }
        // Two different choices at once: settled all the same, one winner.
        let k = |d: &LoroDoc, i: usize| {
            let m = d.get_map("m");
            let s = disputes(&m, "")[0].values[i].clone();
            choose(&m, "due", &s, d.peer_id()).unwrap();
            d.commit();
        };
        k(&a, 0);
        k(&b, 1);
        pull(&c, &b);
        assert!(open(&c).is_empty());
        pull(&c, &a);
        pull(&a, &c);
        pull(&b, &c);
        for d in [&a, &b, &c] {
            assert!(open(d).is_empty());
            assert_eq!(d.get_deep_value(), a.get_deep_value());
        }
        // A new difference is a new question.
        set(&a, "1");
        set(&c, "2");
        pull(&a, &c);
        assert_eq!(open(&a), ["1", "2"]);
    }

    #[test]
    fn the_same_value_twice_or_one_after_the_other_is_no_conflict() {
        let (a, b) = (dev(1), dev(2));
        set(&a, "20");
        pull(&b, &a);
        set(&a, "23");
        set(&b, "23");
        pull(&a, &b);
        assert!(open(&a).is_empty());
        set(&a, "24");
        pull(&b, &a);
        set(&b, "25");
        pull(&a, &b);
        assert!(open(&a).is_empty());
    }

    #[test]
    fn a_change_that_did_not_see_the_choice_asks_again() {
        let (a, b, c) = (dev(1), dev(2), dev(3));
        set(&a, "20");
        pull(&b, &a);
        pull(&c, &a);
        set(&a, "23");
        set(&b, "27");
        pull(&a, &b);
        set(&a, "24"); // with the conflict in sight: settles it
        set(&c, "30");
        assert!(open(&a).is_empty());
        pull(&a, &c);
        assert_eq!(open(&a), ["24", "30"]);
    }
}
