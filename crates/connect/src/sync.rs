//! One pass over a board: ask the service what changed, work out what each side is missing, and send there what is
//! from here. What has to be written in the notebook comes back in [`Done`]: the caller writes it, against the text
//! each block had, so what was typed meanwhile is not lost.

use std::collections::{HashMap, HashSet};

use folio_core::Block;
use folio_interop::kanban::{self, Column};
use folio_interop::task_block;

use crate::linked::{self, Link};
use crate::tracker::{Ask, Tracker};
use crate::{Change, Error, Item, Result, State};

/// So that a second of difference between two clocks does not hide a change. What comes twice changes nothing.
const OVERLAP_MS: i64 = 5 * 60_000;

/// A computer that said it would make a card there and has not.
const STALE_MS: i64 = 3600_000;

#[derive(Default, Debug)]
pub struct Done {
    /// `(block, the text it had, the text it gets)`.
    pub edits: Vec<(String, String, String)>,
    /// New tasks, for the end of the page.
    pub adds: Vec<Block>,
    /// The same issue twice (two computers brought it at once): the ones to delete.
    pub drops: Vec<String>,
    pub came: usize,
    pub changed: usize,
    pub sent: usize,
    pub clashes: usize,
    /// Cards waiting for the next pass to be made there: worth not waiting long.
    pub again: bool,
    /// Something could not be sent (the rest was). It is tried again with every pass.
    pub failed: Option<Error>,
    /// The latest change known there, ours included.
    latest: Option<i64>,
}

impl Done {
    pub fn is_empty(&self) -> bool {
        self.edits.is_empty() && self.adds.is_empty() && self.drops.is_empty()
    }
}

pub struct Pass<'a> {
    /// The page's blocks, the board among them.
    pub blocks: &'a [Block],
    pub board: &'a str,
    pub tracker: &'a dyn Tracker,
    /// This computer, for [`linked::claim`].
    pub me: &'a str,
    pub now: i64,
    pub new_id: &'a dyn Fn() -> String,
    /// The notebook closed.
    pub stop: &'a dyn Fn() -> bool,
}

