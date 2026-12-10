//! Read-only query for the Meetings hub: every `meeting_note` block of live pages.

use anyhow::Result;
use folio_core::Block;

use crate::store::{Store, row_to_block};

/// A `meeting_note` block with the page it lives in.
#[derive(Debug, Clone, PartialEq)]
pub struct MeetingRow {
    pub page_id: String,
    pub page_title: String,
    /// Unix ms of the page's creation (`createdAt` of its meta), when known.
    pub page_created_ms: Option<i64>,
    /// Unix ms of the newest edit of the page (an op, else the v1 `updatedAt`), when known.
    pub page_edited_ms: Option<i64>,
    pub block: Block,
}

impl Store {
    /// How many `meeting_note` blocks live pages have (the Home counter); same filter as [`Self::meeting_blocks`].
    pub fn count_meetings(&self) -> Result<i64> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM blocks b JOIN pages p ON p.id = b.page_id WHERE b.kind = 'meeting_note' AND p.trashed_at IS NULL",
            [],
            |r| r.get(0),
        )?)
    }

    /// Every `meeting_note` block of live pages, in notebook order.
    pub fn meeting_blocks(&self) -> Result<Vec<MeetingRow>> {
        let mut st = self.conn.prepare_cached(
            "SELECT b.id, b.kind, b.text, b.depth, b.checked, b.extra, p.id, p.title,
                    CAST(strftime('%s', json_extract(p.extra, '$.createdAt')) AS INTEGER) * 1000,
                    COALESCE((SELECT MAX(o.ts) FROM ops o WHERE o.page_id = p.id),
                             CAST(strftime('%s', json_extract(p.extra, '$.updatedAt')) AS INTEGER) * 1000)
               FROM blocks b JOIN pages p ON p.id = b.page_id
              WHERE b.kind = 'meeting_note' AND p.trashed_at IS NULL
              ORDER BY b.seq",
        )?;
        let mut q = st.query([])?;
        let mut out = Vec::new();
        while let Some(r) = q.next()? {
            out.push(MeetingRow {
                block: row_to_block(r)?,
                page_id: r.get(6)?,
                page_title: r.get(7)?,
                page_created_ms: r.get(8)?,
                page_edited_ms: r.get(9)?,
            });
        }
        Ok(out)
    }

    /// Every live page with the time of its last edit and whether it already holds a `meeting_note`
    /// block, newest edit first (the pages a new meeting can be attached to).
    pub fn pages_for_meeting_pick(&self) -> Result<Vec<PickPage>> {
        let mut st = self.conn.prepare_cached(
            "SELECT p.id, p.title,
                    COALESCE((SELECT MAX(o.ts) FROM ops o WHERE o.page_id = p.id),
                             CAST(strftime('%s', json_extract(p.extra, '$.updatedAt')) AS INTEGER) * 1000) AS edited,
                    EXISTS(SELECT 1 FROM blocks b WHERE b.page_id = p.id AND b.kind = 'meeting_note')
               FROM pages p WHERE p.trashed_at IS NULL
              ORDER BY edited IS NULL, edited DESC, p.title COLLATE NOCASE",
        )?;
        let rows = st.query_map([], |r| Ok(PickPage { id: r.get(0)?, title: r.get(1)?, edited_ms: r.get(2)?, has_meeting: r.get(3)? }))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

/// A live page offered as the home of a new meeting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickPage {
    pub id: String,
    pub title: String,
    /// Unix ms of the newest edit, when known.
    pub edited_ms: Option<i64>,
    /// The page already holds a meeting (the app treats the first `meeting_note` block as "the" meeting).
    pub has_meeting: bool,
}
