//! Synced blocks: the blocks with the same `syncGroupId` (in `extra`, as in the previous Folio) say the same, on any
//! page. Whoever writes in one through this store writes in all of them, in the same transaction. What arrives from
//! another device is not passed on: that device already wrote in all of them.

use std::collections::BTreeSet;

use anyhow::Result;
use crate::store::BlockPatch;
use rusqlite::{Connection, OptionalExtension, params};

use crate::Store;
use crate::store::{OpActor, log_op};

pub const SYNC_GROUP: &str = "syncGroupId";

/// A group nobody is in yet.
pub fn new_sync_group() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// The group of the block at `seq`, if it is in one.
pub(crate) fn group_of(tx: &Connection, seq: i64) -> Result<Option<String>> {
    let g: Option<Option<String>> = tx.prepare_cached("SELECT json_extract(extra, '$.syncGroupId') FROM blocks WHERE seq = ?1")?.query_row([seq], |r| r.get(0)).optional()?;
    Ok(g.flatten().filter(|g| !g.is_empty()))
}

/// Copy the columns `patch` set in the block at `seq` to the others of `group`. The pages changed. The depth is each
/// one's own.
pub(crate) fn spread(tx: &Connection, actor: &OpActor, seq: i64, group: &str, patch: &BlockPatch) -> Result<Vec<String>> {
    if patch.text.is_none() && patch.kind.is_none() && patch.checked.is_none() && patch.extra.is_none() {
        return Ok(Vec::new());
    }
    let others: Vec<(i64, String, String)> = tx
        .prepare_cached("SELECT seq, page_id, id FROM blocks WHERE json_extract(extra, '$.syncGroupId') = ?1 AND seq <> ?2")?
        .query_map(params![group, seq], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut pages = BTreeSet::new();
    for (to, page, id) in others {
        let n = tx
            // (which views of a database are shown is of each place: `folio_core::database::PLACE`)
            .prepare_cached(
                "WITH new(text, kind, checked, extra) AS (SELECT s.text, s.kind, s.checked, CASE
                    WHEN json_extract(o.extra, '$.dbPlace') IS json_extract(s.extra, '$.dbPlace') THEN s.extra
                    WHEN json_extract(o.extra, '$.dbPlace') IS NULL THEN json_remove(s.extra, '$.dbPlace')
                    ELSE json_set(s.extra, '$.dbPlace', json_extract(o.extra, '$.dbPlace')) END
                    FROM blocks s, blocks o WHERE s.seq = ?1 AND o.seq = ?2)
                 UPDATE blocks SET (text, kind, checked, extra) = (SELECT text, kind, checked, extra FROM new)
                 WHERE seq = ?2 AND (text, kind, checked, extra) IS NOT (SELECT text, kind, checked, extra FROM new)",
            )?
            .execute([seq, to])?;
        if n > 0 {
            log_op(tx, actor, Some(&page), Some(&id), "block.synced", None)?;
            pages.insert(page);
        }
    }
    if !pages.is_empty() {
        crate::links::process_dirty(tx)?;
    }
    Ok(pages.into_iter().collect())
}

impl Store {
    /// The pages that changed because a synced block was written in another one, since the last call.
    pub fn take_synced(&mut self) -> BTreeSet<String> {
        std::mem::take(&mut self.synced)
    }

    /// How many pages (out of the trash) have a block of `group`.
    pub fn synced_pages(&self, group: &str) -> Result<usize> {
        let n: i64 = self
            .conn
            .prepare_cached("SELECT COUNT(DISTINCT b.page_id) FROM blocks b JOIN pages p ON p.id = b.page_id WHERE json_extract(b.extra, '$.syncGroupId') = ?1 AND p.trashed_at IS NULL")?
            .query_row([group], |r| r.get(0))?;
        Ok(n as usize)
    }
}

#[cfg(test)]
mod tests {
    use folio_core::Block;
    use serde_json::json;

    use super::*;

    fn store(dir: &tempfile::TempDir) -> Store {
        Store::create(dir.path().join("n"), crate::StoreOptions::default()).unwrap()
    }

    fn block(id: &str, group: Option<&str>) -> Block {
        let mut extra = serde_json::Map::new();
        if let Some(g) = group {
            extra.insert(SYNC_GROUP.into(), json!(g));
        }
        Block { id: id.into(), kind: "paragraph".into(), text: "one".into(), depth: 0, checked: None, extra }
    }