impl Pass<'_> {
    pub fn run(&self) -> Result<Done> {
        let board = self.blocks.iter().find(|b| b.id == self.board).ok_or(Error::Odd("no board"))?;
        let mut link = linked::link(&board.text).ok_or(Error::Odd("no link"))?;
        let columns = kanban::parse_config(&board.text).columns;
        let states = self.tracker.states(&link.place.id)?;
        let ask = Ask::new(&link, &states, link.since.map(|s| s - OVERLAP_MS));
        let mut items: Vec<Item> = self.tracker.items(&ask)?;
        let mut out = Done { latest: items.iter().map(|i| i.at).max(), ..Default::default() };

        // The cards that are already of this place. Twice the same: every computer keeps the same one.
        let mut mine: HashMap<String, &Block> = HashMap::new();
        for b in self.blocks.iter().filter(|b| b.kind == "task") {
            let Some(e) = linked::ext(&b.text).filter(|e| e.service == link.service && e.conn == link.conn) else { continue };
            match mine.get(&e.id) {
                Some(other) if other.id <= b.id => out.drops.push(b.id.clone()),
                Some(other) => {
                    out.drops.push(other.id.clone());
                    mine.insert(e.id, b);
                }
                None => {
                    mine.insert(e.id, b);
                }
            }
        }
        let came: HashSet<String> = items.iter().map(|i| i.id.clone()).collect();
        // Changed here and quiet there; and, the first time, those that are no longer among the open ones.
        for (id, b) in mine.iter().filter(|(id, _)| !came.contains(*id)) {
            if self.stop() {
                return Ok(Done::default());
            }
            if link.since.is_some() && !linked::touched(&b.text, &link, &columns) {
                continue;
            }
            match self.tracker.item(&ask, id) {
                Ok(i) => items.push(i),
                Err(Error::Gone) => {
                    // Deleted there: here it stays, as one more task.
                    if let Some(t) = linked::unlinked(&b.text) {
                        out.edits.push((b.id.clone(), b.text.clone(), t));
                        link.apart.push(b.id.clone());
                    }
                }
                Err(e @ (Error::Busy(_) | Error::Key | Error::Network)) => return Err(e),
                Err(e) => out.failed = Some(e),
            }
        }

        for item in &items {
            if self.stop() {
                return Ok(Done::default());
            }
            match mine.get(&item.id) {
                Some(b) => {
                    let Some(text) = self.both(&b.text, item, &link, &columns, &states, &ask, &mut out) else { continue };
                    if text != b.text {
                        out.changed += 1;
                        out.edits.push((b.id.clone(), b.text.clone(), text));
                    }
                }
                None => {
                    // Older than the last pass and not here: it was deleted here, or it had been closed. It stays out.
                    if item.done || link.since.is_some_and(|s| item.made <= s) {
                        continue;
                    }
                    if let Some(m) = kanban::new_task_text(&item.title, &[]).and_then(|t| linked::merge(&t, item, &link, &columns, &states, &Change::default())) {
                        out.came += 1;
                        out.adds.push(Block { id: (self.new_id)(), kind: "task".into(), text: m.text, depth: 0, checked: None, extra: Default::default() });
                    }
                }
            }
        }

        if link.create {
            self.make(&mut link, &columns, &states, &ask, &mut out)?;
        }

        let since = out.latest.max(link.since).unwrap_or(self.now - 24 * 3600_000);
        link.since = Some(since);
        if Some(&link) != linked::link(&board.text).as_ref() {
            if let Some(t) = linked::with_link(&board.text, Some(&link)) {
                out.edits.push((board.id.clone(), board.text.clone(), t));
            }
        }
        Ok(out)
    }

    fn stop(&self) -> bool {
        (self.stop)()
    }

    /// Merge, send what is from here, and note what came back.
    #[allow(clippy::too_many_arguments)]
    fn both(&self, text: &str, item: &Item, link: &Link, columns: &[Column], states: &[State], ask: &Ask, out: &mut Done) -> Option<String> {
        let none = Change::default();
        let m = linked::merge(text, item, link, columns, states, &none)?;
        out.clashes += usize::from(m.clash);
        if m.give.is_empty() {
            return Some(m.text);
        }
        match self.tracker.change(ask, item, &m.give) {
            Ok(now) => {
                out.sent += 1;
                out.latest = out.latest.max(Some(now.at));
                linked::merge(&m.text, &now, link, columns, states, &m.give).map(|m| m.text)
            }
            Err(e) => {
                // What came from there is good all the same; the rest waits.
                out.failed = Some(e);
                Some(m.text)
            }
        }
    }

    /// The cards that are new here. In two passes: see [`linked::claim`].
    fn make(&self, link: &mut Link, columns: &[Column], states: &[State], ask: &Ask, out: &mut Done) -> Result<()> {
        for b in self.blocks.iter().filter(|b| b.kind == "task" && linked::ext(&b.text).is_none() && !link.apart.contains(&b.id)) {
            let Some(t) = task_block::parse(&b.text).filter(|t| !t.title.trim().is_empty() && !t.done()) else { continue };
            match linked::claim(&b.text) {
                Some((who, _)) if who == self.me => {}
                // Another computer is at it.
                Some((_, at)) if self.now - at < STALE_MS => continue,
                _ => {
                    if let Some(text) = linked::claimed(&b.text, self.me, self.now) {
                        out.edits.push((b.id.clone(), b.text.clone(), text));
                        out.again = true;
                    }
                    continue;
                }
            }
            if self.stop() {
                return Ok(());
            }
            let column = columns.get(kanban::column_index(t.column.as_deref(), t.status, columns)).map(|c| c.id.clone()).unwrap_or_default();
            let want = Item {
                title: t.title.trim().to_string(),
                body: folio_interop::blocks_to_markdown(&t.description_doc()),
                state: link.state_of(&column).unwrap_or("").to_string(),
                priority: t.priority,
                due: t.due_date(),
                ..Default::default()
            };
            match self.tracker.create(ask, &want) {
                Ok(item) => {
                    out.sent += 1;
                    out.latest = out.latest.max(Some(item.at));
                    let all = Change { title: Some(String::new()), body: Some(String::new()), state: Some(Default::default()), priority: Some(None), due: Some(None), steps: Vec::new() };
                    if let Some(m) = linked::merge(&b.text, &item, link, columns, states, &all) {
                        out.edits.push((b.id.clone(), b.text.clone(), m.text));
                    }
                }
                Err(e @ (Error::Busy(_) | Error::Key | Error::Network)) => {
                    out.failed = Some(e);
                    return Ok(());
                }
                Err(e) => out.failed = Some(e),
            }
        }
        Ok(())
    }
}

/// Something changed here since the last pass: no need to wait for the next one.
pub fn waiting(blocks: &[Block], link: &Link, columns: &[Column]) -> bool {
    blocks.iter().filter(|b| b.kind == "task").any(|b| match linked::ext(&b.text) {
        Some(e) => e.service == link.service && e.conn == link.conn && linked::touched(&b.text, link, columns),
        None => link.create && linked::claim(&b.text).is_none() && !link.apart.contains(&b.id) && task_block::parse(&b.text).is_some_and(|t| !t.title.trim().is_empty() && !t.done()),
    })
}

/// How many tasks connecting would bring: said on the button before it is pressed.
pub fn count(tracker: &dyn Tracker, link: &Link, states: &[State]) -> Result<usize> {
    Ok(tracker.items(&Ask::new(link, states, None))?.iter().filter(|i| !i.done).count())
}

/// Turn a board's «create» on: only what is written from now on.
pub fn set_apart(link: &mut Link, blocks: &[Block]) {
    link.apart = blocks.iter().filter(|b| b.kind == "task" && linked::ext(&b.text).is_none()).map(|b| b.id.clone()).collect();
}

/// Forget the service in every card of the page.
pub fn forget(blocks: &[Block], link: &Link) -> Vec<(String, String, String)> {
    blocks
        .iter()
        .filter(|b| b.kind == "task" && linked::ext(&b.text).is_some_and(|e| e.service == link.service && e.conn == link.conn))
        .filter_map(|b| Some((b.id.clone(), b.text.clone(), linked::unlinked(&b.text)?)))
        .collect()
}


#[cfg(test)]
#[path = "sync_tests.rs"]
mod tests;
