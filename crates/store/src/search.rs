//! Full-text search over block text and page titles (FTS5, `unicode61
//! remove_diacritics 2`: case- and accent-insensitive, Unicode word breaks).

use anyhow::Result;
use rusqlite::params;

use crate::store::Store;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchHit {
    pub page_id: String,
    /// `None` = the page title matched.
    pub block_id: Option<String>,
    /// Matched terms wrapped in `[` `]`.
    /// The matched text around the hit; each matched term sits between [`HIT_START`] and
    /// [`HIT_END`] (private-use characters, so `[` and `]` in the notes are never mistaken for them).
    pub snippet: String,
}

/// User text -> FTS5 MATCH expression. Words are ANDed; `"quoted text"` is a
/// phrase; a trailing `*` on a bare word makes it a prefix match. Everything
/// is quoted, so user input can never be parsed as FTS5 syntax.
pub fn fts_query(q: &str) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut in_phrase = false;
    let flush = |cur: &mut String, phrase: bool, parts: &mut Vec<String>| {
        let t = cur.trim();
        if !t.is_empty() {
            let (t, prefix) = match t.strip_suffix('*') {
                Some(s) if !phrase && !s.is_empty() => (s, true),
                _ => (t, false),
            };
            parts.push(format!("\"{}\"{}", t.replace('"', ""), if prefix { "*" } else { "" }));
        }
        cur.clear();
    };
    for c in q.chars() {
        match c {
            '"' => {
                flush(&mut cur, in_phrase, &mut parts);
                in_phrase = !in_phrase;
            }
            c if c.is_whitespace() && !in_phrase => flush(&mut cur, false, &mut parts),
            c => cur.push(c),
        }
    }
    flush(&mut cur, in_phrase, &mut parts);
    (!parts.is_empty()).then(|| parts.join(" "))
}

/// A query typed into a search-as-you-type box (Ctrl+K): every bare word of two letters or more also
/// matches words it starts («Vac» finds «Vacía», «rece» finds «Recetas»), as a prefix (`word*`).
/// Phrases and words already ending in `*` are left alone; one-letter words stay whole words (a
/// one-letter prefix matches almost everything and is slow on a large notebook).
pub fn as_you_type(q: &str) -> String {
    let mut out = String::with_capacity(q.len() + 8);
    let mut cur = String::new();
    let mut in_phrase = false;
    let flush = |cur: &mut String, out: &mut String| {
        if !cur.is_empty() {
            out.push_str(cur);
            if !cur.ends_with('*') && cur.chars().count() >= 2 {
                out.push('*');
            }
            cur.clear();
        }
    };
    for c in q.chars() {
        match c {
            '"' => {
                flush(&mut cur, &mut out);
                in_phrase = !in_phrase;
                out.push(c);
            }
            c if in_phrase => out.push(c),
            c if c.is_whitespace() => {
                flush(&mut cur, &mut out);
                out.push(c);
            }
            c => cur.push(c),
        }
    }
    flush(&mut cur, &mut out);
    out
}

/// Opens a matched term in [`SearchHit::snippet`] (U+E000).
pub const HIT_START: char = '\u{E000}';
/// Closes a matched term in [`SearchHit::snippet`] (U+E001).
pub const HIT_END: char = '\u{E001}';

/// A snippet without its markers, and the byte ranges of the matched terms in it.
pub fn split_hits(snippet: &str) -> (String, Vec<std::ops::Range<usize>>) {
    let (mut out, mut hits, mut start) = (String::with_capacity(snippet.len()), Vec::new(), None);
    for c in snippet.chars() {
        match c {
            HIT_START => start = Some(out.len()),
            HIT_END => {
                if let Some(s) = start.take().filter(|&s| s < out.len()) {
                    hits.push(s..out.len());
                }
            }
            c => out.push(c),
        }
    }
    (out, hits)
}