    #[test]
    fn a_table_shown_twice_keeps_which_views_are_of_each() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = store(&dir);
        let (a, b) = (s.create_page(None, "A").unwrap().id, s.create_page(None, "B").unwrap().id);
        s.insert_block_between(&a, None, None, &block("a1", Some("g"))).unwrap();
        let mut linked = block("b1", Some("g"));
        linked.extra.insert("dbPlace".into(), json!("here"));
        s.insert_block_between(&b, None, None, &linked).unwrap();
        let of = |s: &Store, p: &str| s.load_blocks(p).unwrap().into_iter().find(|b| b.extra.contains_key(SYNC_GROUP)).unwrap();
        let extra = |s: &Store, p: &str| of(s, p).extra;
        // From either, the looks go to the other; its place does not.
        for (p, id, color) in [(&a, "a1", "red"), (&b, "b1", "blue")] {
            let mut e = extra(&s, p);
            e.insert("appearance".into(), json!({"color": color}));
            s.update_block_fields(p, id, &BlockPatch { text: Some(color.into()), extra: Some(e), ..Default::default() }).unwrap();
            assert_eq!((extra(&s, &a).get("dbPlace"), extra(&s, &b).get("dbPlace")), (None, Some(&json!("here"))));
            assert!([&a, &b].iter().all(|p| extra(&s, p)["appearance"]["color"] == color && of(&s, p).text == color));
        }
    }

    #[test]
    fn what_is_written_in_one_is_in_all() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = store(&dir);
        let (a, b) = (s.create_page(None, "A").unwrap().id, s.create_page(None, "B").unwrap().id);
        s.insert_block_between(&a, None, None, &block("a1", Some("g"))).unwrap();
        s.insert_block_between(&b, None, None, &block("b1", Some("g"))).unwrap();
        s.insert_block_between(&b, Some("b1"), None, &block("b2", None)).unwrap();
        s.insert_block_between(&b, Some("b2"), None, &block("b3", Some("h"))).unwrap();
        let text = |s: &Store, p: &str, id: &str| s.load_blocks(p).unwrap().into_iter().find(|b| b.id == id).unwrap();
        assert_eq!((s.synced_pages("g").unwrap(), s.synced_pages("h").unwrap(), s.synced_pages("x").unwrap()), (2, 1, 0));

        s.update_block_text(&a, "a1", "two").unwrap();
        assert_eq!(text(&s, &b, "b1").text, "two");
        assert_eq!((text(&s, &b, "b2").text.as_str(), text(&s, &b, "b3").text.as_str()), ("one", "one"));
        assert_eq!(s.take_synced(), BTreeSet::from([b.clone()]));
        assert!(s.take_synced().is_empty());

        // The kind, the box and the looks too; not the depth.
        let mut extra = block("", Some("g")).extra;
        extra.insert("appearance".into(), json!({"color": "red"}));
        s.update_block_fields(&b, "b1", &BlockPatch { kind: Some("todo".into()), checked: Some(Some(true)), depth: Some(2), extra: Some(extra), ..Default::default() }).unwrap();
        let t = text(&s, &a, "a1");
        assert_eq!((t.kind.as_str(), t.checked, t.depth), ("todo", Some(true), 0));
        assert_eq!(t.extra["appearance"]["color"], "red");
        s.take_synced();

        // Unlinked, each goes its own way; and joining a group changes nobody.
        s.update_block_fields(&b, "b1", &BlockPatch { extra: Some(Default::default()), ..Default::default() }).unwrap();
        assert!(text(&s, &a, "a1").extra.contains_key(SYNC_GROUP));
        s.update_block_text(&b, "b1", "mine").unwrap();
        s.update_block_fields(&b, "b1", &BlockPatch { extra: Some(block("", Some("g")).extra), ..Default::default() }).unwrap();
        assert_eq!(text(&s, &a, "a1").text, "two");
        assert!(s.take_synced().is_empty());
    }

    #[test]
    fn finding_a_group_does_not_read_the_whole_notebook() {
        let dir = tempfile::tempdir().unwrap();
        let s = store(&dir);
        let plan: String = s
            .conn
            .query_row("EXPLAIN QUERY PLAN SELECT seq FROM blocks WHERE json_extract(extra, '$.syncGroupId') = 'g'", [], |r| r.get(3))
            .unwrap();
        assert!(plan.contains("blocks_synced"), "{plan}");
    }
}
