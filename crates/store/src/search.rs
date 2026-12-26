//! Full-text search over block text and page titles (FTS5, `unicode61
//! remove_diacritics 2`: case- and accent-insensitive, Unicode word breaks).

use anyhow::Result;
use rusqlite::params;

use crate::store::Store;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchHit {
    pub page_id: String,
    /// `None` = the page itself matched: its title or, with `about`, its description, tags or properties.
    pub block_id: Option<String>,
    pub about: bool,
    /// The matched text around the hit; each matched term sits between [`HIT_START`] and
    /// [`HIT_END`] (private-use characters, so `[` and `]` in the notes are never mistaken for them).
    pub snippet: String,
}

/// The full-text indexes of the notebook.
pub(crate) const INDEXES: [&str; 4] = ["blocks_fts", "pages_fts", "block_extras_fts", "page_extras_fts"];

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

/// A query typed into a search-as-you-type box (Ctrl+K): every bare word of three letters or more also
/// matches words it starts («Vac» finds «Vacía», «rece» finds «Recetas»), as a prefix (`word*`); of two
/// letters, only the last one, still being typed («de» in «plan de v» is just «de»).
/// Phrases and words already ending in `*` are left alone; one-letter words stay whole words (a
/// prefix that short matches almost everything, and several together are slow on a large notebook).
pub fn as_you_type(q: &str) -> String {
    let mut out = String::with_capacity(q.len() + 8);
    let mut cur = String::new();
    let mut in_phrase = false;
    let flush = |cur: &mut String, out: &mut String, least: usize| {
        if !cur.is_empty() {
            out.push_str(cur);
            if !cur.ends_with('*') && cur.chars().count() >= least {
                out.push('*');
            }
            cur.clear();
        }
    };
    for c in q.chars() {
        match c {
            '"' => {
                flush(&mut cur, &mut out, 3);
                in_phrase = !in_phrase;
                out.push(c);
            }
            c if in_phrase => out.push(c),
            c if c.is_whitespace() => {
                flush(&mut cur, &mut out, 3);
                out.push(c);
            }
            c => cur.push(c),
        }
    }
    flush(&mut cur, &mut out, 2);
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
    /// Title hits first, then what the pages say about themselves (description, tags, properties), then
    /// block hits, best bm25 first; trashed pages excluded.
    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<SearchHit>> {
        let Some(m) = fts_query(query) else { return Ok(Vec::new()) };
        let mut hits: Vec<SearchHit> = Vec::new();
        for (table, about) in [("pages_fts", false), ("page_extras_fts", true)] {
            let mut st = self.conn.prepare_cached(&format!(
                "SELECT p.id, snippet({table}, 0, char(57344), char(57345), '…', 12)
                 FROM {table} JOIN pages p ON p.seq = {table}.rowid
                 WHERE {table} MATCH ?1 AND p.trashed_at IS NULL
                 ORDER BY {table}.rank LIMIT ?2"
            ))?;
            let mut q = st.query(params![m, (limit - hits.len()) as i64])?;
            while let Some(r) = q.next()? {
                let page_id: String = r.get(0)?;
                if !hits.iter().any(|h| h.page_id == page_id) {
                    hits.push(SearchHit { page_id, block_id: None, about, snippet: r.get(1)? });
                }
            }
        }
        if hits.len() >= limit {
            return Ok(hits);
        }

        // Step 1: rank + filter without building snippets for every match. A block may match both in its
        // text and in its extras (a bookmark's title and address): it shows once.
        let left = (limit - hits.len()) as i64;
        let mut top: Vec<(f64, bool, i64, String, String, String)> = Vec::new();
        for (table, extras, only) in [("blocks_fts", false, crate::schema::PLAIN_TEXT), ("block_extras_fts", true, "1")] {
            let mut st = self.conn.prepare_cached(&format!(
                "SELECT f.rank, f.rowid, b.page_id, b.id, b.kind
                 FROM {table} f
                 JOIN blocks b ON b.seq = f.rowid
                 JOIN pages p ON p.id = b.page_id
                 WHERE {table} MATCH ?1 AND p.trashed_at IS NULL AND {only}
                 ORDER BY f.rank LIMIT ?2"
            ))?;
            for row in st.query_map(params![m, left], |r| Ok((r.get(0)?, extras, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))? {
                let row = row?;
                if !top.iter().any(|t| t.2 == row.2) {
                    top.push(row);
                }
            }
        }
        // (bm25: the lower, the better)
        top.sort_by(|a, b| a.0.total_cmp(&b.0));
        top.truncate(left as usize);
        // Step 2: snippet for the survivors only, in one pass of each index (asking for them one by one would
        // look up every word that starts like the last one, again and again).
        let mut snippets = std::collections::HashMap::new();
        for (table, extras) in [("blocks_fts", false), ("block_extras_fts", true)] {
            let of: Vec<i64> = top.iter().filter(|t| t.1 == extras).map(|t| t.2).collect();
            if of.is_empty() {
                continue;
            }
            let mut st = self.conn.prepare_cached(&format!(
                "SELECT rowid, snippet({table}, 0, char(57344), char(57345), '…', 12) FROM {table}
                 WHERE {table} MATCH ?1 AND +rowid IN (SELECT value FROM json_each(?2))"
            ))?;
            for row in st.query_map(params![m, serde_json::to_string(&of)?], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))? {
                let (rowid, text) = row?;
                snippets.insert((extras, rowid), text);
            }
        }
        // Blocks whose text is JSON (canvas, database) answer with their readable text.
        let terms = crate::readable::terms(query);
        let mut json = self.conn.prepare_cached("SELECT text FROM blocks WHERE seq = ?1")?;
        for (_, extras, rowid, page_id, block_id, kind) in top {
            if !extras && crate::readable::JSON_KINDS.contains(&kind.as_str()) {
                let text: String = json.query_row([rowid], |r| r.get(0))?;
                if let Some(t) = crate::readable::readable_text(&kind, &text) {
                    if let Some(snippet) = crate::readable::snippet(&t, &terms) {
                        hits.push(SearchHit { page_id, block_id: Some(block_id), about: false, snippet });
                    }
                    continue;
                }
            }
            let Some(snippet) = snippets.remove(&(extras, rowid)) else { continue };
            hits.push(SearchHit { page_id, block_id: Some(block_id), about: false, snippet });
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
                    hits.push(SearchHit { page_id: r.get(0)?, block_id: Some(block_id), about: false, snippet });
                }
            }
        }
        Ok(hits)
    }

    /// Build the search indexes again when one of them is damaged or gone out of step with the notebook.
    /// Returns whether there was something to mend.
    pub fn mend_search(&mut self) -> Result<bool> {
        let sound = INDEXES.iter().all(|t| self.conn.execute(&format!("INSERT INTO {t}({t}, rank) VALUES('integrity-check', 1)"), []).is_ok());
        if sound {
            return Ok(false);
        }
        self.run_in_tx(|tx| {
            tx.execute("INSERT INTO pages_fts(pages_fts) VALUES('rebuild')", [])?;
            tx.execute("INSERT INTO blocks_fts(blocks_fts) VALUES('rebuild')", [])?;
            Ok(tx.execute_batch(crate::schema::EXTRAS_FILL)?)
        })?;
        folio_log::warn("store: search index rebuilt", &[]);
        Ok(true)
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

    /// One word nobody else uses in every place a page keeps words, and all of them are found.
    #[test]
    fn every_kind_of_content_is_found() {
        use serde_json::json;
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::create(dir.path().join("n.db"), crate::StoreOptions::default()).unwrap();
        let page = s.create_page(None, "Portadax").unwrap().id;
        let blocks: Vec<(&str, String, serde_json::Value, &[&str])> = vec![
            ("paragraph", "Un parrafox con [un enlacex](folio://open/abc)".into(), json!({}), &["parrafox", "enlacex"]),
            ("code", "let codigox = 1;".into(), json!({}), &["codigox"]),
            (
                "task",
                json!({"v": 4, "title": "tareax", "description": "linea\nnotax", "assignee": "personax", "tags": ["etiquetax"], "blockedReason": "motivox", "subtasks": [{"id": "s", "title": "subtareax"}]}).to_string(),
                json!({}),
                &["tareax", "notax", "personax", "etiquetax", "motivox", "subtareax"],
            ),
            ("table", json!({"v": 1, "cols": 2, "cells": ["a", "celdax"]}).to_string(), json!({}), &["celdax"]),
            ("table", "a | barrax".into(), json!({}), &["barrax"]),
            ("kanban", json!({"columns": [{"id": "c", "title": "columnax"}]}).to_string(), json!({}), &["columnax"]),
            ("column_list", json!({"v": 2, "columns": [{"blocks": [{"id": "i", "type": "paragraph", "text": "dentrox"}]}]}).to_string(), json!({}), &["dentrox"]),
            ("template_button", json!({"v": 1, "label": "botonx", "blocks": []}).to_string(), json!({}), &["botonx"]),
            ("drive", json!({"v": 1, "folders": [{"id": "f", "name": "carpetax"}], "entries": [{"id": "e", "name": "archivox.pdf", "url": "attachments/zz"}]}).to_string(), json!({}), &["carpetax", "archivox"]),
            ("bookmark", "marcadorx".into(), json!({"url": "https://sitiox.example/rutax"}), &["marcadorx", "sitiox", "rutax"]),
            ("image", "attachments/aa.png".into(), json!({"caption": "piex"}), &["piex"]),
            (
                "meeting_note",
                "Speaker 1: transcritox".into(),
                json!({"meetingNoteTitle": "reunionx", "meetingNotePrepNotes": "prepx", "meetingNoteTags": ["temax"],
                       "meetingNoteBookmarks": [{"id": "b", "timestampMs": 1, "type": "note", "label": "momentox"}],
                       "meetingNoteSummary": {"narrative": "resumenx", "keyPoints": ["clavex"], "decisions": [{"text": "decisionx"}, "decisiony"], "actionItems": [{"title": "accionx", "assignee": "quienx"}]}}),
                &["transcritox", "reunionx", "prepx", "temax", "momentox", "resumenx", "clavex", "decisionx", "decisiony", "accionx", "quienx"],
            ),
        ];
        let mut last = None;
        for (i, (kind, text, extra, _)) in blocks.iter().enumerate() {
            let b = folio_core::Block { id: format!("b{i}"), kind: (*kind).into(), text: text.clone(), extra: extra.as_object().unwrap().clone(), depth: 0, checked: None };
            s.insert_block(&page, last.as_deref(), None, &b).unwrap();
            last = Some(b.id);
        }
        let found = |s: &Store, w: &str| s.search(&as_you_type(w), 10).unwrap();
        for (i, (kind, _, _, words)) in blocks.iter().enumerate() {
            for w in *words {
                let h = found(&s, w);
                assert_eq!(h.len(), 1, "{kind}: {w}");
                assert_eq!(h[0].block_id.as_deref(), Some(format!("b{i}").as_str()), "{kind}: {w}");
                assert!(!h[0].snippet.contains("\":"), "{kind}: {w}: {}", h[0].snippet);
            }
        }
        assert_eq!(found(&s, "portadax")[0].block_id, None);
        // The names of the fields and the paths of the attachments are not words of the notebook.
        for w in ["blockedReason", "assignee", "attachments/zz", "https"] {
            assert!(found(&s, w).is_empty(), "{w}");
        }
        // The page's own description, tags and properties.
        let extra = json!({"description": "descripcionx", "tags": ["paginax"], "properties": [{"id": "p", "name": "N", "type": "text", "value": "valorx"}, {"id": "q", "name": "N", "type": "multi_select", "value": ["opcionx"]}]});
        s.conn.execute("UPDATE pages SET extra = ?1 WHERE id = ?2", params![extra.to_string(), page]).unwrap();
        for w in ["descripcionx", "paginax", "valorx", "opcionx"] {
            let h = found(&s, w);
            assert!(h.len() == 1 && h[0].about && h[0].block_id.is_none(), "{w}: {h:?}");
        }
        // It follows the edits, and a lost index comes back.
        s.update_block_text(&page, "b2", &json!({"title": "cambiadax"}).to_string()).unwrap();
        assert!(found(&s, "notax").is_empty() && found(&s, "cambiadax").len() == 1);
        assert!(!s.mend_search().unwrap());
        s.conn.execute("INSERT INTO blocks_fts(blocks_fts) VALUES('delete-all')", []).unwrap();
        assert!(found(&s, "parrafox").is_empty());
        assert!(s.mend_search().unwrap());
        assert!(found(&s, "parrafox").len() == 1 && found(&s, "celdax").len() == 1);
        s.delete_block(&page, "b3").unwrap();
        assert!(found(&s, "celdax").is_empty());
        s.trash_page(&page).unwrap();
        assert!(found(&s, "parrafox").is_empty() && found(&s, "descripcionx").is_empty());
    }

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
        assert_eq!(as_you_type("plan de v"), "plan* de v");
        assert_eq!(as_you_type("plan de vi"), "plan* de vi*");
        assert_eq!(as_you_type("caf* \"dos pal\" x"), "caf* \"dos pal\" x");
        assert_eq!(fts_query(&as_you_type("Vac")).unwrap(), "\"Vac\"*");
        assert_eq!(as_you_type("  "), "  ");
    }
}
