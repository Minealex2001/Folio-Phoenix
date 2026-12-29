//! «Undo» on the phone. A step is a page before and after something was done to it: undoing puts back only what that
//! something changed, so what another device wrote meanwhile stays.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use anyhow::Result;
use folio_core::Block;
use folio_store::merge::merge_block_text;
use folio_store::{BlockPatch, Store};

const MOST: usize = 60;
/// What is typed in one block without stopping is one step.
const TOGETHER: Duration = Duration::from_secs(3);

struct Step {
    page: String,
    before: Vec<Block>,
    after: Vec<Block>,
    /// The block typed in, and when.
    typed: Option<(String, Instant)>,
}

#[derive(Default)]
pub(crate) struct Steps {
    done: Vec<Step>,
    undone: Vec<Step>,
}

impl Steps {
    pub fn note(&mut self, page: &str, before: Vec<Block>, after: Vec<Block>, typed: Option<&str>) {
        if before == after {
            return;
        }
        self.undone.clear();
        let now = Instant::now();
        if let (Some(b), Some(last)) = (typed, self.done.last_mut())
            && last.page == page
            && last.typed.as_ref().is_some_and(|(t, at)| t == b && now.duration_since(*at) < TOGETHER)
        {
            last.after = after;
            last.typed = Some((b.into(), now));
            return;
        }
        self.done.push(Step { page: page.into(), before, after, typed: typed.map(|b| (b.into(), now)) });
        if self.done.len() > MOST {
            self.done.remove(0);
        }
    }

    /// The last two steps of `page` are one.
    pub fn join(&mut self, page: &str) {
        if let [.., a, b] = self.done.as_mut_slice()
            && a.page == page
            && b.page == page
        {
            a.after = std::mem::take(&mut b.after);
            a.typed = None;
            self.done.pop();
        }
    }

    pub fn can(&self, page: &str) -> (bool, bool) {
        (self.done.iter().any(|s| s.page == page), self.undone.iter().any(|s| s.page == page))
    }

    /// The last step of `page` taken back (or, with `again`, done again). `false`: there was none.
    pub fn back(&mut self, s: &mut Store, page: &str, again: bool) -> Result<bool> {
        let (from, to) = if again { (&mut self.undone, &mut self.done) } else { (&mut self.done, &mut self.undone) };
        let Some(i) = from.iter().rposition(|s| s.page == page) else { return Ok(false) };
        let step = from.remove(i);
        turn(s, page, &step.after, &step.before)?;
        to.push(Step { page: step.page, before: step.after, after: step.before, typed: None });
        Ok(true)
    }
}

/// What went from `was` to `to`, done to the page as it is now.
fn turn(s: &mut Store, page: &str, was: &[Block], to: &[Block]) -> Result<()> {
    let by = |l: &[Block]| l.iter().map(|b| (b.id.clone(), b.clone())).collect::<HashMap<_, _>>();
    let (old, new) = (by(was), by(to));
    for b in was {
        if !new.contains_key(&b.id) {
            s.delete_block(page, &b.id)?;
        }
    }
    let ids = |s: &Store| -> Result<Vec<String>> { Ok(s.load_blocks(page)?.into_iter().map(|b| b.id).collect()) };
    let moved = {
        let common = |l: &[Block], o: &HashMap<String, Block>| l.iter().filter(|b| o.contains_key(&b.id)).map(|b| b.id.clone()).collect::<Vec<_>>();
        common(was, &new) != common(to, &old)
    };
    for (i, b) in to.iter().enumerate() {
        let now = ids(s)?;
        // After the nearest one before it that is still there.
        let prev = to[..i].iter().rev().find(|p| now.contains(&p.id)).map(|p| p.id.as_str());
        let at = prev.and_then(|p| now.iter().position(|x| x == p)).map_or(0, |i| i + 1);
        let Some(o) = old.get(&b.id) else {
            if !now.contains(&b.id) {
                s.insert_block_between(page, prev, now.get(at).map(String::as_str), b)?;
            }
            continue;
        };
        if !now.contains(&b.id) {
            continue;
        }
        if moved && now.get(at) != Some(&b.id) {
            s.move_block(page, &b.id, prev, now.get(at).map(String::as_str))?;
        }
        if o.text != b.text {
            let here = s.load_blocks(page)?.into_iter().find(|x| x.id == b.id).map(|x| x.text).unwrap_or_default();
            let text = merge_block_text(&b.kind, &o.text, &here, &b.text);
            s.edit_block_text(page, &b.id, &here, &text)?;
        }
        let patch = BlockPatch {
            text: None,
            kind: (o.kind != b.kind).then(|| b.kind.clone()),
            depth: (o.depth != b.depth).then_some(b.depth),
            checked: (o.checked != b.checked).then_some(b.checked),
            extra: (o.extra != b.extra).then(|| b.extra.clone()),
        };
        s.update_block_fields(page, &b.id, &patch)?;
    }
    Ok(())
}