impl Store {
    /// Title hits first, then block hits, best bm25 first; trashed pages excluded.
    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<SearchHit>> {
        let Some(m) = fts_query(query) else { return Ok(Vec::new()) };
        let mut hits: Vec<SearchHit> = Vec::new();

        let mut st = self.conn.prepare_cached(
            "SELECT p.id, snippet(pages_fts, 0, char(57344), char(57345), '…', 12)
             FROM pages_fts JOIN pages p ON p.seq = pages_fts.rowid
             WHERE pages_fts MATCH ?1 AND p.trashed_at IS NULL
             ORDER BY pages_fts.rank LIMIT ?2",
        )?;
        let mut q = st.query(params![m, limit as i64])?;
        while let Some(r) = q.next()? {
            hits.push(SearchHit { page_id: r.get(0)?, block_id: None, snippet: r.get(1)? });
        }
        drop(q);
        if hits.len() >= limit {
            return Ok(hits);
        }

        // Step 1: rank + filter without building snippets for every match.
        let mut st = self.conn.prepare_cached(
            "SELECT f.rowid, b.page_id, b.id, b.kind
             FROM blocks_fts f
             JOIN blocks b ON b.seq = f.rowid
             JOIN pages p ON p.id = b.page_id
             WHERE blocks_fts MATCH ?1 AND p.trashed_at IS NULL
             ORDER BY f.rank LIMIT ?2",
        )?;
        let top: Vec<(i64, String, String, String)> = st
            .query_map(params![m, (limit - hits.len()) as i64], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<rusqlite::Result<_>>()?;
        // Step 2: snippet for the survivors only.
        let mut sn = self.conn.prepare_cached(
            "SELECT snippet(blocks_fts, 0, char(57344), char(57345), '…', 12) FROM blocks_fts
             WHERE blocks_fts MATCH ?1 AND rowid = ?2",
        )?;
        // Blocks whose text is JSON (canvas, database) answer with their readable text.
        let terms = crate::readable::terms(query);
        let mut json = self.conn.prepare_cached("SELECT text FROM blocks WHERE seq = ?1")?;
        for (rowid, page_id, block_id, kind) in top {
            if crate::readable::JSON_KINDS.contains(&kind.as_str()) {
                let text: String = json.query_row([rowid], |r| r.get(0))?;
                if let Some(t) = crate::readable::readable_text(&kind, &text) {
                    if let Some(snippet) = crate::readable::snippet(&t, &terms) {
                        hits.push(SearchHit { page_id, block_id: Some(block_id), snippet });
                    }
                    continue;
                }
            }
            let snippet: String = sn.query_row(params![m, rowid], |r| r.get(0))?;
            hits.push(SearchHit { page_id, block_id: Some(block_id), snippet });
        }
        // Words the index splits wrongly inside JSON (after a line break): look in the text itself.
        if hits.len() < limit && !terms.is_empty() {
            let mut st = self.conn.prepare_cached(
                "SELECT b.page_id, b.id, b.kind, b.text FROM blocks b JOIN pages p ON p.id = b.page_id
                 WHERE b.kind IN ('canvas', 'database') AND p.trashed_at IS NULL ORDER BY b.seq",
            )?;
            let mut q = st.query([])?;
            while let Some(r) = q.next()? {
                if hits.len() >= limit {
                    break;
                }
                let block_id: String = r.get(1)?;
                if hits.iter().any(|h| h.block_id.as_deref() == Some(block_id.as_str())) {
                    continue;
                }
                let (kind, text): (String, String) = (r.get(2)?, r.get(3)?);
                if let Some(snippet) = crate::readable::readable_text(&kind, &text).and_then(|t| crate::readable::snippet(&t, &terms)) {
                    hits.push(SearchHit { page_id: r.get(0)?, block_id: Some(block_id), snippet });
                }
            }
        }
        Ok(hits)
    }

    /// Number of live (non-trashed) blocks matching `query`.
    pub fn search_count(&self, query: &str) -> Result<i64> {
        let Some(m) = fts_query(query) else { return Ok(0) };
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM blocks_fts f
             JOIN blocks b ON b.seq = f.rowid
             JOIN pages p ON p.id = b.page_id
             WHERE blocks_fts MATCH ?1 AND p.trashed_at IS NULL",
            [m],
            |r| r.get(0),
        )?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_building() {
        assert_eq!(fts_query("hello world").unwrap(), "\"hello\" \"world\"");
        assert_eq!(fts_query("\"two words\" x*").unwrap(), "\"two words\" \"x\"*");
        assert_eq!(fts_query("a\"b NEAR(").unwrap(), "\"a\" \"b NEAR(\"");
        assert!(fts_query("   ").is_none());
    }

    #[test]
    fn typing_queries_match_word_starts() {
        assert_eq!(as_you_type("Vac"), "Vac*");
        assert_eq!(as_you_type("plan de v"), "plan* de* v");
        assert_eq!(as_you_type("caf* \"dos pal\" x"), "caf* \"dos pal\" x");
        assert_eq!(fts_query(&as_you_type("Vac")).unwrap(), "\"Vac\"*");
        assert_eq!(as_you_type("  "), "  ");
    }
}
