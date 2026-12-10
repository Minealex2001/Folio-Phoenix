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
}
